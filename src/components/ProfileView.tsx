import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertCircle,
  ArrowUpRight,
  Check,
  Copy,
  Edit3,
  Heart,
  ImagePlus,
  Loader2,
  MessageSquare,
  Pause,
  Play,
  Search,
  Send,
  Sparkles,
  User,
} from 'lucide-react';
import { apiRequest } from '../lib/api';
import {
  type AdaptiveCardTheme,
  drawLiveAvatarFrame,
  extractThemeFromMediaElement,
  fallbackThemeForSeed,
  parseLiveAvatarPreset,
} from '../lib/avatarTheme';
import { AmbientTrackPreview } from '../lib/games/boardGames';
import {
  buildDiscordSensorUrl,
  computeXpProgress,
  extractSnowflakeInput,
  formatSafeCount,
  isValidSnowflake,
  isVideoSource,
  mergeUniqueBadges,
  sanitizeAvatarUrl,
} from '../lib/vivian';
import type { MemberStub, PublicProfileData, UserInfoDossier } from '../types/vivian';

interface DirectoryEntry {
  guild_id: string;
  guild_name: string;
  member_id: string;
  display_name: string;
  level: number;
  avatar_url: string | null;
}

interface ProfileViewProps {
  initialGuildId?: string;
  initialMemberId?: string;
  initialInfoQuery?: string;
  authenticated?: boolean;
  csrf?: string;
  currentUserId?: string;
}

const AVATAR_PRESETS: Array<{ id: string; label: string; src: string }> = [
  {
    id: 'elena',
    label: 'Elena Photo',
    src: '/src/assets/images/avatar_member_elena_1797099015516.jpg',
  },
  {
    id: 'marcus',
    label: 'Marcus Photo',
    src: '/src/assets/images/avatar_member_marcus_1797099017008.jpg',
  },
  {
    id: 'soren',
    label: 'Soren Photo',
    src: '/src/assets/images/avatar_member_soren_1797099016288.jpg',
  },
  {
    id: 'sunrise',
    label: 'Live · Sunrise Smoke',
    src: 'live:sunrise',
  },
  {
    id: 'cyber',
    label: 'Live · Cyber Neon',
    src: 'live:cyber',
  },
  {
    id: 'ocean',
    label: 'Live · Ocean Mist',
    src: 'live:ocean',
  },
  {
    id: 'amber',
    label: 'Live · Amber Vinyl',
    src: 'live:amber',
  },
];

function formatWallTimestamp(iso?: string): string | null {
  if (!iso) return null;
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  return new Intl.DateTimeFormat('en-US', {
    month: 'short',
    day: 'numeric',
    year: 'numeric',
  }).format(date);
}

function toDisplayHandle(member: { handle?: string | null; display_name: string }): string {
  const clean = (member.handle || member.display_name || 'member')
    .trim()
    .replace(/^@+/, '')
    .toLowerCase()
    .replace(/\s+/g, '.');
  return `@${clean}`;
}

export const ProfileView: React.FC<ProfileViewProps> = ({
  initialGuildId = '',
  initialMemberId = '',
  initialInfoQuery = '',
  authenticated = false,
  csrf = '',
  currentUserId = '',
}) => {
  const [guildInput, setGuildInput] = useState<string>(initialGuildId || '108492019482710016');
  const [memberInput, setMemberInput] = useState<string>(initialMemberId || '90128471928371001');
  const [profile, setProfile] = useState<PublicProfileData | null>(null);
  const [directory, setDirectory] = useState<DirectoryEntry[]>([]);
  const [loading, setLoading] = useState<boolean>(false);
  const [status, setStatus] = useState<{ tone: 'info' | 'loading' | 'error'; text: string }>({
    tone: 'info',
    text: 'Adaptive frosted cards sync 24/7 with your avatar palette.',
  });
  const [avatarFailed, setAvatarFailed] = useState<boolean>(false);
  const [wallDraft, setWallDraft] = useState<string>('');
  const [wallBusy, setWallBusy] = useState<boolean>(false);

  // /info @user dossier state
  const [infoInput, setInfoInput] = useState<string>(initialInfoQuery || '/info @youki');
  const [infoDossier, setInfoDossier] = useState<UserInfoDossier | null>(null);
  const [infoLoading, setInfoLoading] = useState<boolean>(false);
  const [infoError, setInfoError] = useState<string | null>(null);
  const [infoCopied, setInfoCopied] = useState<boolean>(false);

  // Card customization state (live preview works immediately; Save persists if signed in as owner)
  const [customizing, setCustomizing] = useState<boolean>(false);
  const [handleDraft, setHandleDraft] = useState<string>('');
  const [moodDraft, setMoodDraft] = useState<string>('');
  const [statusDraft, setStatusDraft] = useState<string>('');
  const [trackArtistDraft, setTrackArtistDraft] = useState<string>('');
  const [trackTitleDraft, setTrackTitleDraft] = useState<string>('');
  const [previewAvatarOverride, setPreviewAvatarOverride] = useState<string | null>(null);
  const [avatarUrlInput, setAvatarUrlInput] = useState<string>('');
  const [saveBusy, setSaveBusy] = useState<boolean>(false);

  // Live 24/7 avatar theme + ambient audio state
  const [driftTick, setDriftTick] = useState<number>(0);
  const [liveTheme, setLiveTheme] = useState<AdaptiveCardTheme>(() =>
    fallbackThemeForSeed('90128471928371001'),
  );
  const [trackPlaying, setTrackPlaying] = useState<boolean>(false);

  const pendingSeqRef = useRef(0);
  const avatarImgRef = useRef<HTMLImageElement | null>(null);
  const avatarVideoRef = useRef<HTMLVideoElement | null>(null);
  const avatarCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const audioRef = useRef<AmbientTrackPreview | null>(null);

  useEffect(() => {
    const synth = new AmbientTrackPreview();
    audioRef.current = synth;
    return () => {
      synth.stop();
    };
  }, []);

  const activeAvatarSrc = useMemo(() => {
    const raw = previewAvatarOverride ?? profile?.avatar_url ?? null;
    return sanitizeAvatarUrl(raw);
  }, [previewAvatarOverride, profile?.avatar_url]);

  const livePreset = useMemo(() => parseLiveAvatarPreset(activeAvatarSrc), [activeAvatarSrc]);
  const isVideoAvatar = useMemo(() => isVideoSource(activeAvatarSrc), [activeAvatarSrc]);

  const sampleCurrentAvatarTheme = useCallback(
    (phase: number) => {
      const targetEl: HTMLImageElement | HTMLVideoElement | HTMLCanvasElement | null = livePreset
        ? avatarCanvasRef.current
        : isVideoAvatar
          ? avatarVideoRef.current
          : avatarImgRef.current;

      if (targetEl) {
        const extracted = extractThemeFromMediaElement(targetEl, phase);
        if (extracted) {
          setLiveTheme(extracted);
          return;
        }
      }
      setLiveTheme(fallbackThemeForSeed(`${profile?.id ?? 'default'}:${activeAvatarSrc ?? ''}`, phase));
    },
    [activeAvatarSrc, isVideoAvatar, livePreset, profile?.id],
  );

  // Animate live canvas preset if selected
  useEffect(() => {
    if (!livePreset) return undefined;
    let rafId = 0;
    const render = (now: number) => {
      const canvas = avatarCanvasRef.current;
      if (canvas) {
        const ctx = canvas.getContext('2d');
        if (ctx) {
          drawLiveAvatarFrame(ctx, canvas.width, canvas.height, livePreset, now);
        }
      }
      rafId = window.requestAnimationFrame(render);
    };
    rafId = window.requestAnimationFrame(render);
    return () => window.cancelAnimationFrame(rafId);
  }, [livePreset]);

  // 24/7 continuous color sampler & subtle ambient breath loop (every 1.1s)
  useEffect(() => {
    const id = window.setInterval(() => {
      setDriftTick((t) => {
        const next = t + 0.35;
        sampleCurrentAvatarTheme(next);
        return next;
      });
    }, 1100);
    return () => window.clearInterval(id);
  }, [sampleCurrentAvatarTheme]);

  // Re-sample immediately when avatar changes (without duplicating the 1.1s interval)
  const driftTickRef = useRef<number>(driftTick);
  driftTickRef.current = driftTick;
  useEffect(() => {
    const timer = window.setTimeout(() => {
      sampleCurrentAvatarTheme(driftTickRef.current);
    }, 120);
    return () => window.clearTimeout(timer);
  }, [activeAvatarSrc, avatarFailed, sampleCurrentAvatarTheme]);

  const loadProfile = useCallback(async (rawGuild: string, rawMember: string) => {
    const reqSeq = ++pendingSeqRef.current;
    const guild = extractSnowflakeInput(rawGuild);
    const member = extractSnowflakeInput(rawMember);

    setGuildInput(guild);
    setMemberInput(member);
    setProfile(null);
    setAvatarFailed(false);
    setPreviewAvatarOverride(null);
    setAvatarUrlInput('');
    setCustomizing(false);
    setTrackPlaying(false);
    audioRef.current?.stop();

    if (!isValidSnowflake(guild) || !isValidSnowflake(member)) {
      setStatus({
        tone: 'error',
        text: 'Enter valid numeric Discord server and member IDs (1–20 digits).',
      });
      return;
    }

    setLoading(true);
    setStatus({ tone: 'loading', text: 'Loading public profile…' });

    try {
      const data = await apiRequest<PublicProfileData>(
        `/api/public/guilds/${encodeURIComponent(guild)}/members/${encodeURIComponent(member)}`,
        { credentials: 'omit' },
      );
      if (reqSeq !== pendingSeqRef.current) return;
      setProfile(data);
      setHandleDraft(data.handle ?? '');
      setMoodDraft(data.mood ?? '');
      setStatusDraft(data.status_text ?? '');
      setTrackArtistDraft(data.pinned_track?.artist ?? 'huzzy b');
      setTrackTitleDraft(data.pinned_track?.title ?? 'любовь / война');
      setLiveTheme(fallbackThemeForSeed(data.id));
      setStatus({ tone: 'info', text: '24/7 avatar-reactive palette active.' });
      document.title = `${toDisplayHandle(data)} · Vivian`;

      const url = new URL(window.location.href);
      url.searchParams.set('view', 'profiles');
      url.searchParams.set('guild', guild);
      url.searchParams.set('member', member);
      window.history.replaceState(null, '', url.toString());
    } catch (err) {
      if (reqSeq !== pendingSeqRef.current) return;
      setStatus({
        tone: 'error',
        text: err instanceof Error ? err.message : 'This profile is not public.',
      });
    } finally {
      if (reqSeq === pendingSeqRef.current) {
        setLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    let active = true;
    apiRequest<{ profiles: DirectoryEntry[] }>('/api/public/directory')
      .then((res) => {
        if (active) setDirectory(res.profiles);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    const targetGuild = initialGuildId || '108492019482710016';
    const targetMember = initialMemberId || '90128471928371001';
    void loadProfile(targetGuild, targetMember);
  }, [initialGuildId, initialMemberId, loadProfile]);

  const infoReqSeqRef = useRef<number>(0);

  const runInfoLookup = useCallback(async (rawQuery: string) => {
    const q = rawQuery.trim();
    if (!q) return;
    const reqSeq = ++infoReqSeqRef.current;
    setInfoInput(q);
    setInfoLoading(true);
    setInfoError(null);
    setInfoCopied(false);
    try {
      const data = await apiRequest<UserInfoDossier>(
        `/api/public/info?query=${encodeURIComponent(q)}`,
        { credentials: 'omit' },
      );
      if (reqSeq !== infoReqSeqRef.current) return;
      setInfoDossier(data);
    } catch (err) {
      if (reqSeq !== infoReqSeqRef.current) return;
      setInfoDossier(null);
      setInfoError(err instanceof Error ? err.message : 'Не удалось получить информацию.');
    } finally {
      if (reqSeq === infoReqSeqRef.current) setInfoLoading(false);
    }
  }, []);

  useEffect(() => {
    if (initialInfoQuery) {
      void runInfoLookup(initialInfoQuery);
    }
  }, [initialInfoQuery, runInfoLookup]);

  const formatDossierClipboardText = (d: UserInfoDossier): string => {
    const groupsText =
      d.public_groups.length > 0
        ? d.public_groups.map((g) => `· ${g.guild_name}`).join('\n')
        : 'Публичных групп не найдено';
    const safeSensorUrl = buildDiscordSensorUrl(d.id) ?? 'https://discord-sensor.com/';
    return [
      '🔍 Анализ собеседника',
      '',
      `👤  Имя:  ${d.name}`,
      `🆔  ID:  ${d.id}`,
      `💬  Био:  ${d.bio || 'Не указано'}`,
      `📅  Регистрация:  ${d.registered_label}`,
      `🌐  Discord Sensor:  ${safeSensorUrl}`,
      '',
      '📊  Доп. данные:',
      `  · Всего групп: ${d.groups_total}`,
      `  · Сообщений всего: ${d.total_messages}`,
      `  · Сообщений в группах: ${d.group_messages}`,
      `  · Смен имени/ника: ${d.name_changes}/${d.handle_changes}`,
      '',
      '💬 Чаты и группы цели:',
      '',
      groupsText,
    ].join('\n');
  };

  const handleCopyDossier = async () => {
    if (!infoDossier) return;
    try {
      await navigator.clipboard.writeText(formatDossierClipboardText(infoDossier));
      setInfoCopied(true);
      window.setTimeout(() => setInfoCopied(false), 1800);
    } catch {}
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    void loadProfile(guildInput, memberInput);
  };

  const handleToggleTrackPreview = () => {
    if (!profile) return;
    if (trackPlaying) {
      audioRef.current?.stop();
      setTrackPlaying(false);
    } else {
      const seed = `${trackArtistDraft}-${trackTitleDraft}-${profile.id}`;
      audioRef.current?.start(seed);
      setTrackPlaying(true);
    }
  };

  const handleAvatarFileUpload = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const allowed = ['image/png', 'image/jpeg', 'image/webp', 'image/gif', 'video/mp4', 'video/webm'];
    if (!allowed.includes(file.type)) {
      setStatus({
        tone: 'error',
        text: 'Supported avatar formats: PNG, JPG, WEBP, GIF, MP4, or WEBM.',
      });
      return;
    }
    if (file.size > 1_500_000) {
      setStatus({
        tone: 'error',
        text: 'Choose a file under 1.5 MB for adaptive avatar sync.',
      });
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') {
        const safe = sanitizeAvatarUrl(reader.result);
        if (safe) {
          setAvatarFailed(false);
          setPreviewAvatarOverride(safe);
          setStatus({
            tone: 'info',
            text: `Live preview updated (${file.type}) — background synced automatically.`,
          });
        }
      }
    };
    reader.readAsDataURL(file);
  };

  const handleApplyAvatarUrl = () => {
    const safe = sanitizeAvatarUrl(avatarUrlInput);
    if (!safe) {
      setStatus({
        tone: 'error',
        text: 'Use a live preset or a Discord / Tenor / Giphy HTTPS link.',
      });
      return;
    }
    setAvatarFailed(false);
    setPreviewAvatarOverride(safe);
    setStatus({ tone: 'info', text: 'Avatar source applied and ambient theme updated.' });
  };

  const handleSaveCard = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!profile || !authenticated || !csrf || saveBusy) return;
    setSaveBusy(true);
    try {
      const payload: Record<string, unknown> = {
        handle: handleDraft,
        mood: moodDraft,
        status_text: statusDraft,
        pinned_track: {
          artist: trackArtistDraft.trim() || 'huzzy b',
          title: trackTitleDraft.trim() || 'любовь / война',
        },
      };
      if (previewAvatarOverride) {
        payload.avatar_url = previewAvatarOverride;
      }
      const updated = await apiRequest<PublicProfileData>(
        `/api/public/guilds/${encodeURIComponent(profile.guild.id)}/members/${encodeURIComponent(profile.id)}/profile`,
        {
          method: 'POST',
          headers: {
            'Content-Type': 'application/json',
            'X-CSRF-Token': csrf,
          },
          body: JSON.stringify(payload),
        },
      );
      setProfile(updated);
      setPreviewAvatarOverride(null);
      setCustomizing(false);
      setStatus({ tone: 'info', text: 'Card saved and synced with your avatar palette.' });
    } catch (err) {
      setStatus({
        tone: 'error',
        text: err instanceof Error ? err.message : 'Unable to save card.',
      });
    } finally {
      setSaveBusy(false);
    }
  };

  const handleWallSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!profile || !authenticated || !csrf || wallBusy) return;
    const text = wallDraft.trim();
    if (!text) return;
    setWallBusy(true);
    try {
      const updated = await apiRequest<PublicProfileData>(
        `/api/public/guilds/${encodeURIComponent(profile.guild.id)}/members/${encodeURIComponent(profile.id)}/wall`,
        {
          method: 'POST',
          headers: {
            'Content-Type': 'application/json',
            'X-CSRF-Token': csrf,
          },
          body: JSON.stringify({ text }),
        },
      );
      setProfile(updated);
      setWallDraft('');
    } catch (err) {
      setStatus({
        tone: 'error',
        text: err instanceof Error ? err.message : 'Unable to post on wall.',
      });
    } finally {
      setWallBusy(false);
    }
  };

  const handleToggleLike = async (postId: string) => {
    if (!profile || !authenticated || !csrf) return;
    try {
      const updated = await apiRequest<PublicProfileData>(
        `/api/public/guilds/${encodeURIComponent(profile.guild.id)}/members/${encodeURIComponent(profile.id)}/wall/${encodeURIComponent(postId)}/like`,
        {
          method: 'POST',
          headers: { 'X-CSRF-Token': csrf },
        },
      );
      setProfile(updated);
    } catch {}
  };

  const renderMemberLink = (guildId: string, member: MemberStub | null | undefined) => {
    if (!member || !member.display_name) {
      return <span className="text-[var(--muted)]">Former member</span>;
    }
    return (
      <button
        type="button"
        onClick={() => void loadProfile(guildId, member.id)}
        className="cursor-pointer font-medium text-[var(--accent)] underline-offset-4 hover:underline"
      >
        {member.handle ? `@${member.handle.replace(/^@+/, '')}` : member.display_name}
      </button>
    );
  };

  const xp = profile
    ? computeXpProgress(profile.xp_into, profile.xp_required)
    : { current: 0, required: 1, percent: 0 };
  const badges = profile ? mergeUniqueBadges(profile.badges, profile.economy?.badges) : [];
  const isOwner = Boolean(authenticated && profile && currentUserId && profile.id === currentUserId);
  const shownHandle = profile
    ? handleDraft && customizing
      ? `@${handleDraft.replace(/^@+/, '')}`
      : toDisplayHandle(profile)
    : '@member';
  const shownMood = customizing ? moodDraft : profile?.mood ?? '';
  const shownBio = customizing ? statusDraft : profile?.status_text ?? '';
  const shownTrack = customizing
    ? `${trackArtistDraft || 'artist'} — ${trackTitleDraft || 'track'}`
    : profile?.pinned_track
      ? `${profile.pinned_track.artist} — ${profile.pinned_track.title}`
      : 'huzzy b — любовь / война';

  return (
    <main className="mx-auto max-w-[1180px] px-5 pb-24 pt-10 sm:px-7 sm:pt-14">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <div className="font-mono-tabular text-[11px] uppercase tracking-[0.11em] text-[var(--muted)]">
            Vivian / Adaptive Glass Card
          </div>
          <h1 className="font-display mt-3 text-balance text-[clamp(2rem,4.5vw,3.4rem)] font-medium leading-[1.05] tracking-tight text-[var(--ink)]">
            Cards shaped by <em className="not-italic text-[var(--accent)]">every frame.</em>
          </h1>
        </div>

        <form onSubmit={handleSubmit} noValidate className="flex flex-wrap items-end gap-2.5">
          <input
            type="text"
            inputMode="numeric"
            value={guildInput}
            onChange={(e) => setGuildInput(e.target.value)}
            placeholder="Server ID"
            aria-label="Server ID"
            className="font-mono-tabular min-h-10 w-44 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-1.5 text-xs text-[var(--ink)]"
          />
          <input
            type="text"
            inputMode="numeric"
            value={memberInput}
            onChange={(e) => setMemberInput(e.target.value)}
            placeholder="Member ID"
            aria-label="Member ID"
            className="font-mono-tabular min-h-10 w-44 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-1.5 text-xs text-[var(--ink)]"
          />
          <button
            type="submit"
            disabled={loading}
            className="inline-flex min-h-10 cursor-pointer items-center gap-2 rounded-lg bg-[var(--accent)] px-4 py-1.5 text-xs font-semibold text-[var(--accent-ink)] hover:bg-[var(--accent-hover)] disabled:opacity-50"
          >
            <span>Open</span>
            <ArrowUpRight className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </form>
      </div>

      {directory.length > 0 && (
        <div className="mt-5 flex flex-wrap items-center gap-2 text-xs text-[var(--muted)]">
          <span className="mr-1">Members:</span>
          {directory.map((entry) => {
            const isSelected =
              profile?.id === entry.member_id && profile?.guild.id === entry.guild_id;
            return (
              <button
                key={`${entry.guild_id}:${entry.member_id}`}
                type="button"
                onClick={() => void loadProfile(entry.guild_id, entry.member_id)}
                className={`min-h-10 cursor-pointer rounded-lg border px-3 py-1.5 text-left transition-colors ${
                  isSelected
                    ? 'border-[var(--accent)] bg-[#251f29] font-medium text-[var(--accent)]'
                    : 'border-[var(--line)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:border-[var(--line-strong)] hover:text-[var(--ink)]'
                }`}
              >
                {entry.display_name} · {entry.guild_name}
              </button>
            );
          })}
        </div>
      )}

      {status.tone === 'error' && (
        <div
          role="status"
          aria-live="polite"
          className="mt-5 flex items-center gap-3 rounded-xl border border-[#6b3434] bg-[#241616] px-4 py-3 text-sm text-[#f0b4b4]"
        >
          <AlertCircle className="h-4 w-4 shrink-0 text-[var(--danger)]" aria-hidden="true" />
          <span>{status.text}</span>
        </div>
      )}

      {loading && (
        <div className="mt-7 h-80 animate-pulse rounded-[32px] border border-[var(--line)] bg-[var(--surface)]" />
      )}

      {!loading && profile && (
        <>
          {/* Full ambient backdrop synced 24/7 to the avatar */}
          <section
            aria-label={`Adaptive card for ${profile.display_name}`}
            className="relative mt-7 overflow-hidden rounded-[34px] p-5 transition-all duration-1000 sm:p-10 md:p-12"
            style={{
              background: liveTheme.backdropGradient,
              boxShadow: '0 32px 80px rgba(0, 0, 0, 0.55)',
            }}
          >
            {/* Subtle ambient light orb moving slowly for 24/7 organic depth */}
            <div
              aria-hidden="true"
              className="pointer-events-none absolute -left-20 -top-24 h-72 w-72 rounded-full opacity-40 blur-3xl transition-all duration-1000"
              style={{
                background: `rgb(${liveTheme.highlightRgb.join(',')})`,
                transform: `translate(${Math.round(Math.sin(driftTick * 0.6) * 28)}px, ${Math.round(Math.cos(driftTick * 0.45) * 18)}px)`,
              }}
            />
            <div
              aria-hidden="true"
              className="pointer-events-none absolute -bottom-24 right-8 h-80 w-80 rounded-full opacity-35 blur-3xl transition-all duration-1000"
              style={{
                background: `rgb(${liveTheme.secondaryRgb.join(',')})`,
                transform: `translate(${Math.round(Math.cos(driftTick * 0.5) * -24)}px, ${Math.round(Math.sin(driftTick * 0.4) * 16)}px)`,
              }}
            />

            {/* Frosted translucent glass card matching reference */}
            <div
              className="relative mx-auto max-w-[880px] rounded-[28px] p-6 shadow-2xl backdrop-blur-2xl transition-all duration-1000 sm:p-9"
              style={{
                background: liveTheme.cardSurface,
                border: `1px solid ${liveTheme.cardBorder}`,
                boxShadow:
                  '0 24px 60px rgba(0, 0, 0, 0.38), inset 0 1px 0 rgba(255, 255, 255, 0.32)',
                color: liveTheme.textPrimary,
              }}
            >
              <div className="flex flex-col items-center gap-7 sm:flex-row sm:items-center sm:gap-10">
                {/* Left Column: Crisp Circular Avatar + Frosted Play Button & Pinned Track */}
                <div className="flex shrink-0 flex-col items-center sm:w-[240px]">
                  <div
                    className="relative h-44 w-44 overflow-hidden rounded-full shadow-2xl transition-all duration-700 sm:h-48 sm:w-48"
                    style={{
                      boxShadow: `0 0 0 3px ${liveTheme.ringColor}, 0 18px 40px rgba(0,0,0,0.42)`,
                    }}
                  >
                    {livePreset ? (
                      <canvas
                        ref={avatarCanvasRef}
                        width={240}
                        height={240}
                        aria-label={`${profile.display_name} live animated avatar`}
                        className="h-full w-full object-cover"
                      />
                    ) : isVideoAvatar && activeAvatarSrc && !avatarFailed ? (
                      <video
                        ref={avatarVideoRef}
                        src={activeAvatarSrc}
                        autoPlay
                        loop
                        muted
                        playsInline
                        crossOrigin="anonymous"
                        onLoadedData={() => sampleCurrentAvatarTheme(driftTick)}
                        onError={() => setAvatarFailed(true)}
                        className="h-full w-full object-cover"
                      />
                    ) : activeAvatarSrc && !avatarFailed ? (
                      <img
                        ref={avatarImgRef}
                        src={activeAvatarSrc}
                        alt={`${profile.display_name} avatar`}
                        crossOrigin="anonymous"
                        referrerPolicy="no-referrer"
                        onLoad={() => sampleCurrentAvatarTheme(driftTick)}
                        onError={() => setAvatarFailed(true)}
                        className="h-full w-full object-cover"
                      />
                    ) : (
                      <div className="flex h-full w-full items-center justify-center bg-black/35">
                        <User className="h-14 w-14 opacity-80" aria-hidden="true" />
                      </div>
                    )}
                  </div>

                  {/* Below-avatar frosted glass Play control + pinned track */}
                  <div className="mt-5 flex w-full max-w-[245px] items-center justify-center gap-3 sm:justify-start">
                    <button
                      type="button"
                      onClick={handleToggleTrackPreview}
                      aria-label={trackPlaying ? 'Pause track preview' : 'Play track preview'}
                      className="flex h-11 w-11 shrink-0 cursor-pointer items-center justify-center rounded-full border backdrop-blur-md transition-transform hover:scale-105"
                      style={{
                        background: liveTheme.playButtonBg,
                        borderColor: liveTheme.chipBorder,
                        color: liveTheme.textPrimary,
                      }}
                    >
                      {trackPlaying ? (
                        <Pause className="h-4 w-4 fill-current" aria-hidden="true" />
                      ) : (
                        <Play className="ml-0.5 h-4 w-4 fill-current" aria-hidden="true" />
                      )}
                    </button>
                    <div className="min-w-0 text-left">
                      <div
                        className="truncate text-sm italic leading-snug"
                        style={{ color: liveTheme.textMuted }}
                        title={shownTrack}
                      >
                        {shownTrack}
                      </div>
                    </div>
                  </div>
                </div>

                {/* Right Column: @handle, mood, ID chip, bio line, interactive @friends */}
                <div className="flex min-w-0 flex-1 flex-col items-center text-center sm:items-start sm:text-left">
                  <div className="flex w-full flex-wrap items-center justify-center gap-3 sm:justify-between">
                    <h2 className="break-all text-3xl font-bold tracking-tight sm:text-[2.65rem] sm:leading-[1.08]">
                      {shownHandle}
                    </h2>
                    <button
                      type="button"
                      onClick={() => setCustomizing((v) => !v)}
                      className="inline-flex min-h-9 cursor-pointer items-center gap-1.5 rounded-xl border px-3 py-1.5 text-xs font-medium backdrop-blur-md transition-colors hover:opacity-90"
                      style={{
                        background: liveTheme.chipBg,
                        borderColor: liveTheme.chipBorder,
                        color: liveTheme.textPrimary,
                      }}
                    >
                      <Edit3 className="h-3.5 w-3.5" aria-hidden="true" />
                      <span>{customizing ? 'Hide studio' : 'Avatar & Card'}</span>
                    </button>
                  </div>

                  {shownMood && (
                    <p
                      className="mt-1 text-lg font-normal sm:text-xl"
                      style={{ color: liveTheme.textMuted }}
                    >
                      {shownMood}
                    </p>
                  )}

                  <div
                    className="font-mono-tabular mt-3.5 inline-flex items-center rounded-xl border px-3.5 py-1.5 text-sm font-medium tracking-wide backdrop-blur-md"
                    style={{
                      background: liveTheme.chipBg,
                      borderColor: liveTheme.chipBorder,
                      color: liveTheme.textPrimary,
                    }}
                  >
                    ID: {profile.id}
                  </div>

                  {shownBio && (
                    <p className="mt-4 max-w-xl text-sm leading-relaxed sm:text-base">
                      {shownBio}
                    </p>
                  )}

                  {profile.friends && profile.friends.length > 0 && (
                    <div className="mt-5 flex flex-wrap justify-center gap-2.5 sm:justify-start">
                      {profile.friends.map((friend) => (
                        <button
                          key={friend.id}
                          type="button"
                          onClick={() => void loadProfile(profile.guild.id, friend.id)}
                          className="min-h-10 cursor-pointer rounded-2xl border px-4 py-1.5 text-sm font-medium backdrop-blur-md transition-transform hover:-translate-y-0.5"
                          style={{
                            background: liveTheme.chipBg,
                            borderColor: liveTheme.chipBorder,
                            color: liveTheme.textPrimary,
                          }}
                        >
                          {toDisplayHandle(friend)}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            </div>

            {/* Live Card & 24/7 Avatar Theme Switcher Drawer */}
            {customizing && (
              <form
                onSubmit={handleSaveCard}
                className="relative mx-auto mt-6 max-w-[880px] rounded-2xl border p-5 backdrop-blur-2xl"
                style={{
                  background: 'rgba(14, 12, 16, 0.72)',
                  borderColor: liveTheme.chipBorder,
                  color: '#eee9e2',
                }}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-xs font-semibold uppercase tracking-wider text-[var(--accent)]">
                    Avatar &amp; 24/7 Theme Studio
                  </span>
                  <span className="text-xs text-[var(--muted)]">
                    {isOwner
                      ? 'Changes save directly to your profile.'
                      : authenticated
                        ? 'Live preview mode (sign in as owner to persist).'
                        : 'Live preview active · Sign in to save changes.'}
                  </span>
                </div>

                {/* Preset & Animated Avatar Picker */}
                <div className="mt-3.5 flex flex-wrap gap-2">
                  {AVATAR_PRESETS.map((preset) => {
                    const active = (previewAvatarOverride ?? profile.avatar_url) === preset.src;
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        onClick={() => {
                          setAvatarFailed(false);
                          setPreviewAvatarOverride(preset.src);
                        }}
                        className={`min-h-9 cursor-pointer rounded-lg border px-3 py-1.5 text-xs transition-colors ${
                          active
                            ? 'border-[var(--accent)] bg-[#2a2231] font-medium text-[var(--accent)]'
                            : 'border-white/15 bg-black/30 text-[#d4ccc3] hover:border-white/35'
                        }`}
                      >
                        {preset.label}
                      </button>
                    );
                  })}
                  <label className="inline-flex min-h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-white/20 bg-white/10 px-3 py-1.5 text-xs font-medium text-white hover:bg-white/15">
                    <ImagePlus className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
                    <span>Upload GIF / MP4 / Image</span>
                    <input
                      type="file"
                      accept="image/png,image/jpeg,image/webp,image/gif,video/mp4,video/webm"
                      onChange={handleAvatarFileUpload}
                      className="sr-only"
                    />
                  </label>
                </div>

                <div className="mt-3 flex flex-wrap gap-2">
                  <input
                    type="url"
                    value={avatarUrlInput}
                    onChange={(e) => setAvatarUrlInput(e.target.value)}
                    placeholder="Or paste Discord / Tenor / Giphy GIF or MP4 URL…"
                    aria-label="Custom avatar URL"
                    className="min-h-10 flex-1 rounded-lg border border-white/15 bg-black/35 px-3 py-1.5 text-xs text-white placeholder:text-white/45"
                  />
                  <button
                    type="button"
                    onClick={handleApplyAvatarUrl}
                    className="min-h-10 cursor-pointer rounded-lg border border-white/20 bg-white/10 px-3.5 text-xs font-medium text-white hover:bg-white/20"
                  >
                    Preview URL
                  </button>
                </div>

                <div className="mt-4 grid gap-3 sm:grid-cols-2">
                  <input
                    type="text"
                    value={handleDraft}
                    onChange={(e) => setHandleDraft(e.target.value)}
                    placeholder="Handle (e.g. vtiraet)"
                    aria-label="Handle"
                    className="min-h-10 rounded-lg border border-white/15 bg-black/35 px-3 py-1.5 text-sm text-white"
                  />
                  <input
                    type="text"
                    value={moodDraft}
                    onChange={(e) => setMoodDraft(e.target.value)}
                    placeholder="Mood (e.g. амнезия)"
                    aria-label="Mood"
                    className="min-h-10 rounded-lg border border-white/15 bg-black/35 px-3 py-1.5 text-sm text-white"
                  />
                  <input
                    type="text"
                    value={trackArtistDraft}
                    onChange={(e) => setTrackArtistDraft(e.target.value)}
                    placeholder="Track artist"
                    aria-label="Track artist"
                    className="min-h-10 rounded-lg border border-white/15 bg-black/35 px-3 py-1.5 text-sm text-white"
                  />
                  <input
                    type="text"
                    value={trackTitleDraft}
                    onChange={(e) => setTrackTitleDraft(e.target.value)}
                    placeholder="Track title"
                    aria-label="Track title"
                    className="min-h-10 rounded-lg border border-white/15 bg-black/35 px-3 py-1.5 text-sm text-white"
                  />
                </div>
                <div className="mt-3 flex flex-col gap-3 sm:flex-row">
                  <input
                    type="text"
                    value={statusDraft}
                    onChange={(e) => setStatusDraft(e.target.value)}
                    placeholder="Quote / short bio"
                    aria-label="Bio"
                    className="min-h-10 flex-1 rounded-lg border border-white/15 bg-black/35 px-3 py-1.5 text-sm text-white"
                  />
                  {isOwner && (
                    <button
                      type="submit"
                      disabled={saveBusy}
                      className="min-h-10 shrink-0 cursor-pointer rounded-lg bg-[var(--accent)] px-5 py-1.5 text-xs font-semibold text-[var(--accent-ink)] hover:bg-[var(--accent-hover)] disabled:opacity-50"
                    >
                      {saveBusy ? 'Saving…' : 'Save card'}
                    </button>
                  )}
                </div>
              </form>
            )}
          </section>

          {/* Compact telemetry & community wall underneath the ambient showcase */}
          <section className="mt-8 rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-6 sm:p-8">
            <div className="flex flex-wrap items-center justify-between gap-4">
              <div className="flex items-center gap-2 text-xs text-[var(--muted)]">
                <Sparkles className="h-4 w-4 text-[var(--accent)]" aria-hidden="true" />
                <span>{status.text}</span>
              </div>
              <span className="font-mono-tabular text-xs text-[var(--muted)]">
                {profile.guild.name} · {profile.display_name}
              </span>
            </div>

            <div className="mt-6 grid grid-cols-2 gap-4 lg:grid-cols-4">
              {[
                { label: 'Level', value: profile.level },
                { label: 'Messages', value: profile.messages },
                { label: 'Total XP', value: profile.total_xp },
                { label: 'Friends', value: profile.friend_count },
              ].map((m) => (
                <div
                  key={m.label}
                  className="rounded-xl border border-[var(--line)] bg-[#141210] p-5"
                >
                  <strong className="font-display tabular-nums block truncate text-2xl font-medium text-[var(--ink)] sm:text-3xl">
                    {formatSafeCount(m.value)}
                  </strong>
                  <span className="mt-1.5 block text-xs uppercase tracking-wider text-[var(--muted)]">
                    {m.label}
                  </span>
                </div>
              ))}
            </div>

            <div className="mt-7">
              <div className="flex items-center justify-between gap-2 text-xs text-[var(--muted)]">
                <span className="font-mono-tabular">
                  {xp.current.toLocaleString()} / {xp.required.toLocaleString()} XP toward next level
                </span>
                <span className="font-mono-tabular text-[var(--accent)]">{xp.percent}%</span>
              </div>
              <div
                role="progressbar"
                aria-label="XP toward the next level"
                aria-valuemin={0}
                aria-valuemax={xp.required}
                aria-valuenow={Math.min(xp.current, xp.required)}
                className="mt-2.5 h-2.5 w-full overflow-hidden rounded-full bg-[#26211e]"
              >
                <div
                  className="h-full rounded-full bg-[var(--accent)] transition-[width] duration-300"
                  style={{ width: `${xp.percent}%` }}
                />
              </div>
            </div>

            {badges.length > 0 && (
              <div className="mt-7 border-t border-[var(--line)] pt-5">
                <div className="text-xs uppercase tracking-wider text-[var(--muted)]">Badges</div>
                <p className="mt-2 flex flex-wrap items-center gap-x-2.5 gap-y-1 text-sm text-[var(--ink-secondary)]">
                  {badges.map((badge, index) => (
                    <React.Fragment key={badge}>
                      {index > 0 && (
                        <span aria-hidden="true" className="text-[var(--muted)]">
                          ·
                        </span>
                      )}
                      <span>{badge}</span>
                    </React.Fragment>
                  ))}
                </p>
              </div>
            )}

            {profile.relationship && (
              <p className="mt-4 text-sm text-[var(--ink-secondary)]">
                Together with {renderMemberLink(profile.guild.id, profile.relationship)}
              </p>
            )}

            <section className="mt-8 border-t border-[var(--line)] pt-6">
              <h3 className="font-display text-2xl font-medium text-[var(--ink)]">Wall</h3>

              {authenticated && (
                <form onSubmit={handleWallSubmit} className="mt-4 flex flex-col gap-2.5 sm:flex-row">
                  <input
                    type="text"
                    value={wallDraft}
                    onChange={(e) => setWallDraft(e.target.value)}
                    maxLength={500}
                    placeholder={`Leave a note on ${profile.display_name}'s wall…`}
                    aria-label="Write a wall message"
                    className="min-h-11 flex-1 rounded-xl border border-[var(--line-strong)] bg-[#211c23] px-4 py-2 text-sm text-[var(--ink)] placeholder:text-[var(--muted)]/60"
                  />
                  <button
                    type="submit"
                    disabled={wallBusy || !wallDraft.trim()}
                    className="inline-flex min-h-11 shrink-0 cursor-pointer items-center justify-center gap-2 rounded-xl bg-[var(--accent)] px-4 py-2 text-sm font-semibold text-[var(--accent-ink)] hover:bg-[var(--accent-hover)] disabled:opacity-40"
                  >
                    <Send className="h-3.5 w-3.5" aria-hidden="true" />
                    <span>Post note</span>
                  </button>
                </form>
              )}

              {!profile.wall || profile.wall.length === 0 ? (
                <p className="mt-4 text-sm text-[var(--muted)]">No wall posts yet.</p>
              ) : (
                <div className="mt-4 space-y-4">
                  {profile.wall.map((post, idx) => {
                    const formattedDate = formatWallTimestamp(post.created_at);
                    const likesCount = Number.isFinite(Number(post.likes)) ? Number(post.likes) : 0;
                    const likedByMe = Boolean(currentUserId && post.liked_by?.includes(currentUserId));
                    return (
                      <article
                        key={post.id ?? idx}
                        className="rounded-xl border border-[var(--line)] bg-[#141210] p-5"
                      >
                        <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
                          {renderMemberLink(profile.guild.id, post.author)}
                          {formattedDate && (
                            <time
                              dateTime={post.created_at}
                              className="font-mono-tabular text-xs text-[var(--muted)]"
                            >
                              {formattedDate}
                            </time>
                          )}
                        </div>

                        <p className="mt-3 whitespace-pre-wrap break-words text-sm leading-relaxed text-[var(--ink-secondary)]">
                          {post.text ?? ''}
                        </p>

                        <div className="mt-3 flex items-center gap-4 text-xs text-[var(--muted)]">
                          {authenticated && post.id ? (
                            <button
                              type="button"
                              onClick={() => void handleToggleLike(post.id!)}
                              className={`inline-flex cursor-pointer items-center gap-1.5 transition-colors hover:text-[var(--ink)] ${
                                likedByMe ? 'text-[var(--accent)]' : ''
                              }`}
                            >
                              <Heart
                                className={`h-3.5 w-3.5 ${likedByMe ? 'fill-current text-[var(--accent)]' : 'text-[var(--accent)]'}`}
                                aria-hidden="true"
                              />
                              <span className="tabular-nums">
                                {likesCount} {likesCount === 1 ? 'like' : 'likes'}
                              </span>
                            </button>
                          ) : (
                            <span className="inline-flex items-center gap-1.5">
                              <Heart className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
                              <span className="tabular-nums">
                                {likesCount} {likesCount === 1 ? 'like' : 'likes'}
                              </span>
                            </span>
                          )}
                          {post.comments && post.comments.length > 0 && (
                            <span className="inline-flex items-center gap-1.5">
                              <MessageSquare className="h-3.5 w-3.5" aria-hidden="true" />
                              <span className="tabular-nums">
                                {post.comments.length}{' '}
                                {post.comments.length === 1 ? 'reply' : 'replies'}
                              </span>
                            </span>
                          )}
                        </div>

                        {post.comments && post.comments.length > 0 && (
                          <ul className="mt-4 space-y-2 border-t border-[var(--line)] pt-3 text-sm text-[var(--ink-secondary)]">
                            {post.comments.map((comment, cIdx) => (
                              <li key={comment.id ?? cIdx} className="break-words">
                                {renderMemberLink(profile.guild.id, comment.author)}
                                <span className="text-[var(--muted)]"> · </span>
                                <span>{comment.text ?? ''}</span>
                              </li>
                            ))}
                          </ul>
                        )}
                      </article>
                    );
                  })}
                </div>
              )}
            </section>
          </section>

          {/* Interactive /info @user Analysis Dossier */}
          <section
            aria-label="/info Анализ собеседника"
            className="mt-8 rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-6 sm:p-8"
          >
            <div className="flex flex-wrap items-end justify-between gap-4">
              <div>
                <div className="font-mono-tabular text-[11px] uppercase tracking-[0.11em] text-[var(--muted)]">
                  Vivian / /info @пользователь
                </div>
                <h3 className="font-display mt-2 text-2xl font-medium text-[var(--ink)]">
                  Анализ собеседника
                </h3>
              </div>

              <div className="flex flex-wrap gap-2 text-xs">
                {['/info @youki', '/info @elena.r', '/info @marcus.v', '/info @soren.l'].map((cmd) => (
                  <button
                    key={cmd}
                    type="button"
                    onClick={() => void runInfoLookup(cmd)}
                    className="min-h-9 cursor-pointer rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-1 font-mono-tabular text-[var(--ink-secondary)] hover:border-[var(--accent)] hover:text-[var(--ink)]"
                  >
                    {cmd}
                  </button>
                ))}
              </div>
            </div>

            <form
              onSubmit={(e) => {
                e.preventDefault();
                void runInfoLookup(infoInput);
              }}
              className="mt-4 flex flex-col gap-2.5 sm:flex-row"
            >
              <input
                type="text"
                value={infoInput}
                onChange={(e) => setInfoInput(e.target.value)}
                placeholder="/info @youki или числовой Discord ID (8852533129)"
                aria-label="Поиск участника командой /info"
                className="font-mono-tabular min-h-11 flex-1 rounded-xl border border-[var(--line-strong)] bg-[#141210] px-4 py-2 text-sm text-[var(--ink)] placeholder:text-[var(--muted)]/60"
              />
              <button
                type="submit"
                disabled={infoLoading || !infoInput.trim()}
                className="inline-flex min-h-11 shrink-0 cursor-pointer items-center justify-center gap-2 rounded-xl bg-[var(--accent)] px-5 py-2 text-sm font-semibold text-[var(--accent-ink)] hover:bg-[var(--accent-hover)] disabled:opacity-40"
              >
                <Search className="h-4 w-4" aria-hidden="true" />
                <span>{infoLoading ? 'Поиск…' : 'Проверить /info'}</span>
              </button>
            </form>

            {infoError && (
              <p className="mt-4 text-sm text-[#f0b4b4]">{infoError}</p>
            )}

            {infoDossier && (() => {
              const verifiedSensorHref = buildDiscordSensorUrl(infoDossier.id) ?? 'https://discord-sensor.com/';
              return (
              <div className="mt-5 rounded-xl border border-[var(--line-strong)] bg-[#141210] p-5 sm:p-6">
                <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--line)] pb-4">
                  <div className="text-base font-semibold text-[var(--ink)]">
                    🔍 Анализ собеседника
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    <a
                      href={verifiedSensorHref}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex min-h-9 items-center gap-1.5 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-1.5 text-xs font-medium text-[var(--ink)] hover:border-[var(--accent)] hover:text-[var(--accent)]"
                    >
                      <span>discord-sensor.com</span>
                      <ArrowUpRight className="h-3.5 w-3.5" aria-hidden="true" />
                    </a>
                    {infoDossier.primary_public_guild_id && (
                      <button
                        type="button"
                        onClick={() =>
                          void loadProfile(infoDossier.primary_public_guild_id!, infoDossier.id)
                        }
                        className="inline-flex min-h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-1.5 text-xs font-medium text-[var(--accent)] hover:border-[var(--accent)]"
                      >
                        <span>Открыть карточку</span>
                        <ArrowUpRight className="h-3.5 w-3.5" aria-hidden="true" />
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => void handleCopyDossier()}
                      className="inline-flex min-h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--line)] bg-[var(--surface)] px-3 py-1.5 text-xs text-[var(--ink-secondary)] hover:border-[var(--line-strong)]"
                    >
                      {infoCopied ? (
                        <>
                          <Check className="h-3.5 w-3.5 text-[var(--success)]" aria-hidden="true" />
                          <span>Скопировано</span>
                        </>
                      ) : (
                        <>
                          <Copy className="h-3.5 w-3.5" aria-hidden="true" />
                          <span>Скопировать</span>
                        </>
                      )}
                    </button>
                  </div>
                </div>

                <dl className="mt-4 space-y-2.5 text-sm leading-relaxed">
                  <div className="flex flex-wrap gap-2">
                    <dt className="text-[var(--muted)]">👤 Имя:</dt>
                    <dd className="font-medium text-[var(--ink)]">{infoDossier.name}</dd>
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <dt className="text-[var(--muted)]">🆔 ID:</dt>
                    <dd className="font-mono-tabular text-[var(--ink)]">{infoDossier.id}</dd>
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <dt className="text-[var(--muted)]">💬 Био:</dt>
                    <dd className="text-[var(--ink-secondary)]">
                      {infoDossier.bio || 'Не указано'}
                    </dd>
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <dt className="text-[var(--muted)]">📅 Регистрация:</dt>
                    <dd className="text-[var(--ink-secondary)]">{infoDossier.registered_label}</dd>
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <dt className="text-[var(--muted)]">🌐 Шлюз ID:</dt>
                    <dd className="text-[var(--ink-secondary)]">
                      {infoDossier.sensor_status_text}
                    </dd>
                  </div>
                </dl>

                <div className="mt-5 grid gap-5 border-t border-[var(--line)] pt-4 sm:grid-cols-2">
                  <div>
                    <div className="text-sm font-medium text-[var(--ink)]">📊 Доп. данные:</div>
                    <ul className="mt-2 space-y-1 text-sm text-[var(--ink-secondary)]">
                      <li>
                        · Всего групп:{' '}
                        <span className="font-mono-tabular text-[var(--ink)]">
                          {infoDossier.groups_total}
                        </span>
                      </li>
                      <li>
                        · Сообщений всего:{' '}
                        <span className="font-mono-tabular text-[var(--ink)]">
                          {infoDossier.total_messages.toLocaleString()}
                        </span>
                      </li>
                      <li>
                        · Сообщений в группах:{' '}
                        <span className="font-mono-tabular text-[var(--ink)]">
                          {infoDossier.group_messages.toLocaleString()}
                        </span>
                      </li>
                      <li>
                        · Смен имени/ника:{' '}
                        <span className="font-mono-tabular text-[var(--ink)]">
                          {infoDossier.name_changes}/{infoDossier.handle_changes}
                        </span>
                      </li>
                    </ul>
                  </div>

                  <div>
                    <div className="text-sm font-medium text-[var(--ink)]">
                      💬 Чаты и группы цели:
                    </div>
                    {infoDossier.public_groups.length === 0 ? (
                      <p className="mt-2 text-sm text-[var(--muted)]">
                        Публичных групп не найдено
                      </p>
                    ) : (
                      <ul className="mt-2 space-y-1.5 text-sm">
                        {infoDossier.public_groups.map((grp) => (
                          <li key={grp.guild_id}>
                            {grp.source === 'discord-sensor.com' ? (
                              <a
                                href={verifiedSensorHref}
                                target="_blank"
                                rel="noopener noreferrer"
                                className="inline-flex items-center gap-1.5 text-[var(--accent)] underline-offset-4 hover:underline"
                              >
                                <span>· {grp.guild_name}</span>
                                <span className="text-xs text-[var(--muted)]">(discord-sensor)</span>
                              </a>
                            ) : (
                              <button
                                type="button"
                                onClick={() => void loadProfile(grp.guild_id, grp.member_id)}
                                className="cursor-pointer text-[var(--accent)] underline-offset-4 hover:underline"
                              >
                                · {grp.guild_name}
                              </button>
                            )}
                          </li>
                        ))}
                      </ul>
                    )}
                  </div>
                </div>
              </div>
              );
            })()}
          </section>
        </>
      )}
    </main>
  );
};
