import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertCircle,
  ArrowUpRight,
  CheckCircle2,
  Loader2,
  RotateCcw,
  Search,
  Sparkles,
} from 'lucide-react';
import { apiRequest, ApiError } from '../lib/api';
import {
  buildDraftFromSettings,
  categorizeSetting,
  computeSettingsPatch,
  findOrphanedIds,
  formatSafeCount,
  formatSettingLabel,
  getChoicesForSetting,
  isIdField,
  isMultiIdField,
  MAX_SETTINGS_PATCH_KEYS,
  SETTING_CATEGORY_ORDER,
  type DraftValues,
} from '../lib/vivian';
import type {
  AuditLogEntry,
  GuildPayload,
  GuildSettings,
  GuildSummary,
  PublicOverview,
  SettingCategory,
} from '../types/vivian';
import { ChannelMultiSelect } from './ChannelMultiSelect';
import { ConfirmDialog } from './ConfirmDialog';

type StatusTone = 'info' | 'loading' | 'success' | 'error';

interface StatusBanner {
  tone: StatusTone;
  text: string;
}

interface DashboardViewProps {
  authenticated: boolean;
  csrf: string;
  onAuthChange: (authenticated: boolean, csrf?: string) => void;
  onSignIn: () => void;
  onOpenPublicProfile: (guildId: string, memberId?: string) => void;
  onOpenProfilesDirectory: () => void;
}

export const DashboardView: React.FC<DashboardViewProps> = ({
  authenticated,
  csrf,
  onAuthChange,
  onSignIn,
  onOpenPublicProfile,
  onOpenProfilesDirectory,
}) => {
  const [guilds, setGuilds] = useState<GuildSummary[]>([]);
  const [selectedGuildId, setSelectedGuildId] = useState<string>('');
  const [guildData, setGuildData] = useState<GuildPayload | null>(null);
  const [draft, setDraft] = useState<DraftValues>({});
  const [status, setStatus] = useState<StatusBanner>({
    tone: 'loading',
    text: 'Connecting to Discord permissions…',
  });
  const [saveNotice, setSaveNotice] = useState<string>('Changes apply after saving.');
  const [loadingGuilds, setLoadingGuilds] = useState<boolean>(true);
  const [loadingGuildDetail, setLoadingGuildDetail] = useState<boolean>(false);
  const [saving, setSaving] = useState<boolean>(false);
  const [searchQuery, setSearchQuery] = useState<string>('');
  const [activeCategory, setActiveCategory] = useState<'All' | SettingCategory>('All');
  const [submittedErrors, setSubmittedErrors] = useState<Record<string, string>>({});
  const [auditLogs, setAuditLogs] = useState<AuditLogEntry[]>([]);
  const [publicOverview, setPublicOverview] = useState<PublicOverview | null>(null);
  const [pendingAction, setPendingAction] = useState<{
    type: 'switch' | 'reload';
    targetGuildId?: string;
  } | null>(null);

  const loadSeqRef = useRef(0);
  const selectedGuildIdRef = useRef(selectedGuildId);
  selectedGuildIdRef.current = selectedGuildId;

  const patchInfo = useMemo(() => {
    if (!guildData) {
      return {
        patch: {},
        changedKeys: [] as string[],
        fieldErrors: {} as Record<string, string>,
        formError: null as string | null,
      };
    }
    return computeSettingsPatch(draft, guildData.settings);
  }, [draft, guildData]);

  const dirtySet = useMemo(() => new Set(patchInfo.changedKeys), [patchInfo.changedKeys]);
  const isDirty = patchInfo.changedKeys.length > 0;

  useEffect(() => {
    if (!isDirty) return;
    const handleBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = '';
    };
    window.addEventListener('beforeunload', handleBeforeUnload);
    return () => window.removeEventListener('beforeunload', handleBeforeUnload);
  }, [isDirty]);

  const loadGuildDetail = useCallback(
    async (guildId: string) => {
      if (!guildId) return;
      const reqSeq = ++loadSeqRef.current;
      setGuildData(null);
      setDraft({});
      setSubmittedErrors({});
      setLoadingGuildDetail(true);
      setStatus({
        tone: 'loading',
        text: 'Checking Discord permissions and loading settings…',
      });

      try {
        const [data, logRes] = await Promise.all([
          apiRequest<GuildPayload>(`/api/guilds/${encodeURIComponent(guildId)}`),
          apiRequest<{ logs: AuditLogEntry[] }>(
            `/api/guilds/${encodeURIComponent(guildId)}/logs`,
          ).catch(() => ({ logs: [] })),
        ]);
        if (reqSeq !== loadSeqRef.current) return;
        setGuildData(data);
        setAuditLogs(logRes.logs);
        setDraft(buildDraftFromSettings(data.settings));
        setSaveNotice('Changes apply after saving.');
        setStatus({ tone: 'info', text: `Managing ${data.guild.name}` });
      } catch (err) {
        if (reqSeq !== loadSeqRef.current) return;
        if (err instanceof ApiError && err.status === 401) {
          onAuthChange(false, '');
          setStatus({ tone: 'error', text: 'Discord session expired. Sign in again to continue.' });
        } else {
          setStatus({
            tone: 'error',
            text: err instanceof Error ? err.message : 'Unable to load server settings.',
          });
        }
      } finally {
        if (reqSeq === loadSeqRef.current) {
          setLoadingGuildDetail(false);
        }
      }
    },
    [onAuthChange],
  );

  const loadGuildList = useCallback(async () => {
    setLoadingGuilds(true);
    setStatus({ tone: 'loading', text: 'Connecting…' });
    try {
      const result = await apiRequest<{ guilds: GuildSummary[] }>('/api/guilds');
      setGuilds(result.guilds);
      if (result.guilds.length === 0) {
        selectedGuildIdRef.current = '';
        setSelectedGuildId('');
        setGuildData(null);
        setStatus({
          tone: 'info',
          text: 'No manageable servers found. Add Vivian to a server and check Manage Server permission.',
        });
        return;
      }
      const prevSelected = selectedGuildIdRef.current;
      const nextId =
        prevSelected && result.guilds.some((g) => g.id === prevSelected)
          ? prevSelected
          : result.guilds[0].id;
      selectedGuildIdRef.current = nextId;
      setSelectedGuildId(nextId);
      await loadGuildDetail(nextId);
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) {
        onAuthChange(false, '');
        setStatus({ tone: 'error', text: 'Sign in with Discord to manage your servers.' });
      } else {
        setStatus({
          tone: 'error',
          text: err instanceof Error ? err.message : 'Could not fetch servers.',
        });
      }
    } finally {
      setLoadingGuilds(false);
    }
  }, [loadGuildDetail, onAuthChange]);

  useEffect(() => {
    if (authenticated) {
      void loadGuildList();
    } else {
      setGuildData(null);
      setGuilds([]);
      setLoadingGuilds(false);
      const searchParams = new URLSearchParams(window.location.search);
      const authFlag = searchParams.get('auth');
      const oauthErr = searchParams.get('error');
      if (authFlag === 'missing_oauth_config') {
        setStatus({
          tone: 'error',
          text: 'Discord OAuth is not configured yet. Set DISCORD_CLIENT_ID and DISCORD_CLIENT_SECRET on the host.',
        });
      } else if (oauthErr) {
        setStatus({
          tone: 'error',
          text: `Discord sign-in failed (${oauthErr}). Check DISCORD_REDIRECT_URI in Discord Developer Portal.`,
        });
      } else {
        setStatus({ tone: 'info', text: 'Sign in with Discord to configure your servers.' });
      }
      apiRequest<PublicOverview>('/api/public/overview')
        .then((res) => setPublicOverview(res))
        .catch(() => {});
    }
  }, [authenticated, loadGuildList]);

  const handleGuildSelectChange = (nextId: string) => {
    if (nextId === selectedGuildId) return;
    if (isDirty) {
      setPendingAction({ type: 'switch', targetGuildId: nextId });
      return;
    }
    selectedGuildIdRef.current = nextId;
    setSelectedGuildId(nextId);
    void loadGuildDetail(nextId);
  };

  const handleReloadClick = () => {
    if (!selectedGuildId) return;
    if (isDirty) {
      setPendingAction({ type: 'reload' });
      return;
    }
    void loadGuildDetail(selectedGuildId);
  };

  const handleConfirmDiscard = () => {
    if (!pendingAction) return;
    const action = pendingAction;
    setPendingAction(null);
    if (action.type === 'switch' && action.targetGuildId) {
      selectedGuildIdRef.current = action.targetGuildId;
      setSelectedGuildId(action.targetGuildId);
      void loadGuildDetail(action.targetGuildId);
    } else if (action.type === 'reload' && selectedGuildId) {
      void loadGuildDetail(selectedGuildId);
    }
  };

  const handleDiscardAll = () => {
    if (!guildData) return;
    setDraft(buildDraftFromSettings(guildData.settings));
    setSubmittedErrors({});
    setSaveNotice('Unsaved changes discarded.');
    setStatus({ tone: 'info', text: `Managing ${guildData.guild.name}` });
  };

  const updateDraftField = (key: string, value: string | boolean | string[]) => {
    setDraft((prev) => ({ ...prev, [key]: value }));
    if (submittedErrors[key]) {
      setSubmittedErrors((prev) => {
        const next = { ...prev };
        delete next[key];
        return next;
      });
    }
  };

  const handleFormatJson = (key: string) => {
    const raw = draft[key];
    if (typeof raw !== 'string') return;
    try {
      const parsed = JSON.parse(raw);
      updateDraftField(key, JSON.stringify(parsed, null, 2));
    } catch {
      setSubmittedErrors((prev) => ({
        ...prev,
        [key]: `${formatSettingLabel(key)} contains invalid JSON syntax.`,
      }));
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!guildData || !selectedGuildId || saving) return;

    const validation = computeSettingsPatch(draft, guildData.settings);
    if (Object.keys(validation.fieldErrors).length > 0) {
      setSubmittedErrors(validation.fieldErrors);
      setStatus({
        tone: 'error',
        text: validation.formError ?? 'Fix highlighted fields before saving.',
      });
      return;
    }

    if (validation.formError) {
      setStatus({ tone: 'error', text: validation.formError });
      return;
    }

    if (validation.changedKeys.length === 0) {
      setStatus({ tone: 'info', text: 'No settings changed.' });
      return;
    }

    if (!csrf) {
      setStatus({
        tone: 'error',
        text: 'Missing security token. Reload the page before saving.',
      });
      return;
    }

    setSaving(true);
    setSubmittedErrors({});
    setStatus({ tone: 'loading', text: 'Validating channels, roles and permissions…' });

    try {
      const result = await apiRequest<{ settings: GuildSettings }>(
        `/api/guilds/${encodeURIComponent(selectedGuildId)}/settings`,
        {
          method: 'POST',
          headers: {
            'Content-Type': 'application/json',
            'X-CSRF-Token': csrf,
          },
          body: JSON.stringify({ patch: validation.patch }),
        },
      );
      setGuildData((prev) => (prev ? { ...prev, settings: result.settings } : prev));
      setDraft(buildDraftFromSettings(result.settings));
      setStatus({ tone: 'success', text: 'Settings saved.' });
      setSaveNotice('All changes were saved to persistent storage.');
      apiRequest<{ logs: AuditLogEntry[] }>(
        `/api/guilds/${encodeURIComponent(selectedGuildId)}/logs`,
      )
        .then((res) => setAuditLogs(res.logs))
        .catch(() => {});
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) {
        onAuthChange(false, '');
      }
      setStatus({
        tone: 'error',
        text: err instanceof Error ? err.message : 'Unable to save settings.',
      });
    } finally {
      setSaving(false);
    }
  };

  const handleDiscordLogin = () => {
    setStatus({ tone: 'loading', text: 'Redirecting to Discord OAuth…' });
    onSignIn();
  };

  const groupedFields = useMemo(() => {
    if (!guildData) return new Map<SettingCategory, string[]>();
    const map = new Map<SettingCategory, string[]>();
    const query = searchQuery.trim().toLowerCase();

    for (const cat of SETTING_CATEGORY_ORDER) {
      map.set(cat, []);
    }

    for (const key of Object.keys(guildData.settings)) {
      const cat = categorizeSetting(key);
      if (activeCategory !== 'All' && cat !== activeCategory) continue;
      if (query) {
        const readable = formatSettingLabel(key).toLowerCase();
        if (!readable.includes(query) && !key.toLowerCase().includes(query)) continue;
      }
      const list = map.get(cat) ?? [];
      list.push(key);
      map.set(cat, list);
    }

    for (const [cat, list] of map.entries()) {
      if (list.length === 0) map.delete(cat);
    }
    return map;
  }, [activeCategory, guildData, searchQuery]);

  const statusStyles: Record<StatusTone, string> = {
    info: 'border-[var(--line-strong)] bg-[#1b181e] text-[#d6c9e0]',
    loading: 'border-[var(--line-strong)] bg-[#1b181e] text-[var(--ink-secondary)]',
    success: 'border-[#2f5b41] bg-[#142119] text-[#b4e3c6]',
    error: 'border-[#6b3434] bg-[#241616] text-[#f0b4b4]',
  };

  return (
    <main className="mx-auto max-w-[1180px] px-5 pb-24 pt-12 sm:px-7 sm:pt-16">
      <div className="font-mono-tabular text-[11px] uppercase tracking-[0.11em] text-[var(--muted)]">
        Vivian / Server dashboard
      </div>
      <h1 className="font-display mt-5 max-w-2xl text-balance text-[clamp(2.5rem,5.5vw,4.5rem)] font-medium leading-[1.03] tracking-tight text-[var(--ink)]">
        A place for
        <br />
        <em className="not-italic text-[var(--accent)]">your community.</em>
      </h1>
      <p className="mt-5 max-w-2xl text-base leading-relaxed text-[var(--muted)]">
        Choose how Vivian works on your server. Your Discord permissions are checked whenever settings are loaded or saved.
      </p>

      <div
        role="status"
        aria-live="polite"
        className={`mt-7 flex flex-wrap items-center justify-between gap-3 rounded-xl border px-4 py-3.5 text-sm ${statusStyles[status.tone]}`}
      >
        <div className="flex items-center gap-3">
          {status.tone === 'loading' && (
            <Loader2 className="h-4 w-4 shrink-0 animate-spin text-[var(--accent)]" aria-hidden="true" />
          )}
          {status.tone === 'success' && (
            <CheckCircle2 className="h-4 w-4 shrink-0 text-[var(--success)]" aria-hidden="true" />
          )}
          {status.tone === 'error' && (
            <AlertCircle className="h-4 w-4 shrink-0 text-[var(--danger)]" aria-hidden="true" />
          )}
          {status.tone === 'info' && (
            <Sparkles className="h-4 w-4 shrink-0 text-[var(--accent)]" aria-hidden="true" />
          )}
          <span>{status.text}</span>
        </div>

        {authenticated && isDirty && (
          <div className="flex items-center gap-2.5">
            <span className="font-mono-tabular text-xs text-[var(--accent)]">
              {patchInfo.changedKeys.length} unsaved
            </span>
            <button
              type="button"
              onClick={handleDiscardAll}
              disabled={saving}
              className="min-h-8 cursor-pointer rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-1 text-xs font-medium text-[var(--ink)] hover:bg-[#2a232d]"
            >
              Discard
            </button>
          </div>
        )}
      </div>

      {!authenticated && (
        <div className="mt-8 space-y-6">
          {publicOverview && (
            <div className="grid grid-cols-2 gap-4 lg:grid-cols-4">
              {[
                { name: 'Active servers', value: publicOverview.guilds_count },
                { name: 'Tracked members', value: publicOverview.tracked_members },
                { name: 'Messages logged', value: publicOverview.total_messages },
                { name: 'Commands executed', value: publicOverview.total_commands },
              ].map((metric) => (
                <div
                  key={metric.name}
                  className="rounded-xl border border-[var(--line)] bg-[var(--surface)] p-5"
                >
                  <strong className="font-display tabular-nums block truncate text-2xl font-medium text-[var(--ink)] sm:text-3xl">
                    {formatSafeCount(metric.value)}
                  </strong>
                  <span className="mt-1.5 block text-xs uppercase tracking-wider text-[var(--muted)]">
                    {metric.name}
                  </span>
                </div>
              ))}
            </div>
          )}

          <section
            aria-labelledby="login-heading"
            className="rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-7 sm:p-9"
          >
            <h2 id="login-heading" className="font-display text-2xl font-medium text-[var(--ink)]">
              Sign in with Discord.
            </h2>
            <p className="mt-3 max-w-xl text-sm leading-relaxed text-[var(--muted)]">
              Use an account with Manage Server permission. Only servers that already have Vivian will appear.
            </p>
            {publicOverview && !publicOverview.oauth_configured && (
              <p className="font-mono-tabular mt-3 text-xs text-[var(--warning)]">
                OAuth callback ready at {publicOverview.redirect_uri} · waiting for DISCORD_CLIENT_ID &amp; DISCORD_CLIENT_SECRET.
              </p>
            )}
            <div className="mt-6 flex flex-wrap items-center gap-3">
              <button
                type="button"
                onClick={handleDiscordLogin}
                className="inline-flex min-h-12 cursor-pointer items-center gap-6 rounded-xl bg-[var(--accent)] px-5 py-3 text-sm font-semibold text-[var(--accent-ink)] transition-colors hover:bg-[var(--accent-hover)]"
              >
                <span>Continue with Discord</span>
                <ArrowUpRight className="h-4 w-4" aria-hidden="true" />
              </button>
              <button
                type="button"
                onClick={onOpenProfilesDirectory}
                className="inline-flex min-h-12 cursor-pointer items-center gap-2 rounded-xl border border-[var(--line-strong)] bg-[#211c23] px-5 py-3 text-sm font-medium text-[var(--ink)] transition-colors hover:border-[var(--accent)]"
              >
                <span>Browse Public Profiles</span>
                <ArrowUpRight className="h-4 w-4 text-[var(--accent)]" aria-hidden="true" />
              </button>
            </div>
          </section>
        </div>
      )}

      {authenticated && (
        <section aria-label="Server configuration" className="mt-8">
          <div className="flex flex-wrap items-center gap-3">
            <label
              htmlFor="guild-select"
              className="text-sm font-medium text-[var(--ink-secondary)]"
            >
              Server
            </label>
            <select
              id="guild-select"
              aria-label="Server"
              value={selectedGuildId}
              disabled={loadingGuilds || saving || guilds.length === 0}
              onChange={(e) => handleGuildSelectChange(e.target.value)}
              className="min-h-11 min-w-[220px] flex-1 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3.5 py-2 text-sm text-[var(--ink)] disabled:cursor-not-allowed disabled:opacity-50 sm:max-w-sm"
            >
              {guilds.length === 0 ? (
                <option value="">No manageable servers</option>
              ) : (
                guilds.map((guild) => (
                  <option key={guild.id} value={guild.id}>
                    {guild.name}
                  </option>
                ))
              )}
            </select>

            <button
              type="button"
              onClick={handleReloadClick}
              disabled={!selectedGuildId || loadingGuildDetail || saving}
              className="inline-flex min-h-11 cursor-pointer items-center gap-2 rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-4 py-2 text-sm text-[var(--ink)] transition-colors hover:border-[var(--accent)] hover:bg-[#2a232d] disabled:cursor-not-allowed disabled:opacity-50"
            >
              <RotateCcw className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
              <span>Reload</span>
            </button>

            {selectedGuildId && (
              <button
                type="button"
                onClick={() => onOpenPublicProfile(selectedGuildId)}
                className="inline-flex min-h-11 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--line)] bg-[var(--surface)] px-4 py-2 text-sm text-[var(--ink-secondary)] transition-colors hover:border-[var(--accent)] hover:text-[var(--ink)] sm:ml-auto"
              >
                <span>Open community profiles</span>
                <ArrowUpRight className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
              </button>
            )}
          </div>

          <div className="mt-6 grid grid-cols-2 gap-4 lg:grid-cols-4">
            {loadingGuildDetail || !guildData ? (
              ['Members', 'Messages', 'Tracked members', 'Commands'].map((label) => (
                <div
                  key={label}
                  className="rounded-xl border border-[var(--line)] bg-[var(--surface)] p-5"
                >
                  <div className="h-8 w-20 animate-pulse rounded bg-[#26211e]" />
                  <div className="mt-2 text-xs uppercase tracking-wider text-[var(--muted)]">
                    {label}
                  </div>
                </div>
              ))
            ) : (
              [
                { name: 'Members', value: guildData.guild.member_count },
                { name: 'Messages', value: guildData.stats.messages },
                { name: 'Tracked members', value: guildData.stats.tracked_members },
                { name: 'Commands', value: guildData.stats.commands },
              ].map((metric) => (
                <div
                  key={metric.name}
                  className="rounded-xl border border-[var(--line)] bg-[var(--surface)] p-5"
                >
                  <strong className="font-display tabular-nums block truncate text-2xl font-medium text-[var(--ink)] sm:text-3xl">
                    {formatSafeCount(metric.value)}
                  </strong>
                  <span className="mt-1.5 block text-xs uppercase tracking-wider text-[var(--muted)]">
                    {metric.name}
                  </span>
                </div>
              ))
            )}
          </div>

          {guildData && (
            <div className="mt-7 flex flex-col gap-3 border-b border-[var(--line)] pb-5 md:flex-row md:items-center md:justify-between">
              <div className="relative w-full md:max-w-xs">
                <Search
                  className="pointer-events-none absolute left-3.5 top-1/2 h-4 w-4 -translate-y-1/2 text-[var(--muted)]"
                  aria-hidden="true"
                />
                <input
                  type="search"
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="Filter settings…"
                  aria-label="Filter settings"
                  className="min-h-10 w-full rounded-lg border border-[var(--line-strong)] bg-[#211c23] py-2 pl-10 pr-3 text-sm text-[var(--ink)] placeholder:text-[var(--muted)]"
                />
              </div>

              <div
                role="tablist"
                aria-label="Settings categories"
                className="flex flex-wrap gap-1.5"
              >
                {(['All', ...SETTING_CATEGORY_ORDER] as const).map((cat) => {
                  const active = activeCategory === cat;
                  return (
                    <button
                      key={cat}
                      type="button"
                      role="tab"
                      aria-selected={active}
                      onClick={() => setActiveCategory(cat)}
                      className={`min-h-9 cursor-pointer whitespace-nowrap rounded-lg px-3 py-1.5 text-xs font-medium transition-colors ${
                        active
                          ? 'bg-[var(--accent)] text-[var(--accent-ink)]'
                          : 'border border-[var(--line)] bg-[var(--surface)] text-[var(--muted)] hover:text-[var(--ink)]'
                      }`}
                    >
                      {cat}
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {guildData && (
            <form onSubmit={handleSubmit} noValidate className="mt-7">
              {groupedFields.size === 0 ? (
                <div className="rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-8 text-center">
                  <p className="text-sm text-[var(--muted)]">
                    No settings match &ldquo;{searchQuery}&rdquo;.
                  </p>
                  <button
                    type="button"
                    onClick={() => {
                      setSearchQuery('');
                      setActiveCategory('All');
                    }}
                    className="mt-4 min-h-10 cursor-pointer rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-4 py-2 text-xs font-medium text-[var(--ink)] hover:border-[var(--accent)]"
                  >
                    Clear filters
                  </button>
                </div>
              ) : (
                <div className="columns-1 gap-6 lg:columns-2">
                  {Array.from(groupedFields.entries()).map(([category, keys]) => (
                    <fieldset
                      key={category}
                      className="mb-6 min-w-0 break-inside-avoid rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-6"
                    >
                      <legend className="font-display px-2 text-2xl font-medium text-[var(--ink)]">
                        {category}
                      </legend>

                      <div className="mt-2 divide-y divide-[var(--line)]">
                        {keys.map((key) => {
                          const original = guildData.settings[key];
                          const val = draft[key];
                          const label = formatSettingLabel(key);
                          const isModified = dirtySet.has(key);
                          const errorMsg = submittedErrors[key] ?? patchInfo.fieldErrors[key];

                          if (typeof original === 'boolean') {
                            const checked = Boolean(val);
                            return (
                              <div key={key} className="py-4 first:pt-2 last:pb-1">
                                <label className="flex cursor-pointer items-center justify-between gap-4">
                                  <span className="text-sm text-[var(--ink-secondary)]">
                                    {label}
                                    {isModified && (
                                      <span className="ml-2 text-xs text-[var(--accent)]">
                                        · Modified
                                      </span>
                                    )}
                                  </span>
                                  <input
                                    type="checkbox"
                                    name={key}
                                    checked={checked}
                                    onChange={(e) => updateDraftField(key, e.target.checked)}
                                    className="h-5 w-5 shrink-0 cursor-pointer rounded accent-[var(--accent)]"
                                  />
                                </label>
                              </div>
                            );
                          }

                          if (isMultiIdField(key)) {
                            const choices = getChoicesForSetting(
                              key,
                              guildData.roles ?? [],
                              guildData.channels ?? [],
                            );
                            const selectedIds = Array.isArray(val) ? val : [];
                            const orphans = findOrphanedIds(original, choices);
                            return (
                              <div key={key} className="flex flex-col gap-2.5 py-4 first:pt-2 last:pb-1">
                                <div className="flex items-center justify-between gap-2">
                                  <label
                                    htmlFor={`field-${key}`}
                                    className="text-sm text-[var(--ink-secondary)]"
                                  >
                                    {label}
                                    {isModified && (
                                      <span className="ml-2 text-xs text-[var(--accent)]">
                                        · Modified
                                      </span>
                                    )}
                                  </label>
                                </div>
                                <ChannelMultiSelect
                                  id={`field-${key}`}
                                  label={label}
                                  choices={choices}
                                  selectedIds={selectedIds}
                                  orphanedIds={orphans}
                                  onChange={(next) => updateDraftField(key, next)}
                                />
                              </div>
                            );
                          }

                          if (isIdField(key)) {
                            const choices = getChoicesForSetting(
                              key,
                              guildData.roles ?? [],
                              guildData.channels ?? [],
                            );
                            const currentVal = typeof val === 'string' ? val : '';
                            const orphans = findOrphanedIds(original, choices);
                            return (
                              <div key={key} className="flex flex-col gap-2 py-4 first:pt-2 last:pb-1">
                                <label
                                  htmlFor={`field-${key}`}
                                  className="text-sm text-[var(--ink-secondary)]"
                                >
                                  {label}
                                  {isModified && (
                                    <span className="ml-2 text-xs text-[var(--accent)]">
                                      · Modified
                                    </span>
                                  )}
                                </label>
                                <select
                                  id={`field-${key}`}
                                  name={key}
                                  value={currentVal}
                                  onChange={(e) => updateDraftField(key, e.target.value)}
                                  className="min-h-11 w-full rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-2 text-sm text-[var(--ink)]"
                                >
                                  <option value="">Not configured</option>
                                  {orphans.length > 0 && currentVal === orphans[0] && (
                                    <option value={orphans[0]}>Missing ID ({orphans[0]})</option>
                                  )}
                                  {choices.map((c) => (
                                    <option key={c.id} value={c.id}>
                                      {c.label}
                                    </option>
                                  ))}
                                </select>
                                {orphans.length > 0 && (
                                  <p className="text-xs text-[var(--warning)]">
                                    Previously assigned ID ({orphans[0]}) no longer exists in Discord.
                                  </p>
                                )}
                              </div>
                            );
                          }

                          if (Array.isArray(original) || (original !== null && typeof original === 'object')) {
                            const textVal = typeof val === 'string' ? val : '';
                            return (
                              <div key={key} className="flex flex-col gap-2 py-4 first:pt-2 last:pb-1">
                                <div className="flex items-center justify-between gap-2">
                                  <label
                                    htmlFor={`field-${key}`}
                                    className="text-sm text-[var(--ink-secondary)]"
                                  >
                                    {label}
                                    {isModified && (
                                      <span className="ml-2 text-xs text-[var(--accent)]">
                                        · Modified
                                      </span>
                                    )}
                                  </label>
                                  <button
                                    type="button"
                                    onClick={() => handleFormatJson(key)}
                                    className="cursor-pointer text-xs text-[var(--accent)] hover:underline"
                                  >
                                    Format JSON
                                  </button>
                                </div>
                                <textarea
                                  id={`field-${key}`}
                                  name={key}
                                  value={textVal}
                                  onChange={(e) => updateDraftField(key, e.target.value)}
                                  rows={4}
                                  spellCheck={false}
                                  aria-invalid={Boolean(errorMsg)}
                                  className={`font-mono-tabular min-h-28 w-full resize-y rounded-lg border bg-[#211c23] p-3 text-xs leading-relaxed text-[var(--ink)] ${
                                    errorMsg ? 'border-[var(--danger)]' : 'border-[var(--line-strong)]'
                                  }`}
                                />
                                {errorMsg && (
                                  <p role="alert" className="text-xs text-[var(--danger)]">
                                    {errorMsg}
                                  </p>
                                )}
                              </div>
                            );
                          }

                          if (key === 'moderate_newcomer_action') {
                            const currentVal = typeof val === 'string' && val ? val : 'jail';
                            return (
                              <div key={key} className="flex flex-col gap-2 py-4 first:pt-2 last:pb-1">
                                <label
                                  htmlFor={`field-${key}`}
                                  className="text-sm text-[var(--ink-secondary)]"
                                >
                                  {label}
                                  {isModified && (
                                    <span className="ml-2 text-xs text-[var(--accent)]">
                                      · Modified
                                    </span>
                                  )}
                                </label>
                                <select
                                  id={`field-${key}`}
                                  name={key}
                                  value={currentVal}
                                  onChange={(e) => updateDraftField(key, e.target.value)}
                                  className="min-h-11 w-full rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-3 py-2 text-sm text-[var(--ink)]"
                                >
                                  <option value="log">Log alert only</option>
                                  <option value="jail">Quarantine (Jail role)</option>
                                  <option value="kick">Kick from server</option>
                                  <option value="ban">Ban from server</option>
                                </select>
                              </div>
                            );
                          }

                          const isNumber = typeof original === 'number';
                          const textVal = typeof val === 'string' ? val : '';
                          return (
                            <div key={key} className="flex flex-col gap-2 py-4 first:pt-2 last:pb-1">
                              <label
                                htmlFor={`field-${key}`}
                                className="text-sm text-[var(--ink-secondary)]"
                              >
                                {label}
                                {isModified && (
                                  <span className="ml-2 text-xs text-[var(--accent)]">
                                    · Modified
                                  </span>
                                )}
                              </label>
                              <input
                                id={`field-${key}`}
                                name={key}
                                type={isNumber ? 'number' : 'text'}
                                step={isNumber ? 1 : undefined}
                                value={textVal}
                                onChange={(e) => updateDraftField(key, e.target.value)}
                                aria-invalid={Boolean(errorMsg)}
                                className={`min-h-11 w-full rounded-lg border bg-[#211c23] px-3 py-2 text-sm text-[var(--ink)] ${
                                  isNumber ? 'font-mono-tabular' : ''
                                } ${errorMsg ? 'border-[var(--danger)]' : 'border-[var(--line-strong)]'}`}
                              />
                              {errorMsg && (
                                <p role="alert" className="text-xs text-[var(--danger)]">
                                  {errorMsg}
                                </p>
                              )}
                            </div>
                          );
                        })}
                      </div>
                    </fieldset>
                  ))}
                </div>
              )}

              <div className="mt-8 flex flex-col justify-between gap-4 rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-5 sm:flex-row sm:items-center">
                <div className="space-y-1">
                  <p role="status" aria-live="polite" className="text-sm text-[var(--ink-secondary)]">
                    {saveNotice}
                  </p>
                  <p className="font-mono-tabular text-xs text-[var(--muted)]">
                    {patchInfo.changedKeys.length} / {MAX_SETTINGS_PATCH_KEYS} pending{' '}
                    {patchInfo.changedKeys.length === 1 ? 'change' : 'changes'}
                  </p>
                </div>

                <div className="flex flex-wrap items-center gap-3">
                  {isDirty && (
                    <button
                      type="button"
                      onClick={handleDiscardAll}
                      disabled={saving}
                      className="min-h-11 cursor-pointer rounded-xl border border-[var(--line-strong)] bg-[#211c23] px-4 py-2.5 text-sm font-medium text-[var(--ink)] transition-colors hover:bg-[#2a232d] disabled:opacity-50"
                    >
                      Discard
                    </button>
                  )}
                  <button
                    type="submit"
                    disabled={saving || loadingGuildDetail || !isDirty}
                    className="inline-flex min-h-12 cursor-pointer items-center justify-center gap-4 rounded-xl bg-[var(--accent)] px-6 py-3 text-sm font-semibold text-[var(--accent-ink)] transition-colors hover:bg-[var(--accent-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <span>{saving ? 'Saving…' : 'Save settings'}</span>
                    <ArrowUpRight className="h-4 w-4" aria-hidden="true" />
                  </button>
                </div>
              </div>
            </form>
          )}

          {guildData && (
            <section
              aria-labelledby="audit-log-heading"
              className="mt-10 rounded-2xl border border-[var(--line)] bg-[var(--surface)] p-6"
            >
              <div className="flex flex-wrap items-baseline justify-between gap-2 border-b border-[var(--line)] pb-4">
                <h2 id="audit-log-heading" className="font-display text-2xl font-medium text-[var(--ink)]">
                  Recent guard &amp; moderation log
                </h2>
                <span className="font-mono-tabular text-xs text-[var(--muted)]">
                  {auditLogs.length} {auditLogs.length === 1 ? 'event' : 'events'}
                </span>
              </div>

              {auditLogs.length === 0 ? (
                <p className="py-6 text-sm text-[var(--muted)]">
                  No moderation or anti-raid events recorded for {guildData.guild.name} yet.
                </p>
              ) : (
                <div className="overflow-x-auto">
                  <table className="w-full border-collapse text-left text-sm">
                    <thead>
                      <tr className="border-b border-[var(--line)] text-xs uppercase tracking-wider text-[var(--muted)]">
                        <th className="py-3 pr-4 font-medium">Action</th>
                        <th className="py-3 pr-4 font-medium">Target</th>
                        <th className="py-3 pr-4 font-medium">Moderator</th>
                        <th className="py-3 pr-4 font-medium">Reason</th>
                        <th className="py-3 text-right font-medium">Date</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-[var(--line)]">
                      {auditLogs.map((entry) => (
                        <tr key={entry.id} className="hover:bg-white/[0.02]">
                          <td className="font-mono-tabular py-3 pr-4 text-xs text-[var(--accent)]">
                            {entry.action}
                          </td>
                          <td className="py-3 pr-4 text-[var(--ink)]">{entry.target_name}</td>
                          <td className="py-3 pr-4 text-[var(--ink-secondary)]">{entry.actor_name}</td>
                          <td className="py-3 pr-4 text-[var(--muted)]">{entry.reason}</td>
                          <td className="font-mono-tabular py-3 text-right text-xs text-[var(--muted)]">
                            {new Date(entry.created_at).toLocaleDateString('en-US', {
                              month: 'short',
                              day: 'numeric',
                            })}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </section>
          )}
        </section>
      )}

      <ConfirmDialog
        open={Boolean(pendingAction)}
        title="Discard unsaved changes?"
        message={`You have ${patchInfo.changedKeys.length} unsaved ${
          patchInfo.changedKeys.length === 1 ? 'setting' : 'settings'
        }. Continuing will discard those edits.`}
        confirmLabel="Discard and continue"
        onConfirm={handleConfirmDiscard}
        onCancel={() => setPendingAction(null)}
      />
    </main>
  );
};
