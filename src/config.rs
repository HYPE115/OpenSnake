//! Tous les paramètres réglables du moteur.
//!
//! Chaque champ associé à une option UCI est réellement utilisé par la recherche,
//! l'évaluation ou la gestion du temps : aucune option « décorative ».

pub fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_lowercase().as_str(),
        "true" | "1" | "yes" | "on"
    )
}

pub(crate) fn parse_clamped<T>(value: &str, min: T, max: T) -> Option<T>
where
    T: std::str::FromStr + Ord + Copy,
{
    value.trim().parse::<T>().ok().map(|v| v.clamp(min, max))
}

pub(crate) fn spin(name: &str, ty: &str, default: impl std::fmt::Display, min: impl std::fmt::Display, max: impl std::fmt::Display) -> String {
    format!(
        "option name {} type {} default {} min {} max {}",
        name, ty, default, min, max
    )
}

pub(crate) fn check(name: &str, default: bool) -> String {
    format!("option name {} type check default {}", name, default)
}

/// Poids de chaque terme de l'évaluation (en pour-cent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvalConfig {
    pub material_pct: i32,
    pub pst_pct: i32,
    pub pawn_structure_pct: i32,
    pub passed_pawn_pct: i32,
    pub doubled_pawn_pct: i32,
    pub isolated_pawn_pct: i32,
    pub rook_file_pct: i32,
    pub bishop_pair_pct: i32,
    pub mobility_pct: i32,
    pub king_safety_pct: i32,
    pub threats_pct: i32,
    pub tempo_cp: i32,
    pub tapered: bool,
    pub use_tactical_patterns: bool,
    pub tactical_patterns_pct: i32,
    pub use_adaptive_eval: bool,
    pub pawn_value: i32,
    pub knight_value: i32,
    pub bishop_value: i32,
    pub rook_value: i32,
    pub queen_value: i32,
}

impl EvalConfig {
    pub const fn new() -> Self {
        Self {
            material_pct: 100,
            pst_pct: 100,
            pawn_structure_pct: 100,
            passed_pawn_pct: 100,
            doubled_pawn_pct: 100,
            isolated_pawn_pct: 100,
            rook_file_pct: 100,
            bishop_pair_pct: 110,
            mobility_pct: 110,
            king_safety_pct: 120,
            threats_pct: 100,
            tempo_cp: 0,
            tapered: true,
            use_tactical_patterns: true,
            tactical_patterns_pct: 100,
            use_adaptive_eval: false,
            pawn_value: 100,
            knight_value: 330,
            bishop_value: 340,
            rook_value: 500,
            queen_value: 950,
        }
    }

    pub fn uci_options() -> Vec<String> {
        vec![
            spin("EvalMaterial", "spin", 100, 0, 300),
            spin("EvalPST", "spin", 100, 0, 300),
            spin("EvalPawnStructure", "spin", 100, 0, 300),
            spin("EvalPassedPawn", "spin", 100, 0, 500),
            spin("EvalDoubledPawn", "spin", 100, 0, 500),
            spin("EvalIsolatedPawn", "spin", 100, 0, 500),
            spin("EvalRookFiles", "spin", 100, 0, 500),
            spin("EvalBishopPair", "spin", 110, 0, 500),
            spin("EvalMobility", "spin", 110, 0, 500),
            spin("EvalKingSafety", "spin", 120, 0, 500),
            spin("EvalThreats", "spin", 100, 0, 500),
            spin("Tempo", "spin", 0, -100, 100),
            check("TaperedEval", true),
            check("UseTacticalPatterns", true),
            spin("TacticalPatternsPct", "spin", 100, 0, 500),
            check("UseAdaptiveEval", false),
            spin("ValuePawn", "spin", 100, 0, 2000),
            spin("ValueKnight", "spin", 330, 0, 3000),
            spin("ValueBishop", "spin", 340, 0, 3000),
            spin("ValueRook", "spin", 500, 0, 5000),
            spin("ValueQueen", "spin", 950, 0, 10000),
        ]
    }

    /// Applique une option. Retourne `true` si le nom était connu.
    pub fn set(&mut self, name: &str, value: &str) -> bool {
        match name {
            "evalmaterial" | "material" => {
                if let Some(v) = parse_clamped(value, 0, 300) {
                    self.material_pct = v;
                }
            }
            "evalpst" | "pst" => {
                if let Some(v) = parse_clamped(value, 0, 300) {
                    self.pst_pct = v;
                }
            }
            "evalpawnstructure" | "pawnstructure" => {
                if let Some(v) = parse_clamped(value, 0, 300) {
                    self.pawn_structure_pct = v;
                }
            }
            "evalpassedpawn" | "passedpawn" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.passed_pawn_pct = v;
                }
            }
            "evaldoubledpawn" | "doubledpawn" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.doubled_pawn_pct = v;
                }
            }
            "evalisolatedpawn" | "isolatedpawn" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.isolated_pawn_pct = v;
                }
            }
            "evalrookfiles" | "rookfiles" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.rook_file_pct = v;
                }
            }
            "evalbishoppair" | "bishoppair" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.bishop_pair_pct = v;
                }
            }
            "evalmobility" | "mobility" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.mobility_pct = v;
                }
            }
            "evalkingsafety" | "kingsafety" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.king_safety_pct = v;
                }
            }
            "evalthreats" | "threats" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.threats_pct = v;
                }
            }
            "tempo" => {
                if let Some(v) = parse_clamped(value, -100, 100) {
                    self.tempo_cp = v;
                }
            }
            "taperedeval" => self.tapered = parse_bool(value),
            "usetacticalpatterns" => self.use_tactical_patterns = parse_bool(value),
            "tacticalpatternspct" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.tactical_patterns_pct = v;
                }
            }
            "useadaptiveeval" => self.use_adaptive_eval = parse_bool(value),
            "valuepawn" => {
                if let Some(v) = parse_clamped(value, 0, 2000) {
                    self.pawn_value = v;
                }
            }
            "valueknight" => {
                if let Some(v) = parse_clamped(value, 0, 3000) {
                    self.knight_value = v;
                }
            }
            "valuebishop" => {
                if let Some(v) = parse_clamped(value, 0, 3000) {
                    self.bishop_value = v;
                }
            }
            "valuerook" => {
                if let Some(v) = parse_clamped(value, 0, 5000) {
                    self.rook_value = v;
                }
            }
            "valuequeen" => {
                if let Some(v) = parse_clamped(value, 0, 10000) {
                    self.queen_value = v;
                }
            }
            _ => return false,
        }
        true
    }

    pub fn scale(value: i32, percent: i32) -> i32 {
        value.saturating_mul(percent) / 100
    }

    pub fn piece_value(&self, kind: crate::board::PieceType) -> i32 {
        use crate::board::PieceType::*;
        match kind {
            Pawn => self.pawn_value,
            Knight => self.knight_value,
            Bishop => self.bishop_value,
            Rook => self.rook_value,
            Queen => self.queen_value,
            King => 20_000,
        }
    }
}

impl Default for EvalConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// Paramètres de recherche (profondeur, élaging, ordonnancement, temps CPU).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchConfig {
    pub use_tt: bool,
    pub tt_replacement: u8,
    pub use_killers: bool,
    pub use_history: bool,
    pub use_mvv_lva: bool,
    pub use_see_order: bool,
    pub use_pvs: bool,
    pub use_lmr: bool,
    pub lmr_min_depth: u32,
    pub lmr_min_move: usize,
    pub lmr_divisor: u32,
    pub lmr_max_reduction: u32,
    pub use_null_move: bool,
    pub null_min_depth: u32,
    pub null_reduction: u32,
    pub null_divisor: u32,
    pub use_lmp: bool,
    pub lmp_margin_base: i32,
    pub lmp_margin_depth: i32,
    pub use_iir: bool,
    pub iir_min_depth: u32,
    pub iir_min_move: usize,
    pub iir_reduction: u32,
    pub use_futility: bool,
    pub futility_min_depth: u32,
    pub futility_margin: i32,
    pub use_aspiration: bool,
    pub aspiration_window: i32,
    pub use_check_extension: bool,
    pub check_extension_max_ply: usize,
    pub use_quiescence: bool,
    pub qs_see_margin: i32,
    pub use_delta_pruning: bool,
    pub delta_margin: i32,
    /// Élagage rapide par évaluation statique (razoring).
    pub use_razoring: bool,
    /// Coupure probabiliste par recherche réduite (probCut).
    pub use_probcut: bool,
    /// Vérifie qu'un coup ne mène pas à une perte matérielle sur N coups (tactical safety).
    pub use_tactical_safety: bool,
    /// Profondeur de la vérification tactique (en demi-coups).
    pub tactical_safety_depth: u32,
    pub node_limit: u64,
    pub nps_limit: u64,
    pub elo_error_scale: u32,
    pub elo_depth_offset: i32,
    pub depth_floor: u32,
    pub depth_ceiling: u32,
    pub max_depth: u32,
    pub random_seed: u64,
    pub contempt: i32,
    pub draw_score: i32,
}

impl SearchConfig {
    pub const fn new() -> Self {
        Self {
            use_tt: true,
            tt_replacement: 0,
            use_killers: true,
            use_history: true,
            use_mvv_lva: true,
            use_see_order: true,
            use_pvs: true,
            use_lmr: true,
            lmr_min_depth: 3,
            lmr_min_move: 3,
            lmr_divisor: 3,
            lmr_max_reduction: 3,
            use_null_move: true,
            null_min_depth: 3,
            null_reduction: 2,
            null_divisor: 3,
            use_lmp: true,
            lmp_margin_base: 100,
            lmp_margin_depth: 30,
            use_iir: true,
            iir_min_depth: 3,
            iir_min_move: 3,
            iir_reduction: 1,
            use_futility: true,
            futility_min_depth: 3,
            futility_margin: 70,
            use_aspiration: true,
            aspiration_window: 40,
            use_check_extension: true,
            check_extension_max_ply: 24,
            use_quiescence: true,
            qs_see_margin: 0,
            use_delta_pruning: true,
            delta_margin: 80,
            use_razoring: true,
            use_probcut: true,
            use_tactical_safety: true,
            tactical_safety_depth: 12,
            node_limit: 0,
            nps_limit: 0,
            elo_error_scale: 100,
            elo_depth_offset: 1,
            depth_floor: 1,
            depth_ceiling: 64,
            max_depth: 12,
            random_seed: 0,
            contempt: 10,
            draw_score: 0,
        }
    }

    pub fn uci_options() -> Vec<String> {
        vec![
            check("UseTT", true),
            spin("TTReplacement", "spin", 0, 0, 2),
            check("UseKillerMoves", true),
            check("UseHistory", true),
            check("UseMVVLVA", true),
            check("UseSEEOrdering", true),
            check("UsePVS", true),
            check("UseLMR", true),
            spin("LMRMinDepth", "spin", 3, 1, 8),
            spin("LMRMinMove", "spin", 3, 0, 20),
            spin("LMRDivisor", "spin", 3, 1, 20),
            spin("LMRMaxReduction", "spin", 3, 1, 8),
            check("UseNullMove", true),
            spin("NullMoveMinDepth", "spin", 3, 1, 8),
            spin("NullMoveReduction", "spin", 2, 0, 8),
            spin("NullMoveDivisor", "spin", 3, 1, 16),
            check("UseLMP", true),
            spin("LMPMarginBase", "spin", 100, 0, 500),
            spin("LMPMarginDepth", "spin", 30, 0, 200),
            check("UseIIR", true),
            spin("IIRMinDepth", "spin", 3, 1, 8),
            spin("IIRMinMove", "spin", 3, 0, 20),
            spin("IIRReduction", "spin", 1, 1, 3),
            check("UseFutility", true),
            spin("FutilityMinDepth", "spin", 3, 1, 8),
            spin("FutilityMargin", "spin", 70, 0, 500),
            check("UseAspiration", true),
            spin("AspirationWindow", "spin", 40, 10, 1000),
            check("UseCheckExtension", true),
            spin("CheckExtensionMaxPly", "spin", 24, 0, 32),
            check("UseQuiescence", true),
            spin("QuiescenceSEEMargin", "spin", 0, -500, 500),
            check("UseDeltaPruning", true),
            spin("DeltaMargin", "spin", 80, 0, 1000),
            check("UseTacticalSafety", true),
            spin("TacticalSafetyDepth", "spin", 12, 0, 64),
            spin("NodeLimit", "spin", 0, 0, 100_000_000),
            spin("NpsLimit", "spin", 0, 0, 10_000_000),
            spin("EloErrorScale", "spin", 100, 0, 200),
            spin("EloDepthOffset", "spin", 1, -4, 4),
            spin("DepthFloor", "spin", 1, 1, 64),
            spin("DepthCeiling", "spin", 64, 1, 64),
            spin("MaxDepth", "spin", 12, 1, 64),
            spin("RandomSeed", "spin", 0, 0, u32::MAX as u64),
            spin("Contempt", "spin", 10, -500, 500),
            spin("DrawScore", "spin", 0, -100, 100),
        ]
    }

    pub fn set(&mut self, name: &str, value: &str) -> bool {
        match name {
            "usett" => self.use_tt = parse_bool(value),
            "ttreplacement" => {
                if let Some(v) = parse_clamped(value, 0, 2) {
                    self.tt_replacement = v;
                }
            }
            "usekillermoves" | "usekillers" => self.use_killers = parse_bool(value),
            "usehistory" => self.use_history = parse_bool(value),
            "usemvvlva" => self.use_mvv_lva = parse_bool(value),
            "useseeordering" | "useseordering" => self.use_see_order = parse_bool(value),
            "usepvs" => self.use_pvs = parse_bool(value),
            "uselmr" => self.use_lmr = parse_bool(value),
            "lmrmindepth" => {
                if let Some(v) = parse_clamped(value, 1, 8) {
                    self.lmr_min_depth = v;
                }
            }
            "lmrminmove" => {
                if let Some(v) = parse_clamped(value, 0, 20) {
                    self.lmr_min_move = v;
                }
            }
            "lmrdivisor" => {
                if let Some(v) = parse_clamped(value, 1, 20) {
                    self.lmr_divisor = v;
                }
            }
            "lmrmaxreduction" => {
                if let Some(v) = parse_clamped(value, 1, 8) {
                    self.lmr_max_reduction = v;
                }
            }
            "usenullmove" => self.use_null_move = parse_bool(value),
            "nullmovemindepth" | "nullmovedepth" | "nullmovedepthmin" => {
                if let Some(v) = parse_clamped(value, 1, 8) {
                    self.null_min_depth = v;
                }
            }
            "nullmovereduction" | "nullreduction" => {
                if let Some(v) = parse_clamped(value, 0, 8) {
                    self.null_reduction = v;
                }
            }
            "nullmovedivisor" | "nulldivisor" => {
                if let Some(v) = parse_clamped(value, 1, 16) {
                    self.null_divisor = v;
                }
            }
            "uselmp" => self.use_lmp = parse_bool(value),
            "lmpmarginbase" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.lmp_margin_base = v;
                }
            }
            "lmpmargindepth" => {
                if let Some(v) = parse_clamped(value, 0, 200) {
                    self.lmp_margin_depth = v;
                }
            }
            "useiir" => self.use_iir = parse_bool(value),
            "iirmindepth" => {
                if let Some(v) = parse_clamped(value, 1, 8) {
                    self.iir_min_depth = v;
                }
            }
            "iirminmove" => {
                if let Some(v) = parse_clamped(value, 0, 20) {
                    self.iir_min_move = v;
                }
            }
            "iirreduction" => {
                if let Some(v) = parse_clamped(value, 1, 3) {
                    self.iir_reduction = v;
                }
            }
            "usefutility" => self.use_futility = parse_bool(value),
            "futilitydepth" | "futilitymindepth" => {
                if let Some(v) = parse_clamped(value, 1, 8) {
                    self.futility_min_depth = v;
                }
            }
            "futilitymargin" => {
                if let Some(v) = parse_clamped(value, 0, 500) {
                    self.futility_margin = v;
                }
            }
            "useaspiration" => self.use_aspiration = parse_bool(value),
            "aspirationwindow" => {
                if let Some(v) = parse_clamped(value, 10, 1000) {
                    self.aspiration_window = v;
                }
            }
            "usecheckextension" | "checkextension" => self.use_check_extension = parse_bool(value),
            "checkextensionmaxply" => {
                if let Some(v) = parse_clamped(value, 0, 32) {
                    self.check_extension_max_ply = v;
                }
            }
            "usequiescence" => self.use_quiescence = parse_bool(value),
            "quiescenceseemargin" | "qseemargin" => {
                if let Some(v) = parse_clamped(value, -500, 500) {
                    self.qs_see_margin = v;
                }
            }
            "usedeltapruning" => self.use_delta_pruning = parse_bool(value),
            "deltamargin" => {
                if let Some(v) = parse_clamped(value, 0, 1000) {
                    self.delta_margin = v;
                }
            }
            "usetacticalsafety" => self.use_tactical_safety = parse_bool(value),
            "tacticalsafetydelta" | "tacticalsafetydeltap" | "tacticalsafetyply" => {
                if let Some(v) = parse_clamped(value, 1, 64) {
                    self.tactical_safety_depth = v;
                }
            }
            "nodelimit" => {
                if let Some(v) = parse_clamped(value, 0, 100_000_000) {
                    self.node_limit = v;
                }
            }
            "npslimit" => {
                if let Some(v) = parse_clamped(value, 0, 10_000_000) {
                    self.nps_limit = v;
                }
            }
            "eloerrorscale" => {
                if let Some(v) = parse_clamped(value, 0, 200) {
                    self.elo_error_scale = v;
                }
            }
            "elodepthoffset" => {
                if let Some(v) = parse_clamped(value, -4, 4) {
                    self.elo_depth_offset = v;
                }
            }
            "depthfloor" => {
                if let Some(v) = parse_clamped(value, 1, 64) {
                    self.depth_floor = v;
                }
            }
            "depthceiling" => {
                if let Some(v) = parse_clamped(value, 1, 64) {
                    self.depth_ceiling = v;
                }
            }
            "maxdepth" => {
                if let Some(v) = parse_clamped(value, 1, 64) {
                    self.max_depth = v;
                }
            }
            "randomseed" => {
                if let Some(v) = parse_clamped(value, 0, u32::MAX as u64) {
                    self.random_seed = v;
                }
            }
            "tacticalsafetydepth" => {
                if let Some(v) = parse_clamped(value, 0, 64) {
                    self.tactical_safety_depth = v;
                }
            }
            "contempt" => {
                if let Some(v) = parse_clamped(value, -500, 500) {
                    self.contempt = v;
                }
            }
            "drawscore" => {
                if let Some(v) = parse_clamped(value, -100, 100) {
                    self.draw_score = v;
                }
            }
            _ => return false,
        }
        true
    }
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// Paramètres de gestion du temps et du délai « humain ».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeConfig {
    pub move_overhead_ms: u64,
    pub min_think_ms: u64,
    pub max_time_pct: u64,
    pub margin_pct: u64,
    pub margin_min_ms: u64,
    pub increment_pct: u64,
    pub moves_to_go_default: u64,
    pub delay_cap_pct: u64,
    pub delay_numerator: u64,
    pub delay_offset: u64,
    pub delay_min_ms: u64,
    pub delay_max_ms: u64,
}

impl TimeConfig {
    pub const fn new() -> Self {
        Self {
            move_overhead_ms: 50,
            min_think_ms: 10,
            max_time_pct: 40,
            margin_pct: 5,
            margin_min_ms: 25,
            increment_pct: 50,
            moves_to_go_default: 25,
            delay_cap_pct: 40,
            delay_numerator: 2_100_000,
            delay_offset: 700,
            delay_min_ms: 100,
            delay_max_ms: 5_000,
        }
    }

    pub fn uci_options() -> Vec<String> {
        vec![
            spin("MoveOverhead", "spin", 50, 0, 5000),
            spin("MinThinkTime", "spin", 10, 0, 60000),
            spin("MaxTimePct", "spin", 40, 1, 100),
            spin("MarginPct", "spin", 5, 0, 50),
            spin("MarginMinMs", "spin", 25, 0, 5000),
            spin("IncrementPct", "spin", 50, 0, 100),
            spin("MovesToGoDefault", "spin", 25, 1, 60),
            spin("DelayCapPct", "spin", 40, 1, 100),
            spin("DelayNumerator", "spin", 2_100_000, 0, 10_000_000),
            spin("DelayOffset", "spin", 700, 1, 10000),
            spin("DelayMinMs", "spin", 100, 0, 60000),
            spin("DelayMaxMs", "spin", 5000, 0, 60000),
        ]
    }

    pub fn set(&mut self, name: &str, value: &str) -> bool {
        match name {
            "moveoverhead" => {
                if let Some(v) = parse_clamped(value, 0, 5_000) {
                    self.move_overhead_ms = v;
                }
            }
            "minthinktime" => {
                if let Some(v) = parse_clamped(value, 0, 60_000) {
                    self.min_think_ms = v;
                }
            }
            "maxtimepct" => {
                if let Some(v) = parse_clamped(value, 1, 100) {
                    self.max_time_pct = v;
                }
            }
            "marginpct" => {
                if let Some(v) = parse_clamped(value, 0, 50) {
                    self.margin_pct = v;
                }
            }
            "marginminms" => {
                if let Some(v) = parse_clamped(value, 0, 5_000) {
                    self.margin_min_ms = v;
                }
            }
            "incrementpct" => {
                if let Some(v) = parse_clamped(value, 0, 100) {
                    self.increment_pct = v;
                }
            }
            "movestogodefault" => {
                if let Some(v) = parse_clamped(value, 1, 60) {
                    self.moves_to_go_default = v;
                }
            }
            "delaycappct" => {
                if let Some(v) = parse_clamped(value, 1, 100) {
                    self.delay_cap_pct = v;
                }
            }
            "delaynumerator" => {
                if let Some(v) = parse_clamped(value, 0, 10_000_000) {
                    self.delay_numerator = v;
                }
            }
            "delayoffset" => {
                if let Some(v) = parse_clamped(value, 1, 10_000) {
                    self.delay_offset = v;
                }
            }
            "delayminms" => {
                if let Some(v) = parse_clamped(value, 0, 60_000) {
                    self.delay_min_ms = v;
                }
            }
            "delaymaxms" => {
                if let Some(v) = parse_clamped(value, 0, 60_000) {
                    self.delay_max_ms = v;
                }
            }
            _ => return false,
        }
        true
    }

    pub fn delay_ms(&self, elo: u32) -> u64 {
        let divisor = self.delay_offset.max(1) + elo as u64;
        let ms = self.delay_numerator / divisor;
        ms.clamp(self.delay_min_ms, self.delay_max_ms)
    }

    pub fn allocate_time_ms(
        &self,
        movetime: Option<u64>,
        remaining: Option<u64>,
        increment: u64,
        moves_to_go: u64,
    ) -> Option<u64> {
        if let Some(mt) = movetime {
            let overhead = self.move_overhead_ms.min(mt);
            return Some(mt.saturating_sub(overhead).max(1));
        }

        let tr = remaining?;
        if tr == 0 {
            return Some(0);
        }
        let moves_to_go = moves_to_go.clamp(1, 60);
        let base = tr / moves_to_go;
        let inc = increment * self.increment_pct / 100;
        let mut time_for_move = base.saturating_add(inc).max(self.min_think_ms.min(tr));

        let max_time = tr * self.max_time_pct / 100;
        if time_for_move > max_time {
            time_for_move = max_time;
        }

        let margin = (time_for_move * self.margin_pct / 100).max(self.margin_min_ms);
        Some(if time_for_move > margin {
            time_for_move - margin
        } else {
            time_for_move
        })
    }
}

impl Default for TimeConfig {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_announced_option_is_recognized() {
        let mut eval = EvalConfig::new();
        let mut search = SearchConfig::new();
        let mut time = TimeConfig::new();

        let mut count = 0;
        for option in EvalConfig::uci_options()
            .into_iter()
            .chain(SearchConfig::uci_options())
            .chain(TimeConfig::uci_options())
        {
            let mut it = option.split_whitespace();
            assert_eq!(it.next(), Some("option"));
            assert_eq!(it.next(), Some("name"));
            let name = it.next().expect("nom d'option").to_lowercase();
            assert_eq!(it.next(), Some("type"));
            let ty = it.next().expect("type d'option");
            assert_eq!(it.next(), Some("default"));
            let default = it.next().expect("valeur par défaut");

            let recognised = match ty {
                "check" => {
                    let value = if parse_bool(default) { "false" } else { "true" };
                    eval.set(&name, value) || search.set(&name, value) || time.set(&name, value)
                }
                _ => {
                    let recognised =
                        eval.set(&name, default) || search.set(&name, default) || time.set(&name, default);
                    recognised
                }
            };
            assert!(recognised, "option non reconnue: {}", name);
            count += 1;
        }
        assert!(count >= 60, "il devrait y avoir beaucoup d'options, got {}", count);
    }

    #[test]
    fn tactical_safety_depth_zero_is_available_from_uci() {
        let mut search = SearchConfig::new();
        assert!(search.set("tacticalsafetydepth", "0"));
        assert_eq!(search.tactical_safety_depth, 0);
        assert!(search.set("tacticalsafetydepth", "-5"));
        assert_eq!(search.tactical_safety_depth, 0);
    }

    #[test]
    fn time_parameters_change_allocation_and_delay() {
        let mut time = TimeConfig::new();
        assert_eq!(time.delay_ms(200), 2333);
        time.delay_numerator = 4_200_000;
        assert_eq!(time.delay_ms(200), 4666);

        let base = time.allocate_time_ms(None, Some(10_000), 1000, 30).unwrap();
        time.move_overhead_ms = 500;
        let with_overhead = time.allocate_time_ms(Some(2000), None, 0, 30).unwrap();
        assert_eq!(with_overhead, 1500);
        time.max_time_pct = 5;
        let capped = time.allocate_time_ms(None, Some(10_000), 1000, 30).unwrap();
        assert!(capped <= 500);
        assert!(capped < base);
    }
}
