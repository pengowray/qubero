//! Built-in templates. These double as the test-bed for the IR: anything a
//! format needs that the IR cannot say is a gap in the IR, not in the format.

use crate::template::{Encoding, Expr as E, StrLen, Ty as T};

/// What a compressed stream holds when the stream is the whole file: its text.
///
/// A file called `hello.txt.zst` holds `hello`, and that is the one thing a
/// reader opening it wants to see. Bytes that are not text read as bytes,
/// which is what an encoding that does not fit already reports, so this is
/// safe to say of a stream holding anything.
///
/// One field in a structure rather than the field on its own, because the
/// stream's own name is the compressed run's: the structure is marked as
/// nothing but its contents, so a view that folds those spends no row on it.
pub(crate) fn decoded_text() -> T {
    T::structure_named(
        "DecodedText",
        "",
        "text",
        vec![("text", T::text(StrLen::Fixed(E::Remaining), Encoding::Utf8))],
    )
}

/// What a file packed whole by gzip was called before it was packed, from what
/// it is called now: `alert.avro.gz` held `alert.avro`, and `site.tgz` held
/// `site.tar`. Each compressor takes off only its own suffixes, so a bzip2
/// file called `x.gz` gets no name from the document's name. See
/// [`crate::template::HeldName::outer_minus`].
pub(crate) const GZIP_SUFFIXES: &[(&str, &str)] = &[(".gz", ""), (".tgz", ".tar"), (".taz", ".tar")];
/// The same for bzip2. See [`GZIP_SUFFIXES`].
pub(crate) const BZIP2_SUFFIXES: &[(&str, &str)] = &[(".bz2", ""), (".tbz2", ".tar"), (".tbz", ".tar")];
/// The same for xz. See [`GZIP_SUFFIXES`].
pub(crate) const XZ_SUFFIXES: &[(&str, &str)] = &[(".xz", ""), (".txz", ".tar")];
/// The same for Zstandard. See [`GZIP_SUFFIXES`].
pub(crate) const ZSTD_SUFFIXES: &[(&str, &str)] = &[(".zst", ""), (".tzst", ".tar")];
/// The same for the old `.lzma` format. See [`GZIP_SUFFIXES`].
pub(crate) const LZMA_SUFFIXES: &[(&str, &str)] = &[(".lzma", ""), (".tlz", ".tar")];
/// The same for Unix `compress`. See [`GZIP_SUFFIXES`].
pub(crate) const COMPRESS_SUFFIXES: &[(&str, &str)] = &[(".Z", ""), (".taz", ".tar")];
/// The same for a bare zlib stream. See [`GZIP_SUFFIXES`].
pub(crate) const ZLIB_SUFFIXES: &[(&str, &str)] = &[(".zz", "")];

/// The name a whole-file compressor's stream gets when the file records none:
/// the document's name less one of `suffixes`, the compressor's own.
pub(crate) fn held_by_outer_name(suffixes: &[(&str, &str)]) -> crate::template::HeldName {
    crate::template::HeldName::outer(suffixes)
}

/// What a compressed stream holds when something else in the file says what it
/// is: bytes, until a template is written for whatever they turn out to be.
/// A ROOT record's contents are a streamed object, and reading one takes the
/// streamer information the file keeps elsewhere.
pub(crate) fn decoded_object() -> T {
    T::structure_named("DecodedObject", "", "object", vec![("object", T::bytes(E::Remaining))])
}

pub mod about;
mod adios;
mod aiff;
mod ar;
mod arrow;
mod arrow_schema;
mod arrow_walk;
mod asdf;
mod asdf_tree;
mod avro;
mod avro_alerts;
mod avro_schema;
mod aseprite;
mod assimp;
pub(crate) mod bam;
mod bam_index;
pub mod bam_records;
mod appledouble;
mod au;
mod bmp;
mod bufr;
pub mod bufr_data;
mod bufr_panel;
pub mod bufr_tables;
mod bzip2;
mod bdb;
mod bencode;
mod c16;
mod cab;
mod braw;
mod bards_tale;
mod cbor;
mod claudetheme;
pub mod rfid;
mod cdf;
mod cdrom;
mod cue;
mod coff;
mod compress;
mod corel;
mod cpio;
mod dos;
mod dtb;
mod draco;
mod dv;
mod eml;
mod elf;
mod machine;
mod macho;
mod ne;
pub mod ne_disasm;
pub mod bpf_opcodes;
pub mod elf_disasm;
mod eps;
mod fits;
mod fits_cards;
mod flac;
mod fits_afw;
pub mod fits_tile;
mod ggml;
pub mod ggml_quant;
mod gguf;
mod git;
mod godot;
mod godot_pck;
mod godot_text;
mod gif;
mod grib;
mod grib1;
pub mod grib_values;
mod grubenv;
mod gdbm;
mod gwf;
mod gwf_classes;
pub mod gwf_vect;
mod gzip;
mod joblibzfile;
mod recognise;
pub mod sqlite_overflow;
mod uf2;
mod hackrffw;
mod imxrt;
mod tascamfw;
mod x8project;
mod zc;
mod bfldr;
pub mod hardening;
mod hdf4;
mod hdf4_records;
mod hdf5;
mod hdf5_external;
mod hdf5_other_files;
mod hdf5_folder;
mod hdf5_index;
pub mod h5ad;
pub mod hdf5_chunk;
pub mod hdf5_tree;
mod id3;
mod iff;
mod ilbm;
mod iso9660;
mod journal;
mod isobox;
mod jxl;
mod jxr;
mod jpeg;
mod jpeg2000;
mod icc;
mod ico;
mod lha;
mod lnk;
mod lz4;
mod lzip;
mod lzma;
mod mat;
mod mca;
mod midi;
mod mkv;
mod mp4;
mod mp3;
mod mseed;
mod mseed3;
pub mod mseed_steim;
mod nes;
mod netcdf;
mod nifti;
mod npy;
mod ogg;
mod old_mac;
mod omf;
mod pak;
mod parquet;
pub mod parquet_page;
pub mod parquet_rows;
pub mod thrift;
pub mod flatbuf;
mod pcx;
mod dbf;
mod pico8;
mod pdb;
mod pdf;
mod ppdb;
pub mod pdf_objstm;
pub mod pdf_xref;
mod pe;
pub mod pe_tables;
mod pi1;
pub mod pickle;
mod picotron;
mod picotron_pod;
mod psd;
mod pnm;
mod qoi;
mod rar4;
mod rar5;
mod rpm;
mod rtf;
mod sac;
mod segy;
mod sigproc;
mod guppi;
mod vdif;
mod dada;
mod presto;
mod png;
mod root;
pub mod root_streamer;
pub mod root_tree;
mod safetensors;
mod le;
mod spp;
pub(crate) mod sqlite;
mod sevenzip;
mod swf;
mod tap;
pub mod exp;
mod tar;
mod tdms;
mod tga;
mod tiff;
mod thumbsdb;
mod xls;
mod xls_cells;
mod tracker;
mod unity;
mod utmp;
mod vpk;
mod w4v;
mod wad;
mod wad_names;
mod xar;
mod xz;
mod wav;
mod webp;
mod whisper;
pub(crate) mod torchlegacy;
pub(crate) mod torchzip;
mod zip;
pub(crate) mod zlib;
pub mod zipdirectory;
mod zipentries;
mod zstd;
mod wasm;
pub mod wasm_disasm;
mod wasm_opcodes;

pub use adios::{adios_bp3, adios_bp4_data, adios_bp4_index, adios_bp4_metadata, adios_bp5_index, adios_bp5_metadata, adios_bp5_metametadata, adios_zip};
pub use aiff::aiff;
pub use ar::{ar, deb};
pub use arrow::{arrow, arrow_stream};
pub use asdf::asdf;
pub use avro::avro;
pub use appledouble::{appledouble, applesingle};
pub use aseprite::aseprite;
pub use au::au;
pub use bam::{bam, bgzf, bgzf_contents};
pub use bam_index::{bai, csi};
pub use bmp::bmp;
pub use bzip2::bzip2;
pub use cab::cab;
pub use braw::braw;
pub use bards_tale::bards_tale;
pub use bencode::bencode;
pub use cbor::cbor;
pub use claudetheme::claudetheme;
pub use cdf::cdf;
pub use cdrom::cdrom;
pub use cue::cue;
pub use coff::coff;
pub use compress::compress;
pub use corel::{cdr, cmx};
pub use cpio::cpio;
pub use dos::{com, dos};
pub use dtb::dtb;
pub use draco::draco;
pub use dv::dv;
pub use eml::eml;
pub use eps::eps;
pub use fits::{fits, fits_contents};
pub use flac::flac;
pub use elf::{bpf, elf};
pub use ne::ne;
pub use macho::macho;
pub use ne_disasm::Program as NeProgram;
pub use elf_disasm::Program as ElfProgram;
pub use gguf::gguf;
pub use git::{git_index, git_pack_index};
pub use godot::godot;
pub use godot_pck::godot_pck;
pub use godot_text::godot_text;
pub use gif::gif;
pub use grib::grib;
pub use bufr::bufr;
pub use grubenv::grubenv;
pub use gdbm::gdbm;
pub use gwf::gwf;
pub use gzip::gzip;
pub use uf2::{image as uf2_image, uf2, Image as Uf2Image};
pub use hackrffw::hackrffw;
pub use imxrt::imxrt;
pub use tascamfw::tascamfw;
pub use x8project::x8project;
pub use zc::zc;
pub use bfldr::bfldr;
pub use hdf4::hdf4;
pub use hdf5::hdf5;
pub use hdf5_folder::hdf5_zip;
pub use id3::id3;
pub use ilbm::ilbm;
pub use iso9660::iso9660;
pub use jpeg::jpeg;
pub use jpeg2000::jpeg2000;
pub use journal::journal;
pub use jxl::jxl;
pub use jxr::jxr;
pub use icc::icc;
pub use ico::ico;
pub use lha::lha;
pub use lnk::lnk;
pub use lz4::lz4;
pub use lzip::lzip;
pub use lzma::lzma;
pub use mat::mat;
pub use mca::mca;
pub use midi::midi;
pub use mkv::mkv;
pub use mp3::mp3;
pub use mp4::mp4;
pub use mseed::mseed;
pub use mseed3::mseed3;
pub use nes::nes;
pub use netcdf::netcdf;
pub use nifti::{analyze, nifti};
pub use npy::npy;
pub use ogg::ogg;
pub use old_mac::{binhex, compactpro, macbinary, stuffit};
pub use omf::omf;
pub use pe::pe;
pub use pak::pak;
pub use parquet::parquet;
pub use pcx::pcx;
pub use dbf::dbf;
pub use pdb::{pdb, pdb2};
pub use pdf::pdf;
pub use ppdb::ppdb;
pub use pi1::pi1;
pub use pickle::{familiar_pickle, joblib_pickle, pickle};
pub use picotron::{p64png, p64rom};
pub use psd::psd;
pub use bdb::bdb;
pub use c16::c16;
pub use pnm::pnm;
pub use qoi::qoi;
pub use rar4::rar4;
pub use rar5::rar5;
pub use rpm::rpm;
pub use rtf::rtf;
pub use sac::sac;
pub use segy::segy;
pub use sigproc::sigproc;
pub use guppi::guppi;
pub use vdif::vdif;
pub use dada::dada;
pub use presto::{inf::inf as presto_inf, pfd::pfd, rfifind::{mask as presto_mask, stats as presto_stats}, series::{dat as presto_dat, fft as presto_fft}};
pub use pico8::p8png;
pub use png::png;
pub use root::root;
pub use safetensors::safetensors;
pub use le::le;
pub use spp::spp;
pub use sqlite::{self_db, sqlite};
pub use sqlite_overflow::{payload as sqlite_payload, Payload as SqlitePayload};
pub use sevenzip::sevenzip;
pub use swf::swf;
pub use tap::tap;
pub use exp::exp;
pub use tar::tar;
pub use tdms::tdms;
pub use tga::tga;
pub use tiff::{camera_raw, tiff};
pub use thumbsdb::thumbsdb;
pub use xls::xls;
pub use tracker::{it, mod_file, s3m, xm};
pub use unity::{unity_assets, unity_bundle};
pub use utmp::utmp;
pub use vpk::vpk;
pub use w4v::w4v;
pub use wad::wad;
pub use xar::xar;
pub use xz::xz;
pub use wav::wav;
pub use webp::webp;
pub use whisper::whisper;
pub use torchlegacy::torch_legacy;
pub use torchzip::torch_zip;
pub use zip::{zarrzip, zip};
pub use joblibzfile::joblibzfile;
pub use zlib::zlib;
pub use zstd::zstd;
pub use wasm::wasm;
pub use wasm_disasm::Module as WasmModule;

pub use hdf5_other_files::{hdf5_other_files, Hdf5OtherFiles, OtherFiles};
pub use recognise::{hdf5_heap_names, sniff, sniff_ends, sniff_named, SNIFF_TAIL_WINDOW, SNIFF_WINDOW};

use crate::template::{Template, Ty};

/// A file that is JSON and nothing else. The values inside it are the
/// structure, and every one of them says where in the file it is written.
pub fn json() -> Template {
    Template::new("json", Ty::json())
}

/// OME-Zarr metadata is JSON. Keeping it as its own template makes the
/// store's root metadata identifiable without inventing a binary layout for
/// the separately stored Zarr chunks.
pub fn omezarr() -> Template {
    Template::new("omezarr", Ty::json())
}


/// A template the `rfid` module serves, by the name it is listed under.
fn rfid_template(name: &str) -> Template {
    rfid::template(name).expect("a template rfid serves")
}

/// Every built-in template, by the name a file is opened as.
///
/// This is the one list. It used to be three — the names a caller could pick
/// from, the match that turned a name into a template, and the signatures
/// `sniff` reads — and keeping three lists in step by hand is a way of
/// forgetting the third. Adding a format is now one line here, plus a
/// signature or a test in [`MAGIC`] or [`PROBES`] if the file announces
/// itself.
///
/// Each entry is handed the name it was found under, because a few templates
/// serve several: every camera maker's raw format is a TIFF whose fields that
/// maker chose, and the template says which maker on the strength of the name.
const BUILTIN: &[(&str, fn(&str) -> Template)] = &[
    ("png", |_| png()),
    // A PICO-8 cartridge: a PNG with the program in the low bits of the picture.
    ("p8png", |_| p8png()),
    ("aseprite", |_| aseprite()),
    ("braw", |_| braw()),
    ("swf", |_| swf()),
    ("zip", |_| zip()),
    ("wasm", |_| wasm()),
    ("mp4", |_| mp4()),
    ("mseed", |_| mseed()),
    ("mseed3", |_| mseed3()),
    ("mat", |_| mat()),
    ("sac", |_| sac()),
    ("nifti", |_| nifti()),
    ("analyze", |_| analyze()),
    ("segy", |_| segy()),
    ("mkv", |_| mkv()),
    ("dtb", |_| dtb()),
    ("draco", |_| draco()),
    ("dv", |_| dv()),
    ("iso9660", |_| iso9660()),
    ("id3", |_| id3()),
    ("mp3", |_| mp3()),
    ("wav", |_| wav()),
    ("w4v", |_| w4v()),
    ("midi", |_| midi()),
    ("mod", |_| mod_file()),
    ("s3m", |_| s3m()),
    ("xm", |_| xm()),
    ("it", |_| it()),
    ("spp", |_| spp()),
    ("sqlite", |_| sqlite()),
    ("self", |_| self_db()),
    ("pe", |_| pe()),
    ("coff", |_| coff()),
    ("omf", |_| omf()),
    ("msdos", |_| dos()),
    ("com", |_| com()),
    ("ne", |_| ne()),
    ("macho", |_| macho()),
    ("gguf", |_| gguf()),
    // Godot: a resource or a packed scene, the text forms of the same two,
    // and the pack a game ships in.
    ("godot", |_| godot()),
    ("godottext", |_| godot_text()),
    ("godotpck", |_| godot_pck()),
    ("root", |_| root()),
    ("whisper", |_| whisper()),
    ("safetensors", |_| safetensors()),
    ("claudetheme", |_| claudetheme()),
    // Proxmark3 tag dumps, one template per tag family, and the generic one.
    // Then each family's memory on its own, chosen by name and never
    // recognised. See `rfid`, whose test checks this list against its own.
    ("proxmark-mfc", rfid_template),
    ("proxmark-fm11rf08s", rfid_template),
    ("proxmark-mfu", rfid_template),
    ("proxmark-iclass", rfid_template),
    ("proxmark-st25tb", rfid_template),
    ("proxmark-iso15693", rfid_template),
    ("proxmark-t55xx", rfid_template),
    ("proxmark-em4x05", rfid_template),
    ("proxmark-em4x50", rfid_template),
    ("proxmark-hitag", rfid_template),
    ("proxmark-legic", rfid_template),
    ("proxmark-topaz", rfid_template),
    ("proxmark-lto", rfid_template),
    ("proxmark-cryptorf", rfid_template),
    ("proxmark-fudan", rfid_template),
    ("proxmark-ndef", rfid_template),
    ("proxmark-desfire", rfid_template),
    ("proxmark-mfp", rfid_template),
    ("proxmark", rfid_template),
    ("rfid-mfc-memory", rfid_template),
    ("rfid-mfu-memory", rfid_template),
    ("rfid-iclass-memory", rfid_template),
    ("rfid-st25tb-memory", rfid_template),
    ("rfid-iso15693-memory", rfid_template),
    ("rfid-t55xx-memory", rfid_template),
    ("rfid-em4x05-memory", rfid_template),
    ("rfid-em4x50-memory", rfid_template),
    ("rfid-hitag-memory", rfid_template),
    ("rfid-legic-memory", rfid_template),
    ("rfid-topaz-memory", rfid_template),
    ("rfid-lto-memory", rfid_template),
    ("rfid-cryptorf-memory", rfid_template),
    ("rfid-fudan-memory", rfid_template),
    ("rfid-ndef-memory", rfid_template),
    ("json", |_| json()),
    ("omezarr", |_| omezarr()),
    ("zarrzip", |_| zarrzip()),
    ("torchzip", |_| torch_zip()),
    ("torchlegacy", |_| torch_legacy()),
    ("bmp", |_| bmp()),
    ("pcx", |_| pcx()),
    ("dbf", |_| dbf()),
    ("tga", |_| tga()),
    ("au", |_| au()),
    ("flac", |_| flac()),
    ("pi1", |_| pi1()),
    ("nes", |_| nes()),
    ("p64rom", |_| p64rom()),
    ("p64png", |_| p64png()),
    ("netcdf", |_| netcdf()),
    ("grib", |_| grib()),
    ("bufr", |_| bufr()),
    ("npy", |_| npy()),
    ("asdf", |_| asdf()),
    ("avro", |_| avro()),
    ("ogg", |_| ogg()),
    ("fits", |_| fits()),
    // Radio telescope files with no FITS or HDF5 around them: a SIGPROC
    // filterbank, and GUPPI raw voltages.
    ("sigproc", |_| sigproc()),
    ("guppi", |_| guppi()),
    // VDIF voltage frames, and the PSRDADA header that comes beside them or
    // in front of the samples of a `.dada` file.
    ("vdif", |_| vdif()),
    ("dada", |_| dada()),
    // PRESTO's files: folded profiles, an interference mask and the statistics
    // it was made from, and a time series, its transform and the text file
    // that describes them.
    ("pfd", |_| pfd()),
    ("prestomask", |_| presto_mask()),
    ("prestostats", |_| presto_stats()),
    ("prestoinf", |_| presto_inf()),
    ("prestodat", |_| presto_dat()),
    ("prestofft", |_| presto_fft()),
    ("grubenv", |_| grubenv()),
    ("gzip", |_| gzip()),
    ("bgzf", |_| bgzf()),
    ("bam", |_| bam()),
    ("bai", |_| bai()),
    ("csi", |_| csi()),
    ("zlib", |_| zlib()),
    ("bzip2", |_| bzip2()),
    ("lzip", |_| lzip()),
    ("compress", |_| compress()),
    ("xz", |_| xz()),
    ("zstd", |_| zstd()),
    ("lz4", |_| lz4()),
    ("tar", |_| tar()),
    ("7z", |_| sevenzip()),
    ("rar4", |_| rar4()),
    ("rar5", |_| rar5()),
    ("gwf", |_| gwf()),
    ("tdms", |_| tdms()),
    // ADIOS2: a BP3 file, and each file of a BP4 or BP5 directory.
    ("adiosbp3", |_| adios_bp3()),
    ("adiosbp4idx", |_| adios_bp4_index()),
    ("adiosbp4md", |_| adios_bp4_metadata()),
    ("adiosbp4data", |_| adios_bp4_data()),
    ("adiosbp5idx", |_| adios_bp5_index()),
    ("adiosbp5md", |_| adios_bp5_metadata()),
    ("adiosbp5mmd", |_| adios_bp5_metametadata()),
    ("adioszip", |_| adios_zip()),
    ("hdf5zip", |_| hdf5_zip()),
    ("uf2", |_| uf2()),
    ("hackrffw", |_| hackrffw()),
    ("imxrt", |_| imxrt()),
    ("tascamfw", |_| tascamfw()),
    ("x8project", |_| x8project()),
    ("zc", |_| zc()),
    ("bfldr", |_| bfldr()),
    ("gif", |_| gif()),
    ("aiff", |_| aiff()),
    ("ilbm", |_| ilbm()),
    ("pnm", |_| pnm()),
    ("c16", |_| c16()),
    ("bdb", |_| bdb()),
    ("gdbm", |_| gdbm()),
    ("wad", |_| wad()),
    ("pak", |_| pak()),
    ("parquet", |_| parquet()),
    ("arrow", |_| arrow()),
    ("arrowstream", |_| arrow_stream()),
    ("hdf4", |_| hdf4()),
    ("cdf", |_| cdf()),
    ("cdrom", |_| cdrom()),
    ("cue", |_| cue()),
    ("vpk", |_| vpk()),
    ("mca", |_| mca()),
    ("tap", |_| tap()),
    ("exp", |_| exp()),
    ("lha", |_| lha()),
    ("lzma", |_| lzma()),
    ("lnk", |_| lnk()),
    ("cbor", |_| cbor()),
    ("bencode", |_| bencode()),
    ("pickle", |_| pickle()),
    ("picklefpf", |_| familiar_pickle()),
    ("joblib", |_| joblib_pickle()),
    ("joblibzfile", |_| joblibzfile()),
    ("cpio", |_| cpio()),
    ("ar", |_| ar()),
    ("rpm", |_| rpm()),
    ("cab", |_| cab()),
    ("xar", |_| xar()),
    ("deb", |_| deb()),
    ("gitindex", |_| git_index()),
    ("gitpackidx", |_| git_pack_index()),
    ("qoi", |_| qoi()),
    ("icc", |_| icc()),
    ("webp", |_| webp()),
    ("tiff", |_| tiff()),
    ("jxr", |_| jxr()),
    ("dng", camera_raw),
    ("nef", camera_raw),
    ("cr2", camera_raw),
    ("arw", camera_raw),
    ("orf", camera_raw),
    ("rw2", camera_raw),
    ("pef", camera_raw),
    ("srw", camera_raw),
    ("jpeg", |_| jpeg()),
    // A JPEG 2000 codestream, or the JP2 file one is kept in.
    ("jpeg2000", |_| jpeg2000()),
    // A JPEG XL codestream, or the container one is kept in.
    ("jxl", |_| jxl()),
    ("journal", |_| journal()),
    ("pdb", |_| pdb()),
    ("pdb2", |_| pdb2()),
    ("pdf", |_| pdf()),
    ("portablepdb", |_| ppdb()),
    ("hdf5", |_| hdf5()),
    ("appledouble", |_| appledouble()),
    ("applesingle", |_| applesingle()),
    ("macbinary", |_| macbinary()),
    ("binhex", |_| binhex()),
    ("stuffit", |_| stuffit()),
    ("compactpro", |_| compactpro()),
    ("bardstale", |_| bards_tale()),
    ("cdr", |_| cdr()),
    ("cmx", |_| cmx()),
    ("psd", |_| psd()),
    ("eps", |_| eps()),
    ("rtf", |_| rtf()),
    // One email or newsgroup post: `.eml`, and `.nws` from Outlook Express
    // and Windows Live Mail.
    ("eml", |_| eml()),
    ("utmp", |_| utmp()),
    ("unityassets", |_| unity_assets()),
    ("unitybundle", |_| unity_bundle()),
    ("thumbsdb", |_| thumbsdb()),
    ("xls", |_| xls()),
    ("ico", |_| ico()),
    ("elf", |_| elf()),
    ("le", |_| le()),
    ("bpf", |_| bpf()),
];

/// The names a caller may open a file as. The model importer's formats are
/// listed where that module lists them rather than copied to here, because a
/// copy of a hundred extensions is a copy that goes stale.
pub fn builtin_names() -> Vec<&'static str> {
    BUILTIN.iter().map(|(name, _)| *name).chain(assimp::NAMES.iter().copied()).collect()
}

/// The template a name opens, or nothing if this build has no such format.
pub fn builtin(name: &str) -> Option<Template> {
    if let Some((_, make)) = BUILTIN.iter().find(|(known, _)| *known == name) {
        return Some(make(name));
    }
    assimp::template(name)
}

/// The names of the bundled Kaitai Struct formats, each with the `ksy:` on the
/// front that [`template`] opens it by. After the builtins, because a builtin
/// is the format this project wrote and knows the corners of.
pub fn kaitai_names() -> Vec<String> {
    crate::ksy::bundled::names()
        .into_iter()
        .map(|id| format!("{}{id}", crate::ksy::bundled::PREFIX))
        .collect()
}

/// The names of the bundled ImHex patterns, each with the `hexpat:` on the
/// front that [`template`] opens it by.
pub fn hexpat_names() -> Vec<String> {
    crate::hexpat::bundled::names()
        .into_iter()
        .map(|id| format!("{}{id}", crate::hexpat::bundled::PREFIX))
        .collect()
}

/// The template any name opens: a builtin by its own name, a bundled Kaitai
/// format by `ksy:` and its `meta/id`, a bundled ImHex pattern by `hexpat:`
/// and the file's stem.
///
/// This is what a name from [`sniff`] should be handed to, since `sniff`
/// answers with either kind. The conversion report a description comes with is
/// dropped here; a caller that wants it, and the panel does, asks
/// [`crate::ksy::bundled::template`] or
/// [`crate::hexpat::bundled::template`] instead.
pub fn template(name: &str) -> Option<Template> {
    if let Some(id) = name.strip_prefix(crate::ksy::bundled::PREFIX) {
        return crate::ksy::bundled::template(id)?.ok().map(|c| c.template);
    }
    if let Some(id) = name.strip_prefix(crate::hexpat::bundled::PREFIX) {
        return crate::hexpat::bundled::template(id)?.ok().map(|c| c.template);
    }
    builtin(name)
}
