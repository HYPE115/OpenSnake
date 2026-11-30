//! Petit livre d'ouvertures intégré, 100 % Rust, aucun fichier externe.
//!
//! Ce n'est pas un livre PolyGlot : ce sont quelques lignes propres et légales,
//! suffisantes pour ne pas perdre de temps sur les premières positions connues.
//! Le livre est désactivé par défaut et entièrement contrôlable via `setoption`.

use crate::config::{parse_bool, parse_clamped, spin, check};
use std::time::{SystemTime, UNIX_EPOCH};

/// Lignes en notation UCI, depuis la position initiale.
/// Les coups sont vérifiés par `tests::every_book_line_is_legal`.
pub const BOOK_LINES: &[&[&str]] = &[
    // Ruy Lopez
    &[
        "e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5a4", "g8f6", "e1g1",
    ],
    // Italian Game
    &[
        "e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "f8c5", "c2c3", "g8f6", "d2d3",
    ],
    // Sicilian, Najdorf-like
    &[
        "e2e4", "c7c5", "g1f3", "d7d6", "d2d4", "c5d4", "f3d4", "g8f6", "b1c3", "a7a6",
    ],
    // Sicilian, Dragon-like
    &[
        "e2e4", "c7c5", "g1f3", "b8c6", "d2d4", "c5d4", "f3d4", "g8f6", "b1c3", "d7d6",
    ],
    // Queen's Gambit Declined
    &[
        "d2d4", "d7d5", "c2c4", "e7e6", "b1c3", "g8f6", "c1g5", "f8e7", "e2e3",
    ],
    // King's Indian Defence
    &[
        "d2d4", "g8f6", "c2c4", "g7g6", "b1c3", "f8g7", "e2e4", "d7d6", "g1f3", "e8g8",
    ],
    // English Opening
    &[
        "c2c4", "e7e5", "b1c3", "g8f6", "g2g3", "d7d5", "c4d5", "f6d5", "f1g2",
    ],
    // Réti Opening
    &[
        "g1f3", "d7d5", "d2d4", "g8f6", "c2c4", "e7e6", "b1c3", "f8e7", "c1f4",
    ],
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookConfig {
    pub enabled: bool,
    pub max_ply: usize,
    pub randomness: u32,
}

impl BookConfig {
    pub const fn new() -> Self {
        Self {
            enabled: false,
            max_ply: 8,
            randomness: 0,
        }
    }

    pub fn uci_options() -> Vec<String> {
        vec![
            check("UseBook", false),
            spin("BookMaxPly", "spin", 8, 1, 20),
            spin("BookRandomness", "spin", 0, 0, 100),
        ]
    }

    pub fn set(&mut self, name: &str, value: &str) -> bool {
        match name {
            "usebook" | "book" => self.enabled = parse_bool(value),
            "bookmaxply" | "bookdepth" => {
                if let Some(v) = parse_clamped(value, 1, 20) {
                    self.max_ply = v;
                }
            }
            "bookrandomness" | "bookrandom" => {
                if let Some(v) = parse_clamped(value, 0, 100) {
                    self.randomness = v;
                }
            }
            _ => return false,
        }
        true
    }

    /// Cherche un coup de livre après l'historique donnée (coups UCI depuis `startpos`).
    /// `seed` sert à rendre `BookRandomness` reproductible quand `RandomSeed` est fixé.
    pub fn probe(&self, history: &[String], seed: u64) -> Option<String> {
        if !self.enabled || history.len() >= self.max_ply {
            return None;
        }

        let mut candidates: Vec<&str> = Vec::new();
        for line in BOOK_LINES {
            if line.len() > history.len()
                && line[..history.len()]
                    .iter()
                    .copied()
                    .eq(history.iter().map(String::as_str))
            {
                let mv = line[history.len()];
                if !candidates.contains(&mv) {
                    candidates.push(mv);
                }
            }
        }
        if candidates.is_empty() {
            return None;
        }

        let seed = if seed == 0 {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as u64)
                .unwrap_or(0x9E37_79B9)
        } else {
            seed
        };

        let random_pick = self.randomness > 0 && ((seed % 100) as u32) < self.randomness;
        let index = if random_pick {
            (seed / 100 % candidates.len() as u64) as usize
        } else {
            0
        };
        Some(candidates[index].to_string())
    }
}

impl Default for BookConfig {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Board, Move};
    use crate::move_gen::legal_moves;
    use crate::{alg_to_square, PieceType};

    fn parse_uci(s: &str) -> Move {
        let from = alg_to_square(&s[0..2]).unwrap();
        let to = alg_to_square(&s[2..4]).unwrap();
        let promotion = match s.as_bytes().get(4) {
            Some(b'q') => Some(PieceType::Queen),
            Some(b'r') => Some(PieceType::Rook),
            Some(b'b') => Some(PieceType::Bishop),
            Some(b'n') => Some(PieceType::Knight),
            _ => None,
        };
        Move::new(from, to, promotion)
    }

    #[test]
    fn every_book_line_is_legal() {
        for line in BOOK_LINES {
            let mut board = Board::new();
            for uci in *line {
                let mv = parse_uci(uci);
                assert!(
                    legal_moves(&board).contains(&mv),
                    "coup de livre illégal {} dans {:?} (FEN {})",
                    uci,
                    line,
                    board.to_fen()
                );
                board.make_move(&mv);
            }
        }
    }

    #[test]
    fn probe_follows_history_and_max_ply() {
        let mut book = BookConfig::new();
        assert_eq!(book.probe(&[], 1), None, "livre désactivé par défaut");
        book.enabled = true;

        let h: Vec<String> = ["e2e4", "e7e5", "g1f3"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(book.probe(&h, 1).as_deref(), Some("b8c6"));

        book.max_ply = 3;
        assert_eq!(book.probe(&h, 1), None);
    }

    #[test]
    fn randomness_stays_inside_book_moves() {
        let mut book = BookConfig::new();
        book.enabled = true;
        book.randomness = 100;
        let start = Vec::new();
        for seed in 0..64 {
            let mv = book.probe(&start, seed).expect("un coup de livre");
            assert!(
                ["e2e4", "d2d4", "c2c4", "g1f3"].contains(&mv.as_str()),
                "coup hors livre: {}",
                mv
            );
        }
    }

    #[test]
    fn book_options_are_recognized() {
        let mut book = BookConfig::new();
        assert!(book.set("usebook", "true"));
        assert!(book.set("bookmaxply", "12"));
        assert!(book.set("bookrandomness", "70"));
        assert!(book.enabled);
        assert_eq!(book.max_ply, 12);
        assert_eq!(book.randomness, 70);

        let all = BookConfig::uci_options().join("\n");
        assert!(all.contains("option name UseBook type check"));
        assert!(all.contains("option name BookMaxPly type spin"));
        assert!(all.contains("option name BookRandomness type spin"));
    }
}
