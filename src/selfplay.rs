//! Apprentissage par renforcement from scratch — self-play + valeur Monte-Carlo.
//!
//! HONNÊTETÉ : il n'y a **aucun framework ML/RL**, aucune dépendance, pas de
//! GPU, pas de réseau de neurones profond. C'est un moteur qui se joue contre
//! lui-même, génère ses propres parties, et entraîne une **fonction de valeur
//! linéaire** (caractéristiques pièce × case) par régression logistique sur le
//! résultat final (TD(1) Monte-Carlo). C'est expérimental, probablement faible,
//! et **aucun gain de force n'est revendiqué». `archive.pgn` n'est pas utilisé
//! ici : les parties sont générées par OpenSnake lui-même.

use crate::board::{Board, Color, Move, PieceType};
use crate::move_gen::legal_moves;
use crate::search::Searcher;
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{OnceLock, RwLock};

/// Caractéristiques : 5 types de pièces × 64 cases (point de vue Blanc).
pub const SELF_FEATURES: usize = 5 * 64;

#[inline]
fn piece_index(kind: PieceType) -> Option<usize> {
    match kind {
        PieceType::Pawn => Some(0),
        PieceType::Knight => Some(1),
        PieceType::Bishop => Some(2),
        PieceType::Rook => Some(3),
        PieceType::Queen => Some(4),
        PieceType::King => None,
    }
}

#[inline]
fn relative_square(sq: u8, color: Color) -> usize {
    match color {
        Color::White => sq as usize,
        Color::Black => (sq as usize) ^ 56,
    }
}

/// Caractéristiques pièce × case, signe + pour Blanc, - pour Noir.
pub fn features(board: &Board) -> [f64; SELF_FEATURES] {
    let mut x = [0.0; SELF_FEATURES];
    for color in [Color::White, Color::Black] {
        let sign = if color == Color::White { 1.0 } else { -1.0 };
        for kind in [
            PieceType::Pawn,
            PieceType::Knight,
            PieceType::Bishop,
            PieceType::Rook,
            PieceType::Queen,
        ] {
            let Some(pi) = piece_index(kind) else { continue };
            let mut bb = board.piece_bb(kind) & board.color_bb(color);
            while bb != 0 {
                let sq = bb.trailing_zeros() as u8;
                bb &= bb - 1;
                x[pi * 64 + relative_square(sq, color)] += sign;
            }
        }
    }
    x
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    WhiteWin,
    Draw,
    BlackWin,
}

impl Outcome {
    pub fn target(self) -> f64 {
        match self {
            Outcome::WhiteWin => 1.0,
            Outcome::Draw => 0.5,
            Outcome::BlackWin => 0.0,
        }
    }
}

/// Un coup joué avec le board avant le coup (pour l'entraînement).
pub(crate) struct Step {
    pub(crate) board: Board,
    #[allow(dead_code)]
    pub(crate) mv: Move,
}

/// Joue une partie complète d'OpenSnake contre lui-même.
/// `depth` : profondeur de recherche pour chaque camp (0 = évaluation statique seule).
/// `max_plies` : sécurité contre les parties infinies.
pub fn play_selfplay_game(depth: u32, max_plies: u32) -> (Vec<Step>, Outcome) {
    let mut board = Board::new();
    let mut steps: Vec<Step> = Vec::new();
    let mut plies = 0u32;

    loop {
        if plies >= max_plies {
            return (steps, Outcome::Draw);
        }

        // Vérifier mat / nulle : pas de coup légal.
        let moves = legal_moves(&board);
        if moves.is_empty() {
            // Le joueur au trait est échec et mat (perdu) ou pat (nulle).
            // On détermine simplement par le fait qu'il n'a pas de coup : si le
            // roi est attaqué, c'est mat (perte pour le joueur au trait).
            let in_check = board.is_in_check(board.turn);
            let outcome = if in_check {
                match board.turn {
                    Color::White => Outcome::BlackWin,
                    Color::Black => Outcome::WhiteWin,
                }
            } else {
                Outcome::Draw
            };
            return (steps, outcome);
        }

        // Recherche du meilleur coup pour le joueur au trait.
        let mut searcher = Searcher::new();
        searcher.forced_depth = Some(depth);
        let result = searcher.search(&board, None);
        let Some(best) = result.best_move else {
            // Fallback : premier coup légal.
            let Some(fallback) = moves.into_iter().next() else {
                return (steps, Outcome::Draw);
            };
            steps.push(Step { board: board.clone(), mv: fallback });
            board.make_move(&fallback);
            plies += 1;
            continue;
        };

        steps.push(Step {
            board: board.clone(),
            mv: best,
        });
        board.make_move(&best);
        plies += 1;
    }
}

/// Génère N parties de self-play et retourne toutes les positions avec leur cible.
pub fn generate_selfplay_dataset(
    games: u32,
    depth: u32,
    max_plies: u32,
) -> Vec<([f64; SELF_FEATURES], f64)> {
    let mut dataset: Vec<([f64; SELF_FEATURES], f64)> = Vec::new();
    for g in 0..games {
        let (steps, outcome) = play_selfplay_game(depth, max_plies);
        let target = outcome.target();
        for step in &steps {
            dataset.push((features(&step.board), target));
        }
        // Log léger via stdout capturé par l'appelant si besoin.
        let _ = g;
    }
    dataset
}

/// Modèle de valeur linéaire pour le self-play.
#[derive(Clone, Debug)]
pub struct SelfPlayModel {
    pub weights: [f64; SELF_FEATURES],
    pub bias: f64,
    pub games: u32,
    pub positions: u64,
    pub loss: f64,
}

impl Default for SelfPlayModel {
    fn default() -> Self {
        Self::new()
    }
}

impl SelfPlayModel {
    pub fn new() -> Self {
        // Initialisation : matériel seul pour partir d'une évaluation raisonnable.
        let mut weights = [0.0; SELF_FEATURES];
        let material = [100.0, 320.0, 330.0, 500.0, 900.0];
        for (pi, value) in material.iter().enumerate() {
            for sq in 0..64 {
                weights[pi * 64 + sq] = *value;
            }
        }
        SelfPlayModel {
            weights,
            bias: 0.0,
            games: 0,
            positions: 0,
            loss: f64::NAN,
        }
    }

    pub fn value_white(&self, board: &Board) -> f64 {
        let x = features(board);
        let mut v = self.bias;
        for (w, f) in self.weights.iter().zip(x.iter()) {
            v += w * f;
        }
        v
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("# OpenSnake self-play value model v1\n");
        out.push_str("# self-play Monte-Carlo value learning (TD(1))\n");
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
        let mut model = SelfPlayModel::new();
        let mut seen = [false; SELF_FEATURES];
        let mut count = 0usize;
        let mut bias_seen = false;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            match parts.first().copied() {
                Some("games") => {
                    model.games = parts
                        .get(1)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("ligne games invalide: {line}"))?;
                }
                Some("positions") => {
                    model.positions = parts
                        .get(1)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("ligne positions invalide: {line}"))?;
                }
                Some("loss") => {
                    model.loss = parts
                        .get(1)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("ligne loss invalide: {line}"))?;
                }
                Some("bias") => {
                    model.bias = parts
                        .get(1)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("ligne bias invalide: {line}"))?;
                    bias_seen = true;
                }
                Some("w") => {
                    let idx: usize = parts
                        .get(1)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("index de poids invalide: {line}"))?;
                    let value: f64 = parts
                        .get(2)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("valeur de poids invalide: {line}"))?;
                    if idx >= SELF_FEATURES {
                        return Err(format!("index de poids hors bornes: {idx}"));
                    }
                    if !value.is_finite() {
                        return Err(format!("poids non fini à l'index {idx}"));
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
        if count != SELF_FEATURES {
            return Err(format!(
                "poids incomplets: {count}/{SELF_FEATURES} entrées"
            ));
        }
        Ok(model)
    }
}

// ---------------------------------------------------------------------------
// Entraînement
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct SelfPlayTrainConfig {
    pub games: u32,
    pub depth: u32,
    pub max_plies: u32,
    pub epochs: usize,
    pub learning_rate: f64,
    pub l2: f64,
}

impl Default for SelfPlayTrainConfig {
    fn default() -> Self {
        SelfPlayTrainConfig {
            games: 50,
            depth: 3,
            max_plies: 200,
            epochs: 100,
            learning_rate: 0.05,
            l2: 1e-4,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SelfPlayTrainReport {
    pub games: u32,
    pub positions: u64,
    pub epochs: usize,
    pub final_loss: f64,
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
fn binary_cross_entropy(p: f64, target: f64) -> f64 {
    let p = p.clamp(1e-9, 1.0 - 1e-9);
    -(target * p.ln() + (1.0 - p) * (1.0 - p).ln())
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

/// Entraîne le modèle de valeur par self-play : le moteur joue contre lui-même,
/// chaque position est étiquetée par le résultat final, et une régression
/// logistique met à jour les poids linéaires.
pub fn train_selfplay(cfg: SelfPlayTrainConfig) -> (SelfPlayModel, SelfPlayTrainReport) {
    let dataset = generate_selfplay_dataset(cfg.games, cfg.depth, cfg.max_plies);
    let positions = dataset.len();
    let mut model = SelfPlayModel::new();
    model.games = cfg.games;
    model.positions = positions as u64;

    let mut order: Vec<usize> = (0..dataset.len()).collect();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;

    const VALUE_SCALE: f64 = 400.0;

    for _ in 0..cfg.epochs {
        shuffle(&mut order, &mut seed);
        for &idx in &order {
            let (x, target) = &dataset[idx];
            let value = model.bias
                + model
                    .weights
                    .iter()
                    .zip(x.iter())
                    .map(|(w, f)| w * f)
                    .sum::<f64>();
            let p = sigmoid(value / VALUE_SCALE);
            let grad = (p - target) / VALUE_SCALE;
            for (w, f) in model.weights.iter_mut().zip(x.iter()) {
                if *f != 0.0 {
                    *w -= cfg.learning_rate * (grad * *f + cfg.l2 * *w);
                }
            }
            model.bias -= cfg.learning_rate * grad;
        }
    }

    let mut total = 0.0;
    for (x, target) in &dataset {
        let value = model.bias
            + model
                .weights
                .iter()
                .zip(x.iter())
                .map(|(w, f)| w * f)
                .sum::<f64>();
        total += binary_cross_entropy(sigmoid(value / VALUE_SCALE), *target);
    }
    model.loss = if dataset.is_empty() {
        f64::NAN
    } else {
        total / dataset.len() as f64
    };

    let report = SelfPlayTrainReport {
        games: cfg.games,
        positions: positions as u64,
        epochs: cfg.epochs,
        final_loss: model.loss,
    };
    (model, report)
}

// ---------------------------------------------------------------------------
// Modèle global utilisé par l'évaluation (désactivé par défaut).
// ---------------------------------------------------------------------------

static SELF_MODEL: OnceLock<RwLock<Option<SelfPlayModel>>> = OnceLock::new();
static SELF_ENABLED: AtomicBool = AtomicBool::new(false);
static SELF_BLEND_PCT: AtomicI32 = AtomicI32::new(30);

fn model_slot() -> &'static RwLock<Option<SelfPlayModel>> {
    SELF_MODEL.get_or_init(|| RwLock::new(None))
}

pub fn set_enabled(on: bool) {
    SELF_ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    SELF_ENABLED.load(Ordering::Relaxed)
}

pub fn set_blend_pct(pct: i32) {
    SELF_BLEND_PCT.store(pct.clamp(0, 100), Ordering::Relaxed);
}

pub fn blend_pct() -> i32 {
    SELF_BLEND_PCT.load(Ordering::Relaxed)
}

pub fn install_model(model: SelfPlayModel) {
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

pub fn model_value_white(board: &Board) -> Option<f64> {
    let slot = model_slot().read().ok()?;
    slot.as_ref().map(|m| m.value_white(board))
}

pub fn load_model(path: &str) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("lecture {path}: {e}"))?;
    let model = SelfPlayModel::from_text(&text)?;
    install_model(model);
    Ok(())
}

pub fn save_model(path: &str) -> Result<(), String> {
    let slot = model_slot()
        .read()
        .map_err(|_| "verrou du modèle self-play empoisonné".to_string())?;
    let model = slot
        .as_ref()
        .ok_or_else(|| "aucun modèle self-play chargé".to_string())?;
    fs::write(path, model.to_text()).map_err(|e| format!("écriture {path}: {e}"))
}

/// Mélange l'évaluation classique avec la valeur apprise par self-play.
pub fn blend_score(board: &Board, classical_white_cp: f64) -> f64 {
    if !enabled() {
        return classical_white_cp;
    }
    let pct = blend_pct().clamp(0, 100) as f64 / 100.0;
    if pct <= 0.0 {
        return classical_white_cp;
    }
    let Ok(slot) = model_slot().read() else {
        return classical_white_cp;
    };
    match slot.as_ref() {
        Some(model) => classical_white_cp * (1.0 - pct) + model.value_white(board) * pct,
        None => classical_white_cp,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::alg_to_square;

    #[test]
    fn features_are_symmetric_initial() {
        let board = Board::new();
        let x = features(&board);
        let sum: f64 = x.iter().sum();
        assert_eq!(sum, 0.0, "position initiale symétrique");
    }

    #[test]
    fn model_text_roundtrip() {
        let mut model = SelfPlayModel::new();
        model.bias = 7.5;
        model.weights[0] = -4.25;
        model.weights[319] = 6.5;
        model.games = 10;
        model.positions = 500;
        model.loss = 0.62;
        let text = model.to_text();
        let back = SelfPlayModel::from_text(&text).expect("roundtrip");
        assert_eq!(back.bias, model.bias);
        assert_eq!(back.weights[0], model.weights[0]);
        assert_eq!(back.weights[319], model.weights[319]);
        assert_eq!(back.games, 10);
        assert_eq!(back.positions, 500);
    }

    #[test]
    fn selfplay_one_game_terminates() {
        // Profondeur 1 pour rester très rapide.
        let (steps, outcome) = play_selfplay_game(1, 50);
        assert!(!steps.is_empty(), "la partie doit avoir au moins un coup");
        assert!(
            matches!(
                outcome,
                Outcome::WhiteWin | Outcome::Draw | Outcome::BlackWin
            ),
            "résultat invalide"
        );
        // Vérifier que chaque board peut rejouer le coup.
        let mut board = Board::new();
        for step in &steps {
            assert!(
                legal_moves(&board).contains(&step.mv),
                "coup illégal dans la partie générée"
            );
            board.make_move(&step.mv);
        }
    }

    #[test]
    fn selfplay_training_is_finite() {
        let cfg = SelfPlayTrainConfig {
            games: 5,
            depth: 1,
            max_plies: 30,
            epochs: 20,
            learning_rate: 0.05,
            l2: 1e-4,
        };
        let (_model, report) = train_selfplay(cfg);
        assert!(report.positions > 0);
        assert!(report.final_loss.is_finite(), "loss: {}", report.final_loss);
    }
}
