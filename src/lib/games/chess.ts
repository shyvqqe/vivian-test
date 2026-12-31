export type PieceColor = 'w' | 'b';
export type ChessPieceType = 'p' | 'n' | 'b' | 'r' | 'q' | 'k';

export interface ChessPiece {
  color: PieceColor;
  type: ChessPieceType;
}

export interface CastlingRights {
  wK: boolean;
  wQ: boolean;
  bK: boolean;
  bQ: boolean;
}

export interface ChessMove {
  fromRow: number;
  fromCol: number;
  toRow: number;
  toCol: number;
  promotion?: ChessPieceType;
  isCastle?: 'K' | 'Q';
  isEnPassant?: boolean;
  captured?: ChessPiece | null;
  notation: string;
}

export interface ChessState {
  board: Array<Array<ChessPiece | null>>;
  turn: PieceColor;
  castling: CastlingRights;
  enPassant: { row: number; col: number } | null;
  halfmoveClock: number;
  moveHistory: string[];
  capturedByWhite: ChessPiece[];
  capturedByBlack: ChessPiece[];
  inCheck: boolean;
  status: 'playing' | 'checkmate' | 'stalemate';
  winner: PieceColor | 'draw' | null;
  lastMove: { fromRow: number; fromCol: number; toRow: number; toCol: number } | null;
}

const PIECE_VALUES: Record<ChessPieceType, number> = {
  p: 100,
  n: 320,
  b: 330,
  r: 500,
  q: 900,
  k: 20000,
};

export function createInitialChessState(): ChessState {
  const emptyRow = () => Array<ChessPiece | null>(8).fill(null);
  const board = Array.from({ length: 8 }, emptyRow);
  const backRank: ChessPieceType[] = ['r', 'n', 'b', 'q', 'k', 'b', 'n', 'r'];

  for (let col = 0; col < 8; col += 1) {
    board[0][col] = { color: 'b', type: backRank[col] };
    board[1][col] = { color: 'b', type: 'p' };
    board[6][col] = { color: 'w', type: 'p' };
    board[7][col] = { color: 'w', type: backRank[col] };
  }

  return {
    board,
    turn: 'w',
    castling: { wK: true, wQ: true, bK: true, bQ: true },
    enPassant: null,
    halfmoveClock: 0,
    moveHistory: [],
    capturedByWhite: [],
    capturedByBlack: [],
    inCheck: false,
    status: 'playing',
    winner: null,
    lastMove: null,
  };
}

function cloneBoard(board: Array<Array<ChessPiece | null>>): Array<Array<ChessPiece | null>> {
  return board.map((row) => row.map((cell) => (cell ? { ...cell } : null)));
}

function sqName(row: number, col: number): string {
  const file = String.fromCharCode(97 + col);
  const rank = String(8 - row);
  return `${file}${rank}`;
}

export function isSquareAttacked(
  board: Array<Array<ChessPiece | null>>,
  targetRow: number,
  targetCol: number,
  byColor: PieceColor,
): boolean {
  const pawnDir = byColor === 'w' ? 1 : -1;
  for (const dc of [-1, 1]) {
    const pr = targetRow + pawnDir;
    const pc = targetCol + dc;
    if (pr >= 0 && pr < 8 && pc >= 0 && pc < 8) {
      const p = board[pr][pc];
      if (p && p.color === byColor && p.type === 'p') return true;
    }
  }

  const knightOffsets = [
    [-2, -1], [-2, 1], [-1, -2], [-1, 2],
    [1, -2], [1, 2], [2, -1], [2, 1],
  ];
  for (const [dr, dc] of knightOffsets) {
    const nr = targetRow + dr;
    const nc = targetCol + dc;
    if (nr >= 0 && nr < 8 && nc >= 0 && nc < 8) {
      const p = board[nr][nc];
      if (p && p.color === byColor && p.type === 'n') return true;
    }
  }

  for (let dr = -1; dr <= 1; dr += 1) {
    for (let dc = -1; dc <= 1; dc += 1) {
      if (dr === 0 && dc === 0) continue;
      const kr = targetRow + dr;
      const kc = targetCol + dc;
      if (kr >= 0 && kr < 8 && kc >= 0 && kc < 8) {
        const p = board[kr][kc];
        if (p && p.color === byColor && p.type === 'k') return true;
      }
    }
  }

  const orthoDirs = [[-1, 0], [1, 0], [0, -1], [0, 1]];
  for (const [dr, dc] of orthoDirs) {
    let r = targetRow + dr;
    let c = targetCol + dc;
    while (r >= 0 && r < 8 && c >= 0 && c < 8) {
      const p = board[r][c];
      if (p) {
        if (p.color === byColor && (p.type === 'r' || p.type === 'q')) return true;
        break;
      }
      r += dr;
      c += dc;
    }
  }

  const diagDirs = [[-1, -1], [-1, 1], [1, -1], [1, 1]];
  for (const [dr, dc] of diagDirs) {
    let r = targetRow + dr;
    let c = targetCol + dc;
    while (r >= 0 && r < 8 && c >= 0 && c < 8) {
      const p = board[r][c];
      if (p) {
        if (p.color === byColor && (p.type === 'b' || p.type === 'q')) return true;
        break;
      }
      r += dr;
      c += dc;
    }
  }

  return false;
}

function findKing(board: Array<Array<ChessPiece | null>>, color: PieceColor): { row: number; col: number } | null {
  for (let r = 0; r < 8; r += 1) {
    for (let c = 0; c < 8; c += 1) {
      const p = board[r][c];
      if (p && p.color === color && p.type === 'k') return { row: r, col: c };
    }
  }
  return null;
}

function generatePseudoMoves(state: ChessState): ChessMove[] {
  const moves: ChessMove[] = [];
  const { board, turn, castling, enPassant } = state;
  const enemy: PieceColor = turn === 'w' ? 'b' : 'w';

  for (let r = 0; r < 8; r += 1) {
    for (let c = 0; c < 8; c += 1) {
      const piece = board[r][c];
      if (!piece || piece.color !== turn) continue;

      if (piece.type === 'p') {
        const dir = turn === 'w' ? -1 : 1;
        const startRow = turn === 'w' ? 6 : 1;
        const promoRow = turn === 'w' ? 0 : 7;

        const nextR = r + dir;
        if (nextR >= 0 && nextR < 8 && !board[nextR][c]) {
          if (nextR === promoRow) {
            moves.push({
              fromRow: r, fromCol: c, toRow: nextR, toCol: c,
              promotion: 'q',
              notation: `${sqName(nextR, c)}=Q`,
            });
          } else {
            moves.push({
              fromRow: r, fromCol: c, toRow: nextR, toCol: c,
              notation: sqName(nextR, c),
            });
            const doubleR = r + dir * 2;
            if (r === startRow && !board[doubleR][c]) {
              moves.push({
                fromRow: r, fromCol: c, toRow: doubleR, toCol: c,
                notation: sqName(doubleR, c),
              });
            }
          }
        }

        for (const dc of [-1, 1]) {
          const tc = c + dc;
          if (nextR < 0 || nextR >= 8 || tc < 0 || tc >= 8) continue;
          const target = board[nextR][tc];
          if (target && target.color === enemy) {
            const note = `${String.fromCharCode(97 + c)}x${sqName(nextR, tc)}${nextR === promoRow ? '=Q' : ''}`;
            moves.push({
              fromRow: r, fromCol: c, toRow: nextR, toCol: tc,
              captured: target,
              promotion: nextR === promoRow ? 'q' : undefined,
              notation: note,
            });
          } else if (enPassant && enPassant.row === nextR && enPassant.col === tc) {
            const epTarget = board[r][tc];
            if (epTarget && epTarget.color === enemy && epTarget.type === 'p') {
              moves.push({
                fromRow: r, fromCol: c, toRow: nextR, toCol: tc,
                captured: epTarget,
                isEnPassant: true,
                notation: `${String.fromCharCode(97 + c)}x${sqName(nextR, tc)}`,
              });
            }
          }
        }
        continue;
      }

      const prefixMap: Record<Exclude<ChessPieceType, 'p'>, string> = {
        n: 'N', b: 'B', r: 'R', q: 'Q', k: 'K',
      };
      const prefix = prefixMap[piece.type];

      if (piece.type === 'n') {
        const jumps = [
          [-2, -1], [-2, 1], [-1, -2], [-1, 2],
          [1, -2], [1, 2], [2, -1], [2, 1],
        ];
        for (const [dr, dc] of jumps) {
          const nr = r + dr;
          const nc = c + dc;
          if (nr < 0 || nr >= 8 || nc < 0 || nc >= 8) continue;
          const target = board[nr][nc];
          if (!target || target.color === enemy) {
            moves.push({
              fromRow: r, fromCol: c, toRow: nr, toCol: nc,
              captured: target,
              notation: `${prefix}${target ? 'x' : ''}${sqName(nr, nc)}`,
            });
          }
        }
        continue;
      }

      if (piece.type === 'k') {
        for (let dr = -1; dr <= 1; dr += 1) {
          for (let dc = -1; dc <= 1; dc += 1) {
            if (dr === 0 && dc === 0) continue;
            const nr = r + dr;
            const nc = c + dc;
            if (nr < 0 || nr >= 8 || nc < 0 || nc >= 8) continue;
            const target = board[nr][nc];
            if (!target || target.color === enemy) {
              moves.push({
                fromRow: r, fromCol: c, toRow: nr, toCol: nc,
                captured: target,
                notation: `K${target ? 'x' : ''}${sqName(nr, nc)}`,
              });
            }
          }
        }

        const homeRow = turn === 'w' ? 7 : 0;
        if (r === homeRow && c === 4 && !isSquareAttacked(board, homeRow, 4, enemy)) {
          const canK = turn === 'w' ? castling.wK : castling.bK;
          if (
            canK &&
            !board[homeRow][5] &&
            !board[homeRow][6] &&
            board[homeRow][7]?.color === turn &&
            board[homeRow][7]?.type === 'r' &&
            !isSquareAttacked(board, homeRow, 5, enemy) &&
            !isSquareAttacked(board, homeRow, 6, enemy)
          ) {
            moves.push({
              fromRow: homeRow, fromCol: 4, toRow: homeRow, toCol: 6,
              isCastle: 'K',
              notation: 'O-O',
            });
          }

          const canQ = turn === 'w' ? castling.wQ : castling.bQ;
          if (
            canQ &&
            !board[homeRow][3] &&
            !board[homeRow][2] &&
            !board[homeRow][1] &&
            board[homeRow][0]?.color === turn &&
            board[homeRow][0]?.type === 'r' &&
            !isSquareAttacked(board, homeRow, 3, enemy) &&
            !isSquareAttacked(board, homeRow, 2, enemy)
          ) {
            moves.push({
              fromRow: homeRow, fromCol: 4, toRow: homeRow, toCol: 2,
              isCastle: 'Q',
              notation: 'O-O-O',
            });
          }
        }
        continue;
      }

      const dirs: Array<[number, number]> = [];
      if (piece.type === 'b' || piece.type === 'q') {
        dirs.push([-1, -1], [-1, 1], [1, -1], [1, 1]);
      }
      if (piece.type === 'r' || piece.type === 'q') {
        dirs.push([-1, 0], [1, 0], [0, -1], [0, 1]);
      }
      for (const [dr, dc] of dirs) {
        let nr = r + dr;
        let nc = c + dc;
        while (nr >= 0 && nr < 8 && nc >= 0 && nc < 8) {
          const target = board[nr][nc];
          if (!target) {
            moves.push({
              fromRow: r, fromCol: c, toRow: nr, toCol: nc,
              notation: `${prefix}${sqName(nr, nc)}`,
            });
          } else {
            if (target.color === enemy) {
              moves.push({
                fromRow: r, fromCol: c, toRow: nr, toCol: nc,
                captured: target,
                notation: `${prefix}x${sqName(nr, nc)}`,
              });
            }
            break;
          }
          nr += dr;
          nc += dc;
        }
      }
    }
  }

  return moves;
}

function applyRawMove(state: ChessState, move: ChessMove): {
  board: Array<Array<ChessPiece | null>>;
  castling: CastlingRights;
  enPassant: { row: number; col: number } | null;
  captured: ChessPiece | null;
} {
  const board = cloneBoard(state.board);
  const moving = board[move.fromRow][move.fromCol]!;
  let captured = board[move.toRow][move.toCol];

  board[move.fromRow][move.fromCol] = null;
  if (move.isEnPassant) {
    captured = board[move.fromRow][move.toCol];
    board[move.fromRow][move.toCol] = null;
  }

  board[move.toRow][move.toCol] = move.promotion
    ? { color: moving.color, type: move.promotion }
    : moving;

  if (move.isCastle === 'K') {
    board[move.fromRow][5] = board[move.fromRow][7];
    board[move.fromRow][7] = null;
  } else if (move.isCastle === 'Q') {
    board[move.fromRow][3] = board[move.fromRow][0];
    board[move.fromRow][0] = null;
  }

  const castling = { ...state.castling };
  if (moving.type === 'k') {
    if (moving.color === 'w') {
      castling.wK = false;
      castling.wQ = false;
    } else {
      castling.bK = false;
      castling.bQ = false;
    }
  }
  if (moving.type === 'r') {
    if (move.fromRow === 7 && move.fromCol === 0) castling.wQ = false;
    if (move.fromRow === 7 && move.fromCol === 7) castling.wK = false;
    if (move.fromRow === 0 && move.fromCol === 0) castling.bQ = false;
    if (move.fromRow === 0 && move.fromCol === 7) castling.bK = false;
  }
  if (move.toRow === 0 && move.toCol === 0) castling.bQ = false;
  if (move.toRow === 0 && move.toCol === 7) castling.bK = false;
  if (move.toRow === 7 && move.toCol === 0) castling.wQ = false;
  if (move.toRow === 7 && move.toCol === 7) castling.wK = false;

  let enPassant: { row: number; col: number } | null = null;
  if (moving.type === 'p' && Math.abs(move.toRow - move.fromRow) === 2) {
    enPassant = { row: (move.fromRow + move.toRow) / 2, col: move.fromCol };
  }

  return { board, castling, enPassant, captured };
}

export function getLegalChessMoves(state: ChessState): ChessMove[] {
  if (state.status !== 'playing') return [];
  const enemy: PieceColor = state.turn === 'w' ? 'b' : 'w';
  return generatePseudoMoves(state).filter((move) => {
    const next = applyRawMove(state, move);
    const king = findKing(next.board, state.turn);
    if (!king) return false;
    return !isSquareAttacked(next.board, king.row, king.col, enemy);
  });
}

export function applyChessMove(state: ChessState, move: ChessMove): ChessState {
  const nextRaw = applyRawMove(state, move);
  const nextTurn: PieceColor = state.turn === 'w' ? 'b' : 'w';
  const prevColor = state.turn;
  const capturedByWhite = [...state.capturedByWhite];
  const capturedByBlack = [...state.capturedByBlack];
  if (nextRaw.captured) {
    if (prevColor === 'w') capturedByWhite.push(nextRaw.captured);
    else capturedByBlack.push(nextRaw.captured);
  }

  const nextEnemyKing = findKing(nextRaw.board, nextTurn);
  const inCheck = nextEnemyKing
    ? isSquareAttacked(nextRaw.board, nextEnemyKing.row, nextEnemyKing.col, prevColor)
    : false;

  const tentative: ChessState = {
    board: nextRaw.board,
    turn: nextTurn,
    castling: nextRaw.castling,
    enPassant: nextRaw.enPassant,
    halfmoveClock:
      state.board[move.fromRow][move.fromCol]?.type === 'p' || nextRaw.captured
        ? 0
        : state.halfmoveClock + 1,
    moveHistory: state.moveHistory,
    capturedByWhite,
    capturedByBlack,
    inCheck,
    status: 'playing',
    winner: null,
    lastMove: {
      fromRow: move.fromRow,
      fromCol: move.fromCol,
      toRow: move.toRow,
      toCol: move.toCol,
    },
  };

  const hasInsufficientMaterial = (() => {
    const minor: ChessPiece[] = [];
    for (let r = 0; r < 8; r += 1) {
      for (let c = 0; c < 8; c += 1) {
        const p = tentative.board[r][c];
        if (!p || p.type === 'k') continue;
        if (p.type === 'p' || p.type === 'r' || p.type === 'q') return false;
        minor.push(p);
        if (minor.length > 1) return false;
      }
    }
    return true;
  })();

  const replies = getLegalChessMoves(tentative);
  let status: ChessState['status'] = 'playing';
  let winner: ChessState['winner'] = null;
  let finalNote = move.notation;

  if (replies.length === 0) {
    if (inCheck) {
      status = 'checkmate';
      winner = prevColor;
      finalNote += '#';
    } else {
      status = 'stalemate';
      winner = 'draw';
    }
  } else if (tentative.halfmoveClock >= 100 || hasInsufficientMaterial) {
    status = 'stalemate';
    winner = 'draw';
    if (inCheck) finalNote += '+';
  } else if (inCheck) {
    finalNote += '+';
  }

  return {
    ...tentative,
    moveHistory: [...state.moveHistory, finalNote],
    status,
    winner,
  };
}

function evaluateChessBoard(state: ChessState): number {
  let score = 0;
  for (let r = 0; r < 8; r += 1) {
    for (let c = 0; c < 8; c += 1) {
      const p = state.board[r][c];
      if (!p) continue;
      const centerDist = Math.abs(3.5 - r) + Math.abs(3.5 - c);
      const posBonus = (3.5 - centerDist) * (p.type === 'p' ? 5 : p.type === 'n' ? 8 : 3);
      const val = PIECE_VALUES[p.type] + posBonus;
      score += p.color === 'b' ? val : -val;
    }
  }
  return score;
}

export function chooseBestChessMove(state: ChessState): ChessMove | null {
  const moves = getLegalChessMoves(state);
  if (moves.length === 0) return null;

  const isMax = state.turn === 'b';
  let bestMove = moves[0];
  let bestScore = isMax ? -Infinity : Infinity;

  // Order captures first for speed and sharper evaluation.
  const ordered = [...moves].sort((a, b) => (b.captured ? 1 : 0) - (a.captured ? 1 : 0));

  for (const move of ordered) {
    const after = applyChessMove(state, move);
    let score: number;
    if (after.status === 'checkmate') {
      score = isMax ? 100000 : -100000;
    } else if (after.status === 'stalemate') {
      score = 0;
    } else {
      const responses = getLegalChessMoves(after).sort(
        (a, b) => (b.captured ? 1 : 0) - (a.captured ? 1 : 0),
      );
      if (responses.length === 0) {
        score = evaluateChessBoard(after);
      } else {
        // 2-ply minimax lookahead (fast on client)
        let worstReply = isMax ? Infinity : -Infinity;
        for (const reply of responses.slice(0, 26)) {
          const afterReply = applyChessMove(after, reply);
          let val = evaluateChessBoard(afterReply);
          if (afterReply.status === 'checkmate') {
            val = isMax ? -99000 : 99000;
          } else if (afterReply.status === 'stalemate') {
            val = 0;
          }
          if (isMax ? val < worstReply : val > worstReply) {
            worstReply = val;
          }
        }
        score = worstReply;
      }
    }

    if (isMax ? score > bestScore : score < bestScore) {
      bestScore = score;
      bestMove = move;
    }
  }

  return bestMove;
}
