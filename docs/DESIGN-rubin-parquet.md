# Rubin Butler Parquet catalogs: design

Written 2026-12-10 from a design review of the code at `6da631fe`. Piece 3 of
`HANDOVER-rubin.md`. Samples: `qubero2-extras/rubin/dp1_DiaSource.parquet`
(astropy, with units and descriptions) and `dp1_Visit.parquet` (pandas, with
no units), written by `tools/make_butler_parquet.py` through Rubin's own
`lsst-daf-butler` code.

## Facts that decide the design

- **Column values are not tree nodes.** The samples' pages are `DATA_PAGE`
  (v1) and `DICTIONARY_PAGE`, whose values exist only in the
  `Explain::ParquetPage` panel (`eval/explain.rs`). There is no Parquet table
  view, and `TableShape.names`, `units` and `titles` are fixed strings, not
  expressions. So "the table view of a column's values" means the page panel.
- **Expression paths cannot enter a decoded stream.** `child_index` has no
  `Decoded` arm and `enter_at` steps only through `Ty::At` (`eval/expr.rs`).
  Gather steps and `Descriptions::find` do cross.
- **A footer column chunk entry cannot reach `key_value_metadata`.** A search
  with no named list reads only the elements before the one asking, and
  `key_value_metadata` (id 5) is written after `row_groups` (id 4). The placed
  `ColumnChunk` under the root's `row_groups` is declared after `footer`, so
  it can.
- **`named_by` and `LinePart.field` are name paths.** Neither can pick a
  Thrift field by id, and fields may come in any order on the wire.
  `elem_name_from` can look into its own element, and the relations panel
  already reports it as a name.
- `ARROW:schema` is one padded base64 line (35,064 characters in
  `dp1_DiaSource`). Decoded, it holds each field's `unit` and `description`,
  and repeats `table_meta_yaml` in the schema's own metadata.

## 1. Name each key-value pair by its key

Field-level marks in `thrift::What`, not a new `Struct` member:

- `What::Name`: text that also names the struct holding it. Marks
  `KeyValue.key` and `SchemaElement.name`.
- `What::NamingStruct(name)`: a struct field whose struct's name names this
  one too. Marks `ColumnChunk.meta_data`, so a footer column chunk reads
  `[6] midpointMjdTai`.
- The list of such structs gets `field_elem_named_from` with a `tagged_in`
  lookup by field id inside the element's own `fields`.
- The row's value is the struct's other named fields (`StructDef.line`), so a
  pair reads `lsst::arrow::rowcount  40`. `record_line` needs a cold step to
  find a member of an encoding wrapper by its tag.

## 2. Open `ARROW:schema` where it is

In place, not as a second reading: the bytes count once and the chain Thrift
binary, base64, IPC message, FlatBuffers is visible.

- `What::TextBy(key_id, cases)`: a text value whose type depends on the
  sibling key's text. `"ARROW:schema"` is `Decoded { Base64, arrow schema }`;
  `"pandas"`, Spark's `org.apache.spark.sql.parquet.row.metadata` and `geo`
  are JSON.
- `arrow.rs` reads a lone encapsulated message already; `with_types` becomes
  a `schema_part()` the Parquet template adds. Its root's field must be called
  `schema` for `arrow_walk::SCHEMA_FIELDS`.
- Arrow's own `KeyValue` table can be named by its key too.

## 3. Units and descriptions on the columns

Built 2026-12-23, as below except: `column` is the name of the top-level column
and is not the label, which stays the whole path; and only a decoded stream is
entered by a path, not a stitched one, which nothing here needs.

Source: the field metadata in `ARROW:schema`, which any pyarrow writer
produces; `table_meta_yaml` is astropy's and the Arrow schema repeats it.

- The placed `ColumnChunk` (`column_chunk()` in `parquet.rs`) gains
  `column` (the first part of `path_in_schema`, and its label), and `unit`
  and `description` as computed text under a `When` on their length. Each is
  a chain of existing tagged lookups: the footer's field 5, the pair whose
  key is `ARROW:schema`, its value, into the decoded stream to the schema's
  fields, the field whose name is `column`, its `custom_metadata`, the entry
  whose key is `unit`.
- Matching is by the first path part against the top-level Arrow field name,
  so a nested column takes its parent's unit.
- The relations panel already shows a computed field's formula; check that
  `template_text.rs` can write the chain out.
- Needs: `tagged_text_in` and `tagged_by_text_in` constructors in
  `template.rs`, and in `expr.rs` `enter_child` stepping into a `Decoded` or
  `Stitched` node's child 0 when a further name follows, in its own cold
  function. This sits beside the decoded-stream-names work in
  `eval/mod.rs`, so it lands after that.
- The page panel (`explain_parquet_page`) reads the chunk's `column`, `unit`
  and `description` and passes them through `ExplainDto::Page` to
  `web/src/pagepanel.ts`, so its heading can say the unit.
- Risks: an in-place edit of the base64 may leave the `When` choice stale
  (add an overwrite test); a stream that will not open must read as no unit,
  not fail 87 chunks; the first lookup decodes 26 KB once.

## 4. Deferred

- `lsst::arrow::shape::<col>`: built 2026-12-23. `Expr::Prefixed` writes the
  lookup key, `prefixed("lsst::arrow::shape::", column)`, and
  `formats/parquet_rows.rs` groups a page's values by repetition level.
- `lsst::arrow::len::<col>` and `table::len::<col>` are astropy's string
  widths; naming them (section 1) is enough.
- No named variant: recognition is by the leading magic and the `lsst::`
  keys are in the footer.
