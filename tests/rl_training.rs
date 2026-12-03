//! Tests d'intégration de l'apprentissage par renforcement (`src/rl.rs`).
//!
//! HONNÊTETÉ : il s'agit d'un apprentissage de valeur Monte-Carlo/TD(1) sur le
//! résultat des parties. `archive.pgn` (TCEC) ne contient pas OpenSnake et ce
//! n'est pas du self-play.

use opensnake::board::alg_to_square;
use opensnake::rl::{parse_pgn, parse_san, train, GameOutcome, RlModel, RlTrainConfig};

const ARCHIVE: &str = include_str!("../archive.pgn");

const SAMPLE: &str = r#"
[Event "Scholar"]
[Result "1-0"]

1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0

[Event "Fool"]
[Result "0-1"]

1. f3 e5 2. g4 Qh4# 0-1
"#;

#[test]
fn archive_pgn_replays_every_game() {
    let (games, stats) = parse_pgn(ARCHIVE);
    assert_eq!(stats.games, 48, "stats: {stats:?}");
    assert_eq!(stats.parsed_games, 48, "stats: {stats:?}");
    assert_eq!(games.len(), 48, "errors: {:?}", stats.errors);
    assert_eq!(stats.error_count, 0, "errors: {:?}", stats.errors);
    assert!(stats.moves > 3_000, "coups rejoués: {}", stats.moves);
    // 31 nulles + 17 victoires noires dans ce fichier TCEC.
    let draws = games
        .iter()
        .filter(|g| g.outcome == GameOutcome::Draw)
        .count();
    let black_wins = games
        .iter()
        .filter(|g| g.outcome == GameOutcome::BlackWin)
        .count();
    assert_eq!(draws, 31);
    assert_eq!(black_wins, 17);
}

#[test]
fn training_produces_a_finite_model() {
    let (games, stats) = parse_pgn(SAMPLE);
    assert_eq!(games.len(), 2, "stats: {stats:?}");
    let (model, report) = train(
        &games,
        RlTrainConfig {
            epochs: 100,
            learning_rate: 0.8,
            l2: 1e-4,
        },
    );
    assert_eq!(report.games, 2);
    assert!(report.positions > 0);
    assert_eq!(model.positions, report.positions);
    assert!(report.final_loss.is_finite(), "loss: {}", report.final_loss);
    assert!(
        report.final_loss < std::f64::consts::LN_2,
        "la perte doit descendre sous ln(2) (hasard), obtenu {}",
        report.final_loss
    );
    assert!(model.weights.iter().all(|w| w.is_finite()));
}

#[test]
fn san_disambiguation_and_promotion_capture() {
    // Deux cavaliers (b1 et f3) peuvent aller en d2.
    let board = opensnake::Board::from_fen("4k3/8/8/8/8/5N2/8/1N2K3 w - - 0 1").unwrap();
    let b = opensnake::Move::simple(
        alg_to_square("b1").unwrap(),
        alg_to_square("d2").unwrap(),
    );
    let f = opensnake::Move::simple(
        alg_to_square("f3").unwrap(),
        alg_to_square("d2").unwrap(),
    );
    assert_eq!(parse_san(&board, "Nbd2"), Some(b));
    assert_eq!(parse_san(&board, "Nfd2"), Some(f));

    // Capture de promotion : bxa8=Q.
    let board = opensnake::Board::from_fen("r3k3/1P6/8/8/8/8/8/4K3 w - - 0 1").unwrap();
    let promo = opensnake::Move::new(
        alg_to_square("b7").unwrap(),
        alg_to_square("a8").unwrap(),
        Some(opensnake::PieceType::Queen),
    );
    assert_eq!(parse_san(&board, "bxa8=Q"), Some(promo));
}

#[test]
fn model_text_roundtrip_preserves_all_weights() {
    let mut model = RlModel::new();
    model.bias = 12.5;
    model.weights[0] = -3.25;
    model.weights[319] = 7.75;
    model.games = 48;
    model.positions = 4_242;
    model.loss = 0.6123;
    let text = model.to_text();
    let back = RlModel::from_text(&text).expect("roundtrip");
    assert_eq!(back.bias, model.bias);
    assert_eq!(back.weights[0], model.weights[0]);
    assert_eq!(back.weights[319], model.weights[319]);
    assert_eq!(back.games, 48);
    assert_eq!(back.positions, 4_242);
    assert_eq!(back.loss, 0.6123);
}
