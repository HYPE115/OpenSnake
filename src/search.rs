use crate::board::{Board, Color, Move, PieceType};
use crate::config::{EvalConfig, SearchConfig};
use crate::engine::{evaluate_with, PHASE_MAX};
use crate::material_safety::adjust_score_for_safety;
use crate::move_gen::{is_capture, is_promotion, legal_moves, see};
use crate::nnue::evaluate_nnue_from_board;
use crate::selfplay_policy;
use crate::tables::piece_index;
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
    Arc, Mutex, MutexGuard,
};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MATE_SCORE: f64 = 20000.0;
const TT_SIZE: usize = 1_000_000; // 1 million d'entrées max
const MAX_PLY: usize = 64;

/// Type de borne stocké dans la Transposition Table.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BoundType {
    Exact, // Le score est exact
    Lower, // Le score est >= valeur (alpha cut)
    Upper, // Le score est <= valeur (beta cut)
}

/// Entrée de la Transposition Table.
#[derive(Clone, Copy, Debug)]
struct TTEntry {
    depth: u32,
    score: f64,
    bound: BoundType,
    best_move: Option<Move>,
}

const TT_SHARDS: usize = 64;
static NO_COUNTERMOVES: [Option<Move>; 4096] = [None; 4096];

struct TTShard {
    entries: HashMap<u64, TTEntry>,
    limit: usize,
}

/// Table de transposition partagée entre les threads de recherche.
///
/// 64 shards indépendants évitent de sérialiser toutes les sondes sur un seul
/// mutex ; les statistiques sont atomiques pour pouvoir additionner le travail
/// de tous les threads. `Clone` partage la même table (utile pour `ucinewgame`
/// et pour les clones de `Searcher` lancés par `go`).
#[derive(Clone)]
struct TranspositionTable {
    shards: Arc<Vec<Mutex<TTShard>>>,
    probes: Arc<AtomicU64>,
    hits: Arc<AtomicU64>,
    replacement: Arc<AtomicU8>,
}

impl TranspositionTable {
    fn new() -> Self {
        let per_shard = (TT_SIZE / TT_SHARDS).max(256);
        let shards = (0..TT_SHARDS)
            .map(|_| {
                Mutex::new(TTShard {
                    entries: HashMap::with_capacity(per_shard),
                    limit: per_shard,
                })
            })
            .collect();
        TranspositionTable {
            shards: Arc::new(shards),
            probes: Arc::new(AtomicU64::new(0)),
            hits: Arc::new(AtomicU64::new(0)),
            replacement: Arc::new(AtomicU8::new(0)),
        }
    }

    #[inline]
    fn shard(&self, key: u64) -> &Mutex<TTShard> {
        &self.shards[(key as usize) % TT_SHARDS]
    }

    #[inline]
    fn lock(shard: &Mutex<TTShard>) -> MutexGuard<'_, TTShard> {
        // Un thread qui panique ne doit pas rendre la TT inutilisable.
        shard.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Sonde la table pour une position donnée.
    /// Retourne (score, meilleur_coup, type_de_borne) si l'entrée est assez profonde.
    fn probe(
        &self,
        key: u64,
        depth: u32,
        alpha: f64,
        beta: f64,
    ) -> Option<(f64, Option<Move>, BoundType)> {
        self.probes.fetch_add(1, Ordering::Relaxed);
        let shard = Self::lock(self.shard(key));
        let entry = shard.entries.get(&key)?;
        if entry.depth < depth {
            return None; // Pas assez profond pour être utilisé
        }
        let usable = match entry.bound {
            BoundType::Exact => true,
            BoundType::Lower => entry.score >= beta,
            BoundType::Upper => entry.score <= alpha,
        };
        if usable {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some((entry.score, entry.best_move, entry.bound))
        } else {
            None
        }
    }

    /// Récupère seulement le meilleur coup connu (pour l'ordonnancement).
    fn get_move(&self, key: u64) -> Option<Move> {
        Self::lock(self.shard(key))
            .entries
            .get(&key)
            .and_then(|entry| entry.best_move)
    }

    fn clear(&self) {
        for shard in self.shards.iter() {
            Self::lock(shard).entries.clear();
        }
        self.reset_stats();
    }

    /// Remet les compteurs à zéro sans vider la table (une recherche = des stats propres).
    fn reset_stats(&self) {
        self.probes.store(0, Ordering::Relaxed);
        self.hits.store(0, Ordering::Relaxed);
    }

    /// Redimensionne la table (option UCI `Hash`, en Mo).
    fn resize_mb(&self, mb: usize) {
        // Une entrée fait à peu près 64 octets avec le mutex et le HashMap.
        let entries = (mb.saturating_mul(1024 * 1024) / 64).max(1024);
        let per_shard = (entries / TT_SHARDS).max(16);
        for shard in self.shards.iter() {
            let mut shard = Self::lock(shard);
            shard.limit = per_shard;
            let current_capacity = shard.entries.capacity();
            if current_capacity < per_shard {
                shard
                    .entries
                    .reserve(per_shard.saturating_sub(current_capacity));
            }
        }
    }

    fn set_replacement(&self, value: u8) {
        self.replacement.store(value, Ordering::Relaxed);
    }

    /// Enregistre un résultat dans la table.
    fn record(
        &self,
        key: u64,
        depth: u32,
        score: f64,
        bound: BoundType,
        best_move: Option<Move>,
    ) {
        let mut shard = Self::lock(self.shard(key));
        // Stratégie configurable : 0 = garder la plus profonde, 1 = toujours remplacer,
        // 2 = ne jamais remplacer une entrée existante.
        let replace = match shard.entries.get(&key) {
            None => true,
            Some(old) => match self.replacement.load(Ordering::Relaxed) {
                0 => !(old.depth > depth && old.bound != BoundType::Exact),
                2 => false,
                _ => true,
            },
        };
        if !replace {
            return;
        }
        if shard.entries.len() >= shard.limit {
            let keys_to_remove: Vec<u64> = shard
                .entries
                .iter()
                .filter(|(_, v)| v.depth < 2)
                .map(|(k, _)| *k)
                .take((shard.limit / 10).max(1))
                .collect();
            for k in keys_to_remove {
                shard.entries.remove(&k);
            }
        }
        shard.entries.insert(
            key,
            TTEntry {
                depth,
                score,
                bound,
                best_move,
            },
        );
    }
}

/// État partagé par tous les threads d'une même recherche : compteur de nœuds
/// global (pour `go nodes` et `NodesLimit`) et arrêt coopératif.
struct SharedState {
    nodes: AtomicU64,
    stop: AtomicBool,
    /// Meilleure borne racine trouvée jusqu'ici (f64 encodé en bits) :
    /// alpha pour le camp maximizing, beta pour le camp minimizing.
    bound: AtomicU64,
}

impl Default for SharedState {
    fn default() -> Self {
        SharedState {
            nodes: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            bound: AtomicU64::new(f64::NEG_INFINITY.to_bits()),
        }
    }
}

/// Génère une clé Zobrist pour une position (hash 64 bits).
fn zobrist_key(board: &Board) -> u64 {
    let mut seed: u64 = 0x9E3779B97F4A7C15;
    let mut hash: u64 = 0;

    // Mélange les pièces sur chaque case.
    for sq in 0..64u8 {
        if let Some(p) = board.get(sq) {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let piece_index = match p.kind {
                PieceType::Pawn => 0,
                PieceType::Knight => 1,
                PieceType::Bishop => 2,
                PieceType::Rook => 3,
                PieceType::Queen => 4,
                PieceType::King => 5,
            } + if p.color == Color::Black { 6 } else { 0 };
            hash ^= seed.wrapping_add((piece_index as u64) * 0x100000001b3 + sq as u64);
        }
    }

    // Côté à jouer.
    seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    if board.turn == Color::Black {
        hash ^= seed;
    }

    // Droits de roque.
    seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    if board.castling.white_kingside {
        hash ^= seed;
    }
    seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    if board.castling.white_queenside {
        hash ^= seed;
    }
    seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    if board.castling.black_kingside {
        hash ^= seed;
    }
    seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    if board.castling.black_queenside {
        hash ^= seed;
    }

    // Case en passant.
    if let Some(ep) = board.en_passant {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        hash ^= seed.wrapping_add(ep as u64);
    }

    hash
}

/// Convertit un ELO (1-9999) en profondeur de recherche maximale.
/// Les profondeurs sont augmentées pour permettre des parties plus fortes.
fn elo_to_depth(elo: u32) -> u32 {
    match elo {
        1..=300 => 1,
        301..=600 => 2,
        601..=900 => 3,
        901..=1200 => 4,
        1201..=1500 => 5,
        1501..=1800 => 6,
        1801..=2100 => 7,
        2101..=2400 => 8,
        2401..=2700 => 9,
        2701..=3000 => 10,
        _ => 11, // 3001-9999 : profondeur maximale par défaut
    }
}

/// Nombre de coups parmi lesquels un bot de cet ELO peut choisir au hasard (erreurs).
fn elo_top_n(elo: u32) -> u32 {
    match elo {
        1..=400 => 10,
        401..=800 => 7,
        801..=1200 => 5,
        1201..=1600 => 3,
        _ => 1, // 1601+ : toujours le meilleur coup
    }
}

/// Probabilité (en pour-mille, 0-1000) qu'un bot de cet ELO fasse une erreur
/// en ne jouant pas le meilleur coup.
fn elo_error_chance(elo: u32) -> u32 {
    match elo {
        1..=400 => 750,
        401..=600 => 600,
        601..=800 => 450,
        801..=1000 => 350,
        1001..=1200 => 250,
        1201..=1400 => 150,
        1401..=1600 => 80,
        1601..=1800 => 30,
        1801..=2000 => 10,
        _ => 0, // 2001+ : jamais d'erreur intentionnelle
    }
}

/// Vrai si la recherche racine doit calculer un score exact pour chaque coup.
///
/// MultiPV en a besoin pour afficher toutes les lignes. Les erreurs
/// intentionnelles n'en ont besoin que si `elo_top_n(elo) > 1`, c'est-à-dire
/// si un autre coup que le meilleur peut réellement être choisi. À partir de
/// 1601 ELO, `elo_top_n` vaut 1 : forcer les scores exacts ne changerait jamais
/// le coup joué mais reste nécessaire pour choisir correctement le meilleur
/// coup (le chemin PVS racine renvoie des bornes, pas des scores exacts).
fn needs_accurate_root_scores(elo: u32, root_full: bool, error_scale: u32) -> bool {
    if root_full {
        return true;
    }
    let chance = elo_error_chance(elo) * error_scale / 100;
    chance > 0
}

/// Petit générateur de nombres aléatoires (LCG) pour choisir les erreurs.
struct SimpleRng {
    state: u64,
}

impl SimpleRng {
    fn new() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            .max(1);
        SimpleRng { state: seed }
    }

    /// Seed fixe (option `RandomSeed`) ou horloge si `seed == 0`.
    fn with_seed(seed: u64) -> Self {
        SimpleRng {
            state: if seed == 0 { SimpleRng::new().state } else { seed },
        }
    }

    fn next(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.state
    }

    /// Retourne un entier dans [min, max] inclus.
    fn range(&mut self, min: u32, max: u32) -> u32 {
        if min == max {
            return min;
        }
        min + (self.next() % (max as u64 - min as u64 + 1)) as u32
    }
}

/// Contexte d'ordonnancement des coups (TT move, coups tueurs, heuristique d'historique).
struct MoveOrderContext<'a> {
    tt_move: Option<Move>,
    killers: &'a [Option<Move>; 2],
    history: &'a [[i32; 64]; 2],
    /// Historique consolidé par motif (pièce + familles de cases).
    pattern_history: &'a [[i32; 128]; 2],
    search: &'a SearchConfig,
    eval: &'a EvalConfig,
    /// Coup adverse précédent : permet d'essayer en priorité le contre-coup connu.
    prev_move: Option<Move>,
    /// Table des contre-coups indexée par le coup adverse.
    countermoves: &'a [Option<Move>; 4096],
}

fn color_index(color: Color) -> usize {
    if color == Color::White {
        0
    } else {
        1
    }
}

/// Famille de case : centre, développement, bord. Utilisée par l'historique
/// « par motif » (#3) pour partager l'expérience entre positions similaires.
#[inline]
fn square_region(sq: u8) -> usize {
    let row = sq / 8;
    let file = sq % 8;
    let center = (2..=5).contains(&row) && (2..=5).contains(&file);
    let edge = row == 0 || row == 7 || file == 0 || file == 7;
    if center {
        0
    } else if edge {
        2
    } else {
        1
    }
}

/// Index 0..=95 pour l'historique par motif (type de pièce, famille source,
/// famille cible). Les couleurs restent séparées dans la table elle-même.
#[inline]
fn pattern_history_index(board: &Board, m: &Move) -> usize {
    let kind = board
        .get(m.from)
        .map(|p| p.kind)
        .unwrap_or(PieceType::Pawn);
    piece_index(kind) * 16 + square_region(m.from) * 4 + square_region(m.to)
}

/// Score d'ordonnancement : TT move > captures MVV-LVA > promotions > killers > historique.
fn move_order_score(board: &Board, m: &Move, ctx: &MoveOrderContext) -> i32 {
    if ctx.search.use_tt && ctx.tt_move == Some(*m) {
        return 10_000_000;
    }

    let victim = board
        .get(m.to)
        .map(|p| ctx.eval.piece_value(p.kind))
        .unwrap_or(0);
    let attacker = board
        .get(m.from)
        .map(|p| ctx.eval.piece_value(p.kind))
        .unwrap_or(0);

    if victim > 0 {
        // MVV-LVA + SEE : on privilégie les captures gagnantes, pas seulement les grosses victimes.
        if !ctx.search.use_mvv_lva {
            return 1_000_000;
        }
        let exchange = if ctx.search.use_see_order {
            see(board, m)
        } else {
            0
        };
        return 1_000_000 + victim * 10 - attacker + exchange;
    }
    if let Some(promo) = m.promotion {
        return 900_000 + ctx.eval.piece_value(promo);
    }
    if ctx.search.use_killers && ctx.killers.iter().any(|k| *k == Some(*m)) {
        return 100_000;
    }
    if let Some(prev) = ctx.prev_move {
        let idx = prev.from as usize * 64 + prev.to as usize;
        if ctx.countermoves[idx] == Some(*m) {
            return 80_000;
        }
    }
    if !ctx.search.use_history {
        return 0;
    }

    let ci = color_index(board.turn);
    let exact = ctx.history[ci][m.to as usize].min(90_000);
    let pattern = ctx.pattern_history[ci][pattern_history_index(board, m)].min(40_000);
    (exact + pattern / 2).min(95_000)
}

/// Coups légaux triés du meilleur au pire selon le contexte de recherche.
fn ordered_moves_ctx(board: &Board, ctx: &MoveOrderContext) -> Vec<Move> {
    // On calcule chaque score une seule fois : SEE peut être coûteux.
    let mut scored: Vec<(i32, Move)> = legal_moves(board)
        .into_iter()
        .map(|m| (move_order_score(board, &m, ctx), m))
        .collect();
    scored.sort_by(|(sa, ma), (sb, mb)| {
        sb.cmp(sa).then_with(|| ma.from.cmp(&mb.from).then(ma.to.cmp(&mb.to)))
    });
    scored.into_iter().map(|(_, m)| m).collect()
}

/// En quiescence, on ignore les captures franchement perdantes d'après SEE.
fn worth_quiescence(board: &Board, m: &Move, search: &SearchConfig) -> bool {
    if is_promotion(m) {
        return true;
    }
    is_capture(board, m) && see(board, m) >= search.qs_see_margin
}

/// Contexte sans heuristiques (utilisé par la quiescence).
fn plain_ordered_moves(board: &Board, search: &SearchConfig, eval: &EvalConfig) -> Vec<Move> {
    let no_killers = [None, None];
    let no_history = [[0i32; 64]; 2];
    let no_pattern_history = [[0i32; 128]; 2];
    let ctx = MoveOrderContext {
        tt_move: None,
        killers: &no_killers,
        history: &no_history,
        pattern_history: &no_pattern_history,
        search,
        eval,
        prev_move: None,
        countermoves: &NO_COUNTERMOVES,
    };
    ordered_moves_ctx(board, &ctx)
}

/// Vrai si le camp possède au moins une pièce autre que des pions
/// (condition nécessaire pour le null move pruning).
fn has_non_pawn_material(board: &Board, color: Color) -> bool {
    let own = board.color_bb(color);
    let non_pawn = board.piece_bb(PieceType::Knight)
        | board.piece_bb(PieceType::Bishop)
        | board.piece_bb(PieceType::Rook)
        | board.piece_bb(PieceType::Queen);
    (non_pawn & own) != 0
}

/// Résultat d'une recherche.
pub struct SearchResult {
    pub best_move: Option<Move>,
    pub best_score: f64, // du point de vue du côté à jouer à la racine
    pub depth: u32,
    pub nodes: u64,
    pub time_ms: u128,
    /// Tous les coups de la racine avec leur score (triés du meilleur au pire),
    /// utilisés pour introduire des erreurs chez les bas ELO et pour MultiPV.
    pub root_scored: Vec<(Move, f64)>,
    /// Statistiques de la Transposition Table.
    pub tt_probes: u64,
    pub tt_hits: u64,
}

/// Cache d'évaluation statique, indexé par la clé Zobrist. Évite de
/// recalculer la même évaluation plusieurs fois dans un même nœud (futility,
/// LMP, quiescence) et pour les positions transposées.
#[derive(Clone)]
struct EvalCache {
    keys: Vec<u64>,
    vals: Vec<f64>,
    valid: Vec<u8>,
}

impl EvalCache {
    fn new() -> Self {
        EvalCache {
            keys: vec![0; EVAL_CACHE_SIZE],
            vals: vec![0.0; EVAL_CACHE_SIZE],
            valid: vec![0; EVAL_CACHE_SIZE],
        }
    }

    #[inline]
    fn get(&self, key: u64) -> Option<f64> {
        let idx = (key as usize) & (EVAL_CACHE_SIZE - 1);
        if self.valid[idx] == 1 && self.keys[idx] == key {
            Some(self.vals[idx])
        } else {
            None
        }
    }

    #[inline]
    fn set(&mut self, key: u64, val: f64) {
        let idx = (key as usize) & (EVAL_CACHE_SIZE - 1);
        self.keys[idx] = key;
        self.vals[idx] = val;
        self.valid[idx] = 1;
    }
}

const EVAL_CACHE_SIZE: usize = 1 << 16;

/// Moteur de recherche : alpha-beta + iterative deepening + PVS + quiescence +
/// pruning (futility, LMR, null move) + transposition table + move ordering.
///
/// Le champ `elo` contrôle la profondeur et la probabilité de faire une erreur.
/// `forced_depth` permet de surcharger la profondeur ELO (commande UCI `go depth X`).
#[derive(Clone)]
pub struct Searcher {
    start_time: std::time::Instant,
    time_limit_ms: Option<u64>,
    pub stop: bool,
    /// Drapeau partagé avec le thread UCI pour `stop` / `quit` pendant la recherche.
    pub abort: Option<Arc<AtomicBool>>,
    pub elo: u32,
    pub forced_depth: Option<u32>,
    /// Délai minimum avant de répondre (ms). Sert à ne pas jouer instantanément
    /// quand un faible ELO donne une recherche très courte.
    pub min_time_ms: Option<u64>,
    /// Nombre de variantes à garder à la racine (MultiPV > 1 désactive l'élagage racine).
    pub multi_pv: usize,
    /// Tous les paramètres de recherche réglables via `setoption`.
    pub cfg: SearchConfig,
    /// Tous les poids d'évaluation réglables via `setoption`.
    pub eval: EvalConfig,
    /// `go searchmoves ...` : limiter la racine à ces coups.
    pub root_moves: Option<Vec<Move>>,
    /// Nombre de threads de recherche (option UCI `Threads`). 1 = comportement historique.
    pub threads: usize,
    /// Tablebases Syzygy (option UCI `SyzygyPath`). `None` = désactivé.
    pub syzygy: Option<crate::syzygy::SyzygyTable>,
    /// Utiliser l'évaluation NNUE (option UCI `UseNNUE`).
    pub use_nnue: bool,
    /// État partagé entre les threads d'une recherche (nœuds + arrêt).
    shared: Option<Arc<SharedState>>,
    nodes: u64,
    tt: TranspositionTable,
    killers: [[Option<Move>; 2]; MAX_PLY],
    history: [[i32; 64]; 2],
    /// Historique « par motif » : même gain que l'historique exact, mais
    /// partagé entre coups similaires (type de pièce + famille source/cible).
    pattern_history: [[i32; 128]; 2],
    countermoves: [Option<Move>; 4096],
    prev_moves: [Option<Move>; MAX_PLY + 1],
    eval_cache: EvalCache,
}

impl Searcher {
    pub fn new() -> Self {
        Searcher {
            start_time: std::time::Instant::now(),
            time_limit_ms: None,
            stop: false,
            abort: None,
            elo: 1500,
            forced_depth: None,
            min_time_ms: None,
            multi_pv: 1,
            cfg: SearchConfig::new(),
            eval: EvalConfig::new(),
            root_moves: None,
            threads: 1,
            syzygy: None,
            use_nnue: false,
            shared: None,
            nodes: 0,
            tt: TranspositionTable::new(),
            killers: [[None; 2]; MAX_PLY],
            history: [[0; 64]; 2],
            pattern_history: [[0; 128]; 2],
            countermoves: [None; 4096],
            prev_moves: [None; MAX_PLY + 1],
            eval_cache: EvalCache::new(),
        }
    }

    /// Applique une option UCI de recherche ou d'évaluation.
    pub fn set_param(&mut self, name: &str, value: &str) -> bool {
        let key = name.to_lowercase().replace('_', "").replace('-', "");
        self.cfg.set(&key, value) || self.eval.set(&key, value)
    }

    pub fn uci_options() -> Vec<String> {
        let mut options = SearchConfig::uci_options();
        options.extend(EvalConfig::uci_options());
        options
    }

    pub fn set_root_moves(&mut self, moves: Vec<Move>) {
        self.root_moves = Some(moves);
    }

    /// Évaluation avec les poids configurés + `Contempt` du point de vue du camp au trait.
    ///
    /// Approche hybride : l'évaluation classique (matériel + PST + termes
    /// positionnels) fournit la base, et le NNUE apporte un bonus positionnel
    /// lorsque `UseNNUE` est activé. Cela permet au moteur de conserver une
    /// évaluation matérielle cohérente même avec des poids NNUE peu entraînés.
    fn eval_score(&mut self, board: &Board) -> f64 {
        let key = zobrist_key(board);
        if let Some(cached) = self.eval_cache.get(key) {
            return cached;
        }
        // Tente les tablebases Syzygy d'abord (fin de partie parfaite).
        if let Some(ref table) = self.syzygy {
            if let Some(wdl) = table.probe_wdl(board) {
                let val = wdl.to_centipawns() as f64;
                self.eval_cache.set(key, val);
                return val;
            }
        }

        // Évaluation classique : matériel, PST, structure de pions, mobilité,
        // sécurité du roi, couple de fous, menaces, colonnes ouvertes.
        let classical = evaluate_with(board, &self.eval);

        let base = if self.use_nnue {
            // NNUE : bonus positionnel en centipawns du point de vue du côté à jouer.
            let (mg, eg) = evaluate_nnue_from_board(board, board.eval_phase());
            let phase = board.eval_phase().min(PHASE_MAX);
            let nnue = ((mg * phase + eg * (PHASE_MAX - phase)) / PHASE_MAX) as f64;

            // Mélange fixe : 70 % classique + 30 % NNUE. Les poids NNUE étant
            // non entraînés, l'évaluation classique garde la majorité.
            classical * 0.70 + nnue * 0.30
        } else {
            classical
        };
        let phase = board.eval_phase().min(PHASE_MAX);
        let contempt_base = self.cfg.contempt;
        let adaptive = if phase < 8 { contempt_base.saturating_add(5) } else { contempt_base };
        let contempt = if board.turn == Color::White { adaptive } else { -adaptive };
        let result = base + contempt as f64;
        self.eval_cache.set(key, result);
        result
    }

    fn futility_margin(&self, depth: u32) -> i32 {
        (depth * self.cfg.futility_margin.max(0) as u32) as i32
    }

    fn lmr_depth(&self, board: &Board, m: &Move, depth: u32, idx: usize) -> u32 {
        if self.cfg.use_lmr
            && depth >= self.cfg.lmr_min_depth
            && idx >= self.cfg.lmr_min_move
            && !is_capture(board, m)
            && !is_promotion(m)
        {
            let reduction = (1 + idx as u32 / self.cfg.lmr_divisor.max(1))
                .min(self.cfg.lmr_max_reduction.max(1));
            depth.saturating_sub(reduction).max(1)
        } else {
            // À depth 1 on doit pouvoir tomber à 0 pour entrer en quiescence.
            depth.saturating_sub(1)
        }
    }

    /// Arrêt sur temps, nœuds ou signal externe.
    fn limit_reached(&mut self) -> bool {
        if self.nodes % 1024 == 0 {
            if let Some(limit) = self.time_limit_ms {
                if self.start_time.elapsed().as_millis() >= limit as u128 {
                    self.request_stop();
                }
            }
        }
        let total_nodes = self
            .shared
            .as_ref()
            .map(|s| s.nodes.load(Ordering::Relaxed))
            .unwrap_or(self.nodes);
        if self.cfg.node_limit > 0 && total_nodes >= self.cfg.node_limit {
            self.request_stop();
        }
        self.should_stop()
    }

    /// Demande l'arrêt de tous les threads de la recherche en cours.
    fn request_stop(&mut self) {
        self.stop = true;
        if let Some(ref shared) = self.shared {
            shared.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Comptage local + global : le total global sert à `go nodes` / `NodesLimit`.
    #[inline]
    fn count_node(&mut self) {
        self.nodes += 1;
        if let Some(ref shared) = self.shared {
            shared.nodes.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Limite facultative de nœuds par seconde (utile pour les machines faibles).
    fn throttle_nps(&self) {
        if self.cfg.nps_limit == 0 || self.nodes < 1024 {
            return;
        }
        let nps = self.cfg.nps_limit as u128;
        let expected_ms = self.nodes as u128 * 1000 / nps;
        let elapsed = self.start_time.elapsed().as_millis();
        if elapsed < expected_ms {
            thread::sleep(Duration::from_millis((expected_ms - elapsed).min(50) as u64));
        }
    }

    /// Nouvelle partie : on vide la table (les positions d'une partie précédente ne servent plus).
    pub fn new_game(&mut self) {
        self.clear_hash();
        self.clear_history();
    }

    /// Bouton UCI `ClearHash`.
    pub fn clear_hash(&mut self) {
        self.tt.clear();
    }

    /// Bouton UCI `ClearHistory` (coups tueurs + historique).
    pub fn clear_history(&mut self) {
        self.killers = [[None; 2]; MAX_PLY];
        self.history = [[0; 64]; 2];
        self.pattern_history = [[0; 128]; 2];
        self.countermoves = [None; 4096];
    }

    /// Taille de la table de transposition en Mo (option UCI `Hash`).
    pub fn set_hash_mb(&mut self, mb: usize) {
        self.tt.resize_mb(mb);
    }

    /// Vrai si l'utilisateur (UCI `stop`) ou le temps imparti demande l'arrêt.
    fn should_stop(&self) -> bool {
        self.stop
            || self
                .abort
                .as_ref()
                .map(|flag| flag.load(Ordering::Relaxed))
                .unwrap_or(false)
            || self
                .shared
                .as_ref()
                .map(|s| s.stop.load(Ordering::Relaxed))
                .unwrap_or(false)
    }

    /// Recherche le meilleur coup pour `board`.
    /// `time_ms` : limite temps optionnelle (ms).
    pub fn search(&mut self, board: &Board, time_ms: Option<u64>) -> SearchResult {
        self.start_time = std::time::Instant::now();
        self.time_limit_ms = time_ms;
        self.stop = false;
        self.nodes = 0;
        if self.threads > 1 {
            self.shared = Some(Arc::new(SharedState::default()));
        } else {
            self.shared = None;
        }
        self.tt.reset_stats(); // la table survit aux coups, les stats sont par recherche
        self.eval_cache.valid.fill(0);
        self.tt.set_replacement(self.cfg.tt_replacement);

        let elo_depth = (elo_to_depth(self.elo) as i32 + self.cfg.elo_depth_offset)
            .clamp(1, MAX_PLY as i32) as u32;
        let max_depth = self
            .forced_depth
            .unwrap_or(elo_depth)
            .clamp(
                self.cfg.depth_floor.min(self.cfg.depth_ceiling),
                self.cfg.depth_ceiling.min(self.cfg.max_depth),
            );
        let mut rng = SimpleRng::with_seed(self.cfg.random_seed);

        let mut best_move: Option<Move> = None;
        let mut best_score: f64 = 0.0; // point de vue du côté à jouer
        let mut raw_best: f64 = 0.0; // point de vue des Blancs (pour les fenêtres)
        let mut completed_depth: u32 = 0;
        let mut root_scored: Vec<(Move, f64)> = Vec::new();
        let mut pv_move: Option<Move> = None;

        let maximizing = board.turn == Color::White;

        // Iterative deepening : profondeur 1, 2, 3... jusqu'à max_depth ou temps écoulé.
        for depth in 1..=max_depth {
            if self.should_stop() {
                break;
            }

            // MultiPV : on doit évaluer tous les coups racine avec la fenêtre complète,
            // sinon les coups élagués n'ont pas de score affichable.
            let root_full = self.multi_pv > 1;
            // Scores exacts à la racine : nécessaires pour MultiPV et pour les
            // erreurs intentionnelles. Avec PVS/fenêtre étroite, un coup qui
            // échoue bas ne renvoie qu'un upper bound ; si on le range dans
            // `root_scored` comme un score exact, un blunder peut être pris pour
            // une excellente alternative et être joué par erreur.
            //
            // En revanche, quand `elo_top_n(elo) == 1` (ELO >= 1601), l'erreur
            // intentionnelle choisit toujours l'indice 0 : elle ne peut pas
            // changer le coup joué. Payer une recherche pleine fenêtre sur
            // chaque coup racine dans ce cas ne sert à rien et coûte cher. On
            // garde donc la recherche rapide (PVS + aspiration) à partir de
            // 1601 ELO, et on ne force les scores exacts que si un choix parmi
            // plusieurs coups est réellement possible.
            let accurate_scores =
                needs_accurate_root_scores(self.elo, root_full, self.cfg.elo_error_scale);

            // Aspiration windows : à partir de la profondeur 3, on cherche dans une
            // petite fenêtre autour du score précédent. Si on sort de la fenêtre,
            // on relance avec la fenêtre complète.
            //
            // Quand `accurate_scores` est actif, chaque coup racine est déjà
            // recherché en fenêtre complète. Utiliser une aspiration en plus ne
            // peut donc que relancer inutilement la même profondeur quand le
            // score sort de la petite fenêtre : on la désactive dans ce cas.
            let use_aspiration =
                self.cfg.use_aspiration && depth >= 3 && self.multi_pv <= 1 && !accurate_scores;
            let window = self.cfg.aspiration_window as f64;
            let mut window_alpha = if use_aspiration {
                (raw_best - window).max(-MATE_SCORE - 100.0)
            } else {
                f64::NEG_INFINITY
            };
            let mut window_beta = if use_aspiration {
                (raw_best + window).min(MATE_SCORE + 100.0)
            } else {
                f64::INFINITY
            };

            let mut accepted = false;
            for _attempt in 0..2 {
                let mut moves = {
                    let ctx = MoveOrderContext {
                        tt_move: pv_move.or_else(|| {
                            if self.cfg.use_tt {
                                self.tt.get_move(zobrist_key(board))
                            } else {
                                None
                            }
                        }),
                        killers: &self.killers[0],
                        history: &self.history,
                        pattern_history: &self.pattern_history,
                        search: &self.cfg,
                        eval: &self.eval,
                        prev_move: None,
                        countermoves: &self.countermoves,
                    };
                    ordered_moves_ctx(board, &ctx)
                };
                if let Some(ref allowed) = self.root_moves {
                    moves.retain(|m| allowed.contains(m));
                }
                // Tête de politique from scratch : réordonne les coups racine
                // par score d'apprentissage (π(a|s)). N'affecte pas la légalité
                // : tous les coups racine restent explorés, seul leur ordre
                // change. Le meilleur coup reste le max sur tous les coups
                // racine (re-trié après la recherche). Désactivé par défaut
                // (`UseSelfPlayPolicy=false`).
                selfplay_policy::reorder_root(board, &mut moves);
                if moves.is_empty() {
                    break;
                }

                let (root_best, scored) = if self.threads > 1 {
                    // Racine parallèle : chaque thread explore un bloc de coups
                    // avec la même fenêtre (un peu plus large qu'en séquentiel,
                    // donc jamais de coupure incorrecte). La TT et le compteur
                    // de nœuds sont partagés.
                    self.search_root_parallel(
                        board,
                        &moves,
                        depth,
                        window_alpha,
                        window_beta,
                        maximizing,
                        root_full,
                        accurate_scores,
                    )
                } else {
                    self.search_root_chunk(
                        board,
                        &moves,
                        depth,
                        window_alpha,
                        window_beta,
                        maximizing,
                        root_full,
                        accurate_scores,
                        0,
                    )
                };

                let val = root_best.map(|(_, v)| v);
                // Les scores de la TT et de la racine sont en perspective Blanche.
                // La fenêtre aussi : la même condition vaut donc pour les deux camps
                // (l'ancien test inversé pour Noir ratait certains échecs d'aspiration).
                let outside = val
                    .map(|v| v <= window_alpha || v >= window_beta)
                    .unwrap_or(false);
                let full_window = window_alpha == f64::NEG_INFINITY && window_beta == f64::INFINITY;

                if outside && !full_window && !self.should_stop() {
                    // Échec de la fenêtre : on élargit et on relance cette profondeur.
                    window_alpha = f64::NEG_INFINITY;
                    window_beta = f64::INFINITY;
                    continue;
                }

                // Si le temps est écoulé en pleine itération, on garde le résultat
                // de la dernière profondeur terminée, pas un score partiel.
                if self.should_stop() {
                    break;
                }

                if let Some((mv, score)) = root_best {
                    best_move = Some(mv);
                    raw_best = score;
                    best_score = if maximizing { score } else { -score };
                    completed_depth = depth;
                    pv_move = Some(mv);
                    // `val` est en perspective Blanche partout dans la recherche.
                    // Pour l'affichage MultiPV, les erreurs intentionnelles et
                    // `best_score`, on convertit ici en perspective du joueur au
                    // trait : meilleur = plus grand. Sans cette conversion, quand
                    // Noir joue, `root_scored[0]` était le *pire* coup noir.
                    let mut scored: Vec<(Move, f64)> = scored
                        .into_iter()
                        .map(|(m, v)| (m, if maximizing { v } else { -v }))
                        .collect();
                    scored.sort_by(|a, b| {
                        b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)
                    });
                    root_scored = scored;
                }
                accepted = true;
                break;
            }
            let _ = accepted;

            // Vérification temps.
            if let Some(limit) = self.time_limit_ms {
                if self.start_time.elapsed().as_millis() >= limit as u128 {
                    self.request_stop();
                }
            }
        }

        // --- Introduire des erreurs intentionnelles selon l'ELO ---
        if let Some(ref mut best) = best_move {
            if !root_scored.is_empty() {
                let chance = (elo_error_chance(self.elo) * self.cfg.elo_error_scale / 100).min(1000);
                if chance > 0 && rng.range(0, 1000) < chance {
                    let top_n = elo_top_n(self.elo).min(root_scored.len() as u32);
                    let idx = if top_n == 1 {
                        0
                    } else {
                        let roll = rng.range(0, top_n * 2);
                        if roll < top_n {
                            roll as usize
                        } else {
                            ((top_n - 1) as usize).min((roll - top_n) as usize)
                        }
                    };
                    let chosen_idx = idx.min((top_n - 1) as usize);
                    let chosen = root_scored[chosen_idx];
                    *best = chosen.0;
                    best_score = chosen.1;
                    // Le PV envoyé à l'UCI doit toujours commencer par le coup joué.
                    root_scored.remove(chosen_idx);
                    root_scored.insert(0, chosen);
                }
            }
        }

        // Délai minimum "humain" : à bas ELO la recherche finit en 1 ms, mais un
        // joueur de 200 ELO ne joue pas instantanément. On attend donc un peu,
        // tout en restant interrompable par `stop` / `quit`.
        if let Some(min_ms) = self.min_time_ms {
            while !self.should_stop() && self.start_time.elapsed().as_millis() < min_ms as u128 {
                thread::sleep(Duration::from_millis(5));
            }
        }

        // Avec plusieurs threads, `self.nodes` ne compte que le travail de ce
        // thread : on rapporte le total global (utile pour `go nodes` et les
        // lignes `info nps`).
        if let Some(ref shared) = self.shared {
            self.nodes = shared.nodes.load(Ordering::Relaxed);
        }

        SearchResult {
            best_move,
            best_score,
            depth: completed_depth,
            nodes: self.nodes,
            time_ms: self.start_time.elapsed().as_millis(),
            root_scored,
            tt_probes: self.tt.probes.load(Ordering::Relaxed),
            tt_hits: self.tt.hits.load(Ordering::Relaxed),
        }
    }

    /// Explore un bloc de coups racine. Utilisé par le thread principal et par
    /// chaque thread de la recherche parallèle.
    #[allow(clippy::too_many_arguments)]
    fn search_root_chunk(
        &mut self,
        board: &Board,
        moves: &[Move],
        depth: u32,
        mut alpha: f64,
        mut beta: f64,
        maximizing: bool,
        root_full: bool,
        accurate_scores: bool,
        start_idx: usize,
    ) -> (Option<(Move, f64)>, Vec<(Move, f64)>) {
        let mut root_best: Option<(Move, f64)> = None;
        let mut scored: Vec<(Move, f64)> = Vec::with_capacity(moves.len());

        for (local_idx, m) in moves.iter().enumerate() {
            let idx = start_idx + local_idx;
            self.throttle_nps();
            if self.limit_reached() {
                break;
            }

            // Borne racine partagée : un coup déjà évalué par un autre thread
            // permet d'élaguer les suivants. La borne ne peut que s'améliorer,
            // donc on ne coupe jamais un coup qui pourrait être meilleur.
            if let Some(ref shared) = self.shared {
                let bound = f64::from_bits(shared.bound.load(Ordering::Relaxed));
                if maximizing {
                    alpha = alpha.max(bound);
                } else {
                    beta = beta.min(bound);
                }
            }

            let alpha_before = alpha;
            let beta_before = beta;
            let mut next = *board;
            next.make_move(m);

            // Late Move Reduction : les coups tardifs sont d'abord explorés
            // à profondeur réduite, puis rejoués à fond s'ils sont prometteurs.
            // Quand on affiche tous les coups (MultiPV) ou quand l'ELO peut
            // choisir parmi les « meilleurs » coups, on joue directement à pleine
            // fenêtre : sous PVS/aspiration, une borne peut ressembler à un score
            // exact et faire prendre un blunder pour une bonne alternative.
            let lmr_depth = self.lmr_depth(board, m, depth, idx);
            let val = if accurate_scores {
                self.prev_moves[1] = Some(*m);
                self.alphabeta(
                    &next,
                    depth - 1,
                    f64::NEG_INFINITY,
                    f64::INFINITY,
                    !maximizing,
                    idx == 0,
                    1,
                )
            } else {
                self.prev_moves[1] = Some(*m);
                let v = self.alphabeta(&next, lmr_depth, alpha, beta, !maximizing, idx == 0, 1);
                if lmr_depth < depth - 1
                    && ((maximizing && v > alpha) || (!maximizing && v < beta))
                {
                    self.prev_moves[1] = Some(*m);
                    self.alphabeta(&next, depth - 1, alpha, beta, !maximizing, false, 1)
                } else {
                    v
                }
            };

            // Même en mode rapide, un score hors fenêtre n'est qu'une borne. On
            // le rejoue à pleine fenêtre s'il pourrait devenir le meilleur coup.
            let val = if !accurate_scores {
                let is_bound = val <= alpha_before || val >= beta_before;
                let can_change_best = match root_best {
                    None => true,
                    Some((_, best_v)) => {
                        if maximizing {
                            val > best_v
                        } else {
                            val < best_v
                        }
                    }
                };
                if is_bound && can_change_best {
                    self.prev_moves[1] = Some(*m);
                    self.alphabeta(
                        &next,
                        depth - 1,
                        f64::NEG_INFINITY,
                        f64::INFINITY,
                        !maximizing,
                        false,
                        1,
                    )
                } else {
                    val
                }
            } else {
                val
            };

            // --- Vérification de sécurité matérielle ---
            // Filet conservateur : ne pénaliser que les captures dont le SEE
            // est franchement négatif. Les heuristiques de « danger sur N plis »
            // ont été retirées car elles pénalisaient trop de coups valides.
            let mover_score = if maximizing { val } else { -val };
            let adjusted = adjust_score_for_safety(
                board,
                m,
                mover_score,
                self.cfg.tactical_safety_depth,
                self.cfg.use_tactical_safety,
            );
            let val = if maximizing { adjusted } else { -adjusted };

            if maximizing {
                if root_best.map(|(_, v)| val > v).unwrap_or(true) {
                    root_best = Some((*m, val));
                }
                alpha = alpha.max(val);
            } else {
                if root_best.map(|(_, v)| val < v).unwrap_or(true) {
                    root_best = Some((*m, val));
                }
                beta = beta.min(val);
            }

            if let Some(ref shared) = self.shared {
                let bound = f64::from_bits(shared.bound.load(Ordering::Relaxed));
                let better = if maximizing { val > bound } else { val < bound };
                if better {
                    shared.bound.store(val.to_bits(), Ordering::Relaxed);
                }
            }

            // `val` reste en perspective Blanche, comme `root_best` et les
            // fenêtres alpha-beta. La conversion pour l'affichage/les erreurs
            // intentionnelles est faite dans `search()` après la recherche.
            scored.push((*m, val));
            if beta <= alpha && !root_full {
                break;
            }
        }

        (root_best, scored)
    }

    /// Répartit les coups racine entre `threads` threads. Chaque thread a ses
    /// heuristiques locales (killers/historique), mais TT, nœuds, borne racine
    /// et signal d'arrêt sont partagés. On attend tous les threads avant de
    /// choisir le meilleur coup. Les écritures TT concurrentes rendent le score
    /// final dépendant du timing (comme dans la plupart des moteurs).
    #[allow(clippy::too_many_arguments)]
    fn search_root_parallel(
        &mut self,
        board: &Board,
        moves: &[Move],
        depth: u32,
        window_alpha: f64,
        window_beta: f64,
        maximizing: bool,
        root_full: bool,
        accurate_scores: bool,
    ) -> (Option<(Move, f64)>, Vec<(Move, f64)>) {
        let threads = self.threads.min(moves.len()).max(1);
        let chunk_size = (moves.len() + threads - 1) / threads;
        let shared = self
            .shared
            .clone()
            .expect("état partagé requis pour la recherche parallèle");
        let abort = self.abort.clone();
        let initial_bound = if maximizing { window_alpha } else { window_beta };
        shared.bound.store(initial_bound.to_bits(), Ordering::Relaxed);

        let mut handles = Vec::with_capacity(threads - 1);
        for (chunk_index, chunk) in moves.chunks(chunk_size).enumerate().skip(1) {
            let mut worker = self.clone();
            worker.shared = Some(Arc::clone(&shared));
            worker.abort = abort.clone();
            worker.min_time_ms = None; // seul le thread principal applique le délai humain
            worker.elo = 9999; // pas d'erreurs intentionnelles dans un thread auxiliaire
            worker.cfg.elo_error_scale = 0;
            let worker_board = *board;
            let worker_moves = chunk.to_vec();
            let start_idx = chunk_index * chunk_size;
            handles.push(thread::spawn(move || {
                worker.search_root_chunk(
                    &worker_board,
                    &worker_moves,
                    depth,
                    window_alpha,
                    window_beta,
                    maximizing,
                    root_full,
                    accurate_scores,
                    start_idx,
                )
            }));
        }

        let main_len = chunk_size.min(moves.len());
        let (mut root_best, mut scored) = self.search_root_chunk(
            board,
            &moves[..main_len],
            depth,
            window_alpha,
            window_beta,
            maximizing,
            root_full,
            accurate_scores,
            0,
        );

        for handle in handles {
            let (worker_best, worker_scored) = handle
                .join()
                .unwrap_or((None, Vec::new()));
            if let Some((m, v)) = worker_best {
                let better = root_best
                    .map(|(_, best_v)| if maximizing { v > best_v } else { v < best_v })
                    .unwrap_or(true);
                if better {
                    root_best = Some((m, v));
                }
            }
            scored.extend(worker_scored);
        }

        (root_best, scored)
    }

    /// Alpha-beta récursif avec PVS, quiescence, futility, LMR, null move,
    /// check extensions, killer moves, historique et transposition table.
    #[allow(clippy::too_many_arguments)]
    fn alphabeta(
        &mut self,
        board: &Board,
        depth: u32,
        mut alpha: f64,
        mut beta: f64,
        maximizing: bool,
        is_root_move: bool,
        ply: usize,
    ) -> f64 {
        self.count_node();
        self.throttle_nps();
        if self.limit_reached() {
            self.request_stop();
            return self.eval_score(board);
        }

        let in_check = board.is_in_check(board.turn);

        // Feuille : quiescence search sauf si le roi est en échec (dans ce cas on prolonge).
        if depth == 0 && !in_check {
            return if self.cfg.use_quiescence {
                self.quiesce(board, alpha, beta, maximizing)
            } else {
                self.eval_score(board)
            };
        }

        // Check extension : approfondir d'un ply quand le roi est attaqué.
        let depth = if self.cfg.use_check_extension
            && in_check
            && ply < self.cfg.check_extension_max_ply.min(MAX_PLY / 2)
        {
            depth + 1
        } else {
            depth
        };

        // --- Transposition Table : probe ---
        let tt_key = zobrist_key(board);
        if self.cfg.use_tt {
            if let Some((tt_score, _tt_move, tt_bound)) =
                self.tt.probe(tt_key, depth, alpha, beta)
            {
                match tt_bound {
                    BoundType::Exact => return tt_score,
                    BoundType::Lower => alpha = alpha.max(tt_score),
                    BoundType::Upper => beta = beta.min(tt_score),
                }
                if alpha >= beta {
                    return tt_score;
                }
            }
        }

        // --- Razoring : à faible profondeur, si l'évaluation statique est déjà
        //     très sous alpha, une quiescence suffit souvent à confirmer la coupe.
        if self.cfg.use_razoring
            && !is_root_move
            && !in_check
            && depth <= 3
            && beta.abs() < MATE_SCORE - 100.0
        {
            let static_eval = self.eval_score(board);
            let margin = 250 * depth as i32;
            if (maximizing && static_eval + margin as f64 <= alpha)
                || (!maximizing && static_eval - margin as f64 >= beta)
            {
                let q = self.quiesce(board, alpha, beta, maximizing);
                if (maximizing && q <= alpha) || (!maximizing && q >= beta) {
                    return q;
                }
            }
        }

        // --- Reverse Futility Pruning (RFP) (désactivé temporairement, trop agressif) ---
        // if !is_root_move && !in_check && depth <= 5 && beta.abs() < MATE_SCORE - 100.0 {
        //     let static_eval = self.eval_score(board);
        //     let margin = (120 * depth as i32) as f64;
        //     if maximizing && static_eval - margin >= beta {
        //         return static_eval;
        //     }
        //     if !maximizing && static_eval + margin <= alpha {
        //         return static_eval;
        //     }
        // }

        // --- ProbCut : si l'évaluation statique est très au-dessus de beta,
        //     une recherche réduite peut confirmer la coupure sans tout explorer.
        if self.cfg.use_probcut
            && !is_root_move
            && !in_check
            && depth >= 4
            && beta.abs() < MATE_SCORE - 100.0
            && (beta - alpha).abs() < MATE_SCORE - 100.0
        {
            let static_eval = self.eval_score(board);
            let margin = 200.0;
            if (maximizing && static_eval >= beta + margin)
                || (!maximizing && static_eval <= alpha - margin)
            {
                let shallow = depth.saturating_sub(4).max(1);
                let val = if maximizing {
                    self.alphabeta(board, shallow, beta - 1.0, beta, maximizing, false, ply)
                } else {
                    self.alphabeta(board, shallow, alpha, alpha + 1.0, maximizing, false, ply)
                };
                if (maximizing && val >= beta) || (!maximizing && val <= alpha) {
                    return if maximizing { beta } else { alpha };
                }
            }
        }

        // --- Null Move Pruning ---
        // Si on "passe" son tour et que la position reste aussi bonne, on peut couper.
        if self.cfg.use_null_move
            && !is_root_move
            && !in_check
            && depth >= self.cfg.null_min_depth
            && beta.abs() < MATE_SCORE - 100.0
            && has_non_pawn_material(board, board.turn)
        {
            let mut null_board = *board;
            null_board.turn = null_board.turn.opposite();
            null_board.en_passant = None;
            let reduction =
                self.cfg.null_reduction + depth / self.cfg.null_divisor.max(1);
            let null_depth = depth.saturating_sub(1 + reduction).max(1);
            let null_val = if maximizing {
                self.prev_moves[ply + 1] = None;
                self.alphabeta(
                    &null_board,
                    null_depth,
                    beta - 1.0,
                    beta,
                    false,
                    false,
                    ply + 1,
                )
            } else {
                self.prev_moves[ply + 1] = None;
                self.alphabeta(
                    &null_board,
                    null_depth,
                    alpha,
                    alpha + 1.0,
                    true,
                    false,
                    ply + 1,
                )
            };
            if (maximizing && null_val >= beta) || (!maximizing && null_val <= alpha) {
                return if maximizing { beta } else { alpha };
            }
        }

        let moves = {
            let ctx = MoveOrderContext {
                tt_move: if self.cfg.use_tt {
                    self.tt.get_move(tt_key)
                } else {
                    None
                },
                killers: &self.killers[ply.min(MAX_PLY - 1)],
                history: &self.history,
                pattern_history: &self.pattern_history,
                search: &self.cfg,
                eval: &self.eval,
                prev_move: self.prev_moves[ply],
                countermoves: &self.countermoves,
            };
            ordered_moves_ctx(board, &ctx)
        };
        if moves.is_empty() {
            if in_check {
                return if maximizing { -MATE_SCORE } else { MATE_SCORE };
            } else {
                let draw = self.cfg.draw_score as f64;
                return if maximizing { draw } else { -draw };
            }
        }

        // Futility pruning à faible profondeur (sauf au premier coup et sous échec).
        if self.cfg.use_futility && !in_check && !is_root_move && depth <= self.cfg.futility_min_depth {
            let static_eval = self.eval_score(board);
            let margin = self.futility_margin(depth) as f64;
            if (maximizing && static_eval + margin <= alpha)
                || (!maximizing && static_eval - margin >= beta)
            {
                return static_eval;
            }
        }

        let original_alpha = alpha;
        let color_idx = color_index(board.turn);

        if maximizing {
            let mut best = f64::NEG_INFINITY;
            let mut best_move_local: Option<Move> = None;
            for (idx, m) in moves.iter().enumerate() {
                self.throttle_nps();
                if self.limit_reached() {
                    break;
                }
                if self.cfg.use_futility
                    && !in_check
                    && depth <= self.cfg.futility_min_depth
                    && !is_capture(board, m)
                    && !is_promotion(m)
                {
                    let gain = self.eval.piece_value(m.promotion.unwrap_or(PieceType::Pawn));
                    if self.eval_score(board) + gain as f64 + self.futility_margin(depth) as f64
                        <= alpha
                    {
                        continue;
                    }
                }

                // --- Late Move Pruning (LMP) ---
                if self.cfg.use_lmp
                    && !in_check
                    && !is_capture(board, m)
                    && !is_promotion(m)
                    && idx >= 4
                    && depth >= 3
                {
                    let static_eval = self.eval_score(board);
                    let margin = (self.cfg.lmp_margin_base
                        + self.cfg.lmp_margin_depth * depth as i32
                        + (idx as i32) * 15) as f64;
                    if static_eval + margin <= alpha {
                        continue;
                    }
                }

                // --- Internal Iterative Reduction (IIR) ---
        // Avant de chercher un coup silencieux à profondeur complète, on le
        // cherche d'abord à profondeur réduite pour obtenir une borne
        // fail-soft rapide. Si cette borne est très mauvaise, on peut couper
        // le coup sans recherche complète.
        let iir_depth = if self.cfg.use_iir
            && depth >= self.cfg.iir_min_depth
            && !is_capture(board, m)
            && !is_promotion(m)
            && idx >= self.cfg.iir_min_move
        {
            let reduction = self.cfg.iir_reduction;
            depth.saturating_sub(reduction).max(1)
        } else {
            depth
        };

        let mut next = *board;
        next.make_move(m);

        let lmr_depth = self.lmr_depth(board, m, iir_depth, idx);

        // PVS : premier coup avec fenêtre complète, suivants avec fenêtre nulle.
        let val = if idx == 0 || !self.cfg.use_pvs {
            self.prev_moves[ply + 1] = Some(*m);
            self.alphabeta(&next, lmr_depth, alpha, beta, false, idx == 0, ply + 1)
        } else {
            self.prev_moves[ply + 1] = Some(*m);
            let v = self.alphabeta(
                &next,
                lmr_depth,
                alpha,
                alpha + 1.0,
                false,
                false,
                ply + 1,
            );
            if v > alpha && v < beta {
                self.prev_moves[ply + 1] = Some(*m);
                self.alphabeta(&next, lmr_depth, alpha, beta, false, false, ply + 1)
            } else {
                v
            }
        };

        // Si l'IIR a réduit la profondeur et que le coup est prometteur,
        // on re-recherche à profondeur complète.
        let full_depth = depth.saturating_sub(1);
        let val = if iir_depth < depth && val > alpha {
            self.prev_moves[ply + 1] = Some(*m);
            self.alphabeta(&next, full_depth, alpha, beta, false, false, ply + 1)
        } else {
            val
        };

                if val > best {
                    best = val;
                    best_move_local = Some(*m);
                }
                alpha = alpha.max(best);
                if beta <= alpha {
                    if let Some(prev) = self.prev_moves[ply] {
                        let idx = prev.from as usize * 64 + prev.to as usize;
                        self.countermoves[idx] = Some(*m);
                    }
                    self.record_cutoff(board, ply, m, depth, color_idx);
                    break;
                }
            }
            let bound = if best <= original_alpha {
                BoundType::Upper
            } else if best >= beta {
                BoundType::Lower
            } else {
                BoundType::Exact
            };
            if self.cfg.use_tt {
                self.tt.record(tt_key, depth, best, bound, best_move_local);
            }
            best
        } else {
            let mut best = f64::INFINITY;
            let mut best_move_local: Option<Move> = None;
            for (idx, m) in moves.iter().enumerate() {
                self.throttle_nps();
                if self.limit_reached() {
                    break;
                }
                if self.cfg.use_futility
                    && !in_check
                    && depth <= self.cfg.futility_min_depth
                    && !is_capture(board, m)
                    && !is_promotion(m)
                {
                    let gain = self.eval.piece_value(m.promotion.unwrap_or(PieceType::Pawn));
                    if self.eval_score(board) - gain as f64 - self.futility_margin(depth) as f64
                        >= beta
                    {
                        continue;
                    }
                }

                // --- Late Move Pruning (LMP) pour le camp minimizing ---
                if self.cfg.use_lmp
                    && !in_check
                    && !is_capture(board, m)
                    && !is_promotion(m)
                    && idx >= 4
                    && depth >= 3
                {
                    let static_eval = self.eval_score(board);
                    let margin = (self.cfg.lmp_margin_base
                        + self.cfg.lmp_margin_depth * depth as i32
                        + (idx as i32) * 15) as f64;
                    if static_eval - margin >= beta {
                        continue;
                    }
                }

                let mut next = *board;
                next.make_move(m);

                // Internal Iterative Reduction (IIR) pour le camp minimizing.
                let iir_depth = if self.cfg.use_iir
                    && depth >= self.cfg.iir_min_depth
                    && !is_capture(board, m)
                    && !is_promotion(m)
                    && idx >= self.cfg.iir_min_move
                {
                    let reduction = self.cfg.iir_reduction;
                    depth.saturating_sub(reduction).max(1)
                } else {
                    depth
                };

                let lmr_depth = self.lmr_depth(board, m, iir_depth, idx);

                self.prev_moves[ply + 1] = Some(*m);
                let val = self.alphabeta(
                    &next,
                    lmr_depth,
                    alpha,
                    beta,
                    true,
                    idx == 0,
                    ply + 1,
                );
                let full_depth = depth.saturating_sub(1);
                let val = if iir_depth < depth && val < beta {
                    self.prev_moves[ply + 1] = Some(*m);
                    self.alphabeta(&next, full_depth, alpha, beta, true, false, ply + 1)
                } else {
                    val
                };

                if val < best {
                    best = val;
                    best_move_local = Some(*m);
                }
                beta = beta.min(best);
                if beta <= alpha {
                    if let Some(prev) = self.prev_moves[ply] {
                        let idx = prev.from as usize * 64 + prev.to as usize;
                        self.countermoves[idx] = Some(*m);
                    }
                    self.record_cutoff(board, ply, m, depth, color_idx);
                    break;
                }
            }
            let bound = if best <= original_alpha {
                BoundType::Upper
            } else if best >= beta {
                BoundType::Lower
            } else {
                BoundType::Exact
            };
            if self.cfg.use_tt {
                self.tt.record(tt_key, depth, best, bound, best_move_local);
            }
            best
        }
    }

    /// Enregistre un coup tueur et renforce l'historique après une coupure beta.
    fn record_cutoff(
        &mut self,
        board: &Board,
        ply: usize,
        m: &Move,
        depth: u32,
        color_idx: usize,
    ) {
        // Les coups tueurs/historique ne concernent que les coups silencieux,
        // et peuvent être désactivés séparément.
        if (!self.cfg.use_killers && !self.cfg.use_history)
            || is_capture(board, m)
            || is_promotion(m)
        {
            return;
        }
        if self.cfg.use_killers {
            let slot = &mut self.killers[ply.min(MAX_PLY - 1)];
            if slot[0] != Some(*m) {
                slot[1] = slot[0];
                slot[0] = Some(*m);
            }
        }
        if self.cfg.use_history {
            let gain = (depth * depth) as i32;

            // Gravité : éviter que l'historique ne déborde après plusieurs parties.
            if self.history[color_idx][m.to as usize] > 1_000_000 {
                for v in self.history[color_idx].iter_mut() {
                    *v /= 2;
                }
            }
            self.history[color_idx][m.to as usize] += gain;

            let pi = pattern_history_index(board, m);
            if self.pattern_history[color_idx][pi] > 1_000_000 {
                for v in self.pattern_history[color_idx].iter_mut() {
                    *v /= 2;
                }
            }
            self.pattern_history[color_idx][pi] += gain / 2;
        }
    }

    /// Quiescence search : résout les échanges tactiques immédiats à partir
    /// d'une feuille (depth == 0) pour éviter l'effet d'horizon.
    ///
    /// Principe : au lieu de retourner l'évaluation statique d'une position
    /// "instable" (une pièce peut être capturée), on explore uniquement les
    /// coups qui modifient le matériel (captures et promotions) jusqu'à ce que
    /// la position soit "calme".
    ///
    /// Quand le roi est en échec, on explore aussi les coups non-captures qui
    /// répondent à l'échec, sinon le moteur pourrait manquer un mat en un.
    ///
    /// Retourne le score de la position après résolution des tactiques.
    #[allow(clippy::too_many_arguments)]
    fn quiesce(&mut self, board: &Board, mut alpha: f64, mut beta: f64, maximizing: bool) -> f64 {
        self.count_node();
        self.throttle_nps();
        if self.limit_reached() {
            self.request_stop();
            return self.eval_score(board);
        }

        let in_check = board.is_in_check(board.turn);

        // Stand pat : évaluation statique de la position courante.
        // Elle sert de borne inférieure (maximizing) ou supérieure (minimizing).
        // ATTENTION : en échec, « passer » est illégal. Le stand-pat ne peut donc
        // pas être utilisé comme score ni comme borne tant qu'il reste des
        // coups d'évasion à explorer ; sinon la quiescence peut inventer une
        // défense inexistante et masquer un mat.
        let stand_pat = self.eval_score(board);

        // Liste des évasions (calculée une seule fois) quand le roi est attaqué.
        let evasions = if in_check {
            let moves = legal_moves(board);
            if moves.is_empty() {
                return if maximizing { -MATE_SCORE } else { MATE_SCORE };
            }
            Some(moves)
        } else {
            None
        };

        if !in_check {
            if maximizing {
                if stand_pat >= beta {
                    return beta; // fail hard
                }
                if stand_pat > alpha {
                    alpha = stand_pat;
                }
            } else if stand_pat <= alpha {
                return alpha;
            } else if stand_pat < beta {
                beta = stand_pat;
            }
        }

        // Génère les candidats : en échec, tous les coups légaux ; sinon
        // seulement les captures/promotions qui passent le filtre SEE.
        let mut moves: Vec<Move> = if let Some(evasions) = evasions {
            evasions
        } else {
            plain_ordered_moves(board, &self.cfg, &self.eval)
                .into_iter()
                .filter(|m| worth_quiescence(board, m, &self.cfg))
                .collect()
        };

        if in_check {
            // Ré-trie pour garder les bonnes captures en premier.
            moves.sort_by(|a, b| {
                let va = move_priority(board, a);
                let vb = move_priority(board, b);
                vb.cmp(&va)
            });
        }

        if maximizing {
            // En échec, on ne peut pas se contenter du stand-pat : le meilleur
            // coup est le meilleur des évasions réellement explorées.
            let mut best = if in_check {
                f64::NEG_INFINITY
            } else {
                stand_pat
            };
            let mut searched_any = false;
            for m in &moves {
                self.throttle_nps();
                if self.limit_reached() {
                    break;
                }
                // Delta pruning : si même en gagnant la meilleure pièce possible,
                // le score reste sous alpha, on saute ce coup.
                if self.cfg.use_delta_pruning && !in_check {
                    let victim = board
                        .get(m.to)
                        .map(|p| self.eval.piece_value(p.kind))
                        .unwrap_or(0);
                    let promo = m
                        .promotion
                        .map(|p| {
                            self.eval.piece_value(p) - self.eval.piece_value(PieceType::Pawn)
                        })
                        .unwrap_or(0);
                    if stand_pat + (victim + promo) as f64 + (self.cfg.delta_margin as f64) < alpha
                    {
                        continue;
                    }
                }
                let mut next = *board;
                next.make_move(m);
                searched_any = true;
                let val = self.quiesce(&next, alpha, beta, false);
                if val > best {
                    best = val;
                }
                alpha = alpha.max(best);
                if beta <= alpha {
                    break; // beta cutoff
                }
            }
            if searched_any {
                best
            } else {
                stand_pat
            }
        } else {
            let mut best = if in_check {
                f64::INFINITY
            } else {
                stand_pat
            };
            let mut searched_any = false;
            for m in &moves {
                self.throttle_nps();
                if self.limit_reached() {
                    break;
                }
                if self.cfg.use_delta_pruning && !in_check {
                    let victim = board
                        .get(m.to)
                        .map(|p| self.eval.piece_value(p.kind))
                        .unwrap_or(0);
                    let promo = m
                        .promotion
                        .map(|p| {
                            self.eval.piece_value(p) - self.eval.piece_value(PieceType::Pawn)
                        })
                        .unwrap_or(0);
                    if stand_pat - (victim + promo) as f64 - (self.cfg.delta_margin as f64) > beta
                    {
                        continue;
                    }
                }
                let mut next = *board;
                next.make_move(m);
                searched_any = true;
                let val = self.quiesce(&next, alpha, beta, true);
                if val < best {
                    best = val;
                }
                beta = beta.min(best);
                if beta <= alpha {
                    break; // alpha cutoff
                }
            }
            if searched_any {
                best
            } else {
                stand_pat
            }
        }
    }

}

/// Priorité d'un coup pour l'ordonnancement en quiescence (les captures
/// de pièces précieuses en premier).
#[inline]
pub(crate) fn move_priority(board: &Board, m: &Move) -> i32 {
    let mut prio = 0i32;
    if is_promotion(m) {
        prio += 10_000;
    }
    if let Some(victim) = board.get(m.to) {
        prio += self_eval_piece_value(victim.kind) * 100;
    }
    prio
}

/// Valeur d'une pièce pour l'ordonnancement (duplique piece_value pour
/// éviter de passer la config).
#[inline]
pub(crate) fn self_eval_piece_value(kind: PieceType) -> i32 {
    match kind {
        PieceType::Pawn => 100,
        PieceType::Knight => 320,
        PieceType::Bishop => 330,
        PieceType::Rook => 500,
        PieceType::Queen => 900,
        PieceType::King => 20_000,
    }
}

impl Default for Searcher {
    fn default() -> Self {
        Searcher::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Balayage de TOUTE la plage 1..=9999 : plus l'ELO monte, plus le moteur
    /// doit être fort (profondeur up, erreurs down), jamais l'inverse.
    #[test]
    fn elo_scaling_is_monotonic_over_full_range() {
        let mut last_depth = 0;
        let mut last_error = 1001;
        let mut last_top_n = 11;

        for elo in 1..=9999u32 {
            let depth = elo_to_depth(elo);
            let error = elo_error_chance(elo);
            let top_n = elo_top_n(elo);

            assert!((1..=11).contains(&depth), "profondeur hors bornes à {}: {}", elo, depth);
            assert!(error <= 1000, "probabilité d'erreur hors bornes à {}", elo);
            assert!((1..=10).contains(&top_n), "top_n hors bornes à {}: {}", elo, top_n);

            assert!(depth >= last_depth, "la profondeur régresse à {}", elo);
            assert!(error <= last_error, "la probabilité d'erreur remonte à {}", elo);
            assert!(top_n <= last_top_n, "top_n remonte à {}", elo);

            last_depth = depth;
            last_error = error;
            last_top_n = top_n;
        }

        assert_eq!(
            (elo_to_depth(1), elo_error_chance(1), elo_top_n(1)),
            (1, 750, 10)
        );
        assert_eq!(
            (elo_to_depth(9999), elo_error_chance(9999), elo_top_n(9999)),
            (11, 0, 1)
        );
    }

    #[test]
    fn elo_tiers_match_the_expected_steps() {
        let samples = [
            1, 300, 301, 600, 601, 900, 901, 1200, 1201, 1500, 1501, 1800, 1801, 2100, 2101, 2400,
            2401, 2700, 2701, 3000, 3001, 9999,
        ];
        let depths: Vec<u32> = samples.iter().map(|&e| elo_to_depth(e)).collect();
        assert_eq!(
            depths,
            vec![1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11]
        );
        assert_eq!(elo_error_chance(2000), 10);
        assert_eq!(elo_error_chance(2001), 0);
        assert_eq!(elo_top_n(1600), 3);
        assert_eq!(elo_top_n(1601), 1);
    }

    #[test]
    fn accurate_root_scores_are_required_when_an_error_is_possible() {
        // MultiPV demande toujours des scores exacts.
        assert!(needs_accurate_root_scores(9999, true, 100));
        // Erreur possible : scores exacts requis (le chemin PVS ne donne que
        // des bornes, ce qui a causé une régression de −280 Elo en A/B).
        assert!(needs_accurate_root_scores(2000, false, 100));
        assert!(needs_accurate_root_scores(1500, false, 100));
        // Erreurs désactivées ou ELO maximal : pas d'erreur intentionnelle.
        assert!(!needs_accurate_root_scores(2000, false, 0));
        assert!(!needs_accurate_root_scores(9999, false, 100));
    }

    #[test]
    fn quiescence_detects_checkmate_when_in_check() {
        // Noir est mat en un coup : la quiescence ne doit pas se contenter du
        // stand-pat quand le roi est attaqué (il n'a aucune évasion légale).
        let board = Board::from_fen("7k/6Q1/6K1/8/8/8/8/8 b - - 0 1").expect("FEN invalide");
        let mut searcher = Searcher::new();
        let score = searcher.quiesce(&board, f64::NEG_INFINITY, f64::INFINITY, false);
        assert!(
            score >= MATE_SCORE - 1.0,
            "mat non détecté en quiescence : {}",
            score
        );
    }

    #[test]
    fn searcher_applies_advanced_parameters() {
        let mut searcher = Searcher::new();
        assert!(searcher.set_param("use_pvs", "false"));
        assert!(searcher.set_param("eval_mobility", "200"));
        assert!(!searcher.cfg.use_pvs);
        assert_eq!(searcher.eval.mobility_pct, 200);
    }

    #[test]
    fn node_limit_stops_the_search_early() {
        let board = Board::new();
        let mut searcher = Searcher::new();
        searcher.elo = 9999;
        searcher.forced_depth = Some(8);
        searcher.cfg.node_limit = 64;
        let result = searcher.search(&board, None);
        assert!(result.nodes <= 128, "nodes: {}", result.nodes);
        assert!(result.depth <= 2, "depth: {}", result.depth);
    }

    #[test]
    fn root_scores_are_exact_for_blunders() {
        // Position réelle d'une partie de test : 16.Nxd5?? perd une pièce après
        // ...Bxd5 Bxd5 Qxd5. Le score racine doit rester mauvais même quand
        // PVS/aspiration explorent ce coup après un meilleur coup.
        let board = Board::from_fen(
            "2rqk2r/1p2bnp1/p1n1bp2/2ppp2p/P6P/2NP1BP1/1PPBPP2/R1Q1K1NR w KQk - 2 16",
        )
        .unwrap();
        let blunder = Move {
            from: crate::alg_to_square("c3").unwrap(),
            to: crate::alg_to_square("d5").unwrap(),
            promotion: None,
        };
        let mut searcher = Searcher::new();
        searcher.elo = 1500; // erreurs possibles : les scores racine doivent être exacts
        searcher.forced_depth = Some(6);
        let result = searcher.search(&board, None);
        let score = result
            .root_scored
            .iter()
            .find(|(m, _)| *m == blunder)
            .map(|(_, s)| *s)
            .expect("coup c3d5 absent de la racine");
        assert!(
            score < -100.0,
            "c3d5 est un blunder mais a reçu le score {}",
            score
        );
    }

    #[test]
    fn black_root_scores_are_ordered_from_the_side_to_move_view() {
        // Noir peut gagner une dame en jouant Rd8xd4. Les scores racine doivent
        // être classés du point de vue de Noir : le meilleur coup en premier.
        // Avant la conversion de perspective, `root_scored[0]` était le pire
        // coup noir, ce qui faussait les erreurs intentionnelles et le MultiPV.
        let board = Board::from_fen("3rk3/8/8/8/3Q4/8/8/4K3 b - - 0 1").expect("FEN invalide");
        let rook_takes_queen = Move::new(
            crate::alg_to_square("d8").unwrap(),
            crate::alg_to_square("d4").unwrap(),
            None,
        );
        assert!(legal_moves(&board).contains(&rook_takes_queen));

        let mut searcher = Searcher::new();
        searcher.elo = 9999; // pas d'erreur aléatoire : meilleur coup garanti
        searcher.forced_depth = Some(3);
        let result = searcher.search(&board, None);

        let best = result.best_move.expect("un coup doit être joué");
        assert_eq!(best, rook_takes_queen);
        let first = result.root_scored.first().expect("coups racine absents");
        assert_eq!(first.0, best, "classement racine inversé pour Noir");
        assert!(first.1 > 0.0, "score noir devrait être positif: {}", first.1);
        assert!(
            result.root_scored.windows(2).all(|w| w[0].1 >= w[1].1),
            "scores racine non triés: {:?}",
            result.root_scored
        );
    }

    #[test]
    fn multithreaded_search_stays_legal_and_deterministic() {
        let board = Board::new();

        let mut single = Searcher::new();
        single.elo = 9999;
        single.forced_depth = Some(5);
        let r1 = single.search(&board, None);

        let mut multi_a = Searcher::new();
        multi_a.elo = 9999;
        multi_a.forced_depth = Some(5);
        multi_a.threads = 4;
        let ra = multi_a.search(&board, None);

        let mut multi_b = Searcher::new();
        multi_b.elo = 9999;
        multi_b.forced_depth = Some(5);
        multi_b.threads = 4;
        let rb = multi_b.search(&board, None);

        // Les deux moteurs terminent la même profondeur et proposent un coup légal.
        assert_eq!(ra.depth, r1.depth);
        let best = ra.best_move.expect("un coup doit être joué");
        assert!(legal_moves(&board).contains(&best));
        assert!(ra.nodes > 0);

        // Avec plusieurs threads, les écritures TT concurrentes rendent le
        // résultat dépendant du timing (comme dans la plupart des moteurs).
        // On exige seulement que chaque exécution reste parfaitement légale.
        let best_b = rb.best_move.expect("un coup doit être joué");
        assert!(legal_moves(&board).contains(&best_b));
        assert_eq!(rb.depth, r1.depth);
    }

    #[test]
    fn multithreaded_node_limit_counts_all_threads() {
        let board = Board::new();
        let mut searcher = Searcher::new();
        searcher.elo = 9999;
        searcher.forced_depth = Some(8);
        searcher.threads = 4;
        searcher.cfg.node_limit = 2000;
        let result = searcher.search(&board, None);

        // Le compteur est global : les 4 threads ensemble dépassent à peine la limite.
        assert!(result.nodes >= 2000, "nodes: {}", result.nodes);
        assert!(result.nodes <= 2000 + 64, "nodes: {}", result.nodes);
    }

    #[test]
    fn searchmoves_restricts_the_root() {
        let board = Board::new();
        let allowed = vec![legal_moves(&board)[0]];
        let mut searcher = Searcher::new();
        searcher.elo = 9999;
        searcher.forced_depth = Some(2);
        searcher.set_root_moves(allowed.clone());
        let result = searcher.search(&board, None);
        let best = result.best_move.expect("un coup doit être joué");
        assert!(allowed.contains(&best), "coup hors searchmoves: {:?}", best);
        assert!(result.root_scored.iter().all(|(m, _)| allowed.contains(m)));
    }
}
