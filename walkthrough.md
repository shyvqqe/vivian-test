# Security Summary

**Reviewed Files**: 22 (Node.js/Express server, React frontend, companion Rust bot services, and legacy static scripts)  
**Issues Resolved**: 11

### Issues Resolved
| Area | File | Line | What Was Happening | Impact | Status | How It Was Fixed |
|---|---|---|---|---|---|---|
| Automatic Admin Sign-In | `server.ts` | 102 | Every unauthenticated visitor automatically received an authenticated curator session (`Elena Rostova`) without signing in. | Critical | Fixed | Removed auto-login from `getSession`, enforced `401` on protected endpoints when unauthenticated, and restricted sign-in to explicit `POST`/`GET /auth/login` with session ID rotation. |
| Missing Server Permission Checks on Music Controls | `server.ts`, `src/web/mod.rs`, `rust-bot/src/web/mod.rs` | 1174 / 612 / 645 | Music queue read and control routes checked only sign-in status without verifying `Manage Server` permission for the target guild, and `server.ts` did not track Discord guild memberships. | High | Fixed | Stored manageable guild IDs during Discord OAuth callback and enforced `userCanManageGuild` / `user_can_manage_guild` on guild settings, logs, and music endpoints. |
| Object Prototype Injection & Unvalidated Settings | `server.ts` | 740 | Settings patch merging could accept prototype keys or malformed nested payloads (`blocked_domains`, `quiet_hours`, out-of-range integers). | High | Fixed | Blocked `__proto__`, `constructor`, and `prototype` keys using `Object.hasOwn`, validated domain entries and `quiet_hours` fields strictly, and enforced integer bounds. |
| Unsafe Outbound URL Fetching in Music Lookup | `server.ts`, `src/music.rs`, `rust-bot/src/music.rs` | 216 / 51 / 674 | User-supplied URLs (including crafted `music.yandex` and `vk.com` query-string URLs) could target loopback, private networks, or cloud metadata endpoints. | High | Fixed | Added strict HTTP(S) URL parsing rejecting loopback, private, link-local, and credentialed URLs, and restricted Yandex Music and VK Music metadata fetches to exact `https://` allowlisted domains. |
| Command Flag Injection in Media Metadata Lookup | `src/music.rs` | 172 | `yt-dlp` received user search targets without an option-terminator (`--`), allowing values starting with `-` to be parsed as CLI flags. | High | Fixed | Rejected targets starting with `-` and inserted `--` before the target argument in `query_ytdlp`. |
| Weak OAuth State Cookie Verification | `src/web/mod.rs`, `rust-bot/src/web/mod.rs` | 229 / 253 | OAuth callback checked `Cookie` header using substring matching instead of exact cookie parsing and HMAC signature verification, and did not clear the one-time cookie. | High | Fixed | Extracted exact `vivian_oauth` cookie value, verified HMAC signature and constant-time equality, and cleared `vivian_oauth` (`Max-Age=0`) on callback. |
| Request Forgery & Cookie Parsing Crashes | `server.ts`, `src/web/mod.rs`, `rust-bot/src/web/mod.rs` | 63 / 155 / 156 | Malformed `%` encoding in `Cookie` headers threw unhandled `URIError` exceptions; CSRF comparison used non-constant-time `==`, and `POST` routes lacked `Origin`/`Referer` host validation. | Medium | Fixed | Wrapped cookie decoding in `try/catch`, implemented constant-time token comparison, enforced `verifySameOrigin` on all state-changing `POST` routes, and set `HttpOnly; SameSite=None; Secure; Partitioned` over HTTPS. |
| Wall & Like Bypass on Private Profiles | `server.ts`, `src/web/mod.rs`, `rust-bot/src/web/mod.rs` | 1425 / 1004 / 1060 | Wall posting and like endpoints mutated member wall records without checking whether server public profiles or the member's profile were enabled. | Medium | Fixed | Enforced `public_profiles_enabled` and `member.public_profile` before mutating wall posts or likes, and added character limits for profile `mood` (60) and `status_text` (200). |
| Queue & Query Resource Exhaustion | `server.ts`, `src/web/mod.rs`, `rust-bot/src/web/mod.rs` | 1290 / 797 / 820 | Music enqueue accepted unbounded query strings and unlimited queue growth without validation. | Medium | Fixed | Capped track queries at 300 characters, capped queue size at 100 tracks, and returned `400` on invalid `loop_mode` values. |
| API Key Passed in URL Query String | `rust-bot/src/security.rs` | 922 | Gemini API key was appended to the request URL (`?key=...`), risking exposure in HTTP/proxy logs. | Medium | Fixed | Moved the API key into the `x-goog-api-key` HTTP request header. |
| Unhandled Avatar URL Crash in Profile Script | `src/web/assets/profile.js` | 57 | Calling `new URL(data.avatar_url)` threw an unhandled `TypeError` for `null`, empty, or relative avatar URLs, halting DOM rendering. | Low | Fixed | Guarded URL parsing in a `try/catch` block with a relative base and restricted rendering to Discord CDN or local asset paths. |

### Safeguards Verified
| Area | File | How It's Protected |
|---|---|---|
| Secrets & Environment Variables | `.env.example`, `server.ts`, `src/config.rs` | Credentials remain in server environment variables (`DISCORD_CLIENT_SECRET`, `SESSION_SECRET`, `GEMINI_API_KEY`, `VIRUSTOTAL_API_KEY`) and are never sent to browser clients. |
| Safe UI Rendering | `src/components/*.tsx`, `src/web/assets/*.js` | React JSX text bindings and DOM `textContent` / `createElement` are used throughout with no raw HTML injection sinks. |
| Dependency Security | `package.json`, `bun.lock` | Read-only package audit (`bun audit`) checked 262 packages and reported 0 known vulnerabilities. |

---

## PoC Verification

### Unauthenticated Auto-Login Bypass

#### Summary
| Field | Value |
|---|---|
| Issue Type | Missing Authentication Enforcement |
| Impact | Critical |
| Affected File | `server.ts:102` |
| Test Scenario | `GET /api/guilds` and `GET /api/session` with no session cookie |

#### How It Was Fixed
Removed automatic session creation from `getSession(req)`. Unauthenticated requests now receive `null` and protected endpoints reject them with HTTP `401`. Explicit sign-in via `POST /auth/login` (or Discord OAuth when configured) creates and rotates a fresh `vivian_sid` cookie.

#### Step-by-Step Trace
| Step | What Happens in the Code | Outcome |
|---|---|---|
| 1 | Unauthenticated `GET /api/guilds` arrives at `server.ts:1083` without `vivian_sid`. | Request enters handler |
| 2 | `getSession(req)` (`server.ts:102`) reads `cookies['vivian_sid']`, finds `undefined`, and returns `null`. | No fallback session minted |
| 3 | Handler checks `if (!session || !session.authenticated)` (`server.ts:1085`) and returns `401`. | **Handled Safely** |

#### Conclusion
**Fix Verified** - Visitors without a valid signed-in session cookie can no longer read or modify server configurations.

---

### Prototype Property Injection in Settings Patch

#### Summary
| Field | Value |
|---|---|
| Issue Type | Unsafe Object Key Merging |
| Impact | High |
| Affected File | `server.ts:759` |
| Test Scenario | `POST /api/guilds/108492019482710016/settings` with `{"patch":{"__proto__":{"polluted":true}}}` or `{"patch":{"constructor":"x"}}` |

#### How It Was Fixed
Added explicit rejection of `__proto__`, `constructor`, and `prototype` keys alongside `Object.hasOwn(existing.settings, key)` in `validateAndNormalizePatch`, plus strict structural checks on nested `blocked_domains` and `quiet_hours`.

#### Step-by-Step Trace
| Step | What Happens in the Code | Outcome |
|---|---|---|
| 1 | Authenticated manager sends `POST /api/guilds/:id/settings` (`server.ts:1117`) with valid CSRF token. | Request reaches validation |
| 2 | `validateAndNormalizePatch` iterates `Object.entries(rawPatch)` and hits the guard at `server.ts:760-767`. | Special key matched and rejected |
| 3 | Returns `{ ok: false, error: 'Unknown setting "__proto__".' }` -> HTTP `400`. | **Handled Safely** |

#### Conclusion
**Fix Verified** - Prototype keys and unknown fields are rejected before touching persisted settings state.

---

### Unsafe Outbound URL Fetching in Music Lookup

#### Summary
| Field | Value |
|---|---|
| Issue Type | Unvalidated Outbound Request Target |
| Impact | High |
| Affected File | `server.ts:242`, `src/music.rs:79`, `rust-bot/src/music.rs:702` |
| Test Scenario | Enqueue `http://169.254.169.254/latest/meta-data/?music.yandex` or `http://127.0.0.1:8080/m.vk.com/` |

#### How It Was Fixed
Replaced substring-only platform routing with full URL parsing (`new URL` / `url::Url::parse`) checking `http:`/`https:` schemes, rejecting embedded credentials, blocking loopback/private/link-local hosts and IP ranges, and enforcing exact allowlisted domains for Yandex Music and VK Music HTML fetches.

#### Step-by-Step Trace
| Step | What Happens in the Code | Outcome |
|---|---|---|
| 1 | Metadata URL reaches `validateSafeExternalHttpUrl` (`server.ts:242`) or `validate_yandex_music_url` (`src/music.rs:94`). | Parsed into scheme + hostname |
| 2 | `isBlockedInternalHostname` (`server.ts:216`) / `is_blocked_internal_host` (`src/music.rs:51`) detects `169.254.169.254` / `127.0.0.1`. | Internal IP rejected |
| 3 | Returns `null` / `None` -> `400 Bad Request` (`server.ts:1307`) or aborted lookup (`src/music.rs:117`). | **Handled Safely** |

#### Conclusion
**Fix Verified** - Crafted URLs referencing internal services or metadata endpoints cannot trigger outbound requests.

---

### Command Flag Injection in Media Metadata Lookup

#### Summary
| Field | Value |
|---|---|
| Issue Type | CLI Argument Injection |
| Impact | High |
| Affected File | `src/music.rs:172` |
| Test Scenario | Track lookup target `--exec "touch /tmp/pwn"` passed to `query_ytdlp` |

#### How It Was Fixed
Added an explicit guard rejecting targets starting with `-` and inserted `"--"` before `target` in the `tokio::process::Command` argument list.

#### Step-by-Step Trace
| Step | What Happens in the Code | Outcome |
|---|---|---|
| 1 | `query_ytdlp` (`src/music.rs:172`) receives `--exec ...`. | Enters target validation |
| 2 | `if target.starts_with('-') { return None; }` immediately exits before spawning `yt-dlp`, and `"--"` precedes `target` in `.args([...])`. | Option parsing prevented |
| 3 | No subprocess spawned for option-like inputs. | **Handled Safely** |

#### Conclusion
**Fix Verified** - Search queries cannot be interpreted as `yt-dlp` command-line flags.

---

### Missing Server Permission Checks on Music Endpoints

#### Summary
| Field | Value |
|---|---|
| Issue Type | Broken Object-Level Authorization |
| Impact | High |
| Affected File | `server.ts:1174`, `src/web/mod.rs:612`, `rust-bot/src/web/mod.rs:645` |
| Test Scenario | Signed-in user without `Manage Server` calls `GET /api/guilds/310482910482910464/music` or `POST .../music/action` |

#### How It Was Fixed
Added `userCanManageGuild` / `user_can_manage_guild` permission verification to both music read and music control handlers across Node and Rust web servers.

#### Step-by-Step Trace
| Step | What Happens in the Code | Outcome |
|---|---|---|
| 1 | Authenticated user without guild management permission hits `/api/guilds/:id/music` (`server.ts:1174` or `src/web/mod.rs:612`). | Session verified |
| 2 | `userCanManageGuild` / `user_can_manage_guild` checks user's manageable guilds list (`0x20` or `0x8` bits). | Permission check returns `false` |
| 3 | Handler responds with HTTP `403 Manage Server permission required.` | **Handled Safely** |

#### Conclusion
**Fix Verified** - Users can only view or control music queues for servers they are authorized to manage.

---

### Weak OAuth State Cookie Verification

#### Summary
| Field | Value |
|---|---|
| Issue Type | State Token Validation Bypass |
| Impact | High |
| Affected File | `src/web/mod.rs:229`, `rust-bot/src/web/mod.rs:253` |
| Test Scenario | `GET /auth/callback?code=abc&state=forged` with `Cookie: other=vivian_oauth=forged` |

#### How It Was Fixed
Replaced `Header` substring search (`s.contains(...)`) with structured cookie extraction (`extract_cookie`), constant-time equality against `state_param`, HMAC signature verification (`verify_signature`), and immediate clearing of the `vivian_oauth` cookie.

#### Step-by-Step Trace
| Step | What Happens in the Code | Outcome |
|---|---|---|
| 1 | Callback receives forged cookie/state pair (`src/web/mod.rs:229`). | Enters state check |
| 2 | `extract_cookie(&headers, "vivian_oauth")` finds no exact `vivian_oauth` cookie, or `verify_signature` rejects unsigned `state_param`. | Signature/cookie check fails |
| 3 | Clears `vivian_oauth` cookie and redirects to `/?error=oauth_csrf_mismatch`. | **Handled Safely** |

#### Conclusion
**Fix Verified** - Arbitrary substring cookies and unsigned OAuth state parameters are rejected during callback.

---

### Wall & Like Bypass on Disabled or Private Profiles

#### Summary
| Field | Value |
|---|---|
| Issue Type | Missing Privacy State Enforcement |
| Impact | Medium |
| Affected File | `server.ts:1425`, `src/web/mod.rs:1004`, `rust-bot/src/web/mod.rs:1060` |
| Test Scenario | `POST /api/public/guilds/310482910482910464/members/90128471928371001/wall` while `public_profiles_enabled` is `false` |

#### How It Was Fixed
Moved `public_profiles_enabled` and `member.public_profile` checks ahead of any wall post insertion or like counter mutation across Node and Rust backends.

#### Step-by-Step Trace
| Step | What Happens in the Code | Outcome |
|---|---|---|
| 1 | Signed-in user submits valid CSRF wall post (`server.ts:1425` / `src/web/mod.rs:1004`). | Guild lookup runs |
| 2 | Backend checks `if (!guild || guild.settings.public_profiles_enabled === false)` and `if !member.public_profile` before mutating `wall`. | Privacy flag enforced |
| 3 | Returns HTTP `403` without writing any wall post or like. | **Handled Safely** |

#### Conclusion
**Fix Verified** - Disabled or private member profiles cannot be mutated via wall post or like requests.
