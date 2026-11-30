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
- Better eval ---> It's not just "count the pieces" anymore, it also looks at where they stand, pawns, king safety, mobility, pins/forks and all that nerdy shi (plus an optional NNUE, but its weights are not trained, don't get too excited)
- Move ordering ---> It tries TT moves, captures with SEE, killer moves and history first so it can throw away the trash faster
- MultiPV / Hash / AnalyseMode ---> U can ask for many lines, set the table size and make it think without a time limit (handy for analysis)
- Cute Chess ready ---> Full UCI handshake and async `isready` / `stop` / `ucinewgame` (even while it's thinking), so u can just point Cute Chess at the .exe and run games
- Human timing ---> Low ELO don't play instantly anymore (delay from ELO: 200 ≈ 2,3 s, 1500 ≈ 1 s, 9999 ≈ 0,2 s), configurable in ms with `MoveDelay` + `MoveDelayJitter` for a time range
- Paramètres partout ---> 82 options avancées en plus des classiques (évaluation, recherche, temps, livre d'ouvertures), toutes annoncées par `uci`, comprises par `setoption` et réellement utilisées (no fake option crap)
- Opening book optionnel ---> petit livre intégré en Rust (`UseBook`), pas de fichier PolyGlot à télécharger, et il respecte le délai humain
- Bitboards + magics + threads + SIMD + tablebases + SPRT + NNUE ---> l'échiquier est aussi représenté en 64 bits, les tours/fous/dames sortent d'une table de magics, le matériel/PST sont mis à jour incrémentalement, `Threads` répartit les coups racine sur plusieurs cœurs, l'évaluation traite les bitboards par lots vectorisés, `SyzygyPath` prépare le probing des tablebases (décodage binaire pas encore écrit, donc probe = `None`), le SPRT compare statistiquement deux moteurs, et `UseNNUE` active un réseau HalfKP aux poids non entraînés (juste du Rust propre)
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

**Exemple:**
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

`uci` annonce **104 options** : 22 classiques (dont `Threads`, `Ponder`, `SyzygyPath`, `SyzygyProbePieces`, `UseNNUE` et les 5 options SPRT) + 82 paramètres avancés. `setoption` est insensible à la casse et accepte aussi `_` / `-` dans les noms (`setoption name eval_mobility value 200` = `EvalMobility`). Les réglages survivent à `ucinewgame` ; `setoption name Reset` remet tout à zéro (`Threads` revient à 1, `Ponder` revient à false, `SyzygyPath` est vidé, `UseNNUE` revient à false, le SPRT est réinitialisé). Aucune option n'est décorative : chaque valeur modifie l'évaluation, la recherche, le temps ou le nombre de threads (sauf `Syzygy*`, voir la section tablebases : l'interface est réelle mais le décodage binaire n'est pas encore écrit).

Classiques : `UCI_Elo` (1–9999), `UCI_LimitStrength`, `Hash` (1–1024 Mo), `Threads` (1–64, split des coups racine), `MultiPV` (1–10), `UCI_AnalyseMode`, `MoveDelay`, `MoveDelayJitter`, `UCI_ShowWDL`, `Debug`, `Ponder`. Boutons : `ClearHash`, `ClearHistory`, `Reset`.

**Évaluation (21)** — poids en pour-cent, 0 = terme désactivé, 100 = valeur d'origine, 200 = deux fois plus fort :

| Option | Rôle |
|---|---|
| `EvalMaterial`, `EvalPST` | Matériel et tables case-pièce |
| `EvalPawnStructure`, `EvalPassedPawn`, `EvalDoubledPawn`, `EvalIsolatedPawn` | Structure de pions et pions passés |
| `EvalRookFiles`, `EvalBishopPair`, `EvalMobility`, `EvalKingSafety`, `EvalThreats` | Termes positionnels / tactiques |
| `Tempo`, `TaperedEval` | Bonus au camp au trait, interpolation milieu de jeu / finale |
| `UseTacticalPatterns`, `TacticalPatternsPct` | Bonus pour clouages, fourchettes et batteries (perspective blanche, activé par défaut) |
| `UseAdaptiveEval` | Ajustement borné (±40 cp) selon le déséquilibre matériel / la paire de fous / la sécurité du roi (désactivé par défaut) |
| `ValuePawn`, `ValueKnight`, `ValueBishop`, `ValueRook`, `ValueQueen` | Valeurs des pièces (centipions), utilisées aussi pour l'ordre des coups et le pruning |

**Recherche (46)** — coupeurs et heuristiques activables séparément, pour tester réellement ce qui apporte des Elo :

| Option | Rôle |
|---|---|
| `UseTT`, `TTReplacement` | Table de transposition, stratégie de remplacement (0 = plus profonde, 1 = toujours, 2 = jamais) |
| `UseKillerMoves`, `UseHistory`, `UseMVVLVA`, `UseSEEOrdering` | Ordonnancement : killers, historique, MVV-LVA, SEE |
| `UsePVS`, `UseLMR`, `LMRMinDepth`, `LMRMinMove`, `LMRDivisor`, `LMRMaxReduction` | PVS et réduction des coups tardifs |
| `UseNullMove`, `NullMoveMinDepth`, `NullMoveReduction`, `NullMoveDivisor` | Null move pruning réglable |
| `UseLMP`, `LMPMarginBase`, `LMPMarginDepth` | Late move pruning des coups silencieux tardifs |
| `UseIIR`, `IIRMinDepth`, `IIRMinMove`, `IIRReduction` | Internal iterative reduction (bornes rapides avant recherche complète) |
| `UseFutility`, `FutilityMinDepth`, `FutilityMargin` | Futility pruning réglable |
| `UseAspiration`, `AspirationWindow` | Fenêtres d'aspiration autour du score précédent |
| `UseCheckExtension`, `CheckExtensionMaxPly` | Extension quand le roi est en échec |
| `UseTacticalSafety`, `TacticalSafetyDepth` | Vérifie sur N plis qu'un coup ne perd pas de matériel (10 par défaut) |
| `UseQuiescence`, `QuiescenceSEEMargin`, `UseDeltaPruning`, `DeltaMargin` | Quiescence, filtre SEE et delta pruning |
| `NodeLimit`, `NpsLimit` | Limite de nœuds / nœuds par seconde (aussi `go nodes X`) |
| `EloErrorScale`, `EloDepthOffset`, `DepthFloor`, `DepthCeiling`, `MaxDepth`, `RandomSeed` | Calibration ELO, bornes de profondeur (plafond global 1–64), seed reproductible |
| `Contempt`, `DrawScore` | Marge de non-égalité et score donné au pat |

**Temps (12)** — pour affiner le comportement en blitz sans perdre au chrono :

| Option | Rôle |
|---|---|
| `MoveOverhead`, `MinThinkTime`, `MaxTimePct`, `MarginPct`, `MarginMinMs` | Sécurité temps, plancher et marge |
| `IncrementPct`, `MovesToGoDefault` | Part de l'increment, nombre de coups supposés si le GUI ne l'envoie pas |
| `DelayCapPct`, `DelayNumerator`, `DelayOffset`, `DelayMinMs`, `DelayMaxMs` | Formule du délai « humain » : `numerator / (offset + Elo)`, bornée puis plafonnée |

**Livre d'ouvertures (3)** — petit livre intégré, **désactivé par défaut**, sans fichier externe (ce n'est pas un livre PolyGlot) :

| Option | Rôle |
|---|---|
| `UseBook` | Active le livre ; ignoré en analyse, `go infinite`, `go depth` et `go nodes` |
| `BookMaxPly` | Nombre max de coups déjà joués depuis `startpos` où le livre s'applique (1–20) |
| `BookRandomness` | 0 = toujours la ligne principale, 100 = choix aléatoire parmi les coups du livre (reproductible si `RandomSeed` est fixé) |

Le livre ne s'applique que si la position vient de `position startpos ... moves ...` (pas un FEN arbitraire), et le délai `MoveDelay` / ELO reste respecté avant `bestmove`.

`go searchmoves e2e4 d2d4` limite la racine à ces coups. `debug on` affiche un `info string` avec les paramètres effectifs ; `UCI_ShowWDL true` ajoute des lignes `wdl W D L` après les scores.

# Perfs / architecture

Le plateau garde une case par pièce **et** des bitboards synchronisés. `Board::set()` est le seul point d'écriture : il met à jour les bitboards par couleur/piece, les compteurs de matériel, la phase MG/EG et les accumulateurs PST. `make_move()`, la génération de coups et `attackers_to()` passent par ces bitboards, donc plus de scan 1..64 à chaque appel.

Les glisseurs utilisent de vrais **magic bitboards** (`src/bits.rs`) : magics générées pour ce projet, tables d'attaques construites une seule fois au premier accès, puis une multiplication + un accès mémoire par tour/fou/dame. `popcount` utilise l'instruction `POPCNT` si le CPU la supporte. Les tables sont vérifiées contre les attaques par rayons pour **toutes** les occupations pertinentes des 64 cases.

Les colonnes de pions et les masques « pion passé » sont maintenant des tables de bitboards (`FILE_MASKS`, `PASSED_PAWN_MASK`) : plus de double boucle pion × pion adverse dans l'évaluation. Les tests comparent ce chemin vectorisé à l'ancienne version scalaire sur plusieurs FEN.

Évaluation incrémentale : matériel, compteurs de pièces, phase et PST sont maintenus coup par coup ; `evaluate_with()` ne reconstruit plus ces termes. Les tests comparent l'évaluation après une suite de coups (roque inclus) avec une reconstruction complète depuis la FEN exportée, y compris après changement de poids et avec `TaperedEval false`.

Mesures sur `target\release\OpenSnake.exe` (même machine) :

| Version | `bench 5` | Nœuds | NPS |
|---|---:|---:|---:|
| Avant bitboards | 0,660 s | 4 865 609 | 7 371 299 |
| Bitboards + rayons | ~0,46 s | 4 865 609 | ~10 500 000 |
| Bitboards + magics | ~0,38–0,41 s | 4 865 609 | ~11,8–12,7 M |

`bench 6` : **119 060 324** nœuds en 9,70 s (~12 280 118 nps). Les perfts 5 et 6 restent exacts. Le NNUE n'est pas entretenu à chaque coup : sans `UseNNUE`, il ne coûte rien au perft ni à la recherche classique.

## Multithreading

`option name Threads type spin default 1 min 1 max 64` est une vraie option : `setoption name Threads value 4` répartit les coups de la racine entre 4 threads. Chaque thread a ses killers/historique locaux, mais ils partagent la table de transposition (64 shards), le compteur de nœuds global, la meilleure borne racine et le drapeau d'arrêt. `stop`, `quit` et `ucinewgame` arrêtent tous les threads en quelques millisecondes. `Threads 1` garde exactement l'ancien chemin mono-thread (donc le déterminisme d'avant).

Mesures `go depth N` sur `position startpos`, analyse mode (même machine, une répétition) :

| `Threads` | `go depth 8` | `go depth 9` | NPS approx. |
|---:|---:|---:|---:|
| 1 | 122 ms | 221 ms | ~0,65 M |
| 4 | 94 ms | 150 ms | ~1,5–1,8 M |
| 8 | 98 ms | — | ~2,8 M |

Le gain dépend de la position et de la profondeur : à très faible profondeur, le coût de création des threads peut dépasser le bénéfice. Comme dans la plupart des moteurs multithread, les écritures TT concurrentes rendent le score exact dépendant du timing ; le coup joué reste toujours légal. `go nodes` compte les nœuds de **tous** les threads.

## SIMD

`src/simd.rs` fournit un petit noyau vectoriel **sans dépendance**, avec détection au runtime (`OnceLock`) et des résultats identiques quel que soit le chemin :

- `any_nonzero4()` teste 4 bitboards en une comparaison AVX2 (`vpcmpeqq` + `vpmovmskb`). C'est utilisé par l'évaluation des pions passés : 4 pions traités par paquet au lieu d'une boucle imbriquée.
- `popcount4()` compte 4 mots en parallèle. Sur une CPU AVX-512 VPOPCNTDQ, c'est un seul `_mm512_popcnt_epi64`. Sinon, LLVM auto-vectorise 4 × `count_ones()` en SWAR SSE2 (`psrlw`/`pand`/`psadbw`), ce qui s'est avéré **plus rapide** que la variante AVX2 `pshufb`+`psadbw` gardée et testée dans le module.
- Sur les autres architectures, tout retombe sur du scalaire (`count_ones()` / boucle).

`debug on` affiche le backend réel dans `info string ... simd <backend>` (ici : `avx2+swar`). `cargo test` vérifie `popcount4` et `any_nonzero4` contre la référence scalaire, y compris l'implémentation AVX2 quand le CPU la propose.

L'évaluation est appelée des millions de fois par partie : le regroupement par 4 et les masques de pions passés font passer `go depth 12` (`position startpos`, analyse mode) de **2 637 ms** à **2 006 ms** pour exactement le même nombre de nœuds (1 107 065) et le même score. `go depth 13` : **2 976 ms** pour 1 684 510 nœuds. Le gain vient surtout de la suppression de la double boucle et du traitement par lots ; SIMD et vectorisation sont les mécanismes qui le rendent possible. Le `bench` (perft) est inchangé : **4 865 609** nœuds en ~0,39 s (~12,5 M nps) et **119 060 324** nœuds en ~9,64 s pour le perft 6.

## Ponder

`option name Ponder type check default false` est une vraie option : `setoption name Ponder value true` active la recherche de fond.

Quand `Ponder` est activé, `go ... ponder` répond avec `bestmove <coup> ponder <coup_attendu>` : le moteur joue son coup et calcule en arrière-plan le coup qu'il juge le plus probable pour l'adversaire. Si l'adversaire joue effectivement ce coup (`ponderhit` après `position ... moves <notre_coup> <coup_attendu>`), le moteur relance immédiatement une recherche bornée (`go depth 6`) sur la position mise à jour et répond sans attendre. Si le coup attendu ne vient pas, `position` / `stop` / un nouveau `go` arrêtent la recherche de fond.

`Reset` et `position` réinitialisent l'état du ponder ; le ponder n'est jamais activé en mode analyse ni sur un FEN arbitraire sans historique.

## Syzygy Tablebases

`option name SyzygyPath type string default ` et `option name SyzygyProbePieces type spin default 6 min 1 max 10` sont annoncées et comprises par `setoption` : le chemin est mémorisé, le nombre de pièces est compté et le nom de fichier Syzygy est construit (`KQvK.rtbw`, `KRRvK.rtbz`, etc.).

Par contre, le **décodage binaire des fichiers `.rtbw` / `.rtbz` n'est pas encore implémenté** (`src/syzygy.rs` garde un `TODO` explicite). Concrètement, `probe_wdl()` / `probe_dtz()` retournent toujours `None` et l'évaluation classique prend le relais : ne t'attends pas à un gain de force avec des tablebases pour l'instant. Le moteur fonctionne évidemment très bien sans elles.

`Reset` vide `SyzygyPath` et remet `SyzygyProbePieces` à 6.

## SPRT (Sequential Probability Ratio Test)

Le SPRT est un test statistique séquentiel pour comparer la force de deux moteurs. Il calcule un rapport de vraisemblance (LR) à chaque nouvelle partie et s'arrête quand on peut conclure, avec des risques d'erreur donnés, que le nouveau moteur est meilleur (H1) ou n'est pas meilleur (H0).

Options UCI :
- `SprtElo0` (défaut -5) : différence de Elo sous H0 (nouveau moteur pas meilleur si <= cette valeur).
- `SprtElo1` (défaut 5) : différence de Elo sous H1 (nouveau moteur meilleur si >= cette valeur).
- `SprtAlpha` (défaut 5, en %) : risque d'erreur type I.
- `SprtBeta` (défaut 10, en %) : risque d'erreur type II.
- `SprtModel` (défaut Elo) : modèle statistique utilisé.

Commande d'extension (non-standard UCI, pour les scripts de test) :
- `sprt result win|draw|loss` : enregistre une partie et met à jour le LR.
- `sprt reset` : réinitialise l'état SPRT.
- `sprt status` : affiche `info string sprt games N score X lr Y decision Z`.

La décision SPRT est aussi affichée dans `debug on` via la ligne `info string ... sprt_games N sprt_score X sprt_lr Y sprt_decision Z`.

Sans parties enregistrées, le SPRT reste en état `continue` et n'affecte pas le jeu.

## NNUE (Efficiently Updatable Neural Network)

`option name UseNNUE type check default false` active un réseau HalfKP simplifié **en plus** de l'évaluation classique : le score final est un mélange fixe 70 % classique + 30 % NNUE.

Architecture :
- Caractéristiques HalfKP : une caractéristique par pièce (sauf les rois), indexée par (côté, case du roi, type de pièce, case relative au roi). 40 960 caractéristiques au total.
- Couche cachée : 256 neurones avec ReLU.
- Couche de sortie : milieu de jeu (mg) et finale (eg), avec tapered selon la phase de la partie.
- Poids : déterministes, générés par un PRNG (xorshift64*) à seed fixe. Ils ne sont **pas entraînés** : avec `UseNNUE` activé, le moteur jouera différemment de l'évaluation classique mais pas forcément mieux.

L'accumulateur est reconstruit depuis les bitboards à chaque évaluation NNUE. Il n'est pas mis à jour dans `Board::set()` : comme l'option est désactivée par défaut, le perft et la recherche classique ne payent rien pour ce réseau.

Commande `UseNNUE` : `setoption name UseNNUE value true` active le mélange avec le réseau NNUE, `false` (défaut) revient à l'évaluation classique pure. `Reset` le remet à false.

Sans entraînement, la case "NNUE avec poids entraînés" reste ouverte dans `todo.md`.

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

Then just start a match/tournament from the GUI or CLI (`cutechess-cli -engine cmd=OpenSnake.exe proto=uci -engine cmd=Other.exe proto=uci -each tc=5+0.05`). The engine only answers after `uci`, handles `isready` during search, reacts to `stop`, and sends `bestmove 0000` when there's no legal move. Options exposed: the 22 classic UCI ones plus all 82 advanced ones listed in **UCI options** above (Cute Chess just passes unknown options to the engine, it doesn't need to know them).

Self-play against itself, with `baron30.bin` and colors swapped (`-repeat`) so the games don't always start the same way:

```bat
cutechess-cli -engine cmd="OpenSnake.exe" proto=uci name=OpenSnake-A -engine cmd="OpenSnake.exe" proto=uci name=OpenSnake-B -each tc=5+0.3 book="C:\Program Files (x86)\Cute Chess\baron30.bin" bookdepth=8 -games 2 -rounds 1 -repeat -concurrency 1 -pgnout selfplay_OpenSnake.pgn
```

To get an Elo ranking from that PGN, use [Ordo](https://github.com/jhaglund/ordo) (not included in this repo):

```bat
ordo-win64.exe -p selfplay_OpenSnake.pgn -s 1000 -o rating.txt
```

`-s 1000` adds the statistical error margin. Two instances of the same engine should come out at the same rating (écart ≈ 0), but with only a few games the ± error is huge — play more rounds to narrow it.
