use crate::bits::{
    bishop_attacks, pop_lsb, queen_attacks, rook_attacks, square_bit, FILE_MASKS, KNIGHT_ATTACKS,
    PASSED_PAWN_MASK,
};
use crate::board::{color_index, Board, Color, Move, PieceType};
use crate::config::EvalConfig;
use crate::move_gen::legal_moves;
use crate::simd;

pub const SCORE_MIN: f64 = 1.0;
pub const SCORE_MAX: f64 = 100.0;
pub const NEUTRAL_SCORE: f64 = 50.0;

const PAWN_VALUE: f64 = 100.0;
const KNIGHT_VALUE: f64 = 320.0;
const BISHOP_VALUE: f64 = 330.0;
const ROOK_VALUE: f64 = 500.0;
const QUEEN_VALUE: f64 = 900.0;
const KING_VALUE: f64 = 20000.0;

pub(crate) const PHASE_MAX: i32 = 24; // 2 dames (4) + 2 tours (2) + 2 fous (1) + 2 cavaliers (1)

const BISHOP_MG: [i32; 8] = [0, 0, 15, 25, 25, 15, 0, 0];
const BISHOP_EG: [i32; 8] = [0, 8, 16, 24, 24, 16, 8, 0];

pub fn piece_value(kind: PieceType) -> f64 {
    match kind {
        PieceType::Pawn => PAWN_VALUE,
        PieceType::Knight => KNIGHT_VALUE,
        PieceType::Bishop => BISHOP_VALUE,
        PieceType::Rook => ROOK_VALUE,
        PieceType::Queen => QUEEN_VALUE,
        PieceType::King => KING_VALUE,
    }
}

fn sign_of(color: Color) -> i32 {
    if color == Color::White {
        1
    } else {
        -1
    }
}

fn material_value(kind: PieceType, endgame: bool, cfg: &EvalConfig) -> i32 {
    let mg = match kind {
        PieceType::Pawn => cfg.pawn_value,
        PieceType::Knight => cfg.knight_value,
        PieceType::Bishop => cfg.bishop_value,
        PieceType::Rook => cfg.rook_value,
        PieceType::Queen => cfg.queen_value,
        PieceType::King => 0, // toujours présent des deux côtés : sa valeur s'annule.
    };
    let eg = match kind {
        PieceType::Pawn => cfg.pawn_value + 20,
        PieceType::Knight => cfg.knight_value - 10,
        PieceType::Bishop => cfg.bishop_value + 10,
        PieceType::Rook => cfg.rook_value + 40,
        PieceType::Queen => cfg.queen_value + 80,
        PieceType::King => 0,
    };
    EvalConfig::scale(if endgame { eg } else { mg }, cfg.material_pct)
}

fn pawn_structure(board: &Board, pawn_files: &[[i32; 8]; 2], cfg: &EvalConfig) -> (i32, i32) {
    let mut mg = 0;
    let mut eg = 0;

    for color in [Color::White, Color::Black] {
        let ci = color_index(color);
        let enemy = color.opposite();
        let s = sign_of(color);
        let mut color_mg = 0;
        let mut color_eg = 0;

        let mut pawns = board.piece_bb(PieceType::Pawn) & board.color_bb(color);
        let enemy_pawns_bb = board.piece_bb(PieceType::Pawn) & board.color_bb(enemy);
        let mut squares = [0u8; 64];
        let mut count = 0usize;
        while let Some(sq) = pop_lsb(&mut pawns) {
            squares[count] = sq;
            count += 1;
        }

        // Les tests « pion passé » sont regroupés par 4 : un seul AND
        // vectorisé par paquet au lieu d'une boucle imbriquée par pion.
        let mut i = 0usize;
        while i < count {
            let batch = (count - i).min(4);
            let mut blockers = [0u64; 4];
            for k in 0..batch {
                blockers[k] = enemy_pawns_bb & PASSED_PAWN_MASK[ci][squares[i + k] as usize];
            }
            let blocked = simd::any_nonzero4(&blockers);

            for k in 0..batch {
                let sq = squares[i + k];
                let file = board.col(sq) as usize;
                let row = board.row(sq);

                // Pions doublés.
                if pawn_files[ci][file] > 1 {
                    color_mg -= EvalConfig::scale(10, cfg.doubled_pawn_pct);
                    color_eg -= EvalConfig::scale(15, cfg.doubled_pawn_pct);
                }

                // Pions isolés.
                let neighbors = (file > 0 && pawn_files[ci][file - 1] > 0)
                    || (file < 7 && pawn_files[ci][file + 1] > 0);
                if !neighbors {
                    color_mg -= EvalConfig::scale(12, cfg.isolated_pawn_pct);
                    color_eg -= EvalConfig::scale(18, cfg.isolated_pawn_pct);
                }

                // Pions passés : aucun pion adverse sur les colonnes voisines devant lui.
                if blocked & (1 << k) == 0 {
                    let relative = if color == Color::White {
                        row as usize
                    } else {
                        7 - row as usize
                    };
                    color_mg += EvalConfig::scale(BISHOP_MG[relative], cfg.passed_pawn_pct);
                    color_eg += EvalConfig::scale(BISHOP_EG[relative], cfg.passed_pawn_pct);
                }
            }
            i += batch;
        }

        mg += EvalConfig::scale(s * color_mg, cfg.pawn_structure_pct);
        eg += EvalConfig::scale(s * color_eg, cfg.pawn_structure_pct);
    }

    (mg, eg)
}

fn rook_file_bonus(board: &Board, pawn_files: &[[i32; 8]; 2], cfg: &EvalConfig) -> (i32, i32) {
    let mut mg = 0;
    let mut eg = 0;
    let rooks = board.piece_bb(PieceType::Rook);

    for color in [Color::White, Color::Black] {
        let ci = color_index(color);
        let enemy = 1 - ci;
        let s = sign_of(color);
        let mut pieces = rooks & board.color_bb(color);
        while let Some(sq) = pop_lsb(&mut pieces) {
            let file = board.col(sq) as usize;
            let bonus = if pawn_files[ci][file] == 0 {
                if pawn_files[enemy][file] == 0 {
                    (25, 10) // colonne ouverte
                } else {
                    (10, 5) // colonne semi-ouverte
                }
            } else {
                (0, 0)
            };
            mg += EvalConfig::scale(s * bonus.0, cfg.rook_file_pct);
            eg += EvalConfig::scale(s * bonus.1, cfg.rook_file_pct);
        }
    }
    (mg, eg)
}

fn bishop_pair_bonus(board: &Board, bishops: &[i32; 2], cfg: &EvalConfig) -> (i32, i32) {
    let mut mg = 0;
    let mut eg = 0;
    for color in [Color::White, Color::Black] {
        if bishops[color_index(color)] >= 2 {
            let s = sign_of(color);
            mg += EvalConfig::scale(s * 30, cfg.bishop_pair_pct);
            eg += EvalConfig::scale(s * 45, cfg.bishop_pair_pct);
        }
    }
    let _ = board;
    (mg, eg)
}

fn mobility_bonus(board: &Board, cfg: &EvalConfig) -> (i32, i32) {
    let mut mg = 0;
    let mut eg = 0;
    let occupied = board.occupied();
    let white = board.color_bb(Color::White);
    let black = board.color_bb(Color::Black);
    let kinds = [
        PieceType::Knight,
        PieceType::Bishop,
        PieceType::Rook,
        PieceType::Queen,
    ];

    // On regroupe les pièces du même type (toutes couleurs confondues) par
    // paquets de 4 : les masques d'attaque sont comptés en SIMD.
    for &kind in &kinds {
        let mut squares = [0u8; 64];
        let mut signs = [0i32; 64];
        let mut count = 0usize;
        for color in [Color::White, Color::Black] {
            let s = sign_of(color);
            let mut pieces = board.piece_bb(kind) & board.color_bb(color);
            while let Some(sq) = pop_lsb(&mut pieces) {
                squares[count] = sq;
                signs[count] = s;
                count += 1;
            }
        }

        let mut i = 0usize;
        while i < count {
            let batch = (count - i).min(4);
            let mut masks = [0u64; 4];
            for k in 0..batch {
                let sq = squares[i + k];
                let own = if signs[i + k] > 0 { white } else { black };
                let targets = match kind {
                    PieceType::Knight => KNIGHT_ATTACKS[sq as usize],
                    PieceType::Bishop => bishop_attacks(sq, occupied),
                    PieceType::Rook => rook_attacks(sq, occupied),
                    PieceType::Queen => queen_attacks(sq, occupied),
                    _ => 0,
                };
                masks[k] = targets & !own;
            }
            let counts = simd::popcount4(&masks);

            for k in 0..batch {
                let mobility = counts[k] as i32;
                let (bonus_mg, bonus_eg) = match kind {
                    PieceType::Knight | PieceType::Bishop => (mobility * 4, mobility * 5),
                    PieceType::Rook => (mobility * 2, mobility * 3),
                    PieceType::Queen => (mobility, mobility * 2),
                    _ => (0, 0),
                };
                let s = signs[i + k];
                mg += EvalConfig::scale(s * bonus_mg, cfg.mobility_pct);
                eg += EvalConfig::scale(s * bonus_eg, cfg.mobility_pct);
            }
            i += batch;
        }
    }
    (mg, eg)
}

fn king_safety(board: &Board, queens: &[i32; 2], cfg: &EvalConfig) -> (i32, i32) {
    let mut mg = 0;
    let mut eg = 0;

    for color in [Color::White, Color::Black] {
        let enemy = color.opposite();
        let s = sign_of(color);
        let king_sq = board.king_square(color);
        let king_row = board.row(king_sq) as i8;
        let king_file = board.col(king_sq) as i8;
        let dir = if color == Color::White { 1 } else { -1 };
        let own_pawns = board.piece_bb(PieceType::Pawn) & board.color_bb(color);

        let mut missing_shield = 0;
        for df in [-1i8, 0, 1] {
            let file = king_file + df;
            if !(0..8).contains(&file) {
                continue;
            }
            let mut shielded = false;
            for step in 1..=2i8 {
                let row = king_row + dir * step;
                if !(0..8).contains(&row) {
                    continue;
                }
                let sq = board.square_index(row as u8, file as u8);
                if own_pawns & square_bit(sq) != 0 {
                    shielded = true;
                    break;
                }
            }
            if !shielded {
                missing_shield += 1;
            }
        }

        let enemy_queen = queens[color_index(enemy)] > 0;
        let mg_penalty = missing_shield * 12 + if enemy_queen { missing_shield * 14 } else { 0 };
        let eg_penalty = missing_shield * 3;
        let home_square = if color == Color::White { 4 } else { 60 };
        let home_bonus = if king_sq == home_square { 12 } else { 0 };

        mg += EvalConfig::scale(s * (home_bonus - mg_penalty), cfg.king_safety_pct);
        eg += EvalConfig::scale(s * (home_bonus / 2 - eg_penalty), cfg.king_safety_pct);
    }
    (mg, eg)
}

fn threat_bonus(board: &Board, cfg: &EvalConfig) -> (i32, i32) {
    let mut mg = 0;
    let mut eg = 0;

    let pawns_and_kings = board.piece_bb(PieceType::Pawn) | board.piece_bb(PieceType::King);

    for color in [Color::White, Color::Black] {
        let attacker = color.opposite();
        let s = sign_of(attacker);
        let mut pieces = board.occupied() & !pawns_and_kings & board.color_bb(color);
        while let Some(sq) = pop_lsb(&mut pieces) {
            if board.is_attacked(sq, attacker) {
                let victim_kind = board.get(sq).expect("pièce présente").kind;
                let base = match victim_kind {
                    PieceType::Knight | PieceType::Bishop => 10,
                    PieceType::Rook => 15,
                    PieceType::Queen => 25,
                    _ => 0,
                };
                mg += EvalConfig::scale(s * base, cfg.threats_pct);
                eg += EvalConfig::scale(s * (base / 2), cfg.threats_pct);
            }
        }
    }
    (mg, eg)
}

/// Raw evaluation in centipawns (positive = good for White), avec la config par défaut.
pub fn evaluate(board: &Board) -> f64 {
    evaluate_with(board, &EvalConfig::new())
}

/// Raw evaluation in centipawns, avec tous les poidsréglables.
/// Tapered evaluation : mélange milieu de jeu / finale selon la phase de la partie.
pub fn evaluate_with(board: &Board, cfg: &EvalConfig) -> f64 {
    let mut mg = 0i32;
    let mut eg = 0i32;
    let mut pawn_files = [[0i32; 8]; 2];

    // Matériel + tables case-pièce depuis les accumulateurs incrémentaux du
    // plateau : plus de boucle sur 64 cases pour reconstruire ces termes.
    let (pst_mg, pst_eg) = board.pst_accumulator();
    mg += EvalConfig::scale(pst_mg, cfg.pst_pct);
    eg += EvalConfig::scale(pst_eg, cfg.pst_pct);

    let material_kinds = [
        PieceType::Pawn,
        PieceType::Knight,
        PieceType::Bishop,
        PieceType::Rook,
        PieceType::Queen,
    ];
    for color in [Color::White, Color::Black] {
        let ci = color_index(color);
        let s = sign_of(color);
        for &kind in &material_kinds {
            let count = board.piece_count(color, kind);
            if count != 0 {
                mg += s * count * material_value(kind, false, cfg);
                eg += s * count * material_value(kind, true, cfg);
            }
        }

        // Comptage des pions par colonne : 4 masques de colonne popcountés en
        // SIMD, puis 4 autres. Équivalent à une boucle sur les pions.
        let pawns = board.piece_bb(PieceType::Pawn) & board.color_bb(color);
        let mut masks = [0u64; 4];
        for file in 0..4 {
            masks[file] = pawns & FILE_MASKS[file];
        }
        let counts = simd::popcount4(&masks);
        for file in 0..4 {
            pawn_files[ci][file] = counts[file] as i32;
        }
        for file in 4..8 {
            masks[file - 4] = pawns & FILE_MASKS[file];
        }
        let counts = simd::popcount4(&masks);
        for file in 4..8 {
            pawn_files[ci][file] = counts[file - 4] as i32;
        }
    }

    let bishops = [
        board.piece_count(Color::White, PieceType::Bishop),
        board.piece_count(Color::Black, PieceType::Bishop),
    ];
    let queens = [
        board.piece_count(Color::White, PieceType::Queen),
        board.piece_count(Color::Black, PieceType::Queen),
    ];
    let phase = board.eval_phase();

    // Structure de pions (isolés, doublés, passés).
    let (pawn_mg, pawn_eg) = pawn_structure(board, &pawn_files, cfg);
    mg += pawn_mg;
    eg += pawn_eg;

    // Colonnes ouvertes / semi-ouvertes pour les tours.
    let (rook_mg, rook_eg) = rook_file_bonus(board, &pawn_files, cfg);
    mg += rook_mg;
    eg += rook_eg;

    // Couple de fous, mobilité, sécurité du roi, menaces.
    let (bishop_mg, bishop_eg) = bishop_pair_bonus(board, &bishops, cfg);
    let (mob_mg, mob_eg) = mobility_bonus(board, cfg);
    let (king_mg, king_eg) = king_safety(board, &queens, cfg);
    let (threat_mg, threat_eg) = threat_bonus(board, cfg);
    mg += bishop_mg + mob_mg + king_mg + threat_mg;
    eg += bishop_eg + mob_eg + king_eg + threat_eg;

    // Motifs tactiques (clouage, fourchette, batterie) : bonus positionnel
    // qui récompense les configurations avantageuses.
    if cfg.use_tactical_patterns {
        let (pattern_mg, pattern_eg) = crate::tactical_patterns::evaluate_patterns(board);
        let pattern_mg = EvalConfig::scale(pattern_mg, cfg.tactical_patterns_pct);
        let pattern_eg = EvalConfig::scale(pattern_eg, cfg.tactical_patterns_pct);
        mg += pattern_mg;
        eg += pattern_eg;
    }

    // Évaluation positionnelle adaptative (optionnelle, désactivée par défaut) :
    // ajustement borné, du point de vue des Blancs, selon les déséquilibres
    // détectés (paire de fous, matériel, sécurité du roi).
    if cfg.use_adaptive_eval {
        let (white_w, black_w) = crate::adaptive_eval::compute_adaptive_weights(board);
        let relative = (white_w.material_pct - black_w.material_pct)
            + (white_w.bishop_mobility_pct - black_w.bishop_mobility_pct)
            + (white_w.king_safety_pct - black_w.king_safety_pct);
        let adaptive_adjust = (relative / 2).clamp(-40, 40);
        mg += adaptive_adjust;
        eg += adaptive_adjust;
    }

    if cfg.tempo_cp != 0 {
        let tempo = if board.turn == Color::White {
            cfg.tempo_cp
        } else {
            -cfg.tempo_cp
        };
        mg += tempo;
        eg += tempo;
    }

    let raw = if !cfg.tapered {
        mg as f64
    } else {
        let phase = phase.min(PHASE_MAX);
        ((mg * phase + eg * (PHASE_MAX - phase)) / PHASE_MAX) as f64
    };
    // Modèle de valeur appris par renforcement (Monte-Carlo / TD(1)) :
    // désactivé par défaut (`UseRlEval=false`), sinon mélange borné avec
    // l'évaluation classique. Voir `src/rl.rs`.
    let after_rl = crate::rl::blend_score(board, raw);
    // Apprentissage par renforcement from scratch (self-play) :
    // désactivé par défaut (`UseSelfPlay=false`), mélange borné avec le
    // résultat précédent. Voir `src/selfplay.rs`.
    let after_selfplay = crate::selfplay::blend_score(board, after_rl);
    // NNUE full : backprop sur les deux couches (w1+b1+w2+b2), pure Rust.
    // Désactivé par défaut (`UseNNUEFull=false`), mélange borné.
    crate::nnue_full::blend_score(board, phase.min(24), after_selfplay)
}

/// Convert a centipawn evaluation into the 1-100 score scale.
/// Neutral positions score 50, +100 score means one pawn advantage for the side evaluated.
pub fn to_score(eval_centipawns: f64) -> f64 {
    let pawns = eval_centipawns / 100.0;
    (NEUTRAL_SCORE + NEUTRAL_SCORE * pawns).clamp(SCORE_MIN, SCORE_MAX)
}

/// Evaluation in the 1-100 score scale, from the point of view of `color`.
pub fn evaluate_for(board: &Board, color: Color) -> f64 {
    let eval = evaluate(board);
    let perspective = if color == Color::White { eval } else { -eval };
    to_score(perspective)
}

pub struct ScoredMove {
    pub move_: Move,
    pub score: f64,
    pub eval_centipawns: f64,
}

impl std::fmt::Display for ScoredMove {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} (score {:.6}/100, {:.6} centipawns)",
            self.move_, self.score, self.eval_centipawns
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameStatus {
    Ongoing,
    Checkmate,
    Stalemate,
}

pub fn status(board: &Board) -> GameStatus {
    if !legal_moves(board).is_empty() {
        return GameStatus::Ongoing;
    }
    if board.is_in_check(board.turn) {
        GameStatus::Checkmate
    } else {
        GameStatus::Stalemate
    }
}

pub struct Engine;

impl Engine {
    pub fn new() -> Self {
        Engine
    }

    /// Score the current position on the 1-100 scale for the given color.
    pub fn score(&self, board: &Board, color: Color) -> f64 {
        evaluate_for(board, color)
    }

    /// Find the best move in the current position.
    pub fn best_move(&self, board: &Board) -> Option<ScoredMove> {
        self.best_moves(board, 1).into_iter().next()
    }

    /// Find the best moves in the current position, sorted by score (best first).
    pub fn best_moves(&self, board: &Board, count: usize) -> Vec<ScoredMove> {
        let color = board.turn;
        let mut scored: Vec<ScoredMove> = Vec::new();

        for m in legal_moves(board) {
            let mut next = *board;
            next.make_move(&m);
            let eval = evaluate(&next);
            let mover_eval = if color == Color::White { eval } else { -eval };
            scored.push(ScoredMove {
                move_: m,
                score: to_score(mover_eval),
                eval_centipawns: mover_eval,
            });
        }

        scored.sort_by(|a, b| {
            // Critère principal : centipawns bruts (précision maximale, ex: 64.532168)
            // Cela permet de départager deux coups qui auraient le même score 1-100 arrondi.
            b.eval_centipawns
                .partial_cmp(&a.eval_centipawns)
                .unwrap()
                .then(b.score.partial_cmp(&a.score).unwrap())
        });
        scored.truncate(count);
        scored
    }
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits::popcount;
    use crate::{alg_to_square, PieceType};

    fn parse_move(uci: &str) -> Move {
        let from = alg_to_square(&uci[0..2]).unwrap();
        let to = alg_to_square(&uci[2..4]).unwrap();
        let promotion = match uci.as_bytes().get(4) {
            Some(b'q') => Some(PieceType::Queen),
            Some(b'r') => Some(PieceType::Rook),
            Some(b'b') => Some(PieceType::Bishop),
            Some(b'n') => Some(PieceType::Knight),
            _ => None,
        };
        Move::new(from, to, promotion)
    }

    fn assert_eval_matches_rebuilt(board: &Board, cfg: &EvalConfig) {
        let rebuilt = Board::from_fen(&board.to_fen()).expect("FEN exporté doit être valide");
        let incremental = evaluate_with(board, cfg);
        let rebuilt_eval = evaluate_with(&rebuilt, cfg);
        assert!(
            (incremental - rebuilt_eval).abs() < 1e-9,
            "évaluation incrémentale {} != référence {} (FEN {})",
            incremental,
            rebuilt_eval,
            board.to_fen()
        );
    }

    #[test]
    fn incremental_eval_matches_full_rebuild_after_moves_and_config_changes() {
        let mut cfg = EvalConfig::new();
        cfg.material_pct = 80;
        cfg.pst_pct = 140;
        cfg.mobility_pct = 60;
        cfg.tapered = true;

        let mut board = Board::new();
        assert_eval_matches_rebuilt(&board, &cfg);
        for uci in [
            "e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "e1g1", "d7d6", "b5c6",
        ] {
            let mv = parse_move(uci);
            assert!(
                legal_moves(&board).contains(&mv),
                "coup de test illégal: {}",
                uci
            );
            board.make_move(&mv);
            assert_eval_matches_rebuilt(&board, &cfg);
        }

        // Une configuration sans tapered doit rester cohérente elle aussi.
        cfg.tapered = false;
        assert_eval_matches_rebuilt(&board, &cfg);
    }

    // Références scalaires (avant le batching SIMD) : elles garantissent que le
    // regroupement par 4 et les masques de colonnes ne changent pas l'évaluation.
    fn reference_pawn_structure(
        board: &Board,
        pawn_files: &[[i32; 8]; 2],
        cfg: &EvalConfig,
    ) -> (i32, i32) {
        let mut mg = 0;
        let mut eg = 0;
        for color in [Color::White, Color::Black] {
            let ci = color_index(color);
            let enemy = color.opposite();
            let s = sign_of(color);
            let mut color_mg = 0;
            let mut color_eg = 0;
            let mut pawns = board.piece_bb(PieceType::Pawn) & board.color_bb(color);
            let enemy_pawns_bb = board.piece_bb(PieceType::Pawn) & board.color_bb(enemy);
            while let Some(sq) = pop_lsb(&mut pawns) {
                let file = board.col(sq) as usize;
                let row = board.row(sq);
                if pawn_files[ci][file] > 1 {
                    color_mg -= EvalConfig::scale(10, cfg.doubled_pawn_pct);
                    color_eg -= EvalConfig::scale(15, cfg.doubled_pawn_pct);
                }
                let neighbors = (file > 0 && pawn_files[ci][file - 1] > 0)
                    || (file < 7 && pawn_files[ci][file + 1] > 0);
                if !neighbors {
                    color_mg -= EvalConfig::scale(12, cfg.isolated_pawn_pct);
                    color_eg -= EvalConfig::scale(18, cfg.isolated_pawn_pct);
                }
                let mut passed = true;
                let mut enemy_pawns = enemy_pawns_bb;
                while let Some(other) = pop_lsb(&mut enemy_pawns) {
                    let other_file = board.col(other) as i32;
                    let other_row = board.row(other);
                    if (other_file - file as i32).abs() <= 1
                        && ((color == Color::White && other_row > row)
                            || (color == Color::Black && other_row < row))
                    {
                        passed = false;
                        break;
                    }
                }
                if passed {
                    let relative = if color == Color::White {
                        row as usize
                    } else {
                        7 - row as usize
                    };
                    color_mg += EvalConfig::scale(BISHOP_MG[relative], cfg.passed_pawn_pct);
                    color_eg += EvalConfig::scale(BISHOP_EG[relative], cfg.passed_pawn_pct);
                }
            }
            mg += EvalConfig::scale(s * color_mg, cfg.pawn_structure_pct);
            eg += EvalConfig::scale(s * color_eg, cfg.pawn_structure_pct);
        }
        (mg, eg)
    }

    fn reference_mobility(board: &Board, cfg: &EvalConfig) -> (i32, i32) {
        let mut mg = 0;
        let mut eg = 0;
        let occupied = board.occupied();
        let kinds = [
            PieceType::Knight,
            PieceType::Bishop,
            PieceType::Rook,
            PieceType::Queen,
        ];
        for color in [Color::White, Color::Black] {
            let own = board.color_bb(color);
            let s = sign_of(color);
            for &kind in &kinds {
                let mut pieces = board.piece_bb(kind) & own;
                while let Some(sq) = pop_lsb(&mut pieces) {
                    let targets = match kind {
                        PieceType::Knight => KNIGHT_ATTACKS[sq as usize],
                        PieceType::Bishop => bishop_attacks(sq, occupied),
                        PieceType::Rook => rook_attacks(sq, occupied),
                        PieceType::Queen => queen_attacks(sq, occupied),
                        _ => 0,
                    };
                    let mobility = popcount(targets & !own) as i32;
                    let (bonus_mg, bonus_eg) = match kind {
                        PieceType::Knight | PieceType::Bishop => (mobility * 4, mobility * 5),
                        PieceType::Rook => (mobility * 2, mobility * 3),
                        PieceType::Queen => (mobility, mobility * 2),
                        _ => (0, 0),
                    };
                    mg += EvalConfig::scale(s * bonus_mg, cfg.mobility_pct);
                    eg += EvalConfig::scale(s * bonus_eg, cfg.mobility_pct);
                }
            }
        }
        (mg, eg)
    }

    #[test]
    fn batched_eval_matches_scalar_reference() {
        let fens = [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
        ];
        let mut cfg = EvalConfig::new();
        cfg.pawn_structure_pct = 130;
        cfg.passed_pawn_pct = 80;
        cfg.mobility_pct = 70;
        for fen in fens {
            let board = Board::from_fen(fen).expect("FEN valide");
            let mut files = [[0i32; 8]; 2];
            for color in [Color::White, Color::Black] {
                let mut pawns = board.piece_bb(PieceType::Pawn) & board.color_bb(color);
                while let Some(sq) = pop_lsb(&mut pawns) {
                    files[color_index(color)][board.col(sq) as usize] += 1;
                }
            }
            assert_eq!(
                pawn_structure(&board, &files, &cfg),
                reference_pawn_structure(&board, &files, &cfg),
                "structure de pions: {}",
                fen
            );
            assert_eq!(
                mobility_bonus(&board, &cfg),
                reference_mobility(&board, &cfg),
                "mobilité: {}",
                fen
            );
        }
    }
}
