import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  AlertCircle,
  Disc3,
  ListMusic,
  Pause,
  Play,
  Plus,
  Radio,
  Repeat,
  Shuffle,
  SkipForward,
  Square,
  Trash2,
  Volume2,
} from 'lucide-react';
import { apiRequest } from '../lib/api';
import { formatDuration } from '../lib/vivian';
import type { GuildSummary, LoopMode, MusicState } from '../types/vivian';

interface MusicViewProps {
  authenticated: boolean;
  csrf: string;
  onSignIn: () => void;
}

export const MusicView: React.FC<MusicViewProps> = ({ authenticated, csrf, onSignIn }) => {
  const [guilds, setGuilds] = useState<GuildSummary[]>([]);
  const [selectedGuildId, setSelectedGuildId] = useState<string>('');
  const [music, setMusic] = useState<MusicState | null>(null);
  const [trackInput, setTrackInput] = useState<string>('');
  const [loading, setLoading] = useState<boolean>(false);
  const [busy, setBusy] = useState<boolean>(false);
  const [error, setError] = useState<string | null>(null);
  const fetchSeqRef = useRef<number>(0);

  const fetchMusicState = useCallback(async (guildId: string) => {
    if (!guildId) return;
    const seq = ++fetchSeqRef.current;
    setLoading(true);
    setError(null);
    try {
      const data = await apiRequest<MusicState>(
        `/api/guilds/${encodeURIComponent(guildId)}/music`,
      );
      if (seq !== fetchSeqRef.current) return;
      setMusic(data);
    } catch (err) {
      if (seq !== fetchSeqRef.current) return;
      setError(err instanceof Error ? err.message : 'Unable to load music queue.');
      setMusic(null);
    } finally {
      if (seq === fetchSeqRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!authenticated) {
      setGuilds([]);
      setMusic(null);
      return;
    }
    let active = true;
    apiRequest<{ guilds: GuildSummary[] }>('/api/guilds')
      .then((res) => {
        if (!active) return;
        setGuilds(res.guilds);
        if (res.guilds.length > 0) {
          const initialId = res.guilds[0].id;
          setSelectedGuildId(initialId);
          void fetchMusicState(initialId);
        }
      })
      .catch((err) => {
        if (active) setError(err instanceof Error ? err.message : 'Unable to fetch servers.');
      });
    return () => {
      active = false;
    };
  }, [authenticated, fetchMusicState]);

  const sendMusicAction = async (payload: Record<string, unknown>): Promise<boolean> => {
    if (!selectedGuildId || !csrf) return false;
    setBusy(true);
    setError(null);
    try {
      const next = await apiRequest<MusicState>(
        `/api/guilds/${encodeURIComponent(selectedGuildId)}/music/action`,
        {
          method: 'POST',
          headers: {
            'Content-Type': 'application/json',
            'X-CSRF-Token': csrf,
          },
          body: JSON.stringify(payload),
        },
      );
      setMusic(next);
      return true;
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Playback command failed.');
      return false;
    } finally {
      setBusy(false);
    }
  };

  const handleEnqueue = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!trackInput.trim()) {
      setError('Enter a song name or a YouTube, Spotify, SoundCloud, or Yandex Music URL.');
      return;
    }
    const ok = await sendMusicAction({ action: 'enqueue', query: trackInput.trim() });
    if (ok) {
      setTrackInput('');
    }
  };

  const nextLoopMode = (mode: LoopMode): LoopMode => {
    if (mode === 'off') return 'track';
    if (mode === 'track') return 'queue';
    return 'off';
  };

  return (
    <main className="mx-auto max-w-[1180px] px-5 pb-24 pt-12 sm:px-7 sm:pt-16">
      <div className="font-mono-tabular text-[11px] uppercase tracking-[0.11em] text-[var(--muted)]">
        Vivian / Rust Songbird Audio
      </div>
      <h1 className="font-display mt-5 max-w-2xl text-balance text-[clamp(2.5rem,5.5vw,4.5rem)] font-medium leading-[1.03] tracking-tight text-[var(--ink)]">
        Lossless queues,
        <br />
        <em className="not-italic text-[var(--accent)]">zero stutter.</em>
      </h1>
      <p className="mt-5 max-w-2xl text-base leading-relaxed text-[var(--muted)]">
        Stream from YouTube, Spotify, VK Music, SoundCloud, and Yandex Music directly through Vivian&apos;s Rust audio engine with real-time queue control.
      </p>

      {!authenticated ? (
        <section className="mt-8 rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-8">
          <h2 className="font-display text-2xl font-medium text-[var(--ink)]">
            Sign in to control server music.
          </h2>
          <p className="mt-2 text-sm text-[var(--muted)]">
            Connect with Discord to manage active voice playback and upcoming tracks.
          </p>
          <button
            type="button"
            onClick={onSignIn}
            className="mt-5 min-h-11 cursor-pointer rounded-xl bg-[var(--accent)] px-5 py-2.5 text-sm font-semibold text-[var(--accent-ink)] hover:bg-[var(--accent-hover)]"
          >
            Continue with Discord
          </button>
        </section>
      ) : (
        <section className="mt-8 space-y-6" aria-label="Music player and queue">
          <div className="flex flex-wrap items-center gap-3">
            <label htmlFor="music-guild-select" className="text-sm font-medium text-[var(--ink-secondary)]">
              Server
            </label>
            <select
              id="music-guild-select"
              value={selectedGuildId}
              disabled={guilds.length === 0 || busy}
              onChange={(e) => {
                setSelectedGuildId(e.target.value);
                void fetchMusicState(e.target.value);
              }}
              className="min-h-11 min-w-[220px] flex-1 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3.5 py-2 text-sm text-[var(--ink)] sm:max-w-sm"
            >
              {guilds.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.name}
                </option>
              ))}
            </select>

            {music && (
              <span className="font-mono-tabular text-xs text-[var(--muted)] sm:ml-auto">
                Voice: {music.voice_channel_name ?? 'Idle'} · 24/7 {music.stay_247 ? 'On' : 'Off'}
              </span>
            )}
          </div>

          {error && (
            <div
              role="alert"
              className="flex items-center gap-3 rounded-xl border border-[#6b3434] bg-[#241616] px-4 py-3 text-sm text-[#f0b4b4]"
            >
              <AlertCircle className="h-4 w-4 shrink-0 text-[var(--danger)]" aria-hidden="true" />
              <span>{error}</span>
            </div>
          )}

          <form onSubmit={handleEnqueue} className="flex flex-col gap-3 sm:flex-row">
            <input
              type="text"
              value={trackInput}
              onChange={(e) => setTrackInput(e.target.value)}
              placeholder="Paste YouTube, Spotify, VK Music, Yandex Music, SoundCloud URL or search query…"
              aria-label="Track URL or search query"
              className="min-h-12 flex-1 rounded-xl border border-[var(--line-strong)] bg-[#211c23] px-4 py-2.5 text-sm text-[var(--ink)] placeholder:text-[var(--muted)]/70"
            />
            <button
              type="submit"
              disabled={busy || !selectedGuildId}
              className="inline-flex min-h-12 shrink-0 cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-xl bg-[var(--accent)] px-5 py-2.5 text-sm font-semibold text-[var(--accent-ink)] transition-colors hover:bg-[var(--accent-hover)] disabled:opacity-50"
            >
              <Plus className="h-4 w-4" aria-hidden="true" />
              <span>Add to queue</span>
            </button>
          </form>

          {loading || !music ? (
            <div className="h-56 animate-pulse rounded-2xl border border-[var(--line)] bg-[var(--surface)]" />
          ) : (
            <div className="grid grid-cols-1 gap-6 lg:grid-cols-12">
              <div className="rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-6 lg:col-span-5">
                <div className="flex items-center justify-between text-xs uppercase tracking-wider text-[var(--muted)]">
                  <span>Now playing</span>
                  <span className="font-mono-tabular text-[var(--accent)]">
                    {music.current ? (music.is_paused ? 'Paused' : 'Live') : 'Standby'}
                  </span>
                </div>

                {music.current ? (
                  <div className="mt-5">
                    <div className="flex items-start gap-4">
                      <div className="flex h-16 w-16 shrink-0 items-center justify-center rounded-xl border border-[var(--line-strong)] bg-[#251f29] text-[var(--accent)]">
                        <Disc3 className="h-8 w-8" aria-hidden="true" />
                      </div>
                      <div className="min-w-0 flex-1">
                        <h2 className="font-display truncate text-2xl font-medium text-[var(--ink)]">
                          {music.current.title}
                        </h2>
                        <p className="mt-1 truncate text-sm text-[var(--ink-secondary)]">
                          {music.current.artist}
                        </p>
                        <p className="font-mono-tabular mt-1.5 text-xs text-[var(--muted)]">
                          {music.current.source_platform} · {formatDuration(music.current.duration_seconds)} · Requested by {music.current.requested_by}
                        </p>
                      </div>
                    </div>
                  </div>
                ) : (
                  <div className="mt-6 rounded-xl border border-[var(--line)] bg-[#141210] p-6 text-center">
                    <p className="text-sm text-[var(--muted)]">
                      No track is currently playing. Add a URL or search query above.
                    </p>
                  </div>
                )}

                <div className="mt-6 flex flex-wrap items-center gap-2.5 border-t border-[var(--line)] pt-5">
                  <button
                    type="button"
                    disabled={!music.current || busy}
                    onClick={() => void sendMusicAction({ action: 'toggle_pause' })}
                    aria-label={music.is_paused ? 'Resume playback' : 'Pause playback'}
                    className="inline-flex min-h-10 cursor-pointer items-center gap-2 whitespace-nowrap rounded-lg bg-[var(--accent)] px-4 py-2 text-xs font-semibold text-[var(--accent-ink)] hover:bg-[var(--accent-hover)] disabled:opacity-40"
                  >
                    {music.is_paused ? (
                      <>
                        <Play className="h-3.5 w-3.5" aria-hidden="true" />
                        <span>Resume</span>
                      </>
                    ) : (
                      <>
                        <Pause className="h-3.5 w-3.5" aria-hidden="true" />
                        <span>Pause</span>
                      </>
                    )}
                  </button>

                  <button
                    type="button"
                    disabled={!music.current || busy}
                    onClick={() => void sendMusicAction({ action: 'skip' })}
                    className="inline-flex min-h-10 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3.5 py-2 text-xs text-[var(--ink)] hover:border-[var(--accent)] disabled:opacity-40"
                  >
                    <SkipForward className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
                    <span>Skip</span>
                  </button>

                  <button
                    type="button"
                    disabled={!music.current || busy}
                    onClick={() => void sendMusicAction({ action: 'stop' })}
                    className="inline-flex min-h-10 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3.5 py-2 text-xs text-[var(--ink)] hover:border-[var(--danger)] disabled:opacity-40"
                  >
                    <Square className="h-3.5 w-3.5 text-[var(--muted)]" aria-hidden="true" />
                    <span>Stop</span>
                  </button>

                  <button
                    type="button"
                    disabled={busy}
                    onClick={() =>
                      void sendMusicAction({
                        action: 'set_loop',
                        loop_mode: nextLoopMode(music.loop_mode),
                      })
                    }
                    className={`inline-flex min-h-10 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-lg border px-3.5 py-2 text-xs ${
                      music.loop_mode !== 'off'
                        ? 'border-[var(--accent)] bg-[#251f29] text-[var(--accent)]'
                        : 'border-[var(--line-strong)] bg-[#211c23] text-[var(--ink-secondary)]'
                    }`}
                  >
                    <Repeat className="h-3.5 w-3.5" aria-hidden="true" />
                    <span>Loop: {music.loop_mode}</span>
                  </button>

                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void sendMusicAction({ action: 'toggle_247' })}
                    className={`inline-flex min-h-10 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-lg border px-3.5 py-2 text-xs ${
                      music.stay_247
                        ? 'border-[var(--accent)] bg-[#251f29] text-[var(--accent)]'
                        : 'border-[var(--line-strong)] bg-[#211c23] text-[var(--ink-secondary)]'
                    }`}
                  >
                    <Radio className="h-3.5 w-3.5" aria-hidden="true" />
                    <span>24/7</span>
                  </button>
                </div>

                <div className="mt-5 flex items-center gap-3">
                  <Volume2 className="h-4 w-4 shrink-0 text-[var(--accent)]" aria-hidden="true" />
                  <input
                    type="range"
                    min={0}
                    max={200}
                    step={5}
                    value={music.volume}
                    aria-label="Playback volume"
                    onChange={(e) =>
                      void sendMusicAction({ action: 'set_volume', volume: Number(e.target.value) })
                    }
                    className="w-full accent-[var(--accent)]"
                  />
                  <span className="font-mono-tabular w-12 text-right text-xs text-[var(--ink-secondary)]">
                    {music.volume}%
                  </span>
                </div>
              </div>

              <div className="rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-6 lg:col-span-7">
                <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--line)] pb-4">
                  <div className="flex items-center gap-2">
                    <ListMusic className="h-4 w-4 text-[var(--accent)]" aria-hidden="true" />
                    <h2 className="font-display text-2xl font-medium text-[var(--ink)]">
                      Up next
                    </h2>
                    <span className="font-mono-tabular text-xs text-[var(--muted)]">
                      · {music.queue.length} {music.queue.length === 1 ? 'track' : 'tracks'}
                    </span>
                  </div>

                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      disabled={music.queue.length < 2 || busy}
                      onClick={() => void sendMusicAction({ action: 'shuffle' })}
                      className="inline-flex min-h-9 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-1.5 text-xs text-[var(--ink)] hover:border-[var(--accent)] disabled:opacity-40"
                    >
                      <Shuffle className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
                      <span>Shuffle</span>
                    </button>
                    <button
                      type="button"
                      disabled={music.queue.length === 0 || busy}
                      onClick={() => void sendMusicAction({ action: 'clear' })}
                      className="inline-flex min-h-9 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-1.5 text-xs text-[var(--ink)] hover:border-[var(--danger)] disabled:opacity-40"
                    >
                      <Trash2 className="h-3.5 w-3.5 text-[var(--muted)]" aria-hidden="true" />
                      <span>Clear</span>
                    </button>
                  </div>
                </div>

                {music.queue.length === 0 ? (
                  <div className="py-12 text-center text-sm text-[var(--muted)]">
                    Queue is empty. Add tracks above or run <code className="font-mono-tabular text-[var(--accent)]">/play</code> in Discord.
                  </div>
                ) : (
                  <ul className="divide-y divide-[var(--line)]">
                    {music.queue.map((track, idx) => (
                      <li
                        key={track.id}
                        className="flex items-center justify-between gap-4 py-3.5"
                      >
                        <div className="flex min-w-0 items-center gap-3.5">
                          <span className="font-mono-tabular w-6 shrink-0 text-xs text-[var(--muted)]">
                            {String(idx + 1).padStart(2, '0')}
                          </span>
                          <div className="min-w-0">
                            <p className="truncate text-sm font-medium text-[var(--ink)]">
                              {track.title}
                            </p>
                            <p className="font-mono-tabular truncate text-xs text-[var(--muted)]">
                              {track.artist} · {track.source_platform} · {formatDuration(track.duration_seconds)}
                            </p>
                          </div>
                        </div>

                        <button
                          type="button"
                          onClick={() =>
                            void sendMusicAction({ action: 'remove', track_id: track.id })
                          }
                          disabled={busy}
                          aria-label={`Remove ${track.title}`}
                          className="inline-flex h-9 w-9 shrink-0 cursor-pointer items-center justify-center rounded-lg border border-[var(--line)] bg-[#211c23] text-[var(--muted)] transition-colors hover:border-[var(--danger)] hover:text-[var(--danger)]"
                        >
                          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            </div>
          )}
        </section>
      )}
    </main>
  );
};
