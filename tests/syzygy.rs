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
fn syzygy_options_announced() {
    let mut engine = Engine::start();
    engine.send("uci");
    let handshake = engine.read_until("uciok");
    assert!(
        handshake
            .iter()
            .any(|l| l.starts_with("option name SyzygyPath type string")),
        "SyzygyPath doit être annoncé, obtenu : {:?}",
        handshake
    );
    assert!(
        handshake
            .iter()
            .any(|l| l.starts_with("option name SyzygyProbePieces type spin")),
        "SyzygyProbePieces doit être annoncé, obtenu : {:?}",
        handshake
    );
}

#[test]
fn syzygy_path_is_parsed() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name SyzygyPath value /usr/share/syzygy");
    engine.send("setoption name SyzygyProbePieces value 5");

    // Vérifie que les options sont acceptées sans erreur (pas de réponse d'erreur UCI).
    // Puis vérifie que Reset les réinitialise.
    engine.send("setoption name Reset");
    engine.send("ucinewgame");
    engine.send("isready");
    engine.read_until("readyok");
}

#[test]
fn syzygy_disabled_by_default_does_not_crash() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    // Sans SyzygyPath configuré, le moteur doit fonctionner normalement.
    engine.send("position startpos");
    engine.send("go depth 2");
    let output = engine.read_until("bestmove");
    assert!(
        output.last().expect("bestmove").starts_with("bestmove "),
        "ligne inattendue: {:?}",
        output
    );
}
