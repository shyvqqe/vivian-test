export type SettingValue =
  | boolean
  | number
  | string
  | null
  | string[]
  | Record<string, unknown>
  | unknown[];

export type GuildSettings = Record<string, SettingValue>;

export type SettingCategory =
  | 'Community modules'
  | 'Channels and roles'
  | 'Moderation'
  | 'Economy and appearance'
  | 'Schedules';

export interface GuildSummary {
  id: string;
  name: string;
  member_count?: number;
  icon_label?: string;
}

export interface DiscordRole {
  id: string;
  name: string;
  managed: boolean;
  color?: string;
}

export interface DiscordChannel {
  id: string;
  name: string;
  kind: 'text' | 'voice' | 'category';
}

export interface GuildStats {
  messages: number;
  tracked_members: number;
  commands: number;
}

export interface GuildPayload {
  guild: {
    id: string;
    name: string;
    member_count: number;
  };
  stats: GuildStats;
  roles: DiscordRole[];
  channels: DiscordChannel[];
  settings: GuildSettings;
}

export interface SessionResponse {
  authenticated: boolean;
  csrf: string;
  user?: {
    id: string;
    username: string;
    display_name: string;
  };
}

export interface MemberStub {
  id: string;
  display_name: string;
  handle?: string;
}

export interface WallComment {
  id?: string;
  author: MemberStub | null;
  text: string;
  created_at?: string;
}

export interface WallPost {
  id?: string;
  author: MemberStub | null;
  text: string;
  likes: number;
  liked_by?: string[];
  created_at?: string;
  comments?: WallComment[];
}

export type BadgeInput = string | { name: string; id?: string };

export interface PinnedTrack {
  artist: string;
  title: string;
}

export interface PublicProfileData {
  id: string;
  display_name: string;
  handle?: string | null;
  avatar_url?: string | null;
  guild: {
    id: string;
    name: string;
  };
  mood?: string | null;
  status_text?: string | null;
  pinned_track?: PinnedTrack | null;
  level: number;
  messages: number;
  total_xp: number;
  friend_count: number;
  xp_into: number;
  xp_required: number;
  registered_at?: string | null;
  name_changes?: number;
  handle_changes?: number;
  badges?: BadgeInput[];
  economy?: {
    badges?: BadgeInput[];
    balance?: number;
    currency_name?: string;
  };
  relationship?: MemberStub | null;
  friends?: MemberStub[];
  wall?: WallPost[];
}

export interface UserInfoGroupEntry {
  guild_id: string;
  guild_name: string;
  member_id: string;
  source?: 'vivian' | 'discord-sensor.com';
}

export interface UserInfoDossier {
  id: string;
  name: string;
  handle: string | null;
  avatar_url: string | null;
  bio: string | null;
  registered_label: string;
  groups_total: number;
  total_messages: number;
  group_messages: number;
  name_changes: number;
  handle_changes: number;
  public_groups: UserInfoGroupEntry[];
  primary_public_guild_id: string | null;
  sensor_url: string;
  sensor_status: 'synced' | 'challenge' | 'unavailable';
  sensor_status_text: string;
  sensor_checked_at: string;
}

export type LoopMode = 'off' | 'track' | 'queue';

export interface MusicTrack {
  id: string;
  title: string;
  artist: string;
  source_url: string;
  source_platform: string;
  duration_seconds: number;
  requested_by: string;
}

export interface MusicState {
  guild_id: string;
  voice_channel_name: string | null;
  is_playing: boolean;
  is_paused: boolean;
  stay_247: boolean;
  volume: number;
  loop_mode: LoopMode;
  current: MusicTrack | null;
  queue: MusicTrack[];
}

export interface AuditLogEntry {
  id: string;
  action: string;
  actor_name: string;
  target_name: string;
  reason: string;
  created_at: string;
}

export interface PublicOverview {
  oauth_configured: boolean;
  redirect_uri: string;
  guilds_count: number;
  tracked_members: number;
  total_messages: number;
  total_commands: number;
  public_profiles_count: number;
  active_music_sessions: number;
}

export type GameKind = 'chess' | 'checkers' | 'connect4' | 'tictactoe';

export interface GameStatsRecord {
  wins: number;
  losses: number;
  draws: number;
}

export interface GameMediaReaction {
  id: string;
  title: string;
  kind: 'gif' | 'video' | 'preset';
  url?: string | null;
  preset_id?: string | null;
  author_name: string;
  game_kind: GameKind;
  created_at: string;
}

export interface GamesStateResponse {
  records: Record<GameKind, GameStatsRecord>;
  media_feed: GameMediaReaction[];
}
