import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Bot,
  Film,
  ImagePlus,
  RotateCcw,
  Send,
  Trophy,
  Users,
  Volume2,
  VolumeX,
} from 'lucide-react';
import { apiRequest } from '../lib/api';
import {
  applyChessMove,
  chooseBestChessMove,
  createInitialChessState,
  getLegalChessMoves,
  type ChessMove,
  type ChessPiece,
  type ChessState,
} from '../lib/games/chess';
import {
  applyCheckersMove,
  chooseBestCheckersMove,
  createInitialCheckersState,
  getLegalCheckersMoves,
  type CheckersMove,
  type CheckersState,
} from '../lib/games/checkers';
import {
  chooseBestConnect4Column,
  chooseBestTicTacToeCell,
  createInitialConnect4State,
  createInitialTicTacToeState,
  dropConnect4Disc,
  playGameAudio,
  playTicTacToeMove,
  type Connect4State,
  type TicTacToeState,
} from '../lib/games/boardGames';
import { isVideoSource, sanitizeMediaUrl } from '../lib/vivian';
import type { GameKind, GameMediaReaction, GamesStateResponse } from '../types/vivian';

interface GamesViewProps {
  authenticated?: boolean;
  csrf?: string;
}

const GAME_TABS: Array<{ id: GameKind; title: string; subtitle: string }> = [
  { id: 'chess', title: 'Шахматы', subtitle: '8×8 · Классика + AI' },
  { id: 'checkers', title: 'Шашки', subtitle: 'Дамки и серии взятий' },
  { id: 'connect4', title: '4 в ряд', subtitle: 'Дуэль на фишках' },
  { id: 'tictactoe', title: 'Крестики-нолики', subtitle: 'Быстрый раунд 3×3' },
];

const BUILTIN_VIDEO_GIF_PRESETS: Array<{
  id: string;
  label: string;
  palette: [string, string, string];
  caption: string;
}> = [
  {
    id: 'checkmate-spark',
    label: 'Checkmate Fireworks GIF',
    palette: ['#24172a', '#d88ca4', '#f4d3a1'],
    caption: 'Шах и мат!',
  },
  {
    id: 'neon-crown',
    label: 'King Promotion Loop',
    palette: ['#131d2c', '#58b4d1', '#b6f0ff'],
    caption: 'Дамка в игре',
  },
  {
    id: 'vinyl-gg',
    label: 'GG Vinyl Chill Clip',
    palette: ['#1f1a18', '#bfb0d0', '#efe2d0'],
    caption: 'GG · Отличная партия',
  },
  {
    id: 'tactical-bluff',
    label: 'Calculated Move Clip',
    palette: ['#182620', '#6ec496', '#dff5e6'],
    caption: 'Точный расчёт',
  },
];

function renderChessPieceSvg(piece: ChessPiece) {
  const isWhite = piece.color === 'w';
  const fill = isWhite ? '#f4efe8' : '#231d27';
  const stroke = isWhite ? '#231d27' : '#e6dcf0';
  const inner = isWhite ? '#bfb0d0' : '#9c86b5';

  switch (piece.type) {
    case 'p':
      return (
        <svg viewBox="0 0 45 45" className="h-[74%] w-[74%] drop-shadow-sm" aria-hidden="true">
          <path
            d="M22.5 9c-2.21 0-4 1.79-4 4 0 .89.29 1.71.78 2.38C17.33 16.5 16 18.59 16 21c0 2.03.94 3.84 2.41 5.03-3 1.06-7.41 5.55-7.41 13.47h23c0-7.92-4.41-12.41-7.41-13.47 1.47-1.19 2.41-3 2.41-5.03 0-2.41-1.33-4.5-3.28-5.62.49-.67.78-1.49.78-2.38 0-2.21-1.79-4-4-4z"
            fill={fill}
            stroke={stroke}
            strokeWidth="2.1"
            strokeLinecap="round"
          />
        </svg>
      );
    case 'r':
      return (
        <svg viewBox="0 0 45 45" className="h-[76%] w-[76%] drop-shadow-sm" aria-hidden="true">
          <g fill={fill} stroke={stroke} strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round">
            <path d="M9 39h27v-3H9v3zM12 36v-4h21v4H12zM11 14V9h4v2h5V9h5v2h5V9h4v5" />
            <path d="M34 14l-3 3H14l-3-3" />
            <path d="M31 17v12.5H14V17" />
            <path d="M31 29.5l1.5 2.5h-20l1.5-2.5" />
          </g>
        </svg>
      );
    case 'n':
      return (
        <svg viewBox="0 0 45 45" className="h-[78%] w-[78%] drop-shadow-sm" aria-hidden="true">
          <g fill={fill} stroke={stroke} strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round">
            <path d="M 22,10 C 32.5,11 38.5,18 38,39 L 15,39 C 15,30 25,32.5 23,18" />
            <path d="M 24,18 C 24.38,20.91 18.45,25.37 16,27 C 13,29 13.18,31.34 11,31 C 9.958,30.06 12.41,27.96 11,28 C 10,28 11.19,29.23 10,30 C 9,30 5.997,31 6,26 C 6,24 12,14 12,14 C 12,14 13.89,12.1 14,10.5 C 13.27,9.506 13.5,8.5 13.5,7.5 C 14.5,6.5 16.5,10 16.5,10 L 18.5,10 C 18.5,10 19.28,8.008 21,7 C 22,7 22,10 22,10" />
            <circle cx="15" cy="15.5" r="1.2" fill={stroke} />
          </g>
        </svg>
      );
    case 'b':
      return (
        <svg viewBox="0 0 45 45" className="h-[78%] w-[78%] drop-shadow-sm" aria-hidden="true">
          <g fill={fill} stroke={stroke} strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round">
            <path d="M9 36c3.39-.97 10.11.43 13.5-2 3.39 2.43 10.11 1.03 13.5 2 0 0 1.65.54 3 2-.68.97-1.65.99-3 .5-3.39-.97-10.11.46-13.5-1-3.39 1.46-10.11.03-13.5 1-1.35.49-2.32.47-3-.5 1.35-1.94 3-2 3-2z" />
            <path d="M15 32c2.5 2.5 12.5 2.5 15 0 .5-1.5 0-2 0-2 0-2.5-2.5-4-2.5-4 5.5-1.5 6-11.5-5-15.5-11 4-10.5 14-5 15.5 0 0-2.5 1.5-2.5 4 0 0-.5.5 0 2z" />
            <circle cx="22.5" cy="8" r="2.5" />
            <path d="M17.5 26h10M22.5 16v5M20 18.5h5" stroke={inner} strokeWidth="1.8" />
          </g>
        </svg>
      );
    case 'q':
      return (
        <svg viewBox="0 0 45 45" className="h-[80%] w-[80%] drop-shadow-sm" aria-hidden="true">
          <g fill={fill} stroke={stroke} strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
            <circle cx="6" cy="12" r="2.4" />
            <circle cx="14" cy="9" r="2.4" />
            <circle cx="22.5" cy="8" r="2.4" />
            <circle cx="31" cy="9" r="2.4" />
            <circle cx="39" cy="12" r="2.4" />
            <path d="M9 26c8.5-1.5 21-1.5 27 0l2.5-12.5L31 25l-.3-14.1-5.2 13.6-3-14.5-3 14.5-5.2-13.6L14 25 6.5 13.5 9 26z" />
            <path d="M9 26c0 2 1.5 2 2.5 4 1 1.5 1 1 .5 3.5-1.5 1-1.5 2.5-1.5 2.5-1.5 1.5.5 2.5.5 2.5 6.5 1 16.5 1 23 0 0 0 1.5-1 0-2.5 0 0 .5-1.5-1-2.5-.5-2.5-.5-2 .5-3.5 1-2 2.5-2 2.5-4-8.5-1.5-18.5-1.5-27 0z" />
          </g>
        </svg>
      );
    case 'k':
      return (
        <svg viewBox="0 0 45 45" className="h-[80%] w-[80%] drop-shadow-sm" aria-hidden="true">
          <g fill={fill} stroke={stroke} strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round">
            <path d="M22.5 11.63V6M20 8h5" />
            <path d="M22.5 25s4.5-7.5 3-10.5c0 0-1-2.5-3-2.5s-3 2.5-3 2.5c-1.5 3 3 10.5 3 10.5" />
            <path d="M11.5 37c5.5 3.5 15.5 3.5 21 0v-7s9-4.5 6-10.5c-4-6.5-13.5-3.5-16 4V27v-3.5c-3.5-7.5-13-10.5-16-4-3 6 5 10 5 10V37z" />
            <path d="M11.5 30c5.5-3 15.5-3 21 0M11.5 33.5c5.5-3 15.5-3 21 0" stroke={inner} strokeWidth="1.6" />
          </g>
        </svg>
      );
  }
}

const AnimatedPresetCanvas: React.FC<{ presetId: string }> = ({ presetId }) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const preset =
    BUILTIN_VIDEO_GIF_PRESETS.find((p) => p.id === presetId) ?? BUILTIN_VIDEO_GIF_PRESETS[0];

  useEffect(() => {
    let rafId = 0;
    const draw = (now: number) => {
      const canvas = canvasRef.current;
      if (canvas) {
        const ctx = canvas.getContext('2d');
        if (ctx) {
          const w = canvas.width;
          const h = canvas.height;
          const t = now * 0.002;
          const grad = ctx.createLinearGradient(0, 0, w, h);
          grad.addColorStop(0, preset.palette[0]);
          grad.addColorStop(1, '#121014');
          ctx.fillStyle = grad;
          ctx.fillRect(0, 0, w, h);

          // Procedural firework / equalizer particles simulating smooth GIF/Video loops
          for (let i = 0; i < 14; i += 1) {
            const angle = t * (0.7 + (i % 3) * 0.25) + i * 0.45;
            const radius = 24 + 42 * (0.5 + 0.5 * Math.sin(t * 1.4 + i));
            const x = w * 0.5 + Math.cos(angle) * radius * 1.3;
            const y = h * 0.46 + Math.sin(angle * 1.2) * radius * 0.7;
            ctx.beginPath();
            ctx.arc(x, y, 4 + (i % 4) * 2.5, 0, Math.PI * 2);
            ctx.fillStyle = i % 2 === 0 ? preset.palette[1] : preset.palette[2];
            ctx.globalAlpha = 0.72;
            ctx.fill();
          }
          ctx.globalAlpha = 1;
          ctx.fillStyle = 'rgba(255,255,255,0.92)';
          ctx.font = '600 18px "Plus Jakarta Sans", sans-serif';
          ctx.textAlign = 'center';
          ctx.fillText(preset.caption, w / 2, h - 24);
        }
      }
      rafId = window.requestAnimationFrame(draw);
    };
    rafId = window.requestAnimationFrame(draw);
    return () => window.cancelAnimationFrame(rafId);
  }, [preset]);

  return (
    <canvas
      ref={canvasRef}
      width={360}
      height={200}
      className="h-44 w-full rounded-xl border border-[var(--line-strong)] object-cover"
    />
  );
};

export const GamesView: React.FC<GamesViewProps> = ({ authenticated = false, csrf = '' }) => {
  const [activeGame, setActiveGame] = useState<GameKind>('chess');
  const [vsBot, setVsBot] = useState<boolean>(true);
  const [muted, setMuted] = useState<boolean>(false);

  // Chess state
  const [chess, setChess] = useState<ChessState>(() => createInitialChessState());
  const [chessSelected, setChessSelected] = useState<{ row: number; col: number } | null>(null);

  // Checkers state
  const [checkers, setCheckers] = useState<CheckersState>(() => createInitialCheckersState());
  const [checkersSelected, setCheckersSelected] = useState<{ row: number; col: number } | null>(null);

  // Connect4 & TTT
  const [connect4, setConnect4] = useState<Connect4State>(() => createInitialConnect4State());
  const [ttt, setTtt] = useState<TicTacToeState>(() => createInitialTicTacToeState());

  // Persistent game stats & Video/GIF reaction feed
  const [records, setRecords] = useState<GamesStateResponse['records']>({
    chess: { wins: 6, losses: 2, draws: 1 },
    checkers: { wins: 9, losses: 3, draws: 0 },
    connect4: { wins: 12, losses: 4, draws: 2 },
    tictactoe: { wins: 14, losses: 1, draws: 5 },
  });
  const [mediaFeed, setMediaFeed] = useState<GameMediaReaction[]>([]);
  const [featuredClip, setFeaturedClip] = useState<GameMediaReaction>({
    id: 'gm-default',
    title: 'Шах и мат · Ночной салют',
    kind: 'preset',
    preset_id: 'checkmate-spark',
    author_name: 'Vivian Arena',
    game_kind: 'chess',
    created_at: new Date().toISOString(),
  });
  const [clipTitle, setClipTitle] = useState<string>('');
  const [clipUrl, setClipUrl] = useState<string>('');
  const [clipBusy, setClipBusy] = useState<boolean>(false);
  const [clipError, setClipError] = useState<string | null>(null);

  const reportedResultRef = useRef<string>('');
  const mutedRef = useRef<boolean>(muted);
  useEffect(() => {
    mutedRef.current = muted;
  }, [muted]);

  useEffect(() => {
    apiRequest<GamesStateResponse>('/api/games/state')
      .then((res) => {
        setRecords(res.records);
        setMediaFeed(res.media_feed);
        if (res.media_feed[0]) setFeaturedClip(res.media_feed[0]);
      })
      .catch(() => {});
  }, []);

  const recordOutcome = useCallback(
    (game: GameKind, outcome: 'win' | 'loss' | 'draw', gameKey: string) => {
      if (reportedResultRef.current === gameKey) return;
      reportedResultRef.current = gameKey;
      setRecords((prev) => ({
        ...prev,
        [game]: {
          wins: prev[game].wins + (outcome === 'win' ? 1 : 0),
          losses: prev[game].losses + (outcome === 'loss' ? 1 : 0),
          draws: prev[game].draws + (outcome === 'draw' ? 1 : 0),
        },
      }));
      if (authenticated && csrf) {
        apiRequest<GamesStateResponse>('/api/games/result', {
          method: 'POST',
          headers: {
            'Content-Type': 'application/json',
            'X-CSRF-Token': csrf,
          },
          body: JSON.stringify({ game, outcome }),
        })
          .then((res) => setRecords(res.records))
          .catch(() => {});
      }
    },
    [authenticated, csrf],
  );

  // Trigger outcome sounds & server score sync
  useEffect(() => {
    if (chess.status === 'checkmate') {
      playGameAudio('win', mutedRef.current);
      recordOutcome('chess', chess.winner === 'w' ? 'win' : 'loss', `chess:${chess.moveHistory.length}`);
      setFeaturedClip({
        id: 'auto-win-chess',
        title: 'Шах и мат · Ночной салют',
        kind: 'preset',
        preset_id: 'checkmate-spark',
        author_name: 'Vivian Arena',
        game_kind: 'chess',
        created_at: new Date().toISOString(),
      });
    } else if (chess.status === 'stalemate') {
      recordOutcome('chess', 'draw', `chess:${chess.moveHistory.length}`);
    }
  }, [chess.moveHistory.length, chess.status, chess.winner, recordOutcome]);

  useEffect(() => {
    if (checkers.status === 'finished') {
      playGameAudio('win', mutedRef.current);
      recordOutcome(
        'checkers',
        checkers.winner === 'w' ? 'win' : 'loss',
        `checkers:${checkers.moveHistory.length}`,
      );
      setFeaturedClip({
        id: 'auto-win-checkers',
        title: 'Дамка в атаке · Synth Loop',
        kind: 'preset',
        preset_id: 'neon-crown',
        author_name: 'Vivian Arena',
        game_kind: 'checkers',
        created_at: new Date().toISOString(),
      });
    }
  }, [checkers.moveHistory.length, checkers.status, checkers.winner, recordOutcome]);

  useEffect(() => {
    if (connect4.status === 'won') {
      playGameAudio('win', mutedRef.current);
      recordOutcome('connect4', connect4.winner === 1 ? 'win' : 'loss', `c4:${connect4.lastMove?.join(',')}`);
    } else if (connect4.status === 'draw') {
      recordOutcome('connect4', 'draw', 'c4:draw');
    }
  }, [connect4.lastMove, connect4.status, connect4.winner, recordOutcome]);

  useEffect(() => {
    if (ttt.status === 'won') {
      playGameAudio('win', mutedRef.current);
      recordOutcome('tictactoe', ttt.winner === 'X' ? 'win' : 'loss', `ttt:${ttt.cells.join('')}`);
    } else if (ttt.status === 'draw') {
      recordOutcome('tictactoe', 'draw', `ttt:${ttt.cells.join('')}`);
    }
  }, [recordOutcome, ttt.cells, ttt.status, ttt.winner]);

  // Bot turns with smooth thinking delay
  useEffect(() => {
    if (activeGame !== 'chess' || !vsBot || chess.status !== 'playing' || chess.turn !== 'b') {
      return undefined;
    }
    const timer = window.setTimeout(() => {
      const botMove = chooseBestChessMove(chess);
      if (botMove) {
        const next = applyChessMove(chess, botMove);
        playGameAudio(next.inCheck ? 'check' : botMove.captured ? 'capture' : 'move', muted);
        setChess(next);
      }
    }, 520);
    return () => window.clearTimeout(timer);
  }, [activeGame, chess, muted, vsBot]);

  useEffect(() => {
    if (activeGame !== 'checkers' || !vsBot || checkers.status !== 'playing' || checkers.turn !== 'b') {
      return undefined;
    }
    const timer = window.setTimeout(() => {
      const botMove = chooseBestCheckersMove(checkers);
      if (botMove) {
        const next = applyCheckersMove(checkers, botMove);
        playGameAudio(botMove.captures.length > 0 ? 'capture' : 'move', muted);
        setCheckers(next);
      }
    }, 520);
    return () => window.clearTimeout(timer);
  }, [activeGame, checkers, muted, vsBot]);

  useEffect(() => {
    if (activeGame !== 'connect4' || !vsBot || connect4.status !== 'playing' || connect4.turn !== 2) {
      return undefined;
    }
    const timer = window.setTimeout(() => {
      const col = chooseBestConnect4Column(connect4);
      if (col !== null) {
        playGameAudio('move', muted);
        setConnect4(dropConnect4Disc(connect4, col));
      }
    }, 450);
    return () => window.clearTimeout(timer);
  }, [activeGame, connect4, muted, vsBot]);

  useEffect(() => {
    if (activeGame !== 'tictactoe' || !vsBot || ttt.status !== 'playing' || ttt.turn !== 'O') {
      return undefined;
    }
    const timer = window.setTimeout(() => {
      const idx = chooseBestTicTacToeCell(ttt);
      if (idx !== null) {
        playGameAudio('move', muted);
        setTtt(playTicTacToeMove(ttt, idx));
      }
    }, 420);
    return () => window.clearTimeout(timer);
  }, [activeGame, muted, ttt, vsBot]);

  const legalChessMoves = useMemo(() => getLegalChessMoves(chess), [chess]);
  const selectedChessTargets = useMemo(() => {
    if (!chessSelected) return new Map<string, ChessMove>();
    const map = new Map<string, ChessMove>();
    for (const m of legalChessMoves) {
      if (m.fromRow === chessSelected.row && m.fromCol === chessSelected.col) {
        map.set(`${m.toRow}:${m.toCol}`, m);
      }
    }
    return map;
  }, [chessSelected, legalChessMoves]);

  const legalCheckersMoves = useMemo(() => getLegalCheckersMoves(checkers), [checkers]);
  const selectedCheckersTargets = useMemo(() => {
    const activeOrigin = checkers.lockedPiece ?? checkersSelected;
    const map = new Map<string, CheckersMove>();
    if (!activeOrigin) return map;
    for (const m of legalCheckersMoves) {
      if (m.fromRow === activeOrigin.row && m.fromCol === activeOrigin.col) {
        map.set(`${m.toRow}:${m.toCol}`, m);
      }
    }
    return map;
  }, [checkers.lockedPiece, checkersSelected, legalCheckersMoves]);

  const handleChessSquareClick = (row: number, col: number) => {
    if (chess.status !== 'playing') return;
    if (vsBot && chess.turn === 'b') return;

    const targetMove = selectedChessTargets.get(`${row}:${col}`);
    if (targetMove) {
      const next = applyChessMove(chess, targetMove);
      playGameAudio(next.inCheck ? 'check' : targetMove.captured ? 'capture' : 'move', muted);
      setChess(next);
      setChessSelected(null);
      return;
    }

    const piece = chess.board[row][col];
    if (piece && piece.color === chess.turn) {
      setChessSelected({ row, col });
    } else {
      setChessSelected(null);
    }
  };

  const handleCheckersSquareClick = (row: number, col: number) => {
    if (checkers.status !== 'playing') return;
    if (vsBot && checkers.turn === 'b') return;

    const targetMove = selectedCheckersTargets.get(`${row}:${col}`);
    if (targetMove) {
      const next = applyCheckersMove(checkers, targetMove);
      playGameAudio(targetMove.captures.length > 0 ? 'capture' : 'move', muted);
      setCheckers(next);
      setCheckersSelected(next.lockedPiece);
      return;
    }

    if (checkers.lockedPiece) return;
    const piece = checkers.board[row][col];
    if (piece && piece.color === checkers.turn) {
      const hasMove = legalCheckersMoves.some((m) => m.fromRow === row && m.fromCol === col);
      if (hasMove) setCheckersSelected({ row, col });
    } else {
      setCheckersSelected(null);
    }
  };

  const handleResetGame = () => {
    reportedResultRef.current = '';
    if (activeGame === 'chess') {
      setChess(createInitialChessState());
      setChessSelected(null);
    } else if (activeGame === 'checkers') {
      setCheckers(createInitialCheckersState());
      setCheckersSelected(null);
    } else if (activeGame === 'connect4') {
      setConnect4(createInitialConnect4State());
    } else {
      setTtt(createInitialTicTacToeState());
    }
  };

  const postReaction = async (payload: { title: string; preset_id?: string; url?: string }) => {
    playGameAudio('reaction', muted);
    setClipError(null);
    const prevFeatured = featuredClip;
    const localClip: GameMediaReaction = {
      id: `local-${Date.now()}`,
      title: payload.title,
      kind: payload.preset_id ? 'preset' : isVideoSource(payload.url) ? 'video' : 'gif',
      preset_id: payload.preset_id ?? null,
      url: payload.url ?? null,
      author_name: 'You',
      game_kind: activeGame,
      created_at: new Date().toISOString(),
    };
    setFeaturedClip(localClip);
    setMediaFeed((prev) => [localClip, ...prev].slice(0, 16));

    if (authenticated && csrf) {
      setClipBusy(true);
      try {
        const res = await apiRequest<GamesStateResponse>('/api/games/media', {
          method: 'POST',
          headers: {
            'Content-Type': 'application/json',
            'X-CSRF-Token': csrf,
          },
          body: JSON.stringify({
            game_kind: activeGame,
            ...payload,
          }),
        });
        setMediaFeed(res.media_feed);
        if (res.media_feed[0]) setFeaturedClip(res.media_feed[0]);
      } catch (err) {
        setFeaturedClip(prevFeatured);
        setMediaFeed((prev) => prev.filter((item) => item.id !== localClip.id));
        setClipError(err instanceof Error ? err.message : 'Unable to save media clip.');
      } finally {
        setClipBusy(false);
      }
    }
  };

  const handleMediaFileUpload = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    setClipError(null);
    const allowed = ['image/gif', 'image/webp', 'image/png', 'image/jpeg', 'video/mp4', 'video/webm'];
    if (!allowed.includes(file.type)) {
      setClipError('Supported media: GIF, MP4, WebM, WEBP, PNG, JPG.');
      return;
    }
    if (file.size > 2_000_000) {
      setClipError('File size must be under 2 MB.');
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') {
        const safe = sanitizeMediaUrl(reader.result);
        if (safe) {
          const title = clipTitle.trim() || file.name.replace(/\.[^/.]+$/, '').slice(0, 40) || 'Clip';
          setClipTitle('');
          void postReaction({ title, url: safe.url });
        }
      }
    };
    reader.readAsDataURL(file);
  };

  const handleAddMediaUrl = (e: React.FormEvent) => {
    e.preventDefault();
    const safe = sanitizeMediaUrl(clipUrl);
    if (!safe) {
      setClipError('Use a Tenor, Giphy, or Discord CDN GIF/MP4 link.');
      return;
    }
    const title = clipTitle.trim() || 'Match Reaction';
    setClipUrl('');
    setClipTitle('');
    void postReaction({ title, url: safe.url });
  };

  const currentStats = records[activeGame];

  return (
    <main className="mx-auto max-w-[1200px] px-5 pb-24 pt-10 sm:px-7 sm:pt-14">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <div className="font-mono-tabular text-[11px] uppercase tracking-[0.11em] text-[var(--muted)]">
            Vivian / /game Arena &amp; Media Theater
          </div>
          <h1 className="font-display mt-3 text-balance text-[clamp(2rem,4.5vw,3.4rem)] font-medium leading-[1.05] tracking-tight text-[var(--ink)]">
            Chess, Checkers &amp; <em className="not-italic text-[var(--accent)]">live GIFs / videos.</em>
          </h1>
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          <button
            type="button"
            onClick={() => {
              setVsBot((v) => !v);
              handleResetGame();
            }}
            className="inline-flex min-h-10 cursor-pointer items-center gap-2 rounded-xl border border-[var(--line-strong)] bg-[#211c23] px-3.5 py-2 text-xs font-medium text-[var(--ink)] hover:border-[var(--accent)]"
          >
            {vsBot ? (
              <>
                <Bot className="h-4 w-4 text-[var(--accent)]" aria-hidden="true" />
                <span>Opponent: Vivian AI</span>
              </>
            ) : (
              <>
                <Users className="h-4 w-4 text-[var(--accent)]" aria-hidden="true" />
                <span>Mode: 2 Players Local</span>
              </>
            )}
          </button>

          <button
            type="button"
            onClick={() => setMuted((m) => !m)}
            aria-label={muted ? 'Unmute game sounds' : 'Mute game sounds'}
            className="inline-flex min-h-10 cursor-pointer items-center gap-2 rounded-xl border border-[var(--line)] bg-[var(--surface)] px-3 py-2 text-xs text-[var(--ink-secondary)] hover:border-[var(--line-strong)]"
          >
            {muted ? <VolumeX className="h-4 w-4" /> : <Volume2 className="h-4 w-4 text-[var(--accent)]" />}
            <span>{muted ? 'Muted' : 'SFX On'}</span>
          </button>

          <button
            type="button"
            onClick={handleResetGame}
            className="inline-flex min-h-10 cursor-pointer items-center gap-2 rounded-xl bg-[var(--accent)] px-4 py-2 text-xs font-semibold text-[var(--accent-ink)] hover:bg-[var(--accent-hover)]"
          >
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            <span>Play Again</span>
          </button>
        </div>
      </div>

      {/* Game selector strip */}
      <div className="mt-7 grid grid-cols-2 gap-3 sm:grid-cols-4">
        {GAME_TABS.map((tab) => {
          const active = activeGame === tab.id;
          return (
            <button
              key={tab.id}
              type="button"
              onClick={() => setActiveGame(tab.id)}
              className={`min-h-14 cursor-pointer rounded-xl border px-4 py-3 text-left transition-colors ${
                active
                  ? 'border-[var(--accent)] bg-[#251f29] text-[var(--ink)]'
                  : 'border-[var(--line)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:border-[var(--line-strong)]'
              }`}
            >
              <div className="font-medium text-sm">{tab.title}</div>
              <div className="mt-0.5 text-xs text-[var(--muted)]">{tab.subtitle}</div>
            </button>
          );
        })}
      </div>

      <div className="mt-7 grid gap-7 lg:grid-cols-[minmax(0,1fr)_380px]">
        {/* Interactive Board Column */}
        <section className="rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-5 sm:p-7">
          {/* Top match bar (no overlay covering the board!) */}
          <div className="mb-5 flex flex-wrap items-center justify-between gap-3 border-b border-[var(--line)] pb-4">
            <div>
              {activeGame === 'chess' && (
                <div className="text-sm font-medium text-[var(--ink)]">
                  {chess.status === 'checkmate'
                    ? `Checkmate — ${chess.winner === 'w' ? 'White' : 'Black'} wins!`
                    : chess.status === 'stalemate'
                      ? 'Stalemate — Draw'
                      : `${chess.turn === 'w' ? 'White (You)' : vsBot ? 'Vivian AI (Black)' : 'Black'} to move${chess.inCheck ? ' · Check!' : ''}`}
                </div>
              )}
              {activeGame === 'checkers' && (
                <div className="text-sm font-medium text-[var(--ink)]">
                  {checkers.status === 'finished'
                    ? `Match Over — ${checkers.winner === 'w' ? 'Light' : 'Dark'} wins!`
                    : `${checkers.turn === 'w' ? 'Light (You)' : vsBot ? 'Vivian AI (Dark)' : 'Dark'} to move${checkers.lockedPiece ? ' · Continue jump chain!' : ''}`}
                </div>
              )}
              {activeGame === 'connect4' && (
                <div className="text-sm font-medium text-[var(--ink)]">
                  {connect4.status === 'won'
                    ? `4 in a row — Player ${connect4.winner} wins!`
                    : connect4.status === 'draw'
                      ? 'Board full — Draw'
                      : `${connect4.turn === 1 ? 'Lavender Disc (You)' : vsBot ? 'Vivian AI (Gold)' : 'Gold Disc'} turn`}
                </div>
              )}
              {activeGame === 'tictactoe' && (
                <div className="text-sm font-medium text-[var(--ink)]">
                  {ttt.status === 'won'
                    ? `${ttt.winner} takes the round!`
                    : ttt.status === 'draw'
                      ? 'Draw round'
                      : `Turn: ${ttt.turn}`}
                </div>
              )}
            </div>

            <div className="font-mono-tabular flex items-center gap-3 text-xs text-[var(--muted)]">
              <Trophy className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
              <span>
                {currentStats.wins}W · {currentStats.losses}L · {currentStats.draws}D
              </span>
            </div>
          </div>

          {/* Board Container */}
          {activeGame === 'chess' && (
            <div className="mx-auto max-w-[540px]">
              <div className="grid aspect-square grid-cols-8 overflow-hidden rounded-xl border border-[var(--line-strong)] shadow-xl">
                {chess.board.map((rowArr, r) =>
                  rowArr.map((piece, c) => {
                    const isDark = (r + c) % 2 === 1;
                    const isSelected = chessSelected?.row === r && chessSelected?.col === c;
                    const targetMove = selectedChessTargets.get(`${r}:${c}`);
                    const isLast =
                      (chess.lastMove?.fromRow === r && chess.lastMove?.fromCol === c) ||
                      (chess.lastMove?.toRow === r && chess.lastMove?.toCol === c);

                    let bgClass = isDark ? 'bg-[#362c3d]' : 'bg-[#6e5f76]';
                    if (isLast) bgClass = isDark ? 'bg-[#4f3d5c]' : 'bg-[#8d769b]';
                    if (isSelected) bgClass = 'bg-[#a68dc0]';

                    return (
                      <button
                        key={`${r}-${c}`}
                        type="button"
                        onClick={() => handleChessSquareClick(r, c)}
                        aria-label={`Chess square ${String.fromCharCode(97 + c)}${8 - r}`}
                        className={`relative flex min-h-10 cursor-pointer items-center justify-center transition-colors ${bgClass}`}
                      >
                        {piece && renderChessPieceSvg(piece)}
                        {targetMove && !piece && (
                          <span className="h-3.5 w-3.5 rounded-full bg-white/60 shadow" />
                        )}
                        {targetMove && piece && (
                          <span className="pointer-events-none absolute inset-1 rounded-full border-2 border-[#f4d3a1]" />
                        )}
                      </button>
                    );
                  }),
                )}
              </div>

              {chess.moveHistory.length > 0 && (
                <div className="mt-4 flex flex-wrap gap-x-3 gap-y-1 text-xs text-[var(--muted)] font-mono-tabular">
                  <span>Moves:</span>
                  {chess.moveHistory.slice(-12).map((note, idx) => (
                    <span key={`${note}-${idx}`} className="text-[var(--ink-secondary)]">
                      {note}
                    </span>
                  ))}
                </div>
              )}
            </div>
          )}

          {activeGame === 'checkers' && (
            <div className="mx-auto max-w-[540px]">
              <div className="grid aspect-square grid-cols-8 overflow-hidden rounded-xl border border-[var(--line-strong)] shadow-xl">
                {checkers.board.map((rowArr, r) =>
                  rowArr.map((piece, c) => {
                    const isDark = (r + c) % 2 === 1;
                    const activeOrigin = checkers.lockedPiece ?? checkersSelected;
                    const isSelected = activeOrigin?.row === r && activeOrigin?.col === c;
                    const targetMove = selectedCheckersTargets.get(`${r}:${c}`);

                    let bgClass = isDark ? 'bg-[#2a242c]' : 'bg-[#736459]';
                    if (isSelected) bgClass = 'bg-[#5c486b]';

                    return (
                      <button
                        key={`${r}-${c}`}
                        type="button"
                        onClick={() => handleCheckersSquareClick(r, c)}
                        aria-label={`Checkers square ${r}-${c}`}
                        className={`relative flex min-h-10 cursor-pointer items-center justify-center ${bgClass}`}
                      >
                        {piece && (
                          <span
                            className={`flex h-[74%] w-[74%] items-center justify-center rounded-full border-2 shadow-md ${
                              piece.color === 'w'
                                ? 'border-[#d4c8be] bg-[#f4eee8] text-[#2a222d]'
                                : 'border-[#8f79a6] bg-[#211a26] text-[#eadcf8]'
                            }`}
                          >
                            {piece.king && <span className="text-xs font-bold">♛</span>}
                          </span>
                        )}
                        {targetMove && (
                          <span className="h-4 w-4 rounded-full bg-[var(--accent)] ring-4 ring-white/25" />
                        )}
                      </button>
                    );
                  }),
                )}
              </div>
              <p className="mt-3 text-xs text-[var(--muted)]">
                Правила: обязательное взятие, серии прыжков и превращение в дамку (♛).
              </p>
            </div>
          )}

          {activeGame === 'connect4' && (
            <div className="mx-auto max-w-[520px]">
              <div className="grid grid-cols-7 gap-2 rounded-2xl border border-[var(--line-strong)] bg-[#211c26] p-3.5 shadow-xl">
                {connect4.grid.map((rowArr, r) =>
                  rowArr.map((cell, c) => {
                    const isWinCell = connect4.winningCells.some(([wr, wc]) => wr === r && wc === c);
                    return (
                      <button
                        key={`${r}-${c}`}
                        type="button"
                        onClick={() => {
                          if (connect4.status !== 'playing' || (vsBot && connect4.turn === 2)) return;
                          const next = dropConnect4Disc(connect4, c);
                          if (next !== connect4) {
                            playGameAudio('move', muted);
                            setConnect4(next);
                          }
                        }}
                        aria-label={`Drop disc in column ${c + 1}`}
                        className={`aspect-square min-h-11 cursor-pointer rounded-full border transition-transform hover:scale-95 ${
                          cell === 1
                            ? 'border-[#e4d5f5] bg-[#bfb0d0]'
                            : cell === 2
                              ? 'border-[#f7dca6] bg-[#d4a65a]'
                              : 'border-white/10 bg-[#121014]'
                        } ${isWinCell ? 'ring-3 ring-white' : ''}`}
                      />
                    );
                  }),
                )}
              </div>
            </div>
          )}

          {activeGame === 'tictactoe' && (
            <div className="mx-auto grid max-w-[340px] grid-cols-3 gap-3">
              {ttt.cells.map((cell, idx) => {
                const isWin = ttt.line.includes(idx);
                return (
                  <button
                    key={idx}
                    type="button"
                    onClick={() => {
                      if (ttt.status !== 'playing' || (vsBot && ttt.turn === 'O')) return;
                      const next = playTicTacToeMove(ttt, idx);
                      if (next !== ttt) {
                        playGameAudio('move', muted);
                        setTtt(next);
                      }
                    }}
                    className={`font-display flex aspect-square min-h-24 cursor-pointer items-center justify-center rounded-2xl border text-4xl font-semibold transition-colors ${
                      isWin
                        ? 'border-[var(--accent)] bg-[#2a2132] text-[var(--accent)]'
                        : 'border-[var(--line-strong)] bg-[#141210] text-[var(--ink)] hover:border-[var(--accent)]'
                    }`}
                  >
                    {cell}
                  </button>
                );
              })}
            </div>
          )}
        </section>

        {/* Right Column: Video & GIF Theater + Reaction Deck */}
        <aside className="space-y-5">
          <div className="rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-[var(--accent)]">
                <Film className="h-4 w-4" aria-hidden="true" />
                <span>Videos &amp; GIF Theater</span>
              </div>
              <span className="text-xs text-[var(--muted)]">{featuredClip.author_name}</span>
            </div>

            <div className="mt-3.5">
              {featuredClip.kind === 'preset' ? (
                <AnimatedPresetCanvas presetId={featuredClip.preset_id ?? 'checkmate-spark'} />
              ) : featuredClip.kind === 'video' && featuredClip.url ? (
                <video
                  src={featuredClip.url}
                  autoPlay
                  loop
                  muted
                  playsInline
                  controls
                  className="h-44 w-full rounded-xl border border-[var(--line-strong)] bg-black object-cover"
                />
              ) : featuredClip.url ? (
                <img
                  src={featuredClip.url}
                  alt={featuredClip.title}
                  className="h-44 w-full rounded-xl border border-[var(--line-strong)] bg-black object-cover"
                />
              ) : null}
              <p className="mt-2.5 text-sm font-medium text-[var(--ink)]">{featuredClip.title}</p>
            </div>

            <div className="mt-4">
              <div className="text-xs uppercase tracking-wider text-[var(--muted)]">
                Quick animated loops
              </div>
              <div className="mt-2 grid grid-cols-2 gap-2">
                {BUILTIN_VIDEO_GIF_PRESETS.map((preset) => (
                  <button
                    key={preset.id}
                    type="button"
                    disabled={clipBusy}
                    onClick={() => void postReaction({ title: preset.label, preset_id: preset.id })}
                    className="min-h-10 cursor-pointer rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-2.5 py-1.5 text-left text-xs text-[var(--ink-secondary)] hover:border-[var(--accent)] hover:text-[var(--ink)]"
                  >
                    {preset.caption}
                  </button>
                ))}
              </div>
            </div>

            <form onSubmit={handleAddMediaUrl} className="mt-4 space-y-2.5 border-t border-[var(--line)] pt-4">
              <div className="text-xs uppercase tracking-wider text-[var(--muted)]">
                Attach GIF or MP4 / WebM
              </div>
              <input
                type="text"
                value={clipTitle}
                onChange={(e) => setClipTitle(e.target.value)}
                placeholder="Caption (e.g. Красивый мат)"
                aria-label="Clip caption"
                className="min-h-10 w-full rounded-lg border border-[var(--line-strong)] bg-[#141210] px-3 py-1.5 text-xs text-[var(--ink)]"
              />
              <div className="flex gap-2">
                <input
                  type="url"
                  value={clipUrl}
                  onChange={(e) => setClipUrl(e.target.value)}
                  placeholder="Tenor / Giphy / Discord GIF or MP4 URL"
                  aria-label="GIF or video URL"
                  className="min-h-10 flex-1 rounded-lg border border-[var(--line-strong)] bg-[#141210] px-3 py-1.5 text-xs text-[var(--ink)]"
                />
                <button
                  type="submit"
                  disabled={clipBusy || !clipUrl.trim()}
                  className="inline-flex min-h-10 shrink-0 cursor-pointer items-center justify-center rounded-lg bg-[var(--accent)] px-3 text-xs font-semibold text-[var(--accent-ink)] disabled:opacity-40"
                  aria-label="Send GIF or video reaction"
                >
                  <Send className="h-3.5 w-3.5" aria-hidden="true" />
                </button>
              </div>

              <label className="inline-flex min-h-10 w-full cursor-pointer items-center justify-center gap-2 rounded-lg border border-dashed border-[var(--line-strong)] bg-[#1c1720] px-3 py-2 text-xs font-medium text-[var(--ink-secondary)] hover:border-[var(--accent)]">
                <ImagePlus className="h-4 w-4 text-[var(--accent)]" aria-hidden="true" />
                <span>Upload GIF / MP4 / WebM clip</span>
                <input
                  type="file"
                  accept="image/gif,image/webp,image/png,image/jpeg,video/mp4,video/webm"
                  onChange={handleMediaFileUpload}
                  className="sr-only"
                />
              </label>

              {clipError && <p className="text-xs text-[#f0b4b4]">{clipError}</p>}
            </form>
          </div>

          {/* Match Media Feed */}
          {mediaFeed.length > 0 && (
            <div className="rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-5">
              <div className="text-xs uppercase tracking-wider text-[var(--muted)]">
                Recent match clips
              </div>
              <div className="mt-3 space-y-2">
                {mediaFeed.slice(0, 5).map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => setFeaturedClip(item)}
                    className={`flex min-h-11 w-full cursor-pointer items-center justify-between gap-2 rounded-lg border px-3 py-2 text-left text-xs transition-colors ${
                      featuredClip.id === item.id
                        ? 'border-[var(--accent)] bg-[#251f29] text-[var(--ink)]'
                        : 'border-[var(--line)] bg-[#141210] text-[var(--ink-secondary)] hover:border-[var(--line-strong)]'
                    }`}
                  >
                    <span className="truncate font-medium">{item.title}</span>
                    <span className="font-mono-tabular shrink-0 text-[11px] uppercase text-[var(--muted)]">
                      {item.kind} · {item.game_kind}
                    </span>
                  </button>
                ))}
              </div>
            </div>
          )}
        </aside>
      </div>
    </main>
  );
};
