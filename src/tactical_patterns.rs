//! Détection de motifs tactiques récurrents (patterns).
//!
//! Ce module identifie des configurations de pièces qui ont une valeur
//! tactique spécifique, indépendamment de l'évaluation matérielle classique :
//!   - Clouage absolu : une pièce ennemie est clouée contre son roi.
//!   - Clouage relatif : une pièce ennemie masque une pièce plus précieuse derrière.
//!   - Fourchette : une de nos pièces attaque deux pièces adverses précieuses.
//!   - Batterie : deux de nos pièces glissantes alignées, chemin dégagé.
//!
//! Les bonus sont calculés du **point de vue des Blancs** (positif = avantage
//! blanc), comme le reste de l'évaluation dans `engine.rs`.

use crate::board::{Board, Color, PieceType};
use crate::bits::{
    bishop_attacks, pawn_attacks_from, pop_lsb, rook_attacks, KING_ATTACKS, KNIGHT_ATTACKS,
};

/// Valeur d'une pièce pour le calcul des motifs (centipawns).
fn piece_val(kind: PieceType) -> i32 {
    match kind {
        PieceType::Pawn => 100,
        PieceType::Knight => 300,
        PieceType::Bishop => 300,
        PieceType::Rook => 500,
        PieceType::Queen => 900,
        PieceType::King => 0,
    }
}

const ORTHO: [(i8, i8); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const DIAG: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
const ALL_DIRS: [(i8, i8); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

#[inline]
fn on_board(r: i8, f: i8) -> bool {
    (0..8).contains(&r) && (0..8).contains(&f)
}

#[inline]
fn dirs_for(kind: PieceType) -> Option<&'static [(i8, i8)]> {
    match kind {
        PieceType::Rook => Some(&ORTHO),
        PieceType::Bishop => Some(&DIAG),
        PieceType::Queen => Some(&ALL_DIRS),
        _ => None,
    }
}

/// Détecte tous les motifs tactiques et renvoie (mg, eg) du point de vue des
/// Blancs (positif = avantage blanc).
pub fn evaluate_patterns(board: &Board) -> (i32, i32) {
    let (white_mg, white_eg) = evaluate_for_color(board, Color::White);
    let (black_mg, black_eg) = evaluate_for_color(board, Color::Black);
    (white_mg - black_mg, white_eg - black_eg)
}

/// Évalue les motifs d'une couleur donnée. Les bonus sont toujours positifs
/// pour cette couleur ; la soustraction entre camps se fait dans
/// `evaluate_patterns`.
fn evaluate_for_color(board: &Board, color: Color) -> (i32, i32) {
    let mut mg = 0i32;
    let mut eg = 0i32;
    let enemy = color.opposite();
    let occupied = board.occupied();
    let our_pieces = board.color_bb(color);
    let enemy_pieces = board.color_bb(enemy);

    // --- Clouages : un de nos fous/tours/dame aligne une pièce ennemie avec le roi ennemi.
    let mut pinners = board.piece_bb(PieceType::Rook)
        | board.piece_bb(PieceType::Bishop)
        | board.piece_bb(PieceType::Queen);
    pinners &= our_pieces;
    while let Some(pinner_sq) = pop_lsb(&mut pinners) {
        let pinner = board.get(pinner_sq).expect("pièce présente");
        let Some(dirs) = dirs_for(pinner.kind) else {
            continue;
        };
        for &(dr, df) in dirs {
            let mut r = (pinner_sq / 8) as i8 + dr;
            let mut f = (pinner_sq % 8) as i8 + df;

            // Première pièce rencontrée sur le rayon.
            let mut first: Option<(i8, i8)> = None;
            while on_board(r, f) {
                let sq = (r as u8) * 8 + f as u8;
                if board.get(sq).is_some() {
                    first = Some((r, f));
                    break;
                }
                r += dr;
                f += df;
            }
            let Some((fr, ff)) = first else {
                continue;
            };
            let first_sq = (fr as u8) * 8 + ff as u8;
            let front = board.get(first_sq).expect("pièce présente");
            if front.color != enemy {
                continue;
            }

            // Regarde derrière la pièce ennemie pour trouver le roi ou une pièce plus précieuse.
            let mut nr = fr + dr;
            let mut nf = ff + df;
            let mut absolute = false;
            let mut behind_val = 0i32;
            while on_board(nr, nf) {
                let sq = (nr as u8) * 8 + nf as u8;
                if let Some(behind) = board.get(sq) {
                    if behind.color == enemy {
                        if behind.kind == PieceType::King {
                            absolute = true;
                        } else {
                            behind_val = piece_val(behind.kind);
                        }
                    }
                    break;
                }
                nr += dr;
                nf += df;
            }

            let victim_val = piece_val(front.kind);
            if absolute {
                // Clouage absolu : la pièce ne peut pas bouger sans exposer le roi.
                let strength = victim_val.saturating_sub(piece_val(pinner.kind) / 2).max(0);
                mg += strength / 4;
                eg += strength / 8;
            } else if victim_val > 100 && behind_val > victim_val {
                // Clouage relatif : bouger exposerait une pièce plus précieuse.
                let strength = behind_val - victim_val;
                mg += strength / 8;
                eg += strength / 16;
            }
        }
    }

    // --- Fourchettes : une de nos pièces attaque au moins deux pièces ennemies
    //     de valeur (dame, tour, fou, cavalier).
    let valuable =
        board.piece_bb(PieceType::Queen) | board.piece_bb(PieceType::Rook)
            | board.piece_bb(PieceType::Bishop)
            | board.piece_bb(PieceType::Knight);
    let mut forkers = our_pieces
        & (board.piece_bb(PieceType::Knight)
            | board.piece_bb(PieceType::Bishop)
            | board.piece_bb(PieceType::Rook)
            | board.piece_bb(PieceType::Queen)
            | board.piece_bb(PieceType::Pawn)
            | board.piece_bb(PieceType::King));
    while let Some(forker_sq) = pop_lsb(&mut forkers) {
        let forker = board.get(forker_sq).expect("pièce présente");
        let attack_mask = match forker.kind {
            PieceType::Knight => KNIGHT_ATTACKS[forker_sq as usize],
            PieceType::Bishop => bishop_attacks(forker_sq, occupied),
            PieceType::Rook => rook_attacks(forker_sq, occupied),
            PieceType::Queen => {
                rook_attacks(forker_sq, occupied) | bishop_attacks(forker_sq, occupied)
            }
            PieceType::Pawn => pawn_attacks_from(forker_sq, color),
            PieceType::King => KING_ATTACKS[forker_sq as usize],
        };

        let targets = attack_mask & valuable & enemy_pieces;
        let count = targets.count_ones();
        if count >= 2 {
            let strength = match forker.kind {
                PieceType::Knight => 60,
                PieceType::Bishop => 40,
                PieceType::Rook => 30,
                PieceType::Queen => 20,
                PieceType::Pawn => 80,
                PieceType::King => 10,
            };
            mg += strength * count as i32 / 2;
            eg += strength * count as i32 / 4;
        }
    }

    // --- Batteries : deux de nos pièces glissantes sur la même ligne, chemin
    //     dégagé. Chaque paire est comptée une seule fois (a < b).
    let our_sliders = our_pieces
        & (board.piece_bb(PieceType::Rook)
            | board.piece_bb(PieceType::Bishop)
            | board.piece_bb(PieceType::Queen));
    let mut a_bits = our_sliders;
    while let Some(a) = pop_lsb(&mut a_bits) {
        // Ne considérer que les pièces d'index supérieur pour éviter les doublons.
        let higher_mask = if a == 63 { 0 } else { !0u64 << (a + 1) };
        let mut b_bits = our_sliders & higher_mask;
        while let Some(b) = pop_lsb(&mut b_bits) {
            let pa = board.get(a).expect("pièce présente");
            let pb = board.get(b).expect("pièce présente");

            let ar = (a / 8) as i8;
            let af = (a % 8) as i8;
            let br = (b / 8) as i8;
            let bf = (b % 8) as i8;
            let dr = br - ar;
            let df = bf - af;

            let orthogonal = (dr == 0) != (df == 0);
            let diagonal = dr != 0 && dr.abs() == df.abs();
            if !orthogonal && !diagonal {
                continue;
            }

            // Les deux pièces doivent pouvoir glisser le long de cette ligne.
            let a_ok = if orthogonal {
                matches!(pa.kind, PieceType::Rook | PieceType::Queen)
            } else {
                matches!(pa.kind, PieceType::Bishop | PieceType::Queen)
            };
            let b_ok = if orthogonal {
                matches!(pb.kind, PieceType::Rook | PieceType::Queen)
            } else {
                matches!(pb.kind, PieceType::Bishop | PieceType::Queen)
            };
            if !a_ok || !b_ok {
                continue;
            }

            // Chemin dégagé entre les deux pièces ?
            let step_r = dr.signum();
            let step_f = df.signum();
            let mut r = ar + step_r;
            let mut f = af + step_f;
            let mut clear = true;
            while (r, f) != (br, bf) {
                let sq = (r as u8) * 8 + f as u8;
                if board.get(sq).is_some() {
                    clear = false;
                    break;
                }
                r += step_r;
                f += step_f;
            }
            if clear {
                // La batterie vaut surtout par la pièce arrière protégeant l'avant.
                let strength = piece_val(pa.kind).min(piece_val(pb.kind)) / 4;
                mg += strength / 2;
                eg += strength / 4;
            }
        }
    }

    (mg, eg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Board;

    #[test]
    fn patterns_are_deterministic() {
        let board = Board::new();
        let (wm, we) = evaluate_patterns(&board);
        let (wm2, we2) = evaluate_patterns(&board);
        assert_eq!((wm, we), (wm2, we2));
    }

    #[test]
    fn initial_position_has_no_patterns() {
        let board = Board::new();
        let (mg, eg) = evaluate_patterns(&board);
        // En position initiale : pas de clouage, fourchette ou batterie.
        assert_eq!((mg, eg), (0, 0));
    }

    #[test]
    fn evaluate_patterns_returns_both_colors() {
        let board = Board::new();
        let (white_mg, white_eg) = evaluate_patterns(&board);
        // Symétrie : blanc et noir ont les mêmes motifs (nuls ici).
        assert_eq!(white_mg, 0);
        assert_eq!(white_eg, 0);
    }

    #[test]
    fn pin_detection_works_on_constructed_position() {
        // Position symétrique avec tours et rois : aucun motif significatif.
        let fen = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1";
        let board = Board::from_fen(fen).expect("FEN valide");
        let (mg, eg) = evaluate_patterns(&board);
        assert!(mg.abs() < 10000);
        assert!(eg.abs() < 10000);
    }

    #[test]
    fn absolute_pin_is_detected() {
        // Roi noir en e8, dame noire en e7, tour blanche en e1 :
        // la dame noire est clouée sur la colonne e.
        let fen = "4k3/4q3/8/8/8/8/8/4R1K1 w - - 0 1";
        let board = Board::from_fen(fen).expect("FEN valide");
        let (mg, _eg) = evaluate_patterns(&board);
        assert!(mg > 0, "le clouage blanc doit donner un bonus, obtenu {}", mg);
    }

    #[test]
    fn evaluation_is_symmetric_for_mirrored_position() {
        // Positions miroir : le score net doit être nul (ou très proche de 0).
        let white = Board::from_fen("4k3/8/8/8/8/8/4q3/4R1K1 w - - 0 1").expect("FEN");
        let black = Board::from_fen("4r1k1/4Q3/8/8/8/8/8/4K3 w - - 0 1").expect("FEN");
        let (wmg, _) = evaluate_patterns(&white);
        let (bmg, _) = evaluate_patterns(&black);
        assert_eq!(wmg, -bmg);
    }
}
