use crate::bits::{
    bishop_attacks, pawn_attacks_from, rook_attacks, square_bit, KING_ATTACKS, KNIGHT_ATTACKS,
};
use crate::tables::{phase_value, piece_index, pst_raw};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Color {
    White,
    Black,
}

impl Color {
    pub fn opposite(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PieceType {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Piece {
    pub color: Color,
    pub kind: PieceType,
}

#[inline]
pub(crate) fn color_index(color: Color) -> usize {
    if color == Color::White { 0 } else { 1 }
}

#[inline]
fn table_square(sq: u8, color: Color) -> usize {
    if color == Color::White {
        sq as usize
    } else {
        (sq as usize) ^ 56
    }
}

/// Contribution brute (avant pourcentage) des tables case-pièce.
#[inline]
fn pst_contribution(piece: Piece, sq: u8) -> (i32, i32) {
    let idx = piece_index(piece.kind);
    let tsq = table_square(sq, piece.color);
    let sign = if piece.color == Color::White { 1 } else { -1 };
    (
        sign * pst_raw(idx, tsq, false),
        sign * pst_raw(idx, tsq, true),
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Move {
    pub from: u8,
    pub to: u8,
    pub promotion: Option<PieceType>,
}

impl Move {
    pub fn new(from: u8, to: u8, promotion: Option<PieceType>) -> Self {
        Move { from, to, promotion }
    }

    pub fn simple(from: u8, to: u8) -> Self {
        Move::new(from, to, None)
    }

    fn col_of(&self, sq: u8) -> u8 {
        sq % 8
    }

    fn row_of(&self, sq: u8) -> u8 {
        sq / 8
    }

    fn square_name(&self, sq: u8) -> String {
        format!(
            "{}{}",
            char::from(b'a' + self.col_of(sq)),
            self.row_of(sq) + 1
        )
    }
}

impl std::fmt::Display for Move {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}-{}",
            self.square_name(self.from),
            self.square_name(self.to)
        )?;
        if let Some(promotion) = self.promotion {
            write!(f, "={}", promotion_letter(promotion))?;
        }
        Ok(())
    }
}

fn promotion_letter(p: PieceType) -> char {
    match p {
        PieceType::Queen => 'Q',
        PieceType::Rook => 'R',
        PieceType::Bishop => 'B',
        PieceType::Knight => 'N',
        _ => 'Q',
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CastlingRights {
    pub white_kingside: bool,
    pub white_queenside: bool,
    pub black_kingside: bool,
    pub black_queenside: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Board {
    squares: [Option<Piece>; 64],
    pub turn: Color,
    pub castling: CastlingRights,
    pub en_passant: Option<u8>,
    // Bitboards maintenus incrémentalement par `set()`.
    bb_piece: [u64; 6],
    bb_color: [u64; 2],
    // Accumulateurs d'évaluation incrémentale (matériel/PST/phase).
    eval_pst_mg: i32,
    eval_pst_eg: i32,
    eval_phase: i32,
    eval_counts: [[i32; 6]; 2],
}

impl Board {
    pub fn new() -> Self {
        Self::initial_position()
    }

    pub fn initial_position() -> Self {
        let mut board = Board {
            squares: [None; 64],
            turn: Color::White,
            castling: CastlingRights::default(),
            en_passant: None,
            bb_piece: [0; 6],
            bb_color: [0; 2],
            eval_pst_mg: 0,
            eval_pst_eg: 0,
            eval_phase: 0,
            eval_counts: [[0; 6]; 2],
        };
        board.castling = CastlingRights {
            white_kingside: true,
            white_queenside: true,
            black_kingside: true,
            black_queenside: true,
        };

        // Row 0 = rank 1 (white back rank), row 7 = rank 8 (black back rank).
        board.set(0, Some(Piece {
            color: Color::White,
            kind: PieceType::Rook,
        }));
        board.set(1, Some(Piece {
            color: Color::White,
            kind: PieceType::Knight,
        }));
        board.set(2, Some(Piece {
            color: Color::White,
            kind: PieceType::Bishop,
        }));
        board.set(3, Some(Piece {
            color: Color::White,
            kind: PieceType::Queen,
        }));
        board.set(4, Some(Piece {
            color: Color::White,
            kind: PieceType::King,
        }));
        board.set(5, Some(Piece {
            color: Color::White,
            kind: PieceType::Bishop,
        }));
        board.set(6, Some(Piece {
            color: Color::White,
            kind: PieceType::Knight,
        }));
        board.set(7, Some(Piece {
            color: Color::White,
            kind: PieceType::Rook,
        }));

        for f in 0..8u8 {
            board.set(8 + f, Some(Piece {
                color: Color::White,
                kind: PieceType::Pawn,
            }));
        }

        for f in 0..8u8 {
            board.set(48 + f, Some(Piece {
                color: Color::Black,
                kind: PieceType::Pawn,
            }));
        }

        board.set(56, Some(Piece {
            color: Color::Black,
            kind: PieceType::Rook,
        }));
        board.set(57, Some(Piece {
            color: Color::Black,
            kind: PieceType::Knight,
        }));
        board.set(58, Some(Piece {
            color: Color::Black,
            kind: PieceType::Bishop,
        }));
        board.set(59, Some(Piece {
            color: Color::Black,
            kind: PieceType::Queen,
        }));
        board.set(60, Some(Piece {
            color: Color::Black,
            kind: PieceType::King,
        }));
        board.set(61, Some(Piece {
            color: Color::Black,
            kind: PieceType::Bishop,
        }));
        board.set(62, Some(Piece {
            color: Color::Black,
            kind: PieceType::Knight,
        }));
        board.set(63, Some(Piece {
            color: Color::Black,
            kind: PieceType::Rook,
        }));

        board
    }

    pub fn empty() -> Self {
        Board {
            squares: [None; 64],
            turn: Color::White,
            castling: CastlingRights::default(),
            en_passant: None,
            bb_piece: [0; 6],
            bb_color: [0; 2],
            eval_pst_mg: 0,
            eval_pst_eg: 0,
            eval_phase: 0,
            eval_counts: [[0; 6]; 2],
        }
    }

    pub fn get(&self, sq: u8) -> Option<Piece> {
        self.squares[sq as usize].clone()
    }

    /// Unique point de mutation du plateau : maintient bitboards et les
    /// accumulateurs classiques (matériel, phase, PST). Le NNUE est calculé à
    /// la demande depuis les bitboards, donc il n'alourdit pas `make_move()`.
    pub fn set(&mut self, sq: u8, piece: Option<Piece>) {
        let old = self.squares[sq as usize];
        if old == piece {
            return;
        }
        let bit = square_bit(sq);

        if let Some(old_piece) = old {
            let ci = color_index(old_piece.color);
            let pi = piece_index(old_piece.kind);
            self.bb_color[ci] &= !bit;
            self.bb_piece[pi] &= !bit;
            self.eval_counts[ci][pi] -= 1;
            self.eval_phase -= phase_value(old_piece.kind);
            let (mg, eg) = pst_contribution(old_piece, sq);
            self.eval_pst_mg -= mg;
            self.eval_pst_eg -= eg;
        }

        self.squares[sq as usize] = piece;

        if let Some(new_piece) = piece {
            let ci = color_index(new_piece.color);
            let pi = piece_index(new_piece.kind);
            self.bb_color[ci] |= bit;
            self.bb_piece[pi] |= bit;
            self.eval_counts[ci][pi] += 1;
            self.eval_phase += phase_value(new_piece.kind);
            let (mg, eg) = pst_contribution(new_piece, sq);
            self.eval_pst_mg += mg;
            self.eval_pst_eg += eg;
        }
    }

    #[inline]
    pub fn occupied(&self) -> u64 {
        self.bb_color[0] | self.bb_color[1]
    }

    #[inline]
    pub fn color_bb(&self, color: Color) -> u64 {
        self.bb_color[color_index(color)]
    }

    #[inline]
    pub fn piece_bb(&self, kind: PieceType) -> u64 {
        self.bb_piece[piece_index(kind)]
    }

    #[inline]
    pub fn piece_count(&self, color: Color, kind: PieceType) -> i32 {
        self.eval_counts[color_index(color)][piece_index(kind)]
    }

    #[inline]
    pub fn eval_phase(&self) -> i32 {
        self.eval_phase
    }

    #[inline]
    pub fn pst_accumulator(&self) -> (i32, i32) {
        (self.eval_pst_mg, self.eval_pst_eg)
    }

    pub fn row(&self, sq: u8) -> u8 {
        sq / 8
    }

    pub fn col(&self, sq: u8) -> u8 {
        sq % 8
    }

    pub fn square_index(&self, row: u8, col: u8) -> u8 {
        row * 8 + col
    }

    pub fn square_name(&self, sq: u8) -> String {
        format!(
            "{}{}",
            char::from(b'a' + self.col(sq)),
            self.row(sq) + 1
        )
    }

    pub fn king_square(&self, color: Color) -> u8 {
        let bits = self.piece_bb(PieceType::King) & self.color_bb(color);
        if bits == 0 {
            0
        } else {
            bits.trailing_zeros() as u8
        }
    }

    /// Bitboard des pièces de `by` qui attaquent `square`.
    pub fn attackers_to(&self, square: u8, by: Color) -> u64 {
        let own = self.color_bb(by);
        let occupied = self.occupied();
        let mut attackers = 0u64;

        // Une pièce de `by` attaque `square` si elle est sur une case qu'une
        // pièce de la couleur opposée placée en `square` attaquerait.
        let pawn_sources = pawn_attacks_from(square, by.opposite());
        attackers |= pawn_sources & self.piece_bb(PieceType::Pawn) & own;
        attackers |= KNIGHT_ATTACKS[square as usize] & self.piece_bb(PieceType::Knight) & own;
        attackers |= KING_ATTACKS[square as usize] & self.piece_bb(PieceType::King) & own;

        let rook_like = self.piece_bb(PieceType::Rook) | self.piece_bb(PieceType::Queen);
        let bishop_like = self.piece_bb(PieceType::Bishop) | self.piece_bb(PieceType::Queen);
        attackers |= rook_attacks(square, occupied) & rook_like & own;
        attackers |= bishop_attacks(square, occupied) & bishop_like & own;
        attackers
    }

    pub fn is_attacked(&self, square: u8, by: Color) -> bool {
        self.attackers_to(square, by) != 0
    }

    pub fn is_in_check(&self, color: Color) -> bool {
        self.is_attacked(self.king_square(color), color.opposite())
    }

    pub fn make_move(&mut self, m: &Move) {
        let mover = self.turn;
        let moving = self.squares[m.from as usize].unwrap();

        let is_en_passant = moving.kind == PieceType::Pawn
            && self.en_passant == Some(m.to)
            && self.col(m.to) != self.col(m.from);

        if is_en_passant {
            let captured = self.square_index(self.row(m.from), self.col(m.to));
            self.set(captured, None);
        }

        // `set()` est le seul point d'écriture : il met à jour bitboards et
        // accumulateurs d'évaluation, y compris la pièce capturée sur `to`.
        self.set(m.from, None);
        self.set(m.to, Some(moving));

        if moving.kind == PieceType::Pawn && (self.row(m.to) == 7 || self.row(m.to) == 0) {
            if let Some(promotion) = m.promotion {
                self.set(
                    m.to,
                    Some(Piece {
                        color: mover,
                        kind: promotion,
                    }),
                );
            }
        }

        if moving.kind == PieceType::King && m.to.abs_diff(m.from) == 2 {
            let row = self.row(m.from);
            let (rook_from, rook_to) = if m.to % 8 == (m.from % 8) + 2 {
                (self.square_index(row, 7), self.square_index(row, 5))
            } else {
                (self.square_index(row, 0), self.square_index(row, 3))
            };
            let rook = self.get(rook_from);
            self.set(rook_to, rook);
            self.set(rook_from, None);
        }

        // On ne touche aux droits de roque que si le roi ou une tour d'origine
        // bouge (ou est capturée). Les réinitialiser à chaque coup empêchait
        // tout roque et désynchronisait le moteur des GUI comme Cute Chess.
        if moving.kind == PieceType::King {
            if mover == Color::White {
                self.castling.white_kingside = false;
                self.castling.white_queenside = false;
            } else {
                self.castling.black_kingside = false;
                self.castling.black_queenside = false;
            }
        }
        if m.from == 7 {
            self.castling.white_kingside = false;
        }
        if m.from == 0 {
            self.castling.white_queenside = false;
        }
        if m.from == 63 {
            self.castling.black_kingside = false;
        }
        if m.from == 56 {
            self.castling.black_queenside = false;
        }
        if m.to == 7 {
            self.castling.white_kingside = false;
        }
        if m.to == 0 {
            self.castling.white_queenside = false;
        }
        if m.to == 63 {
            self.castling.black_kingside = false;
        }
        if m.to == 56 {
            self.castling.black_queenside = false;
        }

        let row_diff = self.row(m.to) as i8 - self.row(m.from) as i8;
        self.en_passant = if moving.kind == PieceType::Pawn
            && (row_diff == 2 || row_diff == -2)
        {
            Some(if row_diff == 2 { m.from + 8 } else { m.from - 8 })
        } else {
            None
        };

        self.turn = mover.opposite();
    }

    /// Charge une position depuis une chaîne FEN (ex: `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1`).
    pub fn from_fen(fen: &str) -> Result<Board, String> {
        let parts: Vec<&str> = fen.split_whitespace().collect();
        if parts.len() != 6 {
            return Err(format!("FEN invalide: attendu 6 champs, trouvé {}", parts.len()));
        }

        let mut board = Board::empty();

        // 1. Placement des pièces (rang 8 d'abord → rang 1 à la fin).
        let rows: Vec<&str> = parts[0].split('/').collect();
        if rows.len() != 8 {
            return Err("FEN invalide: le placement doit contenir 8 rangs séparés par '/'".to_string());
        }
        for (ri, row) in rows.iter().enumerate() {
            let board_row = 7 - ri as u8;
            let mut col: u8 = 0;
            for ch in row.chars() {
                if ch.is_ascii_digit() {
                    col += ch.to_digit(10).unwrap() as u8;
                    if col > 8 {
                        return Err("FEN invalide: trop de cases dans un rang".to_string());
                    }
                } else {
                    let piece = match ch {
                        'P' => Some(Piece { color: Color::White, kind: PieceType::Pawn }),
                        'N' => Some(Piece { color: Color::White, kind: PieceType::Knight }),
                        'B' => Some(Piece { color: Color::White, kind: PieceType::Bishop }),
                        'R' => Some(Piece { color: Color::White, kind: PieceType::Rook }),
                        'Q' => Some(Piece { color: Color::White, kind: PieceType::Queen }),
                        'K' => Some(Piece { color: Color::White, kind: PieceType::King }),
                        'p' => Some(Piece { color: Color::Black, kind: PieceType::Pawn }),
                        'n' => Some(Piece { color: Color::Black, kind: PieceType::Knight }),
                        'b' => Some(Piece { color: Color::Black, kind: PieceType::Bishop }),
                        'r' => Some(Piece { color: Color::Black, kind: PieceType::Rook }),
                        'q' => Some(Piece { color: Color::Black, kind: PieceType::Queen }),
                        'k' => Some(Piece { color: Color::Black, kind: PieceType::King }),
                        _ => return Err(format!("FEN invalide: caractère pièce inconnu '{}'", ch)),
                    };
                    let sq = board_row * 8 + col;
                    board.set(sq, piece);
                    col += 1;
                }
            }
            if col != 8 {
                return Err(format!("FEN invalide: le rang {} ne contient pas 8 cases", 8 - ri));
            }
        }

        // 2. Couleur à jouer.
        board.turn = match parts[1] {
            "w" => Color::White,
            "b" => Color::Black,
            _ => return Err("FEN invalide: le champ à jouer doit être 'w' ou 'b'".to_string()),
        };

        // 3. Droits de roque.
        let cr = parts[2];
        board.castling.white_kingside = cr.contains('K');
        board.castling.white_queenside = cr.contains('Q');
        board.castling.black_kingside = cr.contains('k');
        board.castling.black_queenside = cr.contains('q');

        // 4. En passant.
        board.en_passant = if parts[3] == "-" {
            None
        } else {
            match alg_to_square(parts[3]) {
                Some(sq) => Some(sq),
                None => return Err(format!("FEN invalide: case en passant inconnue '{}'", parts[3])),
            }
        };

        // Les champs halfmove (5) et fullmove (6) sont ignorés (Board ne les stocke pas).
        let _ = (parts[4], parts[5]);

        Ok(board)
    }

    /// Exporte la position courante au format FEN.
    pub fn to_fen(&self) -> String {
        let mut fen = String::new();
        for row in (0..8).rev() {
            if row < 7 {
                fen.push('/');
            }
            let mut empty = 0u8;
            for col in 0..8u8 {
                let sq = row * 8 + col;
                match self.squares[sq as usize] {
                    None => empty += 1,
                    Some(p) => {
                        if empty > 0 {
                            fen.push(char::from_digit(empty as u32, 10).unwrap());
                            empty = 0;
                        }
                        fen.push(piece_char(p));
                    }
                }
            }
            if empty > 0 {
                fen.push(char::from_digit(empty as u32, 10).unwrap());
            }
        }

        fen.push(' ');
        fen.push(if self.turn == Color::White { 'w' } else { 'b' });
        fen.push(' ');

        let mut castling = String::new();
        if self.castling.white_kingside { castling.push('K'); }
        if self.castling.white_queenside { castling.push('Q'); }
        if self.castling.black_kingside { castling.push('k'); }
        if self.castling.black_queenside { castling.push('q'); }
        if castling.is_empty() { castling.push('-'); }
        fen.push_str(&castling);
        fen.push(' ');

        match self.en_passant {
            Some(sq) => fen.push_str(&square_to_alg(sq)),
            None => fen.push('-'),
        }

        fen.push_str(" 0 1");
        fen
    }
}

impl Default for Board {
    fn default() -> Self {
        Self::empty()
    }
}

/// Notation algébrique (ex: `e4`, `a1`) <-> index de case (0-64).
pub fn square_to_alg(sq: u8) -> String {
    format!("{}{}", char::from(b'a' + sq % 8), sq / 8 + 1)
}

pub fn alg_to_square(s: &str) -> Option<u8> {
    let bytes = s.as_bytes();
    if bytes.len() != 2 {
        return None;
    }
    let file = bytes[0] as i8 - b'a' as i8;
    let rank = bytes[1] as i8 - b'1' as i8;
    if file < 0 || file > 7 || rank < 0 || rank > 7 {
        return None;
    }
    Some(rank as u8 * 8 + file as u8)
}

fn piece_char(p: Piece) -> char {
    let base = match p.kind {
        PieceType::Pawn => 'P',
        PieceType::Knight => 'N',
        PieceType::Bishop => 'B',
        PieceType::Rook => 'R',
        PieceType::Queen => 'Q',
        PieceType::King => 'K',
    };
    if p.color == Color::White {
        base
    } else {
        base.to_ascii_lowercase()
    }
}

impl std::fmt::Display for Board {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for row in (0..8).rev() {
            let mut line = String::new();
            line.push_str(&format!("{:>2}  ", row + 1));
            for col in 0..8u8 {
                let sq = row * 8 + col;
                let ch = match self.squares[sq as usize] {
                    None => '.',
                    Some(p) => piece_char(p),
                };
                line.push(ch);
                line.push(' ');
            }
            writeln!(f, "{}", line.trim_end())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::move_gen::legal_moves;

    fn assert_caches(board: &Board) {
        let mut pieces = [0u64; 6];
        let mut colors = [0u64; 2];
        let mut counts = [[0i32; 6]; 2];
        let mut phase = 0;
        let mut mg = 0;
        let mut eg = 0;

        for sq in 0..64u8 {
            if let Some(piece) = board.get(sq) {
                let bit = square_bit(sq);
                let ci = color_index(piece.color);
                let pi = piece_index(piece.kind);
                pieces[pi] |= bit;
                colors[ci] |= bit;
                counts[ci][pi] += 1;
                phase += phase_value(piece.kind);
                let (p_mg, p_eg) = pst_contribution(piece, sq);
                mg += p_mg;
                eg += p_eg;
            }
        }

        assert_eq!(board.occupied(), colors[0] | colors[1]);
        for pi in 0..6 {
            assert_eq!(board.bb_piece[pi], pieces[pi], "bitboard pièce {}", pi);
        }
        for ci in 0..2 {
            assert_eq!(board.bb_color[ci], colors[ci], "bitboard couleur {}", ci);
            for pi in 0..6 {
                assert_eq!(board.eval_counts[ci][pi], counts[ci][pi]);
            }
        }
        assert_eq!(board.eval_phase(), phase);
        assert_eq!(board.pst_accumulator(), (mg, eg));
    }

    fn play(board: &mut Board, uci: &str) {
        let from = alg_to_square(&uci[0..2]).unwrap();
        let to = alg_to_square(&uci[2..4]).unwrap();
        let promotion = match uci.as_bytes().get(4) {
            Some(b'q') => Some(PieceType::Queen),
            Some(b'r') => Some(PieceType::Rook),
            Some(b'b') => Some(PieceType::Bishop),
            Some(b'n') => Some(PieceType::Knight),
            _ => None,
        };
        let mv = legal_moves(board)
            .into_iter()
            .find(|m| m.from == from && m.to == to && m.promotion == promotion)
            .unwrap_or_else(|| panic!("coup illégal dans le test: {}", uci));
        board.make_move(&mv);
        assert_caches(board);
    }

    #[test]
    fn bitboards_and_eval_cache_match_initial_position() {
        assert_caches(&Board::new());
        assert_eq!(Board::new().color_bb(Color::White).count_ones(), 16);
        assert_eq!(Board::new().piece_bb(PieceType::Knight).count_ones(), 4);
    }

    #[test]
    fn caches_survive_castling_en_passant_and_promotion() {
        let mut board = Board::new();
        for uci in [
            "e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "e1g1",
        ] {
            play(&mut board, uci);
        }

        let mut ep = Board::from_fen("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1").unwrap();
        assert_caches(&ep);
        play(&mut ep, "e5d6");

        let mut promo = Board::from_fen("k7/4P3/8/8/8/8/8/4K3 w - - 0 1").unwrap();
        assert_caches(&promo);
        play(&mut promo, "e7e8q");
    }

    #[test]
    fn attackers_to_finds_each_piece_type() {
        let board = Board::from_fen("4k3/8/8/3q4/8/8/3R4/4K3 w - - 0 1").unwrap();
        let attackers = board.attackers_to(35, Color::White);
        assert_ne!(attackers & square_bit(11), 0, "tour en d2 attaque d5");
        assert_eq!(attackers & square_bit(4), 0, "roi blanc n'attaque pas d5");
    }
}
