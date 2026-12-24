export type CheckersColor = 'w' | 'b';

export interface CheckersPiece {
  color: CheckersColor;
  king: boolean;
}

export interface CheckersMove {
  fromRow: number;
  fromCol: number;
  toRow: number;
  toCol: number;
  captures: Array<{ row: number; col: number }>;
  notation: string;
}

export interface CheckersState {
  board: Array<Array<CheckersPiece | null>>;
  turn: CheckersColor;
  lockedPiece: { row: number; col: number } | null;
  moveHistory: string[];
  status: 'playing' | 'finished';
  winner: CheckersColor | null;
  lastMove: { fromRow: number; fromCol: number; toRow: number; toCol: number } | null;
}

function sqName(r: number, c: number): string {
  return `${String.fromCharCode(97 + c)}${8 - r}`;
}

export function createInitialCheckersState(): CheckersState {
  const board: Array<Array<CheckersPiece | null>> = Array.from({ length: 8 }, () =>
    Array<CheckersPiece | null>(8).fill(null),
  );

  for (let r = 0; r < 8; r += 1) {
    for (let c = 0; c < 8; c += 1) {
      if ((r + c) % 2 === 1) {
        if (r < 3) board[r][c] = { color: 'b', king: false };
        else if (r > 4) board[r][c] = { color: 'w', king: false };
      }
    }
  }

  return {
    board,
    turn: 'w',
    lockedPiece: null,
    moveHistory: [],
    status: 'playing',
    winner: null,
    lastMove: null,
  };
}

function cloneBoard(board: Array<Array<CheckersPiece | null>>): Array<Array<CheckersPiece | null>> {
  return board.map((row) => row.map((p) => (p ? { ...p } : null)));
}

function getPieceCaptures(
  board: Array<Array<CheckersPiece | null>>,
  r: number,
  c: number,
  piece: CheckersPiece,
): CheckersMove[] {
  const enemy: CheckersColor = piece.color === 'w' ? 'b' : 'w';
  const moves: CheckersMove[] = [];
  const dirs = piece.king
    ? [[-1, -1], [-1, 1], [1, -1], [1, 1]]
    : [[-1, -1], [-1, 1], [1, -1], [1, 1]]; // Russian checkers allows backward captures too!

  for (const [dr, dc] of dirs) {
    const midR = r + dr;
    const midC = c + dc;
    const landR = r + dr * 2;
    const landC = c + dc * 2;
    if (landR < 0 || landR >= 8 || landC < 0 || landC >= 8) continue;
    const jumped = board[midR][midC];
    if (jumped && jumped.color === enemy && !board[landR][landC]) {
      moves.push({
        fromRow: r,
        fromCol: c,
        toRow: landR,
        toCol: landC,
        captures: [{ row: midR, col: midC }],
        notation: `${sqName(r, c)}:${sqName(landR, landC)}`,
      });
    }
  }
  return moves;
}

function getPieceQuietMoves(
  board: Array<Array<CheckersPiece | null>>,
  r: number,
  c: number,
  piece: CheckersPiece,
): CheckersMove[] {
  const moves: CheckersMove[] = [];
  const dirs = piece.king
    ? [[-1, -1], [-1, 1], [1, -1], [1, 1]]
    : piece.color === 'w'
      ? [[-1, -1], [-1, 1]]
      : [[1, -1], [1, 1]];

  for (const [dr, dc] of dirs) {
    const nr = r + dr;
    const nc = c + dc;
    if (nr < 0 || nr >= 8 || nc < 0 || nc >= 8) continue;
    if (!board[nr][nc]) {
      moves.push({
        fromRow: r,
        fromCol: c,
        toRow: nr,
        toCol: nc,
        captures: [],
        notation: `${sqName(r, c)}-${sqName(nr, nc)}`,
      });
    }
  }
  return moves;
}

export function getLegalCheckersMoves(state: CheckersState): CheckersMove[] {
  if (state.status !== 'playing') return [];

  if (state.lockedPiece) {
    const { row, col } = state.lockedPiece;
    const p = state.board[row][col];
    if (!p || p.color !== state.turn) return [];
    return getPieceCaptures(state.board, row, col, p);
  }

  const captures: CheckersMove[] = [];
  const quiet: CheckersMove[] = [];

  for (let r = 0; r < 8; r += 1) {
    for (let c = 0; c < 8; c += 1) {
      const p = state.board[r][c];
      if (!p || p.color !== state.turn) continue;
      captures.push(...getPieceCaptures(state.board, r, c, p));
      quiet.push(...getPieceQuietMoves(state.board, r, c, p));
    }
  }

  return captures.length > 0 ? captures : quiet;
}

export function applyCheckersMove(state: CheckersState, move: CheckersMove): CheckersState {
  const board = cloneBoard(state.board);
  const piece = { ...board[move.fromRow][move.fromCol]! };
  board[move.fromRow][move.fromCol] = null;

  for (const cap of move.captures) {
    board[cap.row][cap.col] = null;
  }

  if ((piece.color === 'w' && move.toRow === 0) || (piece.color === 'b' && move.toRow === 7)) {
    piece.king = true;
  }
  board[move.toRow][move.toCol] = piece;

  // Check for chain capture with the same piece
  if (move.captures.length > 0) {
    const followUps = getPieceCaptures(board, move.toRow, move.toCol, piece);
    if (followUps.length > 0) {
      return {
        board,
        turn: state.turn,
        lockedPiece: { row: move.toRow, col: move.toCol },
        moveHistory: [...state.moveHistory, move.notation],
        status: 'playing',
        winner: null,
        lastMove: {
          fromRow: move.fromRow,
          fromCol: move.fromCol,
          toRow: move.toRow,
          toCol: move.toCol,
        },
      };
    }
  }

  const nextTurn: CheckersColor = state.turn === 'w' ? 'b' : 'w';
  const nextState: CheckersState = {
    board,
    turn: nextTurn,
    lockedPiece: null,
    moveHistory: [...state.moveHistory, move.notation],
    status: 'playing',
    winner: null,
    lastMove: {
      fromRow: move.fromRow,
      fromCol: move.fromCol,
      toRow: move.toRow,
      toCol: move.toCol,
    },
  };

  const nextMoves = getLegalCheckersMoves(nextState);
  if (nextMoves.length === 0) {
    return {
      ...nextState,
      status: 'finished',
      winner: state.turn,
    };
  }
  return nextState;
}

function evaluateCheckers(state: CheckersState): number {
  let score = 0;
  for (let r = 0; r < 8; r += 1) {
    for (let c = 0; c < 8; c += 1) {
      const p = state.board[r][c];
      if (!p) continue;
      const val = p.king ? 190 : 100 + (p.color === 'b' ? r * 4 : (7 - r) * 4);
      score += p.color === 'b' ? val : -val;
    }
  }
  return score;
}

export function chooseBestCheckersMove(state: CheckersState): CheckersMove | null {
  const moves = getLegalCheckersMoves(state);
  if (moves.length === 0) return null;

  const isMax = state.turn === 'b';
  let best = moves[0];
  let bestScore = isMax ? -Infinity : Infinity;

  for (const m of moves) {
    let sim = applyCheckersMove(state, m);
    // Finish forced jump chains for evaluation
    let guard = 0;
    while (sim.lockedPiece && sim.status === 'playing' && guard < 6) {
      const chain = getLegalCheckersMoves(sim);
      if (chain.length === 0) break;
      sim = applyCheckersMove(sim, chain[0]);
      guard += 1;
    }

    let score = evaluateCheckers(sim);
    if (sim.status === 'finished') {
      score = sim.winner === 'b' ? 50000 : -50000;
    } else if (m.captures.length > 0) {
      score += isMax ? 45 : -45;
    }

    if (isMax ? score > bestScore : score < bestScore) {
      bestScore = score;
      best = m;
    }
  }
  return best;
}
