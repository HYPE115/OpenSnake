//! Utilitaires 64 bits : tables d'attaques, rayons, magics et popcount matériel.
//!
//! Aucune dépendance externe. Les tables de base sont construites en `const` ;
//! les tables de glisseurs sont initialisées une seule fois, à la première
//! attaque, à partir des magics générés pour ce projet.

use crate::board::Color;
use std::sync::OnceLock;

#[inline]
pub const fn square_bit(sq: u8) -> u64 {
    1u64 << sq
}

const fn knight_attacks_from(sq: u8) -> u64 {
    let r = (sq / 8) as i8;
    let f = (sq % 8) as i8;
    let offsets = [
        (-2i8, -1i8),
        (-2, 1),
        (-1, -2),
        (-1, 2),
        (1, -2),
        (1, 2),
        (2, -1),
        (2, 1),
    ];
    let mut attacks = 0u64;
    let mut i = 0usize;
    while i < offsets.len() {
        let nr = r + offsets[i].0;
        let nf = f + offsets[i].1;
        if nr >= 0 && nr < 8 && nf >= 0 && nf < 8 {
            attacks |= square_bit((nr as u8) * 8 + nf as u8);
        }
        i += 1;
    }
    attacks
}

const fn king_attacks_from(sq: u8) -> u64 {
    let r = (sq / 8) as i8;
    let f = (sq % 8) as i8;
    let mut attacks = 0u64;
    let mut dr = -1i8;
    while dr <= 1 {
        let mut df = -1i8;
        while df <= 1 {
            let nr = r + dr;
            let nf = f + df;
            if (dr != 0 || df != 0) && nr >= 0 && nr < 8 && nf >= 0 && nf < 8 {
                attacks |= square_bit((nr as u8) * 8 + nf as u8);
            }
            df += 1;
        }
        dr += 1;
    }
    attacks
}

pub const KNIGHT_ATTACKS: [u64; 64] = {
    let mut table = [0u64; 64];
    let mut sq = 0u8;
    while sq < 64 {
        table[sq as usize] = knight_attacks_from(sq);
        sq += 1;
    }
    table
};

pub const KING_ATTACKS: [u64; 64] = {
    let mut table = [0u64; 64];
    let mut sq = 0u8;
    while sq < 64 {
        table[sq as usize] = king_attacks_from(sq);
        sq += 1;
    }
    table
};

/// Masque d'une colonne (utilisé pour compter les pions par colonne en SIMD).
pub const FILE_MASKS: [u64; 8] = [
    0x0101_0101_0101_0101,
    0x0202_0202_0202_0202,
    0x0404_0404_0404_0404,
    0x0808_0808_0808_0808,
    0x1010_1010_1010_1010,
    0x2020_2020_2020_2020,
    0x4040_4040_4040_4040,
    0x8080_8080_8080_8080,
];

const fn passed_pawn_mask_from(sq: u8, white: bool) -> u64 {
    let row = (sq / 8) as i8;
    let file = (sq % 8) as i8;
    let mut mask = 0u64;
    let mut step = 1i8;
    while step <= 7 {
        let r = if white { row + step } else { row - step };
        if r >= 0 && r < 8 {
            let mut df = -1i8;
            while df <= 1 {
                let f = file + df;
                if f >= 0 && f < 8 {
                    mask |= square_bit((r as u8) * 8 + f as u8);
                }
                df += 1;
            }
        }
        step += 1;
    }
    mask
}

/// Cases où un pion adverse empêche un pion d'être « passé ».
/// Index : `[0]` = pions blancs, `[1]` = pions noirs.
pub const PASSED_PAWN_MASK: [[u64; 64]; 2] = {
    let mut table = [[0u64; 64]; 2];
    let mut sq = 0u8;
    while sq < 64 {
        table[0][sq as usize] = passed_pawn_mask_from(sq, true);
        table[1][sq as usize] = passed_pawn_mask_from(sq, false);
        sq += 1;
    }
    table
};

/// Cases attaquées par un pion de `color` depuis `sq`.
#[inline]
pub fn pawn_attacks_from(sq: u8, color: Color) -> u64 {
    let r = (sq / 8) as i8;
    let f = (sq % 8) as i8;
    let dir = if color == Color::White { 1 } else { -1 };
    let nr = r + dir;
    if nr < 0 || nr > 7 {
        return 0;
    }
    let mut attacks = 0u64;
    if f > 0 {
        attacks |= square_bit(nr as u8 * 8 + (f - 1) as u8);
    }
    if f < 7 {
        attacks |= square_bit(nr as u8 * 8 + (f + 1) as u8);
    }
    attacks
}

const ROOK_DIRS: [(i8, i8); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const BISHOP_DIRS: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

/// Parcourt chaque rayon depuis la case source : le premier occupant arrête
/// le rayon. Itérer sur les bits d'un masque irait dans le mauvais sens pour
/// les directions négatives (du plus petit index vers le plus grand).
#[inline]
fn ray_attacks(sq: u8, occupancy: u64, dirs: &[(i8, i8); 4]) -> u64 {
    let mut attacks = 0u64;
    let r = (sq / 8) as i8;
    let f = (sq % 8) as i8;

    for &(dr, df) in dirs.iter() {
        let mut nr = r + dr;
        let mut nf = f + df;
        while nr >= 0 && nr < 8 && nf >= 0 && nf < 8 {
            let bit = square_bit((nr as u8) * 8 + nf as u8);
            attacks |= bit;
            if bit & occupancy != 0 {
                break;
            }
            nr += dr;
            nf += df;
        }
    }
    attacks
}

/// Attaque de glisseur sans table de magics, utilisée pour construire les
/// tables et comme référence dans les tests.
#[inline]
pub fn rook_attacks_ray(sq: u8, occupancy: u64) -> u64 {
    ray_attacks(sq, occupancy, &ROOK_DIRS)
}

#[inline]
pub fn bishop_attacks_ray(sq: u8, occupancy: u64) -> u64 {
    ray_attacks(sq, occupancy, &BISHOP_DIRS)
}

/// Magics générés pour ce moteur (occupations pertinentes hors bords).
/// La table correspondante est construite une fois au premier appel.
pub const ROOK_MAGICS: [u64; 64] = [
    0x1080018022704002, 0x8B4000A005900840, 0x09000A4100200012, 0x0200100408402200,
    0x0600020020083064, 0x0100020100040008, 0x0600010450881200, 0x8100028208412100,
    0x2001800040008021, 0x0000C02010004001, 0x0001002000401104, 0x1201002008100104,
    0x0904808008000400, 0x4004800400020080, 0x040A0002000801C4, 0x1D020001084408A2,
    0x41400080088A4620, 0x0C50004000200040, 0x0042020010804020, 0x0400210008100104,
    0x0828808004000800, 0x0600808002000400, 0x42010C0010090208, 0x0208020000408924,
    0x0040400080009020, 0x1040008080200042, 0x000A820200122240, 0x0010040040080040,
    0x0208008080040008, 0x5800200801041040, 0x0806004200410804, 0x4812004200041081,
    0x2040204000800080, 0x20400C4081002501, 0x0010002000801881, 0x1000801000800800,
    0x8004800800800401, 0x1800800400800200, 0x8219000401000200, 0x000008410200008C,
    0x0640802840008000, 0x3000201000404000, 0x9020220088420011, 0x20920041110A0020,
    0x0A04000800808006, 0x8400020004008080, 0x0089081002040081, 0x0401008044020001,
    0x0400800040002080, 0x82400042211A8100, 0x0410008010200080, 0x3080080010008080,
    0x0080080004008080, 0x0282020080040080, 0x0000100108820400, 0x0091340080410200,
    0x0082800020430013, 0x0208408012002102, 0x0464220008401282, 0x2100041000082101,
    0x0402000409605002, 0x2005004882040001, 0x1040409008410204, 0x0800408849040022,
];

pub const BISHOP_MAGICS: [u64; 64] = [
    0x00304C1084004200, 0x1010248805414041, 0x0121012412810184, 0x0804050202000200,
    0x02220210000504A0, 0x8406120A60000000, 0x8003580888080000, 0x0401048844202400,
    0x00004023121C1103, 0x00F0051004004080, 0x0000040904110401, 0x0400082082308C98,
    0x0000011040800006, 0x0000013010101000, 0xC088820110290400, 0x900A002128121040,
    0x20240040111C1900, 0x0030040851010400, 0x1034481000420042, 0x0080800802034004,
    0x2204004200A20000, 0x8415020080A00108, 0x0004001044028800, 0x00004A0700423004,
    0x00294000081A0800, 0x0088202C02042120, 0x8280404004040080, 0x040A080024004008,
    0x0001010000104010, 0x2814050008900080, 0x1000808001180800, 0x002100D002A20800,
    0x120420A080440423, 0x0684012000240440, 0x420C002800108080, 0x9080202020880080,
    0x2040020200062280, 0x0A30610640020042, 0x02900101002A2080, 0x0004010200042881,
    0x000410888405080C, 0x0821008290CC6000, 0x1200101088181000, 0x2000060204204200,
    0x2110081100400C00, 0x2022020A62008F00, 0x0220920428480100, 0x0038162042040048,
    0x4000640420482210, 0x840210422A100021, 0x0402048201412000, 0x415C400884040120,
    0x000000C420820200, 0x00601010B5084220, 0x60050842140C0001, 0x0A30C20801002000,
    0x0000820812020211, 0xC108004054100800, 0x0180081202013420, 0x0000170020208811,
    0x2408002440050101, 0x1890180408101109, 0x0021481104080054, 0x0050500E42404200,
];

const ROOK_DIRS_IDX: [i8; 4] = [1, -1, 8, -8];
const BISHOP_DIRS_IDX: [i8; 4] = [7, 9, -7, -9];

fn distance_to_edge(sq: u8, dir: i8) -> i32 {
    let r = (sq / 8) as i32;
    let f = (sq % 8) as i32;
    match dir {
        1 => 7 - f,
        -1 => f,
        8 => 7 - r,
        -8 => r,
        7 => (7 - r).min(f),
        9 => (7 - r).min(7 - f),
        -7 => r.min(7 - f),
        -9 => r.min(f),
        _ => 0,
    }
}

/// Occupations pertinentes : cases intérieures des rayons, bords exclus.
fn sliding_mask(sq: u8, dirs: &[i8; 4]) -> u64 {
    let mut out = 0u64;
    for &dir in dirs.iter() {
        let mut cur = sq as i32;
        for _ in 1..distance_to_edge(sq, dir) {
            cur += dir as i32;
            out |= square_bit(cur as u8);
        }
    }
    out
}

struct MagicEntry {
    mask: u64,
    magic: u64,
    shift: u32,
    offset: usize,
}

struct MagicTables {
    rook: [MagicEntry; 64],
    bishop: [MagicEntry; 64],
    rook_table: Vec<u64>,
    bishop_table: Vec<u64>,
}

static MAGIC_TABLES: OnceLock<MagicTables> = OnceLock::new();

fn build_entries(
    magics: &[u64; 64],
    dirs: &[i8; 4],
    rook: bool,
) -> ([MagicEntry; 64], Vec<u64>) {
    let mut masks = [0u64; 64];
    let mut sizes = [0usize; 64];
    let mut offsets = [0usize; 64];
    let mut total = 0usize;

    for sq in 0..64u8 {
        let mask = sliding_mask(sq, dirs);
        let bits = mask.count_ones();
        masks[sq as usize] = mask;
        sizes[sq as usize] = 1usize << bits;
        offsets[sq as usize] = total;
        total += sizes[sq as usize];
    }

    let mut table = vec![0u64; total];
    for sq in 0..64u8 {
        let mask = masks[sq as usize];
        let magic = magics[sq as usize];
        let shift = 64 - mask.count_ones();
        let offset = offsets[sq as usize];
        let mut occ = 0u64;
        for _ in 0..sizes[sq as usize] {
            let attacks = if rook {
                rook_attacks_ray(sq, occ)
            } else {
                bishop_attacks_ray(sq, occ)
            };
            let idx = offset + (((occ & mask).wrapping_mul(magic) >> shift) as usize);
            table[idx] = attacks;
            occ = occ.wrapping_sub(mask) & mask;
        }
    }

    let entries = std::array::from_fn(|i| MagicEntry {
        mask: masks[i],
        magic: magics[i],
        shift: 64 - masks[i].count_ones(),
        offset: offsets[i],
    });
    (entries, table)
}

fn build_magic_tables() -> MagicTables {
    let (rook, rook_table) = build_entries(&ROOK_MAGICS, &ROOK_DIRS_IDX, true);
    let (bishop, bishop_table) = build_entries(&BISHOP_MAGICS, &BISHOP_DIRS_IDX, false);
    MagicTables {
        rook,
        bishop,
        rook_table,
        bishop_table,
    }
}

#[inline]
fn tables() -> &'static MagicTables {
    MAGIC_TABLES.get_or_init(build_magic_tables)
}

#[inline]
fn magic_index(entry: &MagicEntry, occupancy: u64) -> usize {
    entry.offset + (((occupancy & entry.mask).wrapping_mul(entry.magic) >> entry.shift) as usize)
}

/// Attaques de tour via tables de magics (une multiplication + un accès mémoire).
#[inline]
pub fn rook_attacks(sq: u8, occupancy: u64) -> u64 {
    let t = tables();
    let entry = &t.rook[sq as usize];
    t.rook_table[magic_index(entry, occupancy)]
}

#[inline]
pub fn bishop_attacks(sq: u8, occupancy: u64) -> u64 {
    let t = tables();
    let entry = &t.bishop[sq as usize];
    t.bishop_table[magic_index(entry, occupancy)]
}

#[inline]
pub fn queen_attacks(sq: u8, occupancy: u64) -> u64 {
    rook_attacks(sq, occupancy) | bishop_attacks(sq, occupancy)
}

/// Retire et renvoie le bit de plus faible index.
#[inline]
pub fn pop_lsb(bits: &mut u64) -> Option<u8> {
    if *bits == 0 {
        return None;
    }
    let sq = bits.trailing_zeros() as u8;
    *bits &= *bits - 1;
    Some(sq)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "popcnt")]
unsafe fn popcount_hw(x: u64) -> u32 {
    std::arch::x86_64::_popcnt64(x as i64) as u32
}

/// Nombre de bits à 1, avec `POPCNT` matériel quand le CPU le supporte.
#[inline]
pub fn popcount(x: u64) -> u32 {
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("popcnt") {
            return unsafe { popcount_hw(x) };
        }
    }
    x.count_ones()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn for_each_subset(mask: u64, mut f: impl FnMut(u64)) {
        let mut occ = 0u64;
        loop {
            f(occ);
            occ = occ.wrapping_sub(mask) & mask;
            if occ == 0 {
                break;
            }
        }
    }

    #[test]
    fn attack_tables_have_expected_sizes() {
        assert_eq!(popcount(KNIGHT_ATTACKS[0]), 2);
        assert_eq!(popcount(KNIGHT_ATTACKS[28]), 8);
        assert_eq!(popcount(KING_ATTACKS[0]), 3);
        assert_eq!(popcount(KING_ATTACKS[28]), 8);
    }

    #[test]
    fn slider_attacks_stop_on_first_blocker() {
        // Tour en a1, occupant en a4 : a2, a3 et a4 sont attaqués, a5 non.
        let occ = square_bit(24);
        let attacks = rook_attacks(0, occ);
        assert_ne!(attacks & square_bit(16), 0);
        assert_ne!(attacks & square_bit(24), 0);
        assert_eq!(attacks & square_bit(32), 0);

        // Même chose vers le bas depuis a8 : a7 et a6 sont attaqués, a5 non.
        let occ_down = square_bit(40);
        let attacks_down = rook_attacks(56, occ_down);
        assert_ne!(attacks_down & square_bit(48), 0);
        assert_ne!(attacks_down & square_bit(40), 0);
        assert_eq!(attacks_down & square_bit(32), 0);
    }

    #[test]
    fn magic_attacks_match_ray_attacks_for_every_occupancy() {
        for sq in 0..64u8 {
            let rook_mask = sliding_mask(sq, &ROOK_DIRS_IDX);
            let bishop_mask = sliding_mask(sq, &BISHOP_DIRS_IDX);

            for_each_subset(rook_mask, |occ| {
                assert_eq!(
                    rook_attacks(sq, occ),
                    rook_attacks_ray(sq, occ),
                    "magic tour incohérent en {} occ={:016X}",
                    sq,
                    occ
                );
            });
            for_each_subset(bishop_mask, |occ| {
                assert_eq!(
                    bishop_attacks(sq, occ),
                    bishop_attacks_ray(sq, occ),
                    "magic fou incohérent en {} occ={:016X}",
                    sq,
                    occ
                );
            });
        }
    }

    #[test]
    fn file_masks_and_passed_masks_match_scalar_loops() {
        for file in 0..8u8 {
            let mut expected = 0u64;
            for row in 0..8u8 {
                expected |= square_bit(row * 8 + file);
            }
            assert_eq!(FILE_MASKS[file as usize], expected);
        }
        for sq in 0..64u8 {
            let row = sq / 8;
            let file = sq % 8;
            for white in [true, false] {
                let mut expected = 0u64;
                for other_row in 0..8u8 {
                    let ahead = if white { other_row > row } else { other_row < row };
                    if !ahead {
                        continue;
                    }
                    for other_file in file.saturating_sub(1)..=(file + 1).min(7) {
                        expected |= square_bit(other_row * 8 + other_file);
                    }
                }
                let ci = if white { 0 } else { 1 };
                assert_eq!(PASSED_PAWN_MASK[ci][sq as usize], expected);
            }
        }
    }

    #[test]
    fn popcount_matches_software_count() {
        for x in [0u64, 1, 0xFF00_FF00_FF00_FF00, u64::MAX] {
            assert_eq!(popcount(x), x.count_ones());
        }
    }
}
