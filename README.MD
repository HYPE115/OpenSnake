## OpenSnake

OpenSnake is an open source chess engine like stockfish (but worst than it use stockfish bro this repo suck tbh)

# Why?

I had found a chess game writen in python but the ai suck, they taked 30 seconds or more to make a move, so I made this to see if it's **THAT** hard to make one

# Key feature

- Scoring system ---> On a scale to 1 up to 100 but now with decimals (64.532168 type shi) so 2 moves with the same score can still be compared and u actually pick the best one
- Best moove finder ---> List the good move ig? (now it list the top N moves sorted by their exact score, not just the best one)
- Writed in Rust ---> Rust is fast so why to not use it? (probably a bad idea but atleast it's fast if the code doesn't break...)
- Chess ai compatibility ---> Idk how to say that, it's supposed to be an AI chessbot/engine yk. Ima try to be the easier possible to use it in your project for chessbot (don't use it as a cheat you gonna loose elo at this point #_#)
- UCI protocol ---> The universal standard so Arena, SCID, Cute Chess and any bot can talk to it properly (u send position, it's send move, verry simple yk)
- ELO selector ---> U can set the bot ELO from 1 to 9999 (low elo = it play like me, high elo = it tryhard but he probably suck too bc i made it)
- Time management ---> Handle wtime, btime and movetime so it don't lose on time in blitz/rapid (u just told him to speed up, so he not gonna take 1day to play in a 5 mins blitz)
- Transposition table ---> It remember positions it already calculated instead of recalculating everything (that the ram of the sofware, probably)
- Alpha-beta + pruning ---> It look at the good moves first and throw away the trash ones (I hope it's work, i'm too lazy to test it, i don't even know how to test that..)
- FEN support ---> Load and export any position with FEN (for all the weird custom positions u want, try to not break the engine please)
- Bench command ---> Perft benchmark to see how many nodes/sec it can do (nerd stuff)
- Build script ---> Just run build.bat and u get a .exe (why did i even explain it?)
- Better eval ---> It's not just "count the pieces" anymore, it also looks at where they stand, pawns, king safety, mobility, pins/forks and all that nerdy shi (plus optional NNUE networks — untrained `UseNNUE`, or self-play/`archive.pgn`-trained `UseNNUEFull` — all off by default, don't get too excited)
- Move ordering ---> It tries TT moves, captures with SEE, killer moves and history first so it can throw away the trash faster
- MultiPV / Hash / AnalyseMode ---> U can ask for many lines, set the table size and make it think without a time limit (handy for analysis)
- Cute Chess ready ---> Full UCI handshake and async `isready` / `stop` / `ucinewgame` (even while it's thinking), so u can just point Cute Chess at the .exe and run games
- Human timing ---> Low ELO don't play instantly anymore (delay from ELO: 200 ≈ 2,3 s, 2000 ≈ 0,8 s, 9999 ≈ 0,2 s), configurable in ms with `MoveDelay` + `MoveDelayJitter` for a time range
- Settings everywhere ---> 87 advanced options on top of the classic ones (evaluation, search, time, opening book), all announced by `uci`, understood by `setoption` and actually used (no fake option crap)
- Optional opening book ---> small book built into Rust (`UseBook`), no PolyGlot file to download, and it respects the human delay
- Bitboards + magics + threads + SIMD + tablebases + SPRT + NNUE ---> the board is also represented in 64 bits, rooks/bishops/queens come from a magics table, material/PST are updated incrementally, `Threads` splits root moves across several cores, the evaluation processes bitboards in vectorized batches, `SyzygyPath` prepares tablebase probing (binary decoding not written yet, so probe = `None`), SPRT statistically compares two engines, `UseNNUE` enables a HalfKP network with untrained weights (just clean Rust), and `UseNNUEFull` blends an optionally backprop-trained network.
- Other things ig? idk what other things to add rn, ima see later

# Build

- Step 1: Run build.bat on windows
- Step 2: Wait a bit
- Step 3:  Find the .exe in `.\OpenSnake\target\release`

# How To Use

To use it at an ai bot, you jsut need to use the `OpenSnake.exe` in your code. U talk to it with **UCI** (the chess standard), so u start the exe, u write commands in its stdin and u read its answers from its stdout. That's it, no api key, no server, no internet.

The 3 commands u actually need:

- `position startpos moves e2e4 e7e5` ---> tell it the position (or `position fen ...` for a custom one)
- `go movetime 100` ---> tell it to think max 100 ms (or `go wtime 10000 btime 10000` in a real game)
- `bestmove g1f3` ---> what it answer, that's the move u play

Optional but cool: `setoption name Elo value 1500` before the `go` if u want it weaker/stronger (1 to 9999). U can also use `setoption name Hash value 64`, `setoption name MultiPV value 3` or `setoption name UCI_AnalyseMode value true`.

**Example:**
*Python:*
```python
import subprocess

engine = subprocess.Popen(
    ["OpenSnake.exe"],  # put the full path if it's not in the same folder
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    text=True,
    bufsize=1,
)

def send(cmd):
    engine.stdin.write(cmd + "\n")
    engine.stdin.flush()

send("uci")
send("isready")
send("setoption name Elo value 1500")  # optional, 1 to 9999
send("position startpos moves e2e4 e7e5")
send("go movetime 100")

while True:
    line = engine.stdout.readline().strip()
    if line.startswith("bestmove"):
        print(line)  # bestmove g1f3
        break

send("quit")
engine.wait()
```

*Javascript (node):*
```javascript
const { spawn } = require("child_process");

const engine = spawn("OpenSnake.exe"); // put the full path if needed
let buffer = "";

engine.stdout.on("data", (data) => {
  buffer += data.toString();
  const lines = buffer.split("\n");
  buffer = lines.pop(); // keep the last incomplete line for next chunk
  for (const line of lines) {
    if (line.startsWith("bestmove")) {
      console.log(line); // bestmove g1f3
      engine.stdin.write("quit\n");
      engine.kill();
    }
  }
});

const send = (cmd) => engine.stdin.write(cmd + "\n");

send("uci");
send("isready");
send("setoption name Elo value 1500"); // optional, 1 to 9999
send("position startpos moves e2e4 e7e5");
send("go movetime 100");
```

*Rust:*
```rust
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn main() {
    let mut engine = Command::new("OpenSnake.exe") // full path if needed
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("OpenSnake.exe not found");

    let mut stdin = engine.stdin.take().unwrap();
    let stdout = engine.stdout.take().unwrap();

    for cmd in [
        "uci",
        "isready",
        "setoption name Elo value 1500", // optional, 1 to 9999
        "position startpos moves e2e4 e7e5",
        "go movetime 100",
    ] {
        writeln!(stdin, "{}", cmd).unwrap();
        stdin.flush().unwrap();
    }

    for line in BufReader::new(stdout).lines() {
        let line = line.unwrap();
        if line.starts_with("bestmove") {
            println!("{}", line); // bestmove g1f3
            break;
        }
    }

    writeln!(stdin, "quit").unwrap();
    stdin.flush().unwrap();
    engine.wait().unwrap();
}
```

Some stuff to know so u don't get stuck:

- If the exe is not in ur project folder, use the full path (`C:\...\OpenSnake.exe` on Windows)
- Don't send `quit` before reading `bestmove`, otherwise the engine can close before answering
- The engine answer `bestmove 0000` if there is no legal move (mate/stalemate), so check that in ur bot
- For a real game, send `go wtime X btime X winc Y binc Y` with the remaining time in ms, the engine handle the rest
- By default the delay before playing depends on `UCI_Elo` (weak ELO = slower, like a real human). Set `setoption name MoveDelay value 3000` for a fixed 3 s delay, or `setoption name MoveDelayJitter value 1000` to add a random 0–1000 ms range on top. `MoveDelay 0` = back to ELO-based auto
- The delay can never make you lose on time: it's capped at `DelayCapPct` (40% by default) of the remaining time in a timed game, and `go movetime X` always wins over `MoveDelay`. `go infinite` / analyse mode ignore it (they wait for `stop`)

# UCI options

`uci` announces **116 options**: 29 classic ones (including `Threads`, `Ponder`, `SyzygyPath`, `SyzygyProbePieces`, `UseNNUE`, `NNUEWeightsPath`, `UseRlEval`, `UseSelfPlay`, `SelfPlayPct`, `SelfPlayWeightsPath`, `UseSelfPlayPolicy`, `SelfPlayPolicyWeightsPath`, `UseNNUEFull`, `NNUEFullPct`, `NNUEFullWeightsPath` and the 5 SPRT options) + 87 advanced parameters. `setoption` is case-insensitive and also accepts `_` / `-` in names (`setoption name eval_mobility value 200` = `EvalMobility`). Settings survive `ucinewgame`; `setoption name Reset` resets everything (`Threads` back to 1, `Ponder` back to false, `SyzygyPath` cleared, `UseNNUE`, `UseRlEval`, `UseSelfPlay`, `UseSelfPlayPolicy`, `UseNNUEFull` back to false, models cleared, SPRT reset). No option is decorative: every value changes the evaluation, search, time or number of threads (except `Syzygy*`, see the tablebases section: the interface is real but the binary decoding is not written yet).

Classic ones: `UCI_Elo` (1–9999, default 2000), `UCI_LimitStrength`, `Hash` (1–1024 MB), `Threads` (1–64, root move splitting), `MultiPV` (1–10), `UCI_AnalyseMode`, `MoveDelay`, `MoveDelayJitter`, `UCI_ShowWDL`, `Debug`, `Ponder`, `UseRlEval`, `RlEvalPct`, `RlWeightsPath`, `UseNNUE`, `NNUEWeightsPath`, `UseSelfPlay`, `SelfPlayPct`, `SelfPlayWeightsPath`, `UseSelfPlayPolicy`, `SelfPlayPolicyWeightsPath`, `UseNNUEFull`, `NNUEFullPct`, `NNUEFullWeightsPath`. Buttons: `ClearHash`, `ClearHistory`, `Reset`.

**Evaluation (21)** — weights in percent, 0 = term disabled, 100 = original value, 200 = twice as strong:

| Option | Role |
|---|---|
| `EvalMaterial`, `EvalPST` | Material and piece-square tables |
| `EvalPawnStructure`, `EvalPassedPawn`, `EvalDoubledPawn`, `EvalIsolatedPawn` | Pawn structure and passed pawns |
| `EvalRookFiles`, `EvalBishopPair`, `EvalMobility`, `EvalKingSafety`, `EvalThreats` | Positional / tactical terms |
| `Tempo`, `TaperedEval` | Bonus for the side to move, midgame/endgame interpolation |
| `UseTacticalPatterns`, `TacticalPatternsPct` | Bonus for pins, forks and batteries (White perspective, enabled by default) |
| `UseAdaptiveEval` | Bounded adjustment (±40 cp) based on material imbalance / bishop pair / king safety (disabled by default) |
| `ValuePawn`, `ValueKnight`, `ValueBishop`, `ValueRook`, `ValueQueen` | Piece values (centipawns), also used for move ordering and pruning |

**Search (46)** — cutoffs and heuristics that can be toggled separately, to actually test what brings Elo:

| Option | Role |
|---|---|
| `UseTT`, `TTReplacement` | Transposition table, replacement strategy (0 = deeper, 1 = always, 2 = never) |
| `UseKillerMoves`, `UseHistory`, `UseMVVLVA`, `UseSEEOrdering` | Ordering: killers, history, MVV-LVA, SEE |
| `UsePVS`, `UseLMR`, `LMRMinDepth`, `LMRMinMove`, `LMRDivisor`, `LMRMaxReduction` | PVS and late move reductions |
| `UseNullMove`, `NullMoveMinDepth`, `NullMoveReduction`, `NullMoveDivisor` | Configurable null move pruning |
| `UseLMP`, `LMPMarginBase`, `LMPMarginDepth` | Late move pruning of late quiet moves |
| `UseIIR`, `IIRMinDepth`, `IIRMinMove`, `IIRReduction` | Internal iterative reduction (quick bounds before a full search) |
| `UseFutility`, `FutilityMinDepth`, `FutilityMargin` | Configurable futility pruning |
| `UseAspiration`, `AspirationWindow` | Aspiration windows around the previous score |
| `UseCheckExtension`, `CheckExtensionMaxPly` | Extension when the king is in check |
| `UseTacticalSafety`, `TacticalSafetyDepth` | Conservative safety net against captures with a very negative SEE (depth modulates intensity, 0 = off) |
| `UseQuiescence`, `QuiescenceSEEMargin`, `UseDeltaPruning`, `DeltaMargin` | Quiescence, SEE filter and delta pruning |
| `NodeLimit`, `NpsLimit` | Node / nodes-per-second limit (also `go nodes X`) |
| `EloErrorScale`, `EloDepthOffset`, `DepthFloor`, `DepthCeiling`, `MaxDepth`, `RandomSeed` | ELO calibration, depth bounds (global ceiling 1–64), reproducible seed |
| `Contempt`, `DrawScore` | Non-draw margin and score given to stalemate |

**Time (12)** — to fine-tune blitz behavior without losing on the clock:

| Option | Role |
|---|---|
| `MoveOverhead`, `MinThinkTime`, `MaxTimePct`, `MarginPct`, `MarginMinMs` | Time safety, floor and margin |
| `IncrementPct`, `MovesToGoDefault` | Share of the increment, number of moves assumed if the GUI doesn't send it |
| `DelayCapPct`, `DelayNumerator`, `DelayOffset`, `DelayMinMs`, `DelayMaxMs` | "Human" delay formula: `numerator / (offset + Elo)`, bounded then capped |

**Opening book (3)** — small built-in book, **disabled by default**, no external file (it is not a PolyGlot book):

| Option | Role |
|---|---|
| `UseBook` | Enables the book; ignored in analysis, `go infinite`, `go depth` and `go nodes` |
| `BookMaxPly` | Max number of moves already played from `startpos` where the book applies (1–20) |
| `BookRandomness` | 0 = always the main line, 100 = random choice among book moves (reproducible if `RandomSeed` is fixed) |

The book only applies if the position comes from `position startpos ... moves ...` (not an arbitrary FEN), and the `MoveDelay` / ELO delay is still respected before `bestmove`.

`go searchmoves e2e4 d2d4` limits the root to those moves. `debug on` prints an `info string` with the effective parameters; `UCI_ShowWDL true` adds `wdl W D L` lines after the scores. `cp` scores and MultiPV are always from the point of view of the side to move (best = highest), including when Black is playing.

# Perfs / architecture

The board keeps one square per piece **and** synchronized bitboards. `Board::set()` is the only write point: it updates the bitboards by color/piece, the material counters, the MG/EG phase and the PST accumulators. `make_move()`, move generation and `attackers_to()` go through these bitboards, so no more 1..64 scan on every call.

Sliders use real **magic bitboards** (`src/bits.rs`): magics generated for this project, attack tables built once on first access, then one multiplication + one memory access per rook/bishop/queen. `popcount` uses the `POPCNT` instruction if the CPU supports it. The tables are verified against ray attacks for **all** relevant occupancies of the 64 squares.

Pawn files and "passed pawn" masks are now bitboard tables (`FILE_MASKS`, `PASSED_PAWN_MASK`): no more double pawn × enemy pawn loop in the evaluation. The tests compare this vectorized path against the old scalar version on several FENs.

Incremental evaluation: material, piece counters, phase and PST are maintained move by move; `evaluate_with()` no longer rebuilds these terms. The tests compare the evaluation after a sequence of moves (castling included) with a full rebuild from the exported FEN, including after changing weights and with `TaperedEval false`.

Measurements on `target\release\OpenSnake.exe` (same machine):

| Version | `bench 5` | Nodes | NPS |
|---|---:|---:|---:|
| Before bitboards | 0.660 s | 4,865,609 | 7,371,299 |
| Bitboards + rays | ~0.46 s | 4,865,609 | ~10,500,000 |
| Bitboards + magics | ~0.38–0.41 s | 4,865,609 | ~11.8–12.7 M |

`bench 6`: **119,060,324** nodes in 9.70 s (~12,280,118 nps). Perfts 5 and 6 remain exact. NNUE is not maintained on every move: without `UseNNUE`, it costs nothing to perft or classical search.

## Multithreading

`option name Threads type spin default 1 min 1 max 64` is a real option: `setoption name Threads value 4` splits root moves across 4 threads. Each thread has its own local killers/history, but they share the transposition table (64 shards), the global node counter, the best root bound and the stop flag. `stop`, `quit` and `ucinewgame` stop all threads within a few milliseconds. `Threads 1` keeps exactly the old single-threaded path (so the same determinism as before).

`go depth N` measurements on `position startpos`, analysis mode (same machine, one repetition):

| `Threads` | `go depth 8` | `go depth 9` | approx. NPS |
|---:|---:|---:|---:|
| 1 | 122 ms | 221 ms | ~0.65 M |
| 4 | 94 ms | 150 ms | ~1.5–1.8 M |
| 8 | 98 ms | — | ~2.8 M |

The gain depends on the position and the depth: at very low depth, the cost of spawning threads can exceed the benefit. As in most multithreaded engines, concurrent TT writes make the exact score timing-dependent; the move played is still always legal. `go nodes` counts the nodes of **all** threads.

## SIMD

`src/simd.rs` provides a small vector kernel **with no dependencies**, with runtime detection (`OnceLock`) and identical results regardless of the path:

- `any_nonzero4()` tests 4 bitboards in one AVX2 comparison (`vpcmpeqq` + `vpmovmskb`). It is used by passed pawn evaluation: 4 pawns processed per batch instead of a nested loop.
- `popcount4()` counts 4 words in parallel. On a CPU with AVX-512 VPOPCNTDQ, it is a single `_mm512_popcnt_epi64`. Otherwise, LLVM auto-vectorizes 4 × `count_ones()` into SWAR SSE2 (`psrlw`/`pand`/`psadbw`), which turned out to be **faster** than the AVX2 variant `pshufb`+`psadbw` kept and tested in the module.
- On other architectures, everything falls back to scalar (`count_ones()` / loop).

`debug on` shows the actual backend in `info string ... simd <backend>` (here: `avx2+swar`). `cargo test` verifies `popcount4` and `any_nonzero4` against the scalar reference, including the AVX2 implementation when the CPU offers it.

The evaluation is called millions of times per game: batching by 4 and the passed pawn masks take `go depth 12` (`position startpos`, analysis mode) from **2,637 ms** to **2,006 ms** for exactly the same number of nodes (1,107,065) and the same score. `go depth 13`: **2,976 ms** for 1,684,510 nodes. The gain comes mostly from removing the double loop and from batch processing; SIMD and vectorization are the mechanisms that make it possible. `bench` (perft) is unchanged: **4,865,609** nodes in ~0.39 s (~12.5 M nps) and **119,060,324** nodes in ~9.64 s for perft 6.

## Ponder

`option name Ponder type check default false` is a real option: `setoption name Ponder value true` enables background search.

When `Ponder` is enabled, `go ... ponder` answers with `bestmove <move> ponder <expected_move>`: the engine plays its move and computes in the background the move it considers most likely for the opponent. If the opponent actually plays that move (`ponderhit` after `position ... moves <our_move> <expected_move>`), the engine immediately starts a bounded search (`go depth 6`) on the updated position and answers without waiting. If the expected move does not come, `position` / `stop` / a new `go` stop the background search.

`Reset` and `position` reset the ponder state; ponder is never enabled in analysis mode or on an arbitrary FEN without history.

## Syzygy Tablebases

`option name SyzygyPath type string default ` and `option name SyzygyProbePieces type spin default 6 min 1 max 10` are announced and understood by `setoption`: the path is stored, the piece count is read and the Syzygy file name is built (`KQvK.rtbw`, `KRRvK.rtbz`, etc.).

However, the **binary decoding of `.rtbw` / `.rtbz` files is not implemented yet** (`src/syzygy.rs` keeps an explicit `TODO`). Concretely, `probe_wdl()` / `probe_dtz()` always return `None` and the classical evaluation takes over: don't expect a strength gain from tablebases for now. The engine obviously works very well without them.

`Reset` clears `SyzygyPath` and sets `SyzygyProbePieces` back to 6.

## SPRT (Sequential Probability Ratio Test)

SPRT is a sequential statistical test to compare the strength of two engines. It computes a likelihood ratio (LR) after each new game and stops when we can conclude, with the given error risks, that the new engine is better (H1) or is not better (H0).

UCI options:
- `SprtElo0` (default -5): Elo difference under H0 (new engine not better if <= this value).
- `SprtElo1` (default 5): Elo difference under H1 (new engine better if >= this value).
- `SprtAlpha` (default 5, in %): type I error risk.
- `SprtBeta` (default 10, in %): type II error risk.
- `SprtModel` (default Elo): statistical model used.

Extension commands (non-standard UCI, for test scripts):
- `sprt result win|draw|loss`: records a game and updates the LR.
- `sprt reset`: resets the SPRT state.
- `sprt status`: prints `info string sprt games N score X lr Y decision Z`.

The SPRT decision is also shown in `debug on` via the line `info string ... sprt_games N sprt_score X sprt_lr Y sprt_decision Z`.

With no recorded games, SPRT stays in the `continue` state and does not affect play.

## NNUE (Efficiently Updatable Neural Network)

`option name UseNNUE type check default false` enables a simplified HalfKP network **on top of** the classical evaluation: the final score is a fixed blend of 70% classical + 30% NNUE.

Architecture:
- HalfKP features: one feature per piece (except the kings), indexed by (side, king square, piece type, square relative to the king). 40,960 features in total.
- Hidden layer: 256 neurons with ReLU.
- Output layer: midgame (mg) and endgame (eg), tapered according to the game phase.
- Weights: deterministic, generated by a PRNG (xorshift64*) with a fixed seed. They are **not trained**: with `UseNNUE` enabled, the engine will play differently from the classical evaluation but not necessarily better.

The accumulator is rebuilt from the bitboards on every NNUE evaluation. It is not updated in `Board::set()`: since the option is disabled by default, perft and classical search pay nothing for this network.

`UseNNUE` command: `setoption name UseNNUE value true` enables the blend with the NNUE network, `false` (default) goes back to pure classical evaluation. `Reset` sets it back to false.

## NNUE output-weight training (pure Rust, no dependency)

OpenSnake can **adjust the NNUE output layer** (`w2_mg`, `w2_eg`, `b2_mg`, `b2_eg`) on a PGN file with a small, dependency-free trainer (`src/nnue_train.rs`). It is honest about its scope: this is a **linear regression on the output layer only**, not backpropagation through the whole HalfKP network, and not AlphaZero.

- `nnue train <file.pgn> [epochs] [lr]` parses the PGN with the native SAN parser, replays every move, computes the NNUE hidden activations (layer 1 weights stay deterministic PRNG), and trains the output layer by logistic regression on the final game result (White win / draw / Black win). L2 regularization is applied.
- The trained weights are saved to `nnue_w2_trained.txt` and can be loaded with:
  - `nnue load <file>` (UCI command), or
  - `setoption name NNUEWeightsPath value <file>`.
- `nnue clear` removes the custom weights and falls back to the deterministic PRNG weights. `nnue status` shows whether custom weights are active.
- Defaults: 300 epochs, learning rate 0.005, L2 1e-4.
- A model trained on this repo's `archive.pgn` is saved as `nnue_w2_trained.txt` (48/48 games parsed, 7,206 positions, final logistic loss **0.593**; chance baseline is ln 2 ≈ 0.693). That is a small fit on a tiny sample, **not proof of strength**.
- To use it in play: `setoption name UseNNUE value true` + `setoption name NNUEWeightsPath value nnue_w2_trained.txt`. `UseNNUE` is **off by default**.

Honest limits:
- `archive.pgn` (TCEC) contains **48 games between other engines** and **no OpenSnake game**; it is an expert-outcome dataset, not a replay of OpenSnake's own mistakes.
- 48 games is tiny. The trained output layer can overfit and is **not guaranteed** to be stronger.
- Only the output layer is trained; the hidden layer (w1 / b1) remains untrained PRNG weights.
- This is **not** a trained NNUE in the usual sense, and **not** a policy network.

## Reinforcement learning (PGN value learning)

OpenSnake has a small, dependency-free **outcome-based reinforcement learning** path (`src/rl.rs`). It is honest about its scope: it is **Monte-Carlo value learning (TD(1))**, not AlphaZero and not self-play.

- `rl train <file.pgn> [epochs] [lr]` parses a PGN with a native PGN/SAN parser, replays every move with the engine's legal-move generator, labels each position with the final game result (White win / draw / Black win), and trains a linear value model over 5×64 piece-square features with logistic loss and L2 regularization.
- The model is kept in memory and can be saved/loaded: `rl save <file>`, `rl load <file>`, `rl clear`, `rl status`.
- `setoption name UseRlEval value true` blends the learned value with the classical evaluation; `RlEvalPct` (default 30) controls the blend. `RlWeightsPath` loads a saved model. Default is **off**.
- The learned value is from White's perspective, like the classical evaluation; the engine converts it internally for search.
- Defaults: 300 epochs, learning rate 0.005, L2 1e-4. A trained model for this repo's `archive.pgn` is saved as `rl_archive.weights` (48/48 games parsed, 7,206 positions, final logistic loss 0.647; chance baseline is ln 2 ≈ 0.693). That is a small fit on a tiny sample, not proof of strength.
- A/B self-play sanity check (10 games, `tc=5+0.05`, RL-on vs RL-off): **3–4–3, −34.9 ± 200.8 Elo, LOS 35.3%** → statistically inconclusive, no strength gain claimed.

Honest limits:
- `archive.pgn` (TCEC) contains **48 games between other engines** and **no OpenSnake game**; it is used as an expert-outcome dataset, not as a replay of OpenSnake's own mistakes.
- 48 games is tiny. The learned model can overfit and is **not guaranteed** to be stronger; it is off by default.
- This is **not** a trained NNUE and not a policy network: only a value model is learned.
- The parser ignores headers, `{...}` / `;` comments, `(...)` variations and move numbers; it handles SAN castling, promotions, captures, en passant and disambiguation. It replays games from the standard initial position (no `[FEN]` support yet).

## Self-play reinforcement learning (from scratch)

OpenSnake includes a **real self-play reinforcement learning** path (`src/selfplay.rs`). It is honest about its scope: there is **no framework ML/RL, no GPU, no neural network**. The engine plays against itself, generates its own games, and trains a **linear value model** (piece × square features, 5×64) by Monte-Carlo / TD(1) logistic regression on the final game result.

- `selfplay train [games] [depth] [epochs] [lr]` makes OpenSnake play against itself, labels every position with the final result, and trains the linear value model by gradient descent. Defaults: 50 games, depth 3, 100 epochs, lr 0.05.
- `selfplay play [games] [depth]` just plays self-play games and reports results (no training).
- The model is saved/loaded: `selfplay save <file>`, `selfplay load <file>`, `selfplay clear`, `selfplay status`.
- `setoption name UseSelfPlay value true` blends the learned value with the classical evaluation; `SelfPlayPct` (default 30) controls the blend. `SelfPlayWeightsPath` loads a saved model. Default is **off**.
- The learned value is from White's perspective, like the classical evaluation.

Honest limits:
- No framework, no GPU, no deep network. This is a small linear model on piece-square features.
- The engine plays against itself at low depth; self-play can reinforce its own biases.
- Sample sizes are small; **no strength gain is claimed**. Default `UseSelfPlay=false`.
- A model trained on 20 self-play games is saved as `selfplay_weights.txt` (loss ~0.563 vs ln 2 ≈ 0.693 chance baseline). Tiny sample, not proof of strength.

## Policy head reinforcement learning (from scratch)

OpenSnake also includes a **policy head** learned from self-play (`src/selfplay_policy.rs`). It is honest about its scope: there is **no framework ML/RL, no GPU, no neural network**. The engine plays against itself, generates its own games, and learns a **linear policy** (piece × square features, 5×64) over the legal moves of each position, with a softmax over the moves and cross-entropy on the move actually played.

- `selfplay policy train [games] [depth] [epochs] [lr]` makes OpenSnake play against itself and fits the linear policy by SGD with L2 on the cross-entropy loss. Defaults: 50 games, depth 2, 100 epochs, lr 0.05.
- The policy is **only a move-ordering head**: the root moves are sorted by the policy score before the principal search, without changing legality or the final best move (the best move is still the max over all root moves after the re-sort). It is therefore **not** a replacement of the evaluation.
- The model is saved/loaded: `selfplay policy save <file>`, `selfplay policy load <file>`, `selfplay policy clear`, `selfplay policy status`.
- `setoption name UseSelfPlayPolicy value true` activates the policy head for the next search; `SelfPlayPolicyWeightsPath` loads a saved policy. Default is **off**.

Honest limits:
- No framework, no GPU, no deep network. This is a small linear policy on piece-square features.
- Small sample; **no strength gain is claimed**. Default `UseSelfPlayPolicy=false`.

## NNUE full training (backprop on both layers, from scratch)

OpenSnake includes a **real NNUE HalfKP network trained by backpropagation** (`src/nnue_full.rs`), still dependency-free and pure Rust. It is honest about its scope: a small network (40,960 HalfKP features → 256 hidden ReLU → mg/eg output) trained on self-play games, no framework, no GPU.

- `nnue full train [games] [depth] [epochs] [lr]` makes OpenSnake play against itself, runs forward + backward passes on every position, and updates **both layers** (w1+b1+w2+b2) by SGD with L2. Defaults: 50 games, depth 3, 100 epochs, lr 0.05.
- The trained weights are saved to `nnue_full_weights.bin` (binary format, ~42 MB) and can be loaded with:
  - `nnue full load <file>` (UCI command), or
  - `setoption name NNUEFullWeightsPath value <file>`.
- `nnue full clear` removes the custom weights and falls back to the deterministic PRNG weights. `nnue full status` shows whether custom weights are active.
- `setoption name UseNNUEFull value true` blends the trained NNUE with the classical evaluation; `NNUEFullPct` (default 30) controls the blend. Default is **off**.
- To use it in play: `setoption name UseNNUEFull value true` + `setoption name NNUEFullWeightsPath value nnue_full_weights.bin`.

Honest limits:
- Rebuilds the accumulator from bitboards on every evaluation, so it is **much slower** than the classical path. Off by default.
- Small network, small sample; **no strength gain is claimed**. Default `UseNNUEFull=false`.
- Self-play can reinforce its own biases.

# Cute Chess

U can add OpenSnake as a normal UCI engine, nothing special to install. Example `engines.json`:

```json
[
  {
    "name": "OpenSnake",
    "command": "C:\\...\\OpenSnake.exe",
    "protocol": "uci"
  }
]
```

Then just start a match/tournament from the GUI or CLI (`cutechess-cli -engine cmd=OpenSnake.exe proto=uci -engine cmd=Other.exe proto=uci -each tc=5+0.05`). The engine only answers after `uci`, handles `isready` during search, reacts to `stop`, and sends `bestmove 0000` when there's no legal move. Options exposed: the 25 classic UCI ones plus all 87 advanced ones listed in **UCI options** above (Cute Chess just passes unknown options to the engine, it doesn't need to know them).

Self-play against itself, with `baron30.bin` and colors swapped (`-repeat`) so the games don't always start the same way:

```bat
cutechess-cli -engine cmd="OpenSnake.exe" proto=uci name=OpenSnake-A -engine cmd="OpenSnake.exe" proto=uci name=OpenSnake-B -each tc=5+0.3 book="C:\Program Files (x86)\Cute Chess\baron30.bin" bookdepth=8 -games 2 -rounds 1 -repeat -concurrency 1 -pgnout selfplay_OpenSnake.pgn
```

To get an Elo ranking from that PGN, use [Ordo](https://github.com/jhaglund/ordo) (not included in this repo):

```bat
ordo-win64.exe -p selfplay_OpenSnake.pgn -s 1000 -o rating.txt
```

`-s 1000` adds the statistical error margin. Two instances of the same engine should come out at the same rating (difference ≈ 0), but with only a few games the ± error is huge — play more rounds to narrow it.

## Known engines & matches (10 games, 5 White / 5 Black)

### List of known engines

There is no single global registry; here are the sources consulted + what is installed.

**Known locally / Cute Chess (`%APPDATA%\cutechess\engines.json` + disk scan):**
- **OpenSnake** (`target\release\OpenSnake.exe`, this engine).
- **stockfish** (`stockfish-windows-x86-64-universal.exe`, Stockfish 19 64-bit universal, CCRL ~3649).
- (Cute Chess `cutechess-cli.exe` is not a UCI engine.)

**Known rankings (not installed by default; list provided for reference):**
- **CCRL 40/15** (computerchess.org.uk/ccrl/4040): **4838 programs**; top of the ranking ~3630–3649 Elo: Stockfish 19, Triumviratus 8.0, Reckless 0.9.0, PlentyChess 7.0, pawnocchio 2.0.1, Gaia 4.4.3, Torch v4d, Coda 0.9.4, Integral v8, Cinder 0.6.1, Obsidian 16.0, Alexandria 9.0, Hobbes 3.0, Stormphrax 8.0, Viridithas 20.0, Caissa 2.0, Berserk 14, Komodo Dragon 3.3, Lc0 0.28, Houdini 6, Koivisto 9.0, Ethereal 14.25, Arasan 25.2, Crafty 25.2, GNU Chess 5.60…
- **GitHub open-source**: Berserk (jhonnold/berserk), Stormphrax (Ciekce/Stormphrax), Viridithas (cosmobobak/viridithas), Koivisto (Luecx/Koivisto), Aconcagua (gabtar/aconcagua), Lc0 (lczero), Stockfish (official-stockfish/Stockfish), Arasan (jdart1/arasan)…

### Matches actually played against OpenSnake

**Full strength** setting: OpenSnake `option.UCI_LimitStrength=false` (→ internal `UCI_Elo=9999`, depth 12, no intentional errors); opponents **without** `UCI_LimitStrength`. `tc=5+0.05`, `-concurrency 1`, `-games 2 -rounds 5` (= **10 games, 5 White / 5 Black each**). OpenSnake result **W-L-D**.

| Opponent (known engine) | Source | OpenSnake result | PGN |
|---|---|---|---|
| **stockfish** (Stockfish 19 64-bit universal) | local + CCRL #1 | **0–10** | `game report\opensnake_max_vs_stockfish_10.pgn` |
| **Berserk 14** | GitHub jhonnold/berserk | **0–10** | `game report\elo_opensnake_vs_Berserk-14.pgn` |
| **Stormphrax 8.0** | GitHub Ciekce/Stormphrax | **0–10** | `game report\elo_opensnake_vs_Stormphrax-8.pgn` |
| **Viridithas 20.0** | GitHub cosmobobak/viridithas | **0–10** | `game report\elo_opensnake_vs_Viridithas-20.pgn` |
| **Koivisto 9.0** | GitHub Luecx/Koivisto | **0–10** | `game report\elo_opensnake_vs_Koivisto-9.pgn` |

**Honesty / limits:**
- **Not all known engines**: there are ~4838 CCRL engines + many on GitHub. We cannot face all engines **without their binaries**. Only the engines that were actually runnable (installed or downloaded) were launched; the others are listed above. No result is invented.
- **Honest result**: OpenSnake (~1350–1450 Elo measured, see "Maximum ELO") **loses all its matches** against these known engines (CCRL ~3500+); **no win, no draw** in this short format.
- **Berserk** needs its NNUE network (`berserk-*.nn`) next to the executable; a network problem would make it weaker.
- Opponents **downloaded** outside the repository into `%TEMP%\opencode\engines` (does not modify OpenSnake, **no dependency** added to the engine). External binaries, not integrated Stockfish code.
- Sample of **10 games**: high variance, no robust statistical ranking. For a rating, play more rounds + **Ordo**/Bayeselo.

### Measured maximum ELO of OpenSnake

Distinguish the **setting** `UCI_Elo` (1–9999, max 9999) from the **actually measured strength**. At `UCI_LimitStrength=false` (→ internal 9999, depth 12), vs **Stockfish UCI_LimitStrength @1320** (minimum anchor), `tc=5+0.05`, concurrency 1:
- **32 games**: OpenSnake **18–11–3**, score 0.609, **+77.2 ± 122.5 Elo**, LOS 90.3% → anchor 1320 + ~77 ≈ **~1400**.
- **+8 short games**: pooled **40 games 20–16–4**, score 0.55 → **~1355**.
- **Sanity vs unrated Stockfish**: ~2/3 vs skill 0, ~1/3 vs skill 1, ~1/3 vs @1320; **0–10** vs full-strength Stockfish above.
- **Honest estimate of real max ELO: ~1350–1450, ±~120.** Not 9999. Not FIDE-calibrated; imperfect Stockfish anchor (1320 floor).

### Reproduce
```bat
set SF=C:\Users\imperiex\Documents\chessengine\stockfish\stockfish-windows-x86-64-universal.exe
"C:\Program Files (x86)\Cute Chess\cutechess-cli.exe" -engine cmd="target\release\OpenSnake.exe" proto=uci name=OpenSnake option.UCI_LimitStrength=false -engine "cmd=%SF%" proto=uci name=stockfish -each tc=5+0.05 -games 2 -rounds 5 -concurrency 1 -pgnout match.pgn -recover
```
