#![forbid(unsafe_code)]
// Hypher: https://github.com/typst/hypher; code is MIT/Apache-2.0.
// Tries retain the individual pattern licenses; see docs/hyphenation-trie-format.md.
#[repr(align(4))]
struct Aligned<const N: usize>([u8; N]);
static DE: Aligned<{ include_bytes!("../../data/hyph/de.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/de.bin"));
static EN: Aligned<{ include_bytes!("../../data/hyph/en.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/en.bin"));
static ES: Aligned<{ include_bytes!("../../data/hyph/es.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/es.bin"));
static FI: Aligned<{ include_bytes!("../../data/hyph/fi.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/fi.bin"));
static FR: Aligned<{ include_bytes!("../../data/hyph/fr.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/fr.bin"));
static IT: Aligned<{ include_bytes!("../../data/hyph/it.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/it.bin"));
static PL: Aligned<{ include_bytes!("../../data/hyph/pl.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/pl.bin"));
static PT: Aligned<{ include_bytes!("../../data/hyph/pt.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/pt.bin"));
static RU: Aligned<{ include_bytes!("../../data/hyph/ru.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/ru.bin"));
static SV: Aligned<{ include_bytes!("../../data/hyph/sv.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/sv.bin"));
static UK: Aligned<{ include_bytes!("../../data/hyph/uk.bin").len() }> =
    Aligned(*include_bytes!("../../data/hyph/uk.bin"));

// The inputs are embedded constants. Validate the complete file at compile
// time, including nodes that a particular word will never visit.
const fn valid(bytes: &[u8]) -> bool {
    if bytes.len() < 168 {
        return false;
    }
    let end = bytes.len() - 4;
    let mut check = end as u32;
    let mut i = 0;
    while i < end {
        check = check.wrapping_mul(16777619) ^ bytes[i] as u32;
        i += 1;
    }
    check == u32::from_le_bytes([bytes[end], bytes[end + 1], bytes[end + 2], bytes[end + 3]])
}

macro_rules! embedded {
    ($table:ident) => {
        if const { valid(&$table.0) } {
            Some(&$table.0)
        } else {
            Some(&[])
        }
    };
}

pub(super) fn trie(language: i32) -> Option<&'static [u8]> {
    match language {
        0 => embedded!(EN),
        1 => embedded!(FR),
        2 => embedded!(DE),
        3 => embedded!(RU),
        4 => embedded!(ES),
        5 => embedded!(IT),
        6 => embedded!(PL),
        7 => embedded!(SV),
        8 => embedded!(UK),
        9 => embedded!(FI),
        10 => embedded!(PT),
        _ => None,
    }
}
