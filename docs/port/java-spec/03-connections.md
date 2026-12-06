# 03 — Connections (HTTP, Mojang / Ely.by / Eclipse, MineSkin, services)

Source: SkinsRestorer commit `162ed40` (15.12.7-SNAPSHOT). All paths are relative to
`shared/src/main/java/net/skinsrestorer/shared/` unless prefixed with `api/` (=
`api/src/main/java/net/skinsrestorer/api/`) or given in full. Line numbers are those of the
pinned source.

Scope: everything under `connections/**`, plus the helpers that only exist to serve it
(`utils/RateLimitBackoff.java`, `utils/MetricsCounter.java`, `utils/ValidationUtil.java`,
`utils/UUIDUtils.java`, the URL helpers in `utils/SRHelpers.java`, `storage/HardcodedSkins.java`
and `shared/src/main/resources/hardcoded_skins.json`). The storage chain that *uses* these
calls is in `02-storage.md`; the config keys are fully tabled in `04-config.md`.

---

## 1. Overview of outbound services

| # | Service | Method | URL | Timeout (connect = read) | User-Agent | Metric | Code |
|---|---------|--------|-----|------|-----|-----|-----|
| 1 | Mojang bulk UUID (new) | POST | `https://api.minecraftservices.com/minecraft/profile/lookup/bulk/byname` | 5000 ms | plugin UA | `MOJANG_UUID` | `connections/MojangAPIImpl.java:56`, `connections/MojangBatchAPI.java:47` |
| 2 | Mojang bulk UUID (legacy) | POST | `https://api.mojang.com/profiles/minecraft` | 5000 ms | plugin UA | `MOJANG_UUID` | `MojangAPIImpl.java:57` |
| 3 | Eclipse UUID | GET | `https://eclipse.skinsrestorer.net/mojang/uuid/%playerName%` | 5000 ms | plugin UA | `ECLIPSE_UUID` | `MojangAPIImpl.java:50` |
| 4 | Ely.by UUID | GET | `https://account.ely.by/api/mojang/profiles/%playerName%` | 5000 ms | plugin UA | `ELYBY_UUID` | `MojangAPIImpl.java:51` |
| 5 | Eclipse profile | GET | `https://eclipse.skinsrestorer.net/mojang/skin/%uuid%` (uuid **with** dashes) | 5000 ms | plugin UA | `ECLIPSE_PROFILE` | `MojangAPIImpl.java:52`, `:282` |
| 6 | Mojang session profile | GET | `https://sessionserver.mojang.com/session/minecraft/profile/%uuid%?unsigned=false` (uuid **without** dashes) | 5000 ms | plugin UA | `MOJANG_PROFILE` | `MojangAPIImpl.java:53`, `:260` |
| 7 | Ely.by profile (name lookup) | GET | `https://account.ely.by/api/minecraft/session/profile/%uuid%` (no dashes) | 5000 ms | plugin UA | `ELYBY_PROFILE` | `MojangAPIImpl.java:54`, `:296` |
| 8 | Ely.by signed textures | GET | `https://skinsystem.ely.by/textures/signed/%playerName%` | 5000 ms | plugin UA | `ELYBY_PROFILE` | `MojangAPIImpl.java:55`, `:317` |
| 9 | MineSkin generate | POST | `https://api.mineskin.org/v2/generate` | 90000 ms | `SkinsRestorer/MineSkinAPI` | `MINESKIN_CALLS` | `connections/MineSkinAPIImpl.java:63-64`, `:207` |
| 10 | Axolotl URL decrypt | GET | `https://axolotl.skinsrestorer.net/mineskin/decrypt-url?encryptedUrl=<urlencoded>` | 30000 ms | `SkinsRestorer/MineSkinAPI` | — | `MineSkinAPIImpl.java:65`, `:233`, `:244` |
| 11 | Recommended skins list | GET | `https://cool-skins.skinsrestorer.net/list.json` | 20000 ms | plugin UA | — | `connections/RecommendationsService.java:36`, `:50` |
| 12 | Dump upload (bytebin) | POST | `https://bytebin.lucko.me/post` | 20000 ms | plugin UA | — | `connections/DumpService.java:53`, `:161` |

Placeholders `%playerName%` / `%uuid%` are substituted with plain `String.replace` — **no URL
encoding** (`MojangAPIImpl.java:189,199,260,282,296,317`). This is safe only because names
are validated first (§3) — except where they are not (see Quirks).

"plugin UA" = `SRPlugin.getUserAgent()` (`plugin/SRPlugin.java:421-423`):

```
"SkinsRestorer/%s (%s)".formatted(BuildData.VERSION, adapter.getPlatform())
```

`adapter.getPlatform()` is the `Platform` enum (`info/Platform.java:25-30`: `BUKKIT`, `FABRIC`,
`NEO_FORGE`, `BUNGEE_CORD`, `VELOCITY`), formatted via `toString()` = the enum **name**, e.g.
`SkinsRestorer/15.12.7-SNAPSHOT (BUKKIT)`. A Pumpkin port should use the same shape, e.g.
`SkinsRestorer/<version> (PUMPKIN)` (or any name; Mojang does not care).

---

## 2. HTTP client wrapper

### 2.1 `HttpClient.execute` (`connections/http/HttpClient.java:74-127`)

Signature: `execute(URI uri, RequestBody requestBody /*nullable*/, HttpType accepts, String userAgent, HttpMethod method, Map<String,String> headers, int timeout)` → `HttpResponse`, throws `IOException`.

Algorithm, in order:

1. If config `advanced.noConnections` (`AdvancedConfig.NO_CONNECTIONS`, default `false`) is
   `true` → throw `IOException("Connections are disabled.")` (`:77-79`). No request is made.
2. `start = currentTimeMillis()`; `url = uri.toURL()` (`:81-82`).
3. If `url.getProtocol() != "https"` → throw `IOException("Only HTTPS is supported.")` (`:85-87`).
4. Debug log: `"Sending %s request to %s with body: %s"` with method, url, requestBody
   (record `toString`, i.e. `RequestBody[body=..., type=JSON]`, or `null`) (`:89`).
5. Open `HttpsURLConnection`; set method name (`GET`/`POST`/`PUT`/`DELETE`), connect timeout
   = read timeout = `timeout` ms, doInput true, useCaches false (`:91-96`).
6. Headers, in this order (later overrides earlier for the same name) (`:98-103`):
   - `Accept: <accepts.contentType>` — the only `HttpType` is `JSON("application/json")` (`:138-142`), so always `Accept: application/json`.
   - `User-Agent: <userAgent>`.
   - each entry of `headers`.
7. If body present (`:105-114`): `doOutput=true`, `Content-Type: application/json`, body encoded
   UTF‑8, fixed-length streaming (`Content-Length` = byte length), body written.
8. `connect()`; then parse (`:116-118`):
   - try `getInputStream()`; on `IOException` (Java throws this for status ≥ 400) debug-log
     `"Failed to get input stream, falling back to error stream."` and use `getErrorStream()`
     (`:41-50`).
   - if the stream is still null → `IOException("Both input stream and error stream are null.")`
     with the first exception suppressed (`:52-59`).
   - Body = all bytes decoded as UTF‑8; status = `getResponseCode()`; headers =
     `getHeaderFields()` (`Map<String, List<String>>`, keys as sent by the server; includes a
     `null` key for the status line) (`:64-72`).
9. Debug logs: `"Response body: %s"` (body with `\n` and `\r` removed), `"Response code: %d"`,
   `"Request took %dms."` (`:120-124`).
10. Return `HttpResponse(statusCode, body, headers)`. **Non-2xx statuses are not errors at this
    layer**; every caller inspects `statusCode()` itself.

Not done: no retries, no proxy configuration (Java's default `https.proxyHost` system
properties apply implicitly), no gzip handling, no explicit redirect handling (JDK default
`instanceFollowRedirects=true` follows same-protocol redirects). Connection is never explicitly
`disconnect()`ed.

### 2.2 `HttpResponse` (`connections/http/HttpResponse.java:29-47`)

Record `(int statusCode, String body, Map<String,List<String>> headers)`. `getBodyAs(Class|Type)`
uses a plain `new Gson()` (unknown fields ignored, missing fields = null/0/false); a
`JsonSyntaxException` is wrapped in `DataRequestExceptionShared(e)`. An **empty body** yields
`null` from Gson (no exception) — callers often do not null-check (see Quirks).

### 2.3 Exceptions used

- `DataRequestExceptionShared extends api.exception.DataRequestException` — constructors
  `(String message)` and `(Throwable cause)` (`exception/DataRequestExceptionShared.java:22-30`).
  Means "network / remote service failure"; callers show a generic error.
- `MineSkinExceptionShared extends api.exception.MineSkinException implements TranslatableException`
  — carries a locale `Message` key + tag resolvers; `getMessage()` is `message.toString()` (the
  enum name) (`exception/MineSkinExceptionShared.java:30-58`). Means "MineSkin refused; show this
  locale message to the user".

---

## 3. Validation helpers

### 3.1 Username validity — `ValidationUtil.invalidMinecraftUsername(str)` (`utils/ValidationUtil.java:29-44`)

Returns **true (invalid)** if `str.length() > 16` (UTF‑16 code units) or any char is not in
`[a-zA-Z0-9_-]`. Equivalent regex for *valid*: `^[A-Za-z0-9_-]{0,16}$`.
Note: **empty string is valid**, there is no minimum length (comment: early players have <3
chars), and `-` is allowed.

### 3.2 Skin URL validity — `ValidationUtil.validSkinUrl(str)` (`ValidationUtil.java:46-53`)

1. If `str.startsWith("skinsrestorer-axolotl://")` (`AXOLOTL_PREFIX`, `:24`) → `true`.
2. Else `SRHelpers.parseURL(str)` = `URI.create(str).toURL()` with any exception → empty
   (`utils/SRHelpers.java:166-172`). Valid iff parse succeeded and protocol is `http` or `https`.
   (`data:` URLs fail `toURL()` → not "valid skin URLs" for command input; the API's
   `genSkin(byte[]…)` still sends them to MineSkin, §6.)

### 3.3 UUID parsing — `UUIDUtils` (`utils/UUIDUtils.java:26-62`)

- `tryParseUniqueId(str)`: `UUID.fromString(str)`; on `IllegalArgumentException`, if
  `str.length() == 32` try `convertToDashed(str)`, else empty.
- `convertToDashed(noDashes)`: insert `-` at indices 20, 16, 12, 8 (in that order, so the
  original 8‑4‑4‑4‑12 split results), then `UUID.fromString`.
- `convertToNoDashes(uuid)`: `uuid.toString().replace("-", "")` (lowercase hex).
- Java's `UUID.fromString` is **lenient** for non-36-char input: any 5 dash-separated hex groups
  (each ≤ 8/4/4/4/12 effective digits, total length ≤ 36) parse, e.g. `"1-2-3-4-5"` →
  `00000001-0002-0003-0004-000000000005`. Uppercase hex accepted. A Rust port that wants exact
  parity must emulate this (or consciously accept only canonical forms — see Quirks).

### 3.4 Image URL sanitising — `SRHelpers.sanitizeImageURL(imageUrl)` (`utils/SRHelpers.java:174-201`)

1. Parse as in §3.2; failure → return input unchanged.
2. `host == null` → unchanged.
3. If host is `namemc.com` or ends with `.namemc.com`, and path starts with `/skin/`:
   return `"https://s.namemc.com/i/%s.png".formatted(path.substring(6))` (`NAMEMC_IMG_URL`,
   `SRHelpers.java:57`). The remainder is taken verbatim (may contain further `/`).
4. Otherwise unchanged.

(`SRHelpers.sanitizeSkinInput` — NameMC `/profile/<name>` → name — is command-side input
handling, `SRHelpers.java:203-231`; owned by the commands spec.)

---

## 4. Mojang API implementation — `MojangAPIImpl` (implements `api.connections.MojangAPI`)

Public API interface (`api/connections/MojangAPI.java:36-50`):
`Optional<MojangSkinDataResult> getSkin(String nameOrUniqueId)`,
`Optional<UUID> getUUID(String playerName)`, `Optional<SkinProperty> getProfile(UUID uuid)`; all
throw `DataRequestException`. `MojangSkinDataResult` = `{UUID uniqueId, SkinProperty skinProperty}`
(`api/property/MojangSkinDataResult.java:25-30`).

Construction (`MojangAPIImpl.java:68-100`): one shared `RateLimitBackoff` instance, two
`MojangBatchAPI` instances (new endpoint, legacy endpoint) both using it (keyed by endpoint
string, so their backoffs are independent).

### 4.1 Common GET helper `readURL(uri, service)` (`:350-367`)

1. `metricsCounter.increment(service)` — **before** the request (counts attempts, also when
   `noConnections` is on).
2. `httpClient.execute(uri, null, JSON, pluginUA, GET, {}, 5000)`.
3. `IOException` → debug `"Error while reading URL: %s"` + throw `DataRequestExceptionShared(e)`.

### 4.2 `getSkin(nameOrUniqueId)` (`:103-119`)

1. `uuidParse = UUIDUtils.tryParseUniqueId(input)`.
2. If `invalidMinecraftUsername(input)` **and** `uuidParse` empty → `Optional.empty()`.
3. `uuid = uuidParse` if present, **else `getUUID(input)`** (§4.3). Empty → `Optional.empty()`.
   (So a string that parses as a UUID is *always* treated as a UUID, even if it is also a valid
   name, e.g. `1-2-3-4-5`.)
4. `getProfile(uuid)` (§4.5) mapped to `MojangSkinDataResult.of(uuid, property)`.

### 4.3 `getUUID(playerName)` — provider chain (`:127-174`)

1. Invalid username → `Optional.empty()` (no request).
2. `suppressed = []`.
3. If `api.elyByEnabled` (`APIConfig.ELYBY_ENABLED`, default `false`): try `getUUIDElyBy`. If
   result **present** → return it. Empty → continue. `DataRequestException` → debug log, add to
   suppressed, continue.
4. Try `getUUIDMojang(name, newBatchAPI)` → **return its result whatever it is** (present or
   empty). Only a `DataRequestException` falls through (debug log, add to suppressed).
5. Try `getUUIDMojang(name, legacyBatchAPI)` → return result; exception falls through.
6. Try `getUUIDEclipse(name)` → return result; exception falls through.
7. Throw `DataRequestExceptionShared("Failed to get UUID for player: %s".formatted(playerName))`
   with all collected exceptions as suppressed.

Important: "player does not exist" (Mojang returns no entry) is an authoritative `empty` from
step 4 — the other providers are only consulted on *errors* (timeouts, 429, non-200, parse
errors, `noConnections`).

### 4.4 Individual UUID providers

**`getUUIDMojang(name, batchAPI)`** (`:180-186`): `batchAPI.getUUID(name).get(1, MINUTES)`;
`InterruptedException | TimeoutException | ExecutionException` → `DataRequestExceptionShared(e)`.
The public 1-arg overload `getUUIDMojang(name)` uses the **new** endpoint (`:176-178`). Batching
algorithm in §5.

**`getUUIDEclipse(name)`** (`:188-196`):
1. `readURL(UUID_ECLIPSE with name, ECLIPSE_UUID)`.
2. status ≠ 200 → `DataRequestExceptionShared("Eclipse error: %d")`.
3. Parse `EclipseUUIDResponse` record `(EclipseCacheData cacheData, boolean exists, @Nullable UUID uuid)`
   (`connections/responses/uuid/EclipseUUIDResponse.java:25`); `EclipseCacheData(CacheState state /*HIT|MISS*/, long createdAt)`
   (`connections/responses/EclipseCacheData.java:20-27`). Return `Optional.ofNullable(uuid)`.
   Gson's built-in UUID adapter requires the **dashed** form.

Example (field names from the records; the server's exact output is not in this repo):
```json
{"cacheData":{"state":"HIT","createdAt":1733400000},"exists":true,"uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5"}
```
Not found: `{"cacheData":{...},"exists":false,"uuid":null}` → empty.

**`getUUIDElyBy(name)`** (`:198-213`):
1. `readURL(UUID_ELYBY with name, ELYBY_UUID)`.
2. 204 → empty. ≠200 → `DataRequestExceptionShared("Ely.by error: %d")`.
3. Parse `MojangUUIDResponse {String name; String id /*no dashes*/; String error; String errorMessage}`
   (`connections/responses/uuid/MojangUUIDResponse.java:26-34`). `id` null/empty → empty; else
   `UUIDUtils.tryParseUniqueId(id)`.
```json
{"id":"0a1b2c3d4e5f60718293a4b5c6d7e8f9","name":"ErickSkrauch"}
```

### 4.5 `getProfile(uuid)` — provider chain (`:215-241`)

1. If Ely.by enabled: `getProfileElyBy(uuid)`; present → return; empty or
   `DataRequestException` (debug-logged) → continue.
2. `return getProfileMojang(uuid)` — result returned **as is, including empty** (204/404/no
   properties). Only `DataRequestException` falls through (debug-logged).
3. `return getProfileEclipse(uuid)`; exception falls through (debug-logged).
4. Throw `DataRequestExceptionShared("Failed to get profile for player: %s".formatted(uuid))`
   (no suppressed exceptions attached here, unlike §4.3).

### 4.6 `getProfileFresh(uuid)` (`:248-257`) — used by `/skin update`

No error isolation: if Ely.by enabled, `getProfileElyBy(uuid)` (exceptions **propagate**);
present → return. Then `return getProfileMojang(uuid)` (exceptions propagate). **No Eclipse
fallback.** Called via `SkinStorageImpl.updatePlayerSkinData(uuid)` (`storage/SkinStorageImpl.java:97-99`).

### 4.7 Individual profile providers

**`getProfileMojang(uuid)`** (`:259-279`):
1. `readURL(PROFILE_MOJANG with convertToNoDashes(uuid), MOJANG_PROFILE)`.
2. 204 or 404 → empty. Other ≠200 → `DataRequestExceptionShared("Mojang error: %d")` (this
   includes 429, there is **no** rate-limit backoff for profile requests).
3. Parse `MojangProfileResponse {String id; String name; PropertyResponse[] properties}` /
   `PropertyResponse {String name; String value; String signature}`
   (`responses/profile/MojangProfileResponse.java:26-33`, `PropertyResponse.java:26-30`).
4. Response null, properties null or length 0 → empty.
5. Take `properties[0]` (**no check that its name is `textures`**). If `value.isEmpty()` or
   `signature.isEmpty()` → empty. Return `SkinProperty.of(value, signature)`.
```json
{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch",
 "properties":[{"name":"textures","value":"ewogICJ0aW1lc3RhbXAiIDog...","signature":"Q2pV...=="}]}
```

**`getProfileEclipse(uuid)`** (`:281-293`):
1. `readURL(PROFILE_ECLIPSE with uuid.toString() /*dashed*/, ECLIPSE_PROFILE)`.
2. ≠200 → `DataRequestExceptionShared("Eclipse error: %d")`.
3. Parse `EclipseProfileResponse(EclipseCacheData cacheData, boolean exists, @Nullable SkinProperty skinProperty)`
   with nested record `SkinProperty(String value, String signature)`
   (`responses/profile/EclipseProfileResponse.java:23-28`). `skinProperty == null` → empty; else
   `SkinProperty.of(value, signature)`.
```json
{"cacheData":{"state":"MISS","createdAt":1733400000},"exists":true,
 "skinProperty":{"value":"ewogICJ0aW1l...","signature":"abc...=="}}
```

**`getProfileElyBy(uuid)`** (`:295-310`) — two requests:
1. `readURL(PROFILE_ELYBY with no-dash uuid, ELYBY_PROFILE)`; 204 → empty; ≠200 →
   `DataRequestExceptionShared("Ely.by error: %d")`.
2. Parse `MojangProfileResponse`; `name` null/empty → empty.
3. `getProfileElyBySigned(name)` (`:312-344`):
   a. invalid username → empty;
   b. `readURL(PROFILE_ELYBY_SIGNED with name, ELYBY_PROFILE)` (metric counted a second time);
   c. 204 → empty; ≠200 → `DataRequestExceptionShared("Ely.by error: %d")`;
   d. parse as `MojangProfileResponse`; `properties` null → empty;
   e. iterate properties; skip until `name == "textures"`; for the first one: if value or
      signature null/empty → empty, else `SkinProperty.of(value, signature)`;
   f. no `textures` property → empty.

`getProfileElyByName(name)` (`:346-348`) = `getProfileElyBySigned(name)` (used only by the
service checker).

---

## 5. Mojang batch UUID lookup — `MojangBatchAPI`

Constants: `DEFAULT_BATCH_SIZE = 10`, `HTTP_TIMEOUT_MS = 5000` (`connections/MojangBatchAPI.java:46-47`).
State per instance (`:57-60`): `pendingRequests: ConcurrentHashMap<lowercaseName, CompletableFuture<Optional<UUID>>>`,
`batchQueue: synchronized List<String>` (original-case names), `lastBatchTime: AtomicLong`
initialised to **construction time**, `batchInProgress: AtomicBoolean(false)`.

### 5.1 `getUUID(playerName)` → future (`:73-102`)

1. Invalid username → completed future `Optional.empty()`.
2. `existing = pendingRequests.get(name.lower(ROOT))`; if non-null return it (de-duplication;
   case-insensitive).
3. Create future, `pendingRequests.put(lower, future)`.
4. `synchronized(batchQueue)`: append `playerName` (original case). If `size >= 10` →
   `scheduleBatch(0)`. Else `delay = max(0, windowSeconds*1000 − (now − lastBatchTime))` where
   `windowSeconds = api.mojangBatchWindowSeconds` (`APIConfig.MOJANG_BATCH_WINDOW_SECONDS`,
   default `1`), `scheduleBatch(delay)`.
5. Return future.

`scheduleBatch(d)` = `adapter.runAsyncDelayed(this::processBatch, d, MILLISECONDS)` (`:104-106`)
— every call schedules its own task; extra tasks find an empty queue and exit.

### 5.2 `processBatch()` (`:108-147`)

1. `if (!batchInProgress.compareAndSet(false, true)) return;` — **no re-scheduling** (see Quirks).
2. `synchronized(batchQueue)`: if empty → `batchInProgress=false`, return; else copy all queued
   names into `namesToProcess` and clear the queue (may be **more than 10**).
3. `lastBatchTime = now`.
4. `results = sendBatchRequest(namesToProcess)`; for each index `i` of `namesToProcess`:
   `result = i < results.size() ? results[i] : Optional.empty()`; remove future by lowercase name
   and `complete(result)`.
5. On any `Exception`: debug `"Error processing batch request"`, remove and
   `completeExceptionally(e)` every future of the batch.
6. `finally batchInProgress=false`.

### 5.3 `sendBatchRequest(names)` (`:149-198`)

1. Empty → empty list.
2. If `rateLimitBackoff.isRateLimited(endpoint)` → throw
   `DataRequestExceptionShared("Rate limited, retrying in %d seconds. (Rate Limited)")` with
   `remainingMs` converted to whole seconds (truncated). No request sent.
3. `batchNames = first 10 names` (sublist) if more than 10.
4. Body = `new Gson().toJson(batchNames)` → JSON array of strings, e.g. `["Notch","jeb_"]`.
5. `execute(endpoint, body, JSON, pluginUA, POST, {}, 5000)`; then
   `metricsCounter.increment(MOJANG_UUID)` (counted after a response, not on IOException).
6. Status 200 **and body non-empty** → parse `List<MojangBatchUUIDEntry>` where entry =
   `{String id; String name; Boolean legacy; Boolean demo}`
   (`responses/uuid/MojangBatchUUIDEntry.java:26-31`) → `processBatchResponse`.
7. Status 429 → `rateLimitBackoff.markRateLimited(endpoint, response)`; throw
   `DataRequestExceptionShared("Please wait a minute before requesting that skin again. (Rate Limited)")`.
8. Any other status (incl. 200 with empty body, 204, 400) → throw
   `DataRequestExceptionShared("Mojang batch request failed with status: %d")`.
9. `IOException` → debug `"Error sending batch request"`, wrap. `DataRequestException` (parse) →
   debug `"Error parsing batch response"`, wrap again in `DataRequestExceptionShared(e)` — note
   this catch also re-wraps the exceptions thrown in steps 7–8 (message becomes the cause's
   `toString`).

Response example (both endpoints):
```json
[{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch"},
 {"id":"853c80ef3c3749fdaa49938b674adae6","name":"jeb_"}]
```
Names that do not exist are simply absent.

### 5.4 `processBatchResponse(entries, requestedNames)` (`:200-223`)

Build `lowercase(entry.name) → convertToDashed(entry.id)` for entries with non-null id and name
(invalid id: debug `"Invalid UUID format: " + id`, skipped). For each requested name (in request
order), `Optional.ofNullable(map[lowercase(name)])`. Result list length = number of names sent
(≤ 10).

### 5.5 `RateLimitBackoff` (`utils/RateLimitBackoff.java:32-118`)

- `DEFAULT_BACKOFF_MS = 60 000` (`:33`); state `ConcurrentHashMap<String endpoint, Long untilMillis>`.
- `isRateLimited(ep)`: none → false; `now >= until` → remove, false; else true (`:43-53`).
- `getRemainingMs(ep)`: none → 0; `until − now`; ≤0 → remove, 0 (`:58-69`).
- `markRateLimited(ep, response)`: `until = now + parseRetryAfter(headers)` (`:78-81`).
  `markRateLimited(ep)` (no response) uses 60 s (`:88-90`; unused here).
- `parseRetryAfter`: headers null → 60 s; look up key `"Retry-After"`, if null/empty then
  `"retry-after"` (exactly these two spellings); none → 60 s; `Long.parseLong(first.trim())`; if
  `> 0` → seconds×1000; non-numeric (e.g. HTTP-date) or ≤0 → 60 s (`:92-117`).

---

## 6. MineSkin API implementation — `MineSkinAPIImpl` (implements `api.connections.MineSkinAPI`)

Constants (`connections/MineSkinAPIImpl.java:62-72`): `MAX_RETRIES = 5`;
`MINESKIN_USER_AGENT = "SkinsRestorer/MineSkinAPI"`; `MINESKIN_ENDPOINT = https://api.mineskin.org/v2/generate`;
`AXOLOTL_DECRYPT_ENDPOINT = https://axolotl.skinsrestorer.net/mineskin/decrypt-url`;
`semaphore = new Semaphore(5)` (≤5 concurrent generations, process-wide);
`nextRequestAt = AtomicLong(0)` (epoch ms before which no request may start).

API interface (`api/connections/MineSkinAPI.java:35-112`): `MineSkinResponse genSkin(String url, @Nullable SkinVariant)`
plus default overloads for `File`, `Path`, `BufferedImage`, `byte[]` which convert the PNG to a
data URL `"data:image/png;base64," + Base64(png)` (`api/Base64Utils.java:54-57`) and call the
string version. `MineSkinResponse` = `{SkinProperty property; String mineSkinId; SkinVariant requestedVariant; SkinVariant generatedVariant}`
(`api/connections/model/MineSkinResponse.java:25-32`).

### 6.1 `genSkin(imageUrl, skinVariant)` (`:74-108`)

1. `imageUrl = decryptAxolotlUrl(imageUrl)` (§6.5) — outside the semaphore and retry loop.
2. `imageUrl = SRHelpers.sanitizeImageURL(imageUrl)` (§3.4).
3. `retryAttempts = 0`; loop (do/while `++retryAttempts < 5`, i.e. at most **5 iterations**):
   a. `semaphore.acquire()` (interruptible).
   b. `wait = nextRequestAt − now`; if > 0: debug `"[INFO] Waiting %dms before next MineSkin request..."`
      and `Thread.sleep(wait)` **while holding the permit**.
   c. `genSkinInternal(imageUrl, skinVariant)` (§6.2): present → return it.
   d. `IOException` → debug (WARNING level) `"[ERROR] MineSkin Failed! IOException (connection/disk): (%s)"`
      with the URL, throw `DataRequestExceptionShared(e)` (no further iterations).
   e. `finally semaphore.release()`.
   Any `DataRequestException` / `MineSkinException` thrown inside propagates immediately.
4. `InterruptedException` → re-interrupt thread, throw `DataRequestExceptionShared(e)`.
5. Loop exhausted (5 "try again" results) → throw `MineSkinExceptionShared(Message.ERROR_MS_API_FAILED)`.

### 6.2 `genSkinInternal` (`:110-179`)

1. `httpResponse = queryURL(imageUrl, skinVariant)` (§6.3). Debug `"MineSkinAPI: Response: %s"`
   (record toString of HttpResponse).
2. Status in `{200, 400, 403, 429, 500}` → continue; else throw
   `DataRequestExceptionShared("MineSkin error: %d")`.
3. Parse `MineSkinUrlResponse` (§6.4). `null` (empty body) →
   `DataRequestExceptionShared("Empty MineSkin response: %d")`. Malformed JSON →
   `DataRequestExceptionShared(JsonSyntaxException)`.
4. If `rateLimit != null`: `nextRequestAt = max(nextRequestAt, now + rateLimit.next.relative)`
   (applies to success **and** error responses).
5. If status == 200 **and** `success == true`: property =
   `SkinProperty.of(skin.texture.data.value, skin.texture.data.signature)`; return
   `MineSkinResponse.of(property, skin.uuid, skinVariant /*as requested, may be null*/, PropertyUtils.getSkinVariant(property))`
   (generated variant is decoded from the textures JSON metadata — see `01-api-and-model.md`).
6. Else:
   - `errors == null` → `DataRequestExceptionShared("Missing MineSkin errors: %d")`.
   - Only the **first** error is examined (the loop body always returns/throws). Debug
     `"[ERROR] MineSkin Failed! Reason: %s Image URL: %s"` (`error` toString is Lombok:
     `MineSkinUrlResponse.Error(code=…, message=…)`). Then by `error.code`:

| `code` | Effect |
|---|---|
| `rate_limit` | return empty → retry (wait governed by `rateLimit.next.relative` from step 4) |
| `failed_to_create_id`, `skin_change_failed` | debug `"Trying again in 6 seconds..."`; `nextRequestAt = max(nextRequestAt, now + 6000)`; return empty → retry |
| `no_account_available` | throw `MineSkinExceptionShared(Message.ERROR_MS_FULL)` |
| `invalid_api_key` | severe `"[ERROR] MineSkin API key is invalid! Reason: %s"` (error toString); then severe by `error.message` (table below); throw `MineSkinExceptionShared(Message.ERROR_MS_API_KEY_INVALID)` |
| anything else | throw `MineSkinExceptionShared(Message.ERROR_INVALID_URLSKIN)` |

`invalid_api_key` second log line, switched on the exact `message` string (`:158-168`):

| `message` | severe log (verbatim) |
|---|---|
| `Invalid API Key` | `The API Key provided is not registered on MineSkin! Please empty "api.mineskinAPIKey" in plugins/SkinsRestorer/config.yml and run /sr reload` |
| `Client not allowed` | `This server ip is not on the api key allowed IPs list!` |
| `Origin not allowed` | `This server Origin is not on the api key allowed Origins list!` |
| `Agent not allowed` | `SkinsRestorer's agent "SkinsRestorer/MineSkinAPI" is not on the api key allowed agents list!` |
| other | `Unknown error, please report this to SkinsRestorer's Discord!` |

   - `errors` is an empty list → debug `"[ERROR] MineSkin Failed! Unknown error: (Image URL: %s) %d"`,
     throw `MineSkinExceptionShared(Message.ERROR_MS_API_FAILED)`.
   - Note: a 200 with `success:false` and no errors → "Missing MineSkin errors: 200".

Locale keys used (texts catalogued by the other agent): `ERROR_MS_API_FAILED`, `ERROR_MS_FULL`,
`ERROR_MS_API_KEY_INVALID`, `ERROR_INVALID_URLSKIN` (enum `subjects/messages/Message`).

### 6.3 `queryURL(url, skinVariant)` (`:181-215`)

Up to **3 transport attempts** (`i = 0,1,2`), no delay between them:
1. `metricsCounter.increment(MINESKIN_CALLS)` (every attempt).
2. Headers: if `getApiKey()` present → `Authorization: Bearer <key>`. `getApiKey` (`:217-224`):
   `api.mineskinAPIKey` (`APIConfig.MINESKIN_API_KEY`, default `"key"`); empty or exactly `"key"`
   → no key.
3. Body = Gson (nulls omitted) of `MineSkinUrlRequest(variant, name=null, visibility, cape=null, url)`
   (`connections/mineskin/requests/MineSkinUrlRequest.java:31-37`), field order
   `variant, name, visibility, cape, url`:
   - `variant`: `skinVariant == null` → `"unknown"`; `CLASSIC` → `"classic"`; `SLIM` → `"slim"`
     (`mineskin/MineSkinVariant.java:22-29`).
   - `visibility`: `api.mineskinSecretSkins` (default `false`) ? `"unlisted"` : `"public"`
     (`mineskin/MineSkinVisibility.java:22-29`; `"private"` exists but is never sent).
   ```json
   {"variant":"unknown","visibility":"public","url":"https://s.namemc.com/i/abc123.png"}
   ```
4. `execute(MINESKIN_ENDPOINT, body, JSON, "SkinsRestorer/MineSkinAPI", POST, headers, 90000)`.
5. `IOException`: if `i >= 2` throw `new IOException(e)`; else loop.

Synchronous: the v2 `/generate` endpoint is used in its blocking mode — **no job queue
polling** is implemented.

### 6.4 MineSkin response model (`connections/mineskin/responses/MineSkinUrlResponse.java:33-165`)

Fields actually read: `success`, `skin.uuid`, `skin.texture.data.value`,
`skin.texture.data.signature`, `rateLimit.next.relative`, `errors[0].code`, `errors[0].message`.
Full declared shape (unknown fields ignored):
```json
{
  "success": true,
  "skin": {
    "uuid": "7f6c0c3a1b2d4e5f8a9b0c1d2e3f4a5b", "name": null, "visibility": "public",
    "variant": "classic",
    "texture": {
      "data": {"value": "ewogICJ0aW1lc3RhbXAi...", "signature": "Lm9u...=="},
      "hash": {"skin": "a1b2...", "cape": null},
      "url":  {"skin": "https://textures.minecraft.net/texture/a1b2...", "cape": null}
    },
    "generator": {"version": "...", "timestamp": 0, "duration": 0, "account": "...", "server": "..."},
    "views": 1, "duplicate": false
  },
  "rateLimit": {"next": {"absolute": 1733400005000, "relative": 5000},
                "delay": {"millis": 5000, "seconds": 5.0},
                "limit": {"limit": 20, "remaining": 19, "reset": 1733400060}},
  "usage": {"credits": {"used": 0, "remaining": 0}, "metered": {"used": 0}},
  "errors": [], "warnings": [], "messages": [], "links": {"skin": "/v2/skins/..."}
}
```
Error example:
```json
{"success": false, "errors": [{"code": "rate_limit", "message": "Too many requests"}],
 "rateLimit": {"next": {"absolute": 1733400010000, "relative": 10000}}}
```
`skin.uuid` becomes `MineSkinResponse.mineSkinId` and is stored with URL skins (`02-storage.md`).

### 6.5 Axolotl URL decryption — `decryptAxolotlUrl(imageUrl)` (`:226-274`)

Used for encrypted skin URLs produced by the SkinsRestorer web editor.
1. Not starting with `skinsrestorer-axolotl://` → return unchanged.
2. `encoded = URLEncoder.encode(imageUrl /*whole string incl. prefix*/, UTF_8)` — form
   encoding: space → `+`, `:` → `%3A`, `/` → `%2F`; unreserved `A-Za-z0-9.-*_` kept.
3. `GET https://axolotl.skinsrestorer.net/mineskin/decrypt-url?encryptedUrl=<encoded>`, Accept
   JSON, UA `SkinsRestorer/MineSkinAPI`, no extra headers, 30000 ms. Debug
   `"Decrypting axolotl URL: %s"`.
4. 200 → parse `{"url": "..."}`; non-empty → debug `"Successfully decrypted axolotl URL to: %s"`,
   return it. Missing/empty → WARNING-debug `"Axolotl decrypt response missing URL field"`, throw
   `DataRequestExceptionShared(IOException("Invalid decrypt response: missing URL"))`.
5. 400 → parse `{"error": "..."}`, msg default `"Malformed ciphertext"`; WARNING-debug
   `"Axolotl decrypt failed (400): %s"`; throw `DataRequestExceptionShared(IOException("Failed to decrypt axolotl URL: " + msg))`.
6. 500 → msg default `"Server configuration error"`; WARNING-debug
   `"Axolotl decrypt server error (500): %s"`; throw
   `DataRequestExceptionShared(IOException("Axolotl decrypt service error: " + msg))`.
7. Other → WARNING-debug `"Axolotl decrypt unexpected status: %d"`; throw
   `DataRequestExceptionShared(IOException("Unexpected decrypt response: " + status))`.
8. Transport `IOException` → WARNING-debug `"Failed to decrypt axolotl URL"`, throw
   `DataRequestExceptionShared(e)`.

Note the **decrypted** URL is what is sent to MineSkin, but callers (`SkinStorageImpl`) store the
URL skin under the **original** input string (`02-storage.md`).

---

## 7. Hardcoded skins — `storage/HardcodedSkins.java`

- Resource `hardcoded_skins.json` (classpath root; `shared/src/main/resources/hardcoded_skins.json`)
  is a JSON object `name → {"value": string, "signature": string}`. Loaded once in a static
  initialiser (`:35-54`); keys lowercased (`Locale.ROOT`) into a `HashMap`. Missing resource /
  IO error → `RuntimeException` (class init fails).
- Entries (in file order): `steve`, `alex`, `ari`, `efe`, `kai`, `makena`, `noor`, `sunny`,
  `zuri`, `skinsrestorer`, `technoblade` (11). Port: copy the file verbatim (values and
  signatures are Mojang-signed and must be byte-identical).
- `STEVE` / `ALEX` = lookups of `steve` / `alex`, `orElseThrow` (`:52-53`).
- `getHardcodedSkin(input)` (`:56-61`): lowercase input; if present →
  `InputDataResult.of(SkinIdentifier.ofCustom(lowercaseName), property)` — i.e. it presents as
  a **CUSTOM** skin whose identifier is the lowercase name. No network.
```json
{
  "steve": {"value": "ewogICJ0aW1lc3RhbXAiIDogMTU4Nzc0NTY0NTA2NC...", "signature": "m4AHOr3btZjX3Rlx..."},
  "alex":  {"value": "...", "signature": "..."}
}
```
Precedence of hardcoded skins vs. custom/player skins is part of `SkinStorageImpl.findSkinData`
(`storage/SkinStorageImpl.java:244`, also `:381` for identifier lookup) — see `02-storage.md`.

---

## 8. Recommended skins

### 8.1 `RecommendationsService.getRecommendations()` (`connections/RecommendationsService.java:42-61`)

`GET https://cool-skins.skinsrestorer.net/list.json`, plugin UA, 20000 ms. Status ≠ 200 →
warning `"Failed to get recommended skins. Response code: %d"`, return empty. Else parse
`RecommenationResponse {int version; SkinInfo[] skins}`, `SkinInfo {String skinName; String skinId; String value; String signature}`
(`connections/responses/RecommenationResponse.java:27-41`; note the class-name typo
"Recommenation"). Throws `IOException` / `DataRequestException` to the caller.

```json
{"version": 1,
 "skins": [{"skinName": "Vampire", "skinId": "vampire", "value": "ewog...", "signature": "abc=="},
           {"skinName": "Space Suit", "skinId": "space-suit", "value": "...", "signature": "..."}]}
```

### 8.2 `RecommendationsState` (`connections/RecommendationsState.java:45-130`)

State: `recommendationsMap: Map<skinId, SkinInfo>` (initially empty), `recommendationsList`
(initially empty). Not volatile.

`scheduleRecommendations()` (`:55-93`), called once at startup (`plugin/SRPlugin.java:378`):
1. If `api.fetchRecommendedSkins` (`APIConfig.FETCH_RECOMMENDED_SKINS`, default `true`) is false
   → info `"Fetching recommended skins is disabled."`, return (cache file is not loaded either).
2. `path = <dataFolder>/recommendations.json`.
3. If the file exists: read with Gson; null object or null `skins` → `IOException("Invalid data")`;
   else `setDataFromResponse(skins)`. `IOException` → warning
   `"Failed to load recommendations from file: %s"` (message).
4. `offset = fileExists ? random int in [0, 300) : 0` (seconds).
5. `adapter.runRepeatAsync(task, delay = offset, interval = 6h·3600 + offset, SECONDS)`. Task:
   `getRecommendations()`; if present → `setDataFromResponse(skins)`, then
   `SRHelpers.writeIfNeeded(path, gson.toJson(response))` (write only if content differs; creates
   parent dirs) — write `IOException` → warning `"Failed to save recommendations to file: %s"`.
   `IOException | DataRequestException` from the fetch → warning `"Failed to get recommended skins: %s"`.

`setDataFromResponse(arr)` (`:95-99`): map via `Collectors.toMap(skinId → info)` (**throws
`IllegalStateException` on duplicate skinId**), list = `Arrays.asList(arr)` then
`Collections.shuffle` (random order per load).

Queries:
- `getRecommendationsOffset(offset, limit)` (`:105-117`): filter — if
  `gui.recommendations.onlyShowList` (default `false`) keep only ids in
  `gui.recommendations.list` (default `["vampire","space-suit"]`); then skip/limit.
- `getRecommendationsCount()` = length of `getRecommendationsOffset(0, MAX_INT)`.
- `getRandomRecommendation()`: uniform random from the **unfiltered** list; empty if none.
- `getRecommendation(skinId)`: map lookup (nullable).

Recommendation skins are addressed elsewhere with the prefix `"sr-recommendation-"`
(`storage/SkinStorageImpl.java:56`, `storage/GUIStorage.java:45`).

---

## 9. Service checker — `ServiceCheckerService` (`connections/ServiceCheckerService.java`)

Test accounts (`:34-39`):

| name | UUID |
|---|---|
| `xknat` | `7dcfc130-344a-4719-9fbe-3176bc2075c6` |
| `jeb_` | `853c80ef-3c37-49fd-aa49-938b674adae6` |
| `Dinnerbone` | `61699b2e-d327-4a01-9f1e-0ea8c3f06bc6` |
| `Grumm` | `e6b5c088-0680-44df-9e1b-9bf11792291b` |

Message templates (MiniMessage, verbatim, `:40-43`):
- `MESSAGE_ERROR = "%s <red>✘ Error getting %s"`
- `MESSAGE_ERROR_EXCEPTION = "%s <red>✘ Error getting %s: %s"`
- `UUID_MESSAGE = "%s <green>✔ %s UUID: <aqua>%s"`
- `PROFILE_MESSAGE = "%s <green>✔ %s Profile: <aqua>%s"`

`checkServices()` (`:48-127`): pick one random entry (`SRHelpers.getRandomEntry`, uniform), then
run sequentially; each check appends `(message, success, type)`:

| # | Check | Call | Type | success text args | fail (empty) | exception (debug log text) |
|---|---|---|---|---|---|---|
| 1 | Mojang UUID | `getUUIDMojang(name)` (new batch endpoint, goes through the batch window ≈1 s) | UUID | `("Mojang", name, uuid)` | `("Mojang","UUID")` | `"Error getting Mojang UUID"` → `("Mojang","UUID",e.getMessage())` |
| 2 | Eclipse UUID | `getUUIDEclipse(name)` | UUID | `("Eclipse", name, uuid)` | `("Eclipse","UUID")` | `"Error getting Eclipse UUID"` |
| 3 | Mojang profile | `getProfileMojang(uuid)` | PROFILE | `("Mojang", uuid, property)` | `("Mojang","Profile")` | `"Error getting Mojang Profile"` |
| 4 | Eclipse profile | `getProfileEclipse(uuid)` | PROFILE | `("Eclipse", uuid, property)` | `("Eclipse","Profile")` | `"Error getting Eclipse Profile"` |
| 5 | Ely.by profile (only if `api.elyByEnabled`) | `getProfileElyByName(name)` | PROFILE | `("Ely.by", name, property)` | `("Ely.by","Profile")` | `"Error getting Ely.by Profile"` |

`property` prints as Lombok `SkinProperty(value=…, signature=…)`. Only `DataRequestException` is
caught; legacy batch and Ely.by UUID are never checked.

Response helpers (`:129-166`): `allFullySuccessful()` = every result success;
`minOneServiceUnavailable()` = for some type (UUID or PROFILE) success count is 0;
`getSuccessCount(type)`, `getTotalCount(type)`.

Usage:
- Startup (`plugin/SRPlugin.java:383-385`, `:411-419`): if not a server in proxy mode,
  `runAsync(runServiceCheck)`; if `minOneServiceUnavailable()` log at INFO, verbatim:
  ```
  §c[§4Critical§c] ------------------[§2SkinsRestorer §cis §c§l§nOFFLINE§r§c] -------------------------
  §c[§4Critical§c] §cPlugin currently can't fetch new skins due to blocked connection!
  §c[§4Critical§c] §cSee https://skinsrestorer.net/firewall for steps to resolve your issue!
  §c[§4Critical§c] ----------------------------------------------------------------------
  ```
- `/sr status` (`commands/library/SRCommandService.java:52-92`, other agent): prints each
  failed result (or all if `dev.debug`), then counts, then
  `ADMINCOMMAND_STATUS_WORKING` / `_BROKEN`+`_FIREWALL` / `_DEGRADED`.

---

## 10. Dump service — `DumpService` (`connections/DumpService.java`)

`dump()` (`:84-172`) → `Optional<String key>`; throws `IOException`, `DataRequestException`.
1. `proxyMode` = `null` if not a server plugin (i.e. on a proxy), else `serverPlugin.isProxyMode()`.
2. Read all ConfigMe properties via reflection (`SettingsManagerImpl.configurationData`,
   `:56-72`). For each property whose path does **not** start with `database.` and is not
   `api.mineskinAPIKey`: split path on `.`, create nested JSON objects, put
   `gson.toJsonTree(value)` at the leaf. (Gson with `serializeNulls()`.)
3. `storageType` = `NONE` if `proxyMode == true`, else from `database.type`
   (`FILE`/`MYSQL`/`POSTGRESQL`).
4. Build `DumpInfo` (`connections/requests/DumpInfo.java:30-93`, field names below) and POST it
   to `https://bytebin.lucko.me/post` (plugin UA, 20000 ms, `Content-Type: application/json`).
5. Status ≠ 201 → warning `"Failed to dump data to bytebin. Response code: %d"`, empty.
6. Parse `BytebinResponse {String key}` → `Optional.of(key)`.

The caller shows `https://bytebin.lucko.me/<key>` (`SRCommandService.java:101`).

```json
{
  "buildInfo": {"version":"15.12.7-SNAPSHOT","commit":"162ed40...","branch":"dev","buildTime":"...","ciName":"...","ciBuildNumber":"..."},
  "pluginInfo": {"proxyMode": false, "storageType": "FILE",
                 "configData": {"api": {"mineskinSecretSkins": false, "fetchRecommendedSkins": true, "...": "..."}, "...": {}}},
  "environmentInfo": {"hybrid": false, "platform": "BUKKIT", "platformType": "SERVER",
                      "classInfo": {"craftBukkit": true, "spigot": true, "paper": true, "folia": false, "bungeecord": false, "velocity": false}},
  "platformInfo": {"platformName": "...", "platformVendor": "...", "platformVersion": "...",
                   "plugins": [{"enabled": true, "id": "...", "name": "...", "version": "...", "entryPoint": "...", "links": {}, "authors": []}]},
  "osInfo": {"name": "Linux", "version": "...", "arch": "amd64"},
  "javaInfo": {"version": "21.0.5", "vendor": "...", "vmVersion": "...", "vmVendor": "...", "vmName": "..."},
  "userInfo": {"name": "...", "home": "...", "dir": "..."}
}
```
(`EnvironmentInfo` = `info/EnvironmentInfo.java:22-33`, `ClassInfo` = `info/ClassInfo.java:24-40`,
`PlatformInfo`/`PluginInfo` = `info/PlatformInfo.java:22-24`, `info/PluginInfo.java:25-26`; details
in `05-core-misc.md`.) A Pumpkin port will fill these with its own platform data; the bytebin
protocol (POST JSON, 201 + `{"key":…}`) is what matters.

---

## 11. Metrics counters — `utils/MetricsCounter.java`

In-memory `EnumMap<Service, AtomicInteger>` and `EnumMap<CommandType, AtomicInteger>`
(`:38-39`, `computeIfAbsent` on a non-concurrent EnumMap). `increment` adds 1; `collect`
returns and **resets to 0** (`getAndSet(0)`).

- `Service` (`:142-150`): `MINESKIN_CALLS`, `MOJANG_UUID`, `MOJANG_PROFILE`, `ELYBY_UUID`,
  `ECLIPSE_UUID`, `ECLIPSE_PROFILE`, `ELYBY_PROFILE`. Exported as bStats `SingleLineChart`s named
  by the lowercase enum name (`plugin/SRPlugin.java:323-325`).
- `CommandType` (`:113-128`) incremented by commands; exported as AdvancedPie `skin_command`
  with keys `lowercase(name).replace("skin_", "")` (`:93-99`).
- Other charts: `uses_mysql` (`"true"/"false"`, only MYSQL counts), `proxy_mode` (`null` on proxy
  platforms), `plugin_config` DrilldownPie (`:56-91`: for each config class name
  `Advanced, Api, Command, Database, Dev, GUI, Login, Message, Proxy, Storage, Server` → map of
  property path → 1 if value ≠ default else 0).

bStats itself is platform-layer; a port may implement the counters as no-ops or local stats.

---

## 12. Quirks and edge cases

1. **Not-found is authoritative, errors fall through.** In `getUUID`, Mojang's "no such player"
   (empty) stops the chain; Eclipse is only tried on exceptions (`MojangAPIImpl.java:145-150`).
   Same in `getProfile`: Mojang 204/404 → empty, Eclipse not consulted (`:227-231`). Ely.by
   empty, however, *does* fall through to Mojang.
2. **Batch overflow bug**: `processBatch` takes the whole queue (can exceed 10 under load), but
   `sendBatchRequest` only sends the first 10; names 11+ get `Optional.empty()` = "player does
   not exist" (`MojangBatchAPI.java:119,127-129,161`) and, being authoritative (#1), are cached
   as non-existent by `CacheStorageImpl` (`storage/CacheStorageImpl.java:68-71`).
3. **Lost wake-up**: if `processBatch` runs while another batch is in flight it returns without
   rescheduling (`:109-111`). Names queued in that window only get processed when a *later*
   `getUUID` call schedules another task; otherwise their futures time out after **1 minute**
   (`MojangAPIImpl.java:182`) → `TimeoutException` → fallback to the legacy endpoint (whose own
   batch instance has the same flaw) → Eclipse. The future also stays in `pendingRequests`, so
   later callers for the same name get the same stale future.
4. **Non-atomic dedupe**: `pendingRequests.get` then `put` (`:79-85`) — two concurrent first
   requests for the same name may both enqueue; the second `put` overwrites the first future,
   which is then never completed (1-minute timeout). Also the name is appended to the queue twice.
5. Batch requests are delayed by up to `mojangBatchWindowSeconds` (default 1 s) after the
   previous batch; with the window computed from `lastBatchTime` initialised at construction,
   the very first lookup ≥1 s after startup is sent immediately.
6. 429 from a batch endpoint puts that endpoint into backoff (Retry-After seconds or 60 s);
   during backoff every lookup on it fails instantly and falls through to the next provider.
   Profile endpoints have **no** rate-limit handling.
7. `getProfileMojang` takes `properties[0]` without checking the name and calls
   `value.isEmpty()` without null checks → a `NullPointerException` (not a
   `DataRequestException`) escapes `getProfile`, bypassing the Eclipse fallback
   (`MojangAPIImpl.java:273-276`). Likewise `getProfileEclipse`/`getUUIDEclipse` NPE on an empty
   200 body (`response` null) and `SkinProperty.of` throws NPE for null value/signature
   (`@NonNull`, `api/property/SkinProperty.java:34-36`).
8. URL placeholders are not URL-encoded. Names are validated before Mojang/Ely.by/Eclipse UUID
   calls, but `getUUIDEclipse`/`getUUIDElyBy` are public and the service checker calls them with
   fixed names only, so this is safe in practice. `getProfileElyBySigned` re-validates the name
   Ely.by returned.
9. Eclipse profile uses the **dashed** UUID, Mojang/Ely.by the **undashed** one.
10. `invalidMinecraftUsername("")` is `false`: an empty name is "valid" and will be sent to the
    batch API (`["" ]`). Java `UUID.fromString` leniency means short dash-hex strings such as
    `"1-2-3-4-5"` are treated as UUIDs in `getSkin` (step 2-3 of §4.2), not names.
11. MineSkin: the `Thread.sleep` for `nextRequestAt` happens **while holding a semaphore
    permit** — with 5 waiting callers all permits sleep concurrently. `nextRequestAt` is global
    (shared by all requests), never per key.
12. MineSkin: `rateLimit` present but `next` null → NPE (`MineSkinAPIImpl.java:128`).
    `invalid_api_key` with `message == null` → NPE in the string switch (`:158`). Axolotl 400/500
    with empty body → `errorResponse` null → NPE (`:257-263`). A port should treat these as
    `DataRequestException` but must keep the documented mapping for the normal cases.
13. MineSkin: only `errors[0]` is considered. `success:false` with status 200 and empty `errors`
    → `ERROR_MS_API_FAILED`; with `errors` absent → `DataRequestException("Missing MineSkin errors: 200")`.
14. MineSkin status codes other than 200/400/403/429/500 (e.g. 401, 404, 502, 503, 504) →
    `DataRequestException("MineSkin error: %d")` immediately, **no retry**, even though 502/503 are
    transient. Transport errors get 3 immediate attempts in `queryURL`, then fail without using
    the 5-iteration outer loop. The outer loop only repeats on `rate_limit`,
    `failed_to_create_id`, `skin_change_failed` → maximum MineSkin POSTs per `genSkin` = 5 × 3 = 15
    (counted in `MINESKIN_CALLS`).
15. The API key value `"key"` is the placeholder default and means "no key". Leading/trailing
    whitespace is not trimmed.
16. `advanced.noConnections=true` turns *every* request into an `IOException("Connections are disabled.")`;
    with it on, `getUUID` throws `"Failed to get UUID for player: <name>"` after trying all
    providers, and MineSkin throws a `DataRequestException` after 3 attempts (still incrementing
    the metric).
17. Only HTTPS URLs are allowed by the client, but `validSkinUrl` accepts `http://` skin URLs —
    those are forwarded to MineSkin (which fetches them), never fetched by the plugin itself.
18. `getProfileFresh` (`/skin update`) has no Eclipse fallback and propagates Ely.by errors
    instead of falling back to Mojang.
19. `RateLimitBackoff` header lookup is case-sensitive with exactly two spellings
    (`Retry-After`, `retry-after`); `Long.parseLong` rejects HTTP-date values → 60 s.
20. Recommendations: duplicate `skinId` in the downloaded list → `IllegalStateException` from
    `Collectors.toMap`, which is **not** caught (neither at startup load — only `IOException` is
    caught — nor in the repeating task); at startup this aborts `SRPlugin.startup`. `skins: null`
    from the network → NPE in the task. The cache file is re-serialised by Gson (not the raw
    download), so the comparison in `writeIfNeeded` is against Gson output. Period is
    `6h + offset` (not exactly 6 h), and the first network fetch is immediate when no cache file
    exists. `getRandomRecommendation` ignores `onlyShowList`.
21. `ServiceCheckerService` check #1 goes through the batch API and therefore waits for the batch
    window; a run during Mojang 429 backoff shows the "Rate limited, retrying in N seconds"
    text wrapped in another exception's `getMessage()` (e.g.
    `net.skinsrestorer.shared.exception.DataRequestExceptionShared: Rate limited, …` inside
    `java.util.concurrent.ExecutionException: …`).
22. Metric `ELYBY_PROFILE` is incremented twice per Ely.by profile lookup; `MOJANG_UUID` is
    incremented once per batch HTTP response (not per name, not on IOException); the other
    services are incremented before the request.
23. `HttpClient` debug-logs full request bodies and response bodies (including MineSkin
    responses), but never the `Authorization` header.
24. `DumpService` reflection on ConfigMe internals throws `ExceptionInInitializerError` if the
    field disappears — irrelevant for a port, which should just serialise its config minus
    `database.*` and `api.mineskinAPIKey`.

---

## 13. Porting notes (Pumpkin / WASM)

- All network calls in the Java plugin are **blocking** and run on async executor threads; the
  port needs an async/off-main-thread HTTP facility with per-request connect/read timeouts
  (5 s / 20 s / 30 s / 90 s as tabled in §1).
- The batching (§5) is a throughput optimisation that also introduces the bugs in Quirks 2–4;
  an equivalent port can batch correctly (process in chunks of 10, reschedule if busy) without
  changing observable results for the non-buggy paths. If exact parity is required, reproduce
  the overflow → empty behaviour (not recommended).
- Keep the provider order and the "empty is authoritative, error falls through" rule exactly.
- `MineSkinExceptionShared` carries a locale key; `DataRequestException` is shown by callers as a
  generic data-request error (commands spec).

---

## 14. Called from / calls into

**Calls into (other areas):**
- `config/APIConfig` keys `api.mineskinAPIKey`, `api.mineskinSecretSkins`,
  `api.fetchRecommendedSkins`, `api.mojangBatchWindowSeconds`, `api.elyByEnabled`;
  `config/AdvancedConfig` `advanced.noConnections`; `config/GUIConfig`
  `gui.recommendations.onlyShowList`, `gui.recommendations.list`; `config/DatabaseConfig`
  `database.type`; `config/DevConfig` `dev.debug` (status output) — `04-config.md`.
- `plugin/SRPlatformAdapter.runAsyncDelayed`, `runRepeatAsync`, `runAsync`, `getPlatform`,
  `getPlatformName/Vendor/Version`, `getPlugins` — platform layer (other agent) / `05-core-misc.md`.
- `plugin/SRPlugin.getUserAgent`, `getDataFolder` — `05-core-misc.md`.
- `log/SRLogger` (`debug`, `warning`, `severe`, `info`) — `05-core-misc.md`.
- `api.PropertyUtils.getSkinVariant` — `01-api-and-model.md`.
- `subjects/messages/Message` keys `ERROR_MS_API_FAILED`, `ERROR_MS_FULL`,
  `ERROR_MS_API_KEY_INVALID`, `ERROR_INVALID_URLSKIN` — locale catalogue (other agent).

**Called from:**
- `storage/CacheStorageImpl.getUUID` → `MojangAPIImpl.getUUID` (`CacheStorageImpl.java:68`).
- `storage/SkinStorageImpl.getPlayerSkin` → `mojangAPI.getProfile` / `mojangAPI.getSkin`
  (`SkinStorageImpl.java:161,165`); `updatePlayerSkinData(uuid)` → `getProfileFresh` (`:98`);
  `findOrCreateSkinData` → `mineSkinAPI.genSkin` for URL input (`:342`), `HardcodedSkins`
  (`:244,381`), `RecommendationsState.getRecommendation` (`:294,331,367`) — `02-storage.md`.
- `storage/PlayerStorageImpl` default skins `"<random>"` → `getRandomRecommendation`
  (`PlayerStorageImpl.java:280-287`) — `02-storage.md`.
- `storage/GUIStorage` → `getRecommendationsCount/Offset` (`GUIStorage.java:123,128`) — GUI (other agent).
- Commands (other agent): `SkinCommand` (`/skin random` → `getRandomRecommendation`, `/skin url`,
  metrics `CommandType` increments), `SkullCommand` (`mineSkinAPI`, random recommendation),
  `SRCommand` (`/sr info` → `HardcodedSkins.getHardcodedSkin` `SRCommand.java:292`;
  `/sr status` and `/sr dump` via `SRCommandService.java:52-111`), `GUICommand` (`SKIN_GUI` metric).
- Public API (`api/SkinsRestorer.getMojangAPI()/getMineSkinAPI()`, `shared/api/SharedSkinsRestorer.java:46`) — `01-api-and-model.md`.
- Startup (`plugin/SRPlugin.java:355-385`): registers `MineSkinAPIImpl`/`MojangAPIImpl`,
  `scheduleRecommendations()`, async `runServiceCheck()` unless proxy mode; bStats charts
  (`:318-325`) — `05-core-misc.md`.
