# 08 — The skins GUI (`/skins`) (SkinsRestorer 15.12.7-SNAPSHOT, commit 162ed40)

Behavioural specification of `shared/gui/**`, the GUI data layer `sh/storage/GUIStorage.java`, the recommendation feed
(`sh/connections/RecommendationsState.java`, `RecommendationsService.java`), the click-action handler
`sh/listeners/GUIActionListener.java`, and the Bukkit renderer (`bk/gui/*`, `bk/listener/InventoryListener.java`, `bk/utils/SkullUtil.java`).

Paths: `sh/` = `shared/src/main/java/net/skinsrestorer/shared/`, `bk/` = `bukkit/src/main/java/net/skinsrestorer/bukkit/`.
Short citations refer to the file of that name in `sh/gui/`, unless another file is named.

The GUI is platform-neutral: shared code builds an abstract `SRInventory` (rows, title, slot → item with click actions). The
platform renders it as a chest inventory and turns clicks back into abstract actions. In proxy mode the inventory is built on the
**proxy**, sent to the backend over plugin messaging, and the clicks are sent back (§7).

---

## 1. Entry points

| Command | Permission | Behaviour | Source |
|---|---|---|---|
| `/skins` | `skinsrestorer.command.gui` (`PermissionRegistry.SKINS`, PLAYER group, default everyone) | Player only (the method takes an `SRPlayer`, so Cloud rejects console with `ONLY_ALLOWED_ON_PLAYER`, see 06). Root and help description `HELP_SKINS` "Opens the skins GUI." | `sh/commands/GUICommand.java:46-54` |
| `/skin menu`, `/skin gui` | `skinsrestorer.command.gui` | `commandManager.execute(player, "skins")`, i.e. dispatches `/skins` through Cloud again, with all checks | `sh/commands/SkinCommand.java:543-547` |

`GUICommand` is registered only if `commands.disableGUICommand` is false (default `false`, `sh/config/CommandConfig.java:135`) and only in
standalone (non-proxy) mode (`sh/plugin/SRPlugin.java:122-124`, called from `sh/plugin/SRServerPlugin.java:131`). On a proxy it is
registered on the proxy (`sh/plugin/SRProxyPlugin.java:42`). Note: if `/skins` is disabled, `/skin menu` still exists but fails, because
`/skins` is unknown.

`/skins` has **no cooldown group** (no `@SRCooldownGroup`), so opening or paging the GUI is never cooldown-limited.

### 1.1 `/skins` algorithm (`GUICommand.java:50-54`)

Runs on the command executor thread (ForkJoin common pool on Bukkit, see 06 §2.1).
1. `player.sendMessage(SKINSMENU_OPEN)`: "[SkinsRestorer] Opening the skins menu..." (`<dark_green>Opening the skins menu...` with the prefix).
2. `pageInfo = guiStorage.getGUIPage(player, 0, PageType.SELECT)` (§3).
3. `inv = sharedGUI.createGUIPage(player, pageInfo)` (§4).
4. `platformAdapter.openGUI(player, inv)` (§5.1; on a proxy, §7).
5. `metricsCounter.increment(SKIN_GUI)` (bStats counter, 09 §1).

There are **no sounds** anywhere in the GUI code (no `SoundProvider` use in `gui/`, `GUIActionListener`, `BukkitGUI*` or `InventoryListener`).
Skin changes made from the GUI go through `/skin set`, which plays the skin-change sound (06/09).

---

## 2. Data model

### 2.1 `PageType` (`PageType.java:28-43`)

| Value | Wire id | Title message | English title (MiniMessage) |
|---|---|---|---|
| `SELECT` | `select` | `SKINSMENU_TITLE_SELECT` | `<blue>Select a Menu` |
| `MAIN` | `main` | `SKINSMENU_TITLE_MAIN` | `<blue>Skins Menu - Page <page_number>` |
| `HISTORY` | `history` | `SKINSMENU_TITLE_HISTORY` | `<blue>History Menu - Page <page_number>` |
| `FAVOURITES` | `favourites` | `SKINSMENU_TITLE_FAVOURITES` | `<blue>Favourites Menu - Page <page_number>` |

An unknown wire id decodes to `SELECT` (`:36`).

### 2.2 `ClickEventType` (`ClickEventType.java:25-37`)

`LEFT`, `RIGHT`, `SHIFT_LEFT`, `OTHER` (wire ids lower-case; unknown → `OTHER`). Only `LEFT` and `SHIFT_LEFT` are ever bound (§4).

### 2.3 `SRInventory` (`SRInventory.java:32-101`)

- `SRInventory(int rows, ComponentString title, Map<Integer slot, Item> items)`. Its codec is gzip-compressed (`.compressed()`, `:33-41`).
- `MaterialType` (`:44-59`): `DIRT` (codec default), `SKULL`, `ARROW`, `BARRIER`, `BOOKSHELF`, `ENDER_EYE`, `ENCHANTING_TABLE`.
- `Item(MaterialType materialType, ComponentString displayName, List<ComponentString> lore, Optional<String> textureHash, boolean enchantmentGlow, Map<ClickEventType, ClickEventAction> clickHandlers)` (`:61-84`).
- `ClickEventAction(List<GUIActionChannelPayload> actionChannelPayload, boolean closeInventory)` (`:86-100`). The convenience constructor wraps one payload.

### 2.4 Actions (`sh/codec/SRProxyPluginMessage.java:86-233`)

`GUIActionChannelPayload(GUIActionPayload payload)` with these variants (wire id):

| Variant | Wire id | Fields |
|---|---|---|
| `OpenPagePayload` | `openPage` | `int page`, `PageType type` |
| `ClearSkinPayload` | `clearSkin` | — (singleton) |
| `SetSkinPayload` | `setSkin` | `SkinIdentifier skinIdentifier` |
| `AddFavouritePayload` | `addFavourite` | `SkinIdentifier` |
| `RemoveFavouritePayload` | `removeFavourite` | `SkinIdentifier` |
| `UnknownActionPayload` | `unknownAction` | — (decode fallback) |

The byte-level encoding is in 09 §4.

### 2.5 Entries

- `GUIUtils.GUIRawSkinEntry(SkinIdentifier skinIdentifier, ComponentString skinName, String textureHash, List<ComponentString> extraLore)` (`GUIUtils.java:131-133`). This is what a data source returns.
- `GUISkinEntry(SkinIdentifier, ComponentString skinName, String textureHash, List<ComponentString> lore, boolean isFavourite)` (`GUISkinEntry.java:25-27`). It is the decorated entry.
- `PageInfo(int page, PageType pageType, boolean hasPrevious, boolean hasNext, List<GUISkinEntry> skinList)` (`PageInfo.java:22`).
- `SharedGUI.HEAD_COUNT_PER_PAGE = 9 * 4 = 36` (`SharedGUI.java:36`).

---

## 3. Page assembly — `GUIStorage.getGUIPage(player, page, pageType)` → `GUIUtils.getGUIPage(...)`

### 3.1 Data sources (`sh/storage/GUIStorage.java:54-207`)

Five sources are passed in this order. Each has `isEnabled`, `getPageType`, `getIndex`, `getTotalSkins`, `getGUISkins(offset, limit)`.

| # | Source | Page | Enabled when | Index (sort key) | Total | Entries |
|---|---|---|---|---|---|---|
| 1 | Custom skins | `MAIN` | `gui.custom.enabled` (default `true`) | `gui.custom.index` (default `0`, min 0) | `StorageAdapter.getTotalCustomSkins()` | `StorageAdapter.getCustomGUISkins(offset, limit)` |
| 2 | Player skins | `MAIN` | `gui.players.enabled` (default **`false`**) | `gui.players.index` (default `1`) | `getTotalPlayerSkins()` | `getPlayerGUISkins(offset, limit)` |
| 3 | Recommendations | `MAIN` | `gui.recommendations.enabled` (default `true`) | `gui.recommendations.index` (default `2`) | `recommendationsState.getRecommendationsCount()` | §3.3 |
| 4 | History | `HISTORY` | `player.hasPermission(skinsrestorer.command.undo)` | `0` | `playerStorage.getHistoryCount(uuid)` | §3.4 |
| 5 | Favourites | `FAVOURITES` | `player.hasPermission(skinsrestorer.command.favourite)` | `0` | `playerStorage.getFavouriteCount(uuid)` | §3.4 |

Config keys: `sh/config/GUIConfig.java:37-61`. The `SELECT` page has no sources, so its skin list is always empty.

**Custom skins** (storage spec for the internals): all stored custom skins **except** names starting with `sr-recommendation-`. If
`gui.custom.onlyShowList` (default `false`) is on, only names in `gui.custom.list` (default `["xknat","pistonmaster"]`, each passed through
`CustomSkinData.sanitizeCustomSkinName`) are shown. Order: file storage sorts by file name (`FileAdapter.java:670-675`; files `*.customskin`);
MySQL/PostgreSQL use `ORDER BY name ASC` (`MySQLAdapter.java:699-724`). Entry: identifier `SkinIdentifier.ofCustom(name)`, name = stored display
name (a JSON component) or the plain `name`, hash = `PropertyUtils.getSkinTextureHash(property)`, no extra lore (`FileAdapter.java:640-660`).

**Player skins**: all stored player skins (cached Mojang profiles; file `*.playerskin` named by UUID). The only-list filter is `gui.players.onlyShowList` /
`gui.players.list` (UUID strings, default `["7dcfc130-344a-4719-9fbe-3176bc2075c6","b1ae0778-4817-436c-96a3-a72c67cda060"]`, lower-cased).
Order: file name, or `ORDER BY uuid ASC`. Entry: `SkinIdentifier.ofPlayer(uuid)`, name = plain `lastKnownName` (`FileAdapter.java:721-741`, `MySQLAdapter.java:743-790`).

### 3.2 `GUIUtils.getGUIPage(player, locale, settings, playerStorage, permissionManager, page, pageType, sources...)` (`GUIUtils.java:36-117`)

1. If `page < 0` → `page = 0` (`:42-44`).
2. `enabled` = sources filtered by `isEnabled()` and `getPageType() == pageType`, sorted by `getIndex()` ascending (stable sort, so equal indexes
   keep the argument order of §3.1) (`:46-50`).
3. `offset = page * 36`; `skinPage = []`; `hasNextPage = false`; `currentIndex = 0` (`:51-55`).
4. For each `source` in `enabled` (`:56-108`):
   1. `sourceTotal = source.getTotalSkins()`.
   2. If `currentIndex + sourceTotal <= offset` → `currentIndex += sourceTotal`; `continue` (the whole source lies before this page).
   3. `sourceOffset = offset - currentIndex`; `sourceLimit = 36 - skinPage.size()`.
   4. If `sourceOffset < 0` → `sourceLimit += sourceOffset; sourceOffset = 0`. This cannot happen, see Quirk 1.
   5. `raw = source.getGUISkins(sourceOffset, sourceLimit)`.
   6. For each `base` in `raw`, build a `GUISkinEntry` (§3.5) and append it to `skinPage`.
   7. If `raw.size() < sourceTotal - sourceOffset` → `hasNextPage = true`; **break**.
   8. (**No `currentIndex += sourceTotal` here**, see Quirk 1.)
5. Return `PageInfo(page, pageType, hasPrevious = page > 0, hasNext = page < Integer.MAX_VALUE && hasNextPage, skinPage)` (`:110-116`).

### 3.3 Recommendations source

- Feed: `GET https://cool-skins.skinsrestorer.net/list.json` (`sh/connections/RecommendationsService.java:36`) through the shared HttpClient
  (JSON, plugin user agent, no headers, 20 000 ms timeout, `:43-51`). A non-200 response logs warning `Failed to get recommended skins. Response code: %d` and returns empty (`:53-56`).
  The body is `{"skins":[{"skinName":…,"skinId":…,"value":…,"signature":…}, …]}` (`sh/connections/responses/RecommenationResponse.java:32-41`).
- `RecommendationsState.scheduleRecommendations()` (`RecommendationsState.java:55-93`), called at plugin start (`sh/plugin/SRPlugin.java:378`):
  1. If `api.fetchRecommendedSkins` (default `true`, `sh/config/APIConfig.java:47`) is false → info `Fetching recommended skins is disabled.` and return.
     The list stays empty, so the source contributes 0 entries.
  2. `path = <dataFolder>/recommendations.json`. If it exists: parse it; a `null` object or `skins == null` → `IOException("Invalid data")`. On success
     `setDataFromResponse`; on failure warning `Failed to load recommendations from file: %s`.
  3. `offsetSeconds` = a random int in `[0,300)` if the file existed, else `0`.
  4. `adapter.runRepeatAsync(task, delay = offsetSeconds, period = 6 h (21600 s) + offsetSeconds, SECONDS)`. The task fetches. On success it
     calls `setDataFromResponse` and `writeIfNeeded(path, gson.toJson(response))` (warning `Failed to save recommendations to file: %s` on error).
     On `IOException`/`DataRequestException` it logs warning `Failed to get recommended skins: %s`.
- `setDataFromResponse(arr)` (`:95-99`): `recommendationsMap` = skinId → info (`Collectors.toMap`, which **throws on duplicate skinIds**);
  `recommendationsList = Arrays.asList(arr)` then **`Collections.shuffle`**. The GUI order is random per fetch or load, and stays stable until the next one.
- `getRecommendationsOffset(offset, limit)` (`:105-117`): the list, filtered (if `gui.recommendations.onlyShowList`, default `false`) to skinIds in
  `gui.recommendations.list` (default `["vampire","space-suit"]`, case-sensitive `contains`), then `skip(offset).limit(limit)`.
  `getRecommendationsCount()` = the length of the same with `(0, MAX_VALUE)` (`:101-103`).
- GUI entries (`GUIStorage.java:127-135`): identifier `SkinIdentifier.ofCustom("sr-recommendation-" + skinId)`; name = plain `skinName`;
  hash = `PropertyUtils.getSkinTextureHash(value)`; no extra lore.
- Choosing one runs `/skin set "sr-recommendation-<skinId>"`. The storage layer recognises the prefix, looks the skinId up in
  `recommendationsState.getRecommendation(skinId)`, **persists it as a custom skin named `sr-recommendation-<skinId>`**, and applies it
  (`sh/storage/SkinStorageImpl.java:329-340`). That is why the custom source excludes the prefix.

### 3.4 History and favourites sources

- History total: `min(adapter.getPlayerHistoryCount(uuid), commands.maxHistoryLength)` (default `36`, `sh/config/CommandConfig.java:94`).
  Entries: `playerStorage.getHistoryEntries(uuid, skip, limit)`, which returns `[]` if `skip >= max`, else
  `adapter.getPlayerHistory(uuid, skip, min(limit, max - skip))` (`sh/storage/PlayerStorageImpl.java:93-118`), newest first (file adapter
  sorts by timestamp descending, `FileAdapter.java:251`).
  For each `HistoryData h`, `skinStorage.getSkinDataByIdentifier(h.skinIdentifier)`; **entries whose skin data is gone are dropped** (flatMap).
  Otherwise: identifier `h.skinIdentifier`, name `skinStorage.resolveSkinName(id)`, hash from the property, extra lore
  `[SKINSMENU_HISTORY_LORE with Placeholder.parsed("time", formatEpochSeconds(h.timestamp, player locale))]` → `<blue>Skin from <time>`
  (`GUIStorage.java:159-171`).
- Favourites total: `min(adapter.getPlayerFavouriteCount(uuid), commands.maxFavouriteLength)` (default `36*5 = 180`, `CommandConfig.java:100`).
  Entries come from `getFavouriteEntries` with the same skip/limit capping, newest first. Missing skins are dropped. No extra lore (`GUIStorage.java:194-205`).
- `resolveSkinName(id)` (`SkinStorageImpl.java:278-310`): PLAYER → stored `lastKnownName` or the identifier (a UUID string); URL/LEGACY → the identifier;
  CUSTOM → recommendation `skinName` if `sr-recommendation-` and known, else the custom display name, else the identifier.

### 3.5 Entry decoration (`GUIUtils.java:71-102`)

For each raw entry:
1. `canSetSkin = permissionManager.canSetSkin(player, base.skinIdentifier().getIdentifier()).isEmpty()` (07 §2.7). This uses the **identifier
   string**, e.g. a custom name, a UUID, or `sr-recommendation-<id>`.
2. `textureHash` = `base.textureHash` if allowed, else `gui.notUnlockedSkin` (default
   `c10591e6909e6a281b371836e462d67a2c78fa0952e910f32b41a26c48c1757c`, `sh/config/GUIConfig.java:37`).
3. If allowed:
   1. lore += `SKINSMENU_SELECT_SKIN` → `<gray>Click to select this skin`;
   2. `favouriteData = playerStorage.getFavouriteData(uuid, identifier)` (one storage call per entry: it scans the first `maxFavouriteLength` favourites, `PlayerStorageImpl.java:140-151`);
   3. lore += `SKINSMENU_REMOVE_FAVOURITE_LORE` → `<gray>Shift + click to remove from favourites` if it is a favourite, else `SKINSMENU_SET_FAVOURITE_LORE` → `<gray>Shift + click to add to favourites`;
   4. if it is a favourite: lore += `SKINSMENU_FAVOURITE_SINCE_LORE` with `Placeholder.unparsed("time", formatEpochSeconds(favourite.timestamp, player locale))` → `<blue>Favourite since <time>`;
   5. lore += `base.extraLore` (the history line).
4. Else: `favouriteData = empty`; lore = `[SKINSMENU_NO_PERMISSION]` → `<red>You do not have permission to use this skin.`
5. `GUISkinEntry(identifier, base.skinName, textureHash, lore, isFavourite = favouriteData.isPresent())`.

So a locked skin still gets the "add to favourites" handler (§4) but is never shown as a favourite and shows only the "no permission" lore.

---

## 4. Layout — `SharedGUI.createGUIPage(player, pageInfo)` (`SharedGUI.java:40-170`)

The inventory has **6 rows (54 slots)**. The title is `pageType.title` rendered for the player with `Placeholder.parsed("page_number", page + 1)` (`:165-169`).

Slot map (row-major, 0-based; row 6 = slots 45-53):

```
 0  1  2  3  4  5  6  7  8      skins 0-8
 9 10 11 12 13 14 15 16 17      skins 9-17
18 19 20 21 22 23 24 25 26      skins 18-26   (SELECT page: 20 = Skins, 22 = History, 24 = Favourites)
27 28 29 30 31 32 33 34 35      skins 27-35
36 37 38 39 40 41 42 43 44      (always empty)
45 46 47 48 49 50 51 52 53      48 = previous/back, 49 = remove skin, 50 = next
```

1. **Skin heads**, slots `0..35` in list order (`:43-70`). If the list has more than 36 entries, log warning `SkinsGUI: Skin count is more than 36, skipping...`
   and stop. Each item:
   - material `SKULL`, name = `entry.skinName`, lore = `entry.lore`, textureHash = `entry.textureHash`, **enchantmentGlow = `entry.isFavourite`**;
   - `LEFT` → `ClickEventAction([SetSkin(identifier)], closeInventory = true)`;
   - `SHIFT_LEFT` → `ClickEventAction([isFavourite ? RemoveFavourite(identifier) : AddFavourite(identifier), OpenPage(page, pageType)], closeInventory = false)`.
     The current page is re-rendered afterwards, so the lore and glow update.
2. **Slot 48** (`:72-98`):
   - if `hasPrevious`: `ARROW`, name `SKINSMENU_PREVIOUS_PAGE` → `<yellow><bold>«</bold> <gray>Previous Page</gray> <bold>«</bold>`, no lore,
     `LEFT` → `[OpenPage(page - 1, pageType)]`, close = false;
   - else if `pageType != SELECT`: `ARROW`, name `SKINSMENU_BACK_SELECT_BUTTON` → `<yellow><bold>«</bold> <gray>Select Menu</gray> <bold>«</bold>`,
     `LEFT` → `[OpenPage(0, SELECT)]`, close = false;
   - else nothing.
3. **Slot 49**, always (`:100-109`): `BARRIER`, name `SKINSMENU_CLEAR_SKIN` → `<red><bold>[</bold> <gray>Remove Skin</gray> <bold>]</bold>`, `LEFT` → `[ClearSkin]`, **close = true**.
4. **Slot 50**, only if `hasNext` (`:111-124`): `ARROW`, name `SKINSMENU_NEXT_PAGE` → `<green><bold>»</bold> <gray>Next Page</gray> <bold>»</bold>`, `LEFT` → `[OpenPage(page + 1, pageType)]`, close = false.
5. **SELECT page only** (`:126-163`):
   - slot **20**: `BOOKSHELF`, `SKINSMENU_MAIN_BUTTON` → `<aqua><bold>[</bold> <gray>Skins Menu</gray> <bold>]</bold>`, `LEFT` → `[OpenPage(0, MAIN)]`;
   - slot **22**: `ENDER_EYE`, `SKINSMENU_HISTORY_BUTTON` → `<aqua><bold>[</bold> <gray>History Menu</gray> <bold>]</bold>`, `LEFT` → `[OpenPage(0, HISTORY)]`;
   - slot **24**: `ENCHANTING_TABLE`, `SKINSMENU_FAVOURITES_BUTTON` → `<aqua><bold>[</bold> <gray>Favourites Menu</gray> <bold>]</bold>`, `LEFT` → `[OpenPage(0, FAVOURITES)]`;
   - all with close = false, no lore and no texture.

Concretely, the **SELECT page** (`/skins`) contains exactly slots 20, 22, 24 and 49. It has no skins and no arrows, because page 0 of SELECT
has no sources. The **MAIN/HISTORY/FAVOURITES page 0** has skins in 0-35, the "Select Menu" back arrow in 48, the barrier in 49, and "Next" in 50 if there is more.
Pages ≥ 1 show "Previous" in 48 instead of the back arrow. There is no "back to select" button on pages ≥ 1.

The navigation buttons (slots 20/22/24/48/50) are shown regardless of permissions. The HISTORY page for a player without
`skinsrestorer.command.undo` is just empty.

---

## 5. Bukkit rendering and click handling

### 5.1 Opening (`bk/SRBukkitAdapter.java:185-189`)

1. `inventory = BukkitGUI.createGUI(srInventory)`, built on the **calling thread** (often async).
2. `runSyncToPlayer(player, () -> player.openInventory(inventory))`, using the entity scheduler on Folia or the main thread otherwise (`:155-157`).
   Opening a new inventory while one is open replaces it, so page navigation does not close first.

### 5.2 `BukkitGUI.createGUI` (`bk/gui/BukkitGUI.java:69-81`)

1. `holder = new BukkitGUIHolder` (injected, with its own `handlers` map).
2. `inventory = server.createInventory(holder, rows * 9, BukkitComponentHelper.toLegacy(title))`. The title is legacy `§` text (07 §4.1).
3. For each `(slot, item)`: `inventory.setItem(slot, createItem(item))`; `holder.handlers[slot] = item.clickHandlers`.

`createItem(entry)` (`:43-67`):
1. Material: `DIRT → DIRT`, `SKULL → PLAYER_HEAD`, `ARROW → ARROW`, `BARRIER → BARRIER` (or `RED_WOOL` on versions without barrier),
   `BOOKSHELF`, `ENDER_EYE`, `ENCHANTING_TABLE` (XMaterial, `:44-52`). The amount is 1.
2. If `textureHash` is present → `SkullUtil.setSkull(itemStack, server, hash)` (§6).
3. `meta.setDisplayName(toLegacy(displayName))`; `meta.setLore(lore.map(toLegacy))`. There is no explicit italic handling (see Quirk 8).
4. If `enchantmentGlow`: `meta.addItemFlags(HIDE_ENCHANTS)` and `meta.addEnchant(LURE, 1, ignoreLevelRestriction = true)`, which gives the
   enchantment glint with a hidden tooltip line. **Pumpkin port:** set the `minecraft:enchantment_glint_override = true` component instead.

### 5.3 Clicks

`InventoryListener.onInventoryClick` (`bk/listener/InventoryListener.java:35-54`), `@EventHandler(ignoreCancelled = true)`:
1. `top = event.getView().getTopInventory()`. If `top.getHolder()` is not a `BukkitGUIHolder` → return (not our GUI).
2. If `event.getRawSlot() < top.getSize()` (the click is in the GUI, not in the player inventory) → `guiHolder.onClick(event)`, wrapped in
   `try/catch Throwable` (logs severe `Failed to handle inventory click event`).
3. **Always** `event.setCancelled(true)`. Every click while the GUI is open is cancelled, including clicks in the player's own inventory,
   shift-clicks from below, number keys and double clicks.

`BukkitGUIHolder.onClick(event)` (`bk/gui/BukkitGUIHolder.java:45-62`):
1. The clicker must be a `Player`, else return.
2. `handlers = this.handlers[event.getRawSlot()]`; if `null` (empty slot) → return.
3. Map `event.getClick()`: `LEFT → LEFT`, `RIGHT → RIGHT`, `SHIFT_LEFT → SHIFT_LEFT`, **anything else** (`SHIFT_RIGHT`, `MIDDLE`, `NUMBER_KEY`, `DOUBLE_CLICK`, `DROP`, …) `→ OTHER`.
4. `action = handlers[type]`; if present → `ActionDataCallback.handle(wrapper.player(player), action)`. Only LEFT and SHIFT_LEFT are bound, so
   right, middle and the other clicks do nothing (they are still cancelled).

`ActionDataCallback.handle(player, action)` (`ActionDataCallback.java:36-48`), on the main thread:
1. If `action.actionChannelPayload` is not empty:
   - **proxy mode** → `player.sendToMessageChannel(new SRProxyPluginMessage(new GUIActionListChannelPayload(payloads)))`; the proxy executes them (§7);
   - **standalone** → `adapter.runAsync(() -> GUIActionListener.handle(player, payloads))`.
2. If `action.closeInventory` → `player.closeInventory()` **immediately** (synchronously, before the async actions have run).

No `InventoryDragEvent` or `InventoryCloseEvent` handler exists (see Quirk 6).

### 5.4 `GUIActionListener.handle(player, payloads)` (`sh/listeners/GUIActionListener.java:44-62`)

Runs on the async pool (standalone) or on the proxy. Payloads are processed **in list order, sequentially, on one thread**:

| Payload | Effect |
|---|---|
| `OpenPage(page, type)` | `adapter.openGUI(player, sharedGUI.createGUIPage(player, guiStorage.getGUIPage(player, page, type)))`. Rebuilds from storage; no message. |
| `ClearSkin` | `commandManager.execute(player, "skin clear")`: the full Cloud pipeline as if typed (permission `skinsrestorer.command.clear`, the `skin` cooldown group, messages, sound) (06) |
| `SetSkin(id)` | `commandManager.execute(player, "skin set \"" + id.getIdentifier() + "\"")`: the full pipeline (permission `skinsrestorer.command.set`, `canSetSkin` on the identifier, cooldown, MineSkin/Mojang lookups, messages) (06). The quotes make Cloud's quoted-string parser accept identifiers with spaces. |
| `AddFavourite(id)` | `playerStorage.addFavourite(uuid, FavouriteData.of(SRHelpers.getEpochSecond(), id))`: no-op if `maxFavouriteLength <= 0` or already a favourite; else add, then trim to the max (`PlayerStorageImpl.java:180-194`). **No permission check, no message, no cooldown.** |
| `RemoveFavourite(id)` | `playerStorage.removeFavourite(uuid, id)` (`:196-198`). No check or message. |
| `UnknownAction` | warning `Received unknown action payload from server (Make sure the server and proxy are running the same version of SkinsRestorer) https://modrinth.com/plugin/skinsrestorer` |

Because the GUI goes through `/skin set` and `/skin clear`, a GUI click on a skin while on cooldown shows the `SKIN_COOLDOWN` chat message after the
inventory has closed. A locked skin (§3.5) produces `PLAYER_HAS_NO_PERMISSION_SKIN` and similar messages, in chat as well.

---

## 6. Head items — `SkullUtil.setSkull(item, server, hash)` (`bk/utils/SkullUtil.java:34-51`)

1. `meta = (SkullMeta) item.getItemMeta()`; `null` → `IllegalArgumentException("ItemStack does not have a SkullMeta")` (caught by step 4).
2. `profile = server.createPlayerProfile(UUID.nameUUIDFromBytes(hash.getBytes(UTF_8)))`: a **type-3 (MD5) name-based UUID of the hash string**,
   with no name. The same hash always gives the same UUID, so the client can cache the texture.
3. `profile.getTextures().setSkin(URI("https://textures.minecraft.net/texture/" + hash).toURL())`; `meta.setOwnerProfile(profile)`; `item.setItemMeta(meta)`.
4. On any `Throwable` (old servers without `PlayerProfile`): `XSkull.of(item).profile(Profileable.of(ProfileInputType.typeOf(hash), hash)).apply()` (XSeries detects a texture hash).

The texture hash comes from `PropertyUtils.getSkinTextureHash(value)`: base64-decode the `textures` value, read `textures.SKIN.url`, and
strip the regex `^https?://textures\.minecraft\.net/texture/` (`api/.../PropertyUtils.java:72-78`, `api/.../model/MojangProfileTexture.java:26-31`).

**Pumpkin port:** set the `minecraft:profile` data component on a `player_head` item with `id` = the MD5 UUID of the hash, and properties
`[{name: "textures", value: base64("{\"textures\":{\"SKIN\":{\"url\":\"https://textures.minecraft.net/texture/<hash>\"}}}")}]`. That is
`SRHelpers.encodeHashToTexturesValue(hash)` (`sh/utils/SRHelpers.java:287-289`); unsigned is fine for heads. CraftBukkit's serialisation of
`PlayerTextures` adds more JSON fields (timestamp, profile id), but the client only uses `SKIN.url`.

The same `setSkull` is used for `/skull` items (`SRBukkitAdapter.giveSkullItem`, 09 §6).

---

## 7. Proxy mode

In proxy mode the backend registers neither `/skins` nor `/skin` (09 §1). The flow is:
1. Player runs `/skins` on the proxy → the proxy's `GUICommand` builds `SRInventory` from **the proxy's storage** → the proxy's `openGUI` (`sh/plugin/SRProxyAdapter.java:26-30`) sends
   `SRServerPluginMessage(GUIPageChannelPayload(inv))` (channel id `openGUI`, gzip-compressed `SRInventory`) over `sr:messagechannel` to the backend.
2. The backend's `SRServerMessageAdapter` (`sh/listeners/SRServerMessageAdapter.java:49-54`) decodes it on an async thread and calls `serverAdapter.openGUI(player, inv)` (§5.1).
3. Clicks → `ActionDataCallback` sees `plugin.isProxyMode()` and sends `SRProxyPluginMessage(GUIActionListChannelPayload(payloads))` (`guiActionList`) back to the proxy.
4. The proxy's `SRProxyMessageAdapter` (`sh/listeners/SRProxyMessageAdapter.java:38-64`) accepts it only if it came from a server connection to a proxy player (else the message is cancelled),
   then runs `GUIActionListener.handle` asynchronously on the proxy. Commands run as proxy commands, skins are applied by the proxy (and forwarded with `skinUpdateV3`),
   and `OpenPage` repeats step 1.

The wire format of both messages is in 09 §4.

---

## 8. Port design notes for Pumpkin (non-normative)

- Pumpkin 0.2.x plugins may not have a generic "custom chest GUI with click callbacks" API. Check `.reference/pumpkin`. The minimum needed: open a
  6-row generic container (`minecraft:generic_9x6`) with a title component, fill slots with item stacks (with `profile`, `custom_name`, `lore`,
  `enchantment_glint_override` components), receive clicks with slot and click type, cancel them (resync the slot and the cursor), and close it.
- Keep the abstract `SRInventory` → renderer split; the click → action list → async executor flow ports directly.
- Re-dispatching `/skin set "<id>"` through the plugin's own command layer (not the server's command dispatcher) reproduces the permission,
  cooldown and message behaviour exactly.

---

## 9. Quirks and edge cases

1. **Pagination bug across sources (`GUIUtils.java:56-108`).** After a source has been (partly) consumed, `currentIndex` is not advanced by
   `sourceTotal`. The next source's `sourceOffset = offset - currentIndex` is then wrong whenever the page does not start inside the first
   contributing source. Example: custom = 10, recommendations = 50, a third source = 20, on page 1 (offset 36):
   - custom is skipped (currentIndex = 10);
   - recommendations gives `[26, 50)` = 24 entries;
   - the third source is evaluated with `currentIndex` still 10: `10 + 20 <= 36`, so it is **skipped entirely**;
   - page 2 then shows the third source from index 12, so its entries `0..11` are **never shown**.

   Page 0 always works, because `sourceOffset = 0` there. On a page ≥ 1 the bug occurs whenever the page **starts inside** a source and that source
   ends before the page is full. Two sources are enough: custom = 50, recommendations = 30, page 1 (offset 36):
   - custom gives `[36, 50)` = 14 entries;
   - recommendations are evaluated with `currentIndex` 0: `0 + 30 <= 36`, so they are skipped;
   - page 2 starts recommendations at index 22, so entries `0..21` never appear.

   With the default config (custom index 0, recommendations index 2, players off) this happens as soon as a server has more than 36 custom skins
   and the count is not a multiple of 36. (A multiple of 36 triggers Quirk 2 instead.) A faithful port must decide between reproducing this and
   fixing it (`currentIndex += sourceTotal` after step 4.6). Record the choice.
2. **A page that is filled exactly by one source.** If source A ends exactly at the page boundary and source B follows, B is asked for
   `getGUISkins(0, 0)`:
   - **file storage** has a bug and returns **1** entry for `limit 0` (it adds before checking `size >= limit`, `FileAdapter.java:700-706`), so 37 entries arrive.
     `SharedGUI` logs `SkinsGUI: Skin count is more than 36, skipping...` and drops the last one; `hasNext` is true.
   - **MySQL/PostgreSQL** omit `LIMIT` when `limit <= 0` and return **all** rows (`MySQLAdapter.java:719-721`). Since `all == total`, `hasNext` is
     **false**: the "Next" arrow is missing, and B is unreachable on that page set.
   - recommendations return 0 → `hasNext` true (correct).
3. **Dropped history and favourite entries** (skin data deleted) shorten the page, but `hasNext` compares the *post-filter* count with the total,
   so a page can show fewer than 36 heads **and** a "Next" arrow, or the last page can have a spurious "Next" that leads to an empty page.
4. `gui.custom.onlyShowList` with an **empty** list: the file adapter shows **nothing**; SQL adapters skip the `IN` filter and show **everything**.
5. A recommendation feed with duplicate `skinId`s makes `Collectors.toMap` throw `IllegalStateException`, inside the scheduled task (not caught
   by its `IOException | DataRequestException` handler) or during the startup file load, which aborts plugin startup.
6. `InventoryDragEvent` is not cancelled. A drag that spreads cursor items across GUI slots is not blocked by SR. In practice the cursor is
   usually empty because all clicks are cancelled. Closing the GUI needs no cleanup.
7. The click listener uses `ignoreCancelled = true`: if another plugin cancels the click first, SR neither handles nor cancels it.
8. Names and lore are legacy `§` strings, so they render **italic** in vanilla (custom names and lore are italic by default) unless the
   legacy string starts with a colour reset that CraftBukkit maps to `italic:false`. Bukkit's legacy conversion of display names wraps them with
   `italic:false` only in some versions. The exact look is version-dependent; I could not verify it from this repository.
9. Clicking a skin closes the inventory **before** the async `/skin set` has run. A failure (permission, cooldown, MineSkin error) appears only in chat.
10. The SHIFT_LEFT favourite toggle does not check `skinsrestorer.command.favourite`, `canSetSkin` or cooldowns, so a player can favourite a
    locked skin from the GUI. The FAVOURITES page itself is empty without the permission.
11. Favourites added from the GUI have no limit message: past `commands.maxFavouriteLength` the oldest ones are trimmed silently (`trimPlayerFavourites`).
12. `isFavourite` is evaluated once per page render; the glow and lore are only refreshed by the `OpenPage` that follows the toggle.
13. The per-skin permission check in the GUI uses the identifier, which differs from what a player types (07 §10 item 5). For player skins the
    command executed is `/skin set "<uuid>"`; whether that resolves to the stored player skin is up to the storage layer's input parsing (06 and the storage spec).
14. The recommendations order is reshuffled on every fetch (every ~6 h) and on every restart (file load). Page contents move between pages over time.
15. Building inventories and items off the main thread (`createGUI` on the async/command thread) is tolerated by Bukkit. Only `openInventory` is
    scheduled to the player's thread.
16. `PropertyUtils.getSkinTextureHash` only strips the `textures.minecraft.net` URL prefix. A property whose `SKIN.url` is on another host produces a "hash"
    that is a full URL, and `SkullUtil` then builds `https://textures.minecraft.net/texture/https://…`, so the head shows the default skin.
17. In proxy mode the GUI data comes from the proxy's storage, but favourites and history are also written there. Backends that do not share the
    database see different data.

---

## 10. Called from / calls into

| From / to | Function and arguments | Spec |
|---|---|---|
| `/skins` (`GUICommand`), `/skin menu|gui` | `guiStorage.getGUIPage(player, 0, SELECT)`, `sharedGUI.createGUIPage`, `platformAdapter.openGUI` | 06 (registration, Cloud) |
| `StorageAdapter` | `getTotalCustomSkins()`, `getCustomGUISkins(offset, limit)`, `getTotalPlayerSkins()`, `getPlayerGUISkins(offset, limit)` | storage/API/config spec |
| `PlayerStorageImpl` | `getHistoryCount(uuid)`, `getHistoryEntries(uuid, skip, limit)`, `getFavouriteCount(uuid)`, `getFavouriteEntries(uuid, skip, limit)`, `getFavouriteData(uuid, id)`, `addFavourite(uuid, FavouriteData.of(epochSecond, id))`, `removeFavourite(uuid, id)` | storage/API/config spec |
| `SkinStorageImpl` | `getSkinDataByIdentifier(id)`, `resolveSkinName(id)`; the `sr-recommendation-` input handling in `findOrCreateSkinData` | storage/API/config spec |
| `RecommendationsState` / `RecommendationsService` | `scheduleRecommendations()` at start; `getRecommendationsCount()`, `getRecommendationsOffset(o, l)`, `getRecommendation(id)`; HttpClient `execute(uri, null, JSON, userAgent, GET, {}, 20000)` | storage/API/config spec (connections) |
| `SkinPermissionManager.canSetSkin(player, identifier)` | Per-entry lock check | 07 §2.7 |
| `SkinsRestorerLocale.getMessageRequired(player, SKINSMENU_*, …)` | All GUI text | 07 §4, §7 |
| `SRHelpers.formatEpochSeconds(settings, ts, player.getLocale())` | History and favourite lore | 07 §4.5 |
| `SRCommandManager.execute(player, "skin clear" / "skin set \"<id>\"" / "skins")` | GUI actions, menu shortcut | 06 |
| `SRPlatformAdapter.openGUI`, `runAsync`, `runSyncToPlayer`; `SRServerPlayer.closeInventory`, `sendToMessageChannel` | Platform | 09 §8 |
| `SRProxyPluginMessage.GUIActionListChannelPayload`, `SRServerPluginMessage.GUIPageChannelPayload` | Proxy wire format | 09 §4 |
| `MetricsCounter.increment(SKIN_GUI)` | bStats | 09 §1 |
| `SkullUtil.setSkull` | Also used by `/skull` | 09 §6 |
