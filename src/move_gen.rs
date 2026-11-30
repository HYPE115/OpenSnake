use crate::bits::{
    bishop_attacks, pawn_attacks_from, pop_lsb, queen_attacks, rook_attacks, square_bit,
    KING_ATTACKS, KNIGHT_ATTACKS,
};
use crate::board::{Board, Color, Move, PieceType};

const START_WHITE: u64 = 0x0000_0000_0000_FF00;
const START_BLACK: u64 = 0x00FF_0000_0000_0000;
const PROMOTIONS: [PieceType; 4] = [
    PieceType::Queen,
    PieceType::Rook,
    PieceType::Bishop,
    PieceType::Knight,
];

/// Coups pseudo-légaux, générés à partir des bitboards du plateau.
pub fn pseudo_legal_moves(board: &Board) -> Vec<Move> {
    let color = board.turn;
    let own = board.color_bb(color);
    let occupied = board.occupied();
    let mut moves = Vec::with_capacity(64);

    let mut pawns = board.piece_bb(PieceType::Pawn) & own;
    while let Some(from) = pop_lsb(&mut pawns) {
        pawn_moves(board, from, color, &mut moves);
    }

    let mut knights = board.piece_bb(PieceType::Knight) & own;
    while let Some(from) = pop_lsb(&mut knights) {
        add_piece_moves(board, from, color, KNIGHT_ATTACKS[from as usize], &mut moves);
    }

    let mut bishops = board.piece_bb(PieceType::Bishop) & own;
    while let Some(from) = pop_lsb(&mut bishops) {
        add_piece_moves(board, from, color, bishop_attacks(from, occupied), &mut moves);
    }

    let mut rooks = board.piece_bb(PieceType::Rook) & own;
    while let Some(from) = pop_lsb(&mut rooks) {
        add_piece_moves(board, from, color, rook_attacks(from, occupied), &mut moves);
    }

    let mut queens = board.piece_bb(PieceType::Queen) & own;
    while let Some(from) = pop_lsb(&mut queens) {
        add_piece_moves(board, from, color, queen_attacks(from, occupied), &mut moves);
    }

    let mut kings = board.piece_bb(PieceType::King) & own;
    while let Some(from) = pop_lsb(&mut kings) {
        add_piece_moves(board, from, color, KING_ATTACKS[from as usize], &mut moves);
        add_castling_moves(board, from, color, &mut moves);
    }

    moves
}

pub fn legal_moves(board: &Board) -> Vec<Move> {
    let color = board.turn;
    let enemy = color.opposite();
    let pseudo = pseudo_legal_moves(board);
    let mut legal = Vec::with_capacity(pseudo.len());

    for m in pseudo {
        let mut next = *board;
        next.make_move(&m);
        if !next.is_attacked(next.king_square(color), enemy) {
            legal.push(m);
        }
    }

    legal
}

fn add_piece_moves(board: &Board, from: u8, color: Color, targets: u64, moves: &mut Vec<Move>) {
    let mut bits = targets & !board.color_bb(color);
    while let Some(to) = pop_lsb(&mut bits) {
        moves.push(Move::new(from, to, None));
    }
}

fn add_castling_moves(board: &Board, sq: u8, color: Color, moves: &mut Vec<Move>) {
    let enemy = color.opposite();
    let expected_row: u8 = if color == Color::White { 0 } else { 7 };
    if board.row(sq) != expected_row || board.col(sq) != 4 {
        return;
    }
    if board.piece_bb(PieceType::King) & board.color_bb(color) & square_bit(sq) == 0 {
        return;
    }
    if board.is_attacked(sq, enemy) {
        return;
    }

    let right_kingside = if color == Color::White {
        board.castling.white_kingside
    } else {
        board.castling.black_kingside
    };
    let right_queenside = if color == Color::White {
        board.castling.white_queenside
    } else {
        board.castling.black_queenside
    };

    let f_sq = board.square_index(expected_row, 5);
    let g_sq = board.square_index(expected_row, 6);
    if right_kingside
        && board.get(f_sq).is_none()
        && board.get(g_sq).is_none()
        && !board.is_attacked(f_sq, enemy)
        && !board.is_attacked(g_sq, enemy)
    {
        moves.push(Move::new(sq, g_sq, None));
    }

    let d_sq = board.square_index(expected_row, 3);
    let c_sq = board.square_index(expected_row, 2);
    let b_sq = board.square_index(expected_row, 1);
    if right_queenside
        && board.get(b_sq).is_none()
        && board.get(c_sq).is_none()
        && board.get(d_sq).is_none()
        && !board.is_attacked(d_sq, enemy)
        && !board.is_attacked(c_sq, enemy)
    {
        moves.push(Move::new(sq, c_sq, None));
    }
}

fn pawn_moves(board: &Board, sq: u8, color: Color, moves: &mut Vec<Move>) {
    let from = square_bit(sq);
    let occupied = board.occupied();
    let enemy = board.color_bb(color.opposite());
    let ep = board.en_passant.map(square_bit).unwrap_or(0);
    let promo_row: u8 = if color == Color::White { 7 } else { 0 };

    let one = if color == Color::White {
        from << 8
    } else {
        from >> 8
    };
    if one & occupied == 0 {
        let to = one.trailing_zeros() as u8;
        add_pawn_move(board, sq, to, promo_row, moves);

        let start = if color == Color::White {
            START_WHITE
        } else {
            START_BLACK
        };
        let two = if color == Color::White {
            from << 16
        } else {
            from >> 16
        };
        if from & start != 0 && two & occupied == 0 {
            moves.push(Move::new(sq, two.trailing_zeros() as u8, None));
        }
    }

    let captures = pawn_attacks_from(sq, color) & (enemy | ep);
    let mut bits = captures;
    while let Some(to) = pop_lsb(&mut bits) {
        add_pawn_move(board, sq, to, promo_row, moves);
    }
}

fn add_pawn_move(board: &Board, sq: u8, to: u8, promo_row: u8, moves: &mut Vec<Move>) {
    if board.row(to) == promo_row {
        for promotion in PROMOTIONS {
            moves.push(Move::new(sq, to, Some(promotion)));
        }
    } else {
        moves.push(Move::new(sq, to, None));
    }
}

/// Valeur matérielle d'une pièce (pour l'ordonnancement MVV-LVA).
fn piece_move_value(kind: PieceType) -> i32 {
    match kind {
        PieceType::Pawn => 100,
        PieceType::Knight => 320,
        PieceType::Bishop => 330,
        PieceType::Rook => 500,
        PieceType::Queen => 900,
        PieceType::King => 20_000,
    }
}

fn least_valuable_attacker(board: &Board, target: u8, by: Color) -> Option<u8> {
    let mut best: Option<(i32, u8)> = None;
    let mut attackers = board.attackers_to(target, by);
    while let Some(sq) = pop_lsb(&mut attackers) {
        let kind = board.get(sq).expect("attaquant présent").kind;
        let value = piece_move_value(kind);
        if best.map(|(best_value, _)| value < best_value).unwrap_or(true) {
            best = Some((value, sq));
        }
    }
    best.map(|(_, sq)| sq)
}

fn see_recursive(board: &Board, target: u8, by: Color, ply: u32) -> i32 {
    if ply >= 6 {
        return 0;
    }
    let Some(from) = least_valuable_attacker(board, target, by) else {
        return 0;
    };

    let captured = board
        .get(target)
        .map(|p| piece_move_value(p.kind))
        .unwrap_or(100);
    let mut moving = board.get(from).expect("attacker exists");
    let mut next = *board;
    next.set(from, None);

    // Un pion qui recapture en dernière rangée devient une dame.
    if moving.kind == PieceType::Pawn
        && ((by == Color::White && board.row(target) == 7)
            || (by == Color::Black && board.row(target) == 0))
    {
        moving.kind = PieceType::Queen;
    }
    next.set(target, Some(moving));

    let reply = see_recursive(&next, target, by.opposite(), ply + 1);
    captured - reply
}

/// Static Exchange Evaluation : gain matériel estimé d'un coup (centipawns).
/// Positif = échange gagnant, négatif = on perd du matériel après les recaptures.
pub fn see(board: &Board, m: &Move) -> i32 {
    let is_en_passant = board.get(m.to).is_none()
        && board.en_passant == Some(m.to)
        && board.col(m.to) != board.col(m.from);
    let victim = if is_en_passant {
        piece_move_value(PieceType::Pawn)
    } else {
        board.get(m.to).map(|p| piece_move_value(p.kind)).unwrap_or(0)
    };
    if victim == 0 {
        return 0;
    }

    let mut next = *board;
    next.make_move(m);
    let Some(attacker) = next.get(m.to).map(|p| p.color) else {
        return 0;
    };
    let recapture = see_recursive(&next, m.to, attacker.opposite(), 1);
    victim - recapture
}

/// Score d'ordonnancement d'un coup (plus élevé = plus prioritaire).
fn move_order_score(board: &Board, m: &Move) -> i32 {
    let victim = board.get(m.to).map(|p| piece_move_value(p.kind)).unwrap_or(0);
    let attacker = board.get(m.from).map(|p| piece_move_value(p.kind)).unwrap_or(0);

    if victim > 0 {
        1_000_000 + victim * 10 - attacker + see(board, m)
    } else {
        (m.from as i32) * 100 + (m.to as i32)
    }
}

/// Retourne les coups légaux triés par ordre de priorité (bons coups d'abord).
pub fn ordered_moves(board: &Board) -> Vec<Move> {
    let mut scored: Vec<(i32, Move)> = legal_moves(board)
        .into_iter()
        .map(|m| (move_order_score(board, &m), m))
        .collect();
    scored.sort_by(|(sa, ma), (sb, mb)| {
        sb.cmp(sa)
            .then_with(|| ma.from.cmp(&mb.from).then(ma.to.cmp(&mb.to)))
    });
    scored.into_iter().map(|(_, m)| m).collect()
}

/// Indique si un coup est une capture (ou en passant).
pub fn is_capture(board: &Board, m: &Move) -> bool {
    board.get(m.to).is_some()
        || (board.en_passant == Some(m.to) && board.col(m.to) != board.col(m.from))
}

/// Indique si un coup est une promotion.
pub fn is_promotion(m: &Move) -> bool {
    m.promotion.is_some()
}
