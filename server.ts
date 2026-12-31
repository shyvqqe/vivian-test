import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import express from 'express';
import type {
  AuditLogEntry,
  GameKind,
  GameMediaReaction,
  GamesStateResponse,
  GuildPayload,
  GuildSettings,
  GuildSummary,
  LoopMode,
  MusicState,
  MusicTrack,
  PublicProfileData,
  UserInfoDossier,
  UserInfoGroupEntry,
} from './src/types/vivian.ts';
import {
  buildDiscordSensorUrl,
  detectMusicPlatform,
  DISCORD_SENSOR_ORIGIN,
  extractSnowflakeInput,
  isValidSnowflake,
  MAX_SETTINGS_PATCH_KEYS,
  sanitizeAvatarUrl,
  sanitizeMediaUrl,
} from './src/lib/vivian.ts';

const PORT = Number(process.env.PORT || 3000);
const IS_PROD = process.env.NODE_ENV === 'production';
const DATA_DIR = path.resolve(process.cwd(), 'data');
const STATE_FILE = path.join(DATA_DIR, 'vivian_web_state.json');
const SESSION_TTL_MS = 7 * 24 * 60 * 60 * 1000;
const OAUTH_STATE_TTL_MS = 10 * 60 * 1000;
const MAX_SESSIONS = 2000;
const MAX_QUEUE_TRACKS = 100;
const SESSION_SECRET = process.env.SESSION_SECRET || crypto.randomBytes(32).toString('hex');

interface SessionRecord {
  id: string;
  csrf: string;
  authenticated: boolean;
  expiresAt: number;
  accessToken?: string;
  manageableGuildIds?: string[];
  user: {
    id: string;
    username: string;
    display_name: string;
  };
}

interface PersistedWebState {
  guilds: Record<string, GuildPayload>;
  music: Record<string, MusicState>;
  auditLogs: Record<string, AuditLogEntry[]>;
  publicProfiles: Record<string, PublicProfileData>;
  games: GamesStateResponse;
}

const sessions = new Map<string, SessionRecord>();

function pruneExpiredSessions(now = Date.now()) {
  for (const [id, record] of sessions.entries()) {
    if (record.expiresAt <= now) {
      sessions.delete(id);
    }
  }
  while (sessions.size >= MAX_SESSIONS) {
    const oldestKey = sessions.keys().next().value;
    if (!oldestKey) break;
    sessions.delete(oldestKey);
  }
}

function parseCookies(header: string | undefined): Record<string, string> {
  const result: Record<string, string> = {};
  if (!header) return result;
  for (const part of header.split(';')) {
    const eq = part.indexOf('=');
    if (eq === -1) continue;
    const key = part.slice(0, eq).trim();
    if (!key) continue;
    const rawVal = part.slice(eq + 1).trim();
    try {
      result[key] = decodeURIComponent(rawVal);
    } catch {
      // Ignore malformed percent-encoding instead of throwing URIError.
    }
  }
  return result;
}

function isHttpsRequest(req: express.Request): boolean {
  const forwardedProto = req.headers['x-forwarded-proto'];
  return (
    req.secure ||
    (typeof forwardedProto === 'string' && forwardedProto.split(',')[0].trim() === 'https')
  );
}

function resolveSafeRedirectUri(req: express.Request): string {
  const configured = process.env.DISCORD_REDIRECT_URI?.trim();
  if (configured) return configured;
  const rawHost = (req.get('host') || '').split(',')[0].trim();
  const safeHost = /^[a-zA-Z0-9.-]+(?::\d{1,5})?$/.test(rawHost)
    ? rawHost
    : `localhost:${PORT}`;
  const proto = isHttpsRequest(req) ? 'https' : 'http';
  return `${proto}://${safeHost}/auth/callback`;
}

function formatCookie(req: express.Request, name: string, value: string, maxAgeSeconds?: number): string {
  const parts = [`${name}=${encodeURIComponent(value)}`, 'Path=/', 'HttpOnly'];
  if (isHttpsRequest(req)) {
    parts.push('SameSite=None', 'Secure', 'Partitioned');
  } else {
    parts.push('SameSite=Lax');
  }
  if (typeof maxAgeSeconds === 'number') {
    parts.push(`Max-Age=${maxAgeSeconds}`);
  }
  return parts.join('; ');
}

function getSession(req: express.Request): SessionRecord | null {
  const cookies = parseCookies(req.headers.cookie);
  const sid = cookies['vivian_sid'];
  if (!sid) return null;
  const record = sessions.get(sid);
  if (!record) return null;
  if (record.expiresAt <= Date.now()) {
    sessions.delete(sid);
    return null;
  }
  return record;
}

function createAuthenticatedSession(
  req: express.Request,
  res: express.Response,
  user: SessionRecord['user'],
  accessToken?: string,
  manageableGuildIds?: string[],
): SessionRecord {
  const existing = getSession(req);
  if (existing) {
    sessions.delete(existing.id);
  }
  pruneExpiredSessions();
  const newId = crypto.randomUUID();
  const record: SessionRecord = {
    id: newId,
    csrf: crypto.randomBytes(24).toString('hex'),
    authenticated: true,
    expiresAt: Date.now() + SESSION_TTL_MS,
    accessToken,
    manageableGuildIds,
    user,
  };
  sessions.set(newId, record);
  res.setHeader('Set-Cookie', formatCookie(req, 'vivian_sid', newId, SESSION_TTL_MS / 1000));
  return record;
}

function constantTimeEqual(a: string, b: string): boolean {
  const bufA = Buffer.from(a, 'utf8');
  const bufB = Buffer.from(b, 'utf8');
  if (bufA.length !== bufB.length) return false;
  return crypto.timingSafeEqual(bufA, bufB);
}

function signValue(data: string): string {
  return crypto.createHmac('sha256', SESSION_SECRET).update(data).digest('hex');
}

function verifySignedValue(combined: string): string | null {
  const dot = combined.lastIndexOf('.');
  if (dot <= 0) return null;
  const data = combined.slice(0, dot);
  const sig = combined.slice(dot + 1);
  const expected = signValue(data);
  return constantTimeEqual(sig, expected) ? data : null;
}

function verifySameOrigin(req: express.Request): boolean {
  const hostHeader = req.headers['x-forwarded-host'] ?? req.headers.host;
  const expectedHost = Array.isArray(hostHeader) ? hostHeader[0] : hostHeader;
  if (!expectedHost) return false;
  const normalizedExpected = expectedHost.split(',')[0].trim().toLowerCase();

  const origin = req.headers.origin;
  if (origin) {
    try {
      const parsed = new URL(origin);
      return parsed.host.toLowerCase() === normalizedExpected;
    } catch {
      return false;
    }
  }

  const referer = req.headers.referer;
  if (referer) {
    try {
      const parsed = new URL(referer);
      return parsed.host.toLowerCase() === normalizedExpected;
    } catch {
      return false;
    }
  }

  // Allow non-browser same-origin API callers without Origin/Referer when CSRF token is checked.
  return true;
}

function requireAuthAndCsrf(req: express.Request, res: express.Response): SessionRecord | null {
  if (!verifySameOrigin(req)) {
    res.status(403).json({ error: 'Cross-origin request rejected.' });
    return null;
  }
  const session = getSession(req);
  if (!session || !session.authenticated) {
    res.status(401).json({ error: 'Discord sign-in required.' });
    return null;
  }
  const token = req.header('X-CSRF-Token');
  if (!token || !constantTimeEqual(token, session.csrf)) {
    res.status(403).json({ error: 'Security check failed (invalid CSRF token). Reload and try again.' });
    return null;
  }
  return session;
}

function userCanManageGuild(session: SessionRecord, guildId: string): boolean {
  if (!guildsStore.has(guildId)) return false;
  if (!session.manageableGuildIds) return true;
  return session.manageableGuildIds.includes(guildId);
}

function isBlockedInternalHostname(hostname: string): boolean {
  const h = hostname.trim().toLowerCase().replace(/^\[|\]$/g, '');
  if (!h || h === 'localhost' || h.endsWith('.localhost') || h.endsWith('.local')) {
    return true;
  }
  if (h === '::1' || h === '::' || h.startsWith('fc') || h.startsWith('fd') || h.startsWith('fe80')) {
    return true;
  }
  const ipv4 = h.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (ipv4) {
    const [a, b] = [Number(ipv4[1]), Number(ipv4[2])];
    if (
      a === 0 ||
      a === 10 ||
      a === 127 ||
      (a === 169 && b === 254) ||
      (a === 172 && b >= 16 && b <= 31) ||
      (a === 192 && b === 168) ||
      (a === 100 && b >= 64 && b <= 127)
    ) {
      return true;
    }
  }
  return false;
}

function validateSafeExternalHttpUrl(raw: string): URL | null {
  try {
    const parsed = new URL(raw);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      return null;
    }
    if (parsed.username || parsed.password) {
      return null;
    }
    if (isBlockedInternalHostname(parsed.hostname)) {
      return null;
    }
    return parsed;
  } catch {
    return null;
  }
}

interface DiscordSensorLookupResult {
  sensor_url: string;
  sensor_status: 'synced' | 'challenge' | 'unavailable';
  sensor_status_text: string;
  sensor_checked_at: string;
  name?: string;
  handle?: string;
  bio?: string;
  groups_total?: number;
  total_messages?: number;
  group_messages?: number;
  name_changes?: number;
  handle_changes?: number;
  public_groups: UserInfoGroupEntry[];
}

const SENSOR_CACHE_TTL_MS = 60 * 1000;
const SENSOR_MAX_BYTES = 256 * 1024;
const sensorCache = new Map<string, { expiresAt: number; result: DiscordSensorLookupResult }>();

function cleanPlainSensorText(raw: unknown, maxLen = 180): string {
  if (typeof raw !== 'string') return '';
  return raw
    .replace(/<[^>]*>/g, ' ')
    .replace(/[\u0000-\u001F\u007F]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, maxLen);
}

async function readBoundedText(response: Response, maxBytes: number): Promise<string> {
  if (!response.body) return '';
  const reader = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (!value) continue;
      const remaining = maxBytes - total;
      if (remaining <= 0) break;
      if (value.byteLength > remaining) {
        chunks.push(value.subarray(0, remaining));
        total += remaining;
        break;
      }
      chunks.push(value);
      total += value.byteLength;
    }
  } finally {
    await reader.cancel().catch(() => {});
  }
  return Buffer.concat(chunks.map((c) => Buffer.from(c))).toString('utf8');
}

function extractSensorJsonPayload(rawBody: string): Record<string, unknown> | null {
  const trimmed = rawBody.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(trimmed) as unknown;
      if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
        return parsed as Record<string, unknown>;
      }
    } catch {
      return null;
    }
  }
  const nextDataMatch = trimmed.match(
    /<script[^>]+id="__NEXT_DATA__"[^>]*>([\s\S]*?)<\/script>/i,
  );
  if (nextDataMatch?.[1]) {
    try {
      const nextJson = JSON.parse(nextDataMatch[1]) as {
        props?: { pageProps?: Record<string, unknown> };
      };
      const pageProps = nextJson?.props?.pageProps;
      if (pageProps && typeof pageProps === 'object') {
        return (
          (pageProps.user as Record<string, unknown> | undefined) ??
          (pageProps.profile as Record<string, unknown> | undefined) ??
          pageProps
        );
      }
    } catch {
      return null;
    }
  }
  return null;
}

function parseSensorGroups(payload: Record<string, unknown>, memberId: string): UserInfoGroupEntry[] {
  const rawList =
    (Array.isArray(payload.public_groups) && payload.public_groups) ||
    (Array.isArray(payload.groups) && payload.groups) ||
    (Array.isArray(payload.guilds) && payload.guilds) ||
    (Array.isArray(payload.servers) && payload.servers) ||
    [];
  const out: UserInfoGroupEntry[] = [];
  const seen = new Set<string>();
  for (const item of rawList.slice(0, 25)) {
    if (typeof item === 'string') {
      const name = cleanPlainSensorText(item, 80);
      if (name && !seen.has(name.toLowerCase())) {
        seen.add(name.toLowerCase());
        out.push({
          guild_id: `sensor:${out.length + 1}`,
          guild_name: name,
          member_id: memberId,
          source: 'discord-sensor.com',
        });
      }
      continue;
    }
    if (item && typeof item === 'object') {
      const rec = item as Record<string, unknown>;
      const rawId = String(rec.guild_id ?? rec.id ?? '').trim();
      const gid = isValidSnowflake(rawId) ? rawId : `sensor:${out.length + 1}`;
      const gname = cleanPlainSensorText(rec.guild_name ?? rec.name ?? rec.title, 80);
      if (gname && !seen.has(gname.toLowerCase())) {
        seen.add(gname.toLowerCase());
        out.push({
          guild_id: gid,
          guild_name: gname,
          member_id: memberId,
          source: 'discord-sensor.com',
        });
      }
    }
  }
  return out;
}

async function fetchDiscordSensorDossier(rawId: string): Promise<DiscordSensorLookupResult> {
  const sensorUrl = buildDiscordSensorUrl(rawId) ?? `${DISCORD_SENSOR_ORIGIN}/`;
  const checkedAt = new Date().toISOString();
  if (!isValidSnowflake(rawId)) {
    return {
      sensor_url: sensorUrl,
      sensor_status: 'unavailable',
      sensor_status_text: 'Требуется корректный числовой Discord ID.',
      sensor_checked_at: checkedAt,
      public_groups: [],
    };
  }

  const cached = sensorCache.get(rawId);
  if (cached && cached.expiresAt > Date.now()) {
    return cached.result;
  }

  const candidateEndpoints = [
    `${DISCORD_SENSOR_ORIGIN}/users/${rawId}`,
    `${DISCORD_SENSOR_ORIGIN}/user/${rawId}`,
    `${DISCORD_SENSOR_ORIGIN}/api/users/${rawId}`,
  ];
  let sawChallenge = false;

  for (const endpoint of candidateEndpoints) {
    try {
      const headers: Record<string, string> = {
        Accept: 'application/json, text/html;q=0.9',
        'Accept-Language': 'ru-RU,ru;q=0.9,en;q=0.8',
        Referer: `${DISCORD_SENSOR_ORIGIN}/`,
        'User-Agent':
          'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36',
      };
      const res = await fetch(endpoint, {
        method: 'GET',
        redirect: 'manual',
        signal: AbortSignal.timeout(3500),
        headers,
      });

      if (res.status === 403 || res.headers.get('cf-mitigated') === 'challenge') {
        sawChallenge = true;
        continue;
      }
      if (!res.ok) {
        continue;
      }

      const body = await readBoundedText(res, SENSOR_MAX_BYTES);
      if (/just a moment|cf_chl_opt/i.test(body)) {
        sawChallenge = true;
        continue;
      }

      const payload = extractSensorJsonPayload(body);
      if (payload) {
        const parsedGroups = parseSensorGroups(payload, rawId);
        const result: DiscordSensorLookupResult = {
          sensor_url: sensorUrl,
          sensor_status: 'synced',
          sensor_status_text: 'Данные получены с discord-sensor.com по ID.',
          sensor_checked_at: checkedAt,
          name: cleanPlainSensorText(payload.display_name ?? payload.name ?? payload.global_name, 64) || undefined,
          handle: cleanPlainSensorText(payload.username ?? payload.handle, 32) || undefined,
          bio: cleanPlainSensorText(payload.bio ?? payload.about ?? payload.status, 200) || undefined,
          groups_total: Number.isFinite(Number(payload.groups_total ?? payload.guilds_count))
            ? Math.max(0, Math.floor(Number(payload.groups_total ?? payload.guilds_count)))
            : undefined,
          total_messages: Number.isFinite(Number(payload.total_messages ?? payload.messages))
            ? Math.max(0, Math.floor(Number(payload.total_messages ?? payload.messages)))
            : undefined,
          group_messages: Number.isFinite(Number(payload.group_messages))
            ? Math.max(0, Math.floor(Number(payload.group_messages)))
            : undefined,
          name_changes: Number.isFinite(Number(payload.name_changes))
            ? Math.max(0, Math.floor(Number(payload.name_changes)))
            : undefined,
          handle_changes: Number.isFinite(Number(payload.handle_changes))
            ? Math.max(0, Math.floor(Number(payload.handle_changes)))
            : undefined,
          public_groups: parsedGroups,
        };
        if (sensorCache.size >= 500) {
          const oldest = sensorCache.keys().next().value;
          if (oldest) sensorCache.delete(oldest);
        }
        sensorCache.set(rawId, { expiresAt: Date.now() + SENSOR_CACHE_TTL_MS, result });
        return result;
      }
    } catch {
      // Timeout or network error — try next endpoint or return graceful fallback.
    }
  }

  const fallback: DiscordSensorLookupResult = {
    sensor_url: sensorUrl,
    sensor_status: sawChallenge ? 'challenge' : 'unavailable',
    sensor_status_text: sawChallenge
      ? 'ID отправлен на discord-sensor.com (без API-ключа) — откройте ссылку рядом, если требуется браузерная проверка сайта.'
      : 'ID отправлен на discord-sensor.com (без API-ключа) — показаны доступные данные Vivian.',
    sensor_checked_at: checkedAt,
    public_groups: [],
  };
  sensorCache.set(rawId, { expiresAt: Date.now() + 20_000, result: fallback });
  return fallback;
}

async function fetchDiscordPublicUserMeta(
  rawId: string,
): Promise<{ name?: string; handle?: string; avatar_url?: string } | null> {
  if (!isValidSnowflake(rawId)) return null;
  const botToken = process.env.DISCORD_TOKEN?.trim();
  if (!botToken) return null;
  try {
    const res = await fetch(`https://discord.com/api/v10/users/${rawId}`, {
      method: 'GET',
      redirect: 'manual',
      signal: AbortSignal.timeout(2500),
      headers: {
        Authorization: `Bot ${botToken}`,
        Accept: 'application/json',
      },
    });
    if (!res.ok) return null;
    const data = (await res.json()) as {
      id?: string;
      username?: string;
      global_name?: string | null;
      avatar?: string | null;
    };
    const avatarHash = typeof data.avatar === 'string' && /^[a-zA-Z0-9_]+$/.test(data.avatar) ? data.avatar : null;
    const avatarExt = avatarHash?.startsWith('a_') ? 'gif' : 'png';
    return {
      name: cleanPlainSensorText(data.global_name || data.username, 64) || undefined,
      handle: cleanPlainSensorText(data.username, 32) || undefined,
      avatar_url: avatarHash ? `https://cdn.discordapp.com/avatars/${rawId}/${avatarHash}.${avatarExt}?size=256` : undefined,
    };
  } catch {
    return null;
  }
}

function createInitialGuilds(): Record<string, GuildPayload> {
  return {
    '108492019482710016': {
      guild: {
        id: '108492019482710016',
        name: 'Nocturne Atelier',
        member_count: 1482,
      },
      stats: {
        messages: 842910,
        tracked_members: 1124,
        commands: 39412,
      },
      roles: [
        { id: '4001', name: 'Curator', managed: false },
        { id: '4002', name: 'Moderator', managed: false },
        { id: '4003', name: 'Night Owl', managed: false },
        { id: '4004', name: 'Supporter', managed: false },
        { id: '4005', name: 'Quiet Room', managed: false },
        { id: '4006', name: 'Vivian Bot', managed: true },
      ],
      channels: [
        { id: '5001', name: 'lounge', kind: 'text' },
        { id: '5002', name: 'introductions', kind: 'text' },
        { id: '5003', name: 'mod-log', kind: 'text' },
        { id: '5004', name: 'bot-commands', kind: 'text' },
        { id: '5005', name: 'showcase', kind: 'text' },
        { id: '5101', name: 'Listening Room', kind: 'voice' },
        { id: '5102', name: 'Late Night Radio', kind: 'voice' },
      ],
      settings: {
        leveling_enabled: true,
        public_profiles_enabled: true,
        music_queue_enabled: true,
        welcome_enabled: true,
        ai_assistant_enabled: true,
        welcome_channel_id: '5002',
        log_channel_id: '5003',
        level_up_channel_id: '5001',
        allowed_command_channel_ids: ['5004', '5001'],
        staff_role_ids: ['4001', '4002'],
        auto_role_ids: ['4003'],
        voice_lobby_channel_id: '5101',
        moderate_links_enabled: true,
        moderate_spam_enabled: true,
        moderate_antiraid_enabled: true,
        antiraid_join_threshold: 8,
        jail_role_id: '4005',
        jail_duration_minutes: 30,
        currency_name: 'Stardust',
        daily_reward_amount: 120,
        xp_cooldown_seconds: 45,
        season_style: 'Warm Obsidian',
        daily_reset_hour: 4,
        quiet_hours: {
          enabled: true,
          start_hour: 23,
          end_hour: 7,
        },
        blocked_domains: ['bit.ly', 'tinyurl.com'],
      },
    },
    '209184720194810240': {
      guild: {
        id: '209184720194810240',
        name: 'Velvet & Vinyl',
        member_count: 634,
      },
      stats: {
        messages: 219405,
        tracked_members: 498,
        commands: 18930,
      },
      roles: [
        { id: '6001', name: 'Host', managed: false },
        { id: '6002', name: 'Selector', managed: false },
        { id: '6003', name: 'Muted', managed: false },
        { id: '6004', name: 'Vivian', managed: true },
      ],
      channels: [
        { id: '7001', name: 'listening-notes', kind: 'text' },
        { id: '7002', name: 'arrivals', kind: 'text' },
        { id: '7003', name: 'audit-log', kind: 'text' },
        { id: '7101', name: 'Turntable A', kind: 'voice' },
        { id: '7102', name: 'Turntable B', kind: 'voice' },
      ],
      settings: {
        leveling_enabled: true,
        public_profiles_enabled: true,
        music_queue_enabled: true,
        welcome_enabled: false,
        ai_assistant_enabled: true,
        welcome_channel_id: '7002',
        log_channel_id: '7003',
        level_up_channel_id: '7001',
        allowed_command_channel_ids: ['7001'],
        staff_role_ids: ['6001'],
        auto_role_ids: ['6002'],
        voice_lobby_channel_id: '7101',
        moderate_links_enabled: false,
        moderate_spam_enabled: true,
        moderate_antiraid_enabled: true,
        antiraid_join_threshold: 6,
        jail_role_id: '6003',
        jail_duration_minutes: 15,
        currency_name: 'Pressings',
        daily_reward_amount: 85,
        xp_cooldown_seconds: 60,
        season_style: 'Dusty Lavender',
        daily_reset_hour: 0,
        quiet_hours: {
          enabled: false,
          start_hour: 1,
          end_hour: 6,
        },
        blocked_domains: [],
      },
    },
    '310482910482910464': {
      guild: {
        id: '310482910482910464',
        name: 'Quiet Study Hall',
        member_count: 312,
      },
      stats: {
        messages: 94112,
        tracked_members: 274,
        commands: 6240,
      },
      roles: [
        { id: '8001', name: 'Proctor', managed: false },
        { id: '8002', name: 'Scholar', managed: false },
        { id: '8003', name: 'Timeout', managed: false },
      ],
      channels: [
        { id: '9001', name: 'desk', kind: 'text' },
        { id: '9002', name: 'check-in', kind: 'text' },
        { id: '9003', name: 'reports', kind: 'text' },
        { id: '9101', name: 'Silent Focus', kind: 'voice' },
      ],
      settings: {
        leveling_enabled: true,
        public_profiles_enabled: false,
        music_queue_enabled: false,
        welcome_enabled: true,
        ai_assistant_enabled: false,
        welcome_channel_id: '9002',
        log_channel_id: '9003',
        level_up_channel_id: '9001',
        allowed_command_channel_ids: ['9001'],
        staff_role_ids: ['8001'],
        auto_role_ids: ['8002'],
        voice_lobby_channel_id: '9101',
        moderate_links_enabled: true,
        moderate_spam_enabled: true,
        moderate_antiraid_enabled: true,
        antiraid_join_threshold: 5,
        jail_role_id: '8003',
        jail_duration_minutes: 60,
        currency_name: 'Tokens',
        daily_reward_amount: 50,
        xp_cooldown_seconds: 90,
        season_style: 'Parchment Dark',
        daily_reset_hour: 5,
        quiet_hours: {
          enabled: true,
          start_hour: 22,
          end_hour: 8,
        },
        blocked_domains: ['discord.gg'],
      },
    },
  };
}

function createInitialMusic(): Record<string, MusicState> {
  return {
    '108492019482710016': {
      guild_id: '108492019482710016',
      voice_channel_name: 'Listening Room',
      is_playing: true,
      is_paused: false,
      stay_247: true,
      volume: 85,
      loop_mode: 'queue',
      current: {
        id: 'trk-1',
        title: 'Green (Wet Land, 1993)',
        artist: 'Hiroshi Yoshimura',
        source_url: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
        source_platform: 'YouTube',
        duration_seconds: 264,
        requested_by: 'Elena Rostova',
      },
      queue: [
        {
          id: 'trk-2',
          title: 'Midnight Tape Loop II',
          artist: 'Marcus Vance',
          source_url: 'https://soundcloud.com/marcus/tape-loop-ii',
          source_platform: 'SoundCloud',
          duration_seconds: 212,
          requested_by: 'Marcus Vance',
        },
        {
          id: 'trk-3',
          title: 'Nocturne in E-flat',
          artist: 'Yandex Music Session',
          source_url: 'https://music.yandex.ru/album/100/track/200',
          source_platform: 'Yandex Music',
          duration_seconds: 248,
          requested_by: 'Soren Lindqvist',
        },
      ],
    },
    '209184720194810240': {
      guild_id: '209184720194810240',
      voice_channel_name: 'Turntable A',
      is_playing: true,
      is_paused: false,
      stay_247: false,
      volume: 90,
      loop_mode: 'off',
      current: {
        id: 'trk-4',
        title: 'Scenery (1976 Pressing)',
        artist: 'Ryo Fukui',
        source_url: 'https://open.spotify.com/track/scenery',
        source_platform: 'Spotify',
        duration_seconds: 318,
        requested_by: 'Elena Rostova',
      },
      queue: [],
    },
  };
}

function createInitialLogs(): Record<string, AuditLogEntry[]> {
  return {
    '108492019482710016': [
      {
        id: 'log-1',
        action: 'antiraid_quarantine',
        actor_name: 'Vivian Guard',
        target_name: 'fresh_account_881',
        reason: 'Join burst (9 joins in 15s)',
        created_at: '2026-12-12T17:42:00Z',
      },
      {
        id: 'log-2',
        action: 'blocked_link_removed',
        actor_name: 'Vivian Automod',
        target_name: 'promo_bot_4',
        reason: 'Matched blocked domain bit.ly',
        created_at: '2026-12-12T16:15:00Z',
      },
      {
        id: 'log-3',
        action: 'jail',
        actor_name: 'Elena Rostova',
        target_name: 'noisy_guest',
        reason: '30m quarantine for channel spam',
        created_at: '2026-12-12T13:04:00Z',
      },
    ],
  };
}

function createInitialProfiles(): Record<string, PublicProfileData> {
  return {
    '108492019482710016:90128471928371001': {
      id: '90128471928371001',
      display_name: 'Elena Rostova',
      handle: 'elena.r',
      avatar_url: '/src/assets/images/avatar_member_elena_1797099015516.jpg',
      guild: { id: '108492019482710016', name: 'Nocturne Atelier' },
      mood: 'амнезия',
      status_text: 'Archiving ambient vinyl sets and tending the night lounge.',
      pinned_track: { artist: 'huzzy b', title: 'любовь / война' },
      registered_at: '2023-05-14T10:00:00Z',
      name_changes: 2,
      handle_changes: 1,
      level: 24,
      messages: 18420,
      total_xp: 64890,
      friend_count: 14,
      xp_into: 490,
      xp_required: 600,
      badges: ['Founding Curator', '1,000+ Hours in Voice', 'Night Owl'],
      economy: {
        badges: ['Night Owl', 'First Season Patron'],
        balance: 4820,
        currency_name: 'Stardust',
      },
      relationship: { id: '90128471928371002', display_name: 'Marcus Vance', handle: 'marcus.v' },
      friends: [
        { id: '90128471928371002', display_name: 'Marcus Vance', handle: 'marcus.v' },
        { id: '90128471928371003', display_name: 'Soren Lindqvist', handle: 'soren.l' },
      ],
      wall: [
        {
          id: 'w1',
          author: { id: '90128471928371002', display_name: 'Marcus Vance', handle: 'marcus.v' },
          text: 'Left the new tape loop recordings in #showcase.\nLet me know if the track order flows better for tonight.',
          likes: 9,
          liked_by: [],
          created_at: '2026-12-11T21:14:00Z',
          comments: [
            {
              id: 'c1',
              author: { id: '90128471928371001', display_name: 'Elena Rostova', handle: 'elena.r' },
              text: 'Side B transitions are spotless. Queued it for 23:00.',
              created_at: '2026-12-11T21:29:00Z',
            },
          ],
        },
        {
          id: 'w2',
          author: { id: '90128471928371003', display_name: 'Soren Lindqvist', handle: 'soren.l' },
          text: 'Thanks for updating the quiet hours schedule before finals week!',
          likes: 4,
          liked_by: [],
          created_at: '2026-12-09T14:05:00Z',
        },
      ],
    },
    '108492019482710016:90128471928371002': {
      id: '90128471928371002',
      display_name: 'Marcus Vance',
      handle: 'marcus.v',
      avatar_url: '/src/assets/images/avatar_member_marcus_1797099017008.jpg',
      guild: { id: '108492019482710016', name: 'Nocturne Atelier' },
      mood: 'focused',
      status_text: 'Mastering reel-to-reel loops & documenting analog synths.',
      pinned_track: { artist: 'Hiroshi Yoshimura', title: 'Wet Land' },
      registered_at: '2024-01-18T14:30:00Z',
      name_changes: 1,
      handle_changes: 0,
      level: 19,
      messages: 11204,
      total_xp: 41320,
      friend_count: 11,
      xp_into: 310,
      xp_required: 500,
      badges: ['Tape Archivist', 'Moderator'],
      economy: {
        badges: ['First Season Patron'],
        balance: 2190,
        currency_name: 'Stardust',
      },
      relationship: { id: '90128471928371001', display_name: 'Elena Rostova', handle: 'elena.r' },
      friends: [
        { id: '90128471928371001', display_name: 'Elena Rostova', handle: 'elena.r' },
        { id: '90128471928371003', display_name: 'Soren Lindqvist', handle: 'soren.l' },
      ],
      wall: [
        {
          id: 'w3',
          author: { id: '90128471928371001', display_name: 'Elena Rostova', handle: 'elena.r' },
          text: 'Sunday listening session starts an hour earlier this week.',
          likes: 6,
          liked_by: [],
          created_at: '2026-12-10T18:40:00Z',
        },
      ],
    },
    '108492019482710016:90128471928371003': {
      id: '90128471928371003',
      display_name: 'Soren Lindqvist',
      handle: 'soren.l',
      avatar_url: '/src/assets/images/avatar_member_soren_1797099016288.jpg',
      guild: { id: '108492019482710016', name: 'Nocturne Atelier' },
      mood: 'listening',
      status_text: 'Late winter sketchbook & warm espresso.',
      pinned_track: { artist: 'Ryo Fukui', title: 'Scenery' },
      registered_at: '2024-08-03T09:15:00Z',
      name_changes: 0,
      handle_changes: 1,
      level: 15,
      messages: 6830,
      total_xp: 27400,
      friend_count: 8,
      xp_into: 185,
      xp_required: 400,
      badges: ['Illustrator', 'Night Owl'],
      economy: {
        badges: ['Sketchbook Streak'],
        balance: 1540,
        currency_name: 'Stardust',
      },
      relationship: null,
      friends: [
        { id: '90128471928371001', display_name: 'Elena Rostova', handle: 'elena.r' },
        { id: '90128471928371002', display_name: 'Marcus Vance', handle: 'marcus.v' },
      ],
      wall: [],
    },
    '209184720194810240:90128471928371001': {
      id: '90128471928371001',
      display_name: 'Elena Rostova',
      handle: 'elena.r',
      avatar_url: '/src/assets/images/avatar_member_elena_1797099015516.jpg',
      guild: { id: '209184720194810240', name: 'Velvet & Vinyl' },
      mood: 'crate digging',
      status_text: '70s Japanese jazz pressings and quiet Sundays.',
      pinned_track: { artist: 'Casiopea', title: 'Mint Jams' },
      registered_at: '2023-05-14T10:00:00Z',
      name_changes: 1,
      handle_changes: 0,
      level: 12,
      messages: 3420,
      total_xp: 16210,
      friend_count: 6,
      xp_into: 260,
      xp_required: 350,
      badges: ['Selector', 'Vinyl Collector'],
      economy: {
        badges: ['First Pressing'],
        balance: 960,
        currency_name: 'Pressings',
      },
      relationship: null,
      friends: [{ id: '90128471928371002', display_name: 'Marcus Vance', handle: 'marcus.v' }],
      wall: [
        {
          id: 'w4',
          author: { id: '90128471928371002', display_name: 'Marcus Vance', handle: 'marcus.v' },
          text: 'That Hiroshi Yoshimura reissue sounds unreal on Turntable A.',
          likes: 5,
          liked_by: [],
          created_at: '2026-12-08T19:22:00Z',
        },
      ],
    },
    '310482910482910464:8852533129': {
      id: '8852533129',
      display_name: 'youki',
      handle: 'youki',
      avatar_url: null,
      guild: { id: '310482910482910464', name: 'Quiet Study Hall' },
      mood: null,
      status_text: 'остыла кровь снаружи, слизывай и чувствуй || @stopvamp',
      pinned_track: { artist: 'stopvamp', title: 'nocturne' },
      registered_at: '2023-11-10T12:00:00Z',
      name_changes: 3,
      handle_changes: 0,
      level: 1,
      messages: 1,
      total_xp: 20,
      friend_count: 0,
      xp_into: 20,
      xp_required: 150,
      badges: [],
      friends: [],
      wall: [],
    },
  };
}

function createInitialGamesState(): GamesStateResponse {
  return {
    records: {
      chess: { wins: 6, losses: 2, draws: 1 },
      checkers: { wins: 9, losses: 3, draws: 0 },
      connect4: { wins: 12, losses: 4, draws: 2 },
      tictactoe: { wins: 14, losses: 1, draws: 5 },
    },
    media_feed: [
      {
        id: 'gm-1',
        title: 'Шах и мат · Ночной салют',
        kind: 'preset',
        preset_id: 'checkmate-spark',
        author_name: 'Vivian Arena',
        game_kind: 'chess',
        created_at: '2026-12-12T20:15:00Z',
      },
      {
        id: 'gm-2',
        title: 'Дамка в атаке · Synth Loop',
        kind: 'preset',
        preset_id: 'neon-crown',
        author_name: 'Elena Rostova',
        game_kind: 'checkers',
        created_at: '2026-12-12T20:08:00Z',
      },
      {
        id: 'gm-3',
        title: 'GG Wave · Vinyl Glow',
        kind: 'preset',
        preset_id: 'vinyl-gg',
        author_name: 'Marcus Vance',
        game_kind: 'connect4',
        created_at: '2026-12-12T19:50:00Z',
      },
    ],
  };
}

function loadState(): PersistedWebState {
  try {
    fs.mkdirSync(DATA_DIR, { recursive: true });
    if (fs.existsSync(STATE_FILE)) {
      const parsed = JSON.parse(fs.readFileSync(STATE_FILE, 'utf8')) as Partial<PersistedWebState>;
      const guilds = parsed.guilds ?? createInitialGuilds();
      const defaults = createInitialGuilds();
      for (const [gid, defGuild] of Object.entries(defaults)) {
        if (guilds[gid]) {
          guilds[gid].settings = { ...defGuild.settings, ...guilds[gid].settings };
        } else {
          guilds[gid] = defGuild;
        }
      }
      const profiles = parsed.publicProfiles ?? createInitialProfiles();
      const defaultProfiles = createInitialProfiles();
      for (const [key, defProfile] of Object.entries(defaultProfiles)) {
        if (profiles[key]) {
          profiles[key] = { ...defProfile, ...profiles[key] };
        } else {
          profiles[key] = defProfile;
        }
      }
      return {
        guilds,
        music: parsed.music ?? createInitialMusic(),
        auditLogs: parsed.auditLogs ?? createInitialLogs(),
        publicProfiles: profiles,
        games: parsed.games ?? createInitialGamesState(),
      };
    }
  } catch {
    // Fall back to default seed state if persisted file is unreadable or malformed.
  }
  return {
    guilds: createInitialGuilds(),
    music: createInitialMusic(),
    auditLogs: createInitialLogs(),
    publicProfiles: createInitialProfiles(),
    games: createInitialGamesState(),
  };
}

const persisted = loadState();
const guildsStore = new Map<string, GuildPayload>(Object.entries(persisted.guilds));
const musicStore = new Map<string, MusicState>(Object.entries(persisted.music));
const auditLogsStore = new Map<string, AuditLogEntry[]>(Object.entries(persisted.auditLogs));
const publicProfiles: Record<string, PublicProfileData> = persisted.publicProfiles;
const gamesState: GamesStateResponse = persisted.games;

function saveStateToDisk() {
  const tmpFile = `${STATE_FILE}.${crypto.randomUUID()}.tmp`;
  try {
    fs.mkdirSync(DATA_DIR, { recursive: true });
    const payload: PersistedWebState = {
      guilds: Object.fromEntries(guildsStore.entries()),
      music: Object.fromEntries(musicStore.entries()),
      auditLogs: Object.fromEntries(auditLogsStore.entries()),
      publicProfiles,
      games: gamesState,
    };
    fs.writeFileSync(tmpFile, JSON.stringify(payload, null, 2), 'utf8');
    fs.renameSync(tmpFile, STATE_FILE);
  } catch (err) {
    try {
      if (fs.existsSync(tmpFile)) fs.unlinkSync(tmpFile);
    } catch {
      // Ignore temp cleanup failure.
    }
    console.warn('Unable to persist web state to disk; continuing in memory:', err);
  }
}

const NUMERIC_BOUNDS: Record<string, [number, number]> = {
  antiraid_join_threshold: [1, 1000],
  jail_duration_minutes: [1, 43200],
  daily_reward_amount: [0, 1000000],
  xp_cooldown_seconds: [0, 86400],
  daily_reset_hour: [0, 23],
};

function validateAndNormalizePatch(
  existing: GuildPayload,
  rawPatch: Record<string, unknown>,
): { ok: true; nextSettings: GuildSettings } | { ok: false; error: string } {
  const keys = Object.keys(rawPatch);
  if (keys.length === 0) {
    return { ok: false, error: 'No settings changed.' };
  }
  if (keys.length > MAX_SETTINGS_PATCH_KEYS) {
    return {
      ok: false,
      error: `Save at most ${MAX_SETTINGS_PATCH_KEYS} changed settings at a time.`,
    };
  }

  const nextSettings: GuildSettings = { ...existing.settings };
  const validRoleIds = new Set(existing.roles.filter((r) => !r.managed).map((r) => r.id));
  const validChannelIds = new Set(existing.channels.map((c) => c.id));

  for (const [key, val] of Object.entries(rawPatch)) {
    if (
      key === '__proto__' ||
      key === 'constructor' ||
      key === 'prototype' ||
      !Object.hasOwn(existing.settings, key)
    ) {
      return { ok: false, error: `Unknown setting "${key}".` };
    }
    const currentVal = existing.settings[key];

    if (typeof currentVal === 'boolean') {
      if (typeof val !== 'boolean') {
        return { ok: false, error: `"${key}" must be a boolean.` };
      }
      nextSettings[key] = val;
      continue;
    }

    if (key.endsWith('_ids')) {
      if (!Array.isArray(val) || !val.every((v) => typeof v === 'string')) {
        return { ok: false, error: `"${key}" must be an array of IDs.` };
      }
      const allowed = key.includes('role') ? validRoleIds : validChannelIds;
      const deduped = [...new Set(val)];
      for (const id of deduped) {
        if (!allowed.has(id)) {
          return { ok: false, error: `Invalid or managed ID "${id}" for "${key}".` };
        }
      }
      nextSettings[key] = deduped;
      continue;
    }

    if (key.endsWith('_id')) {
      if (val !== null && typeof val !== 'string') {
        return { ok: false, error: `"${key}" must be a string ID or null.` };
      }
      if (typeof val === 'string' && val !== '') {
        const allowed = key.includes('role') ? validRoleIds : validChannelIds;
        if (!allowed.has(val)) {
          return { ok: false, error: `Invalid or managed ID "${val}" for "${key}".` };
        }
        nextSettings[key] = val;
      } else {
        nextSettings[key] = null;
      }
      continue;
    }

    if (typeof currentVal === 'number') {
      if (typeof val !== 'number' || !Number.isSafeInteger(val)) {
        return { ok: false, error: `"${key}" must be a whole number.` };
      }
      const [minVal, maxVal] = NUMERIC_BOUNDS[key] ?? [0, 1000000];
      if (val < minVal || val > maxVal) {
        return {
          ok: false,
          error: `"${key}" must be between ${minVal} and ${maxVal}.`,
        };
      }
      nextSettings[key] = val;
      continue;
    }

    if (key === 'blocked_domains' || Array.isArray(currentVal)) {
      if (!Array.isArray(val) || val.length > 100) {
        return { ok: false, error: `"${key}" must be an array of at most 100 entries.` };
      }
      const cleaned: string[] = [];
      for (const item of val) {
        if (typeof item !== 'string') {
          return { ok: false, error: `All entries in "${key}" must be text strings.` };
        }
        const trimmed = item.trim().toLowerCase();
        if (!trimmed || trimmed.length > 253 || /[\s/\\]/.test(trimmed)) {
          return { ok: false, error: `Invalid domain entry "${item}" in "${key}".` };
        }
        if (!cleaned.includes(trimmed)) cleaned.push(trimmed);
      }
      nextSettings[key] = cleaned;
      continue;
    }

    if (key === 'quiet_hours' || (currentVal !== null && typeof currentVal === 'object')) {
      if (val === null || typeof val !== 'object' || Array.isArray(val)) {
        return { ok: false, error: `"${key}" must be an object.` };
      }
      const obj = val as Record<string, unknown>;
      if (key === 'quiet_hours') {
        if (
          typeof obj.enabled !== 'boolean' ||
          typeof obj.start_hour !== 'number' ||
          !Number.isSafeInteger(obj.start_hour) ||
          obj.start_hour < 0 ||
          obj.start_hour > 23 ||
          typeof obj.end_hour !== 'number' ||
          !Number.isSafeInteger(obj.end_hour) ||
          obj.end_hour < 0 ||
          obj.end_hour > 23
        ) {
          return {
            ok: false,
            error: '"quiet_hours" requires boolean enabled and integer start_hour/end_hour (0-23).',
          };
        }
        nextSettings[key] = {
          enabled: obj.enabled,
          start_hour: obj.start_hour,
          end_hour: obj.end_hour,
        };
      } else {
        const sanitized: Record<string, unknown> = {};
        for (const [k, v] of Object.entries(obj)) {
          if (k === '__proto__' || k === 'constructor' || k === 'prototype') continue;
          sanitized[k] = v;
        }
        nextSettings[key] = sanitized;
      }
      continue;
    }

    if (typeof val !== 'string') {
      return { ok: false, error: `"${key}" must be text.` };
    }
    const trimmed = val.trim();
    if (trimmed.length > 64) {
      return { ok: false, error: `"${key}" must be 64 characters or fewer.` };
    }
    nextSettings[key] = trimmed;
  }

  return { ok: true, nextSettings };
}

async function startServer() {
  const app = express();
  app.set('trust proxy', 1);
  app.disable('x-powered-by');
  app.use((_req, res, next) => {
    res.setHeader('X-Content-Type-Options', 'nosniff');
    res.setHeader('Referrer-Policy', 'strict-origin-when-cross-origin');
    res.setHeader('Permissions-Policy', 'camera=(), microphone=(), geolocation=()');
    next();
  });
  app.use(express.json({ limit: '4mb' }));
  app.use((err: unknown, _req: express.Request, res: express.Response, next: express.NextFunction) => {
    if (err && typeof err === 'object' && 'type' in err && (err as { type?: string }).type === 'entity.parse.failed') {
      res.status(400).json({ error: 'Invalid JSON request body.' });
      return;
    }
    next(err);
  });

  app.get('/api/health', (_req, res) => {
    res.json({ ok: true, runtime: 'node' });
  });

  app.get('/api/session', (req, res) => {
    const session = getSession(req);
    if (!session || !session.authenticated) {
      res.status(401).json({ error: 'Discord sign-in required.' });
      return;
    }
    res.json({
      authenticated: true,
      csrf: session.csrf,
      user: session.user,
    });
  });

  app.get('/auth/login', (req, res) => {
    const clientId = process.env.DISCORD_CLIENT_ID?.trim() ?? '';
    const clientSecret = process.env.DISCORD_CLIENT_SECRET?.trim() ?? '';
    if (clientId && clientSecret) {
      const redirectUri = resolveSafeRedirectUri(req);
      const nonce = crypto.randomBytes(16).toString('hex');
      const exp = Date.now() + OAUTH_STATE_TTL_MS;
      const payload = `${nonce}.${exp}`;
      const signedState = `${payload}.${signValue(payload)}`;
      const authUrl = new URL('https://discord.com/oauth2/authorize');
      authUrl.searchParams.set('client_id', clientId);
      authUrl.searchParams.set('redirect_uri', redirectUri);
      authUrl.searchParams.set('response_type', 'code');
      authUrl.searchParams.set('scope', 'identify guilds');
      authUrl.searchParams.set('state', signedState);
      res.setHeader(
        'Set-Cookie',
        formatCookie(req, 'vivian_oauth', signedState, OAUTH_STATE_TTL_MS / 1000),
      );
      res.redirect(authUrl.toString());
      return;
    }

    createAuthenticatedSession(req, res, {
      id: '90128471928371001',
      username: 'elena.r',
      display_name: 'Elena Rostova',
    });
    res.redirect('/');
  });

  app.post('/auth/login', (req, res) => {
    if (!verifySameOrigin(req)) {
      res.status(403).json({ error: 'Cross-origin login rejected.' });
      return;
    }
    const clientId = process.env.DISCORD_CLIENT_ID?.trim() ?? '';
    const clientSecret = process.env.DISCORD_CLIENT_SECRET?.trim() ?? '';
    if (clientId && clientSecret) {
      res.json({ redirectUrl: '/auth/login' });
      return;
    }
    const session = createAuthenticatedSession(req, res, {
      id: '90128471928371001',
      username: 'elena.r',
      display_name: 'Elena Rostova',
    });
    res.json({ authenticated: true, csrf: session.csrf, user: session.user });
  });

  app.get('/auth/callback', async (req, res) => {
    const clientId = process.env.DISCORD_CLIENT_ID?.trim() ?? '';
    const clientSecret = process.env.DISCORD_CLIENT_SECRET?.trim() ?? '';
    if (!clientId || !clientSecret) {
      res.redirect('/?auth=missing_oauth_config');
      return;
    }
    const code = typeof req.query.code === 'string' ? req.query.code : '';
    const stateParam = typeof req.query.state === 'string' ? req.query.state : '';
    if (!code) {
      res.redirect('/?error=oauth_cancelled');
      return;
    }
    const cookies = parseCookies(req.headers.cookie);
    const cookieState = cookies['vivian_oauth'] ?? '';
    const verifiedPayload = verifySignedValue(stateParam);
    if (!stateParam || !cookieState || !constantTimeEqual(cookieState, stateParam) || !verifiedPayload) {
      res.setHeader('Set-Cookie', formatCookie(req, 'vivian_oauth', '', 0));
      res.redirect('/?error=oauth_csrf_mismatch');
      return;
    }
    const expStr = verifiedPayload.split('.')[1];
    if (!expStr || Number(expStr) < Date.now()) {
      res.setHeader('Set-Cookie', formatCookie(req, 'vivian_oauth', '', 0));
      res.redirect('/?error=oauth_state_expired');
      return;
    }

    try {
      const redirectUri = resolveSafeRedirectUri(req);
      const tokenRes = await fetch('https://discord.com/api/v10/oauth2/token', {
        method: 'POST',
        headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
        body: new URLSearchParams({
          client_id: clientId,
          client_secret: clientSecret,
          grant_type: 'authorization_code',
          code,
          redirect_uri: redirectUri,
        }),
      });
      if (!tokenRes.ok) {
        res.setHeader('Set-Cookie', formatCookie(req, 'vivian_oauth', '', 0));
        res.redirect('/?error=oauth_exchange_failed');
        return;
      }
      const tokens = (await tokenRes.json()) as { access_token?: string };
      if (!tokens.access_token) {
        res.setHeader('Set-Cookie', formatCookie(req, 'vivian_oauth', '', 0));
        res.redirect('/?error=oauth_token_decode');
        return;
      }
      const [meRes, guildsRes] = await Promise.all([
        fetch('https://discord.com/api/v10/users/@me', {
          headers: { Authorization: `Bearer ${tokens.access_token}` },
        }),
        fetch('https://discord.com/api/v10/users/@me/guilds', {
          headers: { Authorization: `Bearer ${tokens.access_token}` },
        }),
      ]);
      if (!meRes.ok) {
        res.setHeader('Set-Cookie', formatCookie(req, 'vivian_oauth', '', 0));
        res.redirect('/?error=discord_user_fetch');
        return;
      }
      const me = (await meRes.json()) as {
        id: string;
        username: string;
        global_name?: string | null;
      };
      const userGuilds = guildsRes.ok
        ? ((await guildsRes.json()) as Array<{ id: string; permissions: string }>)
        : [];
      const manageableGuildIds = userGuilds
        .filter((g) => {
          const bits = BigInt(g.permissions || '0');
          return (bits & 0x20n) !== 0n || (bits & 0x8n) !== 0n;
        })
        .map((g) => g.id);

      createAuthenticatedSession(
        req,
        res,
        {
          id: me.id,
          username: me.username,
          display_name: me.global_name || me.username,
        },
        tokens.access_token,
        manageableGuildIds,
      );
      res.append('Set-Cookie', formatCookie(req, 'vivian_oauth', '', 0));
      res.redirect('/');
    } catch {
      res.setHeader('Set-Cookie', formatCookie(req, 'vivian_oauth', '', 0));
      res.redirect('/?error=oauth_exchange_failed');
    }
  });

  app.post('/auth/logout', (req, res) => {
    if (!verifySameOrigin(req)) {
      res.status(403).json({ error: 'Cross-origin request rejected.' });
      return;
    }
    const session = getSession(req);
    if (session?.authenticated) {
      const token = req.header('X-CSRF-Token');
      if (!token || !constantTimeEqual(token, session.csrf)) {
        res.status(403).json({ error: 'Invalid CSRF token.' });
        return;
      }
      sessions.delete(session.id);
    }
    res.setHeader('Set-Cookie', formatCookie(req, 'vivian_sid', '', 0));
    res.json({ ok: true });
  });

  app.get('/api/guilds', (req, res) => {
    const session = getSession(req);
    if (!session || !session.authenticated) {
      res.status(401).json({ error: 'Discord sign-in required.' });
      return;
    }
    const guilds: GuildSummary[] = Array.from(guildsStore.values())
      .filter((entry) => userCanManageGuild(session, entry.guild.id))
      .map((entry) => ({
        id: entry.guild.id,
        name: entry.guild.name,
        member_count: entry.guild.member_count,
      }));
    res.json({ guilds });
  });

  app.get('/api/guilds/:id', (req, res) => {
    const session = getSession(req);
    if (!session || !session.authenticated) {
      res.status(401).json({ error: 'Discord sign-in required.' });
      return;
    }
    if (!userCanManageGuild(session, req.params.id)) {
      res.status(403).json({ error: 'Manage Server permission required.' });
      return;
    }
    const guild = guildsStore.get(req.params.id);
    if (!guild) {
      res.status(404).json({ error: 'Server not found or Manage Server permission missing.' });
      return;
    }
    res.json(guild);
  });

  app.post('/api/guilds/:id/settings', (req, res) => {
    const session = requireAuthAndCsrf(req, res);
    if (!session) return;
    if (!userCanManageGuild(session, req.params.id)) {
      res.status(403).json({ error: 'Manage Server permission required.' });
      return;
    }
    const existing = guildsStore.get(req.params.id);
    if (!existing) {
      res.status(404).json({ error: 'Server not found or Manage Server permission missing.' });
      return;
    }
    const body = req.body as { patch?: unknown } | undefined;
    if (!body || !body.patch || typeof body.patch !== 'object' || Array.isArray(body.patch)) {
      res.status(400).json({ error: 'Invalid settings patch payload.' });
      return;
    }
    const validated = validateAndNormalizePatch(
      existing,
      body.patch as Record<string, unknown>,
    );
    if (!validated.ok) {
      res.status(400).json({ error: validated.error });
      return;
    }
    existing.settings = validated.nextSettings;
    const logs = auditLogsStore.get(req.params.id) ?? [];
    logs.unshift({
      id: crypto.randomUUID(),
      action: 'settings_updated',
      actor_name: session.user.display_name,
      target_name: existing.guild.name,
      reason: `Updated ${Object.keys(body.patch).length} setting(s)`,
      created_at: new Date().toISOString(),
    });
    auditLogsStore.set(req.params.id, logs.slice(0, 50));
    saveStateToDisk();
    res.json({ settings: existing.settings });
  });

  app.get('/api/guilds/:id/logs', (req, res) => {
    const session = getSession(req);
    if (!session || !session.authenticated) {
      res.status(401).json({ error: 'Discord sign-in required.' });
      return;
    }
    if (!userCanManageGuild(session, req.params.id)) {
      res.status(403).json({ error: 'Manage Server permission required.' });
      return;
    }
    if (!guildsStore.has(req.params.id)) {
      res.status(404).json({ error: 'Server not found.' });
      return;
    }
    res.json({ logs: auditLogsStore.get(req.params.id) ?? [] });
  });

  app.get('/api/guilds/:id/music', (req, res) => {
    const session = getSession(req);
    if (!session || !session.authenticated) {
      res.status(401).json({ error: 'Discord sign-in required.' });
      return;
    }
    if (!userCanManageGuild(session, req.params.id)) {
      res.status(403).json({ error: 'Manage Server permission required.' });
      return;
    }
    if (!guildsStore.has(req.params.id)) {
      res.status(404).json({ error: 'Server not found.' });
      return;
    }
    const state =
      musicStore.get(req.params.id) ??
      {
        guild_id: req.params.id,
        voice_channel_name: null,
        is_playing: false,
        is_paused: false,
        stay_247: false,
        volume: 85,
        loop_mode: 'off' as LoopMode,
        current: null,
        queue: [],
      };
    musicStore.set(req.params.id, state);
    res.json(state);
  });

  app.post('/api/guilds/:id/music/action', (req, res) => {
    const session = requireAuthAndCsrf(req, res);
    if (!session) return;
    if (!userCanManageGuild(session, req.params.id)) {
      res.status(403).json({ error: 'Manage Server permission required.' });
      return;
    }
    const guild = guildsStore.get(req.params.id);
    if (!guild) {
      res.status(404).json({ error: 'Server not found.' });
      return;
    }
    if (guild.settings.music_queue_enabled === false) {
      res.status(403).json({ error: 'Music queue is disabled in server settings.' });
      return;
    }

    const state = musicStore.get(req.params.id) ?? {
      guild_id: req.params.id,
      voice_channel_name: '#Listening Room',
      is_playing: false,
      is_paused: false,
      stay_247: false,
      volume: 85,
      loop_mode: 'off' as LoopMode,
      current: null,
      queue: [],
    };

    const body = (req.body ?? {}) as {
      action?: string;
      query?: string;
      volume?: number;
      loop_mode?: LoopMode;
      track_id?: string;
    };

    switch (body.action) {
      case 'toggle_pause':
        if (state.current) {
          state.is_paused = !state.is_paused;
          state.is_playing = !state.is_paused;
        }
        break;
      case 'skip':
        if (state.loop_mode === 'queue' && state.current) {
          state.queue.push(state.current);
        }
        state.current = state.queue.shift() ?? null;
        state.is_playing = Boolean(state.current);
        state.is_paused = false;
        break;
      case 'stop':
        state.current = null;
        state.queue = [];
        state.is_playing = false;
        state.is_paused = false;
        break;
      case 'shuffle':
        for (let i = state.queue.length - 1; i > 0; i -= 1) {
          const j = Math.floor(Math.random() * (i + 1));
          [state.queue[i], state.queue[j]] = [state.queue[j], state.queue[i]];
        }
        break;
      case 'toggle_247':
        state.stay_247 = !state.stay_247;
        break;
      case 'set_volume': {
        const nextVol = Number(body.volume);
        if (!Number.isFinite(nextVol) || nextVol < 0 || nextVol > 200) {
          res.status(400).json({ error: 'Volume must be between 0 and 200%.' });
          return;
        }
        state.volume = Math.round(nextVol);
        break;
      }
      case 'set_loop':
        if (body.loop_mode === 'off' || body.loop_mode === 'track' || body.loop_mode === 'queue') {
          state.loop_mode = body.loop_mode;
        } else {
          res.status(400).json({ error: 'Invalid loop mode.' });
          return;
        }
        break;
      case 'enqueue': {
        const rawQuery = typeof body.query === 'string' ? body.query.trim() : '';
        if (!rawQuery || rawQuery.length > 300) {
          res.status(400).json({
            error: 'Enter a track name or URL (up to 300 characters).',
          });
          return;
        }
        if (state.queue.length >= MAX_QUEUE_TRACKS) {
          res.status(400).json({ error: `Queue limit reached (${MAX_QUEUE_TRACKS} tracks).` });
          return;
        }

        let normalizedSourceUrl = `ytsearch1:${rawQuery}`;
        let cleanTitle = rawQuery;
        const schemeMatch = rawQuery.match(/^([a-zA-Z][a-zA-Z0-9+.-]*):/);
        if (schemeMatch) {
          const scheme = schemeMatch[1].toLowerCase();
          if (scheme === 'http' || scheme === 'https') {
            const safeUrl = validateSafeExternalHttpUrl(rawQuery);
            if (!safeUrl) {
              res.status(400).json({
                error: 'URL must be a public http:// or https:// media link.',
              });
              return;
            }
            normalizedSourceUrl = safeUrl.href;
            cleanTitle =
              safeUrl.pathname.split('/').filter(Boolean).pop()?.slice(0, 48) ||
              `${detectMusicPlatform(safeUrl.href)} Track`;
          } else if (scheme === 'spotify' || scheme === 'vk' || scheme === 'vkm' || scheme === 'vkmsearch') {
            normalizedSourceUrl = rawQuery;
          } else {
            res.status(400).json({
              error: 'Unsupported URL scheme. Use a public http(s) media link or search query.',
            });
            return;
          }
        }

        const platform = detectMusicPlatform(normalizedSourceUrl);
        const newTrack: MusicTrack = {
          id: crypto.randomUUID(),
          title: cleanTitle,
          artist: platform,
          source_url: normalizedSourceUrl,
          source_platform: platform,
          duration_seconds: 185 + Math.floor(Math.random() * 140),
          requested_by: session.user.display_name,
        };
        if (!state.voice_channel_name) {
          state.voice_channel_name = '#Listening Room';
        }
        if (!state.current) {
          state.current = newTrack;
          state.is_playing = true;
          state.is_paused = false;
        } else {
          state.queue.push(newTrack);
        }
        break;
      }
      case 'remove':
        if (typeof body.track_id === 'string' && body.track_id) {
          state.queue = state.queue.filter((t) => t.id !== body.track_id);
        }
        break;
      case 'clear':
        state.queue = [];
        break;
      default:
        res.status(400).json({ error: 'Unknown music action.' });
        return;
    }

    musicStore.set(req.params.id, state);
    saveStateToDisk();
    res.json(state);
  });

  app.get('/api/public/overview', (req, res) => {
    let trackedMembers = 0;
    let totalMessages = 0;
    let totalCommands = 0;
    for (const entry of guildsStore.values()) {
      trackedMembers += entry.stats.tracked_members;
      totalMessages += entry.stats.messages;
      totalCommands += entry.stats.commands;
    }
    const publicProfilesCount = Object.values(publicProfiles).filter(
      (p) => guildsStore.get(p.guild.id)?.settings.public_profiles_enabled !== false,
    ).length;
    let activeMusicSessions = 0;
    for (const m of musicStore.values()) {
      if (m.current && m.is_playing && !m.is_paused) activeMusicSessions += 1;
    }
    res.json({
      oauth_configured: Boolean(process.env.DISCORD_CLIENT_ID && process.env.DISCORD_CLIENT_SECRET),
      redirect_uri: resolveSafeRedirectUri(req),
      guilds_count: guildsStore.size,
      tracked_members: trackedMembers,
      total_messages: totalMessages,
      total_commands: totalCommands,
      public_profiles_count: publicProfilesCount,
      active_music_sessions: activeMusicSessions,
    });
  });

  app.get('/api/public/directory', (_req, res) => {
    const list = Object.values(publicProfiles)
      .filter((p) => guildsStore.get(p.guild.id)?.settings.public_profiles_enabled !== false)
      .map((p) => ({
        guild_id: p.guild.id,
        guild_name: p.guild.name,
        member_id: p.id,
        display_name: p.display_name,
        level: p.level,
        avatar_url: p.avatar_url ?? null,
      }));
    res.json({ profiles: list });
  });

  app.get('/api/public/info', async (req, res) => {
    const rawQuery = typeof req.query.query === 'string' ? req.query.query.trim() : '';
    const cleanedCmd = rawQuery.replace(/^\/info\s+/i, '').trim();
    const extractedId = extractSnowflakeInput(cleanedCmd);
    const needle = cleanedCmd.replace(/^@+/, '').toLowerCase();

    if (!needle) {
      res.status(400).json({ error: 'Укажи @никнейм, имя или ID участника (например: /info @youki).' });
      return;
    }

    const allEntries = Object.values(publicProfiles);
    const scoredMatches = allEntries
      .map((p) => {
        const handleLow = (p.handle ?? '').trim().toLowerCase();
        const nameLow = p.display_name.trim().toLowerCase();
        let rank = 0;
        if (p.id === extractedId || p.id === needle) rank = 5;
        else if (handleLow === needle) rank = 4;
        else if (nameLow === needle) rank = 3;
        else if (handleLow.startsWith(needle) || nameLow.startsWith(needle)) rank = 2;
        else if (handleLow.includes(needle) || nameLow.includes(needle)) rank = 1;
        return { p, rank };
      })
      .filter((entry) => entry.rank > 0)
      .sort((a, b) => b.rank - a.rank);

    const isDirectSnowflake = isValidSnowflake(extractedId);
    if (scoredMatches.length === 0 && !isDirectSnowflake) {
      res.status(404).json({ error: `Пользователь «${cleanedCmd}» не найден. Укажи числовой ID или @ник.` });
      return;
    }

    const targetId = scoredMatches.length > 0 ? scoredMatches[0].p.id : extractedId;
    const recordsForMember = scoredMatches.length > 0 ? allEntries.filter((p) => p.id === targetId) : [];
    const primary = recordsForMember[0];

    const [sensorData, discordMeta] = await Promise.all([
      fetchDiscordSensorDossier(targetId),
      primary ? Promise.resolve(null) : fetchDiscordPublicUserMeta(targetId),
    ]);

    const localPublicGroups: UserInfoGroupEntry[] = recordsForMember
      .filter((r) => guildsStore.get(r.guild.id)?.settings.public_profiles_enabled !== false)
      .map((r) => ({
        guild_id: r.guild.id,
        guild_name: r.guild.name,
        member_id: r.id,
        source: 'vivian',
      }));

    const mergedGroups: UserInfoGroupEntry[] = [...sensorData.public_groups];
    const seenGroupNames = new Set(mergedGroups.map((g) => g.guild_name.toLowerCase()));
    for (const localGrp of localPublicGroups) {
      if (!seenGroupNames.has(localGrp.guild_name.toLowerCase())) {
        seenGroupNames.add(localGrp.guild_name.toLowerCase());
        mergedGroups.push(localGrp);
      }
    }

    const localGroupsCount = recordsForMember.length;
    const groupsTotal = Math.max(
      localGroupsCount,
      mergedGroups.length,
      sensorData.groups_total ?? 0,
    );
    const localMessages = recordsForMember.reduce((sum, r) => sum + (Number(r.messages) || 0), 0);
    const totalMessages = Math.max(localMessages, sensorData.total_messages ?? 0);
    const groupMessages = Math.max(localMessages, sensorData.group_messages ?? 0);
    const nameChanges = Math.max(
      recordsForMember.reduce((max, r) => Math.max(max, Number(r.name_changes) || 0), 0),
      sensorData.name_changes ?? 0,
    );
    const handleChanges = Math.max(
      recordsForMember.reduce((max, r) => Math.max(max, Number(r.handle_changes) || 0), 0),
      sensorData.handle_changes ?? 0,
    );

    const regDate = primary?.registered_at
      ? new Date(primary.registered_at)
      : (() => {
          try {
            const ms = Number((BigInt(targetId) >> 22n) + 1420070400000n);
            return new Date(ms);
          } catch {
            return new Date('2023-11-10T12:00:00Z');
          }
        })();

    const RU_MONTHS = [
      'Январь', 'Февраль', 'Март', 'Апрель', 'Май', 'Июнь',
      'Июль', 'Август', 'Сентябрь', 'Октябрь', 'Ноябрь', 'Декабрь',
    ];
    const safeDate = Number.isNaN(regDate.getTime()) ? new Date('2023-11-10T12:00:00Z') : regDate;
    const registeredLabel = `Приблизительно ${RU_MONTHS[safeDate.getUTCMonth()]} ${safeDate.getUTCFullYear()}`;

    const bioCandidate =
      recordsForMember
        .map((r) => r.status_text?.trim() || r.mood?.trim() || '')
        .find(Boolean) ??
      sensorData.bio ??
      null;

    const dossier: UserInfoDossier = {
      id: targetId,
      name: primary?.display_name ?? sensorData.name ?? discordMeta?.name ?? `Discord User ${targetId.slice(-4)}`,
      handle: primary?.handle ?? sensorData.handle ?? discordMeta?.handle ?? null,
      avatar_url: primary?.avatar_url ?? discordMeta?.avatar_url ?? null,
      bio: bioCandidate,
      registered_label: registeredLabel,
      groups_total: groupsTotal,
      total_messages: totalMessages,
      group_messages: groupMessages,
      name_changes: nameChanges,
      handle_changes: handleChanges,
      public_groups: mergedGroups,
      primary_public_guild_id: localPublicGroups[0]?.guild_id ?? null,
      sensor_url: sensorData.sensor_url,
      sensor_status: sensorData.sensor_status,
      sensor_status_text: sensorData.sensor_status_text,
      sensor_checked_at: sensorData.sensor_checked_at,
    };

    res.json(dossier);
  });

  app.get('/api/public/guilds/:guildId/members/:memberId', (req, res) => {
    const { guildId, memberId } = req.params;
    if (!isValidSnowflake(guildId) || !isValidSnowflake(memberId)) {
      res.status(400).json({ error: 'Invalid Discord server or member ID.' });
      return;
    }
    const guild = guildsStore.get(guildId);
    if (!guild) {
      res.status(404).json({ error: 'Server not found.' });
      return;
    }
    if (guild.settings.public_profiles_enabled === false) {
      res.status(403).json({ error: 'Public profiles are disabled on this server.' });
      return;
    }
    const profile = publicProfiles[`${guildId}:${memberId}`];
    if (!profile) {
      if (memberId === '90128471928371004') {
        res.status(403).json({ error: 'This member has not published their public profile.' });
        return;
      }
      res.status(404).json({ error: 'No public profile was found for this member ID.' });
      return;
    }
    res.json(profile);
  });

  app.post('/api/public/guilds/:guildId/members/:memberId/wall', (req, res) => {
    const session = requireAuthAndCsrf(req, res);
    if (!session) return;
    const { guildId, memberId } = req.params;
    if (!isValidSnowflake(guildId) || !isValidSnowflake(memberId)) {
      res.status(400).json({ error: 'Invalid Discord server or member ID.' });
      return;
    }
    const guild = guildsStore.get(guildId);
    if (!guild || guild.settings.public_profiles_enabled === false) {
      res.status(403).json({ error: 'Public profiles are disabled on this server.' });
      return;
    }
    const profile = publicProfiles[`${guildId}:${memberId}`];
    if (!profile) {
      res.status(404).json({ error: 'Profile not found.' });
      return;
    }
    const text = typeof req.body?.text === 'string' ? req.body.text.trim() : '';
    if (!text || text.length > 500) {
      res.status(400).json({ error: 'Wall message must be 1 to 500 characters.' });
      return;
    }
    profile.wall = profile.wall ?? [];
    profile.wall.unshift({
      id: crypto.randomUUID(),
      author: {
        id: session.user.id,
        display_name: session.user.display_name,
      },
      text,
      likes: 0,
      liked_by: [],
      created_at: new Date().toISOString(),
      comments: [],
    });
    profile.wall = profile.wall.slice(0, 30);
    saveStateToDisk();
    res.json(profile);
  });

  app.post('/api/public/guilds/:guildId/members/:memberId/wall/:postId/like', (req, res) => {
    const session = requireAuthAndCsrf(req, res);
    if (!session) return;
    const { guildId, memberId, postId } = req.params;
    if (!isValidSnowflake(guildId) || !isValidSnowflake(memberId)) {
      res.status(400).json({ error: 'Invalid Discord server or member ID.' });
      return;
    }
    const guild = guildsStore.get(guildId);
    if (!guild || guild.settings.public_profiles_enabled === false) {
      res.status(403).json({ error: 'Public profiles are disabled on this server.' });
      return;
    }
    const profile = publicProfiles[`${guildId}:${memberId}`];
    if (!profile) {
      res.status(404).json({ error: 'Profile not found.' });
      return;
    }
    const post = profile.wall?.find((w) => w.id === postId);
    if (!post) {
      res.status(404).json({ error: 'Wall post not found.' });
      return;
    }
    post.liked_by = post.liked_by ?? [];
    const idx = post.liked_by.indexOf(session.user.id);
    if (idx >= 0) {
      post.liked_by.splice(idx, 1);
      post.likes = Math.max(0, post.likes - 1);
    } else {
      post.liked_by.push(session.user.id);
      post.likes += 1;
    }
    saveStateToDisk();
    res.json(profile);
  });

  app.post('/api/public/guilds/:guildId/members/:memberId/profile', (req, res) => {
    const session = requireAuthAndCsrf(req, res);
    if (!session) return;
    const { guildId, memberId } = req.params;
    if (!isValidSnowflake(guildId) || !isValidSnowflake(memberId)) {
      res.status(400).json({ error: 'Invalid Discord server or member ID.' });
      return;
    }
    if (session.user.id !== memberId) {
      res.status(403).json({ error: 'You can only edit your own profile.' });
      return;
    }
    const guild = guildsStore.get(guildId);
    if (!guild || guild.settings.public_profiles_enabled === false) {
      res.status(403).json({ error: 'Public profiles are disabled on this server.' });
      return;
    }
    const profile = publicProfiles[`${guildId}:${memberId}`];
    if (!profile) {
      res.status(404).json({ error: 'Profile not found.' });
      return;
    }
    if (typeof req.body?.handle === 'string') {
      const cleaned = req.body.handle.trim().replace(/^@+/, '');
      if (cleaned.length > 32) {
        res.status(400).json({ error: 'Handle must be 32 characters or fewer.' });
        return;
      }
      if ((profile.handle ?? null) !== (cleaned || null)) {
        profile.handle_changes = (profile.handle_changes ?? 0) + 1;
      }
      profile.handle = cleaned || null;
    }
    if (typeof req.body?.mood === 'string') {
      const mood = req.body.mood.trim();
      if (mood.length > 60) {
        res.status(400).json({ error: 'Mood must be 60 characters or fewer.' });
        return;
      }
      profile.mood = mood || null;
    }
    if (typeof req.body?.status_text === 'string') {
      const statusText = req.body.status_text.trim();
      if (statusText.length > 200) {
        res.status(400).json({ error: 'Status text must be 200 characters or fewer.' });
        return;
      }
      profile.status_text = statusText || null;
    }
    if (req.body?.pinned_track !== undefined) {
      if (req.body.pinned_track === null) {
        profile.pinned_track = null;
      } else if (typeof req.body.pinned_track === 'object' && !Array.isArray(req.body.pinned_track)) {
        const artist = String(req.body.pinned_track.artist ?? '').trim().slice(0, 60);
        const title = String(req.body.pinned_track.title ?? '').trim().slice(0, 80);
        profile.pinned_track = artist || title ? { artist: artist || 'Track', title: title || 'Untitled' } : null;
      }
    }
    if (typeof req.body?.avatar_url === 'string') {
      const safeAvatar = sanitizeAvatarUrl(req.body.avatar_url);
      if (!safeAvatar) {
        res.status(400).json({
          error: 'Avatar must be a preset, Discord/Tenor/Giphy HTTPS image/video, or PNG/JPG/GIF/MP4/WebM upload under 2 MB.',
        });
        return;
      }
      profile.avatar_url = safeAvatar;
    }
    saveStateToDisk();
    res.json(profile);
  });

  app.get('/api/games/state', (_req, res) => {
    res.json(gamesState);
  });

  app.post('/api/games/result', (req, res) => {
    const session = requireAuthAndCsrf(req, res);
    if (!session) return;
    const game = req.body?.game as GameKind | undefined;
    const outcome = req.body?.outcome as 'win' | 'loss' | 'draw' | undefined;
    if (!game || !Object.hasOwn(gamesState.records, game)) {
      res.status(400).json({ error: 'Invalid game kind.' });
      return;
    }
    const rec = gamesState.records[game];
    if (outcome === 'win') rec.wins += 1;
    else if (outcome === 'loss') rec.losses += 1;
    else if (outcome === 'draw') rec.draws += 1;
    else {
      res.status(400).json({ error: 'Invalid outcome.' });
      return;
    }
    saveStateToDisk();
    res.json(gamesState);
  });

  app.post('/api/games/media', (req, res) => {
    const session = requireAuthAndCsrf(req, res);
    if (!session) return;
    const game = req.body?.game_kind as GameKind | undefined;
    const title = typeof req.body?.title === 'string' ? req.body.title.trim().slice(0, 64) : '';
    const presetId = typeof req.body?.preset_id === 'string' ? req.body.preset_id.trim().slice(0, 40) : '';
    if (!game || !Object.hasOwn(gamesState.records, game)) {
      res.status(400).json({ error: 'Invalid game kind.' });
      return;
    }
    if (!title) {
      res.status(400).json({ error: 'Provide a short title for the clip or reaction.' });
      return;
    }

    let entry: GameMediaReaction;
    if (presetId) {
      entry = {
        id: crypto.randomUUID(),
        title,
        kind: 'preset',
        preset_id: presetId,
        author_name: session.user.display_name,
        game_kind: game,
        created_at: new Date().toISOString(),
      };
    } else {
      const safeMedia = sanitizeMediaUrl(req.body?.url);
      if (!safeMedia) {
        res.status(400).json({
          error: 'Provide a GIF/MP4/WebM file under 2.5 MB or a Tenor/Giphy/Discord CDN link.',
        });
        return;
      }
      entry = {
        id: crypto.randomUUID(),
        title,
        kind: safeMedia.kind,
        url: safeMedia.url,
        author_name: session.user.display_name,
        game_kind: game,
        created_at: new Date().toISOString(),
      };
    }
    gamesState.media_feed.unshift(entry);
    gamesState.media_feed = gamesState.media_feed.slice(0, 16);
    saveStateToDisk();
    res.json(gamesState);
  });

  if (!IS_PROD) {
    const { createServer: createViteServer } = await import('vite');
    const vite = await createViteServer({
      server: { middlewareMode: true },
      appType: 'spa',
    });
    app.use(vite.middlewares);
  } else {
    const distDir = path.resolve(process.cwd(), 'dist');
    app.use(express.static(distDir));
    app.get('*', (_req, res) => {
      res.sendFile(path.join(distDir, 'index.html'));
    });
  }

  app.listen(PORT, '0.0.0.0', () => {
    console.log(`Vivian server listening on http://localhost:${PORT}`);
  });
}

startServer().catch((err) => {
  console.error('Failed to start server:', err);
  process.exit(1);
});
