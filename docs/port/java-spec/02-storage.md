# 02 — Storage (SkinsRestorer `shared/storage/**`)

Source: SkinsRestorer commit `162ed40` (15.12.7-SNAPSHOT). All paths below are relative to
`shared/src/main/java/net/skinsrestorer/shared/` unless they start with `api/` (=
`api/src/main/java/net/skinsrestorer/api/`) or `resources/` (= `shared/src/main/resources/`).
Abbreviations: `SSI` = `storage/SkinStorageImpl.java`, `PSI` = `storage/PlayerStorageImpl.java`,
`CSI` = `storage/CacheStorageImpl.java`, `SA` = `storage/adapter/StorageAdapter.java`,
`FA` = `storage/adapter/file/FileAdapter.java`, `MA` = `storage/adapter/mysql/MySQLAdapter.java`,
`MP` = `storage/adapter/mysql/MySQLProvider.java`, `PA` = `storage/adapter/postgresql/PostgreSQLAdapter.java`,
`PP` = `storage/adapter/postgresql/PostgreSQLProvider.java`.

Units convention used everywhere in this document:
- "epoch seconds" = `SRHelpers.getEpochSecond()` = `TimeUnit.MILLISECONDS.toSeconds(System.currentTimeMillis())` (`utils/SRHelpers.java:108-110`).
- Mojang textures `timestamp` (inside the base64 `value`) is epoch **milliseconds** (decoded via `PropertyUtils.getSkinProfileData`, `api/PropertyUtils.java:98-104`; see 01-api-and-model.md).

---

## 1. Architecture overview

```
SkinStorageImpl (api SkinStorage)  ─┐
PlayerStorageImpl (api PlayerStorage)├─► AdapterReference ─► StorageAdapter (one of FileAdapter | MySQLAdapter | PostgreSQLAdapter)
CacheStorageImpl (api CacheStorage) ─┘                         │
GUIStorage (GUI pages)                                         └─ MySQLProvider / PostgreSQLProvider (connection pools)
HardcodedSkins (static, from resources/hardcoded_skins.json)
SkinInput (prefix parser "player:" / "custom:")
```

- There is no caching layer in memory: every storage call goes straight to the adapter (disk or SQL). The only in-memory data is `HardcodedSkins.SKINS` and the `RecommendationsState` (owned by connections, see 03-connections.md).
- There is no explicit locking anywhere in `storage/**` (no `synchronized`, no locks). Atomicity is whatever the backend provides per call (SQL single statement upsert; file: whole-file rewrite). Read-modify-write sequences are not atomic (see §12).

### 1.1 `AdapterReference` (`storage/AdapterReference.java`)
- Holds a mutable `StorageAdapter adapter` (Lombok `@Setter`, line 26-28).
- `get()` → `Objects.requireNonNull(adapter, "We're not connected to a storage backend!")` (line 31-33) — throws `NullPointerException` with that message if storage not loaded.
- `getOrDefault(fn, default)` / `getOrDefaultThrowing(fn, default)` return `default` when adapter is null (lines 35-47). Used only by the cooldown manager (`commands/library/SRCommandManager.java:221-223`).

### 1.2 Adapter selection (`plugin/SRPlugin.java:231-273`, `loadStorage()`)
Order:
1. Get `SkinStorageImpl` singleton, read `database.type` (`DatabaseConfig.DATABASE_TYPE`, enum `FILE|MYSQL|POSTGRESQL`, default `FILE`).
2. `FILE` → construct `FileAdapter` (its constructor runs migration + `init()`; §3.1).
   `POSTGRESQL` → `PostgreSQLProvider.initPool()`, then `PostgreSQLAdapter.init()`, log info `"Connected to PostgreSQL!"`.
   `MYSQL` → `MySQLProvider.initPool()`, then `MySQLAdapter.init()`, log info `"Connected to MySQL!"`.
3. `AdapterReference.setAdapter(adapter)`.
4. `adapter.runAsync(skinStorage::preloadDefaultSkins)` (platform async; §7.1).
5. On `SQLException | RuntimeException`: log severe `"§cCan't connect to %s! Disabling SkinsRestorer."` with `%s` = `"file storage"` / `"MySQL"` / `"PostgreSQL"`, and throw `InitializeException` (plugin disables; see 05-core-misc.md).

---

## 2. Domain model (`storage/model/**`) and the API data types

All classes are Lombok value objects. `of(...)` is the static constructor.

| Class (file) | Fields (in order) | Mutability / notes |
|---|---|---|
| `PlayerData` (`model/player/PlayerData.java:27-38`) | `UUID uniqueId`; `@Nullable SkinIdentifier skinIdentifier`; `boolean offlineModeWarningDismissed` | `@Data`; `skinIdentifier` and `offlineModeWarningDismissed` are mutable. `of(uuid, id)` = `of(uuid, id, false)`. |
| `HistoryData` (`model/player/HistoryData.java:24-29`) | `long timestamp` (epoch seconds); `SkinIdentifier skinIdentifier` | `@Data` → equals/hashCode on both fields. |
| `FavouriteData` (`model/player/FavouriteData.java:24-29`) | `long timestamp` (epoch seconds); `SkinIdentifier skinIdentifier` | `@Data`. |
| `LegacyPlayerData` (`model/player/LegacyPlayerData.java:23-28`) | `String playerName`; `String skinName` | pre-v15 player→skin-name link. |
| `PlayerSkinData` (`model/skin/PlayerSkinData.java:26-33`) | `UUID uniqueId`; `String lastKnownName`; `SkinProperty property`; `long timestamp` (epoch **seconds**, time it was fetched/stored) | immutable. |
| `URLSkinData` (`model/skin/URLSkinData.java:25-32`) | `String url`; `String mineSkinId`; `SkinProperty property`; `SkinVariant skinVariant` | immutable. |
| `URLIndexData` (`model/skin/URLIndexData.java:24-32`) | `String url`; `SkinVariant skinVariant` | Javadoc: "A URL can be generated both as SLIM and as CLASSIC, so we need to find the default determined by MineSkin." |
| `CustomSkinData` (`model/skin/CustomSkinData.java:29-43`) | `String skinName`; `@Nullable ComponentString displayName`; `SkinProperty property` | private ctor; `of()` lower-cases `skinName` via `sanitizeCustomSkinName` = `skinName.toLowerCase(Locale.ROOT)` (line 40-42). |
| `LegacySkinData` (`model/skin/LegacySkinData.java:24-29`) | `String skinName`; `SkinProperty property` | pre-v15 skins with a real (expiring) timestamp. |
| `MojangCacheData` (`model/cache/MojangCacheData.java:27-40`) | `UUID uniqueId` (null = "not premium / does not exist"); `long timestamp` (epoch seconds) | `getUniqueId()` returns `Optional`. |
| `SA.StorageCooldown` (record, `SA:146-147`) | `UUID owner, String groupName, Instant creationTime, Duration duration` | Group names used: `"skin"` (`commands/SkinCommand.java:85`), `"skull"` (`commands/SkullCommand.java:83`). |

API types used by storage (spec'd fully in 01):
- `SkinIdentifier` (`api/property/SkinIdentifier.java`): `identifier` (String, non-null), `skinVariant` (nullable, only for URL), `skinType` (non-null). `ofPlayer(uuid)` → `(uuid.toString(), null, PLAYER)`; `ofURL(url, variant)` → `(url, variant, URL)`; `ofCustom(name)` → `(name.toLowerCase(Locale.ROOT), null, CUSTOM)`; `of(id, variant, type)` raw. `getPlayerUniqueId()` throws `IllegalStateException("This skin identifier is not for a player skin.")` if not PLAYER, else `UUID.fromString(identifier)` (lines 58-115). `@Data` equality = all three fields.
- `SkinType` = `PLAYER, URL, CUSTOM, LEGACY` (`api/property/SkinType.java:20-38`); `SkinVariant` = `CLASSIC, SLIM`.
- `InputDataResult(identifier, property)`, `MojangSkinDataResult(uniqueId, skinProperty)`.
- `SkinProperty(value, signature)`.

`storage/SkinInput.java` (record `SkinInput(String name, @Nullable SkinType typeHint)`):
- `parse(input)` (line 46-53): if `input.startsWith("player:")` → `(input.substring(7), PLAYER)`; else if `startsWith("custom:")` → `(input.substring(7), CUSTOM)`; else `(input, null)`. Case-sensitive prefixes, no trimming.

---

## 3. File backend (`FileAdapter`)

### 3.1 Construction, folders, migration (`FA:73-105`)
`dataFolder` = plugin data folder (platform; for Bukkit `plugins/SkinsRestorer/`).
Folders: `skins/`, `players/`, `cooldowns/`, `cache/`, `legacy/` (`FA:76-80`).

Constructor order (`FA:74-89`):
1. `migrate(dataFolder)` (IOException → `IllegalStateException`):
   1. `SRHelpers.renameFile(dataFolder, "Skins", "skins")` then `renameFile(dataFolder, "Players", "players")` (`FA:100-101`). `renameFile` (`utils/SRHelpers.java:112-129`): lists children of parent; if `oldName` exists **and** neither `"<newName>_temp"` nor `newName` exists (exact, case-sensitive string compare of listing), moves `old → newName_temp → newName` (two moves for case-insensitive filesystems).
   2. `migrateSkins()` (§3.6), then `migratePlayers()` (§3.6).
2. `init()` (`FA:92-97`): `createDirectoriesSafe` for `skins`, `players`, `cooldowns`, `cache` (NOT `legacy`). `createDirectoriesSafe` (`SRHelpers.java:291-299`): if `!Files.isDirectory(path)` → `Files.createDirectories`, failure → `IllegalStateException("Failed to create directories: %s")`.

### 3.2 File naming (`FA:933-994`)

| Data | Path | Name rule |
|---|---|---|
| Player data | `players/<uuid>.player` | `uuid.toString()` (lower-case dashed) |
| Player skin | `skins/<uuid>.playerskin` | |
| URL skin | `skins/<sha256hex(url)>_<VARIANT>.urlskin` | `SRHelpers.hashSha256ToHex(url)`: SHA-256 of UTF-8 bytes, lower-case hex, 64 chars (`SRHelpers.java:88-106`); `VARIANT` = `CLASSIC`/`SLIM` (enum `name()`) |
| URL index | `skins/<sha256hex(url)>.urlindex` | |
| Custom skin | `skins/<name>.customskin` | name lower-cased with `Locale.ROOT` by every caller (`FA:526,546,558`); no other sanitising (no path-char filtering) |
| Legacy skin | `legacy/skins/<name>.legacyskin` | name lower-cased with JVM **default locale** `toLowerCase()` (`FA:990-994`, intentional to match old behaviour) |
| Legacy player | `legacy/players/<name>.legacyplayer` | default-locale `toLowerCase()` (`FA:984-988`) |
| Cooldown | `cooldowns/<uuid>_<groupName>.cooldown` | e.g. `cooldowns/069a79f4-44e9-4726-a5be-fca90e38aaf5_skin.cooldown` |
| Mojang name cache | `cache/<playerName>.mojangcache` | **raw** name, case preserved (no lower-casing!) |

Example: URL `https://example.com/skin.png` → `skins/546c300ea109be60e6b15a0c198b808af90a46bc79c359c3fbec48a236537c02_CLASSIC.urlskin` and `skins/546c300ea109be60e6b15a0c198b808af90a46bc79c359c3fbec48a236537c02.urlindex`.

### 3.3 Serialisation rules
- Gson: `new GsonBuilder().disableHtmlEscaping().registerTypeAdapter(ComponentString.class, ComponentStringSerializer).create()` (`FA:67-70`). Therefore:
  - compact single-line JSON (no pretty print), field order = Java declaration order;
  - `null` fields are **omitted** (Gson default without `serializeNulls`);
  - enums written as their name (`"CLASSIC"`, `"PLAYER"`), UUIDs as dashed strings;
  - no HTML escaping (`<`, `>`, `=`, `'` written literally);
  - `ComponentString` is written as a JSON *string* whose content is the component JSON text (`FA:999-1009`): serialize → `new JsonPrimitive(src.jsonString())`; deserialize → `new ComponentString(json.getAsString())`.
- Unknown fields are ignored on read; missing primitives default to 0/false; missing lists → null → treated as empty.
- Writes go through `SRHelpers.writeIfNeeded(path, content)` (`SRHelpers.java:301-311`): if the file exists, read it and only write when content differs; if absent, create parent dirs then write. `Files.writeString` (UTF-8, truncate+create) — **not** atomic (no temp file + rename).
- Reads: `Files.readString` (UTF-8) + `gson.fromJson`. Any exception (I/O, JSON syntax) during a typed `get*` is wrapped into `StorageException` (`FA:223-225` etc.). Missing file → `Optional.empty()`.
- Write failures (`IOException`) are logged `logger.warning("<msg> " + key, e)` and swallowed (never thrown). Messages are verbatim:
  - `"Failed to save player data for "` (`FA:239`), `"Failed to add player history for "` (292), `"Failed to remove player history for "` (310), `"Failed to trim player history for "` (335), `"Failed to add player favourite for "` (348), `"Failed to remove player favourite for "` (366), `"Failed to trim player favourites for "` (391), `"Failed to remove player skin data for "` (421), `"Failed to save player skin data for "` (434), `"Failed to remove URL skin data for "` (464), `"Failed to save URL skin data for "` (477), `"Failed to remove URL skin index for "` (507), `"Failed to save URL skin index for "` (520), `"Failed to remove custom skin data for "` (552), `"Failed to save custom skin data for "` (566), `"Failed to remove legacy skin data for "` (598), `"Failed to remove legacy player data for "` (630), `"Failed to save cached UUID for "` (848), `"Failed to save cooldown data for "` (918), `"Failed to remove cooldown data for "` (929).

### 3.4 File formats (JSON, one object per file)

`CURRENT_DATA_VERSION` = 1 for every file type except `PlayerFile` = 2.

**`.player`** (`adapter/file/model/player/PlayerFile.java:35-144`): fields `uniqueId`, `skinIdentifier` (`IdentifierFile`: `identifier`, `skinVariant`, `type`), `offlineModeWarningDismissed`, `history` (list of `{timestamp, skinIdentifier: IdentifierFile}`), `favourites` (same shape), `dataVersion`.
```json
{"uniqueId":"069a79f4-44e9-4726-a5be-fca90e38aaf5","skinIdentifier":{"identifier":"https://example.com/skin.png","skinVariant":"SLIM","type":"URL"},"offlineModeWarningDismissed":false,"history":[{"timestamp":1733400000,"skinIdentifier":{"identifier":"xknat","type":"CUSTOM"}}],"favourites":[{"timestamp":1733400100,"skinIdentifier":{"identifier":"8667ba71-b85a-4004-af54-457a9734eed7","type":"PLAYER"}}],"dataVersion":2}
```
- Note the JSON key for the skin type is `type` (not `skinType`), `IdentifierFile` lines 87-103.
- `skinIdentifier` omitted when the player has no set skin. `history`/`favourites` omitted until first written.
- `PlayerFile.create(uuid)` sets `uniqueId`, `dataVersion = 2` (lines 44-49). `setOfflineModeWarningDismissed` also forces `dataVersion = 2` (line 63-66), so every `setPlayerData` upgrades the version. Read path ignores `dataVersion`.
- `toPlayerData()`: `skinIdentifier == null ? null : SkinIdentifier.of(identifier, skinVariant, type)` (lines 51-57, 100-102).
- `getHistoryData()` / `getFavouritesData()`: null → `List.of()` (lines 68-82).

**`.playerskin`** (`PlayerSkinFile.java:29-52`): `uniqueId, lastKnownName, value, signature, timestamp, dataVersion`.
```json
{"uniqueId":"069a79f4-44e9-4726-a5be-fca90e38aaf5","lastKnownName":"Notch","value":"ewogICJ0aW1lc3RhbXAiIDog...","signature":"Ab12...==","timestamp":1733400000,"dataVersion":1}
```
**`.urlskin`** (`URLSkinFile.java:28-51`): `url, mineSkinId, value, signature, skinVariant, dataVersion`.
```json
{"url":"https://example.com/skin.png","mineSkinId":"3f4c2b1e0a9d4c7e8b6a5f4e3d2c1b0a","value":"ewog...","signature":"Qm9...","skinVariant":"CLASSIC","dataVersion":1}
```
**`.urlindex`** (`URLIndexFile.java:27-44`): `url, skinVariant, dataVersion`.
```json
{"url":"https://example.com/skin.png","skinVariant":"CLASSIC","dataVersion":1}
```
**`.customskin`** (`CustomSkinFile.java:29-50`): `skinName, displayName (optional, component JSON as string), value, signature, dataVersion`.
```json
{"skinName":"myskin","displayName":"{\"text\":\"My Skin\",\"color\":\"gold\"}","value":"ewog...","signature":"Qm9...","dataVersion":1}
```
(`toCustomSkinData` re-lowercases `skinName`, line 47-49.)

**`.legacyskin`** (`LegacySkinFile.java:27-46`): `skinName, value, signature, dataVersion`.
**`.legacyplayer`** (`LegacyPlayerFile.java:26-43`): `playerName, skinName, dataVersion`.
```json
{"playerName":"Steve123","skinName":"notch\n","dataVersion":1}
```
(the trailing `\n` illustrates the quirk in §3.6.)

**`.cooldown`** (`CooldownFile.java:30-56`): `uniqueId, groupName, creationTime (epoch seconds), duration (seconds), dataVersion`.
```json
{"uniqueId":"069a79f4-44e9-4726-a5be-fca90e38aaf5","groupName":"skin","creationTime":1733400000,"duration":30,"dataVersion":1}
```
**`.mojangcache`** (`MojangCacheFile.java:28-45`): `uniqueId` (omitted when not premium), `timestamp` (epoch seconds), `dataVersion`.
```json
{"uniqueId":"069a79f4-44e9-4726-a5be-fca90e38aaf5","timestamp":1733400000,"dataVersion":1}
{"timestamp":1733400000,"dataVersion":1}
```

### 3.5 Operation semantics (file)
- `getPlayerData(uuid)` (`FA:211-226`): missing → empty; else parse → `toPlayerData()`; any error → `StorageException`.
- `setPlayerData(uuid, data)` (`FA:229-241`): `loadPlayerFile(uuid)` (returns empty on missing **or on parse error**, logging `"Failed to load player file for " + uuid` — so a corrupt file is silently replaced by a fresh one, losing history/favourites) or `PlayerFile.create(uuid)`; set identifier + dismissed flag; write. History/favourites preserved.
- `getPlayerHistory(uuid, offset, limit)` / `getPlayerFavourites` (`FA:244-275`): load file (missing/corrupt → empty list), sort by `timestamp` **descending** (stable sort, ties keep file order), `skip(offset).limit(limit)`. Never throws.
- `getPlayerHistoryCount` / `getPlayerFavouriteCount` (`FA:258-281`): list size, 0 if no file.
- `addPlayerHistory` / `addPlayerFavourite` (`FA:284-350`): append to list (creates file if missing) and write. No de-dup at this level.
- `removePlayerHistory(uuid, timestamp)` (`FA:297-312`): remove **all** entries with equal timestamp.
- `removePlayerFavourite(uuid, id)` (`FA:353-368`): remove all entries whose `SkinIdentifier` equals `id` (identifier + variant + type).
- `trimPlayerHistory/Favourites(uuid, keep)` (`FA:315-393`): if `size <= keep` no-op; else keep the `keep` newest by timestamp (written in descending order). `keep` 0 → empties the list.
- Player skin / URL skin / URL index / custom / legacy / cache `get*`: missing → empty, error → `StorageException`. `remove*`: `Files.deleteIfExists`. `set*`: build file object, `writeIfNeeded`.
- Custom names are lower-cased (`Locale.ROOT`) in get/set/remove (`FA:526,546,558`).
- `getTotalCustomSkins()` = `getCustomGUISkinFiles(0, Integer.MAX_VALUE).size()` (`FA:635-637`).
- `getCustomGUISkinFiles(offset, limit)` (`FA:662-713`):
  1. `onlyList = gui.custom.onlyShowList`, `onlyListSkins = gui.custom.list` lower-cased (`Locale.ROOT`) into a Set.
  2. `Files.walk(skinsFolder, 1)` → regular files only → sort by file name (lexicographic `Path` compare, i.e. by UTF-16 code units; upper before lower).
  3. For each: split at the **last** `.`; skip if no dot; skip if name starts with `"sr-recommendation-"` or extension ≠ `"customskin"`; if `onlyList` and lower-cased name not in set → skip; then offset counting over valid files only; add; stop when `files.size() >= limit`.
  4. I/O error → warning `"Failed to load GUI files"`, returns what it has.
- `getCustomGUISkins(offset, limit)` (`FA:640-660`): for each file name → `getCustomSkinData(name).orElseThrow()` → `GUIRawSkinEntry(SkinIdentifier.ofCustom(name), displayName ?: convertPlainToJson(name), PropertyUtils.getSkinTextureHash(property), List.of())`. `StorageException` → warning `"Failed to load skin data for " + fileName` and entry skipped.
- `getTotalPlayerSkins` / `getPlayerGUISkinFiles` / `getPlayerGUISkins` (`FA:716-794`): same algorithm with extension `"playerskin"`, no recommendation filter, `gui.players.onlyShowList` / `gui.players.list` (UUID strings lower-cased) ; entry = `(SkinIdentifier.ofPlayer(UUID.fromString(name)), convertPlainToJson(lastKnownName), textureHash, List.of())`.
- `purgeStoredOldSkins(target)` (`FA:797-818`): list `skins/*.playerskin`; for each parse; if `timestamp != 0 && timestamp < target` → delete. Any exception (including JSON parse of one file) → `StorageException` aborting the remaining files.
- `getAllCooldownProfiles()` (`FA:853-873`): every entry in `cooldowns/`; `fileName.split("_")`; if not exactly 2 parts skip; `UUID.fromString(parts[0])` (throws `IllegalArgumentException` uncaught on garbage); returns one UUID **per file** (duplicates possible). Dir I/O error → `StorageException`.
- `getCooldowns(owner)` (`FA:876-907`): same split; `UUIDUtils.parseUniqueIdNullable(parts[0])` must equal owner; parse JSON → `toCooldownData()`; parse failure → `logger.debug("Failed to load cooldown data for " + owner, e)` and skip.
- `setCooldown` / `removeCooldown` (`FA:910-931`): write / delete `cooldowns/<uuid>_<group>.cooldown`.

### 3.6 Legacy (pre-v15) file migration
`migrateSkins()` (`FA:155-208`) — only if `skins/` exists:
1. Iterate `skins/*.skin` (glob). On first match: create `legacy/skins/`, log info `"Migrating legacy skin files to new format..."`.
2. `skinName` = file name minus `.skin` (case preserved). If `legacy/skins/<skinName>.legacyskin` already exists → `continue` (old file is kept!).
3. Read whole file, `split("\n")`; fewer than 2 lines → `IOException("Invalid skin file format: expected at least 2 lines, got " + n)`.
4. `value = lines[0].trim()`, `signature = lines[1].trim()`.
5. If exactly 2 lines **or** `isLegacyCustomSkinTimestamp(Long.parseLong(lines[2].trim()))` → `setCustomSkinData(skinName, CustomSkinData.of(skinName, null, prop))` (→ `skins/<lowercase>.customskin`); else write `LegacySkinFile` to `legacy/skins/<skinName>.legacyskin` (name **not** lower-cased here, case preserved; reads later lower-case → mismatch on case-sensitive FS if the original name had capitals).
6. `Files.deleteIfExists(oldFile)`. Per-file exceptions → warning `"Failed to migrate legacy skin file: " + fileName`. Directory error → warning `"Failed to migrate legacy skin files"`. At the end if anything matched → info `"Skin files migration complete!"`.

`isLegacyCustomSkinTimestamp(ts)` (`SA:132-138`): true if `ts == 0L || ts == -1L || ts >= 4102444800000L` (2100-01-01 in ms). Old SR wrote these sentinel timestamps for custom skins.

`migratePlayers()` (`FA:107-153`) — only if `players/` exists:
1. Iterate `players/*.player`. `playerName` = file name minus `.player`.
2. If `playerName` parses as a UUID (`UUIDUtils.tryParseUniqueId`) → **`return`** from the whole migration ("we assume the migration has already been done").
3. On first legacy file: create `legacy/players/`, info `"Migrating legacy player files to new format..."`.
4. If `legacy/players/<playerName>.legacyplayer` exists → `continue`.
5. `skinName = Files.readString(path)` (NOT trimmed). Write `LegacyPlayerFile(playerName, skinName)` to `legacy/players/<playerName>.legacyplayer` (case preserved), delete the old file.
6. Errors → warning `"Failed to migrate legacy player file: " + fileName`; dir error → `"Failed to migrate legacy player files"`; end → info `"Player files migration complete!"` if any.

The `.legacyplayer` files are consumed lazily at login by `SA.migrateLegacyPlayer` (§8).

---

## 4. MySQL / MariaDB backend

### 4.1 Connection (`MP`)
- `initPool()` (`MP:42-54`): JDBC URL = `"jdbc:mariadb://%s:%d/%s?maxPoolSize=%d&%s".formatted(host, port, database, maxPoolSize, options)`; `Configuration.parse(url)`; `pool = Pools.retrievePool(configuration.clone(username, password))` (MariaDB Connector/J internal pool).
- Config keys (`config/DatabaseConfig.java:32-40`): `database.type` (FILE), `database.host` ("localhost"), `database.port` (3306, capped 1..65535), `database.database` ("db"), `database.username` ("root"), `database.password` ("pass"), `database.maxPoolSize` (10, capped 1..1000), `database.tablePrefix` ("sr_"), `database.connectionOptions` ("sslMode=trust&serverTimezone=UTC").
- `update(sql, vars...)` (`MP:56-76`): new pooled connection, `prepareStatement`, `setObject(i, var)` 1-based, `executeUpdate()`. On `SQLException`: if `errorCode == 1060` (duplicate column) return -1 silently; else warning `"MySQL error: %s"` (message) and return -1 (unit tests: `AssertionError`). **Never throws** — writes fail silently apart from the log.
- `query(sql, vars...)` (`MP:78-86`): same, returns `ps.executeQuery()`; the statement and connection are closed by try-with-resources before the caller iterates (relies on the MariaDB driver keeping a fully-fetched result readable). Throws `SQLException`.
- Parameter error message: `"Error while setting prepared statement variable #%d (%s): %s"` (`MP:95`).

### 4.2 Schema (`MA:62-126`; `<p>` = `database.tablePrefix`)
All `ENGINE=InnoDB DEFAULT CHARSET=utf8`.

```sql
CREATE TABLE IF NOT EXISTS `<p>cache` (`name` VARCHAR(16) NOT NULL, `uuid` VARCHAR(36), `timestamp` BIGINT(20) NOT NULL, PRIMARY KEY (`name`));
CREATE TABLE IF NOT EXISTS `<p>cooldowns` (`uuid` VARCHAR(36), `group_name` VARCHAR(36) NOT NULL, `creation_time` BIGINT(20) NOT NULL, `duration` BIGINT(20) NOT NULL, PRIMARY KEY (`uuid`, `group_name`));
CREATE TABLE IF NOT EXISTS `<p>players` (`uuid` VARCHAR(36) NOT NULL, `skin_identifier` VARCHAR(2083), `skin_variant` VARCHAR(20), `skin_type` VARCHAR(20), `offline_mode_warning_dismissed` BOOLEAN NOT NULL DEFAULT FALSE, PRIMARY KEY (`uuid`));
CREATE TABLE IF NOT EXISTS `<p>player_history` (`uuid` VARCHAR(36) NOT NULL, `timestamp` BIGINT(20) NOT NULL, `skin_identifier` VARCHAR(2083) NOT NULL, `skin_variant` VARCHAR(20), `skin_type` VARCHAR(20) NOT NULL, PRIMARY KEY (`uuid`, `timestamp`));
CREATE TABLE IF NOT EXISTS `<p>player_favourites` ( same columns as player_history, PRIMARY KEY (`uuid`, `timestamp`));
CREATE TABLE IF NOT EXISTS `<p>player_skins` (`uuid` VARCHAR(36) NOT NULL, `last_known_name` VARCHAR(16), `value` TEXT NOT NULL, `signature` TEXT NOT NULL, `timestamp` BIGINT(20) NOT NULL, PRIMARY KEY (`uuid`));
CREATE TABLE IF NOT EXISTS `<p>url_skins` (`url` VARCHAR(266) CHARACTER SET ascii NOT NULL, `mine_skin_id` VARCHAR(36), `value` TEXT NOT NULL, `signature` TEXT NOT NULL, `skin_variant` VARCHAR(20) NOT NULL, PRIMARY KEY (`url`, `skin_variant`));
CREATE TABLE IF NOT EXISTS `<p>url_index` (`url` VARCHAR(266) CHARACTER SET ascii NOT NULL, `skin_variant` VARCHAR(20), PRIMARY KEY (`url`));
CREATE TABLE IF NOT EXISTS `<p>custom_skins` (`name` VARCHAR(36) NOT NULL, `display_name` TEXT, `value` TEXT NOT NULL, `signature` TEXT NOT NULL, PRIMARY KEY (`name`));
```
Created only during legacy migration: `<p>legacy_players` (`name` varchar(17) NOT NULL, `skin_name` varchar(19) NOT NULL, PK name) (`MA:203-206`), `<p>legacy_skins` (`name` varchar(36) NOT NULL, `value` text NOT NULL, `signature` text NOT NULL, PK name) (`MA:239-243`).
Comments in source: url length 266 = "Max chatbox command length, ASCII keeps key under 767 bytes" (`MA:109,117`).
Column encoding: `skin_type`/`skin_variant` hold enum names (`PLAYER`, `CLASSIC`…), `uuid` dashed lower-case strings, `display_name` the component JSON string, timestamps epoch seconds.

### 4.3 Migrations run by `init()` in order (`MA:128-143`); `IOException` → severe `"Failed to migrate tables"`
1. **v14 legacy player table** `migrateLegacyPlayerTable()` (`MA:190-224`): table name read from `<dataFolder>/legacy_player_table.txt` (written by `ConfigMigratorService` from old key `MySQL.PlayerTable`, default "Players", `config/ConfigMigratorService.java:117-125`). If file absent → skip. If table does not exist (`SHOW TABLES LIKE '<name>'`) → info `"Legacy player table to seems to no longer exist, this may be because it was already migrated! Skipping player table migration..."`, `plugin.moveToArchive(file)` (moves to `archive/<file>_<epochSeconds>`). Else info `"Migrating legacy player table to new format..."`, create `<p>legacy_players`, `SELECT * FROM <legacy>` and for each row insert `(name=Nick, skin_name=Skin)`; `SQLException` → severe `"Failed to migrate legacy player table"`; then `DROP TABLE <legacy>`, delete the txt file, info `"Player migration complete!"`.
2. **v14 legacy skin table** `migrateLegacySkinTable()` (`MA:226-268`): table name from `legacy_skin_table.txt` (old key `MySQL.SkinTable`, default "Skins"). Same skip/archive logic with message `"Legacy skin table to seems to no longer exist, this may be because it was already migrated! Skipping skin table migration..."`. Else info `"Migrating legacy skin table to new format..."`, create `<p>legacy_skins`, for each row read `Nick, Value, Signature, timestamp` (string); if `timestamp == null || isLegacyCustomSkinTimestamp(parseLong)` → `setCustomSkinData(name, ...)` into `custom_skins` (lower-cased); else insert into `legacy_skins (name, value, signature)` (case preserved). `SQLException` → rethrown as `IOException` (aborts, table not dropped). Then ``DROP TABLE `<legacy>` ``, delete txt, info `"Skin migration complete!"`.
3. **v15** `migrateV15()` (`MA:152-161`): if `<p>cache` has column `is_premium` → `ALTER TABLE ... DROP COLUMN is_premium`; if `<p>custom_skins` lacks `display_name` → `ADD COLUMN display_name TEXT`.
4. **v15.9.4** `migrateURLSkinTable()` (`MA:163-188`): if `url_skins` exists and `SELECT IS_NULLABLE FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_NAME = ? AND COLUMN_NAME = 'skin_variant'` returns `"YES"` → info `"Migrating URL skin table to use composite primary key..."`, `DELETE ... WHERE skin_variant IS NULL`, `ALTER TABLE ... DROP PRIMARY KEY, ADD PRIMARY KEY (url, skin_variant)`, `MODIFY COLUMN skin_variant VARCHAR(20) NOT NULL`, info `"URL skin table migration complete!"`. `SQLException` → warning `"Failed to check URL skin table schema"`. (Note the INFORMATION_SCHEMA query is not filtered by database name.)
5. **v15.13** `migratePlayerTable()` (`MA:146-150`): add `offline_mode_warning_dismissed BOOLEAN NOT NULL DEFAULT FALSE` if missing.

Helpers: `tableExists` = `SHOW TABLES LIKE '<t>'` (string-concatenated; `_` in prefix acts as a LIKE wildcard), error → severe `"Failed to check if table exists"`, false. `columnExists` = ``SHOW COLUMNS FROM `<t>` LIKE '<c>'``, error → severe `"Failed to check if column exists"`, false (`MA:270-286`).

### 4.4 Queries (MySQL; all with `?` placeholders unless noted)
| Operation | SQL | Notes |
|---|---|---|
| getPlayerData | `SELECT * FROM <p>players WHERE uuid=?` | identifier built only if `skin_identifier` and `skin_type` non-null; variant `valueOf` if non-null; `offline_mode_warning_dismissed` via `getBoolean` (`MA:289-307`) |
| setPlayerData | `INSERT INTO <p>players (uuid, skin_identifier, skin_type, skin_variant, offline_mode_warning_dismissed) VALUES (?, ?, ?, ?, ?) ON DUPLICATE KEY UPDATE skin_identifier=?, skin_type=?, skin_variant=?, offline_mode_warning_dismissed=?` | null identifier → all three columns NULL (`MA:310-330`) |
| getPlayerHistory | `SELECT * FROM <p>player_history WHERE uuid=? ORDER BY \`timestamp\` DESC LIMIT ?, ?` (offset, limit) | (`MA:333-355`) |
| getPlayerHistoryCount | `SELECT COUNT(*) FROM <p>player_history WHERE uuid=?` | |
| getPlayerFavourites / Count | same on `<p>player_favourites` | |
| addPlayerHistory / addPlayerFavourite | `INSERT INTO <t> (uuid, timestamp, skin_identifier, skin_type, skin_variant) VALUES (?, ?, ?, ?, ?) ON DUPLICATE KEY UPDATE skin_identifier=?, skin_type=?, skin_variant=?` | same-second entries overwrite each other |
| removePlayerHistory | `DELETE FROM <p>player_history WHERE uuid=? AND \`timestamp\`=?` | |
| trimPlayerHistory / Favourites | `DELETE FROM <t> WHERE uuid=? AND \`timestamp\` NOT IN (SELECT \`timestamp\` FROM (SELECT \`timestamp\` FROM <t> WHERE uuid=? ORDER BY \`timestamp\` DESC LIMIT ?) AS keep_rows)` | derived table works around MySQL "LIMIT in IN subquery" restriction (`MA:431-436`) |
| removePlayerFavourite | `DELETE FROM <p>player_favourites WHERE uuid=? AND skin_identifier=? AND skin_type=? AND skin_variant <=> ?` | null-safe equality (`MA:455-459`) |
| getPlayerSkinData | `SELECT * FROM <p>player_skins WHERE uuid=?` | |
| removePlayerSkinData | `DELETE FROM <p>player_skins WHERE uuid=?` | |
| setPlayerSkinData | `INSERT INTO <p>player_skins (uuid, last_known_name, value, signature, timestamp) VALUES (?, ?, ?, ?, ?) ON DUPLICATE KEY UPDATE last_known_name=?, value=?, signature=?, timestamp=?` | |
| getURLSkinData | `SELECT * FROM <p>url_skins WHERE url=? AND skin_variant=?` | |
| removeURLSkinData | `DELETE FROM <p>url_skins WHERE url=? AND skin_variant=?` | |
| setURLSkinData | `INSERT INTO <p>url_skins (url, mine_skin_id, value, signature, skin_variant) VALUES (?, ?, ?, ?, ?) ON DUPLICATE KEY UPDATE mine_skin_id=?, value=?, signature=?` | |
| getURLSkinIndex / remove / set | `SELECT * FROM <p>url_index WHERE url=?` / `DELETE FROM <p>url_index WHERE url=?` / `INSERT INTO <p>url_index (url, skin_variant) VALUES (?, ?) ON DUPLICATE KEY UPDATE skin_variant=?` | |
| getCustomSkinData / remove / set | `SELECT * FROM <p>custom_skins WHERE name=?` / `DELETE ... WHERE name=?` / `INSERT INTO <p>custom_skins (name, display_name, value, signature) VALUES (?, ?, ?, ?) ON DUPLICATE KEY UPDATE display_name=?, value=?, signature=?` | name lower-cased (`Locale.ROOT`) first; returned `skinName` is the lower-cased *query* string |
| getLegacySkinData / remove | `SELECT * FROM <p>legacy_skins WHERE name=?` / `DELETE ...` | only if `tableExists(<p>legacy_skins)`, else empty / no-op; name **not** lower-cased (`MA:608-632`) |
| getLegacyPlayerData / remove | `SELECT * FROM <p>legacy_players WHERE name=?` / `DELETE ...` | same, not lower-cased (`MA:635-658`) |
| getTotalCustomSkins | `SELECT COUNT(*) FROM (<customQuery(0,-1)>) AS subquery` | error → warning `"Failed to get total custom skins"`, 0 |
| custom GUI query (`MA:699-724`) | ``SELECT `name`, `display_name`, `value` FROM <p>custom_skins WHERE `name` NOT LIKE 'sr-recommendation-%'`` + (if `gui.custom.onlyShowList` and list non-empty) `` AND `name` IN ('a', 'b')`` (lower-cased, **string-concatenated, not escaped**) + `` ORDER BY `name` ASC`` + (if `limit > 0`) ` LIMIT <offset>, <limit>` | entry display = `display_name` → `ComponentString`, else `convertPlainToJson(name)`; error → warning `"Failed to get stored skins"` |
| getTotalPlayerSkins | `SELECT COUNT(*) FROM (<playerQuery(0,-1)>) AS subquery` | error message is (copy-paste) `"Failed to get total custom skins"` |
| player GUI query (`MA:765-789`) | ``SELECT `uuid`, `last_known_name`, `value` FROM <p>player_skins`` + (onlyShowList & non-empty) `` WHERE `uuid` IN ('…')`` + `` ORDER BY `uuid` ASC`` + `LIMIT` as above | |
| purgeStoredOldSkins | `DELETE FROM <p>player_skins WHERE timestamp <> 0 AND timestamp<=?` | note `<=` (file uses `<`) |
| getCachedUUID | `SELECT * FROM <p>cache WHERE name=?` | null `uuid` column → not premium |
| setCachedUUID | `INSERT INTO <p>cache (name, uuid, timestamp) VALUES (?, ?, ?) ON DUPLICATE KEY UPDATE uuid=?, timestamp=?` | |
| getAllCooldownProfiles | ``SELECT DISTINCT `uuid` FROM <p>cooldowns`` | |
| getCooldowns | `SELECT * FROM <p>cooldowns WHERE uuid=?` | |
| setCooldown | `INSERT INTO <p>cooldowns (uuid, group_name, creation_time, duration) VALUES (?, ?, ?, ?) ON DUPLICATE KEY UPDATE creation_time=?, duration=?` | seconds |
| removeCooldown | `DELETE FROM <p>cooldowns WHERE uuid=? AND group_name=?` | |

---

## 5. PostgreSQL backend

### 5.1 Connection (`PP`)
- `initPool()` (`PP:43-76`): URL `"jdbc:postgresql://" + host + ":" + port + "/" + database` plus `"?" + options` if options non-blank. HikariCP: driver `org.postgresql.Driver`, username, password, `maximumPoolSize = maxPoolSize`, pool name `"SkinsRestorer-PostgreSQL"`. Closes any previous data source first. Same config keys as MySQL (note: defaults are MySQL-ish — port 3306 and options `sslMode=trust&serverTimezone=UTC` — the admin must change them for Postgres).
- `update` (`PP:78-92`): on `SQLException` warning `"PostgreSQL error: %s"`, return -1 (no 1060 special case).
- `query` (`PP:94-109`): returns a dynamic-proxy `ResultSet` whose `close()` also closes the statement and connection (`PP:111-133`).

### 5.2 Schema (`PA:57-121`)
Identical columns/PKs to MySQL without backticks, without `ENGINE/CHARSET`, `BIGINT` instead of `BIGINT(20)`, and `url VARCHAR(266) NOT NULL` (no ascii charset). No legacy tables; `getLegacySkinData`/`getLegacyPlayerData` always return empty, `remove*` no-ops (`PA:478-496`).

### 5.3 Migrations (`PA:123-171`)
1. `migrateURLSkinTable()`: `SELECT is_nullable FROM information_schema.columns WHERE table_name = ? AND column_name = 'skin_variant'`; if `"YES"`: info `"Migrating URL skin table to use composite primary key..."`, `DELETE FROM <p>url_skins WHERE skin_variant IS NULL`, `ALTER TABLE <p>url_skins DROP CONSTRAINT <p>url_skins_pkey`, `ALTER TABLE <p>url_skins ALTER COLUMN skin_variant SET NOT NULL`, `ALTER TABLE <p>url_skins ADD PRIMARY KEY (url, skin_variant)`, info `"URL skin table migration complete!"`; error → warning `"Failed to check URL skin table schema"`.
2. `migratePlayerTable()`: `columnExists` via `SELECT 1 FROM information_schema.columns WHERE table_name = ? AND column_name = ?`; add `offline_mode_warning_dismissed BOOLEAN NOT NULL DEFAULT FALSE`.

### 5.4 Query differences vs MySQL
- Upserts use `ON CONFLICT (<pk cols>) DO UPDATE SET col=EXCLUDED.col, ...` with a single parameter set (e.g. players: `ON CONFLICT (uuid) DO UPDATE SET skin_identifier=EXCLUDED.skin_identifier, skin_type=EXCLUDED.skin_type, skin_variant=EXCLUDED.skin_variant, offline_mode_warning_dismissed=EXCLUDED.offline_mode_warning_dismissed`, `PA:195-212`).
- Paging: `ORDER BY timestamp DESC LIMIT ? OFFSET ?` (params limit, offset) (`PA:217,255`).
- Trim: `DELETE FROM <t> WHERE uuid=? AND timestamp NOT IN (SELECT timestamp FROM <t> WHERE uuid=? ORDER BY timestamp DESC LIMIT ?)` (`PA:311-345`).
- Favourite removal: `skin_variant IS NOT DISTINCT FROM ?` (`PA:335`).
- GUI queries: `LIMIT <limit>` then ` OFFSET <offset>` only if `offset > 0` (`PA:557-562, 625-630`).
- Purge: `DELETE FROM <p>player_skins WHERE timestamp <> 0 AND timestamp<=?` (`PA:637`).

---

## 6. `StorageAdapter` interface contract (`SA:37-148`)
Methods (all keyed exactly as listed): `init()`; player data get/set; history get(offset,limit)/count/add/remove(timestamp)/trim(keep); favourites get/count/add/remove(SkinIdentifier)/trim; player skin get/remove/set; URL skin get(url, variant)/remove/set; URL index get/remove/set; custom skin get/remove/set; legacy skin get/remove; legacy player get/remove; `getTotalCustomSkins`, `getCustomGUISkins(offset, limit)`, `getTotalPlayerSkins`, `getPlayerGUISkins`, `purgeStoredOldSkins(targetEpochSeconds)`, `getCachedUUID(name)`, `setCachedUUID(name, data)`, `getAllCooldownProfiles`, `getCooldowns(owner)`, `setCooldown`, `removeCooldown`.
- Getters declare `throws StorageException` (checked, wraps cause; `SA:140-144`). Setters/removers never throw (errors logged).
- Default `migrateLegacyPlayer(playerName, uuid)` — see §8.
- Default `isLegacyCustomSkinTimestamp` — see §3.6.

---

## 7. `SkinStorageImpl` (skin data logic)

Constant `RECOMMENDATION_PREFIX = "sr-recommendation-"` (`SSI:56`; duplicated as `GUIStorage.RECOMMENDATION_PREFIX`, `storage/GUIStorage.java:45`).

### 7.1 `preloadDefaultSkins()` (`SSI:65-94`) — run async at startup
1. If `storage.defaultSkins.enabled` is false → return.
2. Copy `storage.defaultSkins.list`. For each entry: skip `"<random>"` (case-insensitive); else `findOrCreateSkinData(skin)`; on `DataRequestException | MineSkinException` → `logger.debug("DefaultSkin '%s' could not be found or requested! Removing from list..", e)` and mark for removal. (An `Optional.empty()` result is **not** treated as failure.)
3. If any removed → `settings.setProperty(DEFAULT_SKINS, remaining)` (in-memory config, not saved to disk here).
4. If the remaining list is empty → warning `"[WARNING] No more working DefaultSkin left... disabling feature"` and set `DEFAULT_SKINS_ENABLED = false`.

Default list value: `["xknat", "pistonmaster", "<random>"]`; entries have `".skin"` stripped on load (`config/StorageConfig.java:38-48`).

### 7.2 `isPlayerSkinExpired(timestamp)` (`SSI:412-422`)
- If `timestamp == -1` or `storage.disallowAutoUpdateSkin` → **not** expired.
- Else expired iff `timestamp + skinExpiresAfterMinutes*60 <= nowEpochSeconds`. `storage.skinExpiresAfter` default **15** (minutes, capped ≥0). With 0, any stored skin is always expired.

### 7.3 `updatePlayerSkinData(uuid, profileGetter, skipDbLookup, ignoreExpiry)` (private, `SSI:101-134`)
1. `optionalData = skipDbLookup ? empty : adapter.getPlayerSkinData(uuid)`; `currentSkin = optionalData.map(property)`.
2. `timestamp = -1`. If data present: if `!ignoreExpiry && !isPlayerSkinExpired(data.timestamp)` → **return currentSkin** (fresh). Otherwise `timestamp = PropertyUtils.getSkinProfileData(data.property).getTimestamp()` (the *textures* ms timestamp).
3. `skinProperty = profileGetter.getProfile(uuid)` (may throw `DataRequestException` → propagates). If empty → return `currentSkin` (stale data or empty).
4. `response = getSkinProfileData(skinProperty)`; if `response.timestamp <= timestamp` → return `currentSkin` ("API even returned older skin data"; nothing written, DB timestamp not refreshed).
5. `setPlayerSkinData(uuid, response.getProfileName(), skinProperty, nowEpochSeconds)`; return `skinProperty`.
6. `StorageException` → warning `"Failed to update skin data for %s"`, return empty.

Public `updatePlayerSkinData(uuid)` (`SSI:97-99`) = `updatePlayerSkinData(uuid, mojangAPI::getProfileFresh, false, true)` — always calls the network (getProfileFresh: Ely.by if enabled, else Mojang sessionserver directly; see 03).

### 7.4 `getPlayerSkin(nameOrUniqueId, allowExpired[, skipDbLookup=false])` (`SSI:137-186`)
1. `uuidParse = UUIDUtils.tryParseUniqueId(input)` (accepts dashed, or 32-char undashed).
2. If `invalidMinecraftUsername(input)` and not a UUID → return empty. (Username rule: length ≤ 16 and chars `[a-zA-Z0-9_-]`; `utils/ValidationUtil.java:29-44`. Empty string is "valid".)
3. If input is a **name**: `cached = cacheStorage.getCachedData(input, allowExpired)` (§9). If present:
   - cached UUID empty (known non-premium) → return empty;
   - else return `updatePlayerSkinData(uuid, mojangAPI::getProfile, skipDbLookup, false).map(p -> MojangSkinDataResult.of(uuid, p))`.
4. Otherwise (UUID input, or name cache miss/expired): `optional = mojangAPI.getSkin(input)` (network, see 03).
5. If input is a name: `adapter.setCachedUUID(input, MojangCacheData.of(optional.uuid or null, now))` (negative results cached too).
6. If `optional` present: return `updatePlayerSkinData(result.uuid, uuid -> Optional.of(result.property), skipDbLookup, false).map(p -> of(result.uuid, p))` — i.e. if a non-expired DB entry exists it wins over the just-downloaded property; else the new one is stored (subject to the timestamp check).
7. Else return empty. `StorageException` → warning `"Failed to get skin from cache for %s"`, empty. `DataRequestException` propagates.

### 7.5 Setters (`SSI:189-217`)
- `setPlayerSkinData(uuid, lastKnownName, property, timestamp)` → `PlayerSkinData.of(...)` (API Javadoc says "timestamp string in milliseconds" but every internal caller passes epoch **seconds**).
- `setURLSkinData(url, mineSkinId, property, variant)`; `setURLSkinIndex(url, variant)`.
- `setURLSkinByResponse(url, response)` (API default, `api/storage/SkinStorage.java:101-107`): if `response.getRequestedVariant() == null` → `setURLSkinIndex(url, response.getGeneratedVariant())`; then always `setURLSkinData(url, mineSkinId, property, generatedVariant)`.
- `setCustomSkinData(name, property)`: lower-case name; stores `CustomSkinData.of(name, null, property)` — **overwrites/clears an existing display name**.
- `setCustomSkinDisplayName(name, displayName)` (throws `StorageException`): lower-case; load existing or throw `IllegalArgumentException("Skin not found")`; store with new display name and old property.

### 7.6 `findSkinData(input, variantHint)` — lookup only, no creation of new data (`SSI:220-277`)
1. `input = SRHelpers.sanitizeSkinInput(input)` (namemc handling; see §12 Q11).
2. `SkinInput.parse(input)` → strip `player:`/`custom:` prefix, keep `typeHint`.
3. If `ValidationUtil.validSkinUrl(input)` (starts with `"skinsrestorer-axolotl://"` or parses as `http`/`https` URL):
   - variant = `variantHint` if non-null, else `adapter.getURLSkinIndex(input)`; no index → return empty.
   - return `adapter.getURLSkinData(input, variant).map(d -> InputDataResult.of(SkinIdentifier.ofURL(d.url, variant), d.property))`.
4. Else (name):
   1. `HardcodedSkins.getHardcodedSkin(input)` → if present return it (identifier `ofCustom(lowercase)`). **Checked before the type hint and before stored custom skins.**
   2. If `typeHint != PLAYER`: `adapter.getCustomSkinData(input)` → if present return `(ofCustom(skinName), property)`.
   3. If `typeHint != CUSTOM`: `uuid = cacheStorage.getUUID(input, false)` (may hit the network and cache the result, §9); if present and `adapter.getPlayerSkinData(uuid)` present → return `(ofPlayer(uuid), property)` — **no expiry check here**.
5. `StorageException | DataRequestException` → warning `"Failed to find skin data for %s"` (with the stripped input), return empty.
6. Return empty.

### 7.7 `findOrCreateSkinData(input, variantHint)` (`SSI:313-353`, throws `DataRequestException, MineSkinException`)
1. `input = sanitizeSkinInput(input)`; `found = findSkinData(input, variantHint)` → return if present.
2. Parse prefix again (`SkinInput.parse`) → `name`, `typeHint`.
3. If `name.startsWith("sr-recommendation-")`: `skinId = rest`; `skinInfo = recommendationsState.getRecommendation(skinId)`; null → empty; else `setCustomSkinData(name, skinInfo.getSkinProperty())` (persists the recommendation as a custom skin) and return `(ofCustom(name), property)`.
4. Else if `validSkinUrl(name)`: `response = mineSkinAPI.genSkin(name, variantHint)` (see 03); `setURLSkinByResponse(name, response)`; return `(ofURL(name, response.getGeneratedVariant()), response.getProperty())`.
5. Else if `typeHint != CUSTOM`: `getPlayerSkin(name, false, skipDbLookup=true).map(r -> (ofPlayer(r.uuid), r.property))`.
6. Else empty.

### 7.8 `getSkinDataByIdentifier(identifier)` (`SSI:356-393`)
- `PLAYER` → `adapter.getPlayerSkinData(uuid).map(property)` (no expiry, no network).
- `URL` → `adapter.getURLSkinData(identifier, identifier.skinVariant)` (variant must be non-null; a null variant would NPE in the adapter on `skinVariant.name()`).
- `CUSTOM` → if starts with `sr-recommendation-`: in-memory `recommendationsState.getRecommendation(id)` → property or empty (storage **not** consulted). Else stored custom skin, falling back to `HardcodedSkins.getHardcodedSkin(id)`.
- `LEGACY` → `adapter.getLegacySkinData(id)`.
- `StorageException` → warning `"Failed to get skin data for %s"`, empty.

### 7.9 `removeSkinData(identifier)` (`SSI:396-404`)
`PLAYER` → removePlayerSkinData; `URL` → removeURLSkinData(id, variant) (index untouched); `CUSTOM` → removeCustomSkinData; `LEGACY` → removeLegacySkinData.

### 7.10 `resolveSkinName(identifier)` → `ComponentString` display name (`SSI:279-310`)
- `PLAYER`: stored `lastKnownName`, else the UUID string; `StorageException` → warning `"Failed to get skin data for %s"`, UUID string. Converted with `ComponentHelper.convertPlainToJson`.
- `URL`, `LEGACY`: the identifier string.
- `CUSTOM`: if recommendation prefix and the recommendation exists → its `skinName`; else stored custom display name, else identifier (plain → JSON).

### 7.11 `purgeOldSkins(days)` (`SSI:424-434`)
`target = Instant.now().minus(days, DAYS).getEpochSecond()`; `adapter.purgeStoredOldSkins(target)`; true; on `StorageException` severe `"Failed to purge old skins"`, false. Only player skins are purged; entries with timestamp 0 are kept.

---

## 8. `PlayerStorageImpl` — the player → skin resolution chain

### 8.1 Simple accessors (`PSI:54-215`)
- `getSkinIdOfPlayer(uuid)`: `adapter.getPlayerData(uuid)` → `skinIdentifier` (nullable → empty). `StorageException` → severe `"Failed to get skin data of player %s"`, empty.
- `setSkinIdOfPlayer(uuid, id)` / `removeSkinIdOfPlayer(uuid)`: `getPlayerDataOrDefault` (existing or `PlayerData.of(uuid, null)`; on `StorageException` severe `"Failed to get player data of player %s"` and default) → set/clear identifier → `adapter.setPlayerData`. Removing keeps the row/file (identifier null).
- `isOfflineModeWarningDismissed(uuid)` / `setOfflineModeWarningDismissed(uuid, b)`: same pattern on the flag.
- `getSkinOfPlayer(uuid)` = `getSkinIdOfPlayer(uuid).flatMap(skinStorage::getSkinDataByIdentifier)`.

### 8.2 History (`PSI:77-138`) — `commands.maxHistoryLength` default `36` (= `SharedGUI.HEAD_COUNT_PER_PAGE` = 9*4), capped ≥0
- `getTopOfHistory(uuid, skip)`: if `skip >= max` → empty; else `getPlayerHistory(uuid, skip, 1)` first element. Error → severe `"Failed to get skin data of player %s"`.
- `getHistoryCount(uuid)` = `min(adapter count, max)`; error → severe `"Failed to get history count of player %s"`, 0.
- `getHistoryEntries(uuid, skip, limit)`: `skip >= max` → empty; `effectiveLimit = min(limit, max - skip)`; adapter call.
- `pushToHistory(uuid, data)`: if `max <= 0` → return; if top entry's identifier equals the new one → return (no duplicate at top); else `addPlayerHistory` then `trimPlayerHistory(uuid, max)`.
- `removeFromHistory(uuid, data)` = `removePlayerHistory(uuid, data.timestamp)`.
- Callers create entries with `HistoryData.of(SRHelpers.getEpochSecond(), identifier)` (`commands/SkinCommand.java:585`).

### 8.3 Favourites (`PSI:140-198`) — `commands.maxFavouriteLength` default `180` (36*5), capped ≥0
- `getFavouriteData(uuid, id)`: first of `getPlayerFavourites(uuid, 0, max)` whose identifier equals `id`. Error → severe `"Failed to get favourite data of player %s"`.
- `getFavouriteCount` = min(count, max), error → severe `"Failed to get favourite count of player %s"`.
- `getFavouriteEntries(uuid, skip, limit)`: like history.
- `addFavourite(uuid, data)`: `max <= 0` → return; already favourite → return; add then `trimPlayerFavourites(uuid, max)` (oldest dropped).
- `removeFavourite(uuid, id)` → adapter.

### 8.4 `getSkinForPlayer` / `getSkinIdForPlayer` (`PSI:222-298`) — the join-time chain
Public: `getSkinIdForPlayer(uuid, name, online)` = result(requireProperty=false).identifier; `getSkinForPlayer(uuid, name, online)` = result(requireProperty=true).property. API overloads without `isOnlineMode` pass `false` (`api/storage/PlayerStorage.java:84-98`).

`getSkinForPlayerResult(uuid, playerName, isOnlineMode, requireProperty)`:
1. **Explicitly set skin**: `setSkin = getSkinIdOfPlayer(uuid)`. If present:
   - `requireProperty` → return `getSkinDataByIdentifier(setSkin)` mapped to the pair; **if the stored data is missing this returns empty — there is no fall-through to defaults/premium.**
   - else → return the identifier (property null) without checking existence.
2. **Floodgate (Bedrock) player**: `FloodgateUtil.isFloodgateBedrockPlayer(uuid)` (`FloodgateApi.getInstance().isFloodgateId(uuid)`, any `Throwable` → false; `floodgate/FloodgateUtil.java:28-35`) → debug `"Player %s is a Floodgate player, not searching for java skin."` → empty.
3. **Online-mode player** (`isOnlineMode` true = platform already has signed textures) and `login.alwaysApplyPremium` false → empty (keep the platform's own skin).
4. `defaultSkinsEnabled = storage.defaultSkins.enabled`. If enabled **and** `storage.defaultSkins.applyForPremium` → return `getDefaultSkin()` (premium lookup skipped entirely).
5. **Own premium skin by name**: `skinStorage.getPlayerSkin(playerName, allowExpired=false)` (§7.4; may throw `DataRequestException` which propagates to caller). If present → `(SkinIdentifier.ofPlayer(result.uuid), property)`.
6. If `defaultSkinsEnabled` → `getDefaultSkin()`.
7. Else empty (caller applies nothing / keeps platform skin).

`getDefaultSkin()` (`PSI:270-298`):
1. `skins = storage.defaultSkins.list`; empty → empty.
2. `selected = size == 1 ? first : SRHelpers.getRandomEntry(skins)` (`ThreadLocalRandom`, uniform).
3. If `selected` equals `"<random>"` (ignore case): `recommendationsState.getRandomRecommendation()` → `selected = "sr-recommendation-" + skinId`; if none → warning `"No recommendations available for default skin, please ensure SkinsRestorer can reach the internet."`, empty.
4. `skinStorage.findOrCreateSkinData(selected)` (no variant hint) → pair; `DataRequestException | MineSkinException` → warning `"Failed to get default skin data for %s"`, empty.
- A new random default is chosen on **every** call (nothing is persisted to the player's record), so a player without a set skin can get a different default on each join. Recommendation picks get persisted as custom skins via §7.7 step 3.

### 8.5 Legacy player migration at login (`SA:118-130`)
Called from `LoginProfileListenerAdapter.handleAsync` before `getSkinForPlayer` (`listeners/LoginProfileListenerAdapter.java:66-74`), errors → severe `"There was a bug while migrating a legacy player to the new format, contact us on Discord and provide this error message:"`.
1. `legacy = getLegacyPlayerData(playerName)` (file: lower-cased default locale; MySQL: raw name, table collation decides; Postgres: always empty). Absent → return.
2. `custom = getCustomSkinData(legacy.skinName)`. If present → `setPlayerData(uuid, PlayerData.of(uuid, ofCustom(custom.skinName)))`; else `setPlayerData(uuid, PlayerData.of(uuid, SkinIdentifier.of(legacy.skinName, null, LEGACY)))`. (Overwrites `offlineModeWarningDismissed` to false and any existing identifier; history/favourites preserved in the file backend.)
3. `removeLegacyPlayerData(playerName)`.

---

## 9. `CacheStorageImpl` — name → UUID cache (`CSI:41-98`)
- `getSkin(name, allowExpired)` (deprecated API) → `SkinStorage.getPlayerSkin(name, allowExpired)`.
- `getUUID(playerName, allowExpired)`:
  1. invalid username → empty.
  2. `stored = getCachedData(name, allowExpired)` → if present return its (possibly empty) UUID.
  3. `uuid = mojangAPI.getUUID(name)` (network; see 03); `adapter.setCachedUUID(name, MojangCacheData.of(uuid or null, now))`; return uuid.
  4. `DataRequestException` → debug `"Failed to get UUID from Mojang for %s"`, rethrow wrapped as `DataRequestExceptionShared`.
  5. `StorageException` → warning `"Failed to get UUID from cache for %s"`, empty.
- `getCachedData(name, allowExpired)`: adapter value if present and (`allowExpired` or `isValidUUIDTimestamp`).
- `isValidUUIDTimestamp(ts)` (`CSI:94-97`): `expiresAfter = storage.uuidExpiresAfter` (default **60**); valid iff `expiresAfter <= 0 || now - ts <= expiresAfter`. **Bug**: config comment says minutes but the comparison is in **seconds** → default cache lifetime is 60 seconds; and `0` means *never expires* (comment claims "requests the UUID from Mojang every time").
- Cache keys are the name exactly as typed (case-sensitive in file backend; in MySQL the default utf8 collation is case-insensitive; Postgres case-sensitive).

---

## 10. `HardcodedSkins` (`storage/HardcodedSkins.java`, `resources/hardcoded_skins.json`)
- Static init: read classpath `hardcoded_skins.json` as `JsonObject`; for each key → lower-case (`Locale.ROOT`) → `SkinProperty.of(obj.value, obj.signature)` into a `HashMap` (lines 35-54). Missing resource → NPE; IO → `RuntimeException`.
- Keys shipped (in file order): `steve, alex, ari, efe, kai, makena, noor, sunny, zuri, skinsrestorer, technoblade`. Shape: `{"steve":{"value":"<base64>","signature":"<base64>"}, ...}`. The porter must copy this JSON verbatim (signed by Mojang).
- `STEVE`, `ALEX` constants = `getHardcodedSkin("steve"/"alex").orElseThrow()`.
- `getHardcodedSkin(input)` → lower-case lookup → `InputDataResult.of(SkinIdentifier.ofCustom(lower), property)`.
- Hardcoded skins are never written to storage and never appear in GUI listings (which list only stored custom skins).

---

## 11. `GUIStorage` (`storage/GUIStorage.java:54-207`)
Builds a GUI page via `GUIUtils.getGUIPage(player, locale, settings, playerStorage, permissionManager, page, pageType, sources...)` with five `GUIDataSource`s in this order (the paging algorithm itself is in GUIUtils, owned by the other agent):
1. Custom skins — enabled `gui.custom.enabled`, page MAIN, index `gui.custom.index`, total `adapter.getTotalCustomSkins()`, entries `adapter.getCustomGUISkins(offset, limit)`.
2. Player skins — `gui.players.enabled`, MAIN, `gui.players.index`, `getTotalPlayerSkins`/`getPlayerGUISkins`.
3. Recommendations — `gui.recommendations.enabled`, MAIN, `gui.recommendations.index`, total `recommendationsState.getRecommendationsCount()`, entries `getRecommendationsOffset(offset, limit)` → `(ofCustom("sr-recommendation-" + skinId), convertPlainToJson(skinName), getSkinTextureHash(value), [])`.
4. History — enabled iff player has permission `PermissionRegistry.SKIN_UNDO`; page HISTORY; index 0; total `playerStorage.getHistoryCount`; entries from `getHistoryEntries` resolved through `getSkinDataByIdentifier` (missing data silently dropped), name `resolveSkinName`, lore = locale `Message.SKINSMENU_HISTORY_LORE` with placeholder `time` = `SRHelpers.formatEpochSeconds(settings, timestamp, player locale)`.
5. Favourites — permission `SKIN_FAVOURITE`; page FAVOURITES; index 0; same resolution, no lore.
GUI config defaults relevant to storage queries: `gui.custom.onlyShowList` false, `gui.custom.list` `["xknat","pistonmaster"]`, `gui.players.onlyShowList` false, `gui.players.list` `["7dcfc130-344a-4719-9fbe-3176bc2075c6","b1ae0778-4817-436c-96a3-a72c67cda060"]` (`config/GUIConfig.java:43-53`).

---

## 12. Quirks and edge cases

1. **UUID cache TTL is in seconds** (§9): `storage.uuidExpiresAfter` = 60 means 60 s; `0` = never expire. Skin TTL (`skinExpiresAfter`) is correctly minutes. A faithful port should reproduce (or knowingly fix and document) this.
2. **Name cache is case-sensitive in the file backend** (`cache/<Name>.mojangcache`), MySQL default collation is case-insensitive; Postgres case-sensitive. Lookups use the name as typed/as given by the login event.
3. **Hardcoded skins shadow stored custom skins and the `player:` prefix** in `findSkinData` (§7.6 step 4.1): `/skin player:steve` yields the hardcoded Steve, and a custom skin named `alex` can never be found through `findSkinData` (but `getSkinDataByIdentifier(ofCustom("alex"))` returns the stored custom one first).
4. **Set skin with missing data → no skin at all** (§8.4 step 1); there is no fallback to premium/default skins.
5. **UUID inputs always hit the network** in `getPlayerSkin` (cache only applies to names), even when a fresh DB entry exists — the DB entry then wins over the downloaded one.
6. **`findSkinData` returns expired player skins** (no expiry check), and its `cacheStorage.getUUID` call may itself do a network lookup; a `DataRequestException` there is only logged as warning `"Failed to find skin data for %s"` and `findOrCreateSkinData` then retries via `getPlayerSkin`.
7. **Timestamp regression check** (§7.3 step 4) compares Mojang textures timestamps (ms); if the API returns a property with an older-or-equal textures timestamp, nothing is written and the DB `timestamp` stays expired → every subsequent lookup re-fetches.
8. **History/favourites keyed by second-resolution timestamp**: SQL PK `(uuid, timestamp)` makes two entries within the same second overwrite each other; file backend keeps both; `removePlayerHistory` removes all entries with that timestamp.
9. **Default skin chosen randomly on every resolution**; `"<random>"` resolves to a random recommendation each time (and permanently stores that recommendation as a custom skin `sr-recommendation-<id>`). `preloadDefaultSkins` removals are in-memory only (`setProperty`, not saved).
10. **Custom-skin names are only lower-cased**, not validated, in storage → the file backend would accept `../x` path segments; callers (commands) are responsible for validation. MySQL `name` is VARCHAR(36): longer names make the insert fail silently (logged).
11. **`SRHelpers.sanitizeSkinInput` namemc bug** (`utils/SRHelpers.java:203-232`): for `namemc.com/profile/<user>.<n>` URLs it returns `usernamePart` only if `ValidationUtil.validSkinUrl(usernamePart)` — a username is never a URL, so the input is effectively returned unchanged (then treated as a URL skin).
12. **Legacy migration**: `migratePlayers` aborts entirely (`return`) at the first UUID-named file, so directory iteration order determines how many legacy files get migrated; `.player` content is not trimmed (a trailing newline becomes part of the skin name, which then won't match any custom skin and becomes a LEGACY identifier that probably won't resolve). Legacy files are written with case preserved but read with default-locale lower-casing.
13. **Turkish-locale lower-casing** is deliberately used for legacy names (`toLowerCase()` without locale), so `I` → `ı` on Turkish JVMs.
14. **File writes are not atomic** (`Files.writeString` truncate+write; no temp+rename) and there is no locking: concurrent `addPlayerHistory` + `setPlayerData` on the same player file can lose updates (read-modify-write races). `loadPlayerFile` treats a corrupt file as absent, so the next write silently wipes history/favourites.
15. **SQL `update()` never throws**: all write failures are logged (`"MySQL error: %s"` / `"PostgreSQL error: %s"`) and ignored; MySQL error 1060 is silently ignored.
16. **SQL GUI filters concatenate config values** into the query (`IN ('a', 'b')`) without escaping; a `'` in `gui.custom.list` breaks the query. `tableExists` uses `LIKE` so `_` in the prefix is a wildcard.
17. **Purge boundary differs**: file `timestamp < target`, SQL `timestamp <= target`; both skip `timestamp == 0`.
18. **Cooldown files with `_` in the group name** are ignored by `getAllCooldownProfiles`/`getCooldowns` (split must yield exactly 2 parts); a non-UUID first part throws an uncaught `IllegalArgumentException` in `getAllCooldownProfiles`. The file backend returns duplicate UUIDs (one per file), SQL uses `DISTINCT`.
19. **`setCustomSkinData` clears the display name** (always stores `displayName = null`).
20. **`removeSkinData(URL)` leaves the URL index** in place, so `findSkinData(url)` will then find the index but no data → empty → `findOrCreate` regenerates via MineSkin.
21. **URL index is written only when no variant was requested** (`requestedVariant == null`), i.e. the first variant-less generation fixes the "default" variant of that URL.
22. **Postgres uses MySQL defaults** (port 3306, `sslMode=trust&serverTimezone=UTC` options appended to the JDBC URL) unless the admin changes them; Postgres has no legacy migration and no legacy lookups.
23. `getTotalPlayerSkins` SQL error log text says "custom skins" (copy-paste).
24. `getURLSkinData`/`removeURLSkinData` with a null variant NPE (`skinVariant.name()` / file name), so `SkinIdentifier` of type URL must always carry a variant.
25. MySQL `query()` returns a `ResultSet` after its statement/connection have been closed by try-with-resources; works only because of driver buffering. A port should simply read rows eagerly.
26. `PlayerSkinFile`/`player_skins.last_known_name` is `response.getProfileName()` from the textures payload, i.e. the name at fetch time, used as the GUI display name.

---

## 13. Called from / calls into

**Called from (other agent's areas):**
- `listeners/LoginProfileListenerAdapter.java:66-74` — `adapterReference.get().migrateLegacyPlayer(name, uuid)` then `playerStorage.getSkinForPlayer(uuid, name, event.hasOnlineProperties())` (join flow).
- `floodgate/FloodgateListener.java:43` — `playerStorage.getSkinForPlayer`.
- `api/SharedSkinApplier.java:50,56` — `getSkinForPlayer`, `getSkinDataByIdentifier` (see 01).
- `plugin/SRPlugin.java:231-273` — `loadStorage()` (adapter creation, `preloadDefaultSkins`).
- `commands/SkinCommand.java` — `removeSkinIdOfPlayer` (171), `getSkinForPlayer` (176, 294), `getSkinIdForPlayer` (270), `getSkinIdOfPlayer` (271, 394, 478), `updatePlayerSkinData` (277), `getSkinDataByIdentifier` (286, 447, 484, 530), `getTopOfHistory` (388, 397), `removeFromHistory` (404), `resolveSkinName` (416, 451, 490, 499, 534), `getHistoryEntries` (439), `getFavouriteData` (485), `removeFavourite` (487), `addFavourite` (496), `getFavouriteEntries` (522), `setOfflineModeWarningDismissed` (552), `findOrCreateSkinData` (570), `setSkinIdOfPlayer` (578), `pushToHistory` (585).
- `commands/SRCommand.java` — `cacheStorage.getUUID` (183, 312), `removeSkinIdOfPlayer` (190), `findSkinData` (203), `removeSkinData` (212), `getSkinIdOfPlayer` (250), direct adapter reads `getURLSkinIndex`/`getURLSkinData`/`getCustomSkinData`/`getPlayerSkinData` (278-318), `findOrCreateSkinData` (366), `setCustomSkinData` (372), `setCustomSkinDisplayName` (385), `purgeOldSkins` (399).
- `commands/SkullCommand.java:223` — `findOrCreateSkinData`.
- `commands/library/SRCommandManager.java:89-326` — cooldown persistence via `getAllCooldownProfiles`/`getCooldowns`/`setCooldown`/`removeCooldown` (expired cooldowns deleted at startup or scheduled for deletion on a `"SkinsRestorer-Cooldown-Cleanup"` executor); `isOfflineModeWarningDismissed` (195).
- `subjects/.../OfflineModeWarningService.java:67` — `isOfflineModeWarningDismissed`.
- `gui/GUIUtils.java:85`, `listeners/GUIActionListener.java:49-57`, `commands/GUICommand.java:52` — `getFavouriteData`, `getGUIPage`, `addFavourite`/`removeFavourite`.
- Public API (`api/storage/*`) is implemented by these classes and exposed through `SkinsRestorer` API (01).
- `config/ConfigMigratorService.java:106-126` writes `legacy_skin_table.txt` / `legacy_player_table.txt` consumed by MySQL migration (04).

**Calls into (sibling specs):**
- `connections/MojangAPIImpl` — `getSkin(nameOrUuid)`, `getUUID(name)`, `getProfile(uuid)`, `getProfileFresh(uuid)` (03).
- `connections/MineSkinAPIImpl.genSkin(url, variantHint)` → `MineSkinResponse{mineSkinId, property, requestedVariant, generatedVariant}` (03).
- `connections/RecommendationsState` — `getRecommendation(id)`, `getRandomRecommendation()`, `getRecommendationsCount()`, `getRecommendationsOffset(offset, limit)` (03).
- `api/PropertyUtils.getSkinProfileData` / `getSkinTextureHash` (01).
- `utils/SRHelpers`, `utils/UUIDUtils`, `utils/ValidationUtil`, `subjects/messages/ComponentHelper` (05).
- Config keys: `storage.*` (`StorageConfig`), `database.*` (`DatabaseConfig`), `commands.maxHistoryLength` / `commands.maxFavouriteLength` (`CommandConfig.java:94,100`), `login.alwaysApplyPremium` (`LoginConfig.java:33`), `gui.*` (`GUIConfig`) (04).
- `floodgate/FloodgateUtil.isFloodgateBedrockPlayer` (05).
