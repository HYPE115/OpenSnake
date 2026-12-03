use crate::board::{Board, Color, Move};
use crate::book::BookConfig;
use crate::config::{parse_bool, TimeConfig};
use crate::engine::evaluate_for;
use crate::move_gen::legal_moves;
use crate::search::{SearchResult, Searcher};
use crate::syzygy::SyzygyConfig;
use crate::sprt::{GameResult, SprtDecision, SprtModel, SprtState};
use crate::{alg_to_square, square_to_alg};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// ELO par défaut : profondeur 6, sans erreurs aléatoires, validé en blitz
/// contre Stockfish skill 0/1 (meilleur compromis que 1500 ou 9999).
const DEFAULT_ELO: u32 = 2000;

/// Protocole UCI (Universal Chess Interface).
/// Cute Chess pilote le moteur via stdin/stdout : `position ...`, `go ...`, puis `bestmove`.
pub struct Uci {
    board: Board,
    searcher: Searcher,
    elo: u32,
    hash_mb: usize,
    threads: usize,
    multipv: usize,
    analyse_mode: bool,
    limit_strength: bool,
    /// Délai minimum avant de jouer (ms). 0 = calculé depuis l'ELO.
    move_delay_ms: u64,
    /// Variation aléatoire ajoutée au délai (plage de temps). 0 = fixe.
    move_delay_jitter_ms: u64,
    /// Tous les réglages de temps avancés (overhead, marges, plafonds...).
    time: TimeConfig,
    /// Afficher une estimation WDL dans les lignes `info`.
    show_wdl: bool,
    /// Afficher les paramètres effectifs au moment du `go`.
    debug: bool,
    /// `Ponder` : chercher en arrière-plan le coup de réponse après avoir joué.
    ponder: bool,
    /// Coup que l'on s'attend à ce que l'adversaire joue (envoyé avec `ponder`).
    ponder_move: Option<Move>,
    /// Chemin vers le répertoire des tablebases Syzygy (`.rtbw` / `.rtbz`).
    syzygy_path: String,
    /// Nombre maximal de pièces pour sonder Syzygy.
    syzygy_probe_pieces: u8,
    /// État du test séquentiel SPRT (comparaison de force entre deux moteurs).
    sprt: SprtState,
    /// Utiliser l'évaluation NNUE (HalfKP) au lieu de l'évaluation classique.
    use_nnue: bool,
    /// Utiliser le modèle de valeur appris par renforcement (`rl.rs`).
    use_rl_eval: bool,
    /// Pourcentage du modèle RL mélangé à l'évaluation classique.
    rl_eval_pct: i32,
    /// Chemin du fichier de poids RL.
    rl_weights_path: String,
    /// Chemin du fichier de poids de sortie NNUE entraînés (`nnue train`).
    nnue_weights_path: String,
    /// Utiliser le modèle de valeur appris par self-play (`selfplay.rs`).
    use_selfplay: bool,
    /// Pourcentage du modèle self-play mélangé à l'évaluation classique.
    selfplay_pct: i32,
    /// Chemin du fichier de poids self-play.
    selfplay_weights_path: String,
    /// Utiliser la tête de politique apprise par auto-jeu (policy head).
    use_selfplay_policy: bool,
    /// Chemin du fichier de poids de la politique.
    selfplay_policy_weights_path: String,
    /// Utiliser le NNUE entièrement entraîné (backprop, `nnue_full.rs`).
    use_nnue_full: bool,
    /// Pourcentage du NNUE full mélangé à l'évaluation classique.
    nnue_full_pct: i32,
    /// Chemin du fichier de poids NNUE full.
    nnue_full_weights_path: String,
    /// Une recherche principale vient de se terminer et on doit encore calculer
    /// le coup ponder / envoyer `bestmove ... ponder ...`.
    expect_ponder: bool,
    /// Livre d'ouvertures intégré (désactivé par défaut).
    book: BookConfig,
    /// Historique UCI depuis `startpos`. `None` si la position vient d'un FEN,
    /// dans ce cas le livre ne s'applique pas.
    book_history: Option<Vec<String>>,
    /// Recherche en cours, pour pouvoir répondre à `stop` / `isready` / `quit`.
    running: Option<RunningSearch>,
    /// Recherche de fond (ponder) en cours, si `Ponder` est activé.
    ponder_search: Option<RunningSearch>,
}

struct RunningSearch {
    result_rx: mpsc::Receiver<SearchResult>,
    abort: Arc<AtomicBool>,
    multipv: usize,
}

fn looks_like_uci_move(s: &str) -> bool {
    (s.len() == 4 || s.len() == 5)
        && s.is_ascii()
        && alg_to_square(&s[0..2]).is_some()
        && alg_to_square(&s[2..4]).is_some()
}

fn parse_uci_move(board: &Board, s: &str) -> Option<Move> {
    if !looks_like_uci_move(s) {
        return None;
    }
    let from = alg_to_square(&s[0..2])?;
    let to = alg_to_square(&s[2..4])?;
    let promotion = match s.as_bytes().get(4) {
        Some(b'q') => Some(crate::board::PieceType::Queen),
        Some(b'r') => Some(crate::board::PieceType::Rook),
        Some(b'b') => Some(crate::board::PieceType::Bishop),
        Some(b'n') => Some(crate::board::PieceType::Knight),
        _ => None,
    };
    let mv = Move::new(from, to, promotion);
    legal_moves(board).contains(&mv).then_some(mv)
}

fn move_to_uci(m: &Move) -> String {
    let promo = match m.promotion {
        Some(crate::board::PieceType::Queen) => "q",
        Some(crate::board::PieceType::Rook) => "r",
        Some(crate::board::PieceType::Bishop) => "b",
        Some(crate::board::PieceType::Knight) => "n",
        _ => "",
    };
    format!("{}{}{}", square_to_alg(m.from), square_to_alg(m.to), promo)
}

/// Choisit le coup que l'on s'attend à ce que l'adversaire joue après notre
/// coup : parmi tous les coups légaux adverses, celui qui donne le meilleur
/// score du point de vue adverse (évaluation statique à un coup de profondeur).
fn select_ponder_move(board: &Board, our_move: &Move) -> Option<Move> {
    let mut next = *board;
    next.make_move(our_move);
    let color = next.turn;
    let mut best_move: Option<Move> = None;
    let mut best_score = f64::NEG_INFINITY;
    for mv in legal_moves(&next) {
        let mut after = next;
        after.make_move(&mv);
        let score = evaluate_for(&after, color);
        if score > best_score {
            best_score = score;
            best_move = Some(mv);
        }
    }
    best_move
}

/// Petit aléa dans `0..=max` pour une plage de temps, basé sur l'horloge.
fn jitter_ms(max: u64) -> u64 {
    if max == 0 {
        return 0;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos() as u64;
    nanos % (max + 1)
}

/// Estimation WDL grossière à partir d'un score en centipions.
/// Sert uniquement à l'option d'affichage `UCI_ShowWDL`.
fn wdl_from_cp(cp: f64) -> (u32, u32, u32) {
    let draw = 0.6 * (-(cp / 200.0).powi(2)).exp();
    let win_prob = 1.0 / (1.0 + 10f64.powf(-cp / 400.0));
    let win = win_prob * (1.0 - draw);
    let loss = (1.0 - win_prob) * (1.0 - draw);
    let pct = |v: f64| -> u32 { (v * 100.0).round().max(0.0) as u32 };
    let w = pct(win);
    let d = pct(draw).max(1);
    let l = pct(loss);
    let total = w + d + l;
    if total == 0 {
        return (34, 32, 34);
    }
    let scale = 100.0 / total as f64;
    let w = (w as f64 * scale).round() as u32;
    let d = ((d as f64 * scale).round() as u32).max(1);
    let l = 100u32.saturating_sub(w + d);
    (w, d, l)
}

/// Budget de réflexion avec horloge : le délai « humain » reste borné par le
/// temps alloué. Sans ça, un ELO faible (~950 ms de délai) jouait près d'une
/// seconde par coup en 5+0.05 et perdait au chrono.
/// Heuristique risk-aware (#5) : en blitz serré, éviter un budget trop petit.
fn clock_budget(
    time: &TimeConfig,
    remaining: u64,
    increment: u64,
    moves_to_go: u64,
    delay: u64,
) -> (u64, u64) {
    let allocated = time
        .allocate_time_ms(None, Some(remaining), increment, moves_to_go)
        .unwrap_or(0);
    // Risk-aware: en blitz serré, ne jamais tomber sous une part raisonnable
    // de l'horloge restante (la marge de sécurité ne doit pas manger tout le
    // temps de réflexion). Le plancher suit MovesToGoDefault.
    let moves = time.moves_to_go_default.max(1);
    let floor = remaining / moves;
    let allocated = if remaining <= 5_000 && allocated < floor {
        floor.min(remaining.saturating_sub(50).max(1))
    } else {
        allocated
    };
    let cap = remaining.saturating_mul(time.delay_cap_pct) / 100;
    let wait = delay.min(cap).min(allocated);
    (allocated, wait)
}

impl Uci {
    pub fn new() -> Self {
        Uci {
            board: Board::new(),
            searcher: Searcher::new(),
            elo: DEFAULT_ELO,
            hash_mb: 64,
            threads: 1,
            multipv: 1,
            analyse_mode: false,
            limit_strength: true,
            move_delay_ms: 0,
            move_delay_jitter_ms: 0,
            time: TimeConfig::new(),
            show_wdl: false,
            debug: false,
            ponder: false,
            ponder_move: None,
            expect_ponder: false,
            syzygy_path: String::new(),
            syzygy_probe_pieces: 6,
            book: BookConfig::new(),
            book_history: Some(Vec::new()),
            running: None,
            ponder_search: None,
            sprt: SprtState::default(),
            use_nnue: false,
            use_rl_eval: false,
            rl_eval_pct: 30,
            rl_weights_path: String::new(),
            nnue_weights_path: String::new(),
            use_selfplay: false,
            selfplay_pct: 30,
            selfplay_weights_path: String::new(),
            use_selfplay_policy: false,
            selfplay_policy_weights_path: String::new(),
            use_nnue_full: false,
            nnue_full_pct: 30,
            nnue_full_weights_path: String::new(),
        }
    }

    pub fn run(&mut self) {
        // Un thread lit stdin en continu : le moteur doit pouvoir traiter
        // `isready`, `stop` et `quit` pendant qu'il cherche (exigence UCI).
        let (line_tx, line_rx) = mpsc::channel::<String>();
        thread::spawn(move || {
            let stdin = io::stdin();
            for line in stdin.lock().lines() {
                match line {
                    Ok(l) => {
                        if line_tx.send(l).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        let stdout = io::stdout();
        let mut out = stdout.lock();

        // UCI : on attend la commande `uci` avant de s'identifier.
        loop {
            let searching = self.running.is_some() || self.ponder_search.is_some();

            if searching {
                // Une recherche (principale et/ou ponder) est en cours : on
                // surveille ses résultats et les commandes entrantes.
                if let Some(task) = self.running.as_ref() {
                    match task.result_rx.recv_timeout(Duration::from_millis(10)) {
                        Ok(result) => {
                            if self.expect_ponder {
                                // La recherche principale vient de se terminer :
                                // calculer le coup ponder, envoyer `bestmove X
                                // ponder Y`, puis lancer la recherche de fond.
                                self.expect_ponder = false;
                                self.running = None;
                                let ponder_mv = result
                                    .best_move
                                    .as_ref()
                                    .and_then(|mv| select_ponder_move(&self.board, mv));
                                self.ponder_move = ponder_mv.clone();
                                self.finish_search(result, &mut out, ponder_mv.as_ref());
                                if self.ponder && ponder_mv.is_some() {
                                    self.start_ponder();
                                }
                            } else {
                                self.finish_search(result, &mut out, None);
                            }
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            self.running = None;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
                if let Some(task) = self.ponder_search.as_ref() {
                    match task.result_rx.recv_timeout(Duration::from_millis(10)) {
                        Ok(_result) => {
                            // Le ponder s'est terminé naturellement (stop) :
                            // aucun `bestmove` n'est envoyé.
                            self.ponder_search = None;
                            self.ponder_move = None;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            self.ponder_search = None;
                            self.ponder_move = None;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }

                match line_rx.recv_timeout(Duration::from_millis(10)) {
                    Ok(line) => {
                        if let UciAction::Quit = self.handle_line(line.trim(), &mut out) {
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match line_rx.recv() {
                    Ok(line) => {
                        if let UciAction::Quit = self.handle_line(line.trim(), &mut out) {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    }

    fn send(&self, out: &mut io::StdoutLock, text: &str) {
        let _ = writeln!(out, "{}", text);
        let _ = out.flush();
    }

    fn send_identification(&self, out: &mut io::StdoutLock) {
        self.send(out, "id name OpenSnake");
        self.send(out, "id author OpenSnake");

        // Options UCI classiques.
        self.send(
            out,
            &format!(
                "option name UCI_Elo type spin default {} min 1 max 9999",
                DEFAULT_ELO
            ),
        );
        self.send(
            out,
            "option name UCI_LimitStrength type check default true",
        );
        self.send(out, "option name Hash type spin default 64 min 1 max 1024");
        self.send(out, "option name Threads type spin default 1 min 1 max 64");
        self.send(out, "option name MultiPV type spin default 1 min 1 max 10");
        self.send(out, "option name UCI_AnalyseMode type check default false");
        self.send(out, "option name MoveDelay type spin default 0 min 0 max 60000");
        self.send(out, "option name MoveDelayJitter type spin default 0 min 0 max 10000");
        self.send(out, "option name UCI_ShowWDL type check default false");
        self.send(out, "option name Debug type check default false");
        self.send(out, "option name Ponder type check default false");
        self.send(out, "option name SyzygyPath type string default ");
        self.send(out, "option name SyzygyProbePieces type spin default 6 min 1 max 10");
        self.send(out, "option name UseNNUE type check default false");
        // Apprentissage par renforcement : modèle de valeur appris sur PGN.
        self.send(out, "option name UseRlEval type check default false");
        self.send(out, "option name RlEvalPct type spin default 30 min 0 max 100");
        self.send(out, "option name RlWeightsPath type string default ");
        // NNUE : poids de sortie entraînés (chargement externe).
        self.send(out, "option name NNUEWeightsPath type string default ");
        // Apprentissage par renforcement from scratch (self-play).
        self.send(out, "option name UseSelfPlay type check default false");
        self.send(out, "option name SelfPlayPct type spin default 30 min 0 max 100");
        self.send(out, "option name SelfPlayWeightsPath type string default ");
        // Tête de politique apprise par auto-jeu (policy head, from scratch).
        self.send(out, "option name UseSelfPlayPolicy type check default false");
        self.send(out, "option name SelfPlayPolicyWeightsPath type string default ");
        // NNUE full : backprop sur les deux couches (w1+b1+w2+b2).
        self.send(out, "option name UseNNUEFull type check default false");
        self.send(out, "option name NNUEFullPct type spin default 30 min 0 max 100");
        self.send(out, "option name NNUEFullWeightsPath type string default ");
        // SPRT : test séquentiel pour comparer la force de deux moteurs.
        self.send(out, "option name SprtElo0 type spin default -5 min -9999 max 9999");
        self.send(out, "option name SprtElo1 type spin default 5 min -9999 max 9999");
        self.send(out, "option name SprtAlpha type spin default 5 min 1 max 100");
        self.send(out, "option name SprtBeta type spin default 10 min 1 max 100");
        self.send(out, "option name SprtModel type string default Elo");
        self.send(out, "option name ClearHash type button");
        self.send(out, "option name ClearHistory type button");
        self.send(out, "option name Reset type button");

        // Options avancées : recherche, évaluation, temps.
        for option in Searcher::uci_options() {
            self.send(out, &option);
        }
        for option in TimeConfig::uci_options() {
            self.send(out, &option);
        }
        for option in BookConfig::uci_options() {
            self.send(out, &option);
        }
        self.send(out, "uciok");
    }

    fn abort_search(&self) {
        if let Some(task) = self.running.as_ref() {
            task.abort.store(true, Ordering::Relaxed);
        }
        if let Some(task) = self.ponder_search.as_ref() {
            task.abort.store(true, Ordering::Relaxed);
        }
    }

    /// Affiche les lignes `info` et envoie le `bestmove`. Si `ponder_move` est
    /// donné, le `bestmove` inclut le suffixe `ponder <coup>`.
    fn finish_search(
        &mut self,
        result: SearchResult,
        out: &mut io::StdoutLock,
        ponder_move: Option<&Move>,
    ) {
        let multipv = self
            .running
            .as_ref()
            .map(|task| task.multipv)
            .unwrap_or(1)
            .max(1);
        self.running = None;

        let lines: Vec<(Move, f64)> = if result.root_scored.is_empty() {
            result
                .best_move
                .map(|mv| vec![(mv, result.best_score)])
                .unwrap_or_default()
        } else {
            result.root_scored.clone()
        };

        let nps = if result.time_ms > 0 {
            result.nodes * 1000 / result.time_ms as u64
        } else {
            0
        };
        for (rank, (mv, score)) in lines.iter().take(multipv).enumerate() {
            self.send(
                out,
                &format!(
                    "info depth {} multipv {} score cp {} nodes {} nps {} time {} pv {}",
                    result.depth,
                    rank + 1,
                    score.round() as i32,
                    result.nodes,
                    nps,
                    result.time_ms,
                    move_to_uci(mv)
                ),
            );
            if self.show_wdl {
                let (w, d, l) = wdl_from_cp(*score);
                self.send(
                    out,
                    &format!(
                        "info depth {} multipv {} wdl {} {} {} pv {}",
                        result.depth,
                        rank + 1,
                        w,
                        d,
                        l,
                        move_to_uci(mv)
                    ),
                );
            }
        }

        // Si `stop` arrive avant qu'une profondeur ne se termine (best_move
        // encore vide), on renvoie tout de même un coup légal au lieu de 0000.
        let fallback = result
            .best_move
            .or_else(|| legal_moves(&self.board).into_iter().next());

        match fallback {
            Some(mv) => {
                if let Some(pm) = ponder_move {
                    self.send(
                        out,
                        &format!(
                            "bestmove {} ponder {}",
                            move_to_uci(&mv),
                            move_to_uci(pm)
                        ),
                    );
                } else {
                    self.send(out, &format!("bestmove {}", move_to_uci(&mv)));
                }
            }
            None => self.send(out, "bestmove 0000"),
        }
    }

    fn handle_line(&mut self, line: &str, out: &mut io::StdoutLock) -> UciAction {
        let mut parts = line.split_whitespace();
        let cmd = match parts.next() {
            Some(c) => c,
            None => return UciAction::None,
        };

        match cmd {
            "uci" => self.send_identification(out),
            "debug" => {
                // `debug on/off` / `debug true` : affiche les paramètres effectifs.
                let value = parts.next().unwrap_or("on");
                self.debug = parse_bool(value) || value.eq_ignore_ascii_case("on");
            }
            "isready" => {
                // Réponse immédiate, même pendant une recherche.
                self.send(out, "readyok");
            }
            "setoption" => self.cmd_setoption(parts),
            "ucinewgame" => {
                self.abort_search();
                // On ne doit plus attendre le résultat de l'ancienne recherche :
                // le board et l'état sont réinitialisés ci-dessous.
                self.running = None;
                self.ponder_search = None;
                self.board = Board::new();
                self.ponder_move = None;
                self.expect_ponder = false;
                // `new_game()` vide TT/heuristiques mais garde tous les paramètres.
                self.searcher.new_game();
                self.searcher.elo = self.elo;
                self.searcher.root_moves = None;
                self.book_history = Some(Vec::new());
            }
            "position" => {
                self.abort_search();
                // On ne doit plus attendre le résultat de l'ancienne recherche :
                // le board va être remplacé par cmd_position.
                self.running = None;
                self.ponder_move = None;
                self.expect_ponder = false;
                self.ponder_search = None;
                self.cmd_position(parts);
            }
            "go" => {
                self.abort_search();
                self.cmd_go(parts, out);
            }
            "stop" => self.abort_search(),
            "ponderhit" => {
                // L'adversaire a joué le coup que l'on attendait : on arrête le
                // ponder (s'il tournait encore) et on relance une recherche
                // bornée sur la position actuelle pour répondre immédiatement.
                self.abort_search();
                self.ponder_search = None;
                self.ponder_move = None;
                self.expect_ponder = false;
                self.cmd_go("go depth 6".split_whitespace(), out);
            }
            "quit" => {
                self.abort_search();
                return UciAction::Quit;
            }
            "sprt" => {
                // Commande d'extension pour le test séquentiel SPRT.
                //   sprt result win|draw|loss  : enregistre une partie
                //   sprt reset                  : réinitialise l'état SPRT
                //   sprt status                 : affiche l'état courant
                let sub = parts.next().unwrap_or("");
                match sub {
                    "result" => {
                        let r = parts.next().unwrap_or("");
                        match r {
                            "win" => self.sprt.add_result(GameResult::Win),
                            "draw" => self.sprt.add_result(GameResult::Draw),
                            "loss" => self.sprt.add_result(GameResult::Loss),
                            _ => {}
                        }
                    }
                    "reset" => self.sprt.reset(),
                    "status" | _ => {
                        let d = self.sprt.decision();
                        self.send(
                            out,
                            &format!(
                                "info string sprt games {} score {:.4} lr {:.4} decision {} elo0 {} elo1 {} alpha {} beta {}",
                                self.sprt.games(),
                                self.sprt.score(),
                                self.sprt.likelihood_ratio(),
                                match d {
                                    SprtDecision::AcceptH0 => "H0",
                                    SprtDecision::AcceptH1 => "H1",
                                    SprtDecision::Continue => "continue",
                                },
                                self.sprt.params.elo0,
                                self.sprt.params.elo1,
                                self.sprt.params.alpha,
                                self.sprt.params.beta,
                            ),
                        );
                    }
                }
            }
            "rl" | "rltrain" => {
                // Apprentissage par renforcement (valeur Monte-Carlo/TD(1)).
                //   rl train <fichier.pgn> [epochs] [lr]
                //   rl status | rl save <fichier> | rl load <fichier> | rl clear
                self.cmd_rl(parts, out);
            }
            "nnue" => {
                let sub = parts.next().unwrap_or("");
                if sub == "full" {
                    self.cmd_nnue_full(parts, out);
                } else {
                    let mut s = sub.to_string();
                    for p in parts {
                        s.push(' ');
                        s.push_str(p);
                    }
                    self.cmd_nnue(s.split_whitespace(), out);
                }
            }
            "selfplay" => {
                // Apprentissage par renforcement from scratch (self-play).
                //   selfplay train [games] [depth] [epochs] [lr]
                //   selfplay play [games] [depth]
                //   selfplay save <fichier> | selfplay load <fichier>
                //   selfplay clear | selfplay status
                self.cmd_selfplay(parts, out);
            }
            _ => {
                // Commande inconnue, ignorée (comme le demande la spec UCI).
            }
        }
        UciAction::None
    }

    fn cmd_position(&mut self, parts: std::str::SplitWhitespace) {
        let mut parts = parts.peekable();
        let first = match parts.next() {
            Some(f) => f,
            None => return,
        };

        match first {
            "startpos" => {
                self.board = Board::new();
                self.book_history = Some(Vec::new());
                self.cmd_moves(&mut parts);
            }
            "fen" => {
                let fen_parts: Vec<String> = parts.by_ref().take(6).map(|s| s.to_string()).collect();
                if fen_parts.len() < 6 {
                    return;
                }
                let fen = fen_parts.join(" ");
                match Board::from_fen(&fen) {
                    Ok(b) => self.board = b,
                    Err(_) => return,
                }
                // Un FEN peut être n'importe où : on ne tente pas le livre.
                self.book_history = None;
                self.cmd_moves(&mut parts);
            }
            _ => {}
        }
    }

    /// Parse la liste de coups après `startpos` / `fen ... moves`.
    fn cmd_moves(&mut self, parts: &mut std::iter::Peekable<std::str::SplitWhitespace>) {
        if parts.peek().map(|s| *s == "moves").unwrap_or(false) {
            parts.next();
        }

        while let Some(mv_str) = parts.next() {
            if mv_str.len() < 4 {
                continue;
            }
            let from_sq = match alg_to_square(&mv_str[0..2]) {
                Some(s) => s,
                None => continue,
            };
            let to_sq = match alg_to_square(&mv_str[2..4]) {
                Some(s) => s,
                None => continue,
            };
            let promotion = if mv_str.len() >= 5 {
                match mv_str.chars().nth(4) {
                    Some('q') => Some(crate::board::PieceType::Queen),
                    Some('r') => Some(crate::board::PieceType::Rook),
                    Some('b') => Some(crate::board::PieceType::Bishop),
                    Some('n') => Some(crate::board::PieceType::Knight),
                    _ => None,
                }
            } else {
                None
            };

            let mv = Move::new(from_sq, to_sq, promotion);
            if legal_moves(&self.board).contains(&mv) {
                self.board.make_move(&mv);
                if let Some(history) = self.book_history.as_mut() {
                    history.push(mv_str.to_lowercase());
                }
            }
        }
    }

    /// Gère les options UCI (ex: `setoption name UCI_Elo value 1500`).
    fn cmd_setoption(&mut self, parts: std::str::SplitWhitespace) {
        let parts: Vec<&str> = parts.collect();
        let Some(name_at) = parts.iter().position(|p| *p == "name") else {
            return;
        };

        let value_at = parts[name_at + 1..]
            .iter()
            .position(|p| *p == "value")
            .map(|offset| name_at + 1 + offset);

        let name_end = value_at.unwrap_or(parts.len());
        let name = parts[name_at + 1..name_end].join(" ").to_lowercase();
        let value = value_at
            .and_then(|at| parts.get(at + 1))
            .copied()
            .unwrap_or("");

        // Boutons : pas de champ `value`.
        match name.as_str() {
            "clearhash" => {
                self.searcher.clear_hash();
                return;
            }
            "clearhistory" => {
                self.searcher.clear_history();
                return;
            }
            "reset" => {
                self.searcher = Searcher::new();
                self.elo = DEFAULT_ELO;
                self.hash_mb = 64;
                self.threads = 1;
                self.multipv = 1;
                self.analyse_mode = false;
                self.limit_strength = true;
                self.ponder = false;
                self.ponder_move = None;
                self.expect_ponder = false;
                self.ponder_search = None;
                self.move_delay_ms = 0;
                self.move_delay_jitter_ms = 0;
                self.time = TimeConfig::new();
                self.show_wdl = false;
                self.debug = false;
                self.syzygy_path = String::new();
                self.syzygy_probe_pieces = 6;
                self.use_nnue = false;
                self.use_rl_eval = false;
                self.rl_eval_pct = 30;
                self.rl_weights_path.clear();
                crate::rl::set_enabled(false);
                crate::rl::set_blend_pct(30);
                crate::rl::clear_model();
                self.nnue_weights_path.clear();
                crate::nnue::clear_custom_w2();
                self.use_selfplay = false;
                self.selfplay_pct = 30;
                self.selfplay_weights_path.clear();
                crate::selfplay::set_enabled(false);
                crate::selfplay::set_blend_pct(30);
                crate::selfplay::clear_model();
                self.use_selfplay_policy = false;
                self.selfplay_policy_weights_path.clear();
                crate::selfplay_policy::set_enabled(false);
                crate::selfplay_policy::clear_model();
                self.use_nnue_full = false;
                self.nnue_full_pct = 30;
                self.nnue_full_weights_path.clear();
                crate::nnue_full::set_enabled(false);
                crate::nnue_full::set_blend_pct(30);
                crate::nnue_full::clear_model();
                self.sprt.reset();
                self.book = BookConfig::new();
                self.book_history = Some(Vec::new());
                self.searcher.elo = self.elo;
                self.searcher.set_hash_mb(self.hash_mb);
                return;
            }
            _ => {}
        }

        // Options avancées : recherche, évaluation et temps.
        // On accepte `EvalMobility`, `eval_mobility` et `eval-mobility`.
        let key = name.replace('_', "").replace('-', "");
        if self.book.set(&key, value)
            || self.searcher.set_param(&key, value)
            || self.time.set(&key, value)
        {
            return;
        }

        match name.as_str() {
            "elo" | "uci_elo" => {
                if let Ok(v) = value.parse::<u32>() {
                    self.elo = v.clamp(1, 9999);
                    self.searcher.elo = self.elo;
                }
            }
            "uci_limitstrength" => self.limit_strength = parse_bool(value),
            "hash" => {
                if let Ok(v) = value.parse::<usize>() {
                    self.hash_mb = v.clamp(1, 1024);
                    self.searcher.set_hash_mb(self.hash_mb);
                }
            }
            "multipv" => {
                if let Ok(v) = value.parse::<usize>() {
                    self.multipv = v.clamp(1, 10);
                }
            }
            "uci_analysemode" => self.analyse_mode = parse_bool(value),
            "uci_showwdl" => self.show_wdl = parse_bool(value),
            "debug" => self.debug = parse_bool(value),
            "movedelay" | "delay" | "thinktime" => {
                if let Ok(v) = value.parse::<u64>() {
                    self.move_delay_ms = v.min(60_000);
                }
            }
            "movedelayjitter" | "delayjitter" | "thinktimejitter" => {
                if let Ok(v) = value.parse::<u64>() {
                    self.move_delay_jitter_ms = v.min(10_000);
                }
            }
            // Recherche parallèle : chaque thread explore un bloc des coups
            // racine et partage la TT. 1 = comportement historique.
            "threads" => {
                if let Ok(v) = value.parse::<usize>() {
                    self.threads = v.clamp(1, 64);
                }
            }
            "ponder" => self.ponder = parse_bool(value),
            "syzygypath" => {
                self.syzygy_path = value.to_string();
            }
            "syzygyprobepieces" => {
                if let Ok(v) = value.parse::<u8>() {
                    self.syzygy_probe_pieces = v.clamp(1, 10);
                }
            }
            "usennue" => self.use_nnue = parse_bool(value),
            // Apprentissage par renforcement : modèle de valeur appris.
            "userleval" => {
                self.use_rl_eval = parse_bool(value);
                crate::rl::set_enabled(self.use_rl_eval);
            }
            "rlevalpct" => {
                if let Ok(v) = value.parse::<i32>() {
                    self.rl_eval_pct = v.clamp(0, 100);
                    crate::rl::set_blend_pct(self.rl_eval_pct);
                }
            }
            "rlweightspath" => {
                self.rl_weights_path = value.to_string();
                if !value.is_empty() {
                    let _ = crate::rl::load_model(value);
                }
            }
            // NNUE : charger des poids de sortie entraînés.
            "nnueweightspath" => {
                self.nnue_weights_path = value.to_string();
                if !value.is_empty() {
                    if let Ok(text) = std::fs::read_to_string(&value) {
                        let _ = crate::nnue::load_w2_from_text(&text);
                    }
                } else {
                    crate::nnue::clear_custom_w2();
                }
            }
            // Self-play : charger des poids de valeur entraînés.
            "selfplayweightspath" => {
                self.selfplay_weights_path = value.to_string();
                if !value.is_empty() {
                    let _ = crate::selfplay::load_model(value);
                } else {
                    crate::selfplay::clear_model();
                }
            }
            "usennuefull" => {
                self.use_nnue_full = parse_bool(value);
                crate::nnue_full::set_enabled(self.use_nnue_full);
            }
            "nnuefullpct" => {
                if let Ok(v) = value.parse::<i32>() {
                    self.nnue_full_pct = v.clamp(0, 100);
                    crate::nnue_full::set_blend_pct(self.nnue_full_pct);
                }
            }
            "nnuefullweightspath" => {
                self.nnue_full_weights_path = value.to_string();
                if !value.is_empty() {
                    let _ = crate::nnue_full::load_model(value);
                } else {
                    crate::nnue_full::clear_model();
                }
            }
            "useselfplay" => {
                self.use_selfplay = parse_bool(value);
                crate::selfplay::set_enabled(self.use_selfplay);
            }
            "selfplaypct" => {
                if let Ok(v) = value.parse::<i32>() {
                    self.selfplay_pct = v.clamp(0, 100);
                    crate::selfplay::set_blend_pct(self.selfplay_pct);
                }
            }
            "usesselfplaypolicy" => {
                self.use_selfplay_policy = parse_bool(value);
                crate::selfplay_policy::set_enabled(self.use_selfplay_policy);
            }
            "selfplaypolicyweightspath" => {
                self.selfplay_policy_weights_path = value.to_string();
                if !value.is_empty() {
                    let _ = crate::selfplay_policy::load_model(value);
                } else {
                    crate::selfplay_policy::clear_model();
                }
            }
            // SPRT : test séquentiel pour comparer la force de deux moteurs.
            "sprtelo0" => {
                if let Ok(v) = value.parse::<f64>() {
                    let p = self.sprt.params;
                    self.sprt.update_params(v, p.elo1, p.alpha, p.beta);
                }
            }
            "sprtelo1" => {
                if let Ok(v) = value.parse::<f64>() {
                    let p = self.sprt.params;
                    self.sprt.update_params(p.elo0, v, p.alpha, p.beta);
                }
            }
            "sprtalpha" => {
                if let Ok(v) = value.parse::<f64>() {
                    let p = self.sprt.params;
                    self.sprt.update_params(p.elo0, p.elo1, v / 100.0, p.beta);
                }
            }
            "sprtbeta" => {
                if let Ok(v) = value.parse::<f64>() {
                    let p = self.sprt.params;
                    self.sprt.update_params(p.elo0, p.elo1, p.alpha, v / 100.0);
                }
            }
            "sprtmodel" => {
                self.sprt.params.model = if value.eq_ignore_ascii_case("elo") {
                    SprtModel::Elo
                } else {
                    SprtModel::Elo
                };
            }
            _ => {}
        }
    }

    /// Commandes d'apprentissage par renforcement : `rl train|status|save|load|clear`.
    fn cmd_rl(&mut self, mut parts: std::str::SplitWhitespace, out: &mut io::StdoutLock) {
        let sub = parts.next().unwrap_or("status");
        match sub {
            "train" => {
                let path = match parts.next() {
                    Some(p) if !p.is_empty() => p,
                    _ => {
                        self.send(
                            out,
                            "info string rl usage: rl train <fichier.pgn> [epochs] [learning_rate]",
                        );
                        return;
                    }
                };
                let epochs = parts
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(300)
                    .clamp(1, 10_000);
                let lr = parts
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(0.005);
                self.send(
                    out,
                    &format!(
                        "info string rl training {} epochs {} lr {:.4} (Monte-Carlo/TD(1) value learning)",
                        path, epochs, lr
                    ),
                );
                let cfg = crate::rl::RlTrainConfig {
                    epochs,
                    learning_rate: lr,
                    l2: 1e-4,
                };
                match crate::rl::train_from_pgn(path, cfg) {
                    Ok((model, stats, report)) => {
                        let loss = report.final_loss;
                        crate::rl::install_model(model);
                        self.send(
                            out,
                            &format!(
                                "info string rl done games {} parsed {} positions {} moves {} loss {:.6} errors {} skipped_tokens {}",
                                stats.games,
                                stats.parsed_games,
                                report.positions,
                                stats.moves,
                                loss,
                                stats.error_count,
                                stats.skipped_tokens
                            ),
                        );
                        for err in stats.errors.iter().take(3) {
                            self.send(out, &format!("info string rl parse warning: {}", err));
                        }
                        self.rl_weights_path.clear();
                        self.send(
                            out,
                            "info string rl model loaded; use setoption name UseRlEval value true and RlEvalPct to enable it",
                        );
                    }
                    Err(err) => self.send(out, &format!("info string rl error: {}", err)),
                }
            }
            "status" => match crate::rl::model_summary() {
                Some((games, positions, loss)) => self.send(
                    out,
                    &format!(
                        "info string rl model games {} positions {} loss {:.6} enabled {} pct {} path {}",
                        games,
                        positions,
                        loss,
                        crate::rl::enabled(),
                        crate::rl::blend_pct(),
                        if self.rl_weights_path.is_empty() {
                            "<memory>"
                        } else {
                            &self.rl_weights_path
                        }
                    ),
                ),
                None => self.send(
                    out,
                    &format!(
                        "info string rl model none enabled {} pct {} path {}",
                        crate::rl::enabled(),
                        crate::rl::blend_pct(),
                        if self.rl_weights_path.is_empty() {
                            "<none>"
                        } else {
                            &self.rl_weights_path
                        }
                    ),
                ),
            },
            "save" => {
                let path = parts.next().unwrap_or("");
                if path.is_empty() {
                    self.send(out, "info string rl usage: rl save <fichier>");
                    return;
                }
                match crate::rl::save_model(path) {
                    Ok(()) => {
                        self.rl_weights_path = path.to_string();
                        self.send(out, &format!("info string rl saved {}", path));
                    }
                    Err(err) => self.send(out, &format!("info string rl error: {}", err)),
                }
            }
            "load" => {
                let path = parts.next().unwrap_or("");
                if path.is_empty() {
                    self.send(out, "info string rl usage: rl load <fichier>");
                    return;
                }
                match crate::rl::load_model(path) {
                    Ok(()) => {
                        self.rl_weights_path = path.to_string();
                        self.send(out, &format!("info string rl loaded {}", path));
                    }
                    Err(err) => self.send(out, &format!("info string rl error: {}", err)),
                }
            }
            "clear" => {
                crate::rl::clear_model();
                self.rl_weights_path.clear();
                self.send(out, "info string rl model cleared");
            }
            _ => self.send(
                out,
                "info string rl usage: rl train <pgn> [epochs] [lr] | rl status | rl save <f> | rl load <f> | rl clear",
            ),
        }
    }

    /// Commandes NNUE : `nnue train|load|clear|status`.
    fn cmd_nnue(&mut self, mut parts: std::str::SplitWhitespace, out: &mut io::StdoutLock) {
        let sub = parts.next().unwrap_or("status");
        match sub {
            "train" => {
                let path = match parts.next() {
                    Some(p) if !p.is_empty() => p,
                    _ => {
                        self.send(
                            out,
                            "info string nnue usage: nnue train <fichier.pgn> [epochs] [learning_rate]",
                        );
                        return;
                    }
                };
                let epochs = parts
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(300)
                    .clamp(1, 10_000);
                let lr = parts
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(0.005);
                self.send(
                    out,
                    &format!(
                        "info string nnue training {} epochs {} lr {:.4} (pure Rust, couche de sortie seulement)",
                        path, epochs, lr
                    ),
                );
                match crate::nnue_train::train_nnue_output(path, epochs, lr) {
                    Ok((games_count, positions, loss)) => {
                        self.send(
                            out,
                            &format!(
                                "info string nnue done games {} positions {} loss {:.6}",
                                games_count, positions, loss
                            ),
                        );
                        self.send(out, "info string nnue weights saved in nnue_w2_trained.txt");
                        self.send(
                            out,
                            "info string nnue load avec : setoption name NNUEWeightsPath value nnue_w2_trained.txt",
                        );
                    }
                    Err(err) => self.send(out, &format!("info string nnue error: {}", err)),
                }
            }
            "load" => {
                let path = parts.next().unwrap_or("");
                if path.is_empty() {
                    self.send(out, "info string nnue usage: nnue load <fichier>");
                    return;
                }
                let text = match std::fs::read_to_string(path) {
                    Ok(t) => t,
                    Err(e) => {
                        self.send(out, &format!("info string nnue error: {}", e));
                        return;
                    }
                };
                match crate::nnue::load_w2_from_text(&text) {
                    Ok(()) => {
                        self.nnue_weights_path = path.to_string();
                        self.send(out, &format!("info string nnue weights loaded: {}", path));
                    }
                    Err(err) => self.send(out, &format!("info string nnue error: {}", err)),
                }
            }
            "clear" => {
                crate::nnue::clear_custom_w2();
                self.nnue_weights_path.clear();
                self.send(out, "info string nnue weights cleared");
            }
            "status" => {
                let has_custom = crate::nnue::has_custom_w2();
                self.send(
                    out,
                    &format!(
                        "info string nnue use_nnue {} custom_weights {} path {}",
                        self.use_nnue,
                        has_custom,
                        if self.nnue_weights_path.is_empty() {
                            "<none>"
                        } else {
                            &self.nnue_weights_path
                        }
                    ),
                );
            }
            _ => self.send(
                out,
                "info string nnue usage: nnue train <pgn> [epochs] [lr] | nnue load <f> | nnue clear | nnue status",
            ),
        }
    }

    /// Commandes NNUE full : `nnue full train|load|clear|status`.
    fn cmd_nnue_full(&mut self, mut parts: std::str::SplitWhitespace, out: &mut io::StdoutLock) {
        let sub = parts.next().unwrap_or("status");
        match sub {
            "train" => {
                // `nnue full train [games] [depth] [epochs] [lr]` : l'apprentissage
                // se base sur des parties de self-play (pas de PGN). Les tokens
                // non numériques sont ignorés, donc `nnue full train 20 3 50` ou un
                // argument parasite de chemin ne décalent pas les réglages.
                let nums: Vec<f64> = parts
                    .filter_map(|s| s.parse::<f64>().ok())
                    .collect();
                let get = |i: usize, dflt: f64| -> f64 { nums.get(i).copied().unwrap_or(dflt) };
                let games = get(0, 50.0).clamp(1.0, 500.0) as u32;
                let depth = get(1, 3.0).clamp(1.0, 6.0) as u32;
                let epochs = get(2, 100.0).clamp(1.0, 10_000.0) as usize;
                let lr = get(3, 0.05).clamp(0.0001, 10.0);
                self.send(
                    out,
                    &format!(
                        "info string nnue full training games={} depth={} epochs={} lr={:.4} (backprop both layers, pure Rust)",
                        games, depth, epochs, lr
                    ),
                );
                let cfg = crate::nnue_full::FullTrainConfig {
                    games,
                    depth,
                    epochs,
                    lr: lr as f32,
                    l2: 1e-4,
                };
                let (model, report) = crate::nnue_full::train_full(cfg);
                self.send(
                    out,
                    &format!(
                        "info string nnue full done games {} positions {} loss {:.6}",
                        report.games, report.positions, report.final_loss
                    ),
                );
                match crate::nnue_full::save("nnue_full_weights.bin", &model) {
                    Ok(()) => {
                        crate::nnue_full::install_model(model);
                        self.send(out, "info string nnue full weights saved to nnue_full_weights.bin");
                    }
                    Err(e) => self.send(out, &format!("info string nnue full save error: {}", e)),
                }
                self.send(
                    out,
                    "info string nnue full training complete : setoption name UseNNUEFull value true",
                );
            }
            "load" => {
                let path = parts.next().unwrap_or("");
                if path.is_empty() {
                    self.send(out, "info string nnue full usage: nnue full load <fichier>");
                    return;
                }
                match crate::nnue_full::load_model(path) {
                    Ok(()) => {
                        self.nnue_full_weights_path = path.to_string();
                        self.send(out, &format!("info string nnue full weights loaded: {}", path));
                    }
                    Err(err) => self.send(out, &format!("info string nnue full error: {}", err)),
                }
            }
            "clear" => {
                crate::nnue_full::clear_model();
                self.nnue_full_weights_path.clear();
                self.send(out, "info string nnue full weights cleared");
            }
            "status" => {
                let has = crate::nnue_full::has_model();
                self.send(
                    out,
                    &format!(
                        "info string nnue full use_nnue_full {} custom_weights {} path {}",
                        crate::nnue_full::enabled(),
                        has,
                        if self.nnue_full_weights_path.is_empty() {
                            "<none>"
                        } else {
                            &self.nnue_full_weights_path
                        }
                    ),
                );
            }
            _ => self.send(
                out,
                "info string nnue full usage: nnue full train [games] [depth] [epochs] [lr] | nnue full load <f> | nnue full clear | nnue full status",
            ),
        }
    }

    /// Commandes self-play : `selfplay train|play|save|load|clear|status`.
    fn cmd_selfplay(&mut self, mut parts: std::str::SplitWhitespace, out: &mut io::StdoutLock) {
        let sub = parts.next().unwrap_or("status");
        match sub {
            "train" => {
                let nums: Vec<f64> = parts
                    .filter_map(|s| s.parse::<f64>().ok())
                    .collect();
                let get = |i: usize, dflt: f64| -> f64 { nums.get(i).copied().unwrap_or(dflt) };
                let games = get(0, 50.0).clamp(1.0, 500.0) as u32;
                let depth = get(1, 3.0).clamp(1.0, 6.0) as u32;
                let epochs = get(2, 100.0).clamp(1.0, 10_000.0) as usize;
                let lr = get(3, 0.05).clamp(0.0001, 10.0);
                self.send(
                    out,
                    &format!(
                        "info string selfplay training games={} depth={} epochs={} lr={:.4} (self-play from scratch, pure Rust)",
                        games, depth, epochs, lr
                    ),
                );
                let cfg = crate::selfplay::SelfPlayTrainConfig {
                    games,
                    depth,
                    max_plies: 200,
                    epochs,
                    learning_rate: lr,
                    l2: 1e-4,
                };
                let (model, report) = crate::selfplay::train_selfplay(cfg);
                crate::selfplay::install_model(model);
                self.send(
                    out,
                    &format!(
                        "info string selfplay done games {} positions {} loss {:.6}",
                        report.games, report.positions, report.final_loss
                    ),
                );
                match crate::selfplay::save_model("selfplay_weights.txt") {
                    Ok(()) => self.send(out, "info string selfplay model saved to selfplay_weights.txt"),
                    Err(e) => self.send(out, &format!("info string selfplay save error: {}", e)),
                }
                self.send(
                    out,
                    "info string selfplay training complete : setoption name UseSelfPlay value true",
                );
            }
            "play" => {
                let games = parts
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(10)
                    .clamp(1, 100);
                let depth = parts
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(3)
                    .clamp(1, 6);
                self.send(
                    out,
                    &format!(
                        "info string selfplay play {} games depth {} (self-play from scratch)",
                        games, depth
                    ),
                );
                for g in 0..games {
                    let (steps, outcome) = crate::selfplay::play_selfplay_game(depth, 200);
                    self.send(
                        out,
                        &format!(
                            "info string selfplay game {} plies={} result={:?}",
                            g + 1,
                            steps.len(),
                            outcome
                        ),
                    );
                }
            }
            "save" => {
                let path = parts.next().unwrap_or("selfplay_weights.txt");
                match crate::selfplay::save_model(path) {
                    Ok(()) => {
                        self.selfplay_weights_path = path.to_string();
                        self.send(out, &format!("info string selfplay saved {}", path));
                    }
                    Err(err) => self.send(out, &format!("info string selfplay error: {}", err)),
                }
            }
            "load" => {
                let path = parts.next().unwrap_or("");
                if path.is_empty() {
                    self.send(out, "info string selfplay usage: selfplay load <fichier>");
                    return;
                }
                match crate::selfplay::load_model(path) {
                    Ok(()) => {
                        self.selfplay_weights_path = path.to_string();
                        self.send(out, &format!("info string selfplay loaded {}", path));
                    }
                    Err(err) => self.send(out, &format!("info string selfplay error: {}", err)),
                }
            }
            "clear" => {
                crate::selfplay::clear_model();
                self.selfplay_weights_path.clear();
                self.send(out, "info string selfplay model cleared");
            }
            "status" => match crate::selfplay::model_summary() {
                Some((games, positions, loss)) => self.send(
                    out,
                    &format!(
                        "info string selfplay model games {} positions {} loss {:.6} enabled {} pct {} path {}",
                        games,
                        positions,
                        loss,
                        crate::selfplay::enabled(),
                        crate::selfplay::blend_pct(),
                        if self.selfplay_weights_path.is_empty() {
                            "<none>"
                        } else {
                            &self.selfplay_weights_path
                        }
                    ),
                ),
                None => self.send(
                    out,
                    &format!(
                        "info string selfplay model none enabled {} pct {} path {}",
                        crate::selfplay::enabled(),
                        crate::selfplay::blend_pct(),
                        if self.selfplay_weights_path.is_empty() {
                            "<none>"
                        } else {
                            &self.selfplay_weights_path
                        }
                    ),
                ),
            },
            "policy" => {
                let sub = parts.next().unwrap_or("status");
                match sub {
                    "train" => {
                        let nums: Vec<f64> = parts.filter_map(|s| s.parse::<f64>().ok()).collect();
                        let get = |i: usize, dflt: f64| -> f64 { nums.get(i).copied().unwrap_or(dflt) };
                        let games = get(0, 50.0).clamp(1.0, 500.0) as u32;
                        let depth = get(1, 2.0).clamp(1.0, 6.0) as u32;
                        let epochs = get(2, 100.0).clamp(1.0, 10_000.0) as usize;
                        let lr = get(3, 0.05).clamp(0.0001, 10.0);
                        self.send(out, &format!("info string selfplay policy training games={} depth={} epochs={} lr={:.4}", games, depth, epochs, lr));
                        let cfg = crate::selfplay_policy::PolicyTrainConfig { games, depth, max_plies: 150, epochs, learning_rate: lr, l2: 1e-4 };
                        let (model, report) = crate::selfplay_policy::train_policy(cfg);
                        crate::selfplay_policy::install_model(model);
                        self.send(out, &format!("info string selfplay policy done games {} positions {} loss {:.6}", report.games, report.positions, report.final_loss));
                        match crate::selfplay_policy::save_model("selfplay_policy_weights.txt") {
                            Ok(()) => self.send(out, "info string selfplay policy weights saved to selfplay_policy_weights.txt"),
                            Err(e) => self.send(out, &format!("info string selfplay policy save error: {}", e)),
                        }
                        self.send(out, "info string selfplay policy training complete : setoption name UseSelfPlayPolicy value true");
                    }
                    "save" => {
                        let path = parts.next().unwrap_or("selfplay_policy_weights.txt");
                        match crate::selfplay_policy::save_model(path) {
                            Ok(()) => { self.selfplay_policy_weights_path = path.to_string(); self.send(out, &format!("info string selfplay policy saved {}", path)); }
                            Err(err) => self.send(out, &format!("info string selfplay policy error: {}", err)),
                        }
                    }
                    "load" => {
                        let path = parts.next().unwrap_or("");
                        if path.is_empty() { self.send(out, "info string selfplay policy usage: selfplay policy load <fichier>"); return; }
                        match crate::selfplay_policy::load_model(path) {
                            Ok(()) => { self.selfplay_policy_weights_path = path.to_string(); self.send(out, &format!("info string selfplay policy loaded {}", path)); }
                            Err(err) => self.send(out, &format!("info string selfplay policy error: {}", err)),
                        }
                    }
                    "clear" => { crate::selfplay_policy::clear_model(); self.selfplay_policy_weights_path.clear(); self.send(out, "info string selfplay policy model cleared"); }
                    "status" => match crate::selfplay_policy::model_summary() {
                        Some((games, positions, loss)) => self.send(out, &format!("info string selfplay policy model games {} positions {} loss {:.6} enabled {} path {}", games, positions, loss, crate::selfplay_policy::enabled(), if self.selfplay_policy_weights_path.is_empty() { "<none>" } else { &self.selfplay_policy_weights_path })),
                        None => self.send(out, &format!("info string selfplay policy model none enabled {} path {}", crate::selfplay_policy::enabled(), if self.selfplay_policy_weights_path.is_empty() { "<none>" } else { &self.selfplay_policy_weights_path })),
                    },
                    _ => self.send(out, "info string selfplay policy usage: selfplay policy train [games] [depth] [epochs] [lr] | selfplay policy save <f> | selfplay policy load <f> | selfplay policy clear | selfplay policy status"),
                }
            }
            _ => self.send(
                out,
                "info string selfplay usage: selfplay train [games] [depth] [epochs] [lr] | selfplay play [games] [depth] | selfplay save <f> | selfplay load <f> | selfplay clear | selfplay status | selfplay policy train|save|load|clear|status",
            ),
        }
    }

    fn cmd_go(&mut self, parts: std::str::SplitWhitespace, out: &mut io::StdoutLock) {
        let parts: Vec<&str> = parts.collect();

        let mut depth: Option<u32> = None;
        let mut multipv = self.multipv;
        let mut time_remaining: Option<u64> = None;
        let mut increment: u64 = 0;
        let mut movetime: Option<u64> = None;
        let mut moves_to_go: u64 = self.time.moves_to_go_default;
        let mut node_limit: Option<u64> = None;
        let mut searchmoves: Vec<&str> = Vec::new();
        let mut infinite = false;
        let mut ponder = false;

        let mut i = 0;
        while i < parts.len() {
            match parts[i] {
                "depth" => {
                    if let Some(d) = parts.get(i + 1).and_then(|s| s.parse().ok()) {
                        depth = Some(d);
                    }
                    i += 2;
                }
                "wtime" => {
                    if self.board.turn == Color::White {
                        time_remaining = parts.get(i + 1).and_then(|s| s.parse().ok());
                    }
                    i += 2;
                }
                "btime" => {
                    if self.board.turn == Color::Black {
                        time_remaining = parts.get(i + 1).and_then(|s| s.parse().ok());
                    }
                    i += 2;
                }
                "winc" => {
                    if self.board.turn == Color::White {
                        increment = parts.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(0);
                    }
                    i += 2;
                }
                "binc" => {
                    if self.board.turn == Color::Black {
                        increment = parts.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(0);
                    }
                    i += 2;
                }
                "movetime" => {
                    movetime = parts.get(i + 1).and_then(|s| s.parse().ok());
                    i += 2;
                }
                "movestogo" => {
                    moves_to_go = parts.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(30);
                    i += 2;
                }
                "multipv" => {
                    if let Some(n) = parts.get(i + 1).and_then(|s| s.parse::<usize>().ok()) {
                        multipv = n.clamp(1, 10);
                    }
                    i += 2;
                }
                "infinite" => {
                    infinite = true;
                    i += 1;
                }
                "nodes" => {
                    node_limit = parts.get(i + 1).and_then(|s| s.parse().ok());
                    i += 2;
                }
                "searchmoves" => {
                    i += 1;
                    while i < parts.len() && looks_like_uci_move(parts[i]) {
                        searchmoves.push(parts[i]);
                        i += 1;
                    }
                }
                "ponder" => {
                    ponder = true;
                    i += 1;
                }
                // `mate` : ignoré sans casser le parser.
                _ => i += 1,
            }
        }

        // Le ponder n'a de sens que si l'option UCI `Ponder` est activée.
        if ponder && self.ponder {
            self.expect_ponder = true;
        }

        if legal_moves(&self.board).is_empty() {
            self.send(out, "bestmove 0000");
            return;
        }

        let mut searcher = self.searcher.clone();
        searcher.stop = false;
        searcher.threads = self.threads;
        searcher.multi_pv = multipv;
        if let Some(n) = node_limit {
            searcher.cfg.node_limit = n;
        }
        let allowed_moves: Option<Vec<Move>> = if searchmoves.is_empty() {
            None
        } else {
            let moves: Vec<Move> = searchmoves
                .iter()
                .filter_map(|s| parse_uci_move(&self.board, s))
                .collect();
            if moves.is_empty() {
                None
            } else {
                Some(moves)
            }
        };
        if let Some(ref allowed) = allowed_moves {
            searcher.set_root_moves(allowed.clone());
        }

        if self.analyse_mode || infinite {
            searcher.elo = 9999;
        } else if self.limit_strength {
            searcher.elo = self.elo;
        } else {
            searcher.elo = 9999;
        }

        // Pour `go infinite`, on ne force aucune profondeur : le moteur cherche
        // jusqu'à ce que `stop` arrive (via should_stop()). Forcer une grande
        // profondeur rendrait le moteur non réactif à `stop`.
        searcher.forced_depth = if infinite {
            None
        } else {
            depth
        };

        // Tablebases Syzygy : activer si un chemin est configuré.
        if !self.syzygy_path.is_empty() {
            searcher.syzygy = Some(crate::syzygy::SyzygyTable::new(SyzygyConfig {
                path: PathBuf::from(&self.syzygy_path),
                probe_pieces: self.syzygy_probe_pieces,
            }));
        }

        // NNUE : activer l'évaluation par réseau de neuraux (HalfKP).
        searcher.use_nnue = self.use_nnue;

        // Délai de réflexion : dérivé de l'ELO par défaut, ou fixé par MoveDelay
        // (0 = auto). MoveDelayJitter ajoute une plage aléatoire au délai.
        let base_delay = if self.move_delay_ms == 0 {
            self.time.delay_ms(searcher.elo)
        } else {
            self.move_delay_ms
        };
        let delay = base_delay.saturating_add(jitter_ms(self.move_delay_jitter_ms));

        let (limit, min_wait) = if infinite || self.analyse_mode {
            // Analyse / `go infinite` : on attend la commande `stop`, pas de délai.
            (None, None)
        } else if movetime.is_some() {
            // `movetime` explicite : on ne dépasse jamais le budget demandé.
            let budget = self
                .time
                .allocate_time_ms(movetime, None, 0, moves_to_go)
                .unwrap_or(0);
            (Some(budget), Some(delay.min(budget)))
        } else if let Some(remaining) = time_remaining {
            let (allocated, wait) =
                clock_budget(&self.time, remaining, increment, moves_to_go, delay);
            (Some(allocated), Some(wait))
        } else {
            // `go depth X` sans temps : on applique juste le délai.
            (None, Some(delay))
        };
        searcher.min_time_ms = min_wait;

        if self.debug {
            self.send(
                out,
                &format!(
                    "info string elo {} threads {} simd {} depth {:?} floor {} ceiling {} delay {} ms limit {:?} tt {} lmr {} null {} pvs {} quiesce {} nodes_limit {} sprt_games {} sprt_score {:.4} sprt_lr {:.4} sprt_decision {}",
                    searcher.elo,
                    searcher.threads,
                    crate::simd::backend(),
                    searcher.forced_depth,
                    searcher.cfg.depth_floor,
                    searcher.cfg.depth_ceiling,
                    delay,
                    limit,
                    searcher.cfg.use_tt,
                    self.sprt.games(),
                    self.sprt.score(),
                    self.sprt.likelihood_ratio(),
                    match self.sprt.decision() {
                        SprtDecision::AcceptH0 => "H0",
                        SprtDecision::AcceptH1 => "H1",
                        SprtDecision::Continue => "continue",
                    },
                    searcher.cfg.use_lmr,
                    searcher.cfg.use_null_move,
                    searcher.cfg.use_pvs,
                    searcher.cfg.use_quiescence,
                    searcher.cfg.node_limit,
                ),
            );
        }

        let abort = Arc::new(AtomicBool::new(false));
        let (result_tx, result_rx) = mpsc::channel::<SearchResult>();

        // Livre d'ouvertures : seulement en partie (pas en analyse, ni pour un
        // `go depth` / `go nodes` explicite), et seulement sur une position
        // atteinte depuis `startpos`. Le délai « humain » reste respecté.
        let book_move = if !infinite
            && !self.analyse_mode
            && depth.is_none()
            && node_limit.is_none()
            && multipv == 1
        {
            self.book_history
                .as_deref()
                .and_then(|history| {
                    self.book
                        .probe(history, self.searcher.cfg.random_seed)
                })
                .and_then(|uci| parse_uci_move(&self.board, &uci))
                .filter(|mv| {
                    allowed_moves
                        .as_ref()
                        .map(|allowed| allowed.contains(mv))
                        .unwrap_or(true)
                })
        } else {
            None
        };

        if let Some(mv) = book_move {
            if self.debug {
                self.send(
                    out,
                    &format!("info string book {}", move_to_uci(&mv)),
                );
            }
            self.running = Some(RunningSearch {
                result_rx,
                abort: Arc::clone(&abort),
                multipv: 1,
            });
            thread::spawn(move || {
                let start = std::time::Instant::now();
                let wait = min_wait.unwrap_or(0);
                while !abort.load(Ordering::Relaxed)
                    && start.elapsed().as_millis() < wait as u128
                {
                    thread::sleep(Duration::from_millis(5));
                }
                let result = SearchResult {
                    best_move: Some(mv),
                    best_score: 0.0,
                    depth: 0,
                    nodes: 0,
                    time_ms: start.elapsed().as_millis(),
                    root_scored: vec![(mv, 0.0)],
                    tt_probes: 0,
                    tt_hits: 0,
                };
                let _ = result_tx.send(result);
            });
            return;
        }

        searcher.abort = Some(Arc::clone(&abort));

        let board = self.board;
        thread::spawn(move || {
            let result = searcher.search(&board, limit);
            let _ = result_tx.send(result);
        });

        self.running = Some(RunningSearch {
            result_rx,
            abort,
            multipv,
        });
    }

    /// Lance une recherche de fond (ponder) sur la position après le coup
    /// attendu. Aucun `bestmove` n'est envoyé à sa fin naturelle : seule
    /// `ponderhit` (ou `stop`) peut y mettre un terme.
    fn start_ponder(&mut self) {
        let Some(ponder_mv) = self.ponder_move else {
            return;
        };
        let mut board = self.board;
        board.make_move(&ponder_mv);

        let mut searcher = self.searcher.clone();
        searcher.stop = false;
        searcher.threads = self.threads;
        searcher.multi_pv = 1;
        searcher.elo = 9999;
        searcher.forced_depth = None;
        searcher.min_time_ms = None;
        searcher.cfg.node_limit = 0;

        let abort = Arc::new(AtomicBool::new(false));
        searcher.abort = Some(Arc::clone(&abort));

        let (result_tx, result_rx) = mpsc::channel::<SearchResult>();
        let board_for_thread = board;
        thread::spawn(move || {
            let result = searcher.search(&board_for_thread, None);
            let _ = result_tx.send(result);
        });

        self.ponder_search = Some(RunningSearch {
            result_rx,
            abort,
            multipv: 1,
        });
    }
}

enum UciAction {
    None,
    Quit,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uci_position_startpos_creates_initial_board() {
        let mut uci = Uci::new();
        uci.cmd_position("startpos".split_whitespace());
        assert_eq!(uci.board.to_fen(), "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
    }

    #[test]
    fn uci_position_with_moves_plays_them() {
        let mut uci = Uci::new();
        uci.cmd_position("startpos moves e2e4 e7e5".split_whitespace());
        let fen = uci.board.to_fen();
        assert!(fen.contains("4P3"), "FEN après e4/e5: {}", fen);
        assert!(fen.contains(" w "), "C'est aux Blancs après e4/e5: {}", fen);
    }

    #[test]
    fn uci_setoptions_are_parsed() {
        let mut uci = Uci::new();
        uci.cmd_setoption("name Elo value 2100".split_whitespace());
        uci.cmd_setoption("name Hash value 32".split_whitespace());
        uci.cmd_setoption("name MultiPV value 3".split_whitespace());
        uci.cmd_setoption("name UCI_AnalyseMode value true".split_whitespace());
        uci.cmd_setoption("name UCI_LimitStrength value false".split_whitespace());
        uci.cmd_setoption("name MoveDelay value 2500".split_whitespace());
        uci.cmd_setoption("name MoveDelayJitter value 500".split_whitespace());
        uci.cmd_setoption("name Threads value 4".split_whitespace());

        assert_eq!(uci.elo, 2100);
        assert_eq!(uci.hash_mb, 32);
        assert_eq!(uci.threads, 4);
        assert_eq!(uci.multipv, 3);
        assert!(uci.analyse_mode);
        assert!(!uci.limit_strength);
        assert_eq!(uci.move_delay_ms, 2500);
        assert_eq!(uci.move_delay_jitter_ms, 500);
    }

    #[test]
    fn uci_elo_delay_is_slower_for_weak_players() {
        let time = TimeConfig::new();
        assert_eq!(time.delay_ms(200), 2333);
        assert!(time.delay_ms(200) > time.delay_ms(1500));
        assert!(time.delay_ms(1500) > time.delay_ms(2800));
        assert!(time.delay_ms(2800) > time.delay_ms(9999));
        assert!(time.delay_ms(1) <= 5_000);
        assert!(time.delay_ms(9999) >= 100);
        assert_eq!(jitter_ms(0), 0);
        assert!(jitter_ms(500) <= 500);
    }

    #[test]
    fn uci_elo_delay_is_monotonic_over_full_range() {
        let time = TimeConfig::new();
        let mut last = u64::MAX;
        for elo in 1..=9999u32 {
            let d = time.delay_ms(elo);
            assert!((100..=5_000).contains(&d), "délai hors bornes à {}: {}", elo, d);
            assert!(d <= last, "le délai remonte à {}", elo);
            last = d;
        }
    }

    #[test]
    fn uci_elo_option_is_clamped() {
        let mut uci = Uci::new();
        uci.cmd_setoption("name UCI_Elo value 0".split_whitespace());
        assert_eq!(uci.elo, 1);
        uci.cmd_setoption("name UCI_Elo value 10000".split_whitespace());
        assert_eq!(uci.elo, 9999);
        uci.cmd_setoption("name UCI_Elo value nope".split_whitespace());
        assert_eq!(uci.elo, 9999);
    }

    #[test]
    fn uci_accepts_every_elo_from_1_to_9999() {
        let mut uci = Uci::new();
        for elo in 1..=9999u32 {
            let cmd = format!("name UCI_Elo value {}", elo);
            uci.cmd_setoption(cmd.split_whitespace());
            assert_eq!(uci.elo, elo, "UCI_Elo ignoré à {}", elo);
            assert_eq!(
                uci.searcher.elo, elo,
                "la profondeur/erreur n'a pas suivi UCI_Elo à {}",
                elo
            );
        }
    }

    #[test]
    fn uci_position_from_fen() {
        let mut uci = Uci::new();
        uci.cmd_position(
            "fen r3k2r/p1ppqpb1/bnp2p1p/3N4/1B6/P4N2/1PPPQPPP/R3K2R w KQkq - 0 1".split_whitespace()
        );
        assert_eq!(
            uci.board.to_fen(),
            "r3k2r/p1ppqpb1/bnp2p1p/3N4/1B6/P4N2/1PPPQPPP/R3K2R w KQkq - 0 1"
        );
    }

    #[test]
    fn uci_time_allocation_uses_movetime_and_movestogo() {
        let time = TimeConfig::new();
        assert_eq!(time.allocate_time_ms(Some(1000), None, 0, 30), Some(950));
        let t = time.allocate_time_ms(None, Some(30_000), 1_000, 10).unwrap();
        assert!(t > 0 && t < 30_000 / 10 + 500);
        assert_eq!(time.allocate_time_ms(None, None, 0, 30), None);
    }

    #[test]
    fn uci_blitz_delay_never_exceeds_allocation() {
        let time = TimeConfig::new();
        let delay = time.delay_ms(1500);
        let (limit, wait) = clock_budget(&time, 5_000, 50, 30, delay);
        let allocated = time.allocate_time_ms(None, Some(5_000), 50, 30).unwrap();
        let floor = 5_000 / time.moves_to_go_default.max(1);
        assert!(
            limit >= allocated && limit >= floor,
            "limit={} allocated={} floor={}",
            limit,
            allocated,
            floor
        );
        assert!(wait <= limit, "wait={} limit={}", wait, limit);
        assert!(limit < 1_000, "budget blitz trop long : {} ms", limit);
    }

    #[test]
    fn uci_advanced_options_reach_the_right_structures() {
        let mut uci = Uci::new();
        uci.cmd_setoption("name UseTT value false".split_whitespace());
        uci.cmd_setoption("name LMRMinDepth value 6".split_whitespace());
        uci.cmd_setoption("name EvalMobility value 200".split_whitespace());
        uci.cmd_setoption("name ValueQueen value 1100".split_whitespace());
        uci.cmd_setoption("name MoveOverhead value 500".split_whitespace());
        uci.cmd_setoption("name DelayCapPct value 20".split_whitespace());
        uci.cmd_setoption("name UCI_ShowWDL value true".split_whitespace());
        uci.cmd_setoption("name Contempt value 25".split_whitespace());
        uci.cmd_setoption("name SyzygyProbePieces value 5".split_whitespace());

        assert!(!uci.searcher.cfg.use_tt);
        assert_eq!(uci.searcher.cfg.lmr_min_depth, 6);
        assert_eq!(uci.searcher.eval.mobility_pct, 200);
        assert_eq!(uci.searcher.eval.queen_value, 1100);
        assert_eq!(uci.time.move_overhead_ms, 500);
        assert_eq!(uci.time.delay_cap_pct, 20);
        assert!(uci.show_wdl);
        assert_eq!(uci.searcher.cfg.contempt, 25);
        assert_eq!(uci.syzygy_probe_pieces, 5);
    }

    #[test]
    fn uci_buttons_and_reset_work() {
        let mut uci = Uci::new();
        uci.cmd_setoption("name UseLMR value false".split_whitespace());
        uci.cmd_setoption("name Threads value 8".split_whitespace());
        uci.cmd_setoption("name Ponder value true".split_whitespace());
        uci.cmd_setoption("name SyzygyProbePieces value 5".split_whitespace());
        uci.cmd_setoption("name ClearHash".split_whitespace());
        uci.cmd_setoption("name ClearHistory".split_whitespace());
        assert!(!uci.searcher.cfg.use_lmr);
        assert_eq!(uci.threads, 8);
        assert!(uci.ponder);
        assert_eq!(uci.syzygy_probe_pieces, 5);
        uci.cmd_setoption("name Reset".split_whitespace());
        assert!(uci.searcher.cfg.use_lmr);
        assert_eq!(uci.elo, DEFAULT_ELO);
        assert_eq!(uci.threads, 1);
        assert_eq!(uci.time.move_overhead_ms, 50);
        assert!(!uci.ponder);
        assert_eq!(uci.syzygy_probe_pieces, 6);
    }

    #[test]
    fn uci_announces_all_advanced_options() {
        let options: Vec<String> = Searcher::uci_options()
            .into_iter()
            .chain(TimeConfig::uci_options())
            .collect();
        let all = options.join("\n");
        assert!(all.contains("option name UseTT type check"));
        assert!(all.contains("option name EvalMobility type spin"));
        assert!(all.contains("option name MoveOverhead type spin"));
        assert!(options.len() >= 60);
    }

    #[test]
    fn parse_uci_move_rejects_illegal_moves() {
        let board = Board::new();
        assert!(parse_uci_move(&board, "e2e4").is_some());
        assert!(parse_uci_move(&board, "e2e5").is_none());
        assert!(parse_uci_move(&board, "depth").is_none());
    }

    #[test]
    fn wdl_percentages_always_sum_to_100() {
        for cp in [-2000.0, -500.0, 0.0, 100.0, 500.0, 2000.0] {
            let (w, d, l) = wdl_from_cp(cp);
            assert_eq!(w + d + l, 100, "WDL à {}", cp);
        }
    }
}
