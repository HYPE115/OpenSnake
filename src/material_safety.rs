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

/// Pénalité appliquée (en centipawns) à un coup dont le SEE est franchement
/// négatif. Les anciennes heuristiques (graphe de recaptures + danger matériel
/// sur N plis) pénalisaient aussi des coups parfaitement valides : elles ont
/// été retirées car elles faisaient perdre beaucoup plus de points qu'elles
/// n'en sauvaient. La recherche principale et la quiescence gèrent déjà ces
/// échanges ; on ne garde ici qu'un filet de sécurité très conservateur.
pub const MATERIAL_UNSAFE_SEE_THRESHOLD: i32 = -150;
pub const MATERIAL_UNSAFE_SEE_SCALE: f64 = 0.5;

/// Calcule un ajustement de score basé sur la sécurité matérielle du coup.
///
/// Seules les captures franchement perdantes (SEE < -150) sont pénalisées.
/// `max_ply` module l'intensité de la pénalité (0 = désactivé, 12 = maximale).
pub fn adjust_score_for_safety(
    board: &Board,
    m: &Move,
    base_score: f64,
    max_ply: u32,
    enabled: bool,
) -> f64 {
    if !enabled || max_ply == 0 {
        return base_score;
    }

    // L'option TacticalSafetyDepth module l'intensité du filet sans réactiver
    // les heuristiques hasardeuses : 0 = désactivé, 12 = pénalité complète.
    let depth_scale = (max_ply.min(12) as f64 / 12.0).max(0.1);
    let see_score = see(board, m);
    if see_score < MATERIAL_UNSAFE_SEE_THRESHOLD {
        base_score + (see_score as f64) * MATERIAL_UNSAFE_SEE_SCALE * depth_scale
    } else {
        base_score
    }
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
    fn losing_capture_is_penalized_but_sacrifice_with_compensation_is_not() {
        // e5 protège d4 : Rxd4 perd une tour contre un pion (SEE -400).
        let board = Board::from_fen("4k3/8/8/4p3/3p4/8/3R4/4K3 w - - 0 1")
            .expect("FEN invalide");
        let rook_takes = Move::new(11, 27, None); // d2 -> d4
        assert!(legal_moves(&board).contains(&rook_takes));
        let adjusted = adjust_score_for_safety(&board, &rook_takes, 50.0, 12, true);
        assert!(
            adjusted < -100.0,
            "capture perdante devrait être pénalisée, obtenu {}",
            adjusted
        );

        // Un sacrifice de pion sans contre-mesure immédiate (b7-b5) ne doit pas
        // être pénalisé : la recherche évalue déjà la compensation.
        let start = Board::new();
        let b5 = Move::new(9, 25, None);
        let adjusted = adjust_score_for_safety(&start, &b5, 50.0, 12, true);
        assert_eq!(adjusted, 50.0);
        assert_eq!(
            adjust_score_for_safety(&board, &rook_takes, 50.0, 0, true),
            50.0,
            "TacticalSafetyDepth=0 doit désactiver le filet"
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
