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
fn sprt_options_announced() {
    let mut engine = Engine::start();
    engine.send("uci");
    let handshake = engine.read_until("uciok");
    assert!(
        handshake
            .iter()
            .any(|l| l.starts_with("option name SprtElo0 type spin")),
        "SprtElo0 doit être annoncé, obtenu : {:?}",
        handshake
    );
    assert!(
        handshake
            .iter()
            .any(|l| l.starts_with("option name SprtElo1 type spin")),
        "SprtElo1 doit être annoncé"
    );
    assert!(
        handshake
            .iter()
            .any(|l| l.starts_with("option name SprtAlpha type spin")),
        "SprtAlpha doit être annoncé"
    );
    assert!(
        handshake
            .iter()
            .any(|l| l.starts_with("option name SprtBeta type spin")),
        "SprtBeta doit être annoncé"
    );
    assert!(
        handshake
            .iter()
            .any(|l| l.starts_with("option name SprtModel type string")),
        "SprtModel doit être annoncé"
    );
}

#[test]
fn sprt_parameters_are_parsed() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("setoption name SprtElo0 value -10");
    engine.send("setoption name SprtElo1 value 10");
    engine.send("setoption name SprtAlpha value 10");
    engine.send("setoption name SprtBeta value 20");
    engine.send("setoption name SprtModel value Elo");

    // Aucune erreur UCI ne doit être émise.
    engine.send("isready");
    engine.read_until("readyok");
}

#[test]
fn sprt_command_records_results() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("sprt result win");
    engine.send("sprt result win");
    engine.send("sprt result draw");
    engine.send("sprt status");
    let output = engine.read_until("info string sprt");
    assert!(
        output.iter().any(|l| l.contains("sprt games 3")),
        "SPRT doit compter 3 parties, obtenu : {:?}",
        output
    );
    assert!(
        output.iter().any(|l| l.contains("decision ")),
        "SPRT doit afficher une décision"
    );

    engine.send("sprt reset");
    engine.send("sprt status");
    let output = engine.read_until("info string sprt");
    assert!(
        output.iter().any(|l| l.contains("sprt games 0")),
        "Après reset, 0 parties"
    );
}

#[test]
fn sprt_reset_option_resets_sprt() {
    let mut engine = Engine::start();
    engine.send("uci");
    engine.read_until("uciok");

    engine.send("sprt result win");
    engine.send("sprt result win");
    engine.send("setoption name Reset");
    engine.send("sprt status");
    let output = engine.read_until("info string sprt");
    assert!(
        output.iter().any(|l| l.contains("sprt games 0")),
        "Reset doit réinitialiser le SPRT"
    );
}
