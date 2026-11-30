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

#[test]
fn nnue_option_announced() {
    let mut engine = Engine::start();
    engine.send("uci");
    let handshake = engine.read_until("uciok");
    assert!(
        handshake
            .iter()
            .any(|l| l.starts_with("option name UseNNUE type check default false")),
        "UseNNUE doit être annoncé, obtenu : {:?}",
        handshake
    );
}

#[test]
fn nnue_usennue_can_be_toggled() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name UseNNUE value true");
    engine.send("isready");
    engine.read_until("readyok");

    engine.send("setoption name UseNNUE value false");
    engine.send("isready");
    engine.read_until("readyok");
}

#[test]
fn nnue_search_works_disabled_by_default() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("position startpos");
    engine.send("go depth 2");
    let output = engine.read_until("bestmove");
    assert!(
        output.last().expect("bestmove").starts_with("bestmove "),
        "ligne inattendue: {:?}",
        output
    );
}

#[test]
fn nnue_search_works_enabled() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name UseNNUE value true");
    engine.send("position startpos");
    engine.send("go depth 2");
    let output = engine.read_until("bestmove");
    assert!(
        output.last().expect("bestmove").starts_with("bestmove "),
        "ligne inattendue: {:?}",
        output
    );
    assert_ne!(
        output.last().expect("bestmove"),
        "bestmove 0000",
        "le moteur doit jouer un coup légal avec NNUE activé"
    );
}

#[test]
fn nnue_reset_disables() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name UseNNUE value true");
    engine.send("setoption name Reset");
    engine.send("isready");
    engine.read_until("readyok");

    // Après Reset, UseNNUE doit être revenu à false (pas d'erreur).
    engine.send("position startpos");
    engine.send("go depth 2");
    let output = engine.read_until("bestmove");
    assert!(
        output.last().expect("bestmove").starts_with("bestmove "),
        "ligne inattendue après Reset: {:?}",
        output
    );
}
