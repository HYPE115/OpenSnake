//! Tables statiques partagées entre le plateau et l'évaluation.
//!
//! Elles sont construites en `const` : aucune initialisation à l'exécution,
//! aucune dépendance externe.

use crate::board::PieceType;

/// Index 0..6 dans l'ordre Pion, Cavalier, Fou, Tour, Dame, Roi.
pub const fn piece_index(kind: PieceType) -> usize {
    match kind {
        PieceType::Pawn => 0,
        PieceType::Knight => 1,
        PieceType::Bishop => 2,
        PieceType::Rook => 3,
        PieceType::Queen => 4,
        PieceType::King => 5,
    }
}

/// Contribution à la phase de jeu (24 = milieu de jeu complet).
pub const fn phase_value(kind: PieceType) -> i32 {
    match kind {
        PieceType::Knight | PieceType::Bishop => 1,
        PieceType::Rook => 2,
        PieceType::Queen => 4,
        _ => 0,
    }
}

const fn build_pst(kind: usize, endgame: bool) -> [i32; 64] {
    let mut table = [0i32; 64];
    let mut sq = 0usize;
    while sq < 64 {
        let r = (sq / 8) as i32;
        let f = (sq % 8) as i32;
        let center_file = if f < 4 { f } else { 7 - f };
        let center_rank = if r < 4 { r } else { 7 - r };
        let king_dist = if f > 4 { f - 4 } else { 4 - f };

        table[sq] = match kind {
            // Pions : avancer et occuper le centre vaut de plus en plus en finale.
            0 => {
                if endgame {
                    r * 11 + center_file * 3
                } else {
                    r * 5 + center_file * 5
                }
            }
            // Cavaliers : le centre est roi, les bords sont mauvais.
            1 => {
                if endgame {
                    2 + center_file * 5 + center_rank * 3
                } else {
                    4 + center_file * 7 + center_rank * 4 - if center_file == 0 { 8 } else { 0 }
                }
            }
            // Fous : un peu moins dépendants du centre que les cavaliers.
            2 => {
                if endgame {
                    3 + center_file * 4 + center_rank * 4
                } else {
                    4 + center_file * 4 + center_rank * 3
                }
            }
            // Tours : rester sur la première rangée au milieu de jeu, se centraliser en finale.
            3 => {
                if endgame {
                    center_file * 3 + r
                } else {
                    (if r == 0 { 8 } else { 0 }) + center_file * 2
                }
            }
            // Dames : centre modéré, activité en finale.
            4 => {
                if endgame {
                    center_file * 3 + center_rank * 3
                } else {
                    center_file * 2 + center_rank
                }
            }
            // Rois : abri au milieu de jeu, activité en finale.
            _ => {
                if endgame {
                    r * 7 + center_file * 4
                } else if r == 0 {
                    12 - king_dist * 2
                } else {
                    -(r * 10 + center_file * 5)
                }
            }
        };
        sq += 1;
    }
    table
}

pub const PST_MG: [[i32; 64]; 6] = [
    build_pst(0, false),
    build_pst(1, false),
    build_pst(2, false),
    build_pst(3, false),
    build_pst(4, false),
    build_pst(5, false),
];

pub const PST_EG: [[i32; 64]; 6] = [
    build_pst(0, true),
    build_pst(1, true),
    build_pst(2, true),
    build_pst(3, true),
    build_pst(4, true),
    build_pst(5, true),
];

/// `table_sq` est déjà orienté Blanc (`sq ^ 56` pour les Noirs).
#[inline]
pub const fn pst_raw(kind: usize, table_sq: usize, endgame: bool) -> i32 {
    if endgame {
        PST_EG[kind][table_sq]
    } else {
        PST_MG[kind][table_sq]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pst_tables_are_mirrored_for_black() {
        let white = pst_raw(piece_index(PieceType::Knight), 28, false);
        let black = pst_raw(piece_index(PieceType::Knight), 28 ^ 56, false);
        assert_eq!(white, black, "e4 et e5 doivent avoir la même valeur");
    }

    #[test]
    fn phase_counts_initial_material() {
        let phase = phase_value(PieceType::Queen) * 2
            + phase_value(PieceType::Rook) * 2
            + phase_value(PieceType::Bishop) * 2
            + phase_value(PieceType::Knight) * 2;
        assert_eq!(phase, 16);
    }
}
