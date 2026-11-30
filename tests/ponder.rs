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

    /// Lit toutes les lignes disponibles jusqu'à `bestmove` inclus.
    fn read_until_bestmove(&mut self) -> Vec<String> {
        self.read_until("bestmove")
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

/// Extrait le coup joué et le coup ponder d'une ligne `bestmove`.
fn parse_bestmove(bestmove_line: &str) -> (String, Option<String>) {
    let parts: Vec<&str> = bestmove_line.split_whitespace().collect();
    let mv = parts.get(1).copied().unwrap_or("0000").to_string();
    let ponder_idx = parts.iter().position(|p| *p == "ponder");
    let ponder = ponder_idx.and_then(|i| parts.get(i + 1).copied()).map(|s| s.to_string());
    (mv, ponder)
}

#[test]
fn ponder_is_announced_in_uci() {
    let mut engine = Engine::start();
    engine.send("uci");
    let handshake = engine.read_until("uciok");
    assert!(
        handshake
            .iter()
            .any(|l| l.starts_with("option name Ponder type check default false")),
        "Ponder doit être annoncé par uci, obtenu : {:?}",
        handshake
    );
}

#[test]
fn ponder_enabled_emits_ponder_move() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name Ponder value true");
    engine.send("position startpos");
    engine.send("go depth 3 ponder");
    let output = engine.read_until_bestmove();
    let bestmove = output.last().expect("bestmove");
    assert!(
        bestmove.starts_with("bestmove "),
        "ligne inattendue: {}",
        bestmove
    );
    assert_ne!(bestmove, "bestmove 0000");

    let (mv, ponder) = parse_bestmove(bestmove);
    assert!(
        ponder.is_some(),
        "avec Ponder activé, bestmove doit contenir un coup ponder, obtenu: {}",
        bestmove
    );
    let ponder = ponder.unwrap();
    assert_ne!(ponder, "0000");
    assert_ne!(mv, ponder, "le coup ponder doit différer du coup joué");

    // Le coup joué et le coup ponder doivent être légaux dans la position
    // actuelle (startpos). On vérifie juste le format UCI pour éviter de
    // dépendre du coup exact choisi.
    assert!(mv.len() >= 4, "coup joué mal formé: {}", mv);
    assert!(ponder.len() >= 4, "coup ponder mal formé: {}", ponder);
}

#[test]
fn ponder_disabled_does_not_emit_ponder_move() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name Ponder value false");
    engine.send("position startpos");
    engine.send("go depth 3 ponder");
    let output = engine.read_until_bestmove();
    let bestmove = output.last().expect("bestmove");
    assert!(
        bestmove.starts_with("bestmove "),
        "ligne inattendue: {}",
        bestmove
    );
    assert_ne!(bestmove, "bestmove 0000");

    let (_mv, ponder) = parse_bestmove(bestmove);
    assert!(
        ponder.is_none(),
        "avec Ponder désactivé, bestmove ne doit pas contenir de ponder, obtenu: {}",
        bestmove
    );
}

#[test]
fn ponderhit_triggers_a_new_search() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name Ponder value true");
    engine.send("position startpos");
    engine.send("go depth 3 ponder");
    let output = engine.read_until_bestmove();
    let bestmove = output.last().expect("bestmove");
    let (mv, ponder) = parse_bestmove(bestmove);
    assert!(
        ponder.is_some(),
        "ponder attendu, obtenu: {}",
        bestmove
    );

    // L'adversaire joue le coup attendu : on met la position à jour puis on
    // envoie `ponderhit`. Le moteur doit relancer une recherche et répondre.
    engine.send(&format!("position startpos moves {} {}", mv, ponder.as_deref().unwrap_or("e7e5")));
    engine.send("ponderhit");
    let output = engine.read_until_bestmove();
    let bestmove2 = output.last().expect("bestmove");
    assert!(
        bestmove2.starts_with("bestmove "),
        "ligne inattendue après ponderhit: {}",
        bestmove2
    );
    assert_ne!(bestmove2, "bestmove 0000");
}
