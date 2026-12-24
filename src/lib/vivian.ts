import type {
  BadgeInput,
  DiscordChannel,
  DiscordRole,
  GuildSettings,
  SettingCategory,
  SettingValue,
} from '../types/vivian';

export const MAX_SETTINGS_PATCH_KEYS = 30;

export const SETTING_CATEGORY_ORDER: SettingCategory[] = [
  'Community modules',
  'Channels and roles',
  'Moderation',
  'Economy and appearance',
  'Schedules',
];

const SNOWFLAKE_RE = /^[1-9][0-9]{0,19}$/;
const ALLOWED_AVATAR_HOSTS = new Set([
  'cdn.discordapp.com',
  'media.discordapp.net',
  'media.tenor.com',
  'c.tenor.com',
  'i.giphy.com',
  'media.giphy.com',
  'i.imgur.com',
]);

const SAFE_DATA_IMAGE_RE = /^data:image\/(png|jpeg|jpg|webp|gif);base64,[A-Za-z0-9+/=]+$/i;
const SAFE_DATA_VIDEO_RE = /^data:video\/(mp4|webm);base64,[A-Za-z0-9+/=]+$/i;
const LIVE_AVATAR_PRESET_RE = /^live:(sunrise|ocean|emerald|cyber|amber)$/i;

export function formatSettingLabel(key: string): string {
  const cleaned = key.replace(/_ids?$/, '').replaceAll('_', ' ').trim();
  if (!cleaned) return key;
  return cleaned.charAt(0).toUpperCase() + cleaned.slice(1);
}

export function isIdField(key: string): boolean {
  return key.endsWith('_id') || key.endsWith('_ids');
}

export function isMultiIdField(key: string): boolean {
  return key.endsWith('_ids');
}

export function isRoleSetting(key: string): boolean {
  return key.includes('role');
}

export function getExpectedChannelKind(key: string): 'voice' | 'text' | 'category' {
  if (key.includes('category')) return 'category';
  return key.startsWith('voice_') || key.includes('voice_channel') ? 'voice' : 'text';
}

export function categorizeSetting(key: string): SettingCategory {
  if (key.startsWith('moderate_') || key.startsWith('jail_') || key.startsWith('antiraid_')) {
    return 'Moderation';
  }
  if (isIdField(key) || key.startsWith('voice_')) {
    return 'Channels and roles';
  }
  if (key.endsWith('_enabled')) {
    return 'Community modules';
  }
  if (/currency|reward|season|style|theme|accent|xp_|level_/.test(key)) {
    return 'Economy and appearance';
  }
  return 'Schedules';
}

export function formatDuration(totalSeconds: number): string {
  const safe = Number.isFinite(totalSeconds) && totalSeconds > 0 ? Math.floor(totalSeconds) : 0;
  const hrs = Math.floor(safe / 3600);
  const mins = Math.floor((safe % 3600) / 60);
  const secs = safe % 60;
  if (hrs > 0) {
    return `${hrs}:${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
  }
  return `${mins}:${String(secs).padStart(2, '0')}`;
}

export function detectMusicPlatform(queryOrUrl: string): string {
  const lower = queryOrUrl.trim().toLowerCase();
  if (lower.includes('open.spotify.com') || lower.startsWith('spotify:')) return 'Spotify';
  if (
    lower.includes('vk.com/audio') ||
    lower.includes('vk.com/music') ||
    lower.includes('m.vk.com/') ||
    lower.startsWith('vk:') ||
    lower.startsWith('vkm:')
  ) {
    return 'VK Music';
  }
  if (lower.includes('music.yandex')) return 'Yandex Music';
  if (lower.includes('soundcloud.com')) return 'SoundCloud';
  if (lower.includes('youtube.com') || lower.includes('youtu.be')) return 'YouTube';
  if (lower.startsWith('http://') || lower.startsWith('https://')) return 'Direct Stream';
  return 'YouTube Search';
}

export function getChoicesForSetting(
  key: string,
  roles: DiscordRole[] = [],
  channels: DiscordChannel[] = [],
): Array<{ id: string; label: string }> {
  if (isRoleSetting(key)) {
    return roles
      .filter((role) => !role.managed)
      .map((role) => ({ id: String(role.id), label: `@${role.name}` }));
  }
  const kind = getExpectedChannelKind(key);
  return channels
    .filter((channel) => channel.kind === kind)
    .map((channel) => ({ id: String(channel.id), label: `#${channel.name}` }));
}

export function findOrphanedIds(
  value: SettingValue,
  choices: Array<{ id: string; label: string }>,
): string[] {
  const valid = new Set(choices.map((c) => c.id));
  if (Array.isArray(value)) {
    return value.map(String).filter((id) => id !== '' && !valid.has(id));
  }
  if (typeof value === 'string' && value !== '' && !valid.has(value)) {
    return [value];
  }
  return [];
}

export function deepEqualNormalized(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (a === null || b === null || typeof a !== typeof b) return false;
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b)) return false;
    if (a.length !== b.length) return false;
    return a.every((item, idx) => deepEqualNormalized(item, b[idx]));
  }
  if (typeof a === 'object' && typeof b === 'object') {
    const objA = a as Record<string, unknown>;
    const objB = b as Record<string, unknown>;
    const keysA = Object.keys(objA).sort();
    const keysB = Object.keys(objB).sort();
    if (keysA.length !== keysB.length) return false;
    return keysA.every(
      (key, idx) => key === keysB[idx] && deepEqualNormalized(objA[key], objB[key]),
    );
  }
  return false;
}

export type DraftValues = Record<string, string | boolean | string[]>;

export function serializeSettingForDraft(value: SettingValue): string | boolean | string[] {
  if (typeof value === 'boolean') return value;
  if (Array.isArray(value)) {
    if (value.every((v) => typeof v === 'string')) {
      return value.map(String);
    }
    return JSON.stringify(value, null, 2);
  }
  if (value !== null && typeof value === 'object') {
    return JSON.stringify(value, null, 2);
  }
  if (value === null || value === undefined) return '';
  return String(value);
}

export function buildDraftFromSettings(settings: GuildSettings): DraftValues {
  const draft: DraftValues = {};
  for (const [key, value] of Object.entries(settings)) {
    if (Array.isArray(value) && isMultiIdField(key)) {
      draft[key] = value.map(String);
    } else if (Array.isArray(value) || (value !== null && typeof value === 'object')) {
      draft[key] = JSON.stringify(value, null, 2);
    } else {
      draft[key] = serializeSettingForDraft(value);
    }
  }
  return draft;
}

export interface ParsedSettingResult {
  ok: true;
  value: SettingValue;
}

export interface ParsedSettingError {
  ok: false;
  error: string;
}

export function parseAndValidateSetting(
  key: string,
  raw: string | boolean | string[],
  original: SettingValue,
): ParsedSettingResult | ParsedSettingError {
  const label = formatSettingLabel(key);

  if (typeof original === 'boolean') {
    return { ok: true, value: Boolean(raw) };
  }

  if (isMultiIdField(key)) {
    const arr = Array.isArray(raw) ? raw.map(String).filter(Boolean) : [];
    const deduped = [...new Set(arr)];
    return { ok: true, value: deduped };
  }

  if (isIdField(key)) {
    const str = typeof raw === 'string' ? raw.trim() : '';
    return { ok: true, value: str || null };
  }

  if (Array.isArray(original)) {
    const text = typeof raw === 'string' ? raw.trim() : '';
    if (!text) {
      return { ok: false, error: `${label} must be a valid JSON array.` };
    }
    try {
      const parsed: unknown = JSON.parse(text);
      if (!Array.isArray(parsed)) {
        return { ok: false, error: `${label} must remain a JSON array ([...]).` };
      }
      return { ok: true, value: parsed };
    } catch {
      return { ok: false, error: `${label} contains invalid JSON syntax.` };
    }
  }

  if (original !== null && typeof original === 'object') {
    const text = typeof raw === 'string' ? raw.trim() : '';
    if (!text) {
      return { ok: false, error: `${label} must be a valid JSON object.` };
    }
    try {
      const parsed: unknown = JSON.parse(text);
      if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
        return { ok: false, error: `${label} must remain a JSON object ({...}).` };
      }
      return { ok: true, value: parsed as Record<string, unknown> };
    } catch {
      return { ok: false, error: `${label} contains invalid JSON syntax.` };
    }
  }

  if (typeof original === 'number') {
    const text = typeof raw === 'string' ? raw.trim() : String(raw ?? '').trim();
    if (text === '') {
      return { ok: false, error: `${label} cannot be empty; enter a whole number.` };
    }
    const num = Number(text);
    if (!Number.isSafeInteger(num)) {
      return { ok: false, error: `${label} must be a whole number.` };
    }
    return { ok: true, value: num };
  }

  const text = typeof raw === 'string' ? raw : String(raw ?? '');
  if (original === null && text.trim() === '') {
    return { ok: true, value: null };
  }
  return { ok: true, value: text };
}

export interface PatchComputation {
  patch: GuildSettings;
  changedKeys: string[];
  fieldErrors: Record<string, string>;
  formError: string | null;
}

export function computeSettingsPatch(
  draft: DraftValues,
  current: GuildSettings,
): PatchComputation {
  const patch: GuildSettings = {};
  const changedKeys: string[] = [];
  const fieldErrors: Record<string, string> = {};

  for (const [key, original] of Object.entries(current)) {
    const raw = draft[key] ?? serializeSettingForDraft(original);
    const parsed = parseAndValidateSetting(key, raw, original);
    if (!parsed.ok) {
      fieldErrors[key] = parsed.error;
      continue;
    }
    if (!deepEqualNormalized(parsed.value, original)) {
      patch[key] = parsed.value;
      changedKeys.push(key);
    }
  }

  let formError: string | null = null;
  if (Object.keys(fieldErrors).length > 0) {
    const firstKey = Object.keys(fieldErrors)[0];
    formError = fieldErrors[firstKey];
  } else if (changedKeys.length > MAX_SETTINGS_PATCH_KEYS) {
    formError = `Save at most ${MAX_SETTINGS_PATCH_KEYS} changed settings at a time (currently ${changedKeys.length}).`;
  }

  return { patch, changedKeys, fieldErrors, formError };
}

export function isValidSnowflake(value: string): boolean {
  return SNOWFLAKE_RE.test(value.trim());
}

export const DISCORD_SENSOR_ORIGIN = 'https://discord-sensor.com';

export function buildDiscordSensorUrl(rawId: string): string | null {
  const id = extractSnowflakeInput(rawId);
  if (!SNOWFLAKE_RE.test(id)) return null;
  return `${DISCORD_SENSOR_ORIGIN}/users/${id}`;
}

export function extractSnowflakeInput(raw: string): string {
  const trimmed = raw.trim();
  if (SNOWFLAKE_RE.test(trimmed)) return trimmed;
  const mentionMatch = trimmed.match(/^<[@#][!&]?([1-9][0-9]{0,19})>$/);
  if (mentionMatch) return mentionMatch[1];
  const urlMatch = trimmed.match(/\/([1-9][0-9]{15,19})(?:\/|$)/);
  if (urlMatch) return urlMatch[1];
  return trimmed;
}

export function sanitizePublicUrl(raw: unknown, fallback = '/'): string {
  if (typeof raw !== 'string' || !raw.trim()) return fallback;
  const trimmed = raw.trim();
  if (trimmed.startsWith('/') && !trimmed.startsWith('//')) {
    return trimmed;
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === 'https:' || parsed.protocol === 'http:') {
      return parsed.href;
    }
  } catch {
    return fallback;
  }
  return fallback;
}

export function sanitizeAvatarUrl(raw: unknown): string | null {
  if (typeof raw !== 'string' || !raw.trim()) return null;
  const trimmed = raw.trim();
  if (
    trimmed.startsWith('/src/assets/') ||
    trimmed.startsWith('/assets/') ||
    trimmed.startsWith('/public/assets/')
  ) {
    return trimmed;
  }
  if (LIVE_AVATAR_PRESET_RE.test(trimmed)) {
    return trimmed.toLowerCase();
  }
  if (trimmed.length <= 2_200_000 && (SAFE_DATA_IMAGE_RE.test(trimmed) || SAFE_DATA_VIDEO_RE.test(trimmed))) {
    return trimmed;
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === 'https:' && ALLOWED_AVATAR_HOSTS.has(parsed.hostname)) {
      return parsed.href;
    }
  } catch {
    return null;
  }
  return null;
}

export function sanitizeMediaUrl(raw: unknown): { url: string; kind: 'gif' | 'video' } | null {
  if (typeof raw !== 'string' || !raw.trim()) return null;
  const trimmed = raw.trim();
  if (trimmed.length <= 3_000_000 && SAFE_DATA_VIDEO_RE.test(trimmed)) {
    return { url: trimmed, kind: 'video' };
  }
  if (trimmed.length <= 3_000_000 && SAFE_DATA_IMAGE_RE.test(trimmed)) {
    return { url: trimmed, kind: 'gif' };
  }
  if (
    (trimmed.startsWith('/src/assets/') ||
      trimmed.startsWith('/assets/') ||
      trimmed.startsWith('/public/assets/')) &&
    !trimmed.includes('..')
  ) {
    const lower = trimmed.toLowerCase();
    const kind = lower.endsWith('.mp4') || lower.endsWith('.webm') ? 'video' : 'gif';
    return { url: trimmed, kind };
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === 'https:' && ALLOWED_AVATAR_HOSTS.has(parsed.hostname)) {
      const lower = parsed.pathname.toLowerCase();
      const kind = lower.endsWith('.mp4') || lower.endsWith('.webm') ? 'video' : 'gif';
      return { url: parsed.href, kind };
    }
  } catch {
    return null;
  }
  return null;
}

export function isVideoSource(url: string | null | undefined): boolean {
  if (!url) return false;
  const lower = url.toLowerCase();
  return (
    lower.startsWith('data:video/') ||
    lower.endsWith('.mp4') ||
    lower.endsWith('.webm') ||
    lower.includes('.mp4?') ||
    lower.includes('.webm?')
  );
}

export interface XpProgress {
  current: number;
  required: number;
  percent: number;
}

export function computeXpProgress(xpInto: unknown, xpRequired: unknown): XpProgress {
  const rawInto = Number(xpInto);
  const rawRequired = Number(xpRequired);
  const required = Number.isFinite(rawRequired) && rawRequired > 0 ? Math.floor(rawRequired) : 1;
  const current = Number.isFinite(rawInto) && rawInto >= 0 ? Math.floor(rawInto) : 0;
  const clampedPercent = Math.min(100, Math.max(0, Math.round((current / required) * 100)));
  return { current, required, percent: clampedPercent };
}

export function mergeUniqueBadges(
  primary: BadgeInput[] | undefined,
  secondary: BadgeInput[] | undefined,
): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const item of [...(primary ?? []), ...(secondary ?? [])]) {
    const label =
      typeof item === 'string'
        ? item.trim()
        : item && typeof item === 'object' && typeof item.name === 'string'
          ? item.name.trim()
          : '';
    if (label && !seen.has(label)) {
      seen.add(label);
      result.push(label);
    }
  }
  return result;
}

export function formatSafeCount(value: unknown, fallback = 0): string {
  const num = Number(value);
  if (!Number.isFinite(num)) return fallback.toLocaleString();
  return num.toLocaleString();
}
