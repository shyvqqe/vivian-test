import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  AlertCircle,
  ArrowUpRight,
  Edit3,
  Heart,
  Loader2,
  MessageSquare,
  Send,
  Sparkles,
  User,
} from 'lucide-react';
import { apiRequest } from '../lib/api';
import {
  computeXpProgress,
  extractSnowflakeInput,
  formatSafeCount,
  isValidSnowflake,
  mergeUniqueBadges,
  sanitizeAvatarUrl,
} from '../lib/vivian';
import type { MemberStub, PublicProfileData } from '../types/vivian';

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
  authenticated?: boolean;
  csrf?: string;
  currentUserId?: string;
}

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

export const ProfileView: React.FC<ProfileViewProps> = ({
  initialGuildId = '',
  initialMemberId = '',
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
    text: 'Choose a public profile.',
  });
  const [avatarFailed, setAvatarFailed] = useState<boolean>(false);
  const [wallDraft, setWallDraft] = useState<string>('');
  const [wallBusy, setWallBusy] = useState<boolean>(false);
  const [editingBio, setEditingBio] = useState<boolean>(false);
  const [moodDraft, setMoodDraft] = useState<string>('');
  const [statusDraft, setStatusDraft] = useState<string>('');
  const [bioBusy, setBioBusy] = useState<boolean>(false);

  const pendingSeqRef = useRef(0);

  const loadProfile = useCallback(async (rawGuild: string, rawMember: string) => {
    const reqSeq = ++pendingSeqRef.current;
    const guild = extractSnowflakeInput(rawGuild);
    const member = extractSnowflakeInput(rawMember);

    setGuildInput(guild);
    setMemberInput(member);
    setProfile(null);
    setAvatarFailed(false);
    setEditingBio(false);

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
      setMoodDraft(data.mood ?? '');
      setStatusDraft(data.status_text ?? '');
      setStatus({ tone: 'info', text: 'Published by this member.' });
      document.title = `${data.display_name} · Vivian`;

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

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    void loadProfile(guildInput, memberInput);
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

  const handleSaveBio = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!profile || !authenticated || !csrf || bioBusy) return;
    setBioBusy(true);
    try {
      const updated = await apiRequest<PublicProfileData>(
        `/api/public/guilds/${encodeURIComponent(profile.guild.id)}/members/${encodeURIComponent(profile.id)}/profile`,
        {
          method: 'POST',
          headers: {
            'Content-Type': 'application/json',
            'X-CSRF-Token': csrf,
          },
          body: JSON.stringify({ mood: moodDraft, status_text: statusDraft }),
        },
      );
      setProfile(updated);
      setEditingBio(false);
    } catch (err) {
      setStatus({
        tone: 'error',
        text: err instanceof Error ? err.message : 'Unable to update profile.',
      });
    } finally {
      setBioBusy(false);
    }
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
        {member.display_name}
      </button>
    );
  };

  const avatarSrc = profile ? sanitizeAvatarUrl(profile.avatar_url) : null;
  const xp = profile ? computeXpProgress(profile.xp_into, profile.xp_required) : { current: 0, required: 1, percent: 0 };
  const badges = profile ? mergeUniqueBadges(profile.badges, profile.economy?.badges) : [];
  const statusLine = profile
    ? [profile.mood?.trim(), profile.status_text?.trim()].filter(Boolean).join(' · ')
    : '';
  const isOwner = Boolean(authenticated && profile && currentUserId && profile.id === currentUserId);

  return (
    <main className="mx-auto max-w-[1180px] px-5 pb-24 pt-12 sm:px-7 sm:pt-16">
      <div className="font-mono-tabular text-[11px] uppercase tracking-[0.11em] text-[var(--muted)]">
        Vivian / Community profile
      </div>
      <h1 className="font-display mt-5 max-w-2xl text-balance text-[clamp(2.5rem,5.5vw,4.5rem)] font-medium leading-[1.03] tracking-tight text-[var(--ink)]">
        A little more
        <br />
        <em className="not-italic text-[var(--accent)]">than a username.</em>
      </h1>
      <p className="mt-5 max-w-2xl text-base leading-relaxed text-[var(--muted)]">
        Public profiles appear only when the server enables them and the member chooses to publish their own profile.
      </p>

      <form
        onSubmit={handleSubmit}
        noValidate
        className="mt-8 flex flex-wrap items-end gap-4"
      >
        <label className="flex min-w-[200px] flex-1 flex-col gap-2 text-xs text-[var(--muted)]">
          <span>Server ID</span>
          <input
            type="text"
            inputMode="numeric"
            value={guildInput}
            onChange={(e) => setGuildInput(e.target.value)}
            placeholder="e.g. 108492019482710016"
            required
            className="font-mono-tabular min-h-11 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3.5 py-2 text-sm text-[var(--ink)] placeholder:text-[var(--muted)]/60"
          />
        </label>

        <label className="flex min-w-[200px] flex-1 flex-col gap-2 text-xs text-[var(--muted)]">
          <span>Member ID</span>
          <input
            type="text"
            inputMode="numeric"
            value={memberInput}
            onChange={(e) => setMemberInput(e.target.value)}
            placeholder="e.g. 90128471928371001"
            required
            className="font-mono-tabular min-h-11 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3.5 py-2 text-sm text-[var(--ink)] placeholder:text-[var(--muted)]/60"
          />
        </label>

        <button
          type="submit"
          disabled={loading}
          className="inline-flex min-h-11 w-full cursor-pointer items-center justify-center gap-4 rounded-xl bg-[var(--accent)] px-5 py-2.5 text-sm font-semibold text-[var(--accent-ink)] transition-colors hover:bg-[var(--accent-hover)] disabled:opacity-50 sm:w-auto"
        >
          <span>Open profile</span>
          <ArrowUpRight className="h-4 w-4" aria-hidden="true" />
        </button>
      </form>

      {directory.length > 0 && (
        <div className="mt-5 flex flex-wrap items-center gap-2 text-xs text-[var(--muted)]">
          <span className="mr-1">Published profiles:</span>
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

      <div
        role="status"
        aria-live="polite"
        className={`mt-6 flex items-center gap-3 rounded-xl border px-4 py-3.5 text-sm ${
          status.tone === 'error'
            ? 'border-[#6b3434] bg-[#241616] text-[#f0b4b4]'
            : 'border-[var(--line-strong)] bg-[#1b181e] text-[#d6c9e0]'
        }`}
      >
        {status.tone === 'loading' && (
          <Loader2 className="h-4 w-4 shrink-0 animate-spin text-[var(--accent)]" aria-hidden="true" />
        )}
        {status.tone === 'error' && (
          <AlertCircle className="h-4 w-4 shrink-0 text-[var(--danger)]" aria-hidden="true" />
        )}
        {status.tone === 'info' && (
          <Sparkles className="h-4 w-4 shrink-0 text-[var(--accent)]" aria-hidden="true" />
        )}
        <span>{status.text}</span>
      </div>

      {loading && (
        <section
          aria-label="Loading profile"
          className="mt-8 rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-7"
        >
          <div className="flex items-center justify-between gap-6">
            <div className="flex-1 space-y-3">
              <div className="h-3 w-32 animate-pulse rounded bg-[#26211e]" />
              <div className="h-10 w-64 animate-pulse rounded bg-[#26211e]" />
              <div className="h-4 w-80 animate-pulse rounded bg-[#26211e]" />
            </div>
            <div className="h-24 w-24 shrink-0 animate-pulse rounded-2xl bg-[#26211e] sm:h-32 sm:w-32" />
          </div>
          <div className="mt-8 grid grid-cols-2 gap-4 lg:grid-cols-4">
            {[1, 2, 3, 4].map((n) => (
              <div key={n} className="h-24 animate-pulse rounded-xl border border-[var(--line)] bg-[#1c1816]" />
            ))}
          </div>
        </section>
      )}

      {!loading && profile && (
        <section
          aria-label={`Public profile for ${profile.display_name}`}
          className="mt-8 rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-6 sm:p-8"
        >
          <div className="flex items-start justify-between gap-5 sm:items-center sm:gap-8">
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-3">
                <span className="font-mono-tabular text-[11px] uppercase tracking-[0.11em] text-[var(--muted)]">
                  {profile.guild.name}
                </span>
                {isOwner && (
                  <button
                    type="button"
                    onClick={() => setEditingBio((v) => !v)}
                    className="inline-flex cursor-pointer items-center gap-1 text-xs text-[var(--accent)] hover:underline"
                  >
                    <Edit3 className="h-3 w-3" aria-hidden="true" />
                    <span>{editingBio ? 'Cancel edit' : 'Edit mood & bio'}</span>
                  </button>
                )}
              </div>
              <h2 className="font-display mt-2 break-words text-[clamp(2rem,5vw,3.75rem)] font-medium leading-[1.08] tracking-tight text-[var(--ink)]">
                {profile.display_name}
              </h2>
              {statusLine && !editingBio && (
                <p className="mt-3 text-base leading-relaxed text-[var(--ink-secondary)]">
                  {statusLine}
                </p>
              )}
              {editingBio && (
                <form onSubmit={handleSaveBio} className="mt-4 flex flex-col gap-2.5 sm:max-w-lg">
                  <input
                    type="text"
                    value={moodDraft}
                    onChange={(e) => setMoodDraft(e.target.value)}
                    placeholder="Mood (e.g. Calm, Listening)"
                    aria-label="Mood"
                    className="min-h-10 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-1.5 text-sm text-[var(--ink)]"
                  />
                  <input
                    type="text"
                    value={statusDraft}
                    onChange={(e) => setStatusDraft(e.target.value)}
                    placeholder="Short bio or status line"
                    aria-label="Status text"
                    className="min-h-10 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-1.5 text-sm text-[var(--ink)]"
                  />
                  <button
                    type="submit"
                    disabled={bioBusy}
                    className="min-h-10 self-start cursor-pointer rounded-lg bg-[var(--accent)] px-4 py-1.5 text-xs font-semibold text-[var(--accent-ink)] hover:bg-[var(--accent-hover)] disabled:opacity-50"
                  >
                    {bioBusy ? 'Saving…' : 'Save profile'}
                  </button>
                </form>
              )}
            </div>

            {avatarSrc && !avatarFailed ? (
              <img
                src={avatarSrc}
                alt={`${profile.display_name} avatar`}
                width={136}
                height={136}
                referrerPolicy="no-referrer"
                onError={() => setAvatarFailed(true)}
                className="h-20 w-20 shrink-0 rounded-2xl border border-[var(--line-strong)] object-cover sm:h-32 sm:w-32"
              />
            ) : (
              <div
                aria-label={`${profile.display_name} avatar placeholder`}
                className="flex h-20 w-20 shrink-0 items-center justify-center rounded-2xl border border-[var(--line-strong)] bg-[#261f2b] text-[var(--accent)] sm:h-32 sm:w-32"
              >
                <User className="h-10 w-10" aria-hidden="true" />
              </div>
            )}
          </div>

          <div className="mt-8 grid grid-cols-2 gap-4 lg:grid-cols-4">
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
            <p className="mt-5 text-sm text-[var(--ink-secondary)]">
              Together with {renderMemberLink(profile.guild.id, profile.relationship)}
            </p>
          )}

          {profile.friends && profile.friends.length > 0 && (
            <section className="mt-8 border-t border-[var(--line)] pt-6">
              <h3 className="font-display text-2xl font-medium text-[var(--ink)]">Friends</h3>
              <ul className="mt-4 flex flex-wrap gap-2.5">
                {profile.friends.map((friend) => (
                  <li
                    key={friend.id}
                    className="rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3.5 py-2 text-sm"
                  >
                    {renderMemberLink(profile.guild.id, friend)}
                  </li>
                ))}
              </ul>
            </section>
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

            {(!profile.wall || profile.wall.length === 0) ? (
              <p className="mt-4 text-sm text-[var(--muted)]">
                No wall posts yet.
              </p>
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
      )}
    </main>
  );
};
