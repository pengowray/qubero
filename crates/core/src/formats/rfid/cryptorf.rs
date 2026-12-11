//! CryptoRF dumps: FileType `cryptorf`.
//!
//! CryptoRF is Atmel's (now Microchip's) ISO 14443-B family: AT88RF04C, the
//! AT88SC0808CRF, 1616CRF, 3216CRF and 6416CRF. A tag has user memory, 512 bytes
//! to 8 KiB in 4 to 16 zones, and 256 bytes of configuration memory, with its
//! IDs, the access rules of each zone, the keys and the passwords.
//!
//! No Proxmark3 command saves the configuration memory. `hf cryptorf dump`
//! saves 64 or 512 bytes, read 4 at a time with the commands of ST's SRx tags
//! and not with CryptoRF's own, and leaves out the system block that it also
//! reads. At the commit below it sends bytes from the client's own stack as the
//! read command (issue 4064, fixed by pull request 4062), so what it saves may
//! not be from the tag's memory at all. `hf cryptorf esave` saves 1024 bytes of the Proxmark3's own emulator
//! memory. Nothing says which bytes of a CryptoRF tag those are, so they are
//! shown as blocks: of 4 bytes for the first two sizes and of 8 for any other.
//!
//! The configuration memory's layout is here for a memory of exactly 256 bytes
//! with a CryptoRF density code in byte 7, as another reader would save it. It is
//! mostly for the memory template. A card's maker can change the density code,
//! and such a memory reads as blocks.
//!
//! Sources:
//! - Atmel, "AT88SC0808CRF, AT88SC1616CRF, AT88SC3216CRF, AT88SC6416CRF,
//!   AT88RF04C Datasheet", 5276G, 01/2014: Appendix C (user memory), Appendix D
//!   (configuration memory maps), E.2 (registers), G (who can read what), H
//!   (access, password, key and device configuration registers), Tables I-3 to
//!   I-5 and J-8 to J-10 (attempt counters), M.2 (anticollision registers) and T.1
//!   (the serial number register).
//! - The Proxmark3 client at commit a40cdad2, `cmdhfcryptorf.c` and
//!   `fileutils.c`: what a dump has.
//!
//! Not checked: no file with a configuration memory was found. The data sheet
//! says both 0 and 1 for the default of the DCR's EGTL bit, so the bit's two
//! values are not named.

use super::docs_where_present;
use super::proxmark;
use crate::template::{Endian::Big, Expr as E, JsonSchema, Template, Ty as T, Until};

pub(super) fn template(name: &str) -> Template {
    let schema = JsonSchema::object(Some("Proxmark3 dump"), vec![("blocks", JsonSchema::table("blocks", proxmark::hex_block()))]);
    proxmark::template(name, schema, proxmark::joined_blocks(8, memory()))
}

/// The memory on its own. The dump has no `Card`, so this is the layout that
/// the dump's memory has.
pub(super) fn memory_template(name: &str) -> Template {
    Template::new(name, memory())
}

/// The configuration memory's length, and where its density code is.
const CONFIGURATION: i128 = 256;
const DENSITY_CODE: i128 = 7;

const RF04C: i128 = 0x22;
const SC0808: i128 = 0x33;
const SC1616: i128 = 0x44;
const SC3216: i128 = 0x54;
const SC6416: i128 = 0x64;
const DENSITY_CODES: &[(i128, &str)] = &[
    (RF04C, "AT88RF04C, 4 Kbit"),
    (SC0808, "AT88SC0808CRF, 8 Kbit"),
    (SC1616, "AT88SC1616CRF, 16 Kbit"),
    (SC3216, "AT88SC3216CRF, 32 Kbit"),
    (SC6416, "AT88SC6416CRF, 64 Kbit"),
];

fn bits(n: u32) -> T {
    T::UInt { bits: n, endian: Big }
}

fn bytes(n: i128) -> T {
    T::bytes(E::lit(n))
}

fn memory() -> T {
    // The density code of a memory that can be a configuration memory, or 0.
    let code = E::PeekIn { at: Box::new(E::lit(DENSITY_CODE * 8)), bits: 8, endian: Big };
    let density = E::cond(E::SpaceSize.equal_to(E::lit(CONFIGURATION)).both(E::readable(E::lit(DENSITY_CODE), E::lit(1))), code, E::lit(0));
    let sc16 = || configuration(Chip::Sc { zones: 16 });
    let by_density = T::switch(
        density,
        vec![(RF04C, configuration(Chip::Rf)), (SC0808, configuration(Chip::Sc { zones: 8 })), (SC1616, sc16()), (SC3216, sc16()), (SC6416, sc16())],
        proxmark::blocks(8),
    );
    T::sized(E::Remaining, T::switch(E::SpaceSize, vec![(64, srx_blocks()), (512, srx_blocks())], by_density))
}

/// What `hf cryptorf dump` saves.
fn srx_blocks() -> T {
    T::structure("CryptoRfDump", vec![("blocks", T::repeat(bytes(4), Until::End))])
        .field_elem_named_from("blocks", E::words("block {}", E::idx()))
        .field_doc("blocks", "The 4-byte blocks that hf cryptorf dump saves. A Proxmark3 client without the fix in pull request 4062 sends a wrong read command, and its blocks can't be relied on. The command reads the blocks with the commands of ST's SRx tags, which are not CryptoRF commands. It is not known which part of a CryptoRF tag's memory the blocks come from.")
}

/// Which configuration memory map a chip has.
#[derive(Clone, Copy, PartialEq)]
enum Chip {
    /// AT88RF04C: 4 zones, key registers, and password sets 0, 1, 2 and 7.
    Rf,
    /// The AT88SC parts: 8 or 16 zones, and 8 password sets.
    Sc { zones: i128 },
}

/// The 256 bytes of configuration memory.
fn configuration(chip: Chip) -> T {
    let zones = match chip {
        Chip::Rf => 4,
        Chip::Sc { zones } => zones,
    };
    let mut fields = vec![
        ("anticollision", anticollision(chip)),
        ("udsn", bytes(8)),
        ("dcr", device_configuration(chip)),
        ("identification_number", bytes(7)),
        ("zones", T::array(zone(chip), E::lit(zones))),
        ("reserved_zones", T::when(E::lit(i128::from(zones < 16)), bytes((16 - zones) * 2))),
        ("issuer_code", bytes(16)),
        ("key_sets", T::array(key_set(chip), E::lit(4))),
        ("secret_seeds", T::array(bytes(8), E::lit(4))),
    ];
    match chip {
        Chip::Sc { .. } => fields.push(("password_sets", T::array(password_set(chip), E::lit(8)))),
        Chip::Rf => fields.extend([("password_sets", T::array(password_set(chip), E::lit(3))), ("reserved_passwords", bytes(32)), ("password_set_7", password_set(chip))]),
    }
    fields.push(("forbidden", bytes(16)));
    let seeds = match chip {
        Chip::Rf => "Secret seeds G0 to G3: the authentication keys. A tag lets nobody read them once its SKY fuse is programmed.",
        Chip::Sc { .. } => "Secret seeds G0 to G3: the authentication keys. A tag lets nobody read them once its PER fuse is programmed, the last step before it is issued.",
    };
    let set_7 = "Password set 7. Its write password is the transport password, which protects the configuration memory until the PER fuse is programmed.";
    let sets = match chip {
        Chip::Rf => "Password sets 0 to 2. Once the PER fuse is programmed, a tag shows a set's passwords only to a reader that has given that set's write password.",
        Chip::Sc { .. } => "Password sets 0 to 7. Once the PER fuse is programmed, a tag shows a set's passwords only to a reader that has given that set's write password. The write password of set 7 is the transport password, which protects the configuration memory until the PER fuse is programmed.",
    };
    // Both are only for the AT88RF04C.
    let (set_7, machinery): (&[_], &[_]) = match chip {
        Chip::Rf => (&[("password_set_7", set_7)], &["reserved_zones", "reserved_passwords", "forbidden"]),
        Chip::Sc { .. } => (&[], &["reserved_zones", "forbidden"]),
    };
    let memory = T::structure("CryptoRfConfiguration", fields)
        .machinery(machinery)
        .field_elem_named_from("zones", E::words("zone {}", E::idx()))
        .field_elem_named_from("key_sets", E::words("key set {}", E::idx()))
        .field_elem_named_from("secret_seeds", E::words("seed {}", E::idx()))
        .field_elem_named_from("password_sets", E::words("password set {}", E::idx()))
        .doc("The configuration memory of a CryptoRF tag. Its user memory is separate.")
        .field_doc("anticollision", "The data that the tag sends when a reader looks for tags, and a few other registers.")
        .field_doc("udsn", "Unique die serial number (UDSN), written by Atmel. It can't be changed. The first 41 bits are the serial number, and the other 23 bits are lot data. On tags made before July 2008 this register is not unique to the tag.")
        .field_doc("dcr", "Device configuration register.")
        .field_doc("identification_number", "Identification number Nc, set by the card's issuer. Often the card's ID.")
        .field_doc("zones", "The passwords, authentication and encryption that a reader needs for each zone of the user memory.")
        .field_doc("issuer_code", "Set by the card's issuer.")
        .field_doc("key_sets", "The attempt counter, cryptogram and session key that go with each secret seed.")
        .field_doc("secret_seeds", seeds)
        .field_doc("password_sets", sets)
        .field_doc("forbidden", "Bytes 0xF0 to 0xFF. A tag lets nobody read or write them.");
    docs_where_present(memory, set_7)
}

const FRAME_SIZES: &[(i128, &str)] = &[
    (0x00, "16 bytes"),
    (0x10, "24 bytes"),
    (0x20, "32 bytes"),
    (0x30, "40 bytes"),
    (0x40, "48 bytes"),
    (0x50, "64 bytes"),
    (0x60, "96 bytes"),
    (0x70, "128 bytes"),
    (0x80, "256 bytes"),
];

const APPLICATION_FAMILIES: &[(i128, &str)] = &[
    (0x0, "proprietary"),
    (0x1, "transport"),
    (0x2, "financial"),
    (0x3, "identification"),
    (0x4, "telecom"),
    (0x5, "medical"),
    (0x6, "multimedia"),
    (0x7, "gaming"),
    (0x8, "data storage"),
    (0x9, "reserved"),
    (0xA, "reserved"),
    (0xB, "reserved"),
    (0xC, "reserved"),
    (0xD, "reserved"),
    (0xE, "travel documents"),
    (0xF, "reserved"),
];

/// Bytes 0x00 to 0x0F.
fn anticollision(chip: Chip) -> T {
    let afi = T::structure("Afi", vec![("family", T::enumeration("ApplicationFamily", bits(4), APPLICATION_FAMILIES)), ("subfamily", bits(4))]);
    let mut fields = vec![
        ("pupi", bytes(4)),
        ("application_data", bytes(3)),
        ("density_code", T::enumeration_hex("DensityCode", T::u8(), DENSITY_CODES)),
        ("rbmax", T::enumeration_hex("MaximumFrame", T::u8(), FRAME_SIZES)),
        ("afi", afi),
        ("mtz", bytes(2)),
    ];
    match chip {
        Chip::Rf => fields.extend([("cmc", bytes(2)), ("hwr", T::hex_number(T::u16(Big)))]),
        Chip::Sc { .. } => fields.push(("cmc", bytes(4))),
    }
    let registers = T::structure("AnticollisionRegisters", fields)
        .field_doc("pupi", "Pseudo-unique PICC identifier (PUPI): the tag's ID for ISO 14443-B. The card's issuer sets it.")
        .field_doc("application_data", "The first 3 bytes of the application data (APP), which the tag sends with its PUPI.")
        .field_doc("density_code", "The last byte of the application data. Atmel sets it to a code for the chip, and the card's maker can change it.")
        .field_doc("rbmax", "The largest frame the tag can receive.")
        .field_doc("afi", "Application family identifier (AFI).")
        .field_doc("mtz", "Memory test zone (MTZ): any reader can read and write it.")
        .field_doc("cmc", "Card manufacturer code (CMC). It often holds the production lot number.");
    docs_where_present(registers, &[("hwr", "Hardware revision (HWR), set by Atmel: 0xC2 and then the revision.")])
}

/// An option that is on when its bit is 0.
fn on_at_zero(name: &str) -> T {
    T::enumeration(name, bits(1), &[(0, "on"), (1, "off")])
}

/// Byte 0x18.
fn device_configuration(chip: Chip) -> T {
    let fields = match chip {
        Chip::Sc { .. } => vec![
            ("sme", on_at_zero("SupervisorMode")),
            ("ucr", on_at_zero("UnlimitedChecksumReads")),
            ("uat", on_at_zero("UnlimitedTrials")),
            ("eta", on_at_zero("ExtendedTrials")),
            ("egtl", bits(1)),
            ("rfu", bits(3)),
        ],
        Chip::Rf => vec![
            ("sme", on_at_zero("SupervisorMode")),
            ("rfu_6", bits(1)),
            ("uat", on_at_zero("UnlimitedTrials")),
            ("rfu_4", bits(1)),
            ("egtl", bits(1)),
            ("rfu_2", bits(1)),
            ("wcs", on_at_zero("WriteChecksumTimeout")),
            ("rcs", on_at_zero("ReadChecksum")),
        ],
    };
    let reserved: Vec<&str> = fields.iter().map(|(name, _)| *name).filter(|name| name.starts_with("rfu")).collect();
    let register = T::structure("DeviceConfiguration", fields).machinery(&reserved);
    docs_where_present(register, &[
        ("sme", "Supervisor mode: when on, the write password of set 7 gives read and write access to all passwords and their attempt counters."),
        ("ucr", "Unlimited checksum reads (UCR). For development only."),
        ("uat", "Unlimited authentication trials: when on, the authentication attempt counters are not used. For development only."),
        ("eta", "Extended trials: when on, a password or key locks after 8 failed attempts. When off, a password or key locks after 4 failed attempts."),
        ("egtl", "Extra guard time length (EGTL): whether the tag sends extra guard time between bytes."),
        ("wcs", "Write checksum timeout: when on, a write is aborted if the reader does not send the checksum within 77 ms."),
        ("rcs", "Read checksum (RCS): when on, a reader can send one Read Checksum command without resetting the tag's encryption."),
    ])
}

const PASSWORD_MODES: &[(i128, &str)] = &[(0b11, "no password"), (0b10, "password to write"), (0b01, "passwords to read and write"), (0b00, "passwords to read and write")];

const SC_SECURITY: &[(i128, &str)] = &[
    (0b111, "none"),
    (0b110, "encryption to read and write"),
    (0b101, "authentication to write"),
    (0b011, "authentication to read and write"),
    (0b001, "dual access authentication"),
    (0b000, "reserved"),
    (0b010, "reserved"),
    (0b100, "reserved"),
];

const RF_SECURITY: &[(i128, &str)] = &[
    (0b111, "none"),
    (0b110, "encryption to read and write"),
    (0b101, "authentication to write"),
    (0b100, "encryption to write"),
    (0b011, "authentication to read and write"),
    (0b010, "authentication to read, encryption to write"),
    (0b000, "reserved"),
    (0b001, "reserved"),
];

/// One zone's access register and its password register (on an AT88RF04C, its
/// key register). The bits are fields of their own, first bit 7.
fn zone(chip: Chip) -> T {
    // An AT88RF04C has the program only option in zone 1 alone.
    let is_zone_1 = || E::idx().equal_to(E::lit(1));
    let fields = match chip {
        Chip::Sc { .. } => vec![
            ("password", T::enumeration("PasswordMode", bits(2), PASSWORD_MODES)),
            ("security", T::enumeration("CommunicationSecurity", bits(3), SC_SECURITY)),
            ("write_lock_mode", on_at_zero("WriteLockMode")),
            ("modify_forbidden", on_at_zero("ModifyForbidden")),
            ("program_only", on_at_zero("ProgramOnly")),
            ("key_set", bits(2)),
            ("program_only_key_set", bits(2)),
            ("rfu", bits(1)),
            ("password_set", bits(3)),
        ],
        Chip::Rf => vec![
            ("password", T::enumeration("PasswordMode", bits(2), PASSWORD_MODES)),
            ("security", T::enumeration("CommunicationSecurity", bits(3), RF_SECURITY)),
            ("rfu_2", bits(1)),
            ("modify_forbidden", on_at_zero("ModifyForbidden")),
            ("program_only", T::when(is_zone_1(), on_at_zero("ProgramOnly"))),
            ("rfu_0", T::when(is_zone_1().negate(), bits(1))),
            ("key_set", bits(2)),
            ("read_only_key_set", bits(2)),
            ("rfu", bits(1)),
            ("password_set", bits(3)),
        ],
    };
    let reserved: Vec<&str> = fields.iter().map(|(name, _)| *name).filter(|name| name.starts_with("rfu")).collect();
    let access = T::structure("ZoneAccess", fields)
        .machinery(&reserved)
        .field_doc("password", "Which accesses to this zone need a password.")
        .field_doc("security", match chip {
            Chip::Sc { .. } => "Which accesses to this zone need authentication or encryption. With dual access authentication, key_set lets a reader read and write the zone, and program_only_key_set lets a reader read the zone and change bits from 1 to 0.",
            Chip::Rf => "Which accesses to this zone need authentication or encryption.",
        })
        .field_doc("modify_forbidden", "Modify forbidden (MDF): when on, the zone is read-only.")
        .field_doc("program_only", match chip {
            Chip::Sc { .. } => "Program only (PGO): when on, bits can be changed from 1 to 0, and not from 0 to 1.",
            Chip::Rf => "Program only (PGO): when on, bits can be changed from 1 to 0, and not from 0 to 1. Only zone 1 has this option.",
        })
        .field_doc("key_set", "The key set for authentication and encryption.")
        .field_doc("password_set", "The password set for this zone.");
    docs_where_present(access, &[
        ("write_lock_mode", "Write lock mode (WLM): when on, the zone is divided into groups of 8 bytes. The first byte of each group has 8 lock bits, one for each byte in the group."),
        ("program_only_key_set", "With dual access authentication, the key set that lets a reader read the zone and change bits from 1 to 0."),
        ("read_only_key_set", "The key set that lets a reader only read the zone."),
    ])
}

/// Attempt counters, by the byte that stands for each count. The first AT88SC
/// values are the coding for 4 attempts and the rest the one for 8.
const SC_ATTEMPTS: &[(i128, &str)] = &[
    (0xFF, "no failed attempts"),
    (0xEE, "1 failed attempt"),
    (0xCC, "2 failed attempts"),
    (0x88, "3 failed attempts"),
    (0xFE, "1 failed attempt"),
    (0xFC, "2 failed attempts"),
    (0xF8, "3 failed attempts"),
    (0xF0, "4 failed attempts"),
    (0xE0, "5 failed attempts"),
    (0xC0, "6 failed attempts"),
    (0x80, "7 failed attempts"),
    (0x00, "locked"),
];

const RF_ATTEMPTS: &[(i128, &str)] = &[
    (0x55, "no failed attempts"),
    (0x56, "1 failed attempt"),
    (0x59, "2 failed attempts"),
    (0x5A, "3 failed attempts"),
    (0x65, "4 failed attempts"),
    (0x66, "5 failed attempts"),
    (0x69, "6 failed attempts"),
    (0x6A, "7 failed attempts"),
    (0x95, "8 failed attempts"),
    (0x96, "9 failed attempts"),
    (0x99, "10 failed attempts"),
    (0x9A, "11 failed attempts"),
    (0xA5, "12 failed attempts"),
    (0xA6, "13 failed attempts"),
    (0xA9, "14 failed attempts"),
    (0xAA, "locked"),
];

fn attempts(chip: Chip) -> T {
    match chip {
        Chip::Rf => T::enumeration_hex("FailedAttempts", T::u8(), RF_ATTEMPTS),
        Chip::Sc { .. } => T::enumeration_hex("FailedAttempts", T::u8(), SC_ATTEMPTS),
    }
}

fn key_set(chip: Chip) -> T {
    let hidden = match chip {
        Chip::Rf => "Session encryption key, made new at each authentication. A tag lets nobody read it once its SKY fuse is programmed.",
        Chip::Sc { .. } => "Session encryption key, made new at each authentication. A tag lets nobody read it once its PER fuse is programmed.",
    };
    T::structure("KeySet", vec![("attempts", attempts(chip)), ("cryptogram", bytes(7)), ("session_key", bytes(8))])
        .field_doc("attempts", "Authentication attempt counter (AAC).")
        .field_doc("cryptogram", "The tag's side of the authentication exchange. It changes at each authentication.")
        .field_doc("session_key", hidden)
}

fn password_set(chip: Chip) -> T {
    T::structure("PasswordSet", vec![("write_attempts", attempts(chip)), ("write_password", bytes(3)), ("read_attempts", attempts(chip)), ("read_password", bytes(3))])
        .field_doc("write_attempts", "Password attempt counter (PAC) of the write password.")
        .field_doc("write_password", "Lets a reader write to a zone that uses this password set, and read it.")
        .field_doc("read_attempts", "Password attempt counter (PAC) of the read password.")
        .field_doc("read_password", "Lets a reader read, but not write to, a zone that uses this password set.")
}
