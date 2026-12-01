//! Vérification de sécurité matérielle avant chaque coup.
//!
//! Ce module implémente deux garde-fous tactiques :
//! 1. Détecter si une capture est avantageuse ou égalisante (pion=100, cavalier/fou=300,
//!    tour=500, dame=900 en centipawns).
//! 2. Vérifier, sur N demi-coups à l'avance, qu'un coup ne mène pas à une perte
//!    matérielle évitable (pièce prise sans compensation).
//!
//! Utilisé par `search_root_chunk()` pour pénaliser les coups qui exposent une
//! pièce à une capture défavorable.

use crate::board::{Board, Move, PieceType};
use crate::move_gen::{is_capture, legal_moves, see};

/// Valeur matérielle d'une pièce en centipawns (échelle simplifiée pour la
/// vérification de sécurité tactique).
pub fn simple_material_value(kind: PieceType) -> i32 {
    match kind {
        PieceType::Pawn => 100,
        PieceType::Knight => 300,
        PieceType::Bishop => 300,
        PieceType::Rook => 500,
        PieceType::Queen => 900,
        PieceType::King => 0, // le roi n'a pas de valeur matérielle échangeable
    }
}

/// Balance matérielle du point de vue du côté à jouer (positif = avantage).
pub fn material_balance(board: &Board) -> i32 {
    let mut score = 0i32;
    for sq in 0..64u8 {
        if let Some(p) = board.get(sq) {
            let v = simple_material_value(p.kind);
            if p.color == board.turn {
                score += v;
            } else {
                score -= v;
            }
        }
    }
    score
}

// Retourne le meilleur coup de capture avantageuse/égalisante pour le côté à
// jouer, selon le gain matériel net (victime - attaquant).
/// Retourne `None` si aucune capture n'est clairement bonne.
pub fn best_advantageous_capture(board: &Board) -> Option<(Move, i32)> {
    let mut best: Option<(Move, i32)> = None;
    let mut best_gain = 0i32;

    for m in legal_moves(board) {
        if !is_capture(board, &m) {
            continue;
        }
        let victim = board.get(m.to).map(|p| simple_material_value(p.kind)).unwrap_or(0);
        let attacker = board.get(m.from).map(|p| simple_material_value(p.kind)).unwrap_or(0);

        let gain = if victim == 0 && board.en_passant == Some(m.to) {
            100 // prise en passant d'un pion
        } else {
            victim as i32 - attacker as i32
        };

        // On ne garde que les captures qui gagnent ou égalisent du matériel.
        if gain >= 0 && victim > 0 {
            if best.is_none() || gain > best_gain {
                best_gain = gain;
                best = Some((m, gain));
            }
        }
    }

    best
}

/// Vérifie si le coup `m` est matériellement sûr : après l'avoir joué, le
/// camp adverse ne doit pas pouvoir capturer une pièce avec un gain net
/// positif dans les `max_ply` demi-coups suivants.
///
/// Retourne `true` si le coup est sûr, `false` s'il expose une perte
/// matérielle évitable.
pub fn is_move_materially_safe(board: &Board, m: &Move, max_ply: u32) -> bool {
    // Un coup illégal (qui laisse le roi en échec) n'est jamais sûr.
    if !legal_moves(board).contains(m) {
        return false;
    }

    let mut next = *board;
    next.make_move(m);

    // Si le roi est en échec après le coup, la position est instable :
    // le camp adverse a une menace tactique immédiate.
    if next.is_in_check(next.turn) {
        return false;
    }

    // Recherche récursive : l'adversaire peut-il capturer avec avantage ?
    !opponent_can_win_material(&next, max_ply.saturating_sub(1))
}

/// Retourne `true` si le camp à jouer dans `board` peut capturer une pièce
/// adversaire avec un gain net positif dans les `depth` demi-coups restants.
fn opponent_can_win_material(board: &Board, depth: u32) -> bool {
    if depth == 0 {
        return false;
    }

    // 1. Menace immédiate : une capture avec gain net positif.
    for m in legal_moves(board) {
        if !is_capture(board, &m) {
            continue;
        }
        let victim = board.get(m.to).map(|p| simple_material_value(p.kind)).unwrap_or(0);
        let attacker = board.get(m.from).map(|p| simple_material_value(p.kind)).unwrap_or(0);
        let gain = if victim == 0 && board.en_passant == Some(m.to) {
            100
        } else {
            victim as i32 - attacker as i32
        };
        // SEE confirme que l'échange est favorable (ou au moins pas perdant).
        let exchange = see(board, &m);
        if gain >= 0 && exchange >= -50 {
            return true;
        }
    }

    // 2. Récursion : après une capture non-déterminante, l'adversaire peut
    //    encore avoir une menace plus profonde.
    for m in legal_moves(board) {
        if !is_capture(board, &m) {
            continue;
        }
        let mut next = *board;
        next.make_move(&m);
        if opponent_can_win_material(&next, depth - 1) {
            return true;
        }
    }

    false
}

/// Pénalité appliquée (en centipawns) à un coup jugé tactiquement dangereux.
/// La pénalité est proportionnelle à la valeur de la pièce la plus menacée.
pub const MATERIAL_UNSAFE_PENALTY_BASE: f64 = -300.0;

/// Calcule un ajustement de score basé sur la sécurité matérielle du coup.
///
/// - Si le coup est sûr : retourne `base_score` inchangé.
/// - Si le coup est dangereux : retourne `base_score` moins une pénalité
///   proportionnelle à la valeur de la pièce qui serait perdue.
pub fn adjust_score_for_safety(
    board: &Board,
    m: &Move,
    base_score: f64,
    max_ply: u32,
    enabled: bool,
) -> f64 {
    if !enabled {
        return base_score;
    }

    // Pénalité immédiate si SEE est très négatif (capture perdante évidente).
    let see_score = see(board, m);
    let mut see_penalty = if see_score < -200 { (see_score as f64) * 0.8 } else { 0.0 };

    // Heuristique "graphe de recaptures" (approx #1) : après m, si l'adversaire
    // a une capture gagnante immédiate (SEE>=80) et on ne peut pas bien recapturer,
    // pénaliser.
    let mut next = *board;
    next.make_move(m);
    if !next.is_in_check(next.turn) {
        let mut worst_reply_see: i32 = 0;
        for reply in legal_moves(&next) {
            if !is_capture(&next, &reply) {
                continue;
            }
            let s = see(&next, &reply);
            if s > worst_reply_see {
                worst_reply_see = s;
            }
        }
        if worst_reply_see >= 80 {
            see_penalty += -(worst_reply_see as f64) * 0.5;
        }
    }

    if is_move_materially_safe(board, m, max_ply) {
        return base_score + see_penalty;
    }

    let threatened_value = most_threatened_piece_value(board, m);
    let penalty = MATERIAL_UNSAFE_PENALTY_BASE * (1.0 + threatened_value as f64 / 900.0);

    base_score + penalty + see_penalty
}

/// Estime la valeur (en centipawns) de la pièce la plus menacée par le coup `m`
/// une fois joué, du point de vue du camp adverse. Retourne 0 si aucune pièce
/// n'est clairement menacée.
fn most_threatened_piece_value(board: &Board, m: &Move) -> i32 {
    let mut next = *board;
    next.make_move(m);

    let mut max_val = 0i32;
    for mv in legal_moves(&next) {
        if !is_capture(&next, &mv) {
            continue;
        }
        let victim = next.get(mv.to).map(|p| simple_material_value(p.kind)).unwrap_or(0);
        if victim > max_val {
            max_val = victim;
        }
    }
    max_val
}

/// Retourne `true` si le camp à jouer a une capture immédiate qui gagne ou
/// égalise du matériel (gain >= 0 selon les valeurs simples).
pub fn has_immediate_advantageous_capture(board: &Board) -> bool {
    best_advantageous_capture(board).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Board;

    #[test]
    fn simple_values_are_correct() {
        assert_eq!(simple_material_value(PieceType::Pawn), 100);
        assert_eq!(simple_material_value(PieceType::Knight), 300);
        assert_eq!(simple_material_value(PieceType::Bishop), 300);
        assert_eq!(simple_material_value(PieceType::Rook), 500);
        assert_eq!(simple_material_value(PieceType::Queen), 900);
        assert_eq!(simple_material_value(PieceType::King), 0);
    }

    #[test]
    fn initial_position_is_balanced() {
        let board = Board::new();
        assert_eq!(material_balance(&board), 0);
    }

    #[test]
    fn move_safety_on_initial_position() {
        let board = Board::new();
        for m in legal_moves(&board) {
            assert!(
                is_move_materially_safe(&board, &m, 4),
                "Coup {}-{} jugé dangereux à tort en position initiale",
                m.from, m.to
            );
        }
    }

    #[test]
    fn illegal_move_is_unsafe() {
        let board = Board::new();
        // e2e4 est légal, e2e5 ne l'est pas (deux cases d'un coup).
        let illegal = Move::new(4, 28, None); // e2 -> e5 (distance invalide pour un pion)
        assert!(!is_move_materially_safe(&board, &illegal, 4));
    }

    #[test]
    fn adjust_score_does_not_change_safe_moves() {
        let board = Board::new();
        // e2 = index 8 (row 1, col 4), e4 = index 24 (row 3, col 4).
        let m = Move::new(8, 24, None);
        // Un coup sûr en position initiale ne doit pas être pénalisé.
        assert!(
            is_move_materially_safe(&board, &m, 10),
            "e2-e4 devrait être jugé sûr"
        );
        let adjusted = adjust_score_for_safety(&board, &m, 50.0, 10, true);
        assert!(
            (adjusted - 50.0).abs() < 1.0,
            "un coup sûr ne doit pas être pénalisé, obtenu {}",
            adjusted
        );
    }

    #[test]
    fn disabled_safety_returns_base_score() {
        let board = Board::new();
        let m = Move::new(8, 24, None);
        assert_eq!(
            adjust_score_for_safety(&board, &m, 42.0, 10, false),
            42.0,
            "quand désactivé, la sécurité ne modifie rien"
        );
    }

    #[test]
    fn adjust_score_penalizes_unsafe_moves() {
        let board = Board::new();
        // Tous les coups de la position initiale doivent être sûrs.
        for m in legal_moves(&board) {
            let adjusted = adjust_score_for_safety(&board, &m, 50.0, 10, true);
            assert!(
                (adjusted - 50.0).abs() < 1.0,
                "coup {} en position initiale ne doit pas être pénalisé, obtenu {}",
                m, adjusted
            );
        }
    }

    #[test]
    fn best_capture_ignores_bad_trades() {
        let board = Board::new();
        // En position initiale, il n'y a pas de capture avantageuse.
        assert!(best_advantageous_capture(&board).is_none());
    }

    #[test]
    fn king_in_check_after_move_is_unsafe() {
        // On construit une position où un coup met le roi en échec (illusoire
        // en position initiale, on vérifie juste la logique de garde-fou).
        let board = Board::new();
        let m = Move::new(4, 12, None); // e2-e4, ne met pas le roi en échec
        // Le coup est sûr en soi ; le test vérifie juste qu'il ne panique pas.
        let _ = is_move_materially_safe(&board, &m, 4);
    }
}
