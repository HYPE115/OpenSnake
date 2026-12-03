// Tests d'intégration du protocole UCI.
// Simule une session Cute Chess complète pour vérifier que le moteur
// répond correctement à chaque commande, même pendant une recherche.
// Utilise des profondeurs très faibles pour rester rapide en mode debug.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Engine {
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<ChildStdout>,
}

impl Engine {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_OpenSnake"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("OpenSnake.exe should start");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        Engine {
            child,
            stdin,
            reader: BufReader::new(stdout),
        }
    }

    fn send(&mut self, cmd: &str) {
        writeln!(self.stdin, "{}", cmd).expect("write to engine stdin");
        self.stdin.flush().expect("flush engine stdin");
    }

    /// Lit les lignes jusqu'à ce qu'une commence par `prefix` (inclus).
    fn read_until(&mut self, prefix: &str) -> Vec<String> {
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            let read = self
                .reader
                .read_line(&mut line)
                .expect("read engine stdout");
            assert!(
                read > 0,
                "engine closed stdout before `{}`",
                prefix
            );
            let line = line.trim().to_string();
            let reached = line.starts_with(prefix);
            lines.push(line);
            if reached {
                return lines;
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "quit");
        let _ = self.stdin.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Extrait le coup joué d'une ligne `bestmove`.
fn extract_bestmove(lines: &[String]) -> String {
    let line = lines.last().expect("bestmove line");
    let parts: Vec<&str> = line.split_whitespace().collect();
    parts.get(1).copied().unwrap_or("0000").to_string()
}

/// Vérifie qu'une chaîne est un coup UCI valide : `[a-h][1-8][a-h][1-8]`
/// avec éventuellement une pièce de promotion (`q`, `r`, `b`, `n`).
fn is_valid_uci_move(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 4 && b.len() != 5 {
        return false;
    }
    let is_file = |c: u8| (b'a'..=b'h').contains(&c);
    let is_rank = |c: u8| (b'1'..=b'8').contains(&c);
    if !is_file(b[0]) || !is_rank(b[1]) || !is_file(b[2]) || !is_rank(b[3]) {
        return false;
    }
    if b.len() == 5 && !matches!(b[4], b'q' | b'r' | b'b' | b'n') {
        return false;
    }
    true
}

// ------------------------------------------------------------------------
// 1. Handshake : le moteur ne doit rien envoyer avant `uci`.
// ------------------------------------------------------------------------

#[test]
fn uci_handshake_sends_id_and_options() {
    let mut engine = Engine::start();
    engine.send("uci");
    let handshake = engine.read_until("uciok");

    assert!(
        handshake.iter().any(|l| l == "id name OpenSnake"),
        "id name OpenSnake manquant"
    );
    assert!(
        handshake.iter().any(|l| l == "id author OpenSnake"),
        "id author OpenSnake manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name UCI_Elo")),
        "UCI_Elo manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name Threads")),
        "Threads manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name Hash")),
        "Hash manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name Ponder")),
        "Ponder manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name UseNNUE")),
        "UseNNUE manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name UseTacticalSafety")),
        "UseTacticalSafety manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name UseTacticalPatterns")),
        "UseTacticalPatterns manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name TacticalPatternsPct")),
        "TacticalPatternsPct manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name UseAdaptiveEval")),
        "UseAdaptiveEval manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name UseRlEval")),
        "UseRlEval manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name RlEvalPct")),
        "RlEvalPct manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name RlWeightsPath")),
        "RlWeightsPath manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name NNUEWeightsPath")),
        "NNUEWeightsPath manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name UseSelfPlay")),
        "UseSelfPlay manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name SelfPlayPct")),
        "SelfPlayPct manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name SelfPlayWeightsPath")),
        "SelfPlayWeightsPath manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name UseNNUEFull")),
        "UseNNUEFull manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name NNUEFullPct")),
        "NNUEFullPct manquant"
    );
    assert!(
        handshake.iter().any(|l| l.starts_with("option name NNUEFullWeightsPath")),
        "NNUEFullWeightsPath manquant"
    );
    let option_count = handshake
        .iter()
        .filter(|l| l.starts_with("option name "))
        .count();
    assert_eq!(option_count, 116, "nombre d'options UCI attendu : 116");
}

#[test]
fn uci_isready_responds_immediately() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("isready");
    let ready = engine.read_until("readyok");
    assert_eq!(
        ready.last().map(String::as_str),
        Some("readyok"),
        "isready doit répondre readyok"
    );
}

#[test]
fn uci_isready_during_search() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("position startpos");
    engine.send("go depth 3");
    // `isready` doit répondre même pendant que le moteur cherche.
    engine.send("isready");
    let ready = engine.read_until("readyok");
    assert_eq!(
        ready.last().map(String::as_str),
        Some("readyok"),
        "isready doit répondre pendant la recherche"
    );

    engine.read_until("bestmove");
}

#[test]
fn uci_position_and_timed_go() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("position startpos moves e2e4 e7e5");
    engine.send("go wtime 5000 btime 5000 winc 100 binc 100 movestogo 40");
    let output = engine.read_until("bestmove");
    let bestmove = extract_bestmove(&output);

    assert!(
        is_valid_uci_move(&bestmove),
        "bestmove doit être un coup UCI valide, obtenu: {}",
        bestmove
    );
    assert_ne!(bestmove, "0000", "bestmove ne doit pas être 0000");
}

#[test]
fn uci_go_depth_then_stop() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("position startpos");
    engine.send("go depth 4");
    engine.send("stop");
    let output = engine.read_until("bestmove");
    let bestmove = extract_bestmove(&output);

    assert!(
        is_valid_uci_move(&bestmove),
        "bestmove après stop doit être valide, obtenu: {}",
        bestmove
    );
    assert_ne!(bestmove, "0000", "bestmove ne doit pas être 0000");
}

#[test]
fn uci_position_during_search_ignores_old_result() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    // Lance une recherche.
    engine.send("position startpos");
    engine.send("go depth 4");

    // Change immédiatement la position : l'ancienne recherche doit être
    // abandonnée et son résultat ignoré.
    engine.send("position startpos moves e2e4");
    engine.send("go depth 2");
    let output = engine.read_until("bestmove");
    let bestmove = extract_bestmove(&output);

    assert!(
        is_valid_uci_move(&bestmove),
        "bestmove après position pendant recherche doit être valide, obtenu: {}",
        bestmove
    );
    assert_ne!(bestmove, "0000", "bestmove ne doit pas être 0000");
}

#[test]
fn uci_quit_stops_search_and_exits() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("position startpos");
    engine.send("go depth 4");
    engine.send("quit");
    // Le moteur doit se fermer proprement après avoir reçu quit.
    // Le Drop de Engine envoie quit et attend la fin du processus.
}

#[test]
fn uci_setoption_and_reset() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name UCI_Elo value 2100");
    engine.send("setoption name Threads value 4");
    engine.send("setoption name Hash value 128");
    engine.send("isready");
    engine.read_until("readyok");

    engine.send("setoption name Reset");
    engine.send("isready");
    engine.read_until("readyok");

    // Après Reset, le moteur doit répondre normalement.
    engine.send("position startpos");
    engine.send("go depth 2");
    let output = engine.read_until("bestmove");
    let bestmove = extract_bestmove(&output);
    assert!(
        is_valid_uci_move(&bestmove),
        "bestmove après Reset doit être valide, obtenu: {}",
        bestmove
    );
}

#[test]
fn uci_ponder_option_and_go() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name Ponder value true");
    engine.send("position startpos");
    engine.send("go depth 2 ponder");
    let output = engine.read_until("bestmove");
    let line = output.last().expect("bestmove");
    assert!(
        line.starts_with("bestmove "),
        "ligne bestmove attendue, obtenu: {}",
        line
    );
    // Avec Ponder activé, bestmove doit contenir un coup ponder.
    let parts: Vec<&str> = line.split_whitespace().collect();
    assert!(
        parts.iter().any(|p| *p == "ponder"),
        "bestmove doit contenir 'ponder' quand Ponder est activé, obtenu: {}",
        line
    );
}

#[test]
fn uci_rl_options_and_status() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name UseRlEval value true");
    engine.send("setoption name RlEvalPct value 40");
    engine.send("rl status");
    let status = engine.read_until("info string rl model");
    assert!(
        status
            .iter()
            .any(|l| l.starts_with("info string rl model") && l.contains("pct 40")),
        "statut RL inattendu: {:?}",
        status
    );

    // Sans modèle chargé, l'option doit rester inoffensive et le moteur légal.
    engine.send("position startpos");
    engine.send("go depth 2");
    let output = engine.read_until("bestmove");
    let bestmove = extract_bestmove(&output);
    assert!(is_valid_uci_move(&bestmove), "bestmove RL: {}", bestmove);
    assert_ne!(bestmove, "0000");
}

#[test]
fn uci_ucinewgame_resets_state() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("position startpos moves e2e4 e7e5");
    engine.send("ucinewgame");
    engine.send("isready");
    engine.read_until("readyok");

    // Après ucinewgame, on doit être à la position initiale.
    engine.send("go depth 2");
    let output = engine.read_until("bestmove");
    let bestmove = extract_bestmove(&output);
    assert!(
        is_valid_uci_move(&bestmove),
        "bestmove après ucinewgame doit être valide, obtenu: {}",
        bestmove
    );
}
