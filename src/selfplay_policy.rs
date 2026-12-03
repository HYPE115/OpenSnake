//! Tête de politique (policy head) RL from scratch.
//! Apprend π(a|s) (softmax sur coups légaux) via auto-jeu + entropie croisée.
//! Complète les modèles de valeur (`rl.rs`, `selfplay.rs`). Aucun framework,
//! dépendance, GPU. Modèle linéaire pièce×case (5×64) sur le successeur.
//! Expérimental, aucun gain revendiqué. Désactivé par défaut.

use crate::board::{Board, Move};
use crate::move_gen::legal_moves;
use crate::selfplay::{features, SELF_FEATURES};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};

pub const POLICY_FEATURES: usize = SELF_FEATURES; // 320
const VALUE_SCALE: f64 = 400.0;

#[derive(Clone, Debug)]
pub struct PolicyModel {
    pub weights: [f64; POLICY_FEATURES],
    pub bias: f64,
    pub games: u32,
    pub positions: u64,
    pub loss: f64,
}

impl Default for PolicyModel {
    fn default() -> Self {
        Self::new()
    }
}

impl PolicyModel {
    pub fn new() -> Self {
        let mut weights = [0.0; POLICY_FEATURES];
        let material = [1.0, 3.2, 3.3, 5.0, 9.0];
        for (pi, value) in material.iter().enumerate() {
            for sq in 0..64 {
                weights[pi * 64 + sq] = *value;
            }
        }
        PolicyModel {
            weights,
            bias: 0.0,
            games: 0,
            positions: 0,
            loss: f64::NAN,
        }
    }

    pub fn score_move(&self, board: &Board, mv: &Move) -> f64 {
        let mut next = *board;
        next.make_move(mv);
        let x = features(&next);
        self.bias + self.weights.iter().zip(x.iter()).map(|(w, f)| w * f).sum::<f64>()
    }

    pub fn policy(&self, board: &Board) -> Vec<(Move, f64)> {
        let moves: Vec<Move> = legal_moves(board);
        if moves.is_empty() {
            return Vec::new();
        }
        let scores: Vec<f64> = moves.iter().map(|m| self.score_move(board, m)).collect();
        let max = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mut exps = Vec::with_capacity(moves.len());
        let mut sum = 0.0;
        for &s in &scores {
            let e = ((s - max) / VALUE_SCALE).exp();
            exps.push(e);
            sum += e;
        }
        moves
            .into_iter()
            .zip(exps.into_iter().map(|e| e / sum))
            .collect()
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("# OpenSnake self-play policy model v1\n");
        out.push_str("# politique from scratch : softmax, linéaire pièce x case\n");
        out.push_str(&format!("games {}\n", self.games));
        out.push_str(&format!("positions {}\n", self.positions));
        out.push_str(&format!("loss {:.17}\n", self.loss));
        out.push_str(&format!("bias {:.17}\n", self.bias));
        for (i, w) in self.weights.iter().enumerate() {
            out.push_str(&format!("w {} {:.17}\n", i, w));
        }
        out
    }

    pub fn from_text(text: &str) -> Result<Self, String> {
        let mut model = PolicyModel::new();
        let mut seen = [false; POLICY_FEATURES];
        let mut count = 0usize;
        let mut bias_seen = false;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            match parts.first().copied() {
                Some("games") => model.games = parts.get(1).and_then(|s| s.parse().ok()).ok_or_else(|| format!("games invalide: {line}"))?,
                Some("positions") => model.positions = parts.get(1).and_then(|s| s.parse().ok()).ok_or_else(|| format!("positions invalide: {line}"))?,
                Some("loss") => model.loss = parts.get(1).and_then(|s| s.parse().ok()).ok_or_else(|| format!("loss invalide: {line}"))?,
                Some("bias") => {
                    model.bias = parts.get(1).and_then(|s| s.parse().ok()).ok_or_else(|| format!("bias invalide: {line}"))?;
                    bias_seen = true;
                }
                Some("w") => {
                    let idx: usize = parts.get(1).and_then(|s| s.parse().ok()).ok_or_else(|| format!("index invalide: {line}"))?;
                    let value: f64 = parts.get(2).and_then(|s| s.parse().ok()).ok_or_else(|| format!("valeur invalide: {line}"))?;
                    if idx >= POLICY_FEATURES {
                        return Err(format!("index hors bornes: {idx}"));
                    }
                    if !value.is_finite() {
                        return Err(format!("poids non fini à {idx}"));
                    }
                    model.weights[idx] = value;
                    if !seen[idx] {
                        seen[idx] = true;
                        count += 1;
                    }
                }
                _ => {}
            }
        }
        if !bias_seen {
            return Err("biais manquant".to_string());
        }
        if count != POLICY_FEATURES {
            return Err(format!("poids incomplets: {count}/{POLICY_FEATURES}"));
        }
        Ok(model)
    }
}

// ---------------------------------------------------------------------------
// Entraînement par auto-jeu : entropie croisée (softmax) sur les coups joués.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct PolicyTrainConfig {
    pub games: u32,
    pub depth: u32,
    pub max_plies: u32,
    pub epochs: usize,
    pub learning_rate: f64,
    pub l2: f64,
}

impl Default for PolicyTrainConfig {
    fn default() -> Self {
        PolicyTrainConfig {
            games: 50,
            depth: 2,
            max_plies: 150,
            epochs: 100,
            learning_rate: 0.05,
            l2: 1e-4,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PolicyTrainReport {
    pub games: u32,
    pub positions: u64,
    pub epochs: usize,
    pub final_loss: f64,
}

struct PolicySample {
    moves: Vec<(Move, [f64; POLICY_FEATURES])>,
    played: usize,
}

fn dataset_from_selfplay(games: u32, depth: u32, max_plies: u32) -> Vec<PolicySample> {
    let mut samples = Vec::new();
    for _ in 0..games {
        let (steps, _outcome) = crate::selfplay::play_selfplay_game(depth, max_plies);
        for step in &steps {
            let board = &step.board;
            let played = step.mv;
            let moves: Vec<Move> = legal_moves(board);
            let played_idx = moves.iter().position(|m| *m == played).unwrap_or(0);
            let mut feat_moves = Vec::with_capacity(moves.len());
            for m in &moves {
                let mut next = *board;
                next.make_move(m);
                feat_moves.push((*m, features(&next)));
            }
            samples.push(PolicySample {
                moves: feat_moves,
                played: played_idx,
            });
        }
    }
    samples
}

#[inline]
fn softmax(scores: &[f64]) -> Vec<f64> {
    let max = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut exps = Vec::with_capacity(scores.len());
    let mut sum = 0.0;
    for &s in scores {
        let e = ((s - max) / VALUE_SCALE).exp();
        exps.push(e);
        sum += e;
    }
    exps.iter().map(|e| e / sum).collect()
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

/// Entraîne la tête de politique par auto-jeu : chaque position est associée au
/// coup joué, et une entropie croisée (softmax) met à jour les poids (SGD + L2).
pub fn train_policy(cfg: PolicyTrainConfig) -> (PolicyModel, PolicyTrainReport) {
    let samples = dataset_from_selfplay(cfg.games, cfg.depth, cfg.max_plies);
    let positions = samples.len();
    let mut model = PolicyModel::new();
    model.games = cfg.games;
    model.positions = positions as u64;

    let mut order: Vec<usize> = (0..samples.len()).collect();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;

    for _ in 0..cfg.epochs {
        shuffle(&mut order, &mut seed);
        for &idx in &order {
            let sample = &samples[idx];
            let n = sample.moves.len();
            let mut scores = vec![0.0f64; n];
            for (i, (_m, x)) in sample.moves.iter().enumerate() {
                scores[i] = model.bias + model.weights.iter().zip(x.iter()).map(|(w, f)| w * f).sum::<f64>();
            }
            let mut grad = softmax(&scores);
            grad[sample.played] -= 1.0;
            for g in &mut grad {
                *g /= VALUE_SCALE;
            }
            let mut grad_w = [0.0; POLICY_FEATURES];
            for (i, (_m, x)) in sample.moves.iter().enumerate() {
                let g = grad[i];
                if g != 0.0 {
                    for (f, xf) in x.iter().enumerate() {
                        grad_w[f] += g * *xf;
                    }
                }
            }
            let grad_b: f64 = grad.iter().sum::<f64>();
            for (w, gw) in model.weights.iter_mut().zip(grad_w.iter()) {
                *w -= cfg.learning_rate * (gw + cfg.l2 * *w);
            }
            model.bias -= cfg.learning_rate * grad_b;
        }
    }

    let mut total = 0.0;
    for sample in &samples {
        let n = sample.moves.len();
        let mut scores = vec![0.0f64; n];
        for (i, (_m, x)) in sample.moves.iter().enumerate() {
            scores[i] = model.bias + model.weights.iter().zip(x.iter()).map(|(w, f)| w * f).sum::<f64>();
        }
        let p = softmax(&scores);
        total -= p[sample.played].clamp(1e-9, 1.0 - 1e-9).ln();
    }
    let final_loss = if samples.is_empty() {
        f64::NAN
    } else {
        total / samples.len() as f64
    };
    model.loss = final_loss;

    (
        model,
        PolicyTrainReport {
            games: cfg.games,
            positions: positions as u64,
            epochs: cfg.epochs,
            final_loss,
        },
    )
}

// ---------------------------------------------------------------------------
// Modèle global utilisé par la recherche (désactivé par défaut).
// ---------------------------------------------------------------------------

static POLICY: OnceLock<RwLock<Option<PolicyModel>>> = OnceLock::new();
static POLICY_ENABLED: AtomicBool = AtomicBool::new(false);

fn model_slot() -> &'static RwLock<Option<PolicyModel>> {
    POLICY.get_or_init(|| RwLock::new(None))
}

pub fn set_enabled(on: bool) {
    POLICY_ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    POLICY_ENABLED.load(Ordering::Relaxed)
}

pub fn install_model(model: PolicyModel) {
    if let Ok(mut slot) = model_slot().write() {
        *slot = Some(model);
    }
}

pub fn clear_model() {
    if let Ok(mut slot) = model_slot().write() {
        *slot = None;
    }
}

pub fn has_model() -> bool {
    model_slot()
        .read()
        .map(|slot| slot.is_some())
        .unwrap_or(false)
}

pub fn model_summary() -> Option<(u32, u64, f64)> {
    let slot = model_slot().read().ok()?;
    slot.as_ref().map(|m| (m.games, m.positions, m.loss))
}

pub fn load_model(path: &str) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("lecture {path}: {e}"))?;
    let model = PolicyModel::from_text(&text)?;
    install_model(model);
    Ok(())
}

pub fn save_model(path: &str) -> Result<(), String> {
    let slot = model_slot()
        .read()
        .map_err(|_| "verrou de politique empoisonné".to_string())?;
    let model = slot
        .as_ref()
        .ok_or_else(|| "aucun modèle de politique chargé".to_string())?;
    fs::write(path, model.to_text()).map_err(|e| format!("écriture {path}: {e}"))
}

pub fn move_score(board: &Board, mv: &Move) -> Option<f64> {
    let slot = model_slot().read().ok()?;
    slot.as_ref().map(|m| m.score_move(board, mv))
}

pub fn reorder_root(board: &Board, moves: &mut Vec<Move>) {
    if !enabled() {
        return;
    }
    let Ok(slot) = model_slot().read() else {
        return;
    };
    let Some(model) = slot.as_ref() else {
        return;
    };
    if moves.is_empty() {
        return;
    }
    let mut scored: Vec<(f64, Move)> = moves
        .iter()
        .map(|m| (model.score_move(board, m), *m))
        .collect();
    scored.sort_by(|(sa, _), (sb, _)| sb.partial_cmp(sa).unwrap_or(std::cmp::Ordering::Equal));
    *moves = scored.into_iter().map(|(_, m)| m).collect();
}

pub fn policy_move_scores(board: &Board) -> Vec<(Move, f64)> {
    let Ok(slot) = model_slot().read() else {
        return Vec::new();
    };
    match slot.as_ref() {
        Some(model) => model.policy(board),
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_text_roundtrip() {
        let mut model = PolicyModel::new();
        model.bias = 2.5;
        model.weights[0] = -1.25;
        model.weights[319] = 3.75;
        model.games = 7;
        model.positions = 42;
        model.loss = 0.65;
        let text = model.to_text();
        let back = PolicyModel::from_text(&text).expect("roundtrip");
        assert_eq!(back.bias, model.bias);
        assert_eq!(back.weights[0], model.weights[0]);
        assert_eq!(back.weights[319], model.weights[319]);
        assert_eq!(back.games, 7);
        assert_eq!(back.positions, 42);
    }

    #[test]
    fn policy_softmax_sums_to_one() {
        let board = Board::new();
        let model = PolicyModel::new();
        let dist = model.policy(&board);
        assert!(!dist.is_empty());
        let sum: f64 = dist.iter().map(|(_, p)| p).sum();
        assert!((sum - 1.0).abs() < 1e-9, "somme softmax = {sum}");
        for (_, p) in &dist {
            assert!((0.0..=1.0).contains(p), "proba hors borne: {p}");
        }
    }

    #[test]
    fn policy_training_is_finite() {
        let cfg = PolicyTrainConfig {
            games: 3,
            depth: 1,
            max_plies: 30,
            epochs: 10,
            learning_rate: 0.05,
            l2: 1e-4,
        };
        let (_model, report) = train_policy(cfg);
        assert!(report.positions > 0);
        assert!(report.final_loss.is_finite(), "loss: {}", report.final_loss);
    }
}
