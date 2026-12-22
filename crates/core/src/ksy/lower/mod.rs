//! The `.ksy` spec model lowered to the template IR.
//!
//! The rule this file is built on: a construct the IR cannot express is named,
//! never approximated. Every field ends up in the report saying what it became;
//! anything that could not be said ends up there as a gap, with the path, the
//! text it came from and the reason, and the field is left as bytes of whatever
//! length is still known. Where the mapping is exact but indirect, that is a
//! note rather than a gap: a string compared against a fixed-size field is the
//! same comparison read as a big-endian number, and a reader looking only at
//! the IR would not guess where the number came from.
//!
//! Nothing here executes a `.ksy`. Once converted, a Kaitai format is a
//! `Template` like any other and every view works on it unchanged.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::codec::Codec;
use crate::template::{
	Anchor, Encoding, Expr, Part, StrLen, StructDef, Template, Ty, Until, Valid,
};

use super::expr::{BinOp, BoolOp, CmpOp, Expr as KExpr, TypeId, UnaryOp};
use super::imports::Imports;
use crate::report::Report;
use super::spec::{
	AttrSpec, ByteSource, ClassSpec, InstanceSpec, ParamSpec, ProcessSpec, RepeatSpec,
	TypeRef, ValidSpec,
};
use super::yaml::KsyError;
use crate::template::Endian;

mod chain;

/// A `.ksy` read into the IR, with everything the conversion had to say about
/// it.
pub struct Converted {
	pub template: Template,
	pub report: Report,
}

/// One parsed `.ksy` and the prefix its types get in the IR's type table.
struct FileSpec {
	/// The import name this was loaded under, and the prefix its type names
	/// take. Empty for the file being converted.
	prefix: String,
	spec: ClassSpec,
}

/// Lower a `.ksy`, and the files it imports, to a template and a report.
pub fn convert(text: &str, imports: &dyn Imports) -> Result<Converted, KsyError> {
	let main = super::parse(text)?;
	let mut files = vec![FileSpec { prefix: String::new(), spec: main }];
	let mut report = Report::new();
	load_imports(&mut files, imports, &mut report)?;

	let root_name = file_name(&files[0].spec);
	// A file's own `meta/id` names its root type, and a recursive format says
	// "one of me" by writing it: `type: asn1_der` inside a type of asn1_der.
	// A declared type of the same name is what that name means instead, and
	// then the root has no name of its own.
	let root_named = !files[0].spec.types.iter().any(|(n, _)| *n == root_name);

	let mut lower = Lower {
		files: &files,
		report,
		types: Vec::new(),
		emitted: HashSet::new(),
		mono: HashMap::new(),
		parents: HashMap::new(),
		bit_offset: 0,
		pending: Vec::new(),
		dropped: Vec::new(),
		root_name: if root_named { root_name.clone() } else { String::new() },
		root_wanted: false,
		in_valid: false,
	};
	// The root is lowered once, below, as the template's root. Claiming its
	// name up front is what keeps a reference to it from lowering it again.
	if root_named {
		lower.emitted.insert(root_name.clone());
	}
	lower.collect_parents();

	let root_ctx = Ctx { stack: vec![&files[0].spec], names: vec![String::new()], elem: None };
	let root = lower.lower_class(&root_ctx, &root_name, &[]);
	if lower.root_wanted {
		lower.types.push((root_name.clone(), root.clone()));
	}

	// Every type the files declare, whether or not anything refers to it, so
	// that the panel and the diagram show the whole format. A type with
	// parameters is the exception: it has no meaning without its arguments and
	// exists only as the copies its call sites make.
	for (i, file) in files.iter().enumerate() {
		let ctx = Ctx { stack: vec![&file.spec], names: vec![file.prefix.clone()], elem: None };
		if i > 0 {
			let name = file.prefix.clone();
			lower.ensure(&name, &ctx);
		}
		lower.ensure_declared(&ctx);
	}

	let mut template = Template::new(&file_name(&files[0].spec), root);
	let mut part = Part::new(Ty::Bytes(Expr::Lit(0)));
	for (name, ty) in lower.types.drain(..) {
		part = part.with_type(&name, ty);
	}
	for (name, ty) in part.types {
		template = template.with_type(&name, ty);
	}
	Ok(Converted { template, report: lower.report })
}

fn file_name(spec: &ClassSpec) -> String {
	spec.meta.id.clone().unwrap_or_else(|| "ksy".to_string())
}

/// Load everything `meta/imports` names, and everything those import in turn.
fn load_imports(
	files: &mut Vec<FileSpec>,
	imports: &dyn Imports,
	report: &mut Report,
) -> Result<(), KsyError> {
	let mut seen: HashSet<String> = HashSet::new();
	let mut queue: Vec<(String, String)> = Vec::new();
	for name in &files[0].spec.meta.imports {
		queue.push((files[0].spec.meta.path.clone(), name.clone()));
	}
	while let Some((path, name)) = queue.pop() {
		if !seen.insert(name.clone()) {
			continue;
		}
		let Some(text) = imports.load(&name) else {
			report.gap(
				format!("{path}/imports"),
				name.clone(),
				"the imported .ksy was not available, so the types in it are missing",
			);
			continue;
		};
		let spec = super::parse(&text)?;
		let prefix = file_name(&spec);
		for next in &spec.meta.imports {
			queue.push((spec.meta.path.clone(), next.clone()));
		}
		files.push(FileSpec { prefix, spec });
	}
	Ok(())
}

/// Where a name is looked up from: the chain of types it is written inside,
/// outermost first, and the element type while a `repeat-until` is being read.
struct Ctx<'a> {
	stack: Vec<&'a ClassSpec>,
	/// The IR name of each level. `names[0]` is the file's prefix, empty for
	/// the file being converted.
	names: Vec<String>,
	elem: Option<&'a ClassSpec>,
}

impl<'a> Ctx<'a> {
	fn here(&self) -> &'a ClassSpec {
		self.stack.last().expect("a context always has a type")
	}

	fn inner(&self, name: &str, cls: &'a ClassSpec) -> Ctx<'a> {
		let mut stack = self.stack.clone();
		let mut names = self.names.clone();
		let outer = names.last().cloned().unwrap_or_default();
		stack.push(cls);
		names.push(if outer.is_empty() { name.to_string() } else { format!("{outer}.{name}") });
		Ctx { stack, names, elem: self.elem }
	}

	/// The IR name of the innermost type.
	fn ir_name(&self) -> String {
		self.names.last().cloned().unwrap_or_default()
	}
}

/// Everything a type can be asked for by name: its parameters, its fields and
/// its instances.
fn visible(cls: &ClassSpec) -> Vec<String> {
	let mut out: Vec<String> = cls.params.iter().map(ParamSpec::name).collect();
	out.extend(cls.seq.iter().map(AttrSpec::name));
	out.extend(cls.instances.iter().map(|(n, _)| n.clone()));
	out
}

struct Lower<'a> {
	files: &'a [FileSpec],
	report: Report,
	types: Vec<(String, Ty)>,
	emitted: HashSet<String>,
	/// Monomorphised copies, keyed by the type and the arguments it was called
	/// with, so two call sites passing the same thing share one copy.
	mono: HashMap<String, String>,
	/// Which types instantiate each type, which is what decides whether a
	/// `_parent` reaches a field that is always there.
	parents: HashMap<String, Vec<String>>,
	/// How many bits into the current byte the field being lowered starts,
	/// which is what decides whether a low-bit-first field runs into the next
	/// byte. Zero everywhere but in the middle of a run of `bN` fields.
	bit_offset: u32,
	/// Instances of the type being lowered that have not been written out yet.
	/// A field naming one of these is reading forwards, which the IR cannot do.
	pending: Vec<String>,
	/// Instances of the type being lowered that could not be converted. A
	/// field naming one of these would name a field the template does not
	/// have, and fail on every file rather than in the report.
	dropped: Vec<String>,
	/// The `meta/id` of the file being converted, which is also the name of its
	/// root type. Empty when a declared type has that name already.
	root_name: String,
	/// Whether anything wrote that name. The root is the template's root
	/// regardless; a copy of it in the type table earns its place only when
	/// something refers to it.
	root_wanted: bool,
	/// True while a `valid: expr:` is being lowered, where a bare `_` is the
	/// field's own value. Nowhere else does `_` on its own mean anything a
	/// template expression can name.
	in_valid: bool,
}

impl<'a> Lower<'a> {
	// -- the type table ---------------------------------------------------

	/// Lower a declared type into the table, once.
	fn ensure(&mut self, ir_name: &str, ctx: &Ctx<'a>) {
		if !self.emitted.insert(ir_name.to_string()) {
			return;
		}
		let ty = self.lower_class(ctx, ir_name, &[]);
		self.types.push((ir_name.to_string(), ty));
	}

	/// Every type declared under this one, recursively, skipping the ones that
	/// take parameters.
	fn ensure_declared(&mut self, ctx: &Ctx<'a>) {
		let here = ctx.here();
		for (name, inner) in &here.types {
			let inner_ctx = ctx.inner(name, inner);
			if inner.params.is_empty() {
				let ir = inner_ctx.ir_name();
				self.ensure(&ir, &inner_ctx);
			}
			self.ensure_declared(&inner_ctx);
		}
	}

	/// For every `type:` reference anywhere, note which type wrote it. What a
	/// `_parent` reaches depends on this.
	fn collect_parents(&mut self) {
		let mut found: Vec<(String, String)> = Vec::new();
		for file in self.files {
			let ctx = Ctx { stack: vec![&file.spec], names: vec![file.prefix.clone()], elem: None };
			self.collect_parents_in(&ctx, &mut found);
		}
		for (child, parent) in found {
			self.parents.entry(child).or_default().push(parent);
		}
	}

	fn collect_parents_in(&self, ctx: &Ctx<'a>, out: &mut Vec<(String, String)>) {
		let here = ctx.here();
		let me = ctx.ir_name();
		let note = |ty: &TypeRef, out: &mut Vec<(String, String)>| {
			for name in referenced_types(ty) {
				if let Some((ir, _)) = self.resolve_type(ctx, &name) {
					out.push((ir, me.clone()));
				}
			}
		};
		for attr in &here.seq {
			note(&attr.ty, out);
		}
		for (_, instance) in &here.instances {
			if let InstanceSpec::Parse(p) = instance {
				note(&p.attr.ty, out);
			}
		}
		for (name, inner) in &here.types {
			self.collect_parents_in(&ctx.inner(name, inner), out);
		}
	}

	/// Find the type a `type:` string names, the way the compiler finds it:
	/// from the type it is written in, then outwards, then across the imports.
	fn resolve_type(&self, ctx: &Ctx<'a>, name: &TypeId) -> Option<(String, &'a ClassSpec)> {
		let first = name.names.first()?;
		if !name.absolute {
			for level in (0..ctx.stack.len()).rev() {
				if let Some(found) = descend(ctx.stack[level], &name.names) {
					let base = ctx.names[level].clone();
					return Some((join_name(&base, &name.names), found));
				}
				// A type may also name itself or one of its own siblings by
				// the name the level above it filed it under.
				let _ = first;
			}
		}
		// The file's own id names its root type, so a type inside it can say
		// `type: asn1_der` for another whole one of the format it is part of.
		if !self.root_name.is_empty() && *first == self.root_name {
			let root = &self.files[0].spec;
			if name.names.len() == 1 {
				return Some((self.root_name.clone(), root));
			}
			if let Some(found) = descend(root, &name.names[1..]) {
				return Some((join_name("", &name.names[1..]), found));
			}
		}
		// An imported file's own id is the name of its top-level type, so
		// `riff::chunk` is the `chunk` declared inside the file called `riff`.
		for file in self.files {
			if file.prefix.is_empty() || file.prefix != *first {
				continue;
			}
			if name.names.len() == 1 {
				return Some((file.prefix.clone(), &file.spec));
			}
			if let Some(found) = descend(&file.spec, &name.names[1..]) {
				return Some((join_name(&file.prefix, &name.names[1..]), found));
			}
		}
		for file in self.files {
			if let Some(found) = descend(&file.spec, &name.names) {
				return Some((join_name(&file.prefix, &name.names), found));
			}
		}
		None
	}

	/// The enum a name refers to, as its value table.
	fn resolve_enum(&self, ctx: &Ctx<'a>, in_type: &TypeId, name: &str) -> Option<Vec<(i128, String)>> {
		let holder: &ClassSpec = if in_type.names.is_empty() {
			// The type it is written in, then outwards.
			let mut found = None;
			for level in (0..ctx.stack.len()).rev() {
				if ctx.stack[level].enums.iter().any(|(n, _)| n == name) {
					found = Some(ctx.stack[level]);
					break;
				}
			}
			match found {
				Some(c) => c,
				None => {
					let mut across = None;
					for file in self.files {
						if file.spec.enums.iter().any(|(n, _)| n == name) {
							across = Some(&file.spec);
							break;
						}
					}
					across?
				}
			}
		} else {
			self.resolve_type(ctx, in_type)?.1
		};
		let spec = holder.enums.iter().find(|(n, _)| n == name)?;
		Some(spec.1.values.iter().map(|v| (v.value, v.name.clone())).collect())
	}

	// -- one type ---------------------------------------------------------

	/// One `.ksy` type as a structure.
	///
	/// `params` are the arguments a call site passed, already lowered. They
	/// become zero-width fields at the front, named after the parameters, so
	/// that an expression inside the type reading a parameter reads a field
	/// like any other. They are machinery: they are how the type was called,
	/// not anything the file holds.
	fn lower_class(&mut self, ctx: &Ctx<'a>, ir_name: &str, params: &[(String, Expr)]) -> Ty {
		let here = ctx.here();
		let mut names: Vec<String> = Vec::new();
		let mut tys: Vec<Ty> = Vec::new();
		let mut docs: Vec<(String, String)> = Vec::new();

		for (name, arg) in params {
			names.push(name.clone());
			tys.push(Ty::Computed(arg.clone()));
		}

		// A Kaitai instance is worked out when it is asked for, so a `seq` field
		// may read one declared below it. Nothing in the IR reads forwards, but
		// an instance takes no room where it stands, so each one is written out
		// as soon as everything it reads has been: right after the last `seq`
		// field it depends on, or before the `seq` where it depends on none.
		let plan = instance_order(here);
		let outer_pending = std::mem::take(&mut self.pending);
		self.pending = here.instances.iter().map(|(n, _)| n.clone()).collect();
		let outer_dropped = std::mem::take(&mut self.dropped);

		let mut placeable = true;
		// Kaitai reads bits with a bit position of its own and throws away
		// what is left of the current byte the moment a field that is not
		// bits comes along. Nothing in the IR does that by itself, so the
		// bits thrown away are written out as a field: without them every
		// offset after a `b3` would be wrong by five bits.
		let mut loose_bits: u32 = 0;
		let mut pads = 0;
		let mut valids: Vec<(String, Valid)> = Vec::new();
		for (slot, attr) in here.seq.iter().enumerate() {
			self.emit_instances(ctx, here, &plan, slot, &mut names, &mut tys, &mut docs);
			let name = attr.name();
			let width = bit_width(attr);
			if width.is_none() && loose_bits % 8 != 0 {
				pads += 1;
				let pad_name =
					if pads == 1 { "padding".to_string() } else { format!("padding{pads}") };
				self.report.note(
					attr.path.clone(),
					source_of(attr),
					format!(
						"Kaitai steps to the next byte here, because the fields before this one were bits; the {} bits it steps over are the `{pad_name}` field",
						8 - loose_bits % 8
					),
				);
				names.push(pad_name);
				tys.push(Ty::UInt { bits: 8 - loose_bits % 8, endian: Endian::Big });
			}
			self.bit_offset = loose_bits;
			loose_bits = match width {
				Some(w) => (loose_bits + w) % 8,
				None => 0,
			};
			if !placeable {
				self.report.gap(
					attr.path.clone(),
					source_of(attr),
					"not placed: the size of an earlier field in this type is unknown",
				);
				continue;
			}
			match self.lower_attr(ctx, attr) {
				Ok(ty) => {
					self.report.became(attr.path.clone(), source_of(attr), ty.display_name());
					if let Some(doc) = attr_doc(attr) {
						docs.push((name.clone(), doc));
					}
					if let Some(v) = self.validation(ctx, attr) {
						valids.push((name.clone(), v));
					}
					names.push(name);
					tys.push(ty);
				}
				Err(gap) => {
					self.report.gap(attr.path.clone(), source_of(attr), gap.reason);
					if let Some(ty) = gap.fallback {
						names.push(name);
						tys.push(ty);
					}
					placeable = gap.placeable;
				}
			}
		}

		self.bit_offset = 0;
		self.emit_instances(ctx, here, &plan, here.seq.len(), &mut names, &mut tys, &mut docs);

		self.pending = outer_pending;
		self.dropped = outer_dropped;
		let fields: Vec<(&str, Ty)> =
			names.iter().map(String::as_str).zip(tys.into_iter()).collect();
		let mut ty = Ty::structure(&struct_name(ir_name, here), fields);
		let mut machinery: Vec<&str> = params.iter().map(|(n, _)| n.as_str()).collect();
		machinery.extend(names.iter().filter(|n| n.starts_with("padding")).map(String::as_str));
		if !machinery.is_empty() {
			ty = ty.machinery(&machinery);
		}
		for (field, doc) in &docs {
			ty = ty.field_doc(field, doc);
		}
		for (field, valid) in valids {
			ty = ty.field_valid(&field, valid);
		}
		if let Some(doc) = class_doc(here) {
			ty = ty.doc(&doc);
		}
		self.apply_representation(ctx, here, ty)
	}

	/// Write out the instances whose turn it is: the ones `plan` puts after
	/// this many fields of the `seq`, in the order they read each other.
	#[allow(clippy::too_many_arguments)]
	fn emit_instances(
		&mut self,
		ctx: &Ctx<'a>,
		here: &'a ClassSpec,
		plan: &[Vec<usize>],
		slot: usize,
		names: &mut Vec<String>,
		tys: &mut Vec<Ty>,
		docs: &mut Vec<(String, String)>,
	) {
		let Some(here_now) = plan.get(slot) else { return };
		let saved = self.bit_offset;
		self.bit_offset = 0;
		for i in here_now {
			let (name, instance) = &here.instances[*i];
			self.pending.retain(|n| n != name);
			match self.lower_instance(ctx, instance) {
				Ok(ty) => {
					self.report.became(
						instance.path().to_string(),
						instance_source(instance),
						ty.display_name(),
					);
					if let Some(doc) = &instance.doc().summary {
						docs.push((name.clone(), doc.to_string()));
					}
					names.push(name.clone());
					tys.push(ty);
				}
				Err(gap) => {
					self.report.gap(
						instance.path().to_string(),
						instance_source(instance),
						format!("{} (the instance is dropped)", gap.reason),
					);
					self.dropped.push(name.clone());
				}
			}
		}
		self.bit_offset = saved;
	}

	/// `-webide-representation` says what one of these reads as on a single
	/// line, which is what [`StructDef::line`] holds. A representation that is
	/// one field and nothing else names the record instead.
	fn apply_representation(&mut self, _ctx: &Ctx<'a>, cls: &ClassSpec, ty: Ty) -> Ty {
		let Some((_, node)) = cls.vendor.iter().find(|(k, _)| k == "-webide-representation") else {
			return ty;
		};
		let Ok(text) = node.as_str() else { return ty };
		let path = node.path.to_string();
		let parts = match parse_representation(&text) {
			Ok(parts) => parts,
			Err(reason) => {
				// A representation with no field in it is a fixed label, and a
				// fixed label says no more than the type's own name does.
				self.report.note(path, text, reason);
				return ty;
			}
		};
		let Ty::Struct(converted) = &ty else { return ty };
		let known: Vec<String> = visible(cls);
		let mut line: Vec<(String, String, String)> = Vec::new();
		for (word, field, suffix) in parts {
			if field.contains('.') {
				self.report.note(
					path.clone(),
					text.clone(),
					format!("`{field}` reads a field inside another one, which a one-line reading cannot name; left out of the line"),
				);
				continue;
			}
			if !known.contains(&field) {
				self.report.note(
					path.clone(),
					text.clone(),
					format!("`{field}` is not a field of this type; left out of the line"),
				);
				continue;
			}
			// A field the conversion left out, which the report has as a gap.
			if !converted.has_field(&field) {
				continue;
			}
			if !suffix.is_empty() {
				self.report.note(
					path.clone(),
					text.clone(),
					format!("`{field}:{suffix}` asks for a number base the line has no way to set; the field's own reading is used"),
				);
			}
			line.push((field, word, String::new()));
		}
		if line.is_empty() {
			return ty;
		}
		if line.len() == 1 && line[0].1.is_empty() {
			// One field and no words around it: that field is the record's name.
			return match ty {
				Ty::Struct(s) => Ty::Struct(Arc::new(StructDef {
					named_by: Some(line[0].0.clone()),
					..(*s).clone()
				})),
				other => other,
			};
		}
		let borrowed: Vec<(&str, &str, &str)> =
			line.iter().map(|(f, w, q)| (f.as_str(), w.as_str(), q.as_str())).collect();
		ty.reads_as(&borrowed)
	}

	// -- one field --------------------------------------------------------

	fn lower_attr(&mut self, ctx: &Ctx<'a>, attr: &AttrSpec) -> Result<Ty, Gap> {
		let base = match self.lower_attr_base(ctx, attr) {
			Ok(ty) => ty,
			Err(gap) => {
				// The type could not be said. What stands in its place still
				// has to take up the room the field takes, or nothing after it
				// in the structure can be placed: a repeat multiplies it, and
				// a condition may leave it out.
				let Some(fallback) = gap.fallback else { return Err(gap) };
				if !gap.placeable {
					return Err(Gap { reason: gap.reason, fallback: Some(fallback), placeable: false });
				}
				let ty = match self.apply_repeat(ctx, attr, fallback) {
					Ok(ty) => ty,
					Err(inner) => {
						return Err(Gap {
							reason: gap.reason,
							fallback: inner.fallback,
							placeable: false,
						});
					}
				};
				let ty = match (&attr.if_expr, self.condition(ctx, attr)) {
					(None, _) => ty,
					(Some(_), Some(cond)) => Ty::when(cond, ty),
					(Some(_), None) => {
						return Err(Gap { reason: gap.reason, fallback: Some(ty), placeable: false });
					}
				};
				return Err(Gap { reason: gap.reason, fallback: Some(ty), placeable: true });
			}
		};
		let mut ty = self.apply_enum(ctx, attr, base)?;
		ty = self.apply_repeat(ctx, attr, ty)?;
		if let Some(cond) = &attr.if_expr {
			let cond = self
				.lower_expr(ctx, &attr.path, cond)
				.map_err(|r| Gap::keeping(format!("`if`: {r}"), ty.clone()))?;
			ty = Ty::when(cond, ty);
		}
		Ok(ty)
	}

	fn condition(&mut self, ctx: &Ctx<'a>, attr: &AttrSpec) -> Option<Expr> {
		let cond = attr.if_expr.as_ref()?;
		self.lower_expr(ctx, &attr.path, cond).ok()
	}

	/// The field's own type, before a repeat or a condition is put round it.
	/// A type that could not be said falls back to bytes of whatever length is
	/// still known, so that the fields after it keep their places.
	fn lower_attr_base(&mut self, ctx: &Ctx<'a>, attr: &AttrSpec) -> Result<Ty, Gap> {
		match self.lower_attr_base_inner(ctx, attr) {
			Ok(ty) => Ok(ty),
			Err(gap) if !gap.placeable => match self.known_length(ctx, attr) {
				Some(len) => Err(Gap::bytes(gap.reason, len)),
				None => Err(gap),
			},
			Err(gap) => Err(gap),
		}
	}

	/// How long the field is, where the `.ksy` says so outright: a `size`, a
	/// `size-eos`, or the width the type has by being that type.
	fn known_length(&mut self, ctx: &Ctx<'a>, attr: &AttrSpec) -> Option<Expr> {
		if let Some(bytes) = &attr.contents {
			return Some(Expr::Lit(bytes.len() as i128));
		}
		match &attr.ty {
			TypeRef::Bytes { source }
			| TypeRef::Str { source, .. }
			| TypeRef::UserFromBytes { source, .. } => self.byte_length(ctx, attr, source),
			TypeRef::Int { width, .. } | TypeRef::Float { width, .. } => {
				Some(Expr::Lit(i128::from(*width)))
			}
			TypeRef::Switch(_) => attr
				.size
				.as_ref()
				.and_then(|e| self.lower_expr(ctx, &attr.path, e).ok())
				.or(if attr.size_eos { Some(Expr::Remaining) } else { None }),
			TypeRef::Bits { .. } | TypeRef::User { .. } => None,
		}
	}

	fn lower_attr_base_inner(&mut self, ctx: &Ctx<'a>, attr: &AttrSpec) -> Result<Ty, Gap> {
		if let Some(bytes) = &attr.contents {
			return Ok(Ty::magic(bytes));
		}
		if let Some(ValidSpec::Eq(KExpr::List(items))) = &attr.valid {
			if let Some(bytes) = byte_list(items) {
				if matches!(attr.ty, TypeRef::Bytes { .. }) {
					return Ok(Ty::magic(&bytes));
				}
			}
		}
		match &attr.ty {
			TypeRef::Bytes { source } => {
				// Padding and a terminator take bytes off the *value* while
				// leaving the field the same length. The IR can say that of
				// text and not of raw bytes, so the field covers the right
				// bytes and its value holds what Kaitai would have dropped.
				if attr.pad_right.is_some() || (attr.terminator.is_some() && !matches!(source, ByteSource::Terminated)) {
					let what = if attr.pad_right.is_some() { "`pad-right`" } else { "`terminator`" };
					let len = self.byte_length(ctx, attr, source);
					return Err(Gap {
						reason: format!(
							"`{what}` on a byte field is not applied: a template strips padding and terminators from text only, so the value keeps those bytes"
						),
						fallback: len.map(Ty::Bytes),
						placeable: true,
					});
				}
				let inner = |len: Expr| Ty::Bytes(len);
				self.from_bytes(ctx, attr, source, inner, "bytes")
			}
			TypeRef::Int { signed, width, endian } => {
				let endian = self.fixed_endian(*endian, *width == 1)?;
				let bits = u32::from(*width) * 8;
				Ok(if *signed { Ty::Int { bits, endian } } else { Ty::UInt { bits, endian } })
			}
			TypeRef::Float { width, endian } => {
				let endian = self.fixed_endian(*endian, false)?;
				Ok(if *width == 4 { Ty::F32(endian) } else { Ty::F64(endian) })
			}
			// A `bN` field is bits packed into a byte, and `Endian` at
			// sub-byte widths says which end of the byte they are taken from:
			// `Big` is MSB-first and `Little` LSB-first (see `template::Endian`).
			// Kaitai's `bit-endian: be` packs from the most significant bit and
			// `le` from the least, so the two words mean the same thing and the
			// mapping is the identity. `meta/endian` has no say in it.
			TypeRef::Bits { width, endian } => Ok(Ty::UInt { bits: *width, endian: *endian }),
			TypeRef::Str { zero_terminated, encoding, source } => {
				self.lower_str(ctx, attr, *zero_terminated, encoding, source)
			}
			TypeRef::User { name, args } => {
				let named = self.user_type(ctx, attr, name, args)?;
				Ok(named)
			}
			TypeRef::UserFromBytes { name, args, source } => {
				let named = self.user_type(ctx, attr, name, args)?;
				self.from_bytes(ctx, attr, source, move |len| Ty::sized(len, named.clone()), "a type")
			}
			TypeRef::Switch(switch) => self.lower_switch(ctx, attr, switch),
		}
	}

	/// Put a length round something read out of a run of bytes, and unpack the
	/// run first where `process` says to.
	fn from_bytes(
		&mut self,
		ctx: &Ctx<'a>,
		attr: &AttrSpec,
		source: &ByteSource,
		build: impl Fn(Expr) -> Ty,
		what: &str,
	) -> Result<Ty, Gap> {
		let len = match source {
			ByteSource::Limit(e) => self
				.lower_expr(ctx, &attr.path, e)
				.map_err(|r| Gap::unplaceable(format!("`size`: {r}")))?,
			ByteSource::Eos => Expr::Remaining,
			ByteSource::Terminated => {
				return Err(Gap::unplaceable(format!(
					"{what} ends at a terminator rather than a length, which a template cannot say of bytes"
				)));
			}
		};
		match &attr.process {
			None => Ok(build(len)),
			Some(ProcessSpec::Zlib) => {
				// The length is the packed run's; what is read inside it is
				// read over the bytes that come out.
				let inner = build(Expr::Remaining);
				Ok(Ty::decoded(len, Codec::Zlib, inner))
			}
			Some(other) => Err(Gap::bytes(
				format!("`process: {}` is not a codec templates have", process_name(other)),
				len,
			)),
		}
	}

	fn lower_str(
		&mut self,
		ctx: &Ctx<'a>,
		attr: &AttrSpec,
		zero_terminated: bool,
		encoding: &str,
		source: &ByteSource,
	) -> Result<Ty, Gap> {
		let Some(enc) = map_encoding(encoding) else {
			let len = self.byte_length(ctx, attr, source);
			return Err(Gap {
				reason: format!("`encoding: {encoding}` is not an encoding templates can read"),
				fallback: len.map(Ty::Bytes),
				placeable: true,
			});
		};
		if attr.include {
			return Err(Gap::unplaceable(
				"`include: true` keeps the terminator in the value, which a template cannot say"
					.to_string(),
			));
		}
		let terminator = attr.terminator.clone();
		if let Some(term) = &terminator {
			if term.len() > 1 {
				return Err(Gap::unplaceable(format!(
					"a {}-byte terminator; a template text field ends at a one-byte terminator",
					term.len()
				)));
			}
		}
		let end = terminator.as_ref().and_then(|t| t.first().copied());
		let or_end = !attr.eos_error;
		let len = match (source, end) {
			(ByteSource::Terminated, Some(end)) => StrLen::Terminated { end, or_end },
			(ByteSource::Limit(e), _) => {
				let size = self
					.lower_expr(ctx, &attr.path, e)
					.map_err(|r| Gap::unplaceable(format!("`size`: {r}")))?;
				match (attr.pad_right, end) {
					(Some(pad), _) => StrLen::Padded { size, pad },
					// A sized `strz` is a string inside a fixed run: what is
					// past the terminator is the format's padding.
					(None, Some(0)) if zero_terminated => StrLen::Padded { size, pad: 0 },
					_ => StrLen::Fixed(size),
				}
			}
			(ByteSource::Eos, _) => match attr.pad_right {
				Some(pad) => StrLen::Padded { size: Expr::Remaining, pad },
				None => StrLen::Fixed(Expr::Remaining),
			},
			(ByteSource::Terminated, None) => {
				return Err(Gap::unplaceable(
					"a text field with no size and no terminator".to_string(),
				));
			}
		};
		Ok(Ty::text(len, enc))
	}

	/// A reference to a type the file declares, monomorphised where the call
	/// passes arguments.
	fn user_type(
		&mut self,
		ctx: &Ctx<'a>,
		attr: &AttrSpec,
		name: &TypeId,
		args: &[KExpr],
	) -> Result<Ty, Gap> {
		let Some((ir, cls)) = self.resolve_type(ctx, name) else {
			return Err(Gap::sized(format!("no type named `{name}` is in scope")));
		};
		if args.is_empty() && cls.params.is_empty() {
			if ir == self.root_name {
				self.root_wanted = true;
			}
			self.ensure_type_named(&ir, cls);
			return Ok(Ty::Named(ir.into()));
		}
		if args.len() != cls.params.len() {
			return Err(Gap::sized(format!(
				"`{name}` takes {} arguments and the call passes {}",
				cls.params.len(),
				args.len()
			)));
		}
		// A parameter that shadows something the type could otherwise read
		// would change what every expression inside it means, so the copy is
		// refused rather than made wrong.
		let inside = visible(cls);
		for param in &cls.params {
			let pname = param.name();
			if inside.iter().filter(|n| **n == pname).count() > 1 {
				return Err(Gap::sized(format!(
					"the parameter `{pname}` of `{name}` has the same name as a field of it"
				)));
			}
		}
		let mut lowered = Vec::new();
		for (param, arg) in cls.params.iter().zip(args) {
			let e = self
				.lower_expr(ctx, &attr.path, arg)
				.map_err(|r| Gap::sized(format!("argument `{}` of `{name}`: {r}", param.name())))?;
			lowered.push((param.name(), e));
		}
		let key = format!("{ir}({:?})", lowered.iter().map(|(_, e)| e).collect::<Vec<_>>());
		if let Some(existing) = self.mono.get(&key) {
			return Ok(Ty::Named(existing.as_str().into()));
		}
		let written: Vec<String> = args.iter().map(ToString::to_string).collect();
		let mut copy = format!("{ir}({})", written.join(", "));
		let mut n = 2;
		while self.emitted.contains(&copy) {
			copy = format!("{ir}({})~{n}", written.join(", "));
			n += 1;
		}
		self.mono.insert(key, copy.clone());
		self.emitted.insert(copy.clone());
		let Some(target) = self.ctx_for(&ir, cls) else {
			return Err(Gap::sized(format!("`{name}` could not be placed in its own file")));
		};
		let ty = self.lower_class(&target, &copy, &lowered);
		self.types.push((copy.clone(), ty));
		Ok(Ty::Named(copy.into()))
	}

	/// Lower a type by its IR name, if nothing has yet.
	fn ensure_type_named(&mut self, ir: &str, cls: &'a ClassSpec) {
		if self.emitted.contains(ir) {
			return;
		}
		if let Some(ctx) = self.ctx_for(ir, cls) {
			self.ensure(ir, &ctx);
		}
	}

	/// Rebuild the scope a type sits in from its IR name, which is the chain of
	/// names it is nested under.
	fn ctx_for(&self, ir: &str, cls: &'a ClassSpec) -> Option<Ctx<'a>> {
		// The root of the file being converted is named after the file and
		// nested under nothing, so its scope is not a path to walk.
		if !self.root_name.is_empty() && ir == self.root_name {
			let root = &self.files[0].spec;
			return Some(Ctx { stack: vec![root], names: vec![String::new()], elem: None });
		}
		for file in self.files {
			let rest = if file.prefix.is_empty() {
				Some(ir)
			} else if ir == file.prefix {
				Some("")
			} else {
				ir.strip_prefix(&format!("{}.", file.prefix))
			};
			let Some(rest) = rest else { continue };
			let mut stack: Vec<&'a ClassSpec> = vec![&file.spec];
			let mut names = vec![file.prefix.clone()];
			let mut here = &file.spec;
			let mut ok = true;
			if !rest.is_empty() {
				for part in rest.split('.') {
					match here.types.iter().find(|(n, _)| n == part) {
						Some((_, inner)) => {
							here = inner;
							stack.push(inner);
							let outer = names.last().cloned().unwrap_or_default();
							names.push(if outer.is_empty() {
								part.to_string()
							} else {
								format!("{outer}.{part}")
							});
						}
						None => {
							ok = false;
							break;
						}
					}
				}
			}
			if ok && std::ptr::eq(here, cls) {
				return Some(Ctx { stack, names, elem: None });
			}
		}
		None
	}

	fn lower_switch(
		&mut self,
		ctx: &Ctx<'a>,
		attr: &AttrSpec,
		switch: &super::spec::SwitchSpec,
	) -> Result<Ty, Gap> {
		let on = self
			.lower_expr(ctx, &attr.path, &switch.on)
			.map_err(|r| Gap::sized(format!("`switch-on`: {r}")))?;
		let mut ints: Vec<(i128, Ty)> = Vec::new();
		let mut texts: Vec<(String, Ty)> = Vec::new();
		let mut default: Option<Ty> = None;
		for case in &switch.cases {
			let case_attr = AttrSpec { ty: case.ty.clone(), ..attr.clone() };
			let ty = match self.lower_attr_base(ctx, &case_attr) {
				Ok(ty) => ty,
				Err(gap) => {
					return Err(Gap::sized(format!("case `{}`: {}", case.key_text, gap.reason)));
				}
			};
			if case.is_else() {
				default = Some(ty);
				continue;
			}
			match &case.key {
				KExpr::IntNum(n) => ints.push((*n, ty)),
				KExpr::Bool(b) => ints.push((i128::from(*b), ty)),
				KExpr::EnumByLabel { enum_name, label, in_type } => {
					match self.enum_value(ctx, in_type, enum_name, label) {
						Some(v) => ints.push((v, ty)),
						None => {
							return Err(Gap::sized(format!(
								"case `{}` names an enum member that is not in scope",
								case.key_text
							)));
						}
					}
				}
				KExpr::Str(s) => texts.push((s.clone(), ty)),
				KExpr::List(items) => match byte_list(items) {
					Some(bytes) if bytes.len() <= 16 => {
						self.report.note(
							case.path.clone(),
							case.key_text.clone(),
							"the case is those bytes read as one big-endian number, which is what the field they are compared with reads as".to_string(),
						);
						ints.push((be_int(&bytes), ty));
					}
					_ => {
						return Err(Gap::sized(format!(
							"case `{}` is a byte array, which a switch cannot compare",
							case.key_text
						)));
					}
				},
				other => {
					return Err(Gap::sized(format!(
						"case `{}` is not a value a switch can take: {other}",
						case.key_text
					)));
				}
			}
		}
		if !ints.is_empty() && !texts.is_empty() {
			return Err(Gap::sized(
				"the cases mix numbers and text, and a switch reads one or the other".to_string(),
			));
		}
		let default = match default {
			Some(ty) => ty,
			None => {
				self.report.note(
					attr.path.clone(),
					source_of(attr),
					"no default case, so a value none of the cases name reads as nothing"
						.to_string(),
				);
				Ty::Bytes(Expr::Lit(0))
			}
		};
		if !texts.is_empty() {
			let cases: Vec<(&str, Ty)> =
				texts.iter().map(|(k, t)| (k.as_str(), t.clone())).collect();
			return Ok(Ty::matches(on, cases, default));
		}
		Ok(Ty::switch(on, ints, default))
	}

	fn apply_enum(&mut self, ctx: &Ctx<'a>, attr: &AttrSpec, ty: Ty) -> Result<Ty, Gap> {
		let Some(name) = &attr.enum_ref else { return Ok(ty) };
		let id = TypeId::plain(name.split("::").map(str::to_string).collect());
		let bare = id.names.last().cloned().unwrap_or_default();
		let holder = TypeId::plain(id.names[..id.names.len() - 1].to_vec());
		let Some(cases) = self.resolve_enum(ctx, &holder, &bare) else {
			return Err(Gap::keeping(format!("no enum named `{name}` is in scope"), ty));
		};
		let borrowed: Vec<(i128, &str)> = cases.iter().map(|(v, n)| (*v, n.as_str())).collect();
		let mut out = Ty::enumeration(&bare, ty, &borrowed);
		if let Some(spec) = self.enum_spec(ctx, &holder, &bare) {
			for value in &spec {
				if let Some(doc) = &value.1 {
					out = out.enum_doc(value.0, doc);
				}
			}
		}
		Ok(out)
	}

	/// The docs written beside an enum's members, if any.
	fn enum_spec(
		&self,
		ctx: &Ctx<'a>,
		in_type: &TypeId,
		name: &str,
	) -> Option<Vec<(i128, Option<String>)>> {
		let holder: &ClassSpec = if in_type.names.is_empty() {
			let mut found = None;
			for level in (0..ctx.stack.len()).rev() {
				if ctx.stack[level].enums.iter().any(|(n, _)| n == name) {
					found = Some(ctx.stack[level]);
					break;
				}
			}
			match found {
				Some(c) => c,
				None => self.files.iter().find(|f| f.spec.enums.iter().any(|(n, _)| n == name)).map(|f| &f.spec)?,
			}
		} else {
			self.resolve_type(ctx, in_type)?.1
		};
		let spec = holder.enums.iter().find(|(n, _)| n == name)?;
		Some(spec.1.values.iter().map(|v| (v.value, v.doc.summary.clone())).collect())
	}

	fn apply_repeat(&mut self, ctx: &Ctx<'a>, attr: &AttrSpec, ty: Ty) -> Result<Ty, Gap> {
		match &attr.repeat {
			RepeatSpec::No => Ok(ty),
			RepeatSpec::Eos => Ok(Ty::repeat(ty, Until::End)),
			RepeatSpec::Expr(e) => {
				let count = self
					.lower_expr(ctx, &attr.path, e)
					.map_err(|r| Gap::keeping(format!("`repeat-expr`: {r}"), ty.clone()))?;
				Ok(Ty::array(ty, count))
			}
			RepeatSpec::Until(e) => {
				let until = self
					.lower_until(ctx, attr, e)
					.map_err(|r| Gap::keeping(format!("`repeat-until`: {r}"), ty.clone()))?;
				Ok(Ty::repeat(ty, until))
			}
		}
	}

	/// What ends a `repeat: until` run.
	fn lower_until(
		&mut self,
		ctx: &Ctx<'a>,
		attr: &AttrSpec,
		e: &KExpr,
	) -> Result<Until, String> {
		// `_io.eof` is the run filling its container, which is what
		// `Until::End` says and says better.
		if let KExpr::Attribute { value, attr: name } = e {
			if matches!(&**value, KExpr::Name(n) if n == "_io") && name == "eof" {
				return Ok(Until::End);
			}
		}
		// `_.field == literal` is one field against one fixed thing, which the
		// IR has a shape for and shows as the fact it is.
		if let KExpr::Compare { left, op: CmpOp::Eq, right } = e {
			if let KExpr::Attribute { value, attr: field } = &**left {
				if matches!(&**value, KExpr::Name(n) if n == "_") {
					let value = match &**right {
						KExpr::IntNum(n) => Some(*n),
						KExpr::Bool(b) => Some(i128::from(*b)),
						KExpr::EnumByLabel { enum_name, label, in_type } => {
							self.enum_value(ctx, in_type, enum_name, label)
						}
						_ => None,
					};
					if let Some(value) = value {
						return Ok(Until::FieldValue { field: field.clone(), value });
					}
				}
			}
		}
		let elem = self.element_class(ctx, attr);
		let inner = Ctx { stack: ctx.stack.clone(), names: ctx.names.clone(), elem };
		Ok(Until::Cond(self.lower_expr(&inner, &attr.path, e)?))
	}

	/// The type one element of a repeating field has, so that `_.field` inside
	/// a `repeat-until` can be checked.
	fn element_class(&self, ctx: &Ctx<'a>, attr: &AttrSpec) -> Option<&'a ClassSpec> {
		let name = match &attr.ty {
			TypeRef::User { name, .. } | TypeRef::UserFromBytes { name, .. } => name,
			_ => return None,
		};
		self.resolve_type(ctx, name).map(|(_, cls)| cls)
	}

	/// A field's `valid:` as a constraint the IR carries, or nothing and a note
	/// saying why it could not be one.
	///
	/// `ValidSpec` and [`Valid`] were written to mirror each other case for
	/// case, so most of this is lowering the expressions inside. The two that
	/// come back as nothing are not losses: a `contents:` field is already a
	/// magic number, which is the same check said in the type, and
	/// `valid: [bytes]` on a bytes field becomes one too.
	fn validation(&mut self, ctx: &Ctx<'a>, attr: &AttrSpec) -> Option<Valid> {
		let spec = attr.valid.as_ref()?;
		if attr.contents.is_some() {
			// Already a `Magic`, which is the check.
			return None;
		}
		if matches!(spec, ValidSpec::Eq(KExpr::List(items)) if byte_list(items).is_some())
			&& matches!(attr.ty, TypeRef::Bytes { .. })
		{
			return None;
		}
		let path = format!("{}/valid", attr.path);
		// A bound that compares numbers needs a number to compare. Kaitai
		// writes `valid` on runs of bytes, on text and on user types as well,
		// where it compares whole values, and the IR has no expression for
		// that: lowered anyway, a `valid: 7` on a twenty-byte field would rule
		// out every file. `expr` and `in-enum` do not compare, so they pass.
		let compares = !matches!(spec, ValidSpec::Expr(_) | ValidSpec::InEnum);
		let numeric = matches!(
			attr.ty,
			TypeRef::Int { .. } | TypeRef::Float { .. } | TypeRef::Bits { .. }
		);
		if compares && !numeric {
			self.report.note(
				path,
				source_of(attr),
				"`valid` is not carried over: it compares a value that is not a number, which a template expression cannot say; the field is read the same and left unchecked"
					.to_string(),
			);
			return None;
		}
		let lowered = match spec {
			ValidSpec::Eq(e) => self.lower_expr(ctx, &path, e).map(Valid::Eq),
			ValidSpec::Min(e) => self.lower_expr(ctx, &path, e).map(Valid::Min),
			ValidSpec::Max(e) => self.lower_expr(ctx, &path, e).map(Valid::Max),
			ValidSpec::Range { min, max } => {
				match (self.lower_expr(ctx, &path, min), self.lower_expr(ctx, &path, max)) {
					(Ok(min), Ok(max)) => Ok(Valid::Range { min, max }),
					(Err(why), _) | (_, Err(why)) => Err(why),
				}
			}
			// All of them or none: a set missing one of its members would rule
			// out a value the format allows, which is the shape of answer this
			// must never give.
			ValidSpec::AnyOf(items) => {
				let mut out = Vec::with_capacity(items.len());
				let mut stopped = None;
				for e in items {
					match self.lower_expr(ctx, &path, e) {
						Ok(e) => out.push(e),
						Err(why) => {
							stopped = Some(why);
							break;
						}
					}
				}
				match stopped {
					Some(why) => Err(why),
					None => Ok(Valid::AnyOf(out)),
				}
			}
			// The enum is what the field is read as, and a field read as
			// something else has no enum to be named in. `in-enum` there is
			// the `.ksy` saying something it cannot mean.
			ValidSpec::InEnum => match attr.enum_ref.is_some() {
				true => Ok(Valid::InEnum),
				false => Err("`in-enum` is on a field that is not read as an enum".to_string()),
			},
			// The one place a bare `_` is a value: the field's own. See
			// `Lower::in_valid`.
			ValidSpec::Expr(e) => {
				self.in_valid = true;
				let lowered = self.lower_expr(ctx, &path, e);
				self.in_valid = false;
				lowered.map(|expr| Valid::Expr { expr, msg: None })
			}
		};
		match lowered {
			Ok(v) => Some(v),
			Err(why) => {
				self.report.note(
					path,
					source_of(attr),
					format!("`valid` is not carried over: {why}; the field is read the same and left unchecked"),
				);
				None
			}
		}
	}

	// -- instances --------------------------------------------------------

	fn lower_instance(&mut self, ctx: &Ctx<'a>, instance: &'a InstanceSpec) -> Result<Ty, Gap> {
		match instance {
			InstanceSpec::Value(v) => {
				if let Some(reason) = not_an_integer(&v.value) {
					return Err(Gap::dropped(reason));
				}
				let e = self
					.lower_expr(ctx, &v.path, &v.value)
					.map_err(|r| Gap::dropped(format!("`value`: {r}")))?;
				// An instance that names a text field is text: what a switch
				// on it compares, and what the panel shows.
				let text = matches!(self.landing(ctx, &v.value, 0).0, Some(attr) if matches!(attr.ty, TypeRef::Str { .. }));
				let mut ty = if text { Ty::ComputedText(e) } else { Ty::Computed(e) };
				if let Some(name) = &v.enum_ref {
					let id = TypeId::plain(name.split("::").map(str::to_string).collect());
					let bare = id.names.last().cloned().unwrap_or_default();
					let holder = TypeId::plain(id.names[..id.names.len() - 1].to_vec());
					let Some(cases) = self.resolve_enum(ctx, &holder, &bare) else {
						return Err(Gap::dropped(format!("no enum named `{name}` is in scope")));
					};
					let borrowed: Vec<(i128, &str)> =
						cases.iter().map(|(v, n)| (*v, n.as_str())).collect();
					ty = Ty::enumeration(&bare, ty, &borrowed);
				}
				if let Some(cond) = &v.if_expr {
					let cond = self
						.lower_expr(ctx, &v.path, cond)
						.map_err(|r| Gap::dropped(format!("`if`: {r}")))?;
					ty = Ty::when(cond, ty);
				}
				Ok(ty)
			}
			InstanceSpec::Parse(p) => {
				// A constraint on an instance stays a note. An instance is
				// written into the structure as a field of its own, wherever
				// the plan put it, and the name to hang one on is settled
				// there rather than here.
				if p.attr.valid.is_some() {
					self.report.note(
						format!("{}/valid", p.attr.path),
						source_of(&p.attr),
						"`valid` on an instance is not carried over; the field is read the same and left unchecked"
							.to_string(),
					);
				}
				let inner = self.lower_attr(ctx, &p.attr).map_err(|g| Gap::dropped(g.reason))?;
				let Some(pos) = &p.pos else {
					// No `pos`: the field is read where it stands, which for
					// something outside `seq` is nowhere the IR can put it.
					return Err(Gap::dropped(
						"an instance with no `pos` has no place in the file a template can name"
							.to_string(),
					));
				};
				let at = self
					.lower_expr(ctx, &p.path, pos)
					.map_err(|r| Gap::dropped(format!("`pos`: {r}")))?;
				let anchor = self.anchor_for(p.io.as_ref())?;
				let inner = match &p.attr.if_expr {
					// The condition already wrapped the inner type; keep the
					// `At` inside it so an absent field is placed nowhere.
					Some(_) => inner,
					None => inner,
				};
				Ok(Ty::At { anchor, at, inner: Box::new(inner) })
			}
		}
	}

	/// Which stream an instance's `pos` counts from.
	fn anchor_for(&self, io: Option<&KExpr>) -> Result<Anchor, Gap> {
		let Some(io) = io else { return Ok(Anchor::Window) };
		match io {
			KExpr::Name(n) if n == "_io" => Ok(Anchor::Window),
			KExpr::Attribute { value, attr } if attr == "_io" => match &**value {
				KExpr::Name(n) if n == "_root" => Ok(Anchor::File),
				// `_parent._io` is the window round the type that placed this
				// one. The IR's `Window` is the window round this field, and
				// the two are the same only when nothing between them opens a
				// window of its own, which nothing here can check.
				other => Err(Gap::dropped(format!(
					"`io: {other}._io` reads inside another field's stream; a template can anchor only on its own window or the whole file"
				))),
			},
			other => {
				Err(Gap::dropped(format!("`io: {other}` is not a stream a template can anchor on")))
			}
		}
	}

	// -- helpers ----------------------------------------------------------

	fn fixed_endian(&self, endian: Option<Endian>, one_byte: bool) -> Result<Endian, Gap> {
		match endian {
			Some(e) => Ok(e),
			None if one_byte => Ok(Endian::Big),
			None => Err(Gap::unplaceable(
				"the byte order is chosen while the file is read (`endian: switch-on`), which a template cannot do"
					.to_string(),
			)),
		}
	}

	/// The field's length in bytes, where it has one that lowers.
	fn byte_length(
		&mut self,
		ctx: &Ctx<'a>,
		attr: &AttrSpec,
		source: &ByteSource,
	) -> Option<Expr> {
		match source {
			ByteSource::Limit(e) => self.lower_expr(ctx, &attr.path, e).ok(),
			ByteSource::Eos => Some(Expr::Remaining),
			ByteSource::Terminated => None,
		}
	}

	fn enum_value(
		&self,
		ctx: &Ctx<'a>,
		in_type: &TypeId,
		enum_name: &str,
		label: &str,
	) -> Option<i128> {
		let cases = self.resolve_enum(ctx, in_type, enum_name)?;
		cases.iter().find(|(_, n)| n == label).map(|(v, _)| *v)
	}
}

// ---------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------

impl<'a> Lower<'a> {
	/// One `.ksy` expression as an IR expression, or why it cannot be one.
	fn lower_expr(&mut self, ctx: &Ctx<'a>, path: &str, e: &KExpr) -> Result<Expr, String> {
		match e {
			KExpr::IntNum(n) => Ok(Expr::Lit(*n)),
			KExpr::Bool(b) => Ok(Expr::Lit(i128::from(*b))),
			KExpr::FloatNum(n) => Err(format!("`{n}` is a floating-point number; template expressions are integers only")),
			KExpr::Str(s) => Err(format!("`{s}` is text; template expressions are integers only")),
			KExpr::InterpolatedStr(_) => {
				Err("an interpolated string; template expressions are integers only".to_string())
			}
			KExpr::List(_) => Err("a list; template expressions are integers only".to_string()),
			KExpr::EnumByLabel { enum_name, label, in_type } => {
				match self.enum_value(ctx, in_type, enum_name, label) {
					Some(v) => Ok(Expr::Lit(v)),
					None => Err(format!("`{enum_name}::{label}` names no enum member in scope")),
				}
			}
			KExpr::UnaryOp { op, operand } => {
				let inner = self.lower_expr(ctx, path, operand)?;
				match op {
					UnaryOp::Minus => Ok(Expr::Lit(0).sub(inner)),
					UnaryOp::Not => Ok(inner.negate()),
					UnaryOp::Invert => {
						Err("`~` (bitwise complement) is not an operator templates have".to_string())
					}
				}
			}
			KExpr::BinOp { left, op, right } => {
				let l = self.lower_expr(ctx, path, left)?;
				let r = self.lower_expr(ctx, path, right)?;
				Ok(match op {
					BinOp::Add => l.add(r),
					BinOp::Sub => l.sub(r),
					BinOp::Mult => l.mul(r),
					BinOp::Div => l.div(r),
					// Kaitai's `%` takes the sign of the divisor, which is
					// what `Expr::Mod` is.
					BinOp::Mod => l.modulo(r),
					BinOp::LShift => l.shl(r),
					BinOp::RShift => l.shr(r),
					BinOp::BitAnd => l.and(r),
					BinOp::BitOr => {
						return Err("`|` (bitwise or) is not an operator templates have; their `or else` answers a different question".to_string());
					}
					BinOp::BitXor => {
						return Err("`^` (bitwise exclusive or) is not an operator templates have".to_string());
					}
				})
			}
			KExpr::Compare { left, op, right } => self.lower_compare(ctx, path, left, *op, right),
			KExpr::BoolOp { op, values } => {
				let mut out: Option<Expr> = None;
				for value in values {
					let e = self.lower_expr(ctx, path, value)?;
					out = Some(match out {
						None => e,
						Some(acc) => match op {
							BoolOp::And => acc.both(e),
							BoolOp::Or => acc.either(e),
						},
					});
				}
				out.ok_or_else(|| "an empty boolean expression".to_string())
			}
			KExpr::IfExp { condition, if_true, if_false } => {
				let when = self.lower_expr(ctx, path, condition)?;
				let then = self.lower_expr(ctx, path, if_true)?;
				let otherwise = self.lower_expr(ctx, path, if_false)?;
				Ok(Expr::cond(when, then, otherwise))
			}
			KExpr::ByteSizeOfType(t) => match self.static_ksy_bits(ctx, t) {
				Some(bits) => Ok(Expr::Lit(i128::from(bits / 8))),
				None => Err(format!("`sizeof<{t}>` asks the size of a type whose size the file decides")),
			},
			KExpr::BitSizeOfType(t) => match self.static_ksy_bits(ctx, t) {
				Some(bits) => Ok(Expr::Lit(i128::from(bits))),
				None => Err(format!("`bitsizeof<{t}>` asks the size of a type whose size the file decides")),
			},
			KExpr::Call { func, args } => self.lower_call(ctx, path, func, args),
			KExpr::Name(_) | KExpr::Attribute { .. } | KExpr::Subscript { .. } | KExpr::CastToType { .. } => {
				self.lower_chain(ctx, path, e)
			}
		}
	}

	/// A comparison, with the one place a string is allowed: against a field
	/// whose bytes are what is really being compared.
	fn lower_compare(
		&mut self,
		ctx: &Ctx<'a>,
		path: &str,
		left: &KExpr,
		op: CmpOp,
		right: &KExpr,
	) -> Result<Expr, String> {
		let literal_bytes = |e: &KExpr| -> Option<Vec<u8>> {
			match e {
				KExpr::Str(s) => Some(s.as_bytes().to_vec()),
				KExpr::List(items) => byte_list(items),
				_ => None,
			}
		};
		let note_bytes = |this: &mut Self, bytes: &[u8], written: String| -> Result<Expr, String> {
			if bytes.len() > 16 {
				return Err(format!("`{written}` is {} bytes, more than a number holds", bytes.len()));
			}
			this.report.note(
				path.to_string(),
				written,
				"compared as those bytes read as one big-endian number, which is what the field it is compared with reads as".to_string(),
			);
			Ok(Expr::Lit(be_int(bytes)))
		};
		// Past sixteen bytes there is no number to compare, so the field's
		// own bytes are compared instead.
		if matches!(op, CmpOp::Eq | CmpOp::NotEq) {
			let long = |e: &KExpr| match e {
				KExpr::List(items) => byte_list(items).filter(|b| b.len() > 16),
				_ => None,
			};
			let found = match (long(left), long(right)) {
				(Some(bytes), None) => Some((bytes, right)),
				(None, Some(bytes)) => Some((bytes, left)),
				_ => None,
			};
			if let Some((bytes, side)) = found {
				let same = self.lower_bytes_eq(ctx, path, side, &bytes)?;
				return Ok(if op == CmpOp::Eq { same } else { same.negate() });
			}
		}
		let l = match literal_bytes(left) {
			Some(bytes) => note_bytes(self, &bytes, left.to_string())?,
			None => self.lower_expr(ctx, path, left)?,
		};
		let r = match literal_bytes(right) {
			Some(bytes) => note_bytes(self, &bytes, right.to_string())?,
			None => self.lower_expr(ctx, path, right)?,
		};
		Ok(match op {
			CmpOp::Eq => l.equal_to(r),
			CmpOp::NotEq => l.not_equal(r),
			CmpOp::Lt => l.less_than(r),
			CmpOp::LtE => l.less_or_equal(r),
			CmpOp::Gt => l.greater_than(r),
			CmpOp::GtE => l.greater_or_equal(r),
		})
	}

	/// `side == [...]` for a byte array too long to read as a number: the
	/// field's bytes compared whole. Only for a field whose value is its
	/// bytes as they stand, since that is what Kaitai compares, and a
	/// `terminator`, a `pad-right` or a `process` makes the value something
	/// else.
	fn lower_bytes_eq(&mut self, ctx: &Ctx<'a>, path: &str, side: &KExpr, bytes: &[u8]) -> Result<Expr, String> {
		let plain = self.landing(ctx, side, 0).0.is_some_and(|attr| {
			matches!(attr.ty, TypeRef::Bytes { source: ByteSource::Limit(_) | ByteSource::Eos })
				&& attr.terminator.is_none()
				&& attr.pad_right.is_none()
				&& attr.process.is_none()
		});
		let field = if plain { Some(self.lower_expr(ctx, path, side)?) } else { None };
		match field {
			Some(field @ (Expr::Ref(_) | Expr::Within(_) | Expr::Elem { .. } | Expr::ElemWithin { .. })) => {
				Ok(Expr::bytes_eq(field, bytes))
			}
			_ => Err(format!(
				"`{side}` is compared with {} bytes; past 16, only a field of plain bytes can be compared (no `terminator`, `pad-right` or `process`)",
				bytes.len()
			)),
		}
	}

	/// A method call. Kaitai's expression language has no functions of its own,
	/// so this is always a method on something.
	fn lower_call(&mut self, _ctx: &Ctx<'a>, _path: &str, func: &KExpr, args: &[KExpr]) -> Result<Expr, String> {
		match func {
			KExpr::Attribute { value, attr } if attr == "to_s" => Err(format!(
				"`{value}.to_s(...)` reads bytes as text; template expressions are integers only"
			)),
			KExpr::Attribute { value, attr } => Err(format!(
				"`{value}.{attr}(...)` with {} arguments is not a method templates have",
				args.len()
			)),
			other => Err(format!("`{other}(...)` is not a call templates have")),
		}
	}

	/// How wide a `.ksy` type always is, in bits, read from the spec rather
	/// than from the IR so that asking does not lower anything.
	fn static_ksy_bits(&self, ctx: &Ctx<'a>, name: &TypeId) -> Option<u64> {
		let (_, cls) = self.resolve_type(ctx, name)?;
		let inner = self.ctx_for(&self.resolve_type(ctx, name)?.0, cls)?;
		let mut total = 0u64;
		for attr in &cls.seq {
			if !matches!(attr.repeat, RepeatSpec::No) || attr.if_expr.is_some() {
				return None;
			}
			total += self.static_attr_bits(&inner, attr)?;
		}
		Some(total)
	}

	fn static_attr_bits(&self, ctx: &Ctx<'a>, attr: &AttrSpec) -> Option<u64> {
		if let Some(bytes) = &attr.contents {
			return Some(bytes.len() as u64 * 8);
		}
		let fixed = |source: &ByteSource| match source {
			ByteSource::Limit(KExpr::IntNum(n)) => Some((*n).max(0) as u64 * 8),
			_ => None,
		};
		match &attr.ty {
			TypeRef::Bytes { source } | TypeRef::Str { source, .. } => fixed(source),
			TypeRef::Int { width, .. } | TypeRef::Float { width, .. } => Some(u64::from(*width) * 8),
			TypeRef::Bits { width, .. } => Some(u64::from(*width)),
			TypeRef::User { name, .. } => self.static_ksy_bits(ctx, name),
			TypeRef::UserFromBytes { source, .. } => fixed(source),
			TypeRef::Switch(_) => None,
		}
	}
}

/// A field the IR could not say, and what to put there instead.
struct Gap {
	reason: String,
	fallback: Option<Ty>,
	/// Whether the fields after this one in the same type can still be placed.
	placeable: bool,
}

impl Gap {
	/// The type was expressed and something round it was not, so the field
	/// keeps what did lower.
	fn keeping(reason: String, ty: Ty) -> Gap {
		Gap { reason, fallback: Some(ty), placeable: true }
	}
	/// The field is bytes of a known length.
	fn bytes(reason: String, len: Expr) -> Gap {
		Gap { reason, fallback: Some(Ty::Bytes(len)), placeable: true }
	}
	/// The field takes whatever room is left, so nothing after it is placed.
	fn unplaceable(reason: String) -> Gap {
		Gap { reason, fallback: Some(Ty::Bytes(Expr::Remaining)), placeable: false }
	}
	/// A reference the IR cannot make; the field is bytes only if the caller
	/// knows a length, which for a bare type reference it does not.
	fn sized(reason: String) -> Gap {
		Gap { reason, fallback: Some(Ty::Bytes(Expr::Remaining)), placeable: false }
	}
	/// Nothing is emitted at all, which only an instance can afford.
	fn dropped(reason: String) -> Gap {
		Gap { reason, fallback: None, placeable: true }
	}
}

/// Walk down `names` from `cls`, following the `types` map.
fn descend<'a>(cls: &'a ClassSpec, names: &[String]) -> Option<&'a ClassSpec> {
	let mut here = cls;
	for name in names {
		here = &here.types.iter().find(|(n, _)| n == name)?.1;
	}
	Some(here)
}

fn join_name(prefix: &str, names: &[String]) -> String {
	let tail = names.join(".");
	if prefix.is_empty() { tail } else { format!("{prefix}.{tail}") }
}

/// What the structure is called in the type column: its own name, not the
/// whole path, since the path is already the key it is filed under.
/// The name a structure carries: the last segment of its IR path, keeping any
/// argument list a monomorphised copy has, whole. A `.` inside the arguments
/// (`item(items[_index - 1].wide)`) is a field access, not a path separator.
fn struct_name(ir_name: &str, cls: &ClassSpec) -> String {
	if ir_name.is_empty() {
		return cls.meta.id.clone().unwrap_or_else(|| "ksy".to_string());
	}
	let (path, args) = match ir_name.find('(') {
		Some(open) => ir_name.split_at(open),
		None => (ir_name, ""),
	};
	let last = path.rsplit('.').next().unwrap_or(path);
	format!("{last}{args}")
}

fn class_doc(cls: &ClassSpec) -> Option<String> {
	doc_text(&cls.doc)
}

fn attr_doc(attr: &AttrSpec) -> Option<String> {
	doc_text(&attr.doc)
}

/// The prose a `doc` holds, with any `doc-ref` links after it.
fn doc_text(doc: &super::spec::DocSpec) -> Option<String> {
	let mut parts: Vec<String> = Vec::new();
	if let Some(summary) = &doc.summary {
		parts.push(summary.trim().to_string());
	}
	for reference in &doc.refs {
		match reference {
			super::spec::DocRef::Url { url, text } => {
				parts.push(if text == "Source" { url.clone() } else { format!("{text}: {url}") });
			}
			super::spec::DocRef::Text(text) => parts.push(text.clone()),
		}
	}
	if parts.is_empty() { None } else { Some(parts.join("\n")) }
}

/// What the report quotes for a field: the `type:` it was written with, or the
/// key that stood in for one.
fn source_of(attr: &AttrSpec) -> String {
	match &attr.ty {
		TypeRef::Bytes { source } => match (&attr.contents, source) {
			(Some(bytes), _) => format!("contents: {} bytes", bytes.len()),
			(None, ByteSource::Limit(e)) => format!("size: {e}"),
			(None, ByteSource::Eos) => "size-eos: true".to_string(),
			(None, ByteSource::Terminated) => "terminator".to_string(),
		},
		TypeRef::Switch(switch) => format!("type: switch-on {}", switch.on),
		other => format!("type: {other}"),
	}
}

fn instance_source(instance: &InstanceSpec) -> String {
	match instance {
		InstanceSpec::Value(v) => format!("value: {}", v.value),
		InstanceSpec::Parse(p) => match &p.pos {
			Some(pos) => format!("pos: {pos}"),
			None => source_of(&p.attr),
		},
	}
}

fn process_name(process: &ProcessSpec) -> String {
	match process {
		ProcessSpec::Zlib => "zlib".to_string(),
		ProcessSpec::Xor(_) => "xor".to_string(),
		ProcessSpec::Rotate { left: true, .. } => "rol".to_string(),
		ProcessSpec::Rotate { left: false, .. } => "ror".to_string(),
		ProcessSpec::Custom { name, .. } => name.join("."),
	}
}

/// Where each instance goes among the `seq` fields, as one list of instances
/// per slot: `plan[k]` is written out after `k` fields of the `seq`.
///
/// An instance covers no bytes where it is declared, so moving it earlier
/// changes nothing about the layout and everything about what can read it: the
/// IR resolves a name by looking back through the fields already written, while
/// Kaitai works an instance out whenever it is first asked for. So each one
/// goes as early as it can: one past the last `seq` field it reads, and before
/// the `seq` where it reads none.
///
/// Within a slot they are in the order they read each other. One whose
/// dependencies never settle -- a cycle, or a name that is not there -- is left
/// at the end, where the whole type has been read.
fn instance_order(cls: &ClassSpec) -> Vec<Vec<usize>> {
	let used: Vec<Vec<String>> = cls.instances.iter().map(|(_, i)| names_read(i)).collect();
	let mut slot_of: Vec<Option<usize>> = vec![None; cls.instances.len()];
	let mut plan: Vec<Vec<usize>> = vec![Vec::new(); cls.seq.len() + 1];
	for _ in 0..=cls.instances.len() {
		let mut settled = false;
		for i in 0..cls.instances.len() {
			if slot_of[i].is_some() {
				continue;
			}
			let mut after = 0usize;
			let mut ready = true;
			for name in &used[i] {
				if let Some(k) = cls.seq.iter().position(|a| a.name() == *name) {
					after = after.max(k + 1);
				} else if let Some(j) = cls.instances.iter().position(|(n, _)| n == name) {
					if j == i {
						continue;
					}
					match slot_of[j] {
						Some(p) => after = after.max(p),
						None => ready = false,
					}
				}
			}
			if ready {
				let after = after.min(cls.seq.len());
				slot_of[i] = Some(after);
				plan[after].push(i);
				settled = true;
			}
		}
		if !settled {
			break;
		}
	}
	for i in 0..cls.instances.len() {
		if slot_of[i].is_none() {
			plan[cls.seq.len()].push(i);
		}
	}
	plan
}

/// Every name an instance reads, so that it can be put after them.
fn names_read(instance: &InstanceSpec) -> Vec<String> {
	let mut out = Vec::new();
	let mut take = |e: &KExpr| {
		e.walk(&mut |node| {
			if let KExpr::Name(n) = node {
				if !n.starts_with('_') {
					out.push(n.clone());
				}
			}
		});
	};
	match instance {
		InstanceSpec::Value(v) => {
			take(&v.value);
			if let Some(cond) = &v.if_expr {
				take(cond);
			}
		}
		InstanceSpec::Parse(p) => {
			if let Some(pos) = &p.pos {
				take(pos);
			}
			if let Some(io) = &p.io {
				take(io);
			}
			p.attr.for_each_expr(&mut |_, e| take(e));
		}
	}
	out
}

/// How many bits a field takes out of the current byte, where it is one of the
/// bit-wide fields at all. A repeat or a condition means the answer depends on
/// the file, and then nothing can be said about where the next field starts.
fn bit_width(attr: &AttrSpec) -> Option<u32> {
	if !matches!(attr.repeat, RepeatSpec::No) || attr.if_expr.is_some() {
		return None;
	}
	match &attr.ty {
		TypeRef::Bits { width, .. } => Some(*width),
		_ => None,
	}
}

/// A list of expressions that is really a list of bytes.
fn byte_list(items: &[KExpr]) -> Option<Vec<u8>> {
	let mut out = Vec::new();
	for item in items {
		match item {
			KExpr::IntNum(n) if (0..256).contains(n) => out.push(*n as u8),
			_ => return None,
		}
	}
	Some(out)
}

fn be_int(bytes: &[u8]) -> i128 {
	bytes.iter().fold(0i128, |acc, b| (acc << 8) | i128::from(*b))
}

/// Whether a value instance holds something that is not a number, which is
/// what the IR's computed fields are.
fn not_an_integer(e: &KExpr) -> Option<String> {
	let mut found = None;
	e.walk(&mut |node| {
		if found.is_some() {
			return;
		}
		found = match node {
			KExpr::FloatNum(_) => Some("the value is a floating point number".to_string()),
			KExpr::InterpolatedStr(_) => Some("the value is an interpolated string".to_string()),
			_ => None,
		};
	});
	found
}

/// The encodings the IR can read, by every spelling the corpus uses.
fn map_encoding(name: &str) -> Option<Encoding> {
	let flat: String =
		name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
	Some(match flat.as_str() {
		"utf8" => Encoding::Utf8,
		"ascii" | "usascii" => Encoding::Ascii,
		"iso88591" | "latin1" | "8859" => Encoding::Latin1,
		"ibm437" | "cp437" | "oem437" | "dos437" => Encoding::Cp437,
		"utf16le" => Encoding::Utf16(Endian::Little),
		"utf16be" => Encoding::Utf16(Endian::Big),
		// Kaitai's plain `UTF-16` is the one a byte-order mark decides.
		"utf16" => Encoding::Bom { fallback: Box::new(Encoding::Utf16(Endian::Big)) },
		_ => return None,
	})
}

/// The types a `type:` key refers to, including every case of a switch.
fn referenced_types(ty: &TypeRef) -> Vec<TypeId> {
	match ty {
		TypeRef::User { name, .. } | TypeRef::UserFromBytes { name, .. } => vec![name.clone()],
		TypeRef::Switch(switch) => {
			switch.cases.iter().flat_map(|c| referenced_types(&c.ty)).collect()
		}
		_ => Vec::new(),
	}
}

/// Split a `-webide-representation` into `(text before, field, suffix)` parts.
fn parse_representation(text: &str) -> Result<Vec<(String, String, String)>, String> {
	let mut parts = Vec::new();
	let mut word = String::new();
	let mut rest = text;
	while let Some(open) = rest.find('{') {
		word.push_str(&rest[..open]);
		let after = &rest[open + 1..];
		let Some(close) = after.find('}') else {
			return Err("the representation has a `{` with no `}` after it".to_string());
		};
		let inside = &after[..close];
		let (field, suffix) = match inside.split_once(':') {
			Some((f, s)) => (f.to_string(), s.to_string()),
			None => (inside.to_string(), String::new()),
		};
		parts.push((word.trim().to_string(), field, suffix));
		word = String::new();
		rest = &after[close + 1..];
	}
	if parts.is_empty() {
		return Err("the representation is a fixed label with no field in it, so the type reads as its own name".to_string());
	}
	Ok(parts)
}

/// How wide a type always is, in bits, where that is a fixed number.
pub fn static_bits(ty: &Ty) -> Option<u64> {
	Some(match ty {
		Ty::UInt { bits, .. } | Ty::Int { bits, .. } | Ty::SignMagnitude { bits, .. } => {
			u64::from(*bits)
		}
		Ty::F16(_) | Ty::BF16(_) => 16,
		Ty::F32(_) => 32,
		Ty::F64(_) => 64,
		Ty::F80(_) => 80,
		Ty::IbmF32(_) => 32,
		Ty::F8 { .. } => 8,
		Ty::Fixed { bits, .. } => u64::from(*bits),
		Ty::Magic(b) => b.len() as u64 * 8,
		Ty::Bytes(Expr::Lit(n)) => (*n).max(0) as u64 * 8,
		Ty::Str { len: StrLen::Fixed(Expr::Lit(n)) | StrLen::Padded { size: Expr::Lit(n), .. }, .. } => {
			(*n).max(0) as u64 * 8
		}
		Ty::Computed(_) | Ty::ComputedText(_) => 0,
		Ty::Enum { inner, .. } | Ty::Flags { inner, .. } | Ty::Nullable { inner, .. } => {
			static_bits(inner)?
		}
		Ty::Array { elem, count: Expr::Lit(n) } => static_bits(elem)? * (*n).max(0) as u64,
		Ty::Struct(s) => {
			let mut total = 0;
			for field in &s.fields {
				total += static_bits(&field.ty)?;
			}
			total
		}
		_ => return None,
	})
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::ksy::imports::NoImports;
	use crate::template_text;

	pub(super) fn convert_text(text: &str) -> Converted {
		convert(text, &NoImports).unwrap_or_else(|e| panic!("{e}"))
	}

	pub(super) fn rendered(text: &str) -> String {
		template_text::render(&convert_text(text).template)
	}

	#[test]
	fn a_representation_splits_into_words_and_fields() {
		assert_eq!(
			parse_representation("{id}").unwrap(),
			vec![(String::new(), "id".to_string(), String::new())]
		);
		assert_eq!(
			parse_representation("seq {seq:dec} of {total}").unwrap(),
			vec![
				("seq".to_string(), "seq".to_string(), "dec".to_string()),
				("of".to_string(), "total".to_string(), String::new()),
			]
		);
		assert!(parse_representation("plain text").is_err());
	}

	#[test]
	fn a_small_format_reads_as_the_ir_writes_it() {
		let text = "\
meta:
  id: demo
  endian: le
  encoding: ASCII
doc: A little format.
seq:
  - id: magic
    contents: DEMO
  - id: version
    type: u2
    doc: Which revision this is.
  - id: len_name
    type: u1
  - id: name
    type: str
    size: len_name
  - id: flags
    type: b3
  - id: rest
    size-eos: true
instances:
  total:
    value: len_name + 4
";
		let out = rendered(text);
		assert!(out.contains("// A little format."), "{out}");
		assert!(out.contains("magic: magic \"DEMO\""), "{out}");
		assert!(out.contains("// Which revision this is."), "{out}");
		assert!(out.contains("version: u16le"), "{out}");
		assert!(out.contains("name: text[len_name] ascii"), "{out}");
		assert!(out.contains("flags: u3be"), "{out}");
		assert!(out.contains("rest: bytes[remaining]"), "{out}");
		assert!(out.contains("total: computed len_name + 4"), "{out}");
	}

	/// A `.ksy` with the boilerplate filled in, so a test says only the row of
	/// the mapping table it is about.
	fn format(body: &str) -> String {
		format!("meta:\n  id: t\n  endian: le\n  encoding: ASCII\n{body}")
	}

	/// The root structure's own lines, which is where a one-field test lands.
	fn root_of(text: &str) -> String {
		let out = rendered(text);
		let start = out.find("root ").expect("a root");
		out[start..].split("\n\n").next().unwrap_or_default().to_string()
	}

	fn gaps(text: &str) -> Vec<String> {
		convert_text(text).report.gaps.iter().map(|g| g.reason.clone()).collect()
	}

	#[test]
	fn the_number_types_map_to_widths_and_ends() {
		let out = root_of(&format(
			"seq:\n  - id: a\n    type: u2\n  - id: b\n    type: s4be\n  - id: c\n    type: f8\n  - id: d\n    type: b5\n  - id: e\n    type: b3\n",
		));
		assert!(out.contains("a: u16le"), "{out}");
		assert!(out.contains("b: i32be"), "{out}");
		assert!(out.contains("c: f64le"), "{out}");
		assert!(out.contains("d: u5be"), "{out}");
		assert!(out.contains("e: u3be"), "{out}");
	}

	#[test]
	fn a_size_becomes_a_length_and_size_eos_becomes_the_rest() {
		let out = root_of(&format(
			"seq:\n  - id: n\n    type: u1\n  - id: a\n    size: n * 2\n  - id: b\n    size-eos: true\n",
		));
		assert!(out.contains("a: bytes[n * 2]"), "{out}");
		assert!(out.contains("b: bytes[remaining]"), "{out}");
	}

	#[test]
	fn contents_becomes_a_magic() {
		let out = root_of(&format("seq:\n  - id: a\n    contents: [0x89, 'PNG']\n"));
		assert!(out.contains("a: magic 89 50 4E 47"), "{out}");
	}

	#[test]
	fn text_says_how_far_it_runs_and_what_it_is_in() {
		let out = root_of(&format(
			"seq:\n  - id: a\n    type: str\n    size: 4\n  - id: b\n    type: strz\n  - id: c\n    type: str\n    size: 8\n    pad-right: 32\n",
		));
		assert!(out.contains("a: text[4] ascii"), "{out}");
		assert!(out.contains("b: text until 0x00 ascii"), "{out}");
		assert!(out.contains("c: text[8] padded with 0x20 ascii"), "{out}");
	}

	#[test]
	fn a_user_type_becomes_a_name_and_a_sized_one_a_window() {
		let out = rendered(&format(
			"seq:\n  - id: a\n    type: inner\n  - id: b\n    type: inner\n    size: 4\ntypes:\n  inner:\n    seq:\n      - id: x\n        type: u1\n",
		));
		assert!(out.contains("a: inner"), "{out}");
		assert!(out.contains("b: sized(4) inner"), "{out}");
		assert!(out.contains("type inner {"), "{out}");
	}

	#[test]
	fn a_format_can_hold_another_whole_one_of_itself() {
		let text = "\
meta:
  id: tree
  endian: le
seq:
  - id: leaf
    type: u1
  - id: child
    type: tree
    if: leaf != 0
";
		let out = rendered(text);
		assert!(out.contains("child: optional(when leaf != 0) tree"), "{out}");
		assert!(out.contains("type tree {"), "{out}");
		assert!(convert_text(text).report.gaps.is_empty(), "{out}");
	}

	#[test]
	fn a_type_of_the_files_own_name_is_the_one_it_declares() {
		// Where a declared type has the id's name, that is what the name means,
		// and the root keeps no name of its own.
		let text = "\
meta:
  id: tree
  endian: le
seq:
  - id: child
    type: tree
types:
  tree:
    seq:
      - id: leaf
        type: u1
";
		let out = rendered(text);
		assert!(out.contains("child: tree"), "{out}");
		assert!(out.contains("leaf: u8"), "{out}");
		assert_eq!(out.matches("type tree {").count(), 1, "{out}");
	}

	#[test]
	fn a_nested_type_is_filed_under_its_outer_name() {
		let out = rendered(&format(
			"seq:\n  - id: a\n    type: outer\ntypes:\n  outer:\n    seq:\n      - id: b\n        type: nested\n    types:\n      nested:\n        seq:\n          - id: x\n            type: u1\n",
		));
		assert!(out.contains("type outer.nested ="), "{out}");
	}

	#[test]
	fn the_repeat_forms_become_a_count_an_end_or_a_condition() {
		let out = root_of(&format(
			"seq:\n  - id: n\n    type: u1\n  - id: a\n    type: u1\n    repeat: expr\n    repeat-expr: n\n  - id: b\n    type: rec\n    repeat: until\n    repeat-until: _.last == 1\n  - id: c\n    type: u1\n    repeat: eos\ntypes:\n  rec:\n    seq:\n      - id: last\n        type: u1\n",
		));
		assert!(out.contains("a: u8be[n]"), "{out}");
		assert!(out.contains("b: repeat(until element.last == 1) rec"), "{out}");
		assert!(out.contains("c: repeat(until end) u8be"), "{out}");
	}

	#[test]
	fn an_if_becomes_an_optional_field() {
		let out = root_of(&format(
			"seq:\n  - id: n\n    type: u1\n  - id: a\n    type: u1\n    if: n > 3\n",
		));
		assert!(out.contains("a: optional(when n > 3) u8be"), "{out}");
	}

	#[test]
	fn a_switch_on_a_number_becomes_a_switch_and_on_text_a_match() {
		let out = root_of(&format(
			"seq:\n  - id: k\n    type: u1\n  - id: a\n    type:\n      switch-on: k\n      cases:\n        1: u1\n        kind::two: u2\n        _: u4\nenums:\n  kind:\n    2: two\n",
		));
		assert!(out.contains("a: switch k {1 => u8be, 2 => u16le, _ => u32le}"), "{out}");
	}

	#[test]
	fn an_enum_becomes_a_named_table_and_a_label_becomes_its_number() {
		let out = root_of(&format(
			"seq:\n  - id: a\n    type: u1\n    enum: kind\n  - id: b\n    type: u1\n    if: a == kind::two\nenums:\n  kind:\n    1: one\n    2: two\n",
		));
		assert!(out.contains("a: u8be enum kind {1 = one, 2 = two}"), "{out}");
		// The test is `a == 2` in the IR, and the text names the case.
		assert!(out.contains("b: optional(when a in (two))"), "{out}");
	}

	#[test]
	fn a_value_instance_becomes_a_computed_field_and_a_pos_one_is_placed() {
		let out = root_of(&format(
			"seq:\n  - id: n\n    type: u1\ninstances:\n  half:\n    value: n / 2\n  far:\n    pos: n\n    type: u2\n  in_file:\n    pos: n\n    io: _root._io\n    type: u2\n",
		));
		assert!(out.contains("half: computed n / 2"), "{out}");
		assert!(out.contains("far: at(n from window) u16le"), "{out}");
		assert!(out.contains("in_file: at(n from file) u16le"), "{out}");
	}

	#[test]
	fn an_instance_is_written_out_before_the_field_that_reads_it() {
		let out = root_of(&format(
			"seq:\n  - id: n\n    type: u1\n  - id: body\n    size: doubled\ninstances:\n  doubled:\n    value: n * 2\n",
		));
		let computed = out.find("doubled: computed n * 2").unwrap_or_else(|| panic!("{out}"));
		let reader = out.find("body: bytes[doubled]").unwrap_or_else(|| panic!("{out}"));
		assert!(computed < reader, "the instance has to come first\n{out}");
	}

	#[test]
	fn a_field_reading_an_instance_of_a_later_field_is_a_gap() {
		let reasons = gaps(&format(
			"seq:\n  - id: head\n    size: doubled\n  - id: n\n    type: u1\ninstances:\n  doubled:\n    value: n * 2\n",
		));
		assert!(
			reasons.iter().any(|r| r.contains("`doubled` is worked out after this field")),
			"{reasons:?}"
		);
	}

	#[test]
	fn a_byte_array_longer_than_a_number_is_compared_byte_for_byte() {
		// DICOM's shape: twenty bytes naming a transfer syntax, an instance
		// comparing them, a second instance naming the first, and a repeat
		// that is there only when the two say so.
		let uid = "[49, 46, 50, 46, 56, 52, 48, 46, 49, 48, 48, 48, 56, 46, 49, 46, 50, 46, 49, 0]";
		let text = format(&format!(
			"seq:\n  - id: len\n    type: u1\n  - id: uid\n    size: len\n  - id: rest\n    type: u1\n    repeat: eos\n    if: is_explicit\ninstances:\n  p_is_explicit:\n    value: uid == {uid}\n  is_explicit:\n    value: p_is_explicit\n  is_other:\n    value: uid != {uid}\n"
		));
		assert!(gaps(&text).is_empty(), "{:?}", gaps(&text));
		let out = root_of(&text);
		assert!(out.contains("p_is_explicit: computed uid is \"1.2.840.10008.1.2.1\\0\""), "{out}");
		assert!(out.contains("is_explicit: computed p_is_explicit"), "{out}");
		assert!(out.contains("is_other: computed not (uid is \"1.2.840.10008.1.2.1\\0\")"), "{out}");

		// The repeat is read when all twenty bytes match, and not when one
		// byte differs or the field is one byte short.
		let read = |bytes: &[u8]| -> (i128, u64) {
			let template = convert_text(&text).template;
			let doc = crate::document::Document::new(crate::source::MemSource(bytes.to_vec()));
			let mut ev = crate::eval::Evaluator::new(template);
			let count = ev.node(&doc, &[]).unwrap().child_count as usize;
			let named = |ev: &mut crate::eval::Evaluator, name: &str| {
				(0..count).map(|i| ev.node(&doc, &[i]).unwrap()).find(|n| n.name == name).unwrap()
			};
			(named(&mut ev, "is_explicit").value.as_int().unwrap(), named(&mut ev, "rest").child_count)
		};
		let with = |uid: &[u8]| [&[uid.len() as u8], uid, &[7, 8]].concat();
		assert_eq!(read(&with(b"1.2.840.10008.1.2.1\0")), (1, 2));
		assert_eq!(read(&with(b"1.2.840.10008.1.2.2\0")), (0, 0));
		assert_eq!(read(&with(b"1.2.840.10008.1.2.1")), (0, 0));

		// Bytes with padding stripped off are not the bytes in the file, so
		// they are not compared as if they were.
		let padded = format(&format!(
			"seq:\n  - id: uid\n    size: 24\n    pad-right: 0\ninstances:\n  same:\n    value: uid == {uid}\n"
		));
		let reasons = gaps(&padded);
		assert!(reasons.iter().any(|r| r.contains("only a field of plain bytes")), "{reasons:?}");
	}

	#[test]
	fn an_instance_that_reads_a_dropped_one_is_dropped_too() {
		// Left in, `after` would name a field the template does not have,
		// and every file would fail on it instead of the report saying so.
		let text = format("seq:\n  - id: a\n    type: u1\ninstances:\n  half:\n    value: 1.5\n  after:\n    value: half + a\n");
		let reasons = gaps(&text);
		assert!(reasons.iter().any(|r| r.contains("uses `half`, which could not be converted")), "{reasons:?}");
		let out = root_of(&text);
		assert!(!out.contains("half"), "{out}");
	}

	#[test]
	fn process_zlib_becomes_a_decoded_run() {
		let out = root_of(&format("seq:\n  - id: a\n    size: 8\n    process: zlib\n"));
		assert!(out.contains("a: sized(8) decoded(zlib) bytes[remaining]"), "{out}");
		assert!(gaps(&format("seq:\n  - id: a\n    size: 8\n    process: xor(5)\n"))[0].contains("xor"));
	}

	#[test]
	fn a_parameter_becomes_a_zero_width_field_named_after_it() {
		let out = rendered(&format(
			"seq:\n  - id: n\n    type: u1\n  - id: a\n    type: inner(n)\ntypes:\n  inner:\n    params:\n      - id: len\n        type: u4\n    seq:\n      - id: x\n        size: len\n",
		));
		assert!(out.contains("a: inner(n)"), "{out}");
		assert!(out.contains("type inner(n) (machinery len) {"), "{out}");
		assert!(out.contains("len: computed n"), "{out}");
		assert!(out.contains("x: bytes[len]"), "{out}");
	}

	#[test]
	fn an_element_reads_the_element_before_it_through_a_parameter() {
		// A Java constant pool: an entry after a long or a double is a slot
		// nothing is written in, and each entry learns that from the one
		// before it. The argument is worked out in the root's scope and
		// stands inside the element, so it names the list it is an element of.
		let text = format(
			"seq:\n  - id: n\n    type: u1\n  - id: items\n    type: 'item(_index != 0 ? items[_index - 1].wide : false)'\n    repeat: expr\n    repeat-expr: n\ntypes:\n  item:\n    params:\n      - id: prev_wide\n        type: bool\n    seq:\n      - id: tag\n        type: u1\n        if: not prev_wide\n    instances:\n      wide:\n        value: 'prev_wide ? false : tag == 2'\n",
		);
		let out = rendered(&text);
		assert!(out.contains("type item(_index != 0 ? items[_index - 1].wide : false) (machinery prev_wide) {"), "{out}");
		assert!(out.contains("prev_wide: computed index != 0 ? items[index - 1].wide : 0"), "{out}");
		assert!(gaps(&text).is_empty(), "{:?}", gaps(&text));

		// Three entries in three bytes: the first is wide, so the second is
		// the empty slot after it and takes nothing, and the third reads on.
		let template = convert_text(&text).template;
		let doc = crate::document::Document::new(crate::source::MemSource(vec![3, 2, 7, 5]));
		let mut ev = crate::eval::Evaluator::new(template);
		let sizes: Vec<u64> = (0..3).map(|i| ev.node(&doc, &[1, i]).unwrap().size_bits / 8).collect();
		assert_eq!(sizes, vec![1, 0, 1]);
		assert_eq!(ev.node(&doc, &[1, 2]).unwrap().offset_bits / 8, 2);
		assert_eq!(ev.node(&doc, &[]).unwrap().size_bits / 8, 3);
	}

	#[test]
	fn an_element_that_reads_itself_is_refused_rather_than_followed_for_ever() {
		let text = format(
			"seq:\n  - id: n\n    type: u1\n  - id: items\n    type: 'item(items[_index].wide)'\n    repeat: expr\n    repeat-expr: n\ntypes:\n  item:\n    params:\n      - id: prev_wide\n        type: bool\n    seq:\n      - id: tag\n        type: u1\n        if: not prev_wide\n    instances:\n      wide:\n        value: 'prev_wide ? false : tag == 2'\n",
		);
		let template = convert_text(&text).template;
		let doc = crate::document::Document::new(crate::source::MemSource(vec![2, 2, 7]));
		let mut ev = crate::eval::Evaluator::new(template);
		let err = ev.node(&doc, &[1, 0]).err().map(|e| format!("{e:?}")).unwrap_or_default();
		assert!(err.contains("nested too deep"), "{err}");
	}

	#[test]
	fn a_name_that_is_also_a_method_is_the_field_when_the_type_has_one() {
		// `.value` on a type with a `value` field reads that field, and an
		// instance that ends on a `str` is text, so a switch on it compares
		// text. On a type whose `value` is an instance the same chain reads
		// the instance. Through an instance that stands for a field, the
		// names after it read inside that field.
		let out = rendered(&format(
			"seq:\n  - id: name\n    type: label\n  - id: count\n    type: varint\n  - id: body\n    size: 2\n    type:\n      switch-on: name.value\n      cases:\n        '\"ab\"': two\ninstances:\n  as_text:\n    value: name.value\n  info:\n    value: name\n  via_info:\n    value: info.value\n  n:\n    value: count.value\ntypes:\n  label:\n    seq:\n      - id: len\n        type: u1\n      - id: value\n        type: str\n        size: len\n  varint:\n    seq:\n      - id: raw\n        type: u1\n    instances:\n      value:\n        value: raw * 2\n  two:\n    seq:\n      - id: x\n        type: u2\n",
		));
		assert!(out.contains("as_text: computed text name.value"), "{out}");
		assert!(out.contains("via_info: computed text name.value"), "{out}");
		assert!(out.contains("n: computed count.value"), "{out}");
		assert!(out.contains("body: match name.value {\"ab\" => sized(2) two"), "{out}");
	}

	#[test]
	fn the_stream_questions_become_position_size_and_what_is_left() {
		let out = root_of(&format(
			"seq:\n  - id: a\n    type: u1\ninstances:\n  here:\n    value: _io.pos\n  whole:\n    value: _io.size\n  done:\n    value: _io.eof\n",
		));
		assert!(out.contains("here: computed pos"), "{out}");
		assert!(out.contains("whole: computed size of window"), "{out}");
		assert!(out.contains("done: computed remaining == 0"), "{out}");
	}

	#[test]
	fn a_length_is_a_byte_count_and_a_lists_length_is_a_count_of_elements() {
		let out = root_of(&format(
			"seq:\n  - id: n\n    type: u1\n  - id: a\n    size: n\n  - id: b\n    type: u1\n    repeat: expr\n    repeat-expr: n\ninstances:\n  bytes_in_a:\n    value: a.size\n  elements_in_b:\n    value: b.size\n",
		));
		assert!(out.contains("bytes_in_a: computed sizeof(a)"), "{out}");
		assert!(out.contains("elements_in_b: computed count of b"), "{out}");
	}

	#[test]
	fn a_webide_representation_of_one_field_names_the_record() {
		let out = rendered(&format(
			"seq:\n  - id: a\n    type: inner\ntypes:\n  inner:\n    -webide-representation: '{name}'\n    seq:\n      - id: name\n        type: strz\n",
		));
		assert!(out.contains("inner (named by name)"), "{out}");
		let out = rendered(&format(
			"seq:\n  - id: a\n    type: inner\ntypes:\n  inner:\n    -webide-representation: 'seq {n} of {total}'\n    seq:\n      - id: n\n        type: u1\n      - id: total\n        type: u1\n",
		));
		assert!(out.contains("line n worded \"seq\" then total worded \"of\""), "{out}");
	}

	/// A line may name a field the conversion had to leave out. The line is
	/// made of the fields that are there.
	#[test]
	fn a_webide_representation_skips_a_field_that_was_not_converted() {
		for (line, says) in [("{n} of {gone}", "named by n"), ("no {n} of {gone}", "line n worded \"no\"")] {
			let out = convert_text(&format(&format!(
				"seq:\n  - id: a\n    type: inner\ntypes:\n  inner:\n    -webide-representation: '{line}'\n    seq:\n      - id: n\n        type: u1\n    instances:\n      gone:\n        value: 'n.to_s + \"x\"'\n",
			)));
			assert!(!out.report.gaps.is_empty());
			let text = template_text::render(&out.template);
			assert!(text.contains(says), "{text}");
		}
	}

	#[test]
	fn a_string_compared_with_a_field_is_compared_as_its_bytes() {
		let out = convert_text(&format(
			"seq:\n  - id: k\n    size: 2\n  - id: a\n    type: u1\n    if: k == \"OK\"\n",
		));
		assert!(out.report.gaps.is_empty(), "{:?}", out.report.gaps);
		assert_eq!(out.report.notes.len(), 1, "{:?}", out.report.notes);
		assert!(out.report.notes[0].message.contains("big-endian"));
		let text = template_text::render(&out.template);
		assert!(text.contains("optional(when k == 'OK')"), "{text}");
	}

	#[test]
	fn what_a_template_cannot_say_is_named_rather_than_guessed_at() {
		let bitwise = gaps(&format("instances:\n  a:\n    value: 1 | 2\n"));
		assert!(bitwise[0].contains("bitwise or"), "{bitwise:?}");
		let float = gaps(&format("instances:\n  a:\n    value: 1.5\n"));
		assert!(float[0].contains("floating"), "{float:?}");
		let text = gaps(&format("instances:\n  a:\n    value: '\"hello\"'\n"));
		assert!(text[0].contains("is text"), "{text:?}");
		let endian = gaps("meta:\n  id: t\n  endian:\n    switch-on: 1\n    cases:\n      1: le\nseq:\n  - id: a\n    type: u4\n");
		assert!(endian[0].contains("byte order is chosen while the file is read"), "{endian:?}");
	}

	#[test]
	fn a_field_that_could_not_be_read_still_takes_up_its_room() {
		let out = convert_text(&format(
			"seq:\n  - id: a\n    size: 4\n    process: xor(9)\n  - id: b\n    type: u1\n",
		));
		let text = template_text::render(&out.template);
		assert!(text.contains("a: bytes[4]"), "{text}");
		assert!(text.contains("b: u8be"), "{text}");
		assert_eq!(out.report.gaps.len(), 1);
	}

	#[test]
	fn a_bit_run_pads_to_the_byte_the_next_field_starts_on() {
		let out = root_of(&format("seq:\n  - id: a\n    type: b3\n  - id: b\n    type: u1\n"));
		assert!(out.contains("a: u3be"), "{out}");
		assert!(out.contains("padding: u5be"), "{out}");
		assert!(out.contains("b: u8be"), "{out}");
	}

	/// `valid:` is carried over as the field's constraint, in each of the
	/// shapes the `.ksy` grammar writes it, rather than noted and dropped. A
	/// bare `_` in `valid: expr:` is the value being checked.
	#[test]
	fn a_valid_key_becomes_the_field_s_constraint() {
		let out = convert_text(&format(
			"seq:\n  \
			 - id: a\n    type: u1\n    valid:\n      min: 1\n      max: 9\n  \
			 - id: b\n    type: u1\n    valid: 7\n  \
			 - id: c\n    type: u1\n    valid:\n      any-of: [0, 2, 3]\n  \
			 - id: d\n    type: u1\n    valid:\n      expr: '_ % 2 == 0'\n",
		));
		let text = template_text::render(&out.template);
		assert!(text.contains("valid min 1 max 9"), "{text}");
		assert!(text.contains("valid 7"), "{text}");
		assert!(text.contains("valid one of 0, 2, 3"), "{text}");
		assert!(text.contains("valid this % 2 == 0"), "{text}");
		// Nothing left to say about them: a constraint that was carried over
		// is not also a note saying it was not.
		assert!(!out.report.notes.iter().any(|n| n.path.ends_with("/valid")), "{:?}", out.report.notes);
		assert!(out.report.gaps.is_empty(), "{:?}", out.report.gaps);
	}

	/// `valid: in-enum` makes a value the enum does not list something the
	/// format rules out rather than something Qubero has no name for. The
	/// `.ksy` parser is what stops it being written on a field that is not an
	/// enum, so by the time it reaches here there is always one to be in.
	#[test]
	fn in_enum_becomes_a_constraint_on_the_enum_field() {
		let out = convert_text(&format(
			"seq:\n  \
			 - id: a\n    type: u1\n    enum: kind\n    valid:\n      in-enum: true\n\
			 enums:\n  kind:\n    0: none\n    1: some\n",
		));
		let text = template_text::render(&out.template);
		assert_eq!(text.matches("valid in enum").count(), 1, "{text}");
		assert!(!out.report.notes.iter().any(|n| n.path.ends_with("/valid")), "{:?}", out.report.notes);
	}

	#[test]
	fn a_fixed_width_structure_can_be_measured() {
		let ty = Ty::structure("s", vec![("a", Ty::u8()), ("b", Ty::u32(Endian::Little))]);
		assert_eq!(static_bits(&ty), Some(40));
		assert_eq!(static_bits(&Ty::Bytes(Expr::Remaining)), None);
	}
}
