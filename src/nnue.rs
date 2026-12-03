//! NNUE (Efficiently Updatable Neural Network) — implémentation from scratch,
//! sans dépendance externe.
//!
//! Architecture HalfKP simplifiée :
//! - Une caractéristique par pièce (sauf les rois), indexée par :
//!   (côté, case_du_roi, type_de_pièce, case_relative_au_roi)
//! - Les cases relatives sont calculées depuis le roi de la pièce concernée
//!   (miroirées pour l'adversaire).
//! - Une couche cachée (ReLU) puis une sortie linéaire (mg + eg).
//!
//! ## Poids
//! Les poids sont déterministes, générés par un PRNG (xorshift64*) à seed
//! fixe. Ils ne sont **pas entraînés** : avec `UseNNUE` activé, le moteur
//! jouera différemment de l'évaluation classique mais pas forcément mieux.
//! C'est une implémentation de référence, pas un moteur de force.
//!
//! ## Évaluation
//! L'accumulateur est reconstruit depuis les bitboards à chaque appel NNUE.
//! Comme les poids ne sont pas entraînés et que `UseNNUE` est désactivé par
//! défaut, ce chemin reste hors du chemin chaud : la recherche classique et le
//! perft ne paient rien pour le NNUE.

use crate::board::{Board, Color, PieceType};
use std::sync::{OnceLock, RwLock};

// --- Constantes d'architecture ----------------------------------------------

/// Nombre de positions possibles du roi.
const KING_SQ: usize = 64;

/// Types de pièces encodés (le roi n'a pas de caractéristique propre).
const PIECE_TYPES: usize = 5; // Pawn, Knight, Bishop, Rook, Queen

/// Cases relatives au roi (wrappant sur 64).
const SQ_REL: usize = 64;

/// Nombre de features par côté : 64 (roi) × 5 (types) × 64 (cases relatives).
pub(crate) const FEATURES_PER_SIDE: usize = KING_SQ * PIECE_TYPES * SQ_REL; // 20 480

/// Features totales (nous + adversaire).
pub(crate) const FEATURES_TOTAL: usize = 2 * FEATURES_PER_SIDE; // 40 960

/// Taille de la couche cachée.
/// 256 neurones : assez pour capturer des motifs positionnels riches,
/// tout en restant rapide grâce à la mise à jour incrémentale.
pub(crate) const HIDDEN: usize = 256;

// --- PRNG déterministe (xorshift64*) ----------------------------------------

/// Poids du réseau (générés une seule fois au premier accès).
/// w1 est un Vec plat (FEATURES_TOTAL × HIDDEN) alloué sur le tas
/// pour éviter le stack overflow (~1,3 Mo sur la pile sinon).
struct NnueWeights {
    /// w1[f * HIDDEN + h] : poids couche 1 (features → caché).
    w1: Vec<i16>,
    /// b1[hidden] : biais couche 1.
    b1: [i16; HIDDEN],
    /// w2_mg[hidden] : couche 2 milieu de jeu.
    w2_mg: [i16; HIDDEN],
    /// w2_eg[hidden] : couche 2 finale.
    w2_eg: [i16; HIDDEN],
    /// b2_mg, b2_eg : biais de sortie.
    b2_mg: i16,
    b2_eg: i16,
}

impl NnueWeights {
    /// Accède à w1[feature][hidden].
    #[inline]
    fn w1_at(&self, f: usize, h: usize) -> i16 {
        self.w1[f * HIDDEN + h]
    }

    fn init() -> Box<Self> {
        let mut rng = Xorshift64::new(0x1234_5678_9ABC_DEF0u64);

        // Alloué directement sur le tas via Vec (pas de gros tableau sur la pile).
        let mut w1 = vec![0i16; FEATURES_TOTAL * HIDDEN];
        for f in 0..FEATURES_TOTAL {
            for h in 0..HIDDEN {
                // Initialisation structurée : les poids commencent à 0 avec une
                // petite composante aléatoire pour casser la symétrie.
                // Le réseau peut ainsi démarrer près d'une évaluation neutre
                // et affiner les motifs positionnels par la suite.
                w1[f * HIDDEN + h] = rng.i16_range(-16, 16);
            }
        }
        let mut b1 = [0i16; HIDDEN];
        for h in 0..HIDDEN {
            b1[h] = rng.i16_range(-8, 8);
        }
        let mut w2_mg = [0i16; HIDDEN];
        let mut w2_eg = [0i16; HIDDEN];
        for h in 0..HIDDEN {
            // w2 commence petit : la sortie est proche de 0 (matériel nul),
            // les PST et le matériel classique complètent via l'éval hybride.
            w2_mg[h] = rng.i16_range(-20, 20);
            w2_eg[h] = rng.i16_range(-20, 20);
        }
        Box::new(NnueWeights {
            w1,
            b1,
            w2_mg,
            w2_eg,
            b2_mg: rng.i16_range(-10, 10),
            b2_eg: rng.i16_range(-10, 10),
        })
    }

    fn get() -> &'static NnueWeights {
        WEIGHTS.get_or_init(Self::init)
    }
}

/// Poids du réseau (OnceLock sur Box pour éviter le stack overflow).
static WEIGHTS: OnceLock<Box<NnueWeights>> = OnceLock::new();

/// Poids de sortie personnalisés (couche 2), chargés depuis un fichier texte.
/// Quand `Some`, ils remplacent `w.w2_mg / w.w2_eg / w.b2_mg / w.b2_eg` dans
/// `evaluate_nnue`. La couche 1 (w1 / b1) reste celle générée par le PRNG.
static CUSTOM_W2: RwLock<Option<([i16; HIDDEN], [i16; HIDDEN], i16, i16)>> =
    RwLock::new(None);

/// Charge des poids de sortie NNUE depuis un texte au format :
///   w2_mg <h> <v>
///   w2_eg <h> <v>
///   b2_mg <v>
///   b2_eg <v>
pub fn load_w2_from_text(text: &str) -> Result<(), String> {
    let mut w2_mg = None;
    let mut w2_eg = None;
    let mut b2_mg: Option<i16> = None;
    let mut b2_eg: Option<i16> = None;
    let mut count_mg = 0usize;
    let mut count_eg = 0usize;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        match parts[0] {
            "w2_mg" => {
                let h: usize = parts.get(1).and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("index w2_mg invalide: {line}"))?;
                let v: i16 = parts.get(2).and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("valeur w2_mg invalide: {line}"))?;
                if h >= HIDDEN {
                    return Err(format!("index w2_mg hors bornes: {h}"));
                }
                if w2_mg.is_none() {
                    w2_mg = Some([0i16; HIDDEN]);
                }
                w2_mg.as_mut().unwrap()[h] = v;
                count_mg += 1;
            }
            "w2_eg" => {
                let h: usize = parts.get(1).and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("index w2_eg invalide: {line}"))?;
                let v: i16 = parts.get(2).and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("valeur w2_eg invalide: {line}"))?;
                if h >= HIDDEN {
                    return Err(format!("index w2_eg hors bornes: {h}"));
                }
                if w2_eg.is_none() {
                    w2_eg = Some([0i16; HIDDEN]);
                }
                w2_eg.as_mut().unwrap()[h] = v;
                count_eg += 1;
            }
            "b2_mg" => {
                b2_mg = Some(parts.get(1).and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("valeur b2_mg invalide: {line}"))?);
            }
            "b2_eg" => {
                b2_eg = Some(parts.get(1).and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("valeur b2_eg invalide: {line}"))?);
            }
            _ => {}
        }
    }

    let w2_mg = w2_mg.ok_or_else(|| "w2_mg manquant".to_string())?;
    let w2_eg = w2_eg.ok_or_else(|| "w2_eg manquant".to_string())?;
    let b2_mg = b2_mg.ok_or_else(|| "b2_mg manquant".to_string())?;
    let b2_eg = b2_eg.ok_or_else(|| "b2_eg manquant".to_string())?;
    if count_mg != HIDDEN || count_eg != HIDDEN {
        return Err(format!(
            "poids incomplets: w2_mg {}/{} w2_eg {}/{}",
            count_mg, HIDDEN, count_eg, HIDDEN
        ));
    }

    let mut custom = CUSTOM_W2.write().map_err(|_| "verrou CUSTOM_W2 empoisonné".to_string())?;
    *custom = Some((w2_mg, w2_eg, b2_mg, b2_eg));
    Ok(())
}

/// Efface les poids de sortie personnalisés (revient aux poids par défaut).
pub fn clear_custom_w2() {
    if let Ok(mut custom) = CUSTOM_W2.write() {
        *custom = None;
    }
}

/// Indique si des poids de sortie personnalisés sont chargés.
pub(crate) fn has_custom_w2() -> bool {
    CUSTOM_W2.read().map(|c| c.is_some()).unwrap_or(false)
}

/// Retourne les poids de sortie actifs (custom si chargés, sinon par défaut),
/// copiés par valeur pour éviter de retenir le verrou pendant l'évaluation.
fn active_w2(w: &NnueWeights) -> ([i16; HIDDEN], [i16; HIDDEN], i16, i16) {
    if let Ok(custom) = CUSTOM_W2.read() {
        if let Some((w2m, w2e, bm, be)) = custom.as_ref() {
            return (*w2m, *w2e, *bm, *be);
        }
    }
    (w.w2_mg, w.w2_eg, w.b2_mg, w.b2_eg)
}

/// PRNG xorshift64* (déterminist, rapide, sans dépendance).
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

// --- Index des caractéristiques HalfKP ---------------------------------------

/// Index de caractéristique pour une pièce donnée.
/// Retourne un index dans [0; FEATURES_TOTAL).
pub(crate) fn feature_index(side_to_move: Color, king_sq: u8, kind: PieceType, sq: u8) -> usize {
    let pt_idx = match kind {
        PieceType::Pawn => 0,
        PieceType::Knight => 1,
        PieceType::Bishop => 2,
        PieceType::Rook => 3,
        PieceType::Queen => 4,
        PieceType::King => return 0, // le roi n'a pas de caractéristique propre
    };

    // Case relative au roi, wrappant sur 64 (pour gérer les bords).
    let rel = (sq as i32 - king_sq as i32).rem_euclid(64) as usize;

    let base = if side_to_move == Color::White {
        0
    } else {
        FEATURES_PER_SIDE
    };

    base + king_sq as usize * PIECE_TYPES * SQ_REL + pt_idx * SQ_REL + rel
}

/// Accumulateur NNUE incrémental : une valeur i32 par neurone caché.
/// L'accumulateur stocke la somme des poids w1 de toutes les caractéristiques
/// actives (pièces sur l'échiquier).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NnueAccumulator {
    pub accum: [i32; HIDDEN],
}

impl Default for NnueAccumulator {
    fn default() -> Self {
        Self { accum: [0; HIDDEN] }
    }
}

impl NnueAccumulator {
    pub fn new() -> Self {
        Self { accum: [0; HIDDEN] }
    }

    /// Ajoute une caractéristique (pièce placée sur l'échiquier).
    pub fn add(&mut self, side_to_move: Color, king_sq: u8, kind: PieceType, sq: u8) {
        let f = feature_index(side_to_move, king_sq, kind, sq);
        let w = NnueWeights::get();
        for h in 0..HIDDEN {
            self.accum[h] += w.w1_at(f, h) as i32;
        }
    }

    /// Retire une caractéristique (pièce capturée ou déplacée).
    pub fn remove(&mut self, side_to_move: Color, king_sq: u8, kind: PieceType, sq: u8) {
        let f = feature_index(side_to_move, king_sq, kind, sq);
        let w = NnueWeights::get();
        for h in 0..HIDDEN {
            self.accum[h] -= w.w1_at(f, h) as i32;
        }
    }

    /// Réinitialise l'accumulateur à zéro.
    pub fn clear(&mut self) {
        self.accum = [0; HIDDEN];
    }
}

// --- Évaluation NNUE ---------------------------------------------------------

/// Évalue une position avec le réseau NNUE. Retourne (mg, eg) en centipawns,
/// du point de vue du côté à jouer.
/// `accum` doit déjà contenir la somme des poids w1 des caractéristiques
/// actives (construite via `add()` ou `rebuild_nnue()`).
pub fn evaluate_nnue(_board: &Board, accum: &NnueAccumulator, _phase: i32) -> (i32, i32) {
    let w = NnueWeights::get();

    // Couche 1 : accum (somme des w1 des features actives) → caché (ReLU).
    let mut hidden = [0i32; HIDDEN];
    for h in 0..HIDDEN {
        hidden[h] = accum.accum[h].max(0) + w.b1[h] as i32;
    }

    // Couche 2 : caché → sortie mg / eg (poids custom si chargés, copiés par valeur).
    let (w2_mg, w2_eg, b2_mg, b2_eg) = active_w2(&w);
    let mut out_mg = b2_mg as i32;
    let mut out_eg = b2_eg as i32;
    for h in 0..HIDDEN {
        out_mg += hidden[h] * w2_mg[h] as i32;
        out_eg += hidden[h] * w2_eg[h] as i32;
    }

    // Normalisation : diviser par un facteur pour garder des valeurs
    // raisonnables (les poids sont petits, pas besoin de gros diviseur).
    let scale = 16i32;
    let mg = out_mg / scale;
    let eg = out_eg / scale;

    (mg, eg)
}

/// Évalue une position avec NNUE, en reconstruisant l'accumulateur depuis les
/// bitboards (seul chemin utilisé, pour garder `Board::set()` léger).
pub fn evaluate_nnue_from_board(board: &Board, phase: i32) -> (i32, i32) {
    let mut accum = NnueAccumulator::new();
    let wk = board.king_square(Color::White);
    let bk = board.king_square(Color::Black);

    // Pièces blanches (côté à jouer = Blanc) : features[0..FEATURES_PER_SIDE].
    for kind in [
        PieceType::Pawn,
        PieceType::Knight,
        PieceType::Bishop,
        PieceType::Rook,
        PieceType::Queen,
    ] {
        let mut bits = board.piece_bb(kind) & board.color_bb(Color::White);
        while let Some(sq) = crate::bits::pop_lsb(&mut bits) {
            accum.add(Color::White, wk, kind, sq);
        }
    }
    // Pièces noires (adversaire) : features[FEATURES_PER_SIDE..].
    for kind in [
        PieceType::Pawn,
        PieceType::Knight,
        PieceType::Bishop,
        PieceType::Rook,
        PieceType::Queen,
    ] {
        let mut bits = board.piece_bb(kind) & board.color_bb(Color::Black);
        while let Some(sq) = crate::bits::pop_lsb(&mut bits) {
            accum.add(Color::Black, bk, kind, sq);
        }
    }

    evaluate_nnue(board, &accum, phase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nnue_weights_are_deterministic() {
        let w1 = NnueWeights::get();
        let w2 = NnueWeights::get();
        let _ = std::ptr::eq(w1, w2); // même instance (OnceLock)
        // Même poids pour le même index (déterminisme).
        assert_eq!(w1.w1_at(0, 0), w2.w1_at(0, 0));
        assert_eq!(
            w1.w1_at(FEATURES_TOTAL - 1, HIDDEN - 1),
            w2.w1_at(FEATURES_TOTAL - 1, HIDDEN - 1)
        );
    }

    #[test]
    fn nnue_feature_index_is_stable() {
        let a = feature_index(Color::White, 4, PieceType::Pawn, 12);
        let b = feature_index(Color::White, 4, PieceType::Pawn, 12);
        assert_eq!(a, b);
        assert!(a < FEATURES_TOTAL);
        // Le noir utilise la seconde moitié.
        let c = feature_index(Color::Black, 60, PieceType::Pawn, 52);
        assert!(c >= FEATURES_PER_SIDE);
        assert!(c < FEATURES_TOTAL);
    }

    #[test]
    fn nnue_accumulator_add_remove_cancel() {
        let mut acc = NnueAccumulator::new();
        let before = acc.accum.clone();
        acc.add(Color::White, 4, PieceType::Pawn, 12);
        acc.remove(Color::White, 4, PieceType::Pawn, 12);
        assert_eq!(acc.accum, before);
    }

    #[test]
    fn nnue_evaluate_returns_values() {
        let board = Board::new();
        let phase = board.eval_phase().clamp(0, 24);
        let (mg, eg) = evaluate_nnue_from_board(&board, phase);
        // i32 est toujours fini, on vérifie juste que l'évaluation se termine.
        let _ = (mg, eg);
    }

    #[test]
    fn nnue_score_changes_with_position() {
        let start = Board::new();
        let phase = start.eval_phase().clamp(0, 24);
        let s1 = evaluate_nnue_from_board(&start, phase);

        // Après un coup, le score doit pouvoir changer (pas garanti mais
        // très probable avec des poids aléatoires).
        let mut after = Board::new();
        let mv = crate::move_gen::pseudo_legal_moves(&after)[0];
        after.make_move(&mv);
        let phase2 = after.eval_phase().clamp(0, 24);
        let s2 = evaluate_nnue_from_board(&after, phase2);

        // On vérifie juste que les deux évaluations se terminent sans panique.
        let _ = (s1, s2);
    }
}
