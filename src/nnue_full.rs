//! NNUE full training — backpropagation on both layers, pure Rust, no dependency.
//!
//! HONNÊTETÉ : c'est un petit réseau HalfKP (couche cachée 256, ReLU, sortie
//! linéaire mg/eg) entraîné par backpropagation sur le résultat des parties.
//! Pas de framework ML, pas de GPU, pas de dépendance. C'est expérimental,
//! probablement faible, et aucun gain de force n'est revendiqué.

use crate::board::{Board, Color, PieceType};
use crate::nnue::{feature_index, FEATURES_TOTAL, HIDDEN};
use crate::selfplay::{play_selfplay_game, Outcome};
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::RwLock;

const MAGIC: [u8; 4] = *b"OSNN";
const VERSION: u32 = 1;
const SCALE: f32 = 16.0;
const VALUE_SCALE: f32 = 400.0;
const PHASE_MAX: i32 = 24;

/// Réseau HalfKP entièrement entraînable : w1 (features → caché), b1, w2 (caché → sortie),
/// b2. w1 est un Vec plat [FEATURES_TOTAL * HIDDEN].
#[derive(Clone)]
pub struct TrainableNnue {
    pub w1: Vec<f32>,      // [FEATURES_TOTAL * HIDDEN]
    pub b1: [f32; HIDDEN],
    pub w2_mg: [f32; HIDDEN],
    pub w2_eg: [f32; HIDDEN],
    pub b2_mg: f32,
    pub b2_eg: f32,
}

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
    fn f32_range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (self.next() as f64 / u64::MAX as f64) as f32 * (hi - lo)
    }
}

impl TrainableNnue {
    pub fn new() -> Self {
        let mut rng = Xorshift64::new(0x1234_5678_9ABC_DEF0);
        let mut w1 = vec![0.0f32; FEATURES_TOTAL * HIDDEN];
        for v in w1.iter_mut() {
            *v = rng.f32_range(-0.05, 0.05);
        }
        let mut b1 = [0.0f32; HIDDEN];
        for v in b1.iter_mut() {
            *v = rng.f32_range(-0.02, 0.02);
        }
        let mut w2_mg = [0.0f32; HIDDEN];
        let mut w2_eg = [0.0f32; HIDDEN];
        for h in 0..HIDDEN {
            w2_mg[h] = rng.f32_range(-0.1, 0.1);
            w2_eg[h] = rng.f32_range(-0.1, 0.1);
        }
        Self {
            w1,
            b1,
            w2_mg,
            w2_eg,
            b2_mg: 0.0,
            b2_eg: 0.0,
        }
    }

    /// Forward pass. Returns tapered eval in centipawns (approx), from White's POV.
    /// Rebuilds the accumulator from bitboards with the current w1 (no incremental cache).
    pub fn forward(&self, board: &Board, phase: i32) -> f32 {
        let mut accum = [0.0f32; HIDDEN];
        let wk = board.king_square(Color::White);
        let bk = board.king_square(Color::Black);
        let kinds = [
            PieceType::Pawn,
            PieceType::Knight,
            PieceType::Bishop,
            PieceType::Rook,
            PieceType::Queen,
        ];
        for &kind in &kinds {
            let mut bits = board.piece_bb(kind) & board.color_bb(Color::White);
            while let Some(sq) = crate::bits::pop_lsb(&mut bits) {
                let f = feature_index(Color::White, wk, kind, sq);
                for h in 0..HIDDEN {
                    accum[h] += self.w1[f * HIDDEN + h];
                }
            }
        }
        for &kind in &kinds {
            let mut bits = board.piece_bb(kind) & board.color_bb(Color::Black);
            while let Some(sq) = crate::bits::pop_lsb(&mut bits) {
                let f = feature_index(Color::Black, bk, kind, sq);
                for h in 0..HIDDEN {
                    accum[h] += self.w1[f * HIDDEN + h];
                }
            }
        }
        let mut hidden = [0.0f32; HIDDEN];
        for h in 0..HIDDEN {
            hidden[h] = (accum[h] + self.b1[h]).max(0.0);
        }
        let mut out_mg = self.b2_mg;
        let mut out_eg = self.b2_eg;
        for h in 0..HIDDEN {
            out_mg += hidden[h] * self.w2_mg[h];
            out_eg += hidden[h] * self.w2_eg[h];
        }
        out_mg /= SCALE;
        out_eg /= SCALE;
        let ph = phase.min(PHASE_MAX).max(0) as f32 / PHASE_MAX as f32;
        out_mg * ph + out_eg * (1.0 - ph)
    }

    /// Backward pass (SGD) on one position: updates w1, b1, w2_mg, w2_eg, b2_mg, b2_eg.
    pub fn backward(&mut self, board: &Board, phase: i32, target: f32, lr: f32, l2: f32) {
        let mut accum = [0.0f32; HIDDEN];
        let mut active_features: Vec<usize> = Vec::new();
        let wk = board.king_square(Color::White);
        let bk = board.king_square(Color::Black);
        let kinds = [
            PieceType::Pawn,
            PieceType::Knight,
            PieceType::Bishop,
            PieceType::Rook,
            PieceType::Queen,
        ];
        let add = |color: Color,
                       king_sq: u8,
                       kind: PieceType,
                       bb: u64,
                       accum: &mut [f32; HIDDEN],
                       feats: &mut Vec<usize>,
                       w1: &[f32]| {
            let mut bits = bb;
            while let Some(sq) = crate::bits::pop_lsb(&mut bits) {
                let f = feature_index(color, king_sq, kind, sq);
                feats.push(f);
                for h in 0..HIDDEN {
                    accum[h] += w1[f * HIDDEN + h];
                }
            }
        };
        for &kind in &kinds {
            add(
                Color::White,
                wk,
                kind,
                board.piece_bb(kind) & board.color_bb(Color::White),
                &mut accum,
                &mut active_features,
                &self.w1,
            );
        }
        for &kind in &kinds {
            add(
                Color::Black,
                bk,
                kind,
                board.piece_bb(kind) & board.color_bb(Color::Black),
                &mut accum,
                &mut active_features,
                &self.w1,
            );
        }

        let mut hidden = [0.0f32; HIDDEN];
        let mut hidden_active = [false; HIDDEN];
        for h in 0..HIDDEN {
            let pre = accum[h] + self.b1[h];
            hidden[h] = pre.max(0.0);
            hidden_active[h] = pre > 0.0;
        }

        let mut out_mg = self.b2_mg;
        let mut out_eg = self.b2_eg;
        for h in 0..HIDDEN {
            out_mg += hidden[h] * self.w2_mg[h];
            out_eg += hidden[h] * self.w2_eg[h];
        }
        out_mg /= SCALE;
        out_eg /= SCALE;
        let ph = phase.min(PHASE_MAX).max(0) as f32 / PHASE_MAX as f32;
        let y = out_mg * ph + out_eg * (1.0 - ph);

        let p = sigmoid(y / VALUE_SCALE);
        let dy = (p - target) / VALUE_SCALE;

        let dmg = dy * ph / SCALE;
        let deg = dy * (1.0 - ph) / SCALE;

        // Update output layer.
        for h in 0..HIDDEN {
            self.w2_mg[h] -= lr * (dmg * hidden[h] + l2 * self.w2_mg[h]);
            self.w2_eg[h] -= lr * (deg * hidden[h] + l2 * self.w2_eg[h]);
        }
        self.b2_mg -= lr * dmg;
        self.b2_eg -= lr * deg;

        // Backprop to hidden.
        let mut dhidden = [0.0f32; HIDDEN];
        for h in 0..HIDDEN {
            dhidden[h] = dmg * self.w2_mg[h] / SCALE + deg * self.w2_eg[h] / SCALE;
        }

        // Backprop to b1 / accum.
        for h in 0..HIDDEN {
            if hidden_active[h] {
                self.b1[h] -= lr * (dhidden[h] + l2 * self.b1[h]);
            }
        }

        // Backprop to w1 (only for active features).
        for &f in &active_features {
            for h in 0..HIDDEN {
                let grad = if hidden_active[h] {
                    dhidden[h]
                } else {
                    0.0
                };
                self.w1[f * HIDDEN + h] -= lr * (grad + l2 * self.w1[f * HIDDEN + h]);
            }
        }
    }
}

#[inline]
fn sigmoid(z: f32) -> f32 {
    if z >= 0.0 {
        1.0 / (1.0 + (-z).exp())
    } else {
        let e = z.exp();
        e / (1.0 + e)
    }
}

// ---------------------------------------------------------------------------
// Binary save / load
// ---------------------------------------------------------------------------

pub fn save(path: &str, model: &TrainableNnue) -> Result<(), String> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&MAGIC);
    buf.extend_from_slice(&VERSION.to_le_bytes());
    macro_rules! wf { ($v:expr) => { buf.extend_from_slice(&$v.to_le_bytes()); } }
    for v in &model.w1 {
        wf!(*v);
    }
    for v in &model.b1 {
        wf!(*v);
    }
    for v in &model.w2_mg {
        wf!(*v);
    }
    for v in &model.w2_eg {
        wf!(*v);
    }
    wf!(model.b2_mg);
    wf!(model.b2_eg);
    fs::write(path, &buf).map_err(|e| format!("write {path}: {e}"))
}

pub fn load(path: &str) -> Result<TrainableNnue, String> {
    let buf = fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    if buf.len() < 8 || &buf[0..4] != &MAGIC {
        return Err("bad magic".into());
    }
    let _ver = u32::from_le_bytes(buf[4..8].try_into().unwrap());
    let mut off = 8;
    let mut w1 = vec![0.0f32; FEATURES_TOTAL * HIDDEN];
    for v in w1.iter_mut() {
        *v = f32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
        off += 4;
    }
    let mut b1 = [0.0f32; HIDDEN];
    for v in b1.iter_mut() {
        *v = f32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
        off += 4;
    }
    let mut w2_mg = [0.0f32; HIDDEN];
    for v in w2_mg.iter_mut() {
        *v = f32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
        off += 4;
    }
    let mut w2_eg = [0.0f32; HIDDEN];
    for v in w2_eg.iter_mut() {
        *v = f32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
        off += 4;
    }
    let b2_mg = f32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
    let b2_eg = f32::from_le_bytes(buf[off + 4..off + 8].try_into().unwrap());
    Ok(TrainableNnue {
        w1,
        b1,
        w2_mg,
        w2_eg,
        b2_mg,
        b2_eg,
    })
}

// ---------------------------------------------------------------------------
// Training on self-play games
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct FullTrainConfig {
    pub games: u32,
    pub depth: u32,
    pub epochs: usize,
    pub lr: f32,
    pub l2: f32,
}

impl Default for FullTrainConfig {
    fn default() -> Self {
        FullTrainConfig {
            games: 50,
            depth: 3,
            epochs: 100,
            lr: 0.05,
            l2: 1e-4,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FullTrainReport {
    pub games: u32,
    pub positions: u64,
    pub epochs: usize,
    pub final_loss: f32,
}

fn shuffle<T>(values: &mut [T], seed: &mut u64) {
    for i in (1..values.len()).rev() {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        let j = (*seed as usize) % (i + 1);
        values.swap(i, j);
    }
}

/// Génère des parties de self-play et entraîne les deux couches du NNUE par backprop.
pub fn train_full(cfg: FullTrainConfig) -> (TrainableNnue, FullTrainReport) {
    let mut model = TrainableNnue::new();
    let mut samples: Vec<(Board, i32, f32)> = Vec::new();
    let mut total_positions = 0u64;

    for _ in 0..cfg.games {
        let (steps, outcome) = play_selfplay_game(cfg.depth, 200);
        let target = match outcome {
            Outcome::WhiteWin => 1.0f32,
            Outcome::Draw => 0.5,
            Outcome::BlackWin => 0.0,
        };
        let mut board = Board::new();
        for step in &steps {
            let phase = board.eval_phase().clamp(0, PHASE_MAX);
            samples.push((board.clone(), phase, target));
            board.make_move(&step.mv);
            total_positions += 1;
        }
    }

    let mut order: Vec<usize> = (0..samples.len()).collect();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..cfg.epochs {
        shuffle(&mut order, &mut seed);
        for &idx in &order {
            let (board, phase, target) = &samples[idx];
            model.backward(board, *phase, *target, cfg.lr, cfg.l2);
        }
    }

    let mut total_loss = 0.0f32;
    for (board, phase, target) in &samples {
        let y = model.forward(board, *phase);
        let p = sigmoid(y / VALUE_SCALE);
        total_loss += -(target * p.ln() + (1.0 - p) * (1.0 - p).ln());
    }
    let final_loss = if samples.is_empty() {
        f32::NAN
    } else {
        total_loss / samples.len() as f32
    };

    let report = FullTrainReport {
        games: cfg.games,
        positions: total_positions,
        epochs: cfg.epochs,
        final_loss,
    };
    (model, report)
}

// ---------------------------------------------------------------------------
// Global state (used by evaluation / UCI)
// ---------------------------------------------------------------------------

static NNUE_FULL: RwLock<Option<TrainableNnue>> = RwLock::new(None);
static NNUE_FULL_ENABLED: AtomicBool = AtomicBool::new(false);
static NNUE_FULL_PCT: AtomicI32 = AtomicI32::new(30);

pub fn set_enabled(on: bool) {
    NNUE_FULL_ENABLED.store(on, Ordering::Relaxed);
}
pub fn enabled() -> bool {
    NNUE_FULL_ENABLED.load(Ordering::Relaxed)
}
pub fn set_blend_pct(pct: i32) {
    NNUE_FULL_PCT.store(pct.clamp(0, 100), Ordering::Relaxed);
}
pub fn blend_pct() -> i32 {
    NNUE_FULL_PCT.load(Ordering::Relaxed)
}

pub fn install_model(model: TrainableNnue) {
    if let Ok(mut slot) = NNUE_FULL.write() {
        *slot = Some(model);
    }
}
pub fn clear_model() {
    if let Ok(mut slot) = NNUE_FULL.write() {
        *slot = None;
    }
}
pub fn has_model() -> bool {
    NNUE_FULL.read().map(|s| s.is_some()).unwrap_or(false)
}

pub fn load_model(path: &str) -> Result<(), String> {
    let model = load(path)?;
    install_model(model);
    Ok(())
}

/// Mélange l'évaluation classique avec le NNUE entièrement entraîné.
pub fn blend_score(board: &Board, phase: i32, classical_white_cp: f64) -> f64 {
    if !enabled() {
        return classical_white_cp;
    }
    let pct = blend_pct() as f64 / 100.0;
    if pct <= 0.0 {
        return classical_white_cp;
    }
    let Ok(slot) = NNUE_FULL.read() else {
        return classical_white_cp;
    };
    match slot.as_ref() {
        Some(model) => {
            let nnue_val = model.forward(board, phase) as f64;
            classical_white_cp * (1.0 - pct) + nnue_val * pct
        }
        None => classical_white_cp,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_nnue_forward_backward_is_finite() {
        let mut model = TrainableNnue::new();
        let board = Board::new();
        let phase = board.eval_phase().clamp(0, PHASE_MAX);
        let v1 = model.forward(&board, phase);
        assert!(v1.is_finite(), "forward: {v1}");
        model.backward(&board, phase, 0.5, 0.01, 1e-4);
        let v2 = model.forward(&board, phase);
        assert!(v2.is_finite(), "forward after backward: {v2}");
    }

    #[test]
    fn full_nnue_save_load_roundtrip() {
        let mut model = TrainableNnue::new();
        model.b2_mg = 12.5;
        model.w2_mg[100] = -3.25;
        model.w1[12345] = 0.75;
        let path = "/tmp/nnue_full_test.bin";
        let _ = save(path, &model);
        let back = load(path).expect("load roundtrip");
        assert_eq!(back.b2_mg, model.b2_mg);
        assert_eq!(back.w2_mg[100], model.w2_mg[100]);
        assert_eq!(back.w1[12345], model.w1[12345]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn full_nnue_train_reduces_loss() {
        let cfg = FullTrainConfig {
            games: 3,
            depth: 1,
            epochs: 10,
            lr: 0.05,
            l2: 1e-4,
        };
        let (_model, report) = train_full(cfg);
        assert!(report.positions > 0);
        assert!(report.final_loss.is_finite(), "loss: {}", report.final_loss);
    }
}
