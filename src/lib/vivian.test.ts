import test from 'node:test';
import assert from 'node:assert/strict';
import {
  buildDraftFromSettings,
  buildDiscordSensorUrl,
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
  sanitizeMediaUrl,
  sanitizePublicUrl,
} from './vivian';
import {
  applyChessMove,
  chooseBestChessMove,
  createInitialChessState,
  getLegalChessMoves,
} from './games/chess';
import {
  applyCheckersMove,
  createInitialCheckersState,
  getLegalCheckersMoves,
} from './games/checkers';
import {
  createInitialConnect4State,
  dropConnect4Disc,
} from './games/boardGames';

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

test('URL sanitizers block unsafe schemes and svg+xml while allowing presets, gifs, and mp4s', () => {
  assert.equal(sanitizePublicUrl('javascript:alert(1)', '/'), '/');
  assert.equal(sanitizePublicUrl('https://vivian.lat/profile.html', '/'), 'https://vivian.lat/profile.html');
  assert.equal(sanitizeAvatarUrl(null), null);
  assert.equal(sanitizeAvatarUrl('not a url'), null);
  assert.equal(sanitizeAvatarUrl('https://evil.example/a.png'), null);
  assert.equal(sanitizeAvatarUrl('data:image/svg+xml;base64,PHN2Zz4='), null);
  assert.equal(sanitizeAvatarUrl('live:sunrise'), 'live:sunrise');
  assert.equal(
    sanitizeAvatarUrl('https://cdn.discordapp.com/avatars/1/2.png'),
    'https://cdn.discordapp.com/avatars/1/2.png',
  );
  assert.equal(
    sanitizeAvatarUrl('/src/assets/images/avatar_member_elena_1797099015516.jpg'),
    '/src/assets/images/avatar_member_elena_1797099015516.jpg',
  );
  assert.deepEqual(sanitizeMediaUrl('https://media.tenor.com/demo/win.mp4'), {
    url: 'https://media.tenor.com/demo/win.mp4',
    kind: 'video',
  });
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

test('Chess engine generates 20 opening moves and detects Fool Mate checkmate', () => {
  let game = createInitialChessState();
  assert.equal(getLegalChessMoves(game).length, 20);

  const play = (fr: number, fc: number, tr: number, tc: number) => {
    const move = getLegalChessMoves(game).find(
      (m) => m.fromRow === fr && m.fromCol === fc && m.toRow === tr && m.toCol === tc,
    );
    assert.ok(move, `Expected legal move (${fr},${fc})->(${tr},${tc})`);
    game = applyChessMove(game, move);
  };

  // 1. f3 e5 2. g4 Qh4#
  play(6, 5, 5, 5);
  play(1, 4, 3, 4);
  play(6, 6, 4, 6);
  play(0, 3, 4, 7);

  assert.equal(game.status, 'checkmate');
  assert.equal(game.winner, 'b');
  assert.equal(chooseBestChessMove(game), null);
});

test('Checkers engine enforces mandatory captures over quiet moves', () => {
  const state = createInitialCheckersState();
  assert.equal(getLegalCheckersMoves(state).length, 7);

  // Set up a position where white has a mandatory jump
  state.board[4][3] = { color: 'b', king: false };
  state.board[5][2] = { color: 'w', king: false };
  const moves = getLegalCheckersMoves(state);
  assert.ok(moves.every((m) => m.captures.length === 1));
  const after = applyCheckersMove(state, moves[0]);
  assert.equal(after.board[4][3], null);
});

test('Connect Four detects vertical 4-in-a-row wins cleanly', () => {
  let c4 = createInitialConnect4State();
  for (let i = 0; i < 3; i += 1) {
    c4 = dropConnect4Disc(c4, 3);
    c4 = dropConnect4Disc(c4, 4);
  }
  c4 = dropConnect4Disc(c4, 3);
  assert.equal(c4.status, 'won');
  assert.equal(c4.winner, 1);
  assert.equal(c4.winningCells.length, 4);
});

test('buildDiscordSensorUrl enforces strict numeric snowflake IDs on discord-sensor.com', () => {
  assert.equal(
    buildDiscordSensorUrl('8852533129'),
    'https://discord-sensor.com/users/8852533129',
  );
  assert.equal(
    buildDiscordSensorUrl('<@!8852533129>'),
    'https://discord-sensor.com/users/8852533129',
  );
  assert.equal(buildDiscordSensorUrl('../../etc/passwd'), null);
  assert.equal(buildDiscordSensorUrl('https://evil.example/8852533129?x=1#y'), null);
  assert.equal(buildDiscordSensorUrl('012345'), null);
});

test('Chess engine detects insufficient material and 50-move rule draws', () => {
  const emptyBoard = () =>
    Array.from({ length: 8 }, () => Array<ReturnType<typeof createInitialChessState>['board'][0][0]>(8).fill(null));

  // King + Bishop vs King (after capturing enemy pawn) -> insufficient material draw
  const insuff = createInitialChessState();
  insuff.board = emptyBoard();
  insuff.board[7][4] = { color: 'w', type: 'k' };
  insuff.board[5][4] = { color: 'w', type: 'b' };
  insuff.board[4][3] = { color: 'b', type: 'p' };
  insuff.board[0][4] = { color: 'b', type: 'k' };
  insuff.castling = { wK: false, wQ: false, bK: false, bQ: false };
  const capMove = getLegalChessMoves(insuff).find((m) => m.toRow === 4 && m.toCol === 3);
  assert.ok(capMove);
  const afterInsuff = applyChessMove(insuff, capMove);
  assert.equal(afterInsuff.status, 'stalemate');
  assert.equal(afterInsuff.winner, 'draw');

  // 50-move clock reaching 100 on quiet move -> draw
  const fifty = createInitialChessState();
  fifty.board = emptyBoard();
  fifty.board[7][4] = { color: 'w', type: 'k' };
  fifty.board[7][0] = { color: 'w', type: 'r' };
  fifty.board[0][4] = { color: 'b', type: 'k' };
  fifty.castling = { wK: false, wQ: false, bK: false, bQ: false };
  fifty.halfmoveClock = 99;
  const quietMove = getLegalChessMoves(fifty).find(
    (m) => m.fromRow === 7 && m.fromCol === 0 && m.toRow === 6 && m.toCol === 0,
  );
  assert.ok(quietMove);
  const afterFifty = applyChessMove(fifty, quietMove);
  assert.equal(afterFifty.halfmoveClock, 100);
  assert.equal(afterFifty.status, 'stalemate');
  assert.equal(afterFifty.winner, 'draw');
});

test('Chess AI evaluates capture replies even when opponent has many legal moves', () => {
  const state = createInitialChessState();
  state.board = Array.from({ length: 8 }, () => Array(8).fill(null));
  state.castling = { wK: false, wQ: false, bK: false, bQ: false };
  state.turn = 'b';
  // White has Queen + Rook + Bishops giving >30 legal moves; Black queen is under threat and can capture free pawn or retreat
  state.board[7][4] = { color: 'w', type: 'k' };
  state.board[7][0] = { color: 'w', type: 'r' };
  state.board[7][7] = { color: 'w', type: 'r' };
  state.board[6][3] = { color: 'w', type: 'q' };
  state.board[5][2] = { color: 'w', type: 'b' };
  state.board[0][4] = { color: 'b', type: 'k' };
  state.board[3][4] = { color: 'b', type: 'q' }; // attacked by bishop on c3? (row 5 col 2 -> diag (4,3),(3,4))!

  const best = chooseBestChessMove(state);
  assert.ok(best);
  // Black must either capture the attacking bishop on c3 or move its queen away from (3,4)
  assert.equal(best.fromRow, 3);
  assert.equal(best.fromCol, 4);
});

