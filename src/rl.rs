//! Apprentissage par renforcement à partir de parties PGN.
//!
//! Portée honnête : il s'agit d'un **apprentissage de valeur Monte-Carlo
//! (TD(1))** sur le résultat final des parties. Chaque position est étiquetée
//! par le résultat de la partie (victoire Blanche / nulle / victoire Noire) et
//! un modèle linéaire de valeur est entraîné par descente de gradient sur la
//! perte logistique. Ce n'est **pas** AlphaZero/self-play, et le fichier
//! `archive.pgn` (TCEC) ne contient pas de parties d'OpenSnake.
//!
//! Aucune dépendance externe : parseur PGN/SAN, extraction de caractéristiques
//! et entraînement sont écrits en Rust standard.

use crate::board::{alg_to_square, Board, Color, Move, PieceType};
use crate::move_gen::{is_capture, legal_moves};
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{OnceLock, RwLock};

/// 5 types de pièces (pion, cavalier, fou, tour, dame) × 64 cases.
pub const RL_FEATURES: usize = 5 * 64;

/// Échelle de conversion valeur (centipions) -> logit de probabilité.
const VALUE_SCALE: f64 = 400.0;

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
        // Même convention que les PST du moteur : miroir vertical.
        Color::Black => (sq as usize) ^ 56,
    }
}

/// Caractéristiques « pièce × case relative », du point de vue des Blancs.
/// +1 pour une pièce blanche, -1 pour une pièce noire.
pub fn features(board: &Board) -> [f64; RL_FEATURES] {
    let mut x = [0.0; RL_FEATURES];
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

/// Modèle de valeur linéaire (poids par pièce/case + biais), en centipions.
#[derive(Clone, Debug)]
pub struct RlModel {
    pub weights: Vec<f64>,
    pub bias: f64,
    pub games: u32,
    pub positions: u64,
    pub loss: f64,
}

impl Default for RlModel {
    fn default() -> Self {
        Self::new()
    }
}

impl RlModel {
    /// Initialisation « matériel seul » pour stabiliser l'apprentissage :
    /// le modèle part d'une évaluation raisonnable au lieu de zéros.
    pub fn new() -> Self {
        let mut weights = vec![0.0; RL_FEATURES];
        let material = [100.0, 320.0, 330.0, 500.0, 900.0];
        for (pi, value) in material.iter().enumerate() {
            for sq in 0..64 {
                weights[pi * 64 + sq] = *value;
            }
        }
        RlModel {
            weights,
            bias: 0.0,
            games: 0,
            positions: 0,
            loss: f64::NAN,
        }
    }

    /// Valeur estimée en centipions, du point de vue des Blancs.
    pub fn value_white(&self, board: &Board) -> f64 {
        let x = features(board);
        let mut v = self.bias;
        for (w, f) in self.weights.iter().zip(x.iter()) {
            v += w * f;
        }
        v
    }

    /// Valeur du point de vue du joueur au trait.
    pub fn value_stm(&self, board: &Board) -> f64 {
        let v = self.value_white(board);
        match board.turn {
            Color::White => v,
            Color::Black => -v,
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("# OpenSnake RL value model v1\n");
        out.push_str("# game-outcome Monte-Carlo value learning (TD(1))\n");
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
        let mut model = RlModel::new();
        let mut seen = vec![false; RL_FEATURES];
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
                    if idx >= RL_FEATURES {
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
        if count != RL_FEATURES {
            return Err(format!(
                "poids incomplets: {count}/{RL_FEATURES} entrées"
            ));
        }
        Ok(model)
    }
}

// ---------------------------------------------------------------------------
// Modèle global utilisé par l'évaluation (désactivé par défaut).
// ---------------------------------------------------------------------------

static RL_MODEL: OnceLock<RwLock<Option<RlModel>>> = OnceLock::new();
static RL_ENABLED: AtomicBool = AtomicBool::new(false);
static RL_BLEND_PCT: AtomicI32 = AtomicI32::new(30);

fn model_slot() -> &'static RwLock<Option<RlModel>> {
    RL_MODEL.get_or_init(|| RwLock::new(None))
}

pub fn set_enabled(on: bool) {
    RL_ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    RL_ENABLED.load(Ordering::Relaxed)
}

pub fn set_blend_pct(pct: i32) {
    RL_BLEND_PCT.store(pct.clamp(0, 100), Ordering::Relaxed);
}

pub fn blend_pct() -> i32 {
    RL_BLEND_PCT.load(Ordering::Relaxed)
}

pub fn install_model(model: RlModel) {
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
    let model = RlModel::from_text(&text)?;
    install_model(model);
    Ok(())
}

pub fn save_model(path: &str) -> Result<(), String> {
    let slot = model_slot()
        .read()
        .map_err(|_| "verrou du modèle RL empoisonné".to_string())?;
    let model = slot
        .as_ref()
        .ok_or_else(|| "aucun modèle RL chargé".to_string())?;
    fs::write(path, model.to_text()).map_err(|e| format!("écriture {path}: {e}"))
}

/// Mélange l'évaluation classique (centipions, perspective Blanche) avec la
/// valeur apprise. Sans modèle ou si `UseRlEval=false`, renvoie l'évaluation
/// classique inchangée.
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

// ---------------------------------------------------------------------------
// PGN / SAN
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameOutcome {
    WhiteWin,
    Draw,
    BlackWin,
}

impl GameOutcome {
    pub fn from_result(token: &str) -> Option<Self> {
        match token {
            "1-0" => Some(GameOutcome::WhiteWin),
            "0-1" => Some(GameOutcome::BlackWin),
            "1/2-1/2" | "1/2" | "0.5-0.5" => Some(GameOutcome::Draw),
            _ => None,
        }
    }

    /// Cible de régression dans [0, 1] pour la perte logistique.
    fn target(self) -> f64 {
        match self {
            GameOutcome::WhiteWin => 1.0,
            GameOutcome::Draw => 0.5,
            GameOutcome::BlackWin => 0.0,
        }
    }

    /// Résultat du point de vue des Blancs dans [-1, 1].
    pub fn white_score(self) -> f64 {
        match self {
            GameOutcome::WhiteWin => 1.0,
            GameOutcome::Draw => 0.0,
            GameOutcome::BlackWin => -1.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PgnGame {
    pub outcome: GameOutcome,
    pub moves: Vec<Move>,
}

#[derive(Clone, Debug, Default)]
pub struct PgnStats {
    /// Parties avec au moins un coup et un résultat.
    pub games: usize,
    /// Parties dont tous les coups SAN ont été rejoués légalement.
    pub parsed_games: usize,
    pub moves: usize,
    pub skipped_tokens: usize,
    pub error_count: usize,
    /// Premières erreurs seulement (pour ne pas saturer la mémoire).
    pub errors: Vec<String>,
}

fn strip_san_suffix(token: &str) -> &str {
    token.trim_end_matches(|c| matches!(c, '+' | '#' | '!' | '?'))
}

fn strip_move_number(token: &str) -> &str {
    if token
        .chars()
        .next()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false)
    {
        if let Some(pos) = token.find('.') {
            return &token[pos + 1..];
        }
    }
    token
}

fn looks_like_san(token: &str) -> bool {
    let t = strip_san_suffix(token);
    match t.chars().next() {
        Some(c) if matches!(c, 'K' | 'Q' | 'R' | 'B' | 'N' | 'O' | '0') => true,
        Some(c) if ('a'..='h').contains(&c) => true,
        _ => false,
    }
}

fn char_to_piece(c: char) -> Option<PieceType> {
    match c.to_ascii_uppercase() {
        'P' => Some(PieceType::Pawn),
        'N' => Some(PieceType::Knight),
        'B' => Some(PieceType::Bishop),
        'R' => Some(PieceType::Rook),
        'Q' => Some(PieceType::Queen),
        'K' => Some(PieceType::King),
        _ => None,
    }
}

/// Convertit un coup SAN en coup légal. Ignore `+`, `#`, `!`, `?`, et gère
/// roque, promotion, captures, prise en passant et désambiguïsation.
pub fn parse_san(board: &Board, token: &str) -> Option<Move> {
    let mut s = strip_san_suffix(token);
    if s.is_empty() {
        return None;
    }
    // Suffixe "e.p." éventuel.
    let lower = s.to_ascii_lowercase();
    if lower.ends_with("e.p.") {
        s = s[..s.len() - 4].trim_end();
        if s.is_empty() {
            return None;
        }
    }

    // Roque (O-O / 0-0 / O-O-O / 0-0-0).
    let castle = s.replace('0', "O");
    if castle == "O-O" || castle == "O-O-O" {
        let (king_from, king_to) = match (castle.as_str(), board.turn) {
            ("O-O", Color::White) => (4u8, 6u8),
            ("O-O", Color::Black) => (60u8, 62u8),
            ("O-O-O", Color::White) => (4u8, 2u8),
            ("O-O-O", Color::Black) => (60u8, 58u8),
            _ => return None,
        };
        return legal_moves(board).into_iter().find(|m| {
            m.from == king_from
                && m.to == king_to
                && m.promotion.is_none()
                && board.get(m.from).map(|p| p.kind) == Some(PieceType::King)
        });
    }

    // Promotion : "=Q" ou suffixe "Q" après un rang (ex: e8Q).
    let mut promo: Option<PieceType> = None;
    let mut body = s.to_string();
    if let Some(eq) = body.find('=') {
        let c = body[eq + 1..].chars().next()?;
        promo = Some(char_to_piece(c)?);
        body.truncate(eq);
    } else {
        let bytes = body.as_bytes();
        if bytes.len() >= 2 {
            let last = bytes[bytes.len() - 1];
            let prev = bytes[bytes.len() - 2];
            if matches!(last, b'Q' | b'R' | b'B' | b'N') && prev.is_ascii_digit() {
                promo = Some(char_to_piece(last as char)?);
                body.pop();
            }
        }
    }

    if body.len() < 2 {
        return None;
    }
    let dest = &body[body.len() - 2..];
    let to = alg_to_square(dest)?;
    let prefix = &body[..body.len() - 2];

    let first = prefix.chars().next();
    // Attention : les lettres de pièce SAN sont MAJUSCULES. Un `b` minuscule
    // au début de `bxc6` est la colonne du pion, pas un fou.
    let (kind, after) = match first {
        Some('K') => (PieceType::King, &prefix[1..]),
        Some('Q') => (PieceType::Queen, &prefix[1..]),
        Some('R') => (PieceType::Rook, &prefix[1..]),
        Some('B') => (PieceType::Bishop, &prefix[1..]),
        Some('N') => (PieceType::Knight, &prefix[1..]),
        _ => (PieceType::Pawn, prefix),
    };
    let capture = after.contains('x');
    let rest = after.replace('x', "");
    let mut dis_file: Option<u8> = None;
    let mut dis_rank: Option<u8> = None;
    for c in rest.chars() {
        if ('a'..='h').contains(&c) {
            dis_file = Some(c as u8 - b'a');
        } else if ('1'..='8').contains(&c) {
            dis_rank = Some(c as u8 - b'1');
        } else {
            return None;
        }
    }

    let matches = |strict_capture: bool| -> Vec<Move> {
        let mut out = Vec::new();
        for m in legal_moves(board) {
            if m.to != to || m.promotion != promo {
                continue;
            }
            let Some(piece) = board.get(m.from) else {
                continue;
            };
            if piece.kind != kind || piece.color != board.turn {
                continue;
            }
            if let Some(f) = dis_file {
                if m.from % 8 != f {
                    continue;
                }
            }
            if let Some(r) = dis_rank {
                if m.from / 8 != r {
                    continue;
                }
            }
            if strict_capture && capture != is_capture(board, &m) {
                continue;
            }
            out.push(m);
        }
        out
    };

    let mut candidates = matches(true);
    if candidates.is_empty() {
        // Tolérance : certains PGN omettent ou ajoutent `x` de façon douteuse.
        candidates = matches(false);
    }
    if candidates.len() == 1 {
        Some(candidates[0])
    } else {
        None
    }
}

fn replay_san(san: &[String]) -> Result<Vec<Move>, String> {
    let mut board = Board::new();
    let mut moves = Vec::with_capacity(san.len());
    for (i, token) in san.iter().enumerate() {
        let Some(mv) = parse_san(&board, token) else {
            return Err(format!(
                "coup {} '{}' illégal au ply {} (FEN {})",
                i + 1,
                token,
                i,
                board.to_fen()
            ));
        };
        board.make_move(&mv);
        moves.push(mv);
    }
    Ok(moves)
}

fn flush_game(
    pending: &mut Vec<String>,
    result: Option<GameOutcome>,
    games: &mut Vec<PgnGame>,
    stats: &mut PgnStats,
) {
    if pending.is_empty() {
        return;
    }
    let san = std::mem::take(pending);
    stats.games += 1;
    let Some(outcome) = result else {
        stats.error_count += 1;
        if stats.errors.len() < 10 {
            stats.errors.push("partie sans résultat".to_string());
        }
        return;
    };
    match replay_san(&san) {
        Ok(moves) => {
            stats.parsed_games += 1;
            stats.moves += moves.len();
            games.push(PgnGame { outcome, moves });
        }
        Err(err) => {
            stats.error_count += 1;
            if stats.errors.len() < 10 {
                stats.errors.push(err);
            }
        }
    }
}

/// Parse un PGN (parties depuis la position initiale), en ignorant en-têtes,
/// commentaires `{...}`, commentaires `;`, variations `(...)`, NAG et numéros
/// de coups. Les coups SAN sont rejoués pour valider leur légalité.
pub fn parse_pgn(text: &str) -> (Vec<PgnGame>, PgnStats) {
    let mut games = Vec::new();
    let mut stats = PgnStats::default();
    let mut pending: Vec<String> = Vec::new();
    let mut pending_result: Option<GameOutcome> = None;
    let mut in_comment = false;
    let mut paren_depth = 0usize;

    for line in text.lines() {
        let trimmed = line.trim_start();

        // En-têtes PGN : `[Result "..."]`, et nouvelle partie sur `[Event ...]`.
        if trimmed.starts_with('[') {
            if trimmed.starts_with("[Event ") {
                if !pending.is_empty() {
                    flush_game(&mut pending, pending_result, &mut games, &mut stats);
                }
                pending_result = None;
                in_comment = false;
                paren_depth = 0;
            }
            if trimmed.starts_with("[Result ") {
                let value = trimmed
                    .trim_start_matches("[Result")
                    .trim()
                    .trim_end_matches(']')
                    .trim_matches('"');
                if let Some(outcome) = GameOutcome::from_result(value) {
                    pending_result = Some(outcome);
                }
            }
            continue;
        }

        let mut buf = String::new();
        for ch in line.chars() {
            if in_comment {
                if ch == '}' {
                    in_comment = false;
                }
                continue;
            }
            match ch {
                '{' => {
                    in_comment = true;
                    buf.push(' ');
                }
                ';' => break,
                '(' => {
                    paren_depth += 1;
                    buf.push(' ');
                }
                ')' => {
                    paren_depth = paren_depth.saturating_sub(1);
                    buf.push(' ');
                }
                _ if paren_depth == 0 => buf.push(ch),
                _ => {}
            }
        }

        for raw in buf.split_whitespace() {
            let token = strip_move_number(raw);
            if token.is_empty() || token == "..." || token.starts_with('$') {
                continue;
            }
            if let Some(outcome) = GameOutcome::from_result(token) {
                pending_result = Some(outcome);
                if !pending.is_empty() {
                    flush_game(&mut pending, pending_result, &mut games, &mut stats);
                    pending_result = None;
                }
                continue;
            }
            if looks_like_san(token) {
                pending.push(token.to_string());
            } else {
                stats.skipped_tokens += 1;
            }
        }
    }

    if !pending.is_empty() {
        flush_game(&mut pending, pending_result, &mut games, &mut stats);
    }

    (games, stats)
}

// ---------------------------------------------------------------------------
// Entraînement
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct RlTrainConfig {
    pub epochs: usize,
    pub learning_rate: f64,
    pub l2: f64,
}

impl Default for RlTrainConfig {
    fn default() -> Self {
        RlTrainConfig {
            epochs: 300,
            learning_rate: 0.005,
            l2: 1e-4,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RlTrainReport {
    pub games: usize,
    pub positions: u64,
    pub epochs: usize,
    pub final_loss: f64,
}

struct Sample {
    x: [f64; RL_FEATURES],
    target: f64,
}

fn dataset(games: &[PgnGame]) -> Vec<Sample> {
    let mut samples = Vec::new();
    for game in games {
        let target = game.outcome.target();
        let mut board = Board::new();
        for mv in &game.moves {
            samples.push(Sample {
                x: features(&board),
                target,
            });
            board.make_move(mv);
        }
    }
    samples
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
    -(target * p.ln() + (1.0 - target) * (1.0 - p).ln())
}

fn shuffle<T>(values: &mut [T], seed: &mut u64) {
    // xorshift64* suffisant pour mélanger les échantillons de façon déterministe.
    for i in (1..values.len()).rev() {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        let j = (*seed as usize) % (i + 1);
        values.swap(i, j);
    }
}

/// Entraîne le modèle de valeur par régression logistique sur le résultat
/// final des parties (retour Monte-Carlo / TD(1)).
pub fn train(games: &[PgnGame], cfg: RlTrainConfig) -> (RlModel, RlTrainReport) {
    let samples = dataset(games);
    let mut model = RlModel::new();
    model.games = games.len() as u32;
    model.positions = samples.len() as u64;

    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut order: Vec<usize> = (0..samples.len()).collect();

    for _ in 0..cfg.epochs {
        shuffle(&mut order, &mut seed);
        for &idx in &order {
            let sample = &samples[idx];
            let value = model.bias
                + model
                    .weights
                    .iter()
                    .zip(sample.x.iter())
                    .map(|(w, f)| w * f)
                    .sum::<f64>();
            let p = sigmoid(value / VALUE_SCALE);
            // dL/dv pour la perte logistique.
            let grad = (p - sample.target) / VALUE_SCALE;
            for (w, f) in model.weights.iter_mut().zip(sample.x.iter()) {
                if *f != 0.0 {
                    *w -= cfg.learning_rate * (grad * *f + cfg.l2 * *w);
                }
            }
            // Le biais n'est volontairement pas entraîné : sur un petit jeu de
            // parties, il apprendrait surtout le déséquilibre du dataset
            // (ici 17 victoires Noires, 0 Blanche) et casserait la neutralité
            // de la position initiale. Les features sont symétriques, donc
            // une position symétrique vaut exactement 0.
        }
    }

    let mut total = 0.0;
    for sample in &samples {
        let value = model.bias
            + model
                .weights
                .iter()
                .zip(sample.x.iter())
                .map(|(w, f)| w * f)
                .sum::<f64>();
        total += binary_cross_entropy(sigmoid(value / VALUE_SCALE), sample.target);
    }
    model.loss = if samples.is_empty() {
        f64::NAN
    } else {
        total / samples.len() as f64
    };

    let report = RlTrainReport {
        games: games.len(),
        positions: samples.len() as u64,
        epochs: cfg.epochs,
        final_loss: model.loss,
    };
    (model, report)
}

/// Lit un PGN, rejoue les parties et entraîne le modèle.
pub fn train_from_pgn(
    path: &str,
    cfg: RlTrainConfig,
) -> Result<(RlModel, PgnStats, RlTrainReport), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("lecture {path}: {e}"))?;
    let (games, stats) = parse_pgn(&text);
    if games.is_empty() {
        return Err(format!(
            "aucune partie exploitable dans {path} (erreurs: {})",
            stats.error_count
        ));
    }
    let (model, report) = train(&games, cfg);
    Ok((model, stats, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::alg_to_square;

    fn mv(from: &str, to: &str) -> Move {
        Move::simple(
            alg_to_square(from).expect("from"),
            alg_to_square(to).expect("to"),
        )
    }

    #[test]
    fn features_are_symmetric_from_white_perspective() {
        let board = Board::new();
        let x = features(&board);
        // 8 pions + 2 cavaliers + 2 fous + 2 tours + 1 dame par camp.
        let white_count: f64 = x.iter().sum();
        assert_eq!(white_count, 0.0, "position initiale symétrique");
        let non_zero = x.iter().filter(|v| **v != 0.0).count();
        assert_eq!(non_zero, 0, "les pièces blanches/noires se compensent");

        // Après 1.e4, les features ne sont plus symétriques.
        let mut after = Board::new();
        let e4 = parse_san(&after, "e4").expect("e4");
        after.make_move(&e4);
        assert!(features(&after).iter().any(|v| *v != 0.0));
    }

    #[test]
    fn san_parses_scholars_mate() {
        let mut board = Board::new();
        for (san, expected) in [
            ("e4", mv("e2", "e4")),
            ("e5", mv("e7", "e5")),
            ("Qh5", mv("d1", "h5")),
            ("Nc6", mv("b8", "c6")),
            ("Bc4", mv("f1", "c4")),
            ("Nf6", mv("g8", "f6")),
        ] {
            let parsed = parse_san(&board, san).unwrap_or_else(|| panic!("SAN {san}"));
            assert_eq!(parsed, expected, "SAN {san}");
            board.make_move(&parsed);
        }
        let mate = parse_san(&board, "Qxf7#").expect("Qxf7#");
        assert_eq!(mate, mv("h5", "f7"));
    }

    #[test]
    fn san_parses_castling_and_promotion() {
        let board =
            Board::from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").expect("fen");
        assert_eq!(parse_san(&board, "O-O"), Some(mv("e1", "g1")));
        assert_eq!(parse_san(&board, "0-0-0"), Some(mv("e1", "c1")));

        let board = Board::from_fen("8/P7/8/8/8/8/7p/4K2k w - - 0 1").expect("fen");
        assert_eq!(
            parse_san(&board, "a8=Q"),
            Some(Move::new(
                alg_to_square("a7").unwrap(),
                alg_to_square("a8").unwrap(),
                Some(PieceType::Queen)
            ))
        );
    }

    #[test]
    fn model_text_roundtrip() {
        let mut model = RlModel::new();
        model.bias = -12.5;
        model.weights[5] = 42.25;
        model.games = 3;
        model.positions = 99;
        model.loss = 0.61;
        let text = model.to_text();
        let back = RlModel::from_text(&text).expect("roundtrip");
        assert_eq!(back.bias, model.bias);
        assert_eq!(back.weights[5], model.weights[5]);
        assert_eq!(back.games, 3);
        assert_eq!(back.positions, 99);
    }
}
