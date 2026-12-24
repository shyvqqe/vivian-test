export type Connect4Disc = 1 | 2 | null;

export interface Connect4State {
  grid: Connect4Disc[][];
  turn: 1 | 2;
  status: 'playing' | 'won' | 'draw';
  winner: 1 | 2 | null;
  winningCells: Array<[number, number]>;
  lastMove: [number, number] | null;
}

export function createInitialConnect4State(): Connect4State {
  return {
    grid: Array.from({ length: 6 }, () => Array<Connect4Disc>(7).fill(null)),
    turn: 1,
    status: 'playing',
    winner: null,
    winningCells: [],
    lastMove: null,
  };
}

function findConnect4Win(grid: Connect4Disc[][]): { winner: 1 | 2; cells: Array<[number, number]> } | null {
  const dirs = [
    [0, 1],
    [1, 0],
    [1, 1],
    [1, -1],
  ];
  for (let r = 0; r < 6; r += 1) {
    for (let c = 0; c < 7; c += 1) {
      const player = grid[r][c];
      if (!player) continue;
      for (const [dr, dc] of dirs) {
        const cells: Array<[number, number]> = [[r, c]];
        for (let step = 1; step < 4; step += 1) {
          const nr = r + dr * step;
          const nc = c + dc * step;
          if (nr < 0 || nr >= 6 || nc < 0 || nc >= 7 || grid[nr][nc] !== player) break;
          cells.push([nr, nc]);
        }
        if (cells.length === 4) return { winner: player, cells };
      }
    }
  }
  return null;
}

export function dropConnect4Disc(state: Connect4State, col: number): Connect4State {
  if (state.status !== 'playing' || col < 0 || col >= 7) return state;
  let targetRow = -1;
  for (let r = 5; r >= 0; r -= 1) {
    if (!state.grid[r][col]) {
      targetRow = r;
      break;
    }
  }
  if (targetRow === -1) return state;

  const grid = state.grid.map((row) => [...row]);
  grid[targetRow][col] = state.turn;

  const win = findConnect4Win(grid);
  if (win) {
    return {
      grid,
      turn: state.turn,
      status: 'won',
      winner: win.winner,
      winningCells: win.cells,
      lastMove: [targetRow, col],
    };
  }

  const isFull = grid[0].every((cell) => cell !== null);
  return {
    grid,
    turn: state.turn === 1 ? 2 : 1,
    status: isFull ? 'draw' : 'playing',
    winner: null,
    winningCells: [],
    lastMove: [targetRow, col],
  };
}

export function chooseBestConnect4Column(state: Connect4State): number | null {
  const validCols: number[] = [];
  for (let c = 0; c < 7; c += 1) {
    if (!state.grid[0][c]) validCols.push(c);
  }
  if (validCols.length === 0) return null;

  const me = state.turn;
  const opp: 1 | 2 = me === 1 ? 2 : 1;

  // Immediate winning move
  for (const c of validCols) {
    if (dropConnect4Disc(state, c).winner === me) return c;
  }
  // Immediate block
  for (const c of validCols) {
    const oppTry = dropConnect4Disc({ ...state, turn: opp }, c);
    if (oppTry.winner === opp) return c;
  }
  // Prefer center columns
  const pref = [3, 2, 4, 1, 5, 0, 6];
  return pref.find((c) => validCols.includes(c)) ?? validCols[0];
}

export type TttCell = 'X' | 'O' | null;

export interface TicTacToeState {
  cells: TttCell[];
  turn: 'X' | 'O';
  status: 'playing' | 'won' | 'draw';
  winner: 'X' | 'O' | null;
  line: number[];
}

const TTT_LINES = [
  [0, 1, 2],
  [3, 4, 5],
  [6, 7, 8],
  [0, 3, 6],
  [1, 4, 7],
  [2, 5, 8],
  [0, 4, 8],
  [2, 4, 6],
];

export function createInitialTicTacToeState(): TicTacToeState {
  return {
    cells: Array<TttCell>(9).fill(null),
    turn: 'X',
    status: 'playing',
    winner: null,
    line: [],
  };
}

export function playTicTacToeMove(state: TicTacToeState, index: number): TicTacToeState {
  if (state.status !== 'playing' || state.cells[index] !== null) return state;
  const cells = [...state.cells];
  cells[index] = state.turn;
  for (const line of TTT_LINES) {
    const [a, b, c] = line;
    if (cells[a] && cells[a] === cells[b] && cells[a] === cells[c]) {
      return {
        cells,
        turn: state.turn,
        status: 'won',
        winner: cells[a],
        line,
      };
    }
  }
  const draw = cells.every((c) => c !== null);
  return {
    cells,
    turn: state.turn === 'X' ? 'O' : 'X',
    status: draw ? 'draw' : 'playing',
    winner: null,
    line: [],
  };
}

export function chooseBestTicTacToeCell(state: TicTacToeState): number | null {
  const empty = state.cells.map((v, i) => (v === null ? i : -1)).filter((i) => i >= 0);
  if (empty.length === 0) return null;
  const me = state.turn;
  const opp: 'X' | 'O' = me === 'X' ? 'O' : 'X';
  for (const idx of empty) {
    if (playTicTacToeMove(state, idx).winner === me) return idx;
  }
  for (const idx of empty) {
    if (playTicTacToeMove({ ...state, turn: opp }, idx).winner === opp) return idx;
  }
  if (empty.includes(4)) return 4;
  return empty[0];
}

let sharedAudioCtx: AudioContext | null = null;

function getAudioContext(): AudioContext | null {
  if (typeof window === 'undefined') return null;
  const Ctor =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctor) return null;
  if (!sharedAudioCtx) {
    sharedAudioCtx = new Ctor();
  }
  if (sharedAudioCtx.state === 'suspended') {
    void sharedAudioCtx.resume();
  }
  return sharedAudioCtx;
}

export function playGameAudio(
  kind: 'move' | 'capture' | 'check' | 'win' | 'reaction',
  muted = false,
) {
  if (muted) return;
  const ctx = getAudioContext();
  if (!ctx) return;
  const now = ctx.currentTime;

  const scheduleTone = (freq: number, startOffset: number, dur: number, gainPeak: number, type: OscillatorType = 'triangle') => {
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = type;
    osc.frequency.setValueAtTime(freq, now + startOffset);
    gain.gain.setValueAtTime(0.0001, now + startOffset);
    gain.gain.exponentialRampToValueAtTime(gainPeak, now + startOffset + 0.015);
    gain.gain.exponentialRampToValueAtTime(0.0001, now + startOffset + dur);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now + startOffset);
    osc.stop(now + startOffset + dur + 0.02);
  };

  if (kind === 'move') {
    scheduleTone(290, 0, 0.08, 0.08, 'sine');
  } else if (kind === 'capture') {
    scheduleTone(220, 0, 0.06, 0.1, 'triangle');
    scheduleTone(165, 0.04, 0.09, 0.08, 'triangle');
  } else if (kind === 'check') {
    scheduleTone(523.25, 0, 0.1, 0.09, 'sine');
    scheduleTone(659.25, 0.08, 0.14, 0.09, 'sine');
  } else if (kind === 'win') {
    scheduleTone(440, 0, 0.14, 0.09, 'triangle');
    scheduleTone(554.37, 0.1, 0.14, 0.09, 'triangle');
    scheduleTone(659.25, 0.2, 0.25, 0.1, 'triangle');
    scheduleTone(880, 0.32, 0.38, 0.1, 'sine');
  } else {
    scheduleTone(587.33, 0, 0.11, 0.07, 'sine');
  }
}

export class AmbientTrackPreview {
  private timer: number | null = null;
  private step = 0;
  private active = false;

  start(seedText: string, onStop?: () => void) {
    this.stop();
    const ctx = getAudioContext();
    if (!ctx) return;
    this.active = true;
    let hash = 0;
    for (let i = 0; i < seedText.length; i += 1) {
      hash = (hash * 31 + seedText.charCodeAt(i)) | 0;
    }
    const chords = [
      [220, 261.63, 329.63, 392],
      [196, 246.94, 293.66, 392],
      [174.61, 220, 261.63, 349.23],
      [164.81, 196, 246.94, 329.63],
    ];
    const playBar = () => {
      if (!this.active) return;
      const chord = chords[(Math.abs(hash) + this.step) % chords.length];
      this.step += 1;
      const now = ctx.currentTime;
      chord.forEach((freq, idx) => {
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = idx === 0 ? 'sine' : 'triangle';
        osc.frequency.setValueAtTime(freq, now);
        gain.gain.setValueAtTime(0.0001, now);
        gain.gain.exponentialRampToValueAtTime(idx === 0 ? 0.035 : 0.018, now + 0.35);
        gain.gain.exponentialRampToValueAtTime(0.0001, now + 2.2);
        osc.connect(gain);
        gain.connect(ctx.destination);
        osc.start(now);
        osc.stop(now + 2.3);
      });
    };
    playBar();
    this.timer = window.setInterval(playBar, 2100);
    // Keep callback reference clean if needed externally
    void onStop;
  }

  stop() {
    this.active = false;
    if (this.timer !== null) {
      window.clearInterval(this.timer);
      this.timer = null;
    }
  }
}
