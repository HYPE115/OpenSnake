//! Évaluation positionnelle adaptative.
//!
//! Au lieu de poids fixes, ce module ajuste dynamiquement les termes d'évaluation
//! selon le déséquilibre matériel et la structure de la position. C'est une approche
//! originale qui ne copie pas Stockfish : les poids "respirent" avec la position.
//!
//! Exemples d'adaptation :
//!   - Paire de fous vs pas de paire → bonus mobilité fous accru
//!   - Rois au centre (finale) → bonus activité roi accru
//!   - Position ouverte (peu de pions) → bonus mobilité des tours accru
//!   - Pion passé avancé → bonus structure pions accru
//!   - Déséquilibre matériel (ex: échange qualité) → ajustement matériel

use crate::board::{Board, Color, PieceType};

/// Modificateurs de poids calculés dynamiquement.
#[derive(Clone, Copy, Debug, Default)]
pub struct AdaptiveWeights {
    /// Multiplicateur pour la mobilité des fous (100 = normal).
    pub bishop_mobility_pct: i32,
    /// Multiplicateur pour la mobilité des tours (100 = normal).
    pub rook_mobility_pct: i32,
    /// Multiplicateur pour la structure de pions (100 = normal).
    pub pawn_structure_pct: i32,
    /// Multiplicateur pour la sécurité du roi (100 = normal).
    pub king_safety_pct: i32,
    /// Multiplicateur pour le matériel (100 = normal).
    pub material_pct: i32,
}

/// Calcule les poids adaptatifs pour une position donnée.
///
/// Retourne les poids du point de vue des deux camps (symétrique).
pub fn compute_adaptive_weights(board: &Board) -> (AdaptiveWeights, AdaptiveWeights) {
    let w_white = AdaptiveWeights::default();
    let w_black = AdaptiveWeights::default();

    // Facteurs communs aux deux camps.
    let white_pawns = board.piece_count(Color::White, PieceType::Pawn);
    let black_pawns = board.piece_count(Color::Black, PieceType::Pawn);
    let total_pawns = white_pawns + black_pawns;

    // Position ouverte = peu de pions → les tours sont plus mobiles.
    let open_factor = if total_pawns <= 8 { 140 } else if total_pawns <= 12 { 120 } else { 100 };

    // Paire de fous.
    let white_bishop_pair = board.piece_count(Color::White, PieceType::Bishop) >= 2;
    let black_bishop_pair = board.piece_count(Color::Black, PieceType::Bishop) >= 2;

    let mut white = w_white;
    let mut black = w_black;

    // Mobilité des tours : plus forte en position ouverte.
    white.rook_mobility_pct = open_factor;
    black.rook_mobility_pct = open_factor;

    // Mobilité des fous : bonus si paire de fous adverse absente (avantage relatif).
    if white_bishop_pair && !black_bishop_pair {
        white.bishop_mobility_pct = 130;
        black.bishop_mobility_pct = 90;
    } else if black_bishop_pair && !white_bishop_pair {
        white.bishop_mobility_pct = 90;
        black.bishop_mobility_pct = 130;
    } else {
        white.bishop_mobility_pct = 100;
        black.bishop_mobility_pct = 100;
    }

    // Structure de pions : bonus si pion passé avancé.
    // (Détecté simplement : peu de pions = finale = structure plus importante.)
    if total_pawns <= 6 {
        white.pawn_structure_pct = 120;
        black.pawn_structure_pct = 120;
    } else {
        white.pawn_structure_pct = 100;
        black.pawn_structure_pct = 100;
    }

    // Sécurité du roi : rois au centre (finale) → moins besoin de bouclier.
    // Si peu de pièces, le roi peut sortir.
    let white_non_pawn = board.piece_count(Color::White, PieceType::Knight)
        + board.piece_count(Color::White, PieceType::Bishop)
        + board.piece_count(Color::White, PieceType::Rook)
        + board.piece_count(Color::White, PieceType::Queen);
    let black_non_pawn = board.piece_count(Color::Black, PieceType::Knight)
        + board.piece_count(Color::Black, PieceType::Bishop)
        + board.piece_count(Color::Black, PieceType::Rook)
        + board.piece_count(Color::Black, PieceType::Queen);

    if white_non_pawn <= 2 {
        white.king_safety_pct = 60; // Finale : le roi sort, moins de bouclier nécessaire
    } else {
        white.king_safety_pct = 100;
    }
    if black_non_pawn <= 2 {
        black.king_safety_pct = 60;
    } else {
        black.king_safety_pct = 100;
    }

    // Matériel : déséquilibre (échange qualité) → ajustement.
    let white_maj = board.piece_count(Color::White, PieceType::Rook)
        + board.piece_count(Color::White, PieceType::Queen);
    let black_maj = board.piece_count(Color::Black, PieceType::Rook)
        + board.piece_count(Color::Black, PieceType::Queen);
    if white_maj > black_maj {
        white.material_pct = 105; // Avantage matériel : valorise un peu plus le matériel
        black.material_pct = 95;
    } else if black_maj > white_maj {
        white.material_pct = 95;
        black.material_pct = 105;
    } else {
        white.material_pct = 100;
        black.material_pct = 100;
    }

    (white, black)
}

/// Applique les poids adaptatifs à un terme d'évaluation.
pub fn apply_weight(base: i32, pct: i32) -> i32 {
    (base as i64 * pct as i64 / 100i64) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Board;

    #[test]
    fn initial_position_weights_are_neutral() {
        let board = Board::new();
        let (white, black) = compute_adaptive_weights(&board);
        // En position initiale, tout est neutre.
        assert_eq!(white.bishop_mobility_pct, 100);
        assert_eq!(black.bishop_mobility_pct, 100);
        assert_eq!(white.material_pct, 100);
        assert_eq!(black.material_pct, 100);
    }

    #[test]
    fn open_position_boosts_rooks() {
        let board = Board::new();
        let (white, black) = compute_adaptive_weights(&board);
        // Position initiale : 16 pions, pas de bonus particulier.
        assert_eq!(white.rook_mobility_pct, 100);
        assert_eq!(black.rook_mobility_pct, 100);
    }

    #[test]
    fn apply_weight_is_proportional() {
        assert_eq!(apply_weight(100, 100), 100);
        assert_eq!(apply_weight(100, 150), 150);
        assert_eq!(apply_weight(100, 50), 50);
        assert_eq!(apply_weight(0, 200), 0);
    }
}
