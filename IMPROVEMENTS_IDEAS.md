# Idées d'améliorations (OpenSnake)

Liste de pistes pour améliorer OpenSnake (moteur UCI Rust). Certaines sont faites, d'autres à explorer.

## Déjà fait (récent)

- Sécurité tactique simplifiée : seul un filet SEE conservateur (< -150) reste, module par `tactical_safety_depth` (0 = off, 12 = maximal).
- Correction de perspective racine : les scores MultiPV/erreurs intentionnelles sont maintenant classés du point de vue du joueur au trait (avant, Noir voyait le pire coup en premier).
- Correctif d'aspiration : quand les scores racine exacts sont actifs, l'aspiration ne relance plus inutilement la même profondeur (A/B +29 Elo, 8–6–10).
- **Rejeté** : désactiver les scores racine exacts à ELO >= 1601 (PVS/aspiration au lieu de fenêtre pleine par coup). A/B catastrophique **1–17–6 (−280 Elo)** : les bornes PVS ne permettent pas de choisir correctement le meilleur coup. Les scores racine exacts restent obligatoires dès qu'une erreur intentionnelle est possible.
- **Rejeté comme défaut** : `Tempo=10`. A/B self-play **+104 Elo (10–3–11, LOS 97 %)**, mais neutre contre Stockfish skill 1 (3–7–2 identique) et casse l'invariant `initial_position_score_is_neutral`. Reste disponible via `setoption name Tempo value 10`, défaut 0.
- Défaut `UCI_Elo` porté à 2000 (profondeur 6, scores racine exacts, sans erreurs aléatoires) : meilleur compromis mesuré en blitz contre Stockfish skill 0/1 (7–4–1 et 7–5 en 12 parties).
- **#1** Anti-blunder : tentative de graphe de recaptures abandonnée (trop de faux positifs), remplacée par un filet SEE conservateur (< -150).
- Éval : ajustements king safety et menaces (threats) un peu plus agressifs.
- Recherche : counter-moves, cache d'éval, razoring/probcut conservateurs, rollback des prunings trop agressifs (RFP désactivé, LMP assoupli).
- **#3** Historique par motif (type de pièce + famille source/cible), avec gravité pour éviter les débordements.
- **#4 (partiel)** Quiescence : correction du stand-pat illégal quand le roi est en échec + mat détecté sans évasion.
- **#5** Time management risk-aware : plancher en blitz et marge de sécurité réduite (`MarginMinMs=25`, `MovesToGoDefault=25`).
- Contempt adaptatif en fin de partie (`+5` quand phase < 8).
- Optimisation `tactical_patterns` (une passe pour les deux couleurs).

## À faire / priorités

- Améliorer la détection de blunders tactiques récurrents (analyse des PGN des défaites vs Stockfish skill 0/1).
- Affiner l'évaluation (PST/structure de pions/king safety) avec des réglages testés par matches.
- Compléter #4 : extensions sélectives sur échecs découverts / menaces de mat en 1.

## Idées originales (pas typiques de Stockfish dans cette forme)

1. **Anti-blunder par graphe de recaptures forcées — TESTÉ PUIS ROLLBACK**  
   Mini-graphe de captures/échecs/reprises sur 2–3 coups pour pénaliser les lignes qui mènent systématiquement à perte ou roi exposé (moins lourd qu’une recherche complète). Trop de faux positifs en pratique : garder seulement le SEE très négatif.

2. **Tempo dynamique pour pièces lentes**  
   Bonus si tour/fou gagne de l’activité en 1 coup (ouverture de ligne/diagonale, menace) avec décroissance selon la phase.

3. **Ordonnancement par “résonance historique” — FAIT**  
   Historique indexé par motif (type de pièce, famille de case source, type de cible: centre/bord/attaque) pour réutiliser l’info entre positions similaires.

4. **Extensions sélectives en quiescence**  
   Prolonger d’1 ply en quiescence uniquement sur échecs découverts ou menaces de mat en 1 détectées rapidement (bitboards).

5. **Time management basé sur l’incertitude — PARTIELLEMENT FAIT**  
   Si l’écart entre les meilleurs coups racine est faible (ou beaucoup de captures), augmenter le budget; sinon le réduire (dans les bornes sûres). Implémenté pour l’instant comme plancher blitz + marge réduite.

6. **King safety “lazy” par anneaux**  
   Compteurs/bonus par anneaux autour du roi mis à jour incrémentalement (ou en cache) pour réduire le coût de l’éval.

7. **Contempt adaptatif plus fin**  
   Ajuster le contempt selon phase, score estimé et type de finale (déjà un début en fin de partie; à généraliser).

8. **Racine “robuste” multi-candidats**  
   Pour les 2–3 meilleurs coups, courte re-vérification avec ordre/bruit léger; pénaliser les coups instables.

## Notes

- Prioriser les changements testables par matches courts (Cute Chess) et par suites de tests existantes.
- Éviter les régressions tactiques : tout nouveau pruning doit être validé sur des positions de test.
- **Base « erreurs connues » (c), PAS du renforcement learning** : `tests/known_errors.rs` + `tests/known_errors.txt`. Régression sur des captures à **SEE<0** (coup légal vérifié), vérifie `see`, `adjust_score_for_safety` (filet conservateur SEE<-150, `TacticalSafetyDepth=0` désactive) et que le moteur ne choisit pas le coup connu. Honnêteté : `archive.pgn` (TCEC) **ne contient pas OpenSnake**, pas de parseur PGN/SAN intégré, **NNUE non entraîné / hybride**, pas de framework RL ni dépendance.
- **RL (valeur Monte-Carlo/TD(1)) réel, hors self-play** : `src/rl.rs` + commande `rl train archive.pgn` + options `UseRlEval` / `RlEvalPct` / `RlWeightsPath`. Parseur PGN/SAN natif (48/48 parties, 7 206 positions), modèle linéaire 5×64 pièce-case, régression logistique sur le résultat final, perte 0,647 (hasard ln2 ≈ 0,693). Ce n'est **pas** AlphaZero/self-play, `archive.pgn` ne contient pas OpenSnake, et le modèle est **désactivé par défaut** ; aucun gain de force revendiqué. Poids fournis : `rl_archive.weights`. A/B self-play 10 parties : **3-4-3, -34.9 ± 200.8 Elo, LOS 35.3 %** → non concluant, aucun gain revendiqué ; défaut `UseRlEval=false`.
- **NNUE : entrainement poids de sortie sur archive.pgn** : `src/nnue_train.rs` + commande `nnue train archive.pgn` + option `NNUEWeightsPath` / `nnue load|clear|status`. Regression logistique pure Rust sur la couche de sortie uniquement (w2_mg, w2_eg, b2_mg, b2_eg), w1/b1 restes PRNG deterministe. 48/48 parties, 7 206 positions, perte finale 0.593 (hasard ln2 ~ 0.693). Poids fournis : `nnue_w2_trained.txt`. Ce n est **pas** un vrai entrainement de reseau de neurones (pas de retropropagation sur toute l architecture, pas de dependance, pas de framework ML), et `archive.pgn` ne contient pas OpenSnake. Default `UseNNUE=false`; aucun gain de force revendique.
- **Self-play RL from scratch** : `src/selfplay.rs` + commande `selfplay train|play|save|load|clear|status` + options `UseSelfPlay` / `SelfPlayPct` / `SelfPlayWeightsPath`. Le moteur se joue contre lui-même, génère ses propres parties, et entraîne un modèle de valeur linéaire 5x64 pièce-case par régression logistique (Monte-Carlo/TD(1)) sur le résultat final. 20 parties, 2967 positions, perte 0.563 (hasard ln2 ~ 0.693). Pas de dépendance, pas de framework ML, pas de GPU, pas de réseau profond. Default `UseSelfPlay=false`; aucun gain de force revendique. Poids fournis : `selfplay_weights.txt`.
- **NNUE full : backprop sur les deux couches, from scratch** : `src/nnue_full.rs` + commande `nnue full train|load|clear|status` + options `UseNNUEFull` / `NNUEFullPct` / `NNUEFullWeightsPath`. Vrai petit réseau HalfKP (40 960 features -> 256 ReLU -> sortie mg/eg) mis à jour par **backpropagation** sur parties de self-play (`nnue full train [games] [depth] [epochs] [lr]`). 50 parties (depth 6, 5784 positions) -> perte 0.641; fichier binaire `nnue_full_weights.bin` (~42 Mo). Pas de framework ML, pas de GPU, pas de dependance, pas de reseau profond. Default `UseNNUEFull=false`; aucun gain de force revendique.
- **Policy head from scratch** : `src/selfplay_policy.rs` + commande `selfplay policy train|save|load|clear|status` + options `UseSelfPlayPolicy` / `SelfPlayPolicyWeightsPath`. Tête de politique **linéaire** sur features 5x64 + softmax sur les coups legaux, cross-entropy sur le coup joue en self-play, SGD + L2. Utilisee **uniquement** pour l'ordre des coups racine (`reorder_root`) : ne change ni la legalite ni le meilleur coup final. 2 parties -> loss cross-entrpy ~2.9; default `UseSelfPlayPolicy=false`; aucun gain de force revendique.
- **NNUE full — bilan des runs d'entraînement (2026-12-03)** : runs effectues via UCI (`nnue full train [games] [depth] [epochs] [lr]`) : (50 parties, depth 6, ep 3, lr .05) -> loss 0.641 ; (100 parties, depth 4, ep 100, lr .05) -> loss 0.6305 ; (200 parties, depth 4, ep 100, lr .05) -> loss 0.6643 ; (200 parties, depth 4, ep 300, lr .005) -> loss 0.6751. Tous les poids -> `nnue_full_weights.bin`; A/B vs classical (2 parties, tc=5+0.05) -> **0-2, pertes par mat**, Elo -inf, LOS 7.9%. La loss stagne ~0.63-0.68 (hasard ln2 ~0.693) : le reseau de valeur n'apprend pas encore significativement. Default `UseNNUEFull=false`; aucun gain de force revendique.
