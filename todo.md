# OpenSnake — TODO

> Liste des améliorations du moteur, classées par priorité.
> Légende : ✅ fait · ⬜ à faire · priorité **Critique** > **Haute** > **Moyenne**.

## Déjà en place

| Statut | Fonctionnalité | Détail | Priorité |
|:---:|---|---|---|
| ✅ | Recherche | Iterative deepening, alpha-beta, PVS, quiescence, LMR, futility, null move, aspiration, check extensions | Critique |
| ✅ | Ordonnancement | TT move, MVV-LVA + SEE, killer moves, historique | Haute |
| ✅ | Table de transposition | Hash Zobrist, bornes exact / lower / upper, remplacement et redimensionnement | Haute |
| ✅ | UCI | `uci`, `isready`, `ucinewgame`, `position`, `go`, `stop`, `quit`, MultiPV, Hash, Threads, AnalyseMode, Cute Chess compatible | Critique |
| ✅ | Options avancées | 82 paramètres réels (évaluation, recherche, temps, livre) annoncés par `uci` et appliqués par `setoption`, plus `go nodes` / `go searchmoves` | Haute |
| ✅ | Gestion du temps | `wtime`, `btime`, `winc`, `binc`, `movetime`, `movestogo`, réglages fins via `MoveOverhead` / `Delay*` | Critique |
| ✅ | Option ELO | 1–9999 | Haute |
| ✅ | Évaluation | Matériel + tables case-pièce + structure/tactique, interpolation MG/EG | Haute |
| ✅ | FEN | Import / export | Haute |
| ✅ | Tests & bench | Tests unitaires + intégration, tactique, position, self-play, session Cute Chess, commande `bench` (perft) | Haute |
| ✅ | Performance / architecture | Bitboards, magic bitboards, évaluation incrémentale, `POPCNT` matériel, SIMD (AVX2 / AVX-512 VPOPCNTDQ, fallback SWAR) et multithreading `Threads` 1–64 (~11,8–12,7 M nps au `bench 5`) | Haute |

## 1. Recherche

| Statut | Fonctionnalité | Description | Priorité |
|:---:|---|---|---|
| ✅ | Iterative Deepening | Chercher progressivement à profondeur 1, 2, 3... jusqu'à la limite de temps. | Critique |
| ✅ | Quiescence Search | Continuer à analyser les captures et positions tactiques avant d'évaluer une position. | Critique |
| ✅ | Principal Variation Search (PVS) | Optimiser alpha-beta en analysant les meilleurs coups plus précisément. | Critique |
| ✅ | Null Move Pruning | Éliminer certaines branches en testant un coup fictif. | Haute |
| ✅ | Late Move Reduction (LMR) | Réduire la profondeur des coups moins prometteurs. | Haute |
| ✅ | Futility Pruning | Éviter certaines recherches qui ne peuvent probablement pas améliorer le résultat. | Haute |
| ✅ | Aspiration Windows | Réduire la fenêtre alpha-beta autour de la précédente évaluation. | Haute |
| ✅ | Check Extensions | Approfondir certaines positions où le roi est en échec. | Haute |
| ✅ | Late Move Pruning (LMP) | Élague les coups silencieux tardifs dont l'évaluation statique + marge ne peut pas battre alpha/beta. Gagne des nœuds sans perdre de précision. | Haute |
| ✅ | Internal Iterative Reduction (IIR) | Cherche d'abord les coups silencieux à profondeur réduite pour obtenir une borne fail-soft rapide, puis les réexplore à fond s'ils sont prometteurs. | Haute |
| ✅ | Sécurité matérielle (Tactical Safety) | Vérifie avant chaque coup qu'il ne mène pas à une perte matérielle dans N coups (défaut: 10 plis). Détecte aussi les captures avantageuses/égalisation (pion=1, cavalier/fou=3, tour=5, dame=9). | Haute |

## 2. Ordonnancement des coups

L'ordre dans lequel le moteur teste les coups est extrêmement important.

| Statut | Technique | Description | Priorité |
|:---:|---|---|---|
| ✅ | MVV-LVA | Privilégier les captures intéressantes. | Haute |
| ✅ | Killer Moves | Mémoriser les coups qui ont provoqué des coupures alpha-beta. | Haute |
| ✅ | History Heuristic | Apprendre quels coups sont généralement intéressants. | Moyenne |
| ✅ | SEE (Static Exchange Evaluation) | Estimer si une séquence de captures est avantageuse (ordonnancement + quiescence). | Haute |
| ✅ | TT Move Ordering | Essayer en premier le meilleur coup trouvé dans la table de transposition. | Haute |

## 3. Évaluation

L'évaluation (`src/engine.rs`) combine matériel, tables case-pièce et termes positionnels, interpolés entre milieu de jeu et finale. Reste à calibrer les poids avec des parties de test.

| Statut | Évaluation | Ce qu'elle analyse | Priorité |
|:---:|---|---|---|
| ✅ | Material Evaluation | Valeur des pièces. | Critique |
| ✅ | Piece-Square Tables | Position de chaque pièce (tables générées, miroir pour les Noirs). | Haute |
| ✅ | Pawn Structure | Pions isolés, doublés, passés. | Haute |
| ✅ | King Safety | Bouclier de pions et proximité de la dame adverse. | Haute |
| ✅ | Mobility | Nombre de cases accessibles. | Moyenne |
| ✅ | Bishop Pair | Bonus pour les deux fous. | Moyenne |
| ✅ | Passed Pawns | Bonus pour les pions passés. | Moyenne |
| ✅ | Rook Files | Tours sur colonnes ouvertes et semi-ouvertes. | Moyenne |
| ✅ | Threat Evaluation | Menaces contre les pièces adverses. | Haute |
| ✅ | Tactical Patterns | Clouages absolus/relatifs, fourchettes et batteries, du point de vue des Blancs ; position initiale = 0. Options `UseTacticalPatterns` / `TacticalPatternsPct`. | Haute |
| ✅ | Adaptive Eval | Ajustement borné (±40 cp) selon matériel, paire de fous et sécurité du roi ; option `UseAdaptiveEval`, désactivée par défaut. | Moyenne |
| ✅ | Tapered Eval (MG/EG) | Deux scores (milieu / finale) interpolés selon la phase. | Haute |

Évaluation par phase de jeu :

- **Opening** : développement et contrôle du centre.
- **Middlegame** : sécurité du roi, activité des pièces.
- **Endgame** : activité du roi, promotion des pions.

## 4. NNUE

✅ **NNUE (Efficiently Updatable Neural Network)** — *implémenté (simplifié)*

Technologie utilisée par Stockfish pour évaluer les positions avec un réseau de neurones spécialisé.

Au lieu de simplement utiliser des règles comme :

```rust
score += material_value;
score += mobility_bonus;
score += king_safety;
```

…on ajoute un réseau neuronal HalfKP simplifié avec des poids déterministes (non entraînés) à l'évaluation classique.

**État réel, sans se raconter d'histoire :**

- Le réseau donne une signature positionnelle différente, mais il n'est **pas plus fort** tant que les poids ne sont pas entraînés.
- Le mélange 70/30 garde une base matérielle cohérente : c'est une sécurité, pas une preuve de force.
- Il reste une bonne base pour brancher un vrai entraînement plus tard.

**Implémentation :** `src/nnue.rs` — caractéristiques HalfKP, couche cachée **256 neurones** ReLU, sortie mg/eg, poids déterministes (PRNG seed fixe, init structurée près de zéro). Évaluation hybride : **70 % classique + 30 % NNUE**, activée par l'option UCI `UseNNUE` (défaut : false). L'accumulateur est reconstruit depuis les bitboards à chaque appel NNUE, donc le perft et la recherche classique ne paient rien pour ce réseau. Poids non entraînés : à utiliser comme référence, pas pour jouer fort.

**Pour battre Stockfish**, il faudrait entraîner les poids sur des millions de parties (ce qui dépasse le cadre d'un projet from-scratch sans dataset).

## 5. Performance / architecture

Rust est rapide, mais l'architecture peut encore être optimisée.

| Statut | Optimisation | Détail | Priorité |
|:---:|---|---|---|
| ✅ | Bitboards | Bitboards par couleur et par pièce maintenus par `Board::set()`, utilisés par le move gen, `attackers_to()` et l'évaluation. | Critique |
| ✅ | Magic Bitboards | Magics générées pour le projet, tables d'attaques initialisées une fois, vérifiées contre les rayons pour toutes les occupations. | Critique |
| ✅ | Incremental Evaluation | Matériel, compteurs, phase MG/EG et PST mis à jour à chaque coup, comparés à une reconstruction FEN dans les tests. | Haute |
| ✅ | Zobrist Hashing | Identifier rapidement les positions. | Critique |
| ✅ | Transposition Table | Cache des positions (profondeur, score, borne, meilleur coup). | Critique |
| ✅ | Optimized TT | Remplacement par profondeur, éviction des entrées peu profondes, taille configurable, 64 shards partagés entre threads. | Haute |
| ✅ | Multithreading | Option UCI `Threads` (1–64) : split des coups racine, TT sharded, compteur de nœuds et borne alpha/beta racine partagés, arrêt coopératif. | Haute |
| ✅ | SIMD | `src/simd.rs` : tests de 4 bitboards en AVX2, popcount par lots en AVX-512 VPOPCNTDQ, fallback SWAR auto-vectorisé ; détection runtime et tests de parité. | Moyenne |

**Mesures du 30/11/2026** — `bench 5` passe de **7 371 299 nps** (avant bitboards) à **~11,8–12,7 M nps** avec les magics, sans changer le nombre de nœuds (4 865 609 ; mesuré à 0,385 s / 12 631 577 nps). `bench 6` : 119 060 324 nœuds en 9,70 s (~12 280 118 nps). Avec `Threads 4`, `go depth 8` passe de 122 ms à 94 ms et `go depth 9` de 221 ms à 150 ms sur `position startpos`. Le batching SIMD de l'évaluation fait passer `go depth 12` de 2 637 ms à 2 006 ms pour le même nombre de nœuds et le même score ; `go depth 13` : 2 976 ms. Les écritures TT concurrentes rendent le score dépendant du timing au-delà d'un thread ; `Threads 1` reste déterministe. `Sprt*` et `UseNNUE` annoncés et utilisés ; `SyzygyPath` annoncé mais décodage binaire pas encore écrit (probe = `None`). Poids NNUE non entraînés (référence uniquement).

## 6. UCI & fonctionnalités

| Statut | Fonctionnalité | Utilité | Priorité |
|:---:|---|---|---|
| ✅ | MultiPV | Afficher les N meilleures variantes (`info ... multipv`). | Haute |
| ✅ | MoveDelay / timing ELO | Délai de réflexion dérivé de l'ELO (bas ELO plus lent), configurable en ms + plage aléatoire, plafonné via `DelayCapPct` pour éviter les pertes au temps. | Haute |
| ✅ | UCI_AnalyseMode | Mode analyse sans contrainte de temps ni erreur ELO. | Moyenne |
| ✅ | Debug / UCI_ShowWDL | `debug on` affiche les paramètres effectifs, `UCI_ShowWDL` ajoute des lignes `wdl W D L`. | Moyenne |
| ✅ | Paramètres UCI avancés | Poids d'évaluation, toggles de recherche, profondeur/erreur ELO, limite de nœuds/NPS, overhead et marges de temps. | Haute |
| ✅ | Livre d'ouvertures optionnel | `UseBook` + `BookMaxPly` + `BookRandomness`, livre intégré réduit, ignoré en analyse et sur FEN arbitraire. | Moyenne |
| ✅ | UCI_Elo | Limiter la force du moteur (1–9999). | Haute |
| ✅ | Hash option | Configurer la mémoire utilisée (1–1024 Mo). | Moyenne |
| ✅ | Threads option | Annoncée par `uci` (1–64), réellement utilisée : split des coups racine et TT/nœuds/borne partagés. | Moyenne |
| ⬜ | Syzygy Tablebases | Options UCI `SyzygyPath` + `SyzygyProbePieces` annoncées et comprises : chemin mémorisé, nom de fichier `.rtbw` / `.rtbz` construit. Le **décodage binaire reste à écrire** : `probe_wdl()` / `probe_dtz()` retournent toujours `None`, l'évaluation classique prend le relais. | Moyenne |
| ✅ | Opening Book | Petit livre intégré en Rust (`UseBook`, `BookMaxPly`, `BookRandomness`), optionnel et sans fichier externe — **pas** un livre PolyGlot. | Moyenne |
| ✅ | Ponder | Option UCI `Ponder` (default false) : `go ... ponder` répond `bestmove <coup> ponder <attendu>` ; `ponderhit` relance une recherche bornée sur la position adverse. | Moyenne |
| ✅ | WDL Output | Afficher les probabilités Win / Draw / Loss via `UCI_ShowWDL` (estimation approximative). | Moyenne |

## 7. Tests & validation

Un moteur qui compile et trouve un coup légal n'est pas forcément un bon moteur.

| Statut | Test | Objectif | Priorité |
|:---:|---|---|---|
| ✅ | Tests unitaires / intégration | UCI, moteur, table de transposition. | Critique |
| ✅ | Perft (`bench`) | Vérifier la génération des coups légaux et mesurer les nodes/sec. | Critique |
| ✅ | Cohérence des magics | Comparer chaque table de glisseur aux attaques par rayons sur toutes les occupations pertinentes. | Haute |
| ✅ | Tactical Tests | SEE gagnant/perdant et mat en un trouvé par la recherche. | Haute |
| ✅ | Position Tests | Cavalier central, pion passé, couple de fous. | Haute |
| ✅ | Self-play | Séquence de coups légaux contre lui-même (ELO bas). | Moyenne |
| ✅ | SPRT | `src/sprt.rs` : test séquentiel (elo0, elo1, alpha, beta), commande `sprt result/ reset/ status`, affichage dans `debug on`. | Moyenne |
| ⬜ | ELO Testing | Mesurer sa force contre d'autres moteurs. | Moyenne |

✅ **Compatibilité Cute Chess validée** : handshake asynchrone (`uci` → `uciok`, `isready` → `readyok` même pendant la recherche), `ucinewgame`, `stop` pendant `go infinite`, gestion de `wtime`/`btime`/`winc`/`binc`/`movestogo`/`movetime`, et tests d'intégration `tests/cutechess.rs` qui pilent le vrai `.exe`. Self-play réel avec `baron30.bin` + `-repeat` (couleurs inversées) fonctionne. Correction au passage : les droits de roque n'étaient pas conservés après un coup normal, ce qui désynchronisait le moteur et produisait des coups illégaux (`tests/castling.rs`). Outil utilisé pour organiser des tournois entre moteurs.

> Comparer chaque nouvelle version à la précédente. Une modification qui semble intelligente peut en réalité faire perdre des Elo.

### Calibration de l'option ELO

`setoption name Elo value 1500` est une bonne idée, mais un moteur ne devient pas automatiquement un moteur à 1500 Elo en changeant simplement une valeur. Il faut contrôler sa force via :

- la réduction de la profondeur de recherche ;
- la probabilité de sélectionner un coup moins bon ;
- la limitation du temps de réflexion ;
- la réduction de la précision de recherche.

Et idéalement, calibrer ces paramètres avec des milliers de parties.

✅ **Plage ELO 1–9999 validée** : tests qui balayent **chaque valeur** de 1 à 9999 et vérifient que profondeur, probabilité d'erreur, `top_n` et délai restent dans les bornes et évoluent toujours dans le bon sens. Le parser UCI accepte aussi toutes les valeurs 1–9999 (hors bornes ramenés à 1 ou 9999).

## 8. Roadmap

| Horizon | Objectifs | Impact | Statut |
|:---|---|---|---|
| **Court terme** | Quiescence Search ✅ + Null Move Pruning ✅ + Aspiration ✅ + Sécurité matérielle ✅ + LMP ✅ + IIR ✅ | Gains de force les plus immédiats | Terminé |
| **Moyen terme** | PVS ✅, LMR ✅, meilleure table de transposition ✅, ordonnancement des coups ✅, évaluation classique ✅, évaluation hybride classique+NNUE ✅ | L'essentiel de l'Elo | En cours |
| **Long terme** | NNUE avec poids entraînés | Le saut technologique qui sépare les moteurs « classiques » des moteurs « modernes » | À venir (nécessite un dataset d'entraînement) |

## 9. Fondements déjà en place (historique)

Cette section récapitule les bases de la recherche d'un moteur d'échecs. Toutes sont **déjà intégrées** dans OpenSnake (voir sections 1 à 3 ci-dessus) et sont conservées ici comme référence.

| Statut | Fondement | Détail | Priorité |
|:---:|---|---|---|
| ✅ | Quiescence Search (QS) | À profondeur 0, cherche uniquement les captures et promotions jusqu'à ce que la position soit calme. Évite l'effet d'horizon. `quiesce(alpha, beta)` avec stand-pat comme borne basse, alpha-beta récursif, tri MVV-LVA, delta pruning, et gestion des échecs (coups non-captures qui répondent à l'échec). | Critique |
| ✅ | Iterative Deepening + Time Management | Cherche profondeur 1, 2, 3… jusqu'à épuisement du temps ; garde toujours le meilleur coup de la dernière profondeur complète, ne régresse jamais. Budget par coup (`movetime`, `wtime`/`btime`), boucle qui s'arrête proprement, `best_move_so_far` mis à jour à chaque profondeur. | Critique |
| ✅ | Move Ordering | MVV-LVA pour les captures, killer moves, history heuristic, coup de la table de transposition en premier. Critique pour l'efficacité d'alpha-beta : plus les bons coups sont examinés tôt, plus les coupures sont efficaces. | Haute |
| ✅ | Évaluation (classique) | Matériel, tables case-pièce (PST), structure de pions (doublés, isolés, passés), sécurité du roi, mobilité, paire de fous, colonnes ouvertes, menaces, évaluation tapered MG/EG interpolée selon la phase de jeu. | Haute |
| ✅ | Optimisations de recherche | PVS (Principal Variation Search), Null Move Pruning, Late Move Reductions (LMR), Futility pruning, TT améliorée (profondeur, type de borne, meilleur coup). | Haute |

⚙️ **Paramètres par défaut optimisés** (`src/config.rs`) : LMR (diviseur 3, réduction max 3), Null Move (diviseur 3), LMP (marge base 100, depth 30), Futility (marge 70), Aspiration (fenêtre 40), Check Extension (max 24 plies), Quiescence (SEE margin 0), Delta Pruning (marge 80), Contempt (+10 cp). Évaluation classique : King Safety 120%, Mobility 110%, Bishop Pair 110%, Cavalier 330cp, Fou 340cp, Dame 950cp.

🔍 **Profondeur de recherche augmentée** : `elo_to_depth` passe de 8 max à **11 max** pour les ELO ≥ 3001. Nouvelle option UCI `MaxDepth` (défaut 12, plage 1-64) pour forcer une profondeur personnalisée. La profondeur effective est `min(elo_to_depth(elo), max_depth, depth_ceiling)`.

## 11. Ce qu'il faudrait pour rivaliser avec Stockfish

OpenSnake est déjà un moteur complet et optimisé (bitboards, magics, multithreading, SIMD, TT shardée, PVS, LMR, Null Move, LMP, IIR, Quiescence, évaluation hybride classique+NNUE). Pour **battre Stockfish**, il manquerait :

1. **NNUE entraîné** : les poids actuels sont déterministes mais non entraînés. Il faudrait un réseau plus profond (768+ neurones cachés) avec des poids appris sur des millions de positions via rétropropagation (comme Stockfish NNUE).
2. **Opening Book solide** : un livre d'ouvertures de plusieurs millions de positions (PolyGlot ou format maison) pour bien débuter les parties.
3. **Calibrage approfondi** : ajuster les poids d'évaluation classique sur des milliers de parties SPRT contre des moteurs de référence.
4. **Temps de calcul** : Stockfish tourne sur des serveurs avec beaucoup de cœurs et de RAM ; OpenSnake est limité par le matériel local.

Toutes ces améliorations respectent Ai_Rules.md : 100% from scratch, Rust, pas de code Stockfish.
