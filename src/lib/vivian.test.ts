import test from 'node:test';
import assert from 'node:assert/strict';
import {
  buildDraftFromSettings,
  categorizeSetting,
  computeSettingsPatch,
  computeXpProgress,
  deepEqualNormalized,
  detectMusicPlatform,
  extractSnowflakeInput,
  findOrphanedIds,
  formatDuration,
  formatSettingLabel,
  isValidSnowflake,
  mergeUniqueBadges,
  parseAndValidateSetting,
  sanitizeAvatarUrl,
  sanitizePublicUrl,
} from './vivian';

test('formatSettingLabel strips _id/_ids and capitalizes cleanly', () => {
  assert.equal(formatSettingLabel('welcome_channel_id'), 'Welcome channel');
  assert.equal(formatSettingLabel('staff_role_ids'), 'Staff role');
  assert.equal(formatSettingLabel('auto_role_ids'), 'Auto role');
  assert.equal(formatSettingLabel('xp_cooldown_seconds'), 'Xp cooldown seconds');
});

test('categorizeSetting places moderation, antiraid, ids, modules, economy, and schedules accurately', () => {
  assert.equal(categorizeSetting('moderate_links_enabled'), 'Moderation');
  assert.equal(categorizeSetting('moderate_antiraid_enabled'), 'Moderation');
  assert.equal(categorizeSetting('antiraid_join_threshold'), 'Moderation');
  assert.equal(categorizeSetting('jail_role_id'), 'Moderation');
  assert.equal(categorizeSetting('welcome_channel_id'), 'Channels and roles');
  assert.equal(categorizeSetting('auto_role_ids'), 'Channels and roles');
  assert.equal(categorizeSetting('level_up_channel_id'), 'Channels and roles');
  assert.equal(categorizeSetting('leveling_enabled'), 'Community modules');
  assert.equal(categorizeSetting('ai_assistant_enabled'), 'Community modules');
  assert.equal(categorizeSetting('currency_name'), 'Economy and appearance');
  assert.equal(categorizeSetting('daily_reset_hour'), 'Schedules');
});

test('formatDuration and detectMusicPlatform format time and identify audio sources', () => {
  assert.equal(formatDuration(215), '3:35');
  assert.equal(formatDuration(3665), '1:01:05');
  assert.equal(detectMusicPlatform('https://music.yandex.ru/album/123/track/456'), 'Yandex Music');
  assert.equal(detectMusicPlatform('https://open.spotify.com/track/xyz'), 'Spotify');
  assert.equal(detectMusicPlatform('https://soundcloud.com/artist/track'), 'SoundCloud');
  assert.equal(detectMusicPlatform('lofi beats to study'), 'YouTube Search');
});

test('parseAndValidateSetting rejects empty string for number fields instead of coercing to 0', () => {
  const emptyRes = parseAndValidateSetting('xp_cooldown_seconds', '', 45);
  assert.equal(emptyRes.ok, false);

  const floatRes = parseAndValidateSetting('xp_cooldown_seconds', '12.5', 45);
  assert.equal(floatRes.ok, false);

  const validRes = parseAndValidateSetting('xp_cooldown_seconds', '60', 45);
  assert.deepEqual(validRes, { ok: true, value: 60 });
});

test('parseAndValidateSetting enforces JSON structural match (array vs object)', () => {
  const badObj = parseAndValidateSetting('quiet_hours', '[1, 2]', { start: 23, end: 7 });
  assert.equal(badObj.ok, false);

  const badArr = parseAndValidateSetting('blocked_words', '{"a": 1}', ['spam']);
  assert.equal(badArr.ok, false);

  const validObj = parseAndValidateSetting('quiet_hours', '{"end": 8, "start": 22}', {
    start: 23,
    end: 7,
  });
  assert.deepEqual(validObj, { ok: true, value: { end: 8, start: 22 } });
});

test('deepEqualNormalized ignores key order in objects so untouched JSON is not marked dirty', () => {
  assert.equal(
    deepEqualNormalized({ a: 1, b: { x: 10, y: 20 } }, { b: { y: 20, x: 10 }, a: 1 }),
    true,
  );
  assert.equal(deepEqualNormalized([1, 2], [2, 1]), false);
});

test('computeSettingsPatch detects only real changes and enforces 30-key limit', () => {
  const current = {
    leveling_enabled: true,
    xp_cooldown_seconds: 45,
    quiet_hours: { start: 23, end: 7 },
    mod_role_ids: ['111'],
  };
  const draft = buildDraftFromSettings(current);
  draft.quiet_hours = JSON.stringify({ end: 7, start: 23 }, null, 2);
  let res = computeSettingsPatch(draft, current);
  assert.equal(res.changedKeys.length, 0);
  assert.equal(res.formError, null);

  draft.leveling_enabled = false;
  draft.xp_cooldown_seconds = '90';
  res = computeSettingsPatch(draft, current);
  assert.deepEqual(res.changedKeys, ['leveling_enabled', 'xp_cooldown_seconds']);
  assert.deepEqual(res.patch, { leveling_enabled: false, xp_cooldown_seconds: 90 });

  const manyCurrent: Record<string, number> = {};
  for (let i = 0; i < 31; i += 1) manyCurrent[`k_${i}`] = 1;
  const manyDraft = buildDraftFromSettings(manyCurrent);
  for (let i = 0; i < 31; i += 1) manyDraft[`k_${i}`] = '2';
  const tooMany = computeSettingsPatch(manyDraft, manyCurrent);
  assert.match(tooMany.formError ?? '', /at most 30/i);
});

test('findOrphanedIds surfaces deleted channel or role IDs instead of dropping silently', () => {
  const orphans = findOrphanedIds(['100', '999'], [{ id: '100', label: '#general' }]);
  assert.deepEqual(orphans, ['999']);
});

test('snowflake validation and mention/URL extraction work reliably', () => {
  assert.equal(isValidSnowflake('108492019482710016'), true);
  assert.equal(isValidSnowflake('0123'), false);
  assert.equal(isValidSnowflake('abc'), false);
  assert.equal(extractSnowflakeInput('<@!90128471928371001>'), '90128471928371001');
  assert.equal(extractSnowflakeInput('<#108492019482710016>'), '108492019482710016');
});

test('URL sanitizers block javascript: and untrusted avatar origins without throwing', () => {
  assert.equal(sanitizePublicUrl('javascript:alert(1)', '/'), '/');
  assert.equal(sanitizePublicUrl('https://vivian.lat/profile.html', '/'), 'https://vivian.lat/profile.html');
  assert.equal(sanitizeAvatarUrl(null), null);
  assert.equal(sanitizeAvatarUrl('not a url'), null);
  assert.equal(sanitizeAvatarUrl('https://evil.example/a.png'), null);
  assert.equal(
    sanitizeAvatarUrl('https://cdn.discordapp.com/avatars/1/2.png'),
    'https://cdn.discordapp.com/avatars/1/2.png',
  );
  assert.equal(
    sanitizeAvatarUrl('/src/assets/images/avatar_member_elena_1797099015516.jpg'),
    '/src/assets/images/avatar_member_elena_1797099015516.jpg',
  );
});

test('computeXpProgress prevents NaN and clamps invalid ratios safely', () => {
  assert.deepEqual(computeXpProgress(undefined, undefined), {
    current: 0,
    required: 1,
    percent: 0,
  });
  assert.deepEqual(computeXpProgress(490, 600), {
    current: 490,
    required: 600,
    percent: 82,
  });
  assert.deepEqual(computeXpProgress(900, 600), {
    current: 900,
    required: 600,
    percent: 100,
  });
});

test('mergeUniqueBadges handles strings and objects without [object Object]', () => {
  const merged = mergeUniqueBadges(
    ['Founder', { name: 'Night Owl' }],
    ['Night Owl', 'Collector'],
  );
  assert.deepEqual(merged, ['Founder', 'Night Owl', 'Collector']);
});
