# 01 — Public API, property model and API implementation (SkinsRestorer `api/` + `shared/api/**`)

Source: `.reference/skinsrestorer` @ `162ed40` (15.12.7-SNAPSHOT). Paths below are relative to
`api/src/main/java/net/skinsrestorer/api/` (prefix `api/`) or
`shared/src/main/java/net/skinsrestorer/shared/` (prefix `shared/`), unless written in full.
Line numbers are those of the Java files (licence header occupies lines 1–17 everywhere).

Related specs: storage semantics (`PlayerStorageImpl`, `SkinStorageImpl`, `CacheStorageImpl`) are in
**02-storage.md**; MojangAPI/MineSkinAPI network behaviour in **03-connections.md**; config keys in
**04-config.md**; startup/`SRPlugin`/exceptions/`BuildData` in **05-core-misc.md**. This file
specifies the *contracts* (types, signatures, value semantics) and the API wiring.

---

## 1. Module overview

The `api` module is a separate artifact that third-party plugins compile against. It contains:

| Package | Types |
|---|---|
| `net.skinsrestorer.api` | `SkinsRestorer` (root interface), `SkinsRestorerProvider` (static holder), `VersionProvider`, `PropertyUtils`, `Base64Utils` |
| `api.property` | `SkinProperty`, `SkinIdentifier`, `SkinType`, `SkinVariant`, `SkinApplier<P>`, `InputDataResult`, `MojangSkinDataResult` |
| `api.storage` | `PlayerStorage`, `SkinStorage`, `CacheStorage` |
| `api.connections` | `MojangAPI`, `MineSkinAPI`, `connections.model.MineSkinResponse` |
| `api.event` | `EventBus`, `SkinsRestorerEvent`, `SkinApplyEvent` |
| `api.exception` | `DataRequestException`, `MineSkinException` |
| `api.model` | `MojangProfileResponse`, `MojangProfileTextures`, `MojangProfileTexture`, `MojangProfileTextureMeta` (Gson DTOs for the decoded textures JSON) |
| `api.semver` | `SemanticVersion` (`@ApiStatus.Internal`) |

The `shared/api` package implements it: `SharedSkinsRestorer`, `SharedSkinApplier<P>`,
`SkinApplierAccess<P>` (the platform hook), `event.EventBusImpl`, `event.EventSubscription`,
`event.SkinApplyEventImpl`.

All value types use Lombok. Lombok semantics a porter must reproduce:
- `@Data` ⇒ getters, `equals`/`hashCode` over **all non-static fields**, `toString`.
- `@NonNull` on a field of a `@RequiredArgsConstructor` ⇒ constructor throws
  `NullPointerException("<field> is marked non-null but is null")` when passed `null`.
- `@RequiredArgsConstructor(staticName = "of")` ⇒ a public static factory `of(...)` with the
  final fields in declaration order; the constructor itself is private.

---

## 2. Property model

### 2.1 `SkinProperty` (`api/property/SkinProperty.java:30-46`)

```java
@Data @RequiredArgsConstructor(staticName = "of")
public class SkinProperty {
    public static final String TEXTURES_NAME = "textures";   // :33
    @NonNull private final String value;                     // :35  base64 of the textures JSON
    @NonNull private final String signature;                 // :37  base64 Yggdrasil signature
}
```

Rules:
1. Construction only via `SkinProperty.of(value, signature)`; both non-null (NPE otherwise, §1),
   **empty strings are allowed** (this is how `EMPTY_SKIN` is built, §2.3).
2. Equality: `value.equals && signature.equals` (`@Data`).
3. `tryParse(name, value, signature)` (`:39-46`, `@ApiStatus.Internal`) — used by every platform to
   read a profile property off a game profile. Exact check order:
   1. if `!"textures".equals(name)` → `Optional.empty()` (case-sensitive name match);
   2. if `value == null || signature == null` → empty;
   3. if `value.isEmpty() || signature.isEmpty()` → empty;
   4. else `Optional.of(new SkinProperty(value, signature))`.
   (The condition is one `||` chain at `:41`; the order only matters for short-circuiting.)
   Consequence: an **unsigned** textures property (signature null/empty) is treated as "no skin".

Profile-property representation on the wire / in game profiles is always
`name = "textures"`, `value = <SkinProperty.value>`, `signature = <SkinProperty.signature>`.
Platforms replace the textures property by **removing every property named `textures`** and
adding exactly one new one (`velocity/.../SkinApplierVelocity.java:67-73`,
`mod/common/.../SkinApplierMod.java:57-70`).

### 2.2 The textures JSON inside `value` (`api/model/*.java`)

`value` is standard base64 (RFC 4648 alphabet, `java.util.Base64.getDecoder()`) of a UTF-8 JSON
document. Gson DTOs (field names are the JSON keys, case-sensitive):

| DTO | Field (JSON key) | Java type | Source |
|---|---|---|---|
| `MojangProfileResponse` | `timestamp` | `long` (ms since epoch; missing ⇒ `0`) | `api/model/MojangProfileResponse.java:24` |
| | `profileId` | `String` (undashed UUID) | `:25` |
| | `profileName` | `String` | `:26` |
| | `signatureRequired` | `boolean` (missing ⇒ `false`) | `:27` |
| | `textures` | `MojangProfileTextures` | `:28` |
| `MojangProfileTextures` | `SKIN` | `MojangProfileTexture` (nullable) | `api/model/MojangProfileTextures.java:24` |
| | `CAPE` | `MojangProfileTexture` (nullable) | `:25` |
| `MojangProfileTexture` | `url` | `String` | `api/model/MojangProfileTexture.java:27` |
| | `metadata` | `MojangProfileTextureMeta` (nullable) | `:28` |
| `MojangProfileTextureMeta` | `model` | `String` (`"slim"` for slim; absent for classic) | `api/model/MojangProfileTextureMeta.java:24` |

Unknown JSON keys are ignored (Gson default). There is no `ELYTRA`/other texture key.

Concrete example (decoded `value` of the hardcoded `alex` skin, `shared/src/main/resources/hardcoded_skins.json`):

```json
{
  "timestamp" : 1671971087927,
  "profileId" : "de140af3cf234fc492be173f660735bb",
  "profileName" : "SRTeam",
  "signatureRequired" : true,
  "textures" : {
    "SKIN" : {
      "url" : "http://textures.minecraft.net/texture/fb9ab3483f8106ecc9e76bd47c71312b0f16a58784d606864f3b3e9cb1fd7b6c",
      "metadata" : { "model" : "slim" }
    }
  }
}
```

Classic example (hardcoded `steve`): same shape without `signatureRequired` and without `metadata`;
`profileName` `"The_Hoster_Man"`, timestamp `1587745645064`. **Note: the stored base64 `value` of
`steve` has no `=` padding** (its length mod 4 is 2) — Java's basic decoder accepts missing padding
(see Quirks §9.1).

### 2.3 `PropertyUtils` (`api/PropertyUtils.java`)

Constants:
- `EMPTY_SKIN = SkinProperty.of("", "")` (`:34`) — "clear/empty a skin". Applying it removes the
  custom skin (platforms put an empty textures property / the client shows the default skin).
- `GSON = new Gson()` (`:35`) — default Gson instance.

Functions (all throw on malformed input; none catch):

| Method | Algorithm | Line |
|---|---|---|
| `getSkinProfileData(String base64)` | `GSON.fromJson(Base64Utils.decode(base64), MojangProfileResponse.class)` | `:98-100` |
| `getSkinProfileData(SkinProperty p)` | `getSkinProfileData(p.getValue())` | `:102-104` |
| `getSkinTextureUrl(String base64)` | `getSkinProfileData(base64).getTextures().getSKIN().getUrl()` — full URL as stored (Mojang uses `http://textures.minecraft.net/texture/<hash>`) | `:45-47` |
| `getSkinTextureUrl(SkinProperty)` | on `.getValue()` | `:49-51` |
| `getSkinTextureHash(String base64)` | `...getSKIN().getTextureHash()` (§2.4) | `:72-74` |
| `getSkinTextureHash(SkinProperty)` | on `.getValue()` | `:76-78` |
| `getSkinTextureUrlStripped(SkinProperty)` | deprecated alias of `getSkinTextureHash` | `:83-86` |
| `getSkinVariant(String base64)` | `meta = ...getSKIN().getMetadata()`; if `meta == null` → `CLASSIC`; else `"slim".equalsIgnoreCase(meta.getModel()) ? SLIM : CLASSIC` | `:106-113` |
| `getSkinVariant(SkinProperty)` | on `.getValue()` | `:56-58` |

Failure modes (must be preserved or consciously mapped to errors): `IllegalArgumentException` for
invalid base64; `JsonSyntaxException` for invalid JSON; `NullPointerException` if `textures` or
`SKIN` is absent (e.g. a cape-only or empty profile, or `EMPTY_SKIN` whose value decodes to `""`
→ Gson returns `null` → NPE on `.getTextures()`). `getSkinVariant` with `model` = `null` →
`"slim".equalsIgnoreCase(null)` is `false` → `CLASSIC`.

### 2.4 `MojangProfileTexture.getTextureHash()` (`api/model/MojangProfileTexture.java:26,30-32`)

```
URL_STRIP_PATTERN = Pattern.compile("^https?://textures\\.minecraft\\.net/texture/")
getTextureHash() = URL_STRIP_PATTERN.matcher(url).replaceAll("")
```
Only that exact prefix (http or https, exact host) is removed; any other URL is returned unchanged.
`getStrippedUrl()` is a deprecated alias (`:37-40`).

### 2.5 `Base64Utils` (`api/Base64Utils.java`)

| Method | Behaviour | Line |
|---|---|---|
| `encode(String)` | `Base64.getEncoder()` (standard alphabet, **with** padding) of UTF-8 bytes | `:31-33` |
| `decode(String)` | `Base64.getDecoder()` (standard, strict alphabet, padding optional, no whitespace/line breaks allowed) → UTF-8 string | `:35-37` |
| `encodePNGAsUrl(File/Path)` | read all bytes → `encodePNGAsUrl(byte[])` | `:39-45` |
| `encodePNGAsUrl(BufferedImage)` | `ImageIO.write(image, "png", baos)` → bytes | `:47-52` |
| `encodePNGAsUrl(byte[])` | `"data:image/png;base64," + Base64.getEncoder().encodeToString(bytes)` | `:54-57` |

The `data:` URL form is accepted by MineSkin as a skin "url" (see 03). No validation that the bytes
are a PNG.

### 2.6 `SkinVariant` (`api/property/SkinVariant.java:20-23`)

`enum SkinVariant { CLASSIC, SLIM }` — declaration order matters for any ordinal use; persisted by
`name()` (`"CLASSIC"`, `"SLIM"`) in storage (02). Javadoc on `MineSkinAPI` speaks of
"null, steve or slim": `null` means "let MineSkin decide".

### 2.7 `SkinType` (`api/property/SkinType.java:20-38`)

`enum SkinType { PLAYER, URL, CUSTOM, LEGACY }` (in this order):
- `PLAYER` — "Skin linked to a player by uuid" (refreshable from Mojang).
- `URL` — "Skin linked to an url, can not update" (MineSkin-generated).
- `CUSTOM` — "Skin linked to a custom value and signature" (admin-created, hardcoded, or
  `sr-recommendation-*`).
- `LEGACY` — "Skin linked to an old value and signature from pre-v15 versions / DO NOT USE THIS
  TYPE, IT IS ONLY FOR COMPATIBILITY".

### 2.8 `SkinIdentifier` (`api/property/SkinIdentifier.java:36-116`)

```java
@Data @RequiredArgsConstructor(access = PRIVATE)
class SkinIdentifier {
  @NonNull  String identifier;          // :40
  @Nullable SkinVariant skinVariant;    // :44  "Only used for URL, otherwise null."
  @NonNull  SkinType skinType;          // :46
}
```

Factories (exact transformations):

| Factory | identifier | skinVariant | skinType | Line |
|---|---|---|---|---|
| `ofPlayer(UUID uuid)` | `uuid.toString()` (lower-case, dashed, 36 chars) | `null` | `PLAYER` | `:58-60` |
| `ofURL(String url, SkinVariant v)` | `url` unchanged | `v` (may be null) | `URL` | `:72-74` |
| `ofCustom(String name)` | `name.toLowerCase(Locale.ROOT)` | `null` | `CUSTOM` | `:84-86` |
| `of(String id, SkinVariant v, SkinType t)` (`@ApiStatus.Internal`, used by storage) | `id` unchanged (**no** lower-casing) | `v` | `t` | `:97-100` |

`getPlayerUniqueId()` (`:109-115`): if `skinType != PLAYER` → `IllegalStateException("This skin
identifier is not for a player skin.")`; else `UUID.fromString(identifier)` (may throw
`IllegalArgumentException` for a malformed stored string).

Equality (`@Data`): all three fields — so `URL` identifiers with different variants are different,
and an identifier deserialised with a non-null variant for a non-URL type would not equal the
factory-made one. History de-duplication and favourite lookup (02 §8.2/8.3) rely on this equality.

Persisted JSON form (file backend; see 02 §3.4 for the authoritative format) — e.g.
`{"identifier":"https://example.com/skin.png","skinVariant":"SLIM","type":"URL"}`.

### 2.9 Result holders

| Type | Fields (getter names) | Factory | Source |
|---|---|---|---|
| `InputDataResult` | `identifier: SkinIdentifier`, `property: SkinProperty` | `of(identifier, property)` | `api/property/InputDataResult.java:23-28` |
| `MojangSkinDataResult` | `uniqueId: UUID`, `skinProperty: SkinProperty` | `of(uniqueId, skinProperty)` | `api/property/MojangSkinDataResult.java:25-30` |
| `MineSkinResponse` | `property: SkinProperty`, `mineSkinId: String`, `requestedVariant: SkinVariant` (nullable — what the caller asked for), `generatedVariant: SkinVariant` (what MineSkin produced) | `of(property, mineSkinId, requestedVariant, generatedVariant)` | `api/connections/model/MineSkinResponse.java:25-32` |

These use `@Getter` only (no `equals`), no null checks.

---

## 3. Exceptions (`api/exception/*`)

| Class | Extends | Constructors | Source |
|---|---|---|---|
| `DataRequestException` | `Exception` (checked) | `protected (String message)`, `protected (Throwable cause)` | `api/exception/DataRequestException.java:20-28` |
| `MineSkinException` | `Exception` (checked) | `protected (String message)`, `protected (Throwable cause)` | `api/exception/MineSkinException.java:20-28` |

Constructors are `protected`: only the plugin's own subclasses are ever thrown —
`shared/exception/DataRequestExceptionShared` (public ctors `(String)`, `(Throwable)`;
`DataRequestExceptionShared.java:22-30`) and `shared/exception/MineSkinExceptionShared`
(`MineSkinExceptionShared.java:30-59`) which carries a locale `Message` key plus `TagResolver[]`
args, uses `message.toString()` (the enum constant name) as the Java exception message, and
implements `TranslatableException.getMessageOptional(foreign, locale)` → `locale.getMessageOptional(foreign, message, args)`.
The copy constructor `MineSkinExceptionShared(MineSkinException cause)` blindly casts `cause` to
`MineSkinExceptionShared` (`:45-47`) — `ClassCastException` for any foreign subclass. Which `Message`
keys are thrown where is listed in 03 (MineSkin error mapping); the texts belong to the locale spec.

Semantics: `DataRequestException` = "could not get the data (network error, rate limit, provider
failure)"; "not found" is **not** an exception — it is `Optional.empty()` throughout the API.

---

## 4. Root API object and provider

### 4.1 `SkinsRestorer` interface (`api/SkinsRestorer.java:36-107`)

| Method | Returns | Impl (`shared/api/SharedSkinsRestorer.java`) |
|---|---|---|
| `getSkinStorage()` | `SkinStorage` | Lombok getter, injected `SkinStorageImpl` (`:37-38`) |
| `getPlayerStorage()` | `PlayerStorage` | injected `PlayerStorageImpl` (`:39-40`) |
| `getCacheStorage()` | `CacheStorage` | injected `CacheStorageImpl` (`:41-42`) |
| `getMojangAPI()` | `MojangAPI` | injected `MojangAPIImpl` (`:43-44`) |
| `getMineSkinAPI()` | `MineSkinAPI` | injected `MineSkinAPIImpl` (`:45-46`) |
| `<P> getSkinApplier(Class<P> playerClass)` | `SkinApplier<P>` | if `!skinApplier.accepts(playerClass)` → `IllegalArgumentException("Unsupported player class: " + playerClass.getName())`; else the single registered `SharedSkinApplier` cast (`:50-58`) |
| `getEventBus()` | `EventBus` | the `EventBusImpl` singleton (`:60-63`) |
| `getVersion()` (`@Internal`) | `String` | `BuildData.VERSION` (`:65-68`) |
| `getCommit()` (`@Internal`) | `String` | `BuildData.COMMIT` (40-char git sha) (`:70-73`) |
| `getCommitShort()` (`@Internal`) | `String` | `BuildData.COMMIT_SHORT` (`:75-78`) |

`accepts(c)` = `this.playerClass.isAssignableFrom(c)` (`shared/api/SharedSkinApplier.java:43-45`):
a subclass of the platform player class is accepted.

### 4.2 `SkinsRestorerProvider` (`api/SkinsRestorerProvider.java:25-54`)

Static holder.
- `setApi(api)` (`:31-38`, internal): `null` → `IllegalArgumentException("This is a internal method! You may not set it to null!")`; otherwise overwrites (no "already set" check).
- `get()` (`:45-53`): if not set → `IllegalStateException` with message, verbatim:
  `"SkinsRestorer API is not enabled! This can have multiple reasons, for example 'server.proxyMode.api' was enabled in the server-side config.yml, but the database was not configured in the server-side config.yml. For more information read this page: https://skinsrestorer.net/docs/troubleshooting/proxy-mode"`
- Set by `SRPlugin.registerAPI()` (`shared/plugin/SRPlugin.java:290-294`), which also registers the
  instance in the injector as `SkinsRestorer`. Called from `SRProxyPlugin.java:35` (always on
  proxies) and `SRServerPlugin.java:108,125` (server: normal mode always; proxy mode only when
  `server.proxyMode.api` is on and storage is a database — see 05).

### 4.3 `VersionProvider` (`api/VersionProvider.java:31-107`)

Static fields evaluated at **class initialisation** from `SkinsRestorerProvider.get()` (`:32-36`):
`VERSION`, `COMMIT`, `COMMIT_SHORT`, `VERSION_INFO = "SkinsRestorer %s (%s)".formatted(VERSION, COMMIT_SHORT)`,
`SEMANTIC_VERSION = SemanticVersion.fromString(VERSION)`.

| Method | Behaviour | Line |
|---|---|---|
| `isCompatibleWith(String version)` | `parts = SemanticVersion.fromString(version).getVersion()`; `parts.length < 1` → `IllegalArgumentException("Version must have at least one part")` (unreachable: always ≥3); returns `parts[0] == SEMANTIC_VERSION[0]` (major equality only) | `:50-59` |
| `getVersionInfo()` | `VERSION_INFO`, e.g. `"SkinsRestorer 15.12.7-SNAPSHOT (162ed40)"` | `:70-72` |
| `getSemanticVersion()` | the `int[]` (e.g. `[15,12,7]`; returns the internal array, mutable) | `:82-84` |
| `getVersion()` / `getCommit()` | raw strings | `:92-103` |

### 4.4 `SemanticVersion` (`api/semver/SemanticVersion.java`)

- Storage: `int[] version`, always length `max(3, n)`, zero-filled at the end (`:38-42`).
- `fromString(s)` (`:48-52`): `stripStringForSemver(s)` keeps characters from the start while each
  is a digit (`Character.isDigit`, includes non-ASCII digits) or `'.'`, stopping at the first other
  char (`:54-66`); then `split("\\.")` and `Integer.parseInt` each part.
  `"15.12.7-SNAPSHOT"` → `"15.12.7"` → `[15,12,7]`; `"v15"` → `""` → `[""]` →
  `NumberFormatException`; `"15..1"` → `NumberFormatException` (empty middle part); `"15."` → `[15]`
  (Java `split` drops trailing empties) → `[15,0,0]`.
- `isNewerThan(o)` (`:68-86`): iterate own parts with index `i`; if `i == o.length` → `true`;
  compare part-wise, first difference decides; all equal → `false`.
- `isOlderThan(o)` = `!isNewerThan(o) && !equals(o)` (`:88-90`).
- `equals`/`hashCode`: Lombok `@EqualsAndHashCode` → `Arrays.equals` on the array (so
  `[15,1,2]` ≠ `[15,1,2,0]`).
- `toString()` = parts joined with `"."` (`:92-97`).

---

## 5. Interface contracts: storages and connections

Implementations and their full algorithms are in 02 and 03. Here: signatures, documented semantics
and default methods (default methods live in the interface and must be reproduced exactly).

### 5.1 `PlayerStorage` (`api/storage/PlayerStorage.java:32-99`)

| Method | Contract | Line |
|---|---|---|
| `Optional<SkinIdentifier> getSkinIdOfPlayer(UUID)` | the explicitly linked skin id (no fallback) | `:39` |
| `void setSkinIdOfPlayer(UUID, SkinIdentifier)` | link | `:47` |
| `void removeSkinIdOfPlayer(UUID)` | unlink | `:54` |
| `Optional<SkinProperty> getSkinOfPlayer(UUID)` | `getSkinIdOfPlayer` → stored property; empty "if no identifier is linked or data is missing" | `:62` |
| `Optional<SkinIdentifier> getSkinIdForPlayer(UUID, String name, boolean isOnlineMode) throws DataRequestException` | the identifier of "the skin that would be set on join" (set skin → default/premium chain, 02 §8.4) | `:79` |
| default `getSkinIdForPlayer(UUID, String)` | `getSkinIdForPlayer(uuid, name, false)` | `:84-86` |
| `Optional<SkinProperty> getSkinForPlayer(UUID, String, boolean isOnlineMode) throws DataRequestException` | same chain, returns property; "executes a skin data update if the saved skin data expired" | `:91` |
| default `getSkinForPlayer(UUID, String)` | `getSkinForPlayer(uuid, name, false)` | `:96-98` |

`isOnlineMode` = "Whether the player gets properties from the platform already" (`:76`); `true`
lets the chain stop early (keeps the platform's own signed skin unless `login.alwaysApplyPremium`).

### 5.2 `SkinStorage` (`api/storage/SkinStorage.java:45-162`)

Interface Javadoc (`:29-44`) defines the model: three kinds of skins — player skins (keyed by the
Mojang UUID, "may be fetched again if the skin data is outdated (By timestamp)"), URL skins (plus a
URL "index" = the variant MineSkin generated by default, overridable via `/skin set <url> <variant>`),
custom skins (keyed by name, "never be updated automatically").

| Method | Contract | Line |
|---|---|---|
| `Optional<SkinProperty> updatePlayerSkinData(UUID) throws DataRequestException` | "always request the latest skin data from Mojang directly no matter whether it's expired or not" | `:54` |
| `Optional<MojangSkinDataResult> getPlayerSkin(String nameOrUniqueId, boolean allowExpired) throws DataRequestException` | name→UUID via cache, then skin data; caches both | `:65` |
| `void setPlayerSkinData(UUID, String lastKnownName, SkinProperty, long timestamp)` | Javadoc says "timestamp string in milliseconds" — **internally always epoch seconds** (02 §7.5) | `:75` |
| `void setURLSkinData(String url, String mineSkinId, SkinProperty, SkinVariant)` | | `:85` |
| `void setURLSkinIndex(String url, SkinVariant)` | | `:93` |
| default `setURLSkinByResponse(String url, MineSkinResponse r)` | `if (r.getRequestedVariant() == null) setURLSkinIndex(url, r.getGeneratedVariant());` then **always** `setURLSkinData(url, r.getMineSkinId(), r.getProperty(), r.getGeneratedVariant())` | `:101-107` |
| `void setCustomSkinData(String skinName, SkinProperty)` | | `:115` |
| default `findSkinData(String input)` | `findSkinData(input, null)` | `:120-122` |
| `Optional<InputDataResult> findSkinData(String input, SkinVariant hint)` | lookup only | `:130` |
| default `findOrCreateSkinData(String input)` | `findOrCreateSkinData(input, null)` | `:135-137` |
| `Optional<InputDataResult> findOrCreateSkinData(String, SkinVariant) throws DataRequestException, MineSkinException` | lookup, else generate (MineSkin/Mojang/recommendation) | `:146` |
| `Optional<SkinProperty> getSkinDataByIdentifier(SkinIdentifier)` | stored property for id | `:154` |
| `void removeSkinData(SkinIdentifier)` | | `:161` |

### 5.3 `CacheStorage` (`api/storage/CacheStorage.java:30-54`)

| Method | Contract | Line |
|---|---|---|
| `@Deprecated Optional<MojangSkinDataResult> getSkin(String playerName, boolean allowExpired) throws DataRequestException` | "will now just redirect you to `SkinStorage#getPlayerSkin`" (TODO remove in 16.0.0) | `:43-44` |
| `Optional<UUID> getUUID(String playerName, boolean allowExpired) throws DataRequestException` | local name→UUID cache, falls back to data providers; empty = "no such player" | `:53` |

### 5.4 `MojangAPI` (`api/connections/MojangAPI.java:36-50`)

| Method | Contract |
|---|---|
| `Optional<MojangSkinDataResult> getSkin(String nameOrUniqueId) throws DataRequestException` | name, or UUID dashed/undashed; empty if not premium; "may return a hardcoded skin value, for example for Steve or Alex" (`:37-45`) |
| `Optional<UUID> getUUID(String playerName) throws DataRequestException` | `:47` |
| `Optional<SkinProperty> getProfile(UUID uuid) throws DataRequestException` | `:49` |

"This will not use any local cache, but one of our data providers may remotely cache the result
data." (`:34`). Provider order/URLs: 03.

### 5.5 `MineSkinAPI` (`api/connections/MineSkinAPI.java:35-112`)

Single abstract method `MineSkinResponse genSkin(String url, @Nullable SkinVariant v) throws DataRequestException, MineSkinException` (`:48`). `url` "can be a direct link to a PNG file on a website or a data URI (data:image/png;base64,...)". Default overloads, each just converting to a data URI via `Base64Utils.encodePNGAsUrl` and delegating:
`genSkin(File, v)` (`:62-64`, `throws … IOException`), `genSkin(Path, v)` (`:78-80`),
`genSkin(BufferedImage, v)` (`:94-96`), `genSkin(byte[] pngData, v)` (`:109-111`, no IOException).
Javadoc warning: "[WARNING] MineSkin api key might be REQUIRED in the future." (`:38`).

---

## 6. Event system

### 6.1 API types

- `SkinsRestorerEvent` — marker interface (`api/event/SkinsRestorerEvent.java:35-36`).
- `SkinApplyEvent extends SkinsRestorerEvent` (`api/event/SkinApplyEvent.java:26-36`):
  `<P> P getPlayer(Class<P>)`, `SkinProperty getProperty()`, `void setProperty(SkinProperty)`,
  `boolean isCancelled()`, `void setCancelled(boolean)`. It is the **only** event type.
- `EventBus` (`api/event/EventBus.java:26-28`):
  `<E extends SkinsRestorerEvent> void subscribe(Object plugin, Class<E> eventClass, Consumer<E> listener)`.

### 6.2 `SkinApplyEventImpl` (`shared/api/event/SkinApplyEventImpl.java:28-50`)

- Fields: `@Nullable Object player` (`:30-31`), `SkinProperty property` (`:32`), `boolean cancelled` (default `false`, `@Setter`, `:33-34`).
- Constructor `(player, property)` — **no** null check on `property` (`:36-39`).
- `getPlayer(Class<P> c)` = `c.cast(player)` → `ClassCastException` if wrong class; returns `null`
  if the player is null (Bungee pre-login application, §7.3) (`:41-44`).
- `setProperty(p)`: `Objects.requireNonNull(p, "property")` then assign (`:46-49`).

### 6.3 `EventBusImpl` (`shared/api/event/EventBusImpl.java:32-56`) and `EventSubscription`

State: `Queue<EventSubscription<?>> subscriptions = new ConcurrentLinkedQueue<>()` (`:34`) — FIFO,
thread-safe, unbounded; there is **no unsubscribe** method.

`subscribe(plugin, eventClass, listener)` (`:38-42`):
1. `platformAdapter.extendLifeTime(plugin, listener)` — platform keeps a strong reference to
   `listener` tied to `plugin`'s lifetime (Bukkit: registers a `ForceAliveListener(object)` Bukkit
   listener for that plugin, `bukkit/.../SRBukkitAdapter.java:196-199`,
   `bukkit/.../listener/ForceAliveListener.java:27-35`).
2. Append `EventSubscription(new WeakReference<>(plugin), eventClass, new WeakReference<>(listener))`.

`callEvent(event)` (`:44-55`), synchronous, on the caller's thread:
1. Remove every subscription whose `plugin` weak ref **or** `listener` weak ref has been cleared.
2. For each remaining subscription in insertion order: `subscription.callEvent(event)` inside
   `try { … } catch (Throwable t) { logger.severe("Error while calling event %s".formatted(event.getClass().getSimpleName()), t); }` — one failing listener does not stop the others. Note the logged name is the **impl** class name, i.e. `"Error while calling event SkinApplyEventImpl"`.

`EventSubscription.callEvent(Object event)` (`shared/api/event/EventSubscription.java:27-36`):
1. If `!eventClass.isAssignableFrom(event.getClass())` → return (so subscribing to
   `SkinsRestorerEvent.class` receives every event).
2. `listener = this.listener().get()`; if non-null → `listener.accept(eventClass.cast(event))`.

Listeners mutate the event in place (cancel / replace property); the caller reads the event after
`callEvent` returns (test: `test/src/test/java/net/skinsrestorer/EventBusTest.java:41-52`).

Port note: Rust has no GC/weak-ref-to-plugin semantics; equivalent behaviour is "subscriptions live
until the subscribing plugin unloads".

---

## 7. Skin application flow

### 7.1 Platform abstraction: `SkinApplierAccess<P>` (`shared/api/SkinApplierAccess.java:22-24`)

```java
public interface SkinApplierAccess<P> { void applySkin(P player, SkinProperty property); }
```
This is the **one method each platform implements** to physically apply a skin. By convention
(every existing implementation) it is responsible for:
1. firing `SkinApplyEvent` through `EventBusImpl.callEvent` and honouring `isCancelled()` and the
   possibly replaced `getProperty()`;
2. replacing the `textures` property on the player's game profile;
3. refreshing the player for themselves and for other viewers;
4. (proxies) forwarding the property to the backend over the message channel (05 §wire format).

`SharedSkinApplier` does **not** fire the event itself.

Registration: the platform init calls
`SRPlugin.registerSkinApplier(SkinApplierAccess<P> access, Class<P> playerClass, SRSubjectWrapper<?, P, ?> wrapper)`
(`shared/plugin/SRPlugin.java:296-301`), which builds
`new SharedSkinApplier<>(playerClass, access, wrapper, PlayerStorageImpl, SkinStorageImpl, injector.getSingleton(adapter.getSoundProviderClass()))`
and registers it under both `SharedSkinApplier.class` and `SkinApplier.class`. Call sites:
`SRBukkitInit.java:84`, `SRVelocityInit.java:52`, `SRBungeeInit.java:46`, `SRModInit.java:65`.

### 7.2 `SharedSkinApplier<P>` (`shared/api/SharedSkinApplier.java:34-66`)

Dependencies (`:36-41`): `playerClass`, `access`, `wrapper` (platform player → `SRPlayer`),
`playerStorage`, `skinStorage`, `soundProvider`.

`applySkin(P player) throws DataRequestException` (`:47-52`) — "apply the skin that would be set on join":
1. `srPlayer = wrapper.player(player)`.
2. `playerSkin = playerStorage.getSkinForPlayer(srPlayer.getUniqueId(), srPlayer.getName())` — the
   2-arg overload ⇒ `isOnlineMode = false` (so the online-mode short-circuit of 02 §8.4 step 3 never
   applies here; online players get default/premium resolution). May hit the network; may throw.
3. `applySkin(player, playerSkin.orElse(PropertyUtils.EMPTY_SKIN))` — if nothing resolves the
   player's skin is **cleared** (EMPTY_SKIN applied), not left untouched.

`applySkin(P player, SkinIdentifier identifier)` (`:54-57`):
`skinStorage.getSkinDataByIdentifier(identifier).ifPresent(p -> applySkin(player, p))` — silently
does nothing when the identifier has no stored data. Does **not** link the id to the player.

`applySkin(P player, SkinProperty property)` (`:59-65`):
1. `access.applySkin(player, property)` (platform; usually schedules async work and returns).
2. `soundProvider.playSound(wrapper.player(player))` — played **immediately**, regardless of
   whether the platform later cancels via the event or the player is offline.

### 7.3 Reference platform `SkinApplierAccess` implementations (for the port's own Pumpkin impl)

These belong to the platform agent's area; summarised because they define the event contract.

- **Bukkit** (`bukkit/.../SkinApplierBukkit.java:51-95`): if `!player.isOnline()` return; `runAsync`
  { create `SkinApplyEventImpl(player, property)`, `callEvent`, if cancelled return;
  `runSyncToPlayer(player, () -> applySkinSync(player, event.getProperty()))` ("delay 1 server tick
  so we override online-mode") }. `applySkinSync`: re-check online; eject passengers if supported;
  set the profile property if the refresher needs it; refresh for others (hide+show for every
  online player that `canSee` the target and is not the target, or the teleport variant when
  `advanced.teleportRefresh`); `refresh.refresh(player, property)` for self.
- **Mod (Fabric/NeoForge — the closest analogue to Pumpkin)** (`mod/common/.../SkinApplierMod.java:72-219`):
  return if disconnected; async { event; cancelled → return; sync next tick → `applySkinSync` }.
  `applySkinSync`: dismount (`server.dismountPlayerOnSkinUpdate`) and remount next tick
  (`server.remountPlayerOnSkinUpdate`), eject passengers (`server.dismountPassengersOnSkinUpdate`);
  replace profile textures (§2.1); for **every** player in the player list (including self):
  untrack entity + send `PlayerInfoRemove([uuid])`, then `PlayerInfoUpdate(createPlayerInitializing([target]))`
  + re-track; then self refresh: `PlayerInfoRemove([self])`, `PlayerInfoUpdate(init [self])`,
  `Respawn(commonSpawnInfo, KEEP_ALL_DATA)` (unless ViaBackwards workaround), abilities, teleport to
  current position/rotation, reset sent health/food/xp, permission level, level info, all player
  info, re-send every active mob effect.
- **Velocity** (`velocity/.../SkinApplierVelocity.java:44-61`): event (no async hop); cancelled →
  return; replace profile properties with `event.getProperty()`; send
  `SkinUpdateV3ChannelPayload(property, ackPayload)` to the backend — note it sends the
  **original** `property`, not the event-modified one (bug).
- **Bungee** (`bungee/.../SkinApplierBungee.java:117-135`): event fired with `player` possibly
  `null` (pre-login application via `applySkin(property, PendingConnection)`); writes the login
  profile property array; then, only if player non-null, sends the V3 payload.

### 7.4 Sound (`SoundProvider`, `shared/commands/SoundProvider.java:22-31`; `shared/sound/SoundParser.java`)

`interface SoundProvider { void playSound(SRPlayer player); }` with `NoopSoundProvider` (proxies).
Server implementations (`bukkit/.../utils/SoundUtil.java:37-59`, `mod/common/.../utils/SoundUtil.java:42-65`):
1. if `!server.sound.enabled` (default `true`) → return;
2. `record = SoundParser.parse(server.sound.value)` (default `"ENTITY_PLAYER_TELEPORT, 0.7"`); `null` →
   warning `"Invalid sound value in config: %s"` and return;
3. debug `"Playing sound for player: %s"`;
4. play `record.sound` in `record.category` at volume/pitch to that player only (mod: matches the
   registry sound whose path with `.`→`_` equals the name ignoring case; unknown →
   `IllegalArgumentException("Invalid sound: " + name)`).

`SoundParser.parse(String s)` (`SoundParser.java:133-196`):
1. `null`/empty or `"none"` (ignore case) → `null`.
2. Remove all spaces, split on `,` with a custom splitter (`:37-65`) that collapses consecutive
   separators (empty fields skipped; a trailing separator yields a trailing empty field).
3. Field 0 = name: leading `~` → `publicSound=true` and strip it. Empty → `IllegalArgumentException("No sound name specified: " + s)`.
4. If name contains `@`: `category = before@` upper-cased (ENGLISH), `soundName = after@`; else
   category stays `"MASTER"`. Empty `soundName` → `IllegalArgumentException("No sound name specified: " + name)`.
5. `sound = soundName.toUpperCase(ENGLISH)` — then `withSound` lower-cases it (`:108-110`), so the
   stored sound name is **lower-case** (implementations compare ignoring case).
6. Field 1 → volume (`Float.parseFloat`, default `1.0`), field 2 → pitch (default `1.0`), field 3 →
   seed (`Long.parseLong`, default null). Parse failures → `NumberFormatException("Invalid number '<x>' for sound volume|pitch|seed '<s>'")`.
Pattern constant `NAMESPACED_SOUND_PATTERN = "(?<namespace>[a-z0-9._-]+):(?<key>[a-z0-9/._-]+)"` is declared but unused (`:28`).

### 7.5 Who calls which entry point

| Caller | Call | Sound? | Event? |
|---|---|---|---|
| Join/login (`LoginProfileListenerAdapter.handleAsync`, `shared/listeners/LoginProfileListenerAdapter.java:66-74`) | `playerStorage.getSkinForPlayer(uuid, name, event.hasOnlineProperties())` → `event.setResultProperty(p)` → platform applier **access** directly (Bukkit `EventWrapper.java:59-61` uses `SkinApplierBukkit`, not the shared applier) | no | yes (in access) |
| `/skin set`, `/skin clear`, `/skin <name>`, history/favourite apply (`SkinCommand.java:181,299,579`) | `SharedSkinApplier.applySkin(player, property or EMPTY_SKIN)` | yes | yes |
| `/sr applyskin` (`SRCommand.java:342`) | `SharedSkinApplier.applySkin(player)` | yes | yes |
| Backend receiving proxy `SkinUpdateV2/V3` (`SRServerMessageAdapter.java:55-76`) | `SharedSkinApplier.applySkin(player, property)` then ack (V3) | yes (backend) | yes (backend) |
| Third-party plugins | any `SkinApplier` method | yes | yes |

---

## 8. Port checklist (API surface for Pumpkin)

A Rust port does not need Java API binary compatibility, but must keep these behaviours:
1. `SkinProperty{value, signature}` with `textures` as the profile property name; `EMPTY_SKIN` = both empty.
2. Textures JSON decoding exactly as §2.2–2.4, with a padding-tolerant base64 decoder.
3. `SkinIdentifier` with lower-casing only in `ofCustom`, equality over all three fields.
4. `getSkinForPlayer` chain (02 §8.4) and `SharedSkinApplier` semantics (§7.2): resolve with
   `isOnlineMode=false` for API/command re-application; clear skin when nothing resolves; play sound
   immediately after handing off to the platform.
5. Fire a cancellable, property-replaceable `SkinApplyEvent` in the platform applier before mutating
   the profile; listener errors are logged per listener and swallowed.
6. Platform applier: re-check online, apply on the main thread, replace profile textures, refresh
   self (respawn-style) and all viewers (player-info remove/add + entity re-track).

---

## 9. Quirks and edge cases

1. **Base64 padding.** `Base64Utils.decode` uses `Base64.getDecoder()`, which accepts missing `=`
   padding. The bundled `steve` value has none. Rust `base64::STANDARD` rejects it — use an
   indifferent-padding engine. Conversely Java's basic decoder rejects whitespace/newlines and
   URL-safe characters (`-`, `_`).
2. **`PropertyUtils` NPEs.** `getSkinVariant`/`getSkinTextureUrl`/`getSkinTextureHash` throw NPE
   when the profile has no `SKIN` (e.g. `EMPTY_SKIN`, cape-only). Callers do not guard everywhere
   (e.g. storage timestamp comparison, 02 §7.3, calls `getSkinProfileData(...).getTimestamp()` which
   is safe, but variant/URL helpers are not).
3. **Missing `timestamp` ⇒ 0**, missing `signatureRequired` ⇒ false (Gson primitives).
4. `getTextureHash` only strips `http(s)://textures.minecraft.net/texture/`; Ely.by or other texture
   hosts return the full URL.
5. `getSkinVariant` treats anything but `"slim"` (any case) as CLASSIC, including absent metadata.
6. `SkinIdentifier.of(...)` does not lower-case CUSTOM names, `ofCustom` does — identifiers read
   back from storage keep whatever case was stored.
7. `SkinIdentifier` equality includes `skinVariant`; a URL skin set with `SLIM` and the same URL with
   `CLASSIC` are distinct history/favourite entries.
8. `setPlayerSkinData` Javadoc says milliseconds; the implementation and all callers use **seconds**.
   The textures JSON `timestamp` is milliseconds. Do not mix them.
9. `setURLSkinByResponse` writes the URL index only when the caller did **not** request a variant.
10. `SharedSkinApplier.applySkin(P)` uses `isOnlineMode=false`, so `/sr applyskin` on an online-mode
    player resolves defaults/premium even when `login.alwaysApplyPremium` is false (unlike join), and
    applies `EMPTY_SKIN` if nothing resolves (removing the player's real skin until relog).
11. `applySkin(P, SkinIdentifier)` is a silent no-op when the data is missing.
12. The sound plays even if the event is cancelled or the platform skips (offline player).
13. `EventBusImpl` has no unsubscribe; dead subscriptions are only purged on the next `callEvent`.
    Error log uses the impl class simple name (`SkinApplyEventImpl`).
14. `SkinApplyEventImpl` constructor accepts a null property, but `setProperty(null)` throws
    `NullPointerException("property")`.
15. Velocity forwards the **pre-event** property to the backend (`SkinApplierVelocity.java:57-58`)
    while applying the post-event one locally.
16. Bungee fires `SkinApplyEvent` with a null player during pre-login; `getPlayer(cls)` returns null.
17. `SkinsRestorerProvider.setApi` silently replaces an existing instance (reload).
18. `VersionProvider` reads the API in static initialisers: touching the class before the API is
    registered throws `ExceptionInInitializerError` (wrapping the `IllegalStateException`) and the
    class is then permanently unusable (`NoClassDefFoundError`).
19. `SemanticVersion.isNewerThan`: `[15,1,2,0]` vs `[15,1,2]` is "newer" because the loop reaches
    `i == other.length`; and versions not starting with a digit throw `NumberFormatException`.
20. `getSemanticVersion()` returns the internal mutable array.
21. `MineSkinExceptionShared(MineSkinException)` hard-casts — a non-shared subclass would throw
    `ClassCastException`.
22. `getSkinApplier(cls)` accepts subclasses of the registered player class; any other class →
    `IllegalArgumentException("Unsupported player class: <fqcn>")`. Only one applier exists per server.
23. `SoundParser` upper-cases then the record lower-cases the sound name; category stays upper-case;
    `~` (public sound) is parsed but never used by the implementations.

---

## 10. Called from / calls into

**Calls into (other specs):**
- `PlayerStorageImpl.getSkinForPlayer`, `SkinStorageImpl.getSkinDataByIdentifier`, `setURLSkinByResponse` defaults → **02-storage.md** §7–8.
- `MojangAPIImpl`, `MineSkinAPIImpl` (behind `getMojangAPI()`/`getMineSkinAPI()`) → **03-connections.md**.
- `server.sound.enabled`, `server.sound.value`, `server.dismount*`/`remount*`, `advanced.teleportRefresh`, `login.alwaysApplyPremium`, `storage.defaultSkins.*` → **04-config.md**.
- `BuildData.VERSION/COMMIT/COMMIT_SHORT`, `SRPlugin.registerAPI/registerSkinApplier`, `SRPlatformAdapter.extendLifeTime/getSoundProviderClass`, `DataRequestExceptionShared`, `MineSkinExceptionShared`, proxy message codec (`SkinUpdateV3ChannelPayload`, ack) → **05-core-misc.md**.

**Called from (other agent's areas — commands, listeners, platform):**
- `SkinCommand` (`shared/commands/SkinCommand.java:181,299,579`): `SharedSkinApplier.applySkin(player, property)`; uses `PropertyUtils.EMPTY_SKIN`, `SkinProperty.TEXTURES_NAME` (skull/head components, `:190,305,351,419`), `SkinIdentifier` factories, `InputDataResult`.
- `SkullCommand` (`shared/commands/SkullCommand.java:93,191`): `SharedSkinApplier`, `TEXTURES_NAME`.
- `SRCommand` (`shared/commands/SRCommand.java:342`): `SharedSkinApplier.applySkin(player)` (`/sr applyskin`).
- `LoginProfileListenerAdapter` (`shared/listeners/LoginProfileListenerAdapter.java:43-74`): `PlayerStorage.getSkinForPlayer(uuid, name, hasOnlineProperties)`; result applied through the platform access.
- `SRServerMessageAdapter` (`shared/listeners/SRServerMessageAdapter.java:44-80`): `SharedSkinApplier.applySkin` for proxy payloads.
- Platform layer: `SkinApplierBukkit/Velocity/Bungee/Mod` implement `SkinApplierAccess` and fire `SkinApplyEventImpl` via `EventBusImpl.callEvent`; every platform uses `SkinProperty.tryParse` to read existing profile textures (`hasOnlineProperties`, `SRPlatformAdapter.getSkinProperty`); `SRBukkitAdapter.extendLifeTime` (ForceAliveListener); `SoundUtil` implementations of `SoundProvider`.
- `PropertyUtils.getSkin*` helpers are used by `SkinCommand`, `SkullCommand`, `SRCommand`, `GUIStorage`, `SkinStorageImpl`, all three storage adapters, `MineSkinAPIImpl` and the Bukkit `SRPlaceholderAPIExpansion`.
