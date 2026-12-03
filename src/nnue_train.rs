//! Entraînement des poids de sortie du NNUE (couche 2 uniquement) en pur Rust,
//! sans dépendance externe.
//!
//! HONNÊTETÉ : il ne s'agit **pas** d'un véritable entraînement de réseau de
//! neurones avec rétropropagation sur toute l'architecture. Seuls les poids de
//! sortie (w2_mg, w2_eg, b2_mg, b2_eg) sont ajustés par régression logistique
//! sur le résultat final des parties de `archive.pgn`. La couche 1 (w1 / b1)
//! reste générée par le PRNG déterministe. C'est un ajustement linéaire, pas
//! un moteur de force, et `archive.pgn` ne contient pas d'OpenSnake.
//!
//! Les poids entraînés sont sauvés au format texte chargeable par
//! `nnue::load_w2_from_text` et sélectionnables via l'option UCI
//! `NNUEWeightsPath`.

use crate::board::{Board, Color, PieceType};
use crate::nnue::{feature_index, FEATURES_TOTAL, HIDDEN};
use crate::rl::{parse_pgn, GameOutcome};
use std::fs;

/// PRNG xorshift64* (identique à `src/nnue.rs` pour reproduire w1 / b1).
struct Xorshift64(u64);

impl Xorshift64 {
    fn new(seed: u64) -> Self {
        let mut s = Xorshift64(seed);
        if s.0 == 0 {
            s.0 = 0x1234_5678_9ABC_DEF0;
        }
        s
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn i16_range(&mut self, lo: i16, hi: i16) -> i16 {
        let range = (hi as i32 - lo as i32).max(1);
        lo.wrapping_add((self.next() as u32 % range as u32) as i16)
    }
}

/// Régénère w1 / b1 avec le même PRNG et la même seed que `nnue::init()`.
fn generate_w1_b1() -> (Vec<i16>, [i16; HIDDEN]) {
    let mut rng = Xorshift64::new(0x1234_5678_9ABC_DEF0u64);
    let mut w1 = vec![0i16; FEATURES_TOTAL * HIDDEN];
    for f in 0..FEATURES_TOTAL {
        for h in 0..HIDDEN {
            w1[f * HIDDEN + h] = rng.i16_range(-16, 16);
        }
    }
    let mut b1 = [0i16; HIDDEN];
    for h in 0..HIDDEN {
        b1[h] = rng.i16_range(-8, 8);
    }
    (w1, b1)
}

/// Échantillon d'entraînement : activations cachées + cible + phase.
struct Sample {
    hidden: [i32; HIDDEN],
    target: f64, // 1.0 = victoire blanche, 0.5 = nulle, 0.0 = victoire noire
    phase: f64,  // 0.0 (finale) à 1.0 (milieu de jeu)
}

/// Reconstruit les activations cachées (ReLU) d'une position avec w1 / b1 fixes.
fn hidden_activations(board: &Board, w1: &[i16], b1: &[i16; HIDDEN]) -> [i32; HIDDEN] {
    let mut accum = [0i32; HIDDEN];
    let wk = board.king_square(Color::White);
    let bk = board.king_square(Color::Black);

    for kind in [
        PieceType::Pawn,
        PieceType::Knight,
        PieceType::Bishop,
        PieceType::Rook,
        PieceType::Queen,
    ] {
        let mut bits = board.piece_bb(kind) & board.color_bb(Color::White);
        while let Some(sq) = crate::bits::pop_lsb(&mut bits) {
            let f = feature_index(Color::White, wk, kind, sq);
            for h in 0..HIDDEN {
                accum[h] += w1[f * HIDDEN + h] as i32;
            }
        }
    }
    for kind in [
        PieceType::Pawn,
        PieceType::Knight,
        PieceType::Bishop,
        PieceType::Rook,
        PieceType::Queen,
    ] {
        let mut bits = board.piece_bb(kind) & board.color_bb(Color::Black);
        while let Some(sq) = crate::bits::pop_lsb(&mut bits) {
            let f = feature_index(Color::Black, bk, kind, sq);
            for h in 0..HIDDEN {
                accum[h] += w1[f * HIDDEN + h] as i32;
            }
        }
    }

    let mut hidden = [0i32; HIDDEN];
    for h in 0..HIDDEN {
        hidden[h] = (accum[h] + b1[h] as i32).max(0);
    }
    hidden
}

#[inline]
fn sigmoid(z: f64) -> f64 {
    if z >= 0.0 {
        1.0 / (1.0 + (-z).exp())
    } else {
        let e = z.exp();
        e / (1.0 + e)
    }
}

#[inline]
fn dot(a: &[i32; HIDDEN], b: &[f64; HIDDEN]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| *x as f64 * y).sum()
}

/// Entraîne les poids de sortie du NNUE sur un fichier PGN.
///
/// Retourne `(perte_logistique_finale, nombre_de_positions)` et écrit le
/// fichier `nnue_w2_trained.txt` (chargeable par `nnue::load_w2_from_text`).
pub fn train_nnue_output(
    pgn_path: &str,
    epochs: usize,
    lr: f64,
) -> Result<(usize, usize, f64), String> {
    let text =
        fs::read_to_string(pgn_path).map_err(|e| format!("lecture {pgn_path}: {e}"))?;
    let (games, _stats) = parse_pgn(&text);
    if games.is_empty() {
        return Err(format!("aucune partie exploitable dans {pgn_path}"));
    }

    let (w1, b1) = generate_w1_b1();

    // Construire le dataset : une ligne par position, étiquetée par le résultat final.
    let mut samples: Vec<Sample> = Vec::new();
    for game in &games {
        let mut board = Board::new();
        let target = match game.outcome {
            GameOutcome::WhiteWin => 1.0,
            GameOutcome::Draw => 0.5,
            GameOutcome::BlackWin => 0.0,
        };
        for mv in &game.moves {
            let phase = board.eval_phase().clamp(0, 24) as f64 / 24.0;
            let hidden = hidden_activations(&board, &w1, &b1);
            samples.push(Sample { hidden, target, phase });
            board.make_move(mv);
        }
    }

    // Initialisation des poids de sortie.
    let mut w2_mg = [0f64; HIDDEN];
    let mut w2_eg = [0f64; HIDDEN];
    let mut b2_mg = 0f64;
    let mut b2_eg = 0f64;

    const SCALE: f64 = 16.0;

    // Descente de gradient sur la perte logistique (régression logistique linéaire).
    for _ in 0..epochs {
        for s in &samples {
            let mg = b2_mg + dot(&s.hidden, &w2_mg);
            let eg = b2_eg + dot(&s.hidden, &w2_eg);
            let pred_cp = (mg * s.phase + eg * (1.0 - s.phase)) / SCALE;
            let p = sigmoid(pred_cp / 400.0);
            let grad = (p - s.target) / 400.0;

            for h in 0..HIDDEN {
                let g = grad * s.hidden[h] as f64;
                w2_mg[h] -= lr * (g * s.phase + 1e-4 * w2_mg[h]);
                w2_eg[h] -= lr * (g * (1.0 - s.phase) + 1e-4 * w2_eg[h]);
            }
            b2_mg -= lr * grad * s.phase;
            b2_eg -= lr * grad * (1.0 - s.phase);
        }
    }

    // Perte finale.
    let mut total_loss = 0.0;
    for s in &samples {
        let mg = b2_mg + dot(&s.hidden, &w2_mg);
        let eg = b2_eg + dot(&s.hidden, &w2_eg);
        let pred_cp = (mg * s.phase + eg * (1.0 - s.phase)) / SCALE;
        let p = sigmoid(pred_cp / 400.0).clamp(1e-9, 1.0 - 1e-9);
        total_loss -= s.target * p.ln() + (1.0 - s.target) * (1.0 - p).ln();
    }
    let final_loss = total_loss / samples.len() as f64;

    // Sauvegarde au format texte (compatible `nnue::load_w2_from_text`).
    let mut out = String::new();
    out.push_str("# NNUE output weights trained by nnue_train (pure Rust, no dependency)\n");
    out.push_str(&format!("games {}\n", games.len()));
    out.push_str(&format!("positions {}\n", samples.len()));
    out.push_str(&format!("epochs {}\n", epochs));
    out.push_str(&format!("final_loss {:.17}\n", final_loss));
    out.push_str("# w2_mg / w2_eg / b2_mg / b2_eg : couche de sortie entraînée\n");
    for h in 0..HIDDEN {
        out.push_str(&format!("w2_mg {} {}\n", h, w2_mg[h] as i16));
    }
    for h in 0..HIDDEN {
        out.push_str(&format!("w2_eg {} {}\n", h, w2_eg[h] as i16));
    }
    out.push_str(&format!("b2_mg {}\n", b2_mg as i16));
    out.push_str(&format!("b2_eg {}\n", b2_eg as i16));
    fs::write("nnue_w2_trained.txt", out).map_err(|e| format!("écriture: {e}"))?;

    Ok((games.len(), samples.len(), final_loss))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn w1_b1_generation_is_deterministic() {
        let (w1a, b1a) = generate_w1_b1();
        let (w1b, b1b) = generate_w1_b1();
        assert_eq!(w1a, w1b);
        assert_eq!(b1a, b1b);
        assert_eq!(w1a.len(), FEATURES_TOTAL * HIDDEN);
    }

    #[test]
    fn hidden_activations_are_non_negative() {
        let (w1, b1) = generate_w1_b1();
        let board = Board::new();
        let hidden = hidden_activations(&board, &w1, &b1);
        assert!(hidden.iter().all(|&v| v >= 0), "ReLU doit être >= 0");
    }
}
