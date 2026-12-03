//! Base « erreurs connues » : régression pour que le moteur ne refasse pas
//! des erreurs vérifiables (captures à SEE négatif).
//!
//! HONNÊTETÉ : ce n'est PAS du renforcement learning. OpenSnake n'a pas de
//! framework d'entraînement ni de NNUE entraînée, et `archive.pgn` (TCEC) ne
//! contient pas de parties d'OpenSnake. On vérifie ici que le SEE détecte la
//! perte de matière ET que le filet conservateur `UseTacticalSafety`
//! (`adjust_score_for_safety`, SEE < -150) dévalorise le coup. Voir
//! `tests/known_errors.txt`.

use opensnake::{adjust_score_for_safety, alg_to_square, see, Board, Move};

const DATA: &str = include_str!("known_errors.txt");

struct KnownError {
    fen: String,
    bad_uci: String,
    note: String,
}

fn load() -> Vec<KnownError> {
    let mut out = Vec::new();
    for raw in DATA.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, '|');
        let fen = parts.next().expect("FEN manquant").trim().to_string();
        let bad_uci = parts.next().expect("coup UCI manquant").trim().to_string();
        let note = parts.next().unwrap_or("").trim().to_string();
        out.push(KnownError { fen, bad_uci, note });
    }
    out
}

fn parse_uci_square(s: &str) -> u8 {
    alg_to_square(s).unwrap_or_else(|| panic!("case invalide : {s}"))
}

fn to_move(bad_uci: &str) -> Move {
    assert!(bad_uci.len() >= 4, "coup UCI trop court : {bad_uci}");
    let from = parse_uci_square(&bad_uci[0..2]);
    let to = parse_uci_square(&bad_uci[2..4]);
    // Pas de promotion dans la base connue-erreurs actuelle.
    Move::simple(from, to)
}

#[test]
fn known_errors_database_is_not_empty() {
    let entries = load();
    assert!(!entries.is_empty(), "base d'erreurs connues vide");
}

#[test]
fn every_known_error_is_a_legal_capture_with_negative_see() {
    for e in load() {
        let board = Board::from_fen(&e.fen)
            .unwrap_or_else(|err| panic!("FEN invalide ({}): {err} ; {}", e.fen, e.note));
        let mv = to_move(&e.bad_uci);

        // Le coup doit être légal.
        let legal = opensnake::legal_moves(&board);
        assert!(
            legal.contains(&mv),
            "coup non légal {} sur {} ({})",
            e.bad_uci,
            e.fen,
            e.note
        );

        // C'est bien une capture.
        assert!(
            opensnake::is_capture(&board, &mv),
            "le coup {} n'est pas une capture sur {} ({})",
            e.bad_uci,
            e.fen,
            e.note
        );

        // Et le SEE est négatif : on perd plus qu'on ne gagne.
        let value = see(&board, &mv);
        assert!(
            value < 0,
            "SEE pas négatif pour {} sur {} : {value} ({})",
            e.bad_uci,
            e.fen,
            e.note
        );
    }
}

#[test]
fn conservative_tactical_safety_downgrades_known_errors() {
    // `UseTacticalSafety` conservateur : pénaliser les captures SEE < -150.
    for e in load() {
        let board = Board::from_fen(&e.fen).expect("FEN invalide");
        let mv = to_move(&e.bad_uci);
        let see_value = see(&board, &mv);
        let base = 100.0;
        let adjusted = adjust_score_for_safety(&board, &mv, base, 12, true);

        if see_value <= -150 {
            assert!(
                adjusted < base,
                "le filet tactique ne dévalorise pas {} (SEE {see_value}) ({})",
                e.bad_uci,
                e.note
            );
        }
        // Sans le filet, le score reste intact.
        assert_eq!(adjust_score_for_safety(&board, &mv, base, 12, false), base);
        // max_ply == 0 désactive aussi le filet (TacticalSafetyDepth=0).
        assert_eq!(adjust_score_for_safety(&board, &mv, base, 0, true), base);
    }
}

#[test]
fn engine_does_not_choose_a_known_bad_capture() {
    // Niveau final : le moteur (SEE + ordonnancement + filet tactique) ne
    // choisit pas le coup connu comme perdant.
    for e in load() {
        let board = Board::from_fen(&e.fen).expect("FEN invalide");
        let bad = to_move(&e.bad_uci);
        let mut searcher = opensnake::Searcher::new();
        searcher.forced_depth = Some(4);
        let result = searcher.search(&board, None);
        assert_ne!(
            result.best_move,
            Some(bad),
            "le moteur a joué l'erreur connue {} ({})",
            e.bad_uci,
            e.note
        );
    }
}

#[test]
fn known_errors_have_valid_structure() {
    for e in load() {
        assert!(e.fen.split_whitespace().count() >= 4, "FEN incomplet : {}", e.fen);
        assert_eq!(e.bad_uci.len(), 4, "coup UCI inattendu : {}", e.bad_uci);
        assert!(!e.note.is_empty(), "note manquante pour {}", e.bad_uci);
    }
}
