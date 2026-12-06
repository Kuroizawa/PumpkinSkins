# 07 — Subjects, permissions and messages (SkinsRestorer 15.12.7-SNAPSHOT, commit 162ed40)

Behavioural specification of `shared/subjects/**` (command senders and players, the permission model,
the message and locale system) and the Bukkit implementation of those interfaces. This file also holds
the **complete English message catalogue** (§7).

Paths: `sh/` = `shared/src/main/java/net/skinsrestorer/shared/`, `bk/` = `bukkit/src/main/java/net/skinsrestorer/bukkit/`,
`loc/` = `shared/src/main/resources/locales/`. Short citations like `Message.java:84` refer to the
file of that name in these trees: `sh/subjects/messages/`, `sh/subjects/permissions/`, `sh/subjects/`
or `bk/wrapper/`.

---

## 1. Subject abstractions

### 1.1 Interfaces

| Type | Methods | Source |
|---|---|---|
| `SRForeign` | `Locale getLocale()`. Anything a message can be translated *for*. | `SRForeign.java:22-24` |
| `SRCommandSender extends SRForeign` | `<S> S getAs(Class<S>)` (unwrap to the platform object); `void sendMessage(ComponentString json)`; `default sendMessage(Message key)` = `sendMessage(key, TagResolver.empty())`; `void sendMessage(Message key, TagResolver... resolvers)`; `boolean hasPermission(Permission)`; `default hasPermission(PermissionRegistry r)` = `hasPermission(r.getPermission())` | `SRCommandSender.java:27-47` |
| `SRPlayer extends SRCommandSender` | `UUID getUniqueId()`, `String getName()`, `boolean canSee(SRPlayer other)` | `SRPlayer.java:22-28` |
| `SRServerPlayer extends SRPlayer` | `void closeInventory()`; `sendToMessageChannel(SRProxyPluginMessage)` (encodes with `SRProxyPluginMessage.CODEC`) → `sendToMessageChannel(byte[])` | `SRServerPlayer.java:23-35` |
| `SRProxyPlayer extends SRPlayer` | `Optional<String> getCurrentServer()`; `sendToMessageChannel(SRServerPluginMessage)` → `byte[]` | `SRProxyPlayer.java:25-37` |
| `SRSubjectWrapper<C,P,S>` | `commandSender(C)`, `player(P)`, `unwrap(SRCommandSender)` — the platform's converter | `SRSubjectWrapper.java:20-26` |

`AbstractSRCommandSender` (`AbstractSRCommandSender.java:32-52`) is the base for all platform senders:

- `getLocale()` returns config `messages.consoleLocale` (`MessageConfig.CONSOLE_LOCALE`) (`:37-40`). So
  **every non-player sender (console, command block, RCON) uses the console locale.** Players override it (§1.2).
- `sendMessage(Message key, TagResolver... resolvers)` (`:42-51`):
  1. `translated = locale.getMessageOptional(this, key, resolvers)` (§4.3).
  2. If empty (the locale string is `""`), send **nothing** and return.
  3. Else `sendMessage(translated)` (the platform's JSON send).

### 1.2 Bukkit implementation

`WrapperBukkit` (`WrapperBukkit.java:32-56`):
- `commandSender(CommandSender s)`: if `s instanceof Player` → `player(s)`; else a `WrapperCommandSender` (`:38-45`).
- `player(Player p)`: a `WrapperPlayer` (`:47-50`). A new wrapper object is made on every call; wrappers hold no state.
- `unwrap(sender)` = `sender.getAs(CommandSender.class)` (`:52-55`).

`WrapperCommandSender` (`WrapperCommandSender.java:31-58`):
- `sendMessage(ComponentString json)` (`:41-52`): `BaseComponent[] msg = BukkitComponentHelper.deserialize(json)`
  (JSON → "compatibility" JSON → BungeeCord chat components, `BukkitComponentHelper.java:32-34`), then
  `sender.spigot().sendMessage(msg)`. **If the sender is a `BlockCommandSender` (command block) the send
  is scheduled with `adapter.runSync(...)`**, because Bukkit requires command-block output on the main thread; any
  other sender is sent immediately on the calling thread (commands run on the ForkJoin pool, see 06 §2.1).
- `hasPermission(Permission p)` = `p.checkPermission(node -> Tristate.fromBoolean(sender.hasPermission(node)))` (`:54-57`).
  Bukkit's `hasPermission` is boolean, so the predicate never returns `UNDEFINED`. The group-fallback logic in
  §2.2 is therefore **never reached on Bukkit**; Bukkit's own permission defaults (§2.5) decide.

`WrapperPlayer extends WrapperCommandSender implements SRServerPlayer` (`WrapperPlayer.java:32-74`):
- `getLocale()` (`:36-48`):
  1. If `messages.perIssuerLocale` (`MessageConfig.PER_ISSUER_LOCALE`, default `true`) is **false** → return `messages.locale`.
  2. Else `LocaleParser.parseLocale(player.getLocale())` (client locale string, e.g. `"de_de"`); if it is empty → `messages.locale`.
  3. `NoSuchMethodError` (very old servers) → `messages.locale`.
- `getUniqueId()`, `getName()` delegate to the player. `canSee(other)` = `player.canSee(other.getAs(Player.class))` (`:60-63`).
- `closeInventory()` → `player.closeInventory()` (`:66-68`); note that this is called from whatever thread calls it.
- `sendToMessageChannel(byte[])` → `player.sendPluginMessage(plugin, "sr:messagechannel", data)` (`:70-73`, channel
  constant `SRHelpers.MESSAGE_CHANNEL`; wire format in 09 §4).

Other platforms (for reference): Velocity maps its native tristate `TRUE/FALSE/UNDEFINED` 1:1
(`velocity/.../wrapper/WrapperCommandSender.java:43-49`). BungeeCord returns `TRUE` if granted, otherwise
`UNDEFINED` when `commands.forceDefaultPermissions` is true, else `FALSE` (`bungee/.../wrapper/WrapperCommandSender.java:44-53`).

### 1.3 `LocaleParser`

`sh/utils/LocaleParser.java`:
- `parseLocale(String s)` (`:24-37`): `null` → empty. Split on `"_"`: 1 part → `Locale.of(p0)`; 2 parts →
  `Locale.of(p0, p1)`; otherwise empty. Java `Locale` normalises the language to lower case and the country to
  upper case, so client `"en_us"` becomes `en_US`, and file `zh_cn` becomes `zh_CN`. **A Rust port must
  normalise the same way (language lower, region upper)**, or no locale with a country will ever match.
- `parseLocaleStrict(String s)` (`:39-48`): same, but throws `IllegalArgumentException("Invalid locale: %s")` for 3+ parts.
- Config locales (`messages.locale`, `messages.consoleLocale`) are parsed with `parseLocale`; an
  unparsable value converts to `null`, and ConfigMe then uses the default (`LocaleProperty.java:38`; defaults
  `Locale.ENGLISH`, `MessageConfig.java:35,42`). A value is written back with `Locale.toString()` (`en`, `de_DE`).

---

## 2. Permission model

### 2.1 Types

- `Permission` (`Permission.java:27-67`): a value object holding `permissionString`. Equality is by string (`@EqualsAndHashCode`).
- `Tristate` (`sh/utils/Tristate.java:20-32`): `FALSE`, `TRUE`, `UNDEFINED`; `fromBoolean(b)`; `asBoolean()` is `this == TRUE`.
- `PermissionRegistry` (`PermissionRegistry.java:24-73`): enum of every fixed node with its description message.
- `PermissionGroup` (`PermissionGroup.java:28-119`): `PLAYER` and `ADMIN` groups, each with a base node, a wildcard node,
  a description, parent groups and member permissions.
- Per-skin nodes: `PermissionRegistry.forSkin(name)` = `Permission.of("skinsrestorer.skin.%s".formatted(name))` (`PermissionRegistry.java:70-72`).

### 2.2 `Permission.checkPermission(predicate)` (`Permission.java:33-58`)

`predicate(node) -> Tristate` is the platform lookup.

1. `t = predicate(this.permissionString)`. If `t != UNDEFINED` → return `t == TRUE` (an explicit grant or deny always wins).
2. For each `group` in `PermissionGroup.getGrantedBy(this)` (all groups whose member list, or any parent's
   member list, contains this permission; returned as a **`HashSet`**, so iteration order is unspecified, `PermissionGroup.java:92-102`):
   1. If `group == DEFAULT_GROUP` (= `PLAYER`) → return **true**.
   2. `g = predicate(group.basePermission)`; if not `UNDEFINED` → return `g == TRUE`.
   3. `w = predicate(group.wildcard)`; if not `UNDEFINED` → return `w == TRUE`.
3. Return false.

`isInDefaultGroup()` = `getGrantedBy(this).contains(PLAYER)` (`:64-66`); it is used only by the NeoForge platform to
register default-true nodes.

`PermissionGroup.hasPermission(p)` (`PermissionGroup.java:104-118`): true if `p` equals one of the group's
`permissions` entries, or recursively if any parent group has it. So `ADMIN` "has" every `PLAYER` permission.

### 2.3 Permission node catalogue (`PermissionRegistry.java:25-60`)

"Group" = which `PermissionGroup` lists the node (`PermissionGroup.java:29-69`). "Bukkit default" = the effective
default for a player without a permissions plugin (§2.5).

| Enum | Node | Description key → English text | Group | Bukkit default |
|---|---|---|---|---|
| `SKIN` | `skinsrestorer.command` | `PERMISSION_COMMAND` → "Use the main /skin commands." | PLAYER | everyone |
| `SR` | `skinsrestorer.admincommand` | `PERMISSION_ADMINCOMMAND` → "Use the main /sr commands." | ADMIN | op |
| `SKULL` | `skinsrestorer.command.skull` | `PERMISSION_COMMAND` → "Use the main /skin commands." (**sic**, not `PERMISSION_ADMINCOMMAND_SKULL`) | *none* | op |
| `SKINS` | `skinsrestorer.command.gui` | `PERMISSION_COMMAND_GUI` → "Open the skins GUI." | PLAYER | everyone |
| `SKIN_SET` | `skinsrestorer.command.set` | `PERMISSION_COMMAND_SET` → "Change your skin." | PLAYER | everyone |
| `SKIN_SET_OTHER` | `skinsrestorer.command.set.other` | `PERMISSION_COMMAND_SET_OTHER` → "Set another player's skin." | ADMIN | op |
| `SKIN_SET_URL` | `skinsrestorer.command.set.url` | `PERMISSION_COMMAND_SET_URL` → "Change your skin with a URL." | PLAYER | everyone |
| `SKIN_CLEAR` | `skinsrestorer.command.clear` | `PERMISSION_COMMAND_CLEAR` → "Clear your skin." | PLAYER | everyone |
| `SKIN_CLEAR_OTHER` | `skinsrestorer.command.clear.other` | `PERMISSION_COMMAND_CLEAR_OTHER` → "Clear another player's skin." | ADMIN | op |
| `SKIN_RANDOM` | `skinsrestorer.command.random` | `PERMISSION_COMMAND_RANDOM` → "Set a random skin." | PLAYER | everyone |
| `SKIN_RANDOM_OTHER` | `skinsrestorer.command.random.other` | `PERMISSION_COMMAND_RANDOM_OTHER` → "Set a random skin for another player." | ADMIN | op |
| `SKIN_SEARCH` | `skinsrestorer.command.search` | `PERMISSION_COMMAND_SEARCH` → "Search for skins." | PLAYER | everyone |
| `SKIN_EDIT` | `skinsrestorer.command.edit` | `PERMISSION_COMMAND_EDIT` → "Edit your skin." | PLAYER | everyone |
| `SKIN_UPDATE` | `skinsrestorer.command.update` | `PERMISSION_COMMAND_UPDATE` → "Update your skin." | PLAYER | everyone |
| `SKIN_UPDATE_OTHER` | `skinsrestorer.command.update.other` | `PERMISSION_COMMAND_UPDATE_OTHER` → "Update another player's skin." | ADMIN | op |
| `SKIN_UNDO` | `skinsrestorer.command.undo` | `PERMISSION_COMMAND_UNDO` → "Restore your previous skin." | PLAYER | everyone |
| `SKIN_UNDO_OTHER` | `skinsrestorer.command.undo.other` | `PERMISSION_COMMAND_UNDO_OTHER` → "Restore another player's previous skin." | ADMIN | op |
| `SKIN_FAVOURITE` | `skinsrestorer.command.favourite` | `PERMISSION_COMMAND_FAVOURITE` → "Add a skin to your favourites." | PLAYER | everyone |
| `SKIN_FAVOURITE_OTHER` | `skinsrestorer.command.favourite.other` | `PERMISSION_COMMAND_FAVOURITE_OTHER` → "Add a skin to another player's favourites." | ADMIN | op |
| `SKULL_GET` | `skinsrestorer.admincommand.skull.get` | `PERMISSION_ADMINCOMMAND_SKULL_GET` → "Get a skull." | ADMIN | op |
| `SKULL_GET_OTHER` | `skinsrestorer.admincommand.skull.get.other` | `PERMISSION_ADMINCOMMAND_SKULL_GET_OTHER` → "Give another player a skull." | ADMIN | op |
| `SKULL_GET_URL` | `skinsrestorer.admincommand.skull.get.url` | `PERMISSION_ADMINCOMMAND_SKULL_GET_URL` → "Get a skull from a URL." | ADMIN | op |
| `SKULL_RANDOM` | `skinsrestorer.admincommand.skull.random` | `PERMISSION_ADMINCOMMAND_SKULL_RANDOM` → "Get a random skull." | ADMIN | op |
| `SKULL_RANDOM_OTHER` | `skinsrestorer.admincommand.skull.random.other` | `PERMISSION_ADMINCOMMAND_SKULL_RANDOM_OTHER` → "Give another player a random skull." | ADMIN | op |
| `SR_RELOAD` | `skinsrestorer.admincommand.reload` | `PERMISSION_ADMINCOMMAND_RELOAD` → "Use /sr reload." | *none* | op |
| `SR_STATUS` | `skinsrestorer.admincommand.status` | `PERMISSION_ADMINCOMMAND_STATUS` → "Use /sr status." | ADMIN | op |
| `SR_DROP` | `skinsrestorer.admincommand.drop` | `PERMISSION_ADMINCOMMAND_DROP` → "Remove player or skin data." | ADMIN | op |
| `SR_INFO` | `skinsrestorer.admincommand.info` | `PERMISSION_ADMINCOMMAND_INFO` → "View information about a player or skin." | ADMIN | op |
| `SR_APPLY_SKIN` | `skinsrestorer.admincommand.applyskin` | `PERMISSION_ADMINCOMMAND_APPLYSKIN` → "Reapply another player's skin." | ADMIN | op |
| `SR_CREATE_CUSTOM` | `skinsrestorer.admincommand.createcustom` | `PERMISSION_ADMINCOMMAND_CREATECUSTOM` → "Create a custom global skin from a URL." | ADMIN | op |
| `SR_PURGE_OLD_DATA` | `skinsrestorer.admincommand.purgeolddata` | `PERMISSION_ADMINCOMMAND_PURGEOLDDATA` → "Remove old skin data." | *none* | op |
| `SR_DUMP` | `skinsrestorer.admincommand.dump` | `PERMISSION_ADMINCOMMAND_DUMP` → "Upload server information with /sr dump." | *none* | op |
| `BYPASS_COOLDOWN` | `skinsrestorer.bypasscooldown` | `PERMISSION_BYPASSCOOLDOWN` → "Bypass the command cooldown in the configuration." | ADMIN | op |
| `BYPASS_DISABLED` | `skinsrestorer.bypassdisabled` | `PERMISSION_BYPASSDISABLED` → "Use skins that the configuration disables." | ADMIN | op |
| `OWN_SKIN` | `skinsrestorer.ownskin` | `PERMISSION_OWNSKIN` → "Set your own skin." | *none* | op |

Dynamic: `skinsrestorer.skin.<input lower-cased with Locale.ROOT>`. It is not registered and has no default, so on Bukkit only ops have it.

### 2.4 Groups (`PermissionGroup.java:29-72`)

| Group | Base node | Wildcard node | Description key → text | Parents | Members (in declaration order) |
|---|---|---|---|---|---|
| `PLAYER` (= `DEFAULT_GROUP`, `:72`) | `skinsrestorer.player` | `skinsrestorer.command.*` | `PERMISSION_PLAYER_WILDCARD` → "Wildcard permission for players" | — | `SKIN, SKIN_SET, SKIN_SET_URL, SKIN_CLEAR, SKIN_UNDO, SKIN_FAVOURITE, SKIN_RANDOM, SKIN_UPDATE, SKIN_SEARCH, SKIN_EDIT, SKINS` |
| `ADMIN` | `skinsrestorer.admin` | `skinsrestorer.admincommand.*` | `PERMISSION_ADMIN_WILDCARD` → "Wildcard permission for admins" | `PLAYER` | `SR, SKIN_SET_OTHER, SKIN_CLEAR_OTHER, SKIN_UNDO_OTHER, SKIN_FAVOURITE_OTHER, SKIN_RANDOM_OTHER, SKIN_UPDATE_OTHER, SR_STATUS, SR_DROP, SR_INFO, SR_APPLY_SKIN, SR_CREATE_CUSTOM, SKULL_GET, SKULL_GET_OTHER, SKULL_GET_URL, SKULL_RANDOM, SKULL_RANDOM_OTHER, BYPASS_COOLDOWN, BYPASS_DISABLED` |

The "wildcards" are ordinary node names that contain `*`. They work only because they are registered with
children (§2.5) or by the group fallback (§2.2). They are **not** pattern matches.

### 2.5 Bukkit registration (`bk/SRBukkitInit.java:241-279`)

Runs at startup (`initPermissions`):
1. For every `PermissionRegistry` value in declaration order: register `new org.bukkit.permissions.Permission(node, description)`.
   The description is the message rendered for `locale.getDefaultForeign()` (= `messages.locale`), converted
   to legacy `§` text (`:243-248`). **Bukkit's two-arg constructor gives `PermissionDefault.OP`.**
2. For each group (`PLAYER`, then `ADMIN`): `children` = every member node (value `true`), plus recursively
   every parent group's member nodes (`mergePermissions`, `:271-279`; the parent's *base* node is not added).
   The default is `TRUE` for `PLAYER` and `OP` for `ADMIN` (`:254`). Both the base node and the wildcard node are registered with
   these children and this default (`:256-257`).
3. `addPermission` skips any node that is already registered, for example by another plugin or a `plugin.yml` (`:261-269`).

Effective result: every player has `skinsrestorer.player` and `skinsrestorer.command.*` (default TRUE), so they
inherit all PLAYER members. Ops have everything registered. `skinsrestorer.command.skull`, `skinsrestorer.ownskin`,
`skinsrestorer.admincommand.reload`, `…purgeolddata` and `…dump` belong to **no group**, so only ops or explicit
grants have them.

### 2.6 `commands.forceDefaultPermissions`

`CommandConfig.FORCE_DEFAULT_PERMISSIONS` = `commands.forceDefaultPermissions`, default `true` (`sh/config/CommandConfig.java:40`).
At config load (`sh/plugin/SRPlugin.java:179-186`): if true and `adapter.supportsDefaultPermissions()` (Bukkit: true) → set
to false and log debug `Disabling enforcing default permissions`; otherwise log info
`Enforcing default permissions plugin-side due to platform limitations.`. It only has an effect on BungeeCord
(§1.2). **Port note:** Pumpkin has a native permission registry with defaults, so register nodes with their defaults
(PLAYER members → allowed for everyone; ADMIN members and the "none" nodes → op) instead of copying the Tristate fallback.

### 2.7 Per-skin permissions and skin gating — `SkinPermissionManager.canSetSkin(sender, skinInput)` (`SkinPermissionManager.java:36-60`)

Returns `Optional<Message>`: empty = allowed, otherwise the error message to send. Checks run in this order:

1. **Per-skin permission**, only if `isPerSkinPermissions()` (`:62-68`): `commands.perSkinPermissions` (default `false`,
   `CommandConfig.java:88`) **and** `commands.perSkinPermissionsConsent` (default `""`, `:80`) `equalsIgnoreCase`
   `"I will follow the rules"` (`CommandConfig.CONSENT_MESSAGE`, `:72`). If enabled, the check **fails** when
   - the sender does not have `skinsrestorer.skin.<skinInput.toLowerCase(Locale.ROOT)>`, **and**
   - NOT (the sender has `skinsrestorer.ownskin` **and** is an `SRPlayer` **and** `skinInput.equalsIgnoreCase(player.getName())`).

   It fails with `PLAYER_HAS_NO_PERMISSION_SKIN` (`:37-43`).
2. **Disabled skins**: if `commands.disabledSkins.enabled` (default `false`) and `commands.disabledSkins.list` (default
   `["steve","owner"]`) contains `skinInput` ignoring case (`:70-73`), and the sender lacks
   `skinsrestorer.bypassdisabled`, the check fails with `ERROR_SKIN_DISABLED` (`:45-47`).
3. **URL input**: if `ValidationUtil.validSkinUrl(skinInput)` (storage/API spec):
   1. no `skinsrestorer.command.set.url` → `PLAYER_HAS_NO_PERMISSION_URL` (`:50-52`);
   2. if `commands.restrictSkinUrls.enabled` (default `false`) and no entry of `commands.restrictSkinUrls.list` is a
      **string prefix** of the URL (`url.startsWith(entry)`, `:75-80`) → `ERROR_SKINURL_DISALLOWED`. Default list:
      `https://i.imgur.com`, `http://i.imgur.com`, `https://storage.googleapis.com`, `http://storage.googleapis.com`,
      `https://cdn.discordapp.com`, `http://cdn.discordapp.com`, `https://textures.minecraft.net`, `http://textures.minecraft.net`
      (`CommandConfig.java:60-69`).
4. Return empty.

Startup normalisation (`SRPlugin.java:169-190`):
- `disabledSkins.enabled` with an empty list → warning `[Config] No DisabledSkins configured! Disabling DisabledSkins.` and the option is turned off.
- `restrictSkinUrls.enabled` with an empty list → warning `[Config] No RestrictSkinUrls configured! Disabling RestrictSkinUrls.` and the option is turned off.
- `perSkinPermissions` without a matching consent → warning `You must agree to the rules at 'commands.perSkinPermissionsConsent' in the config to use per skin permissions.`
  (the option stays on but is ignored at runtime by `isPerSkinPermissions`).

Callers: `SkinCommand.java:558` (every skin set/random/URL path), `SkullCommand.java:211`, and the GUI (`GUIUtils.java:75`,
where it gets the skin **identifier**, see 08 §4).

### 2.8 `/sr docs permissions` output (`sh/commands/SRCommand.java:149-167`)

Needs `skinsrestorer.admincommand`. For each registry node it sends a plain-text line `` | `<node>` | <description plain> | ``.
For each group it sends `` | `<base>` / `<wildcard>` | <description> | <comma-joined `node` list: parent base nodes first, then members> | ``.
The descriptions are rendered in the sender's locale.

---

## 3. `Message` enum (`Message.java:26-236`)

- 190 constants, `Message.java:29-218` (§7 lists all of them).
- Locale key: `"skinsrestorer." + name().toLowerCase(Locale.ROOT)` (`:220`), e.g. `SUCCESS_SKIN_CHANGE` → `skinsrestorer.success_skin_change`.
- Optional `parent` (`:221`, constructor `Message(Message parent)`). The parent chain decides wrapping (§4.3). Three chains exist:
  - `X(SUCCESS_GENERIC)` → `SUCCESS_GENERIC(PREFIX_FORMAT)` → `PREFIX_FORMAT` (no parent)
  - `X(ERROR_GENERIC)` → `ERROR_GENERIC(PREFIX_FORMAT)` → `PREFIX_FORMAT`
  - `X(PREFIX_FORMAT)` directly
  - constants without a parent are sent as they are, with no prefix.
- `fromKey(String key)` searches linearly by key (`:227-235`).

---

## 4. Rendering pipeline

### 4.1 Value types

- `ComponentString(String jsonString)` (`ComponentString.java:29-31`): an Adventure component serialised as **modern Gson JSON**
  (`GsonComponentSerializer.gson()`). It is the cross-platform currency for all text (chat, item names, lore, titles).
  On the wire (proxy messages) it is a plain string (`STRING_CODEC`).
- `ComponentHelper` (`ComponentHelper.java:38-110`) conversions:
  - `parseMiniMessageToJsonString(mm, resolvers)` = MiniMessage → JSON (`:51-53`)
  - `convertJsonToLegacy(json)` = JSON → `LegacyComponentSerializer.legacySection()` (`§` codes, **no hex**: hex colours are downsampled) (`:56-58`)
  - `convertJsonToCompatibilityJson(json)` = re-serialise with `JSONOptions.compatibility()` (older-client JSON) (`:60-63`)
  - `convertComponentToJson`, `convertJsonToComponent`, `convertComponentToPlain` / `convertJsonToPlain` (plain text, tags removed), `convertPlainToJson(text)` (literal text component) (`:65-83`)
  - `commandSenderToAudience(sender)`: an Adventure `Audience` whose `sendMessage(Component)` calls `sender.sendMessage(json)` (`:85-92`); Cloud's exception handler uses it.
- `BukkitComponentHelper.toLegacy(json)` (`bk/wrapper/BukkitComponentHelper.java:36-48`): a `§` legacy serializer **with hex
  colours in the `§x§R§R§G§G§B§B` format** if `Material.NETHERITE_PICKAXE` exists (1.16+). It is used for GUI titles, item names
  and lore (08 §5).

### 4.2 Placeholder syntax

Locale strings are **MiniMessage** (Adventure). Standard tags appear in the catalogue: colours (`<yellow>`, `<dark_green>`, …,
closed or left open), `<bold>`, `<u>`/`<underlined>`, `<newline>`, `<hover:show_text:'…'>`, `<click:run_command:…>`,
`<click:open_url:'…'>`. Plugin placeholders are MiniMessage tags too, for example `<name>`, supplied as `TagResolver`s at the call site.
There are three kinds:
- `Placeholder.unparsed(name, String)`: inserted as literal text (safe).
- `Placeholder.parsed(name, String)`: the value is itself parsed as MiniMessage (so `<red>` inside a value is interpreted).
  Used for: `time` (cooldown), `timestamp`, `expires`, `page_number`, `platform`, `version`, history `time` (`GUIStorage.java:168`), etc.
- `Placeholder.component(name, Component)`: an already-built component (`skin`, `skin_head`, `message`).

An unknown or unresolved tag such as `<foo>` stays as literal text `<foo>` (MiniMessage behaviour). **Legacy `&`/`§` codes are
not interpreted** in locale strings; MiniMessage only.

`<skin_head>`: a player-head *object component* (`Component.object(ObjectContents.playerHead().profileProperty(textures, value, signature))`,
a chat sprite; object text components were added in Minecraft 1.21.9, so older clients cannot show it). It is replaced with `Component.empty()` unless `advanced.playerHeadChatObjects` is true (default
**false**) (`sh/config/AdvancedConfig.java:62-70`). Call sites: `SkinCommand.java:189,304,350,418,452,492,500,535`, `SkullCommand.java:189`.

### 4.3 `SkinsRestorerLocale.getMessageInternal(foreign, key, resolver)` (`SkinsRestorerLocale.java:71-92`)

1. `message = localeManager.getMessage(foreign.getLocale(), key)` (§5.3).
2. `null` → throw `IllegalStateException("Message %s not found")`. This cannot happen after `verifyValid` (§5.1).
3. `""` → return **empty** (the message is suppressed). An admin can silence any message by setting it to `""` in a custom locale file.
4. `component = MiniMessage.deserialize(message, resolver)`.
5. `parent = key.getParent()`. If `parent != null` **and** (`parent != PREFIX_FORMAT` **or** `messages.disablePrefix` is false)
   → recurse with `getMessageInternal(foreign, parent, TagResolver.resolver(resolver, Placeholder.component("message", component)))`.
   So the child is inserted as `<message>` into the parent template, the **original resolvers are passed on** (a parent template can
   use the child's placeholders), and the parent's colour context styles the child (e.g. `ERROR_GENERIC`
   `<dark_red>Error<dark_gray>: <red><message>` makes an uncoloured child text red).
6. Otherwise return the component.

With `messages.disablePrefix: true` (`MessageConfig.java:44`, default false): `PREFIX_FORMAT` is skipped. The
`SUCCESS_GENERIC`/`ERROR_GENERIC` wrappers are still applied. The messages whose parent is `PREFIX_FORMAT` directly
(e.g. `PLAYER_HAS_NO_PERMISSION_SKIN`, which contains its own `Error:` text) are sent bare.

Worked example: `SUCCESS_SKIN_CHANGE` with `skin_head` empty →
`Your skin changed. <white><skin_head></white>` → inside `<dark_green><message>` → inside
`<yellow>[<dark_green>SkinsRestorer</dark_green>] <message>` = yellow `[`, dark-green `SkinsRestorer`, yellow `] `, then dark-green `Your skin changed. `.

Public entry points:
- `getMessageRequired(foreign, key, resolvers...)` → JSON. If the result is empty it returns the JSON of `Component.empty()` (`:53-56`). Used for GUI items, help, descriptions.
- `getMessageOptional(foreign, key, resolvers...)` → `Optional<ComponentString>` (`:66-69`). Used by `sendMessage`.
- `getEnglishForeign()` (always `Locale.ENGLISH`, `:37`) is used for Bukkit command descriptions (`SRCommandManager.java:206-210`).
  `getDefaultForeign()` (= `messages.locale`, `:43`) is used for Bukkit permission descriptions (§2.5).

### 4.4 Exceptions → messages

- `ComponentHelper.sendException(t, sender, locale, logger)` (`ComponentHelper.java:94-106`): if `t` is a `TranslatableException` →
  its own message for that sender; otherwise log warning `An unexpected error occurred while executing a command` (with the stack trace) and send
  `ERROR_GENERIC` with `Placeholder.unparsed("message", rootCause.getMessage())`. If the message is present, it is sent.
- `TranslatableException` (`sh/exception/TranslatableException.java:27`): `getMessageOptional(foreign, locale)`.
  `MineSkinExceptionShared(Message, TagResolver...)` implements it (`sh/exception/MineSkinExceptionShared.java:38-57`). It is thrown with
  `ERROR_MS_API_FAILED` (`:107,177`), `ERROR_MS_FULL` (MineSkin error code `no_account_available`, `:155`), `ERROR_MS_API_KEY_INVALID`
  (`invalid_api_key`, `:170`) and `ERROR_INVALID_URLSKIN` (any other error code, `:172`) (`sh/connections/MineSkinAPIImpl.java`).
- `SRMessageException(Function<SkinsRestorerLocale, ComponentString>)` (`sh/commands/library/SRMessageException.java:29`): thrown by the
  argument parsers. Cloud's handler renders it (`SRCommandManager.java:145-146`; see 06).

### 4.5 Duration and date formatting

`SRHelpers.durationFormat(locale, sender, Duration d)` (`sh/utils/SRHelpers.java:252-285`), used for `<time>` in `SKIN_COOLDOWN`:
1. If `d` is negative, zero, or has 0 whole seconds → `d = 1 s`.
2. Parts: `days = toDaysPart`, `hours = toHoursPart`, `minutes = toMinutesPart`, `seconds = toSecondsPart`.
3. For each of days/hours/minutes that is `> 0`: append `<n>` + plain(`DURATION_DAY` if n==1 else `DURATION_DAYS`, etc.) + `" "`.
4. Seconds: appended if `> 0` **or nothing was appended yet**.
5. `trim()`. English: `1 minute 5 seconds`, `2 days 3 seconds`, `1 second`. The unit strings begin with a space (`" day"`), so the
   number and the unit are separated by that space.

`SRHelpers.formatEpochSeconds(settings, epochSeconds, locale)` (`:234-241`) = `new SimpleDateFormat(messages.dateFormat, locale).format(epochSeconds*1000)`,
with `messages.dateFormat` default `"dd MMMM yyyy"` (`MessageConfig.java:54`) in the server's default time zone. The `locale` is the
**viewer's** locale (`sender.getLocale()` / `player.getLocale()`), so month names are localised. **Port note:** Rust needs a
Java-`SimpleDateFormat`-compatible pattern subset (`dd`, `MMMM`, `yyyy`, …) and localised month names, or must document a deviation.

---

## 5. Locale loading and selection

### 5.1 `MessageLoader.loadMessages()` (`MessageLoader.java:45-51`)

Runs at startup (`SRPlugin.loadLocales()`, `sh/plugin/SRPlugin.java:197-199`) and on `/sr reload` (`SRCommand.java:136`).

1. **Defaults** (`:53-78`): for each file name in `BuildData.LOCALES` (the `|`-joined list of files in `loc/`, baked in at build time,
   `buildSrc/.../sr.base-logic.gradle.kts:73`):
   1. `locale = getTranslationLocale(file)`: names that start with `locale_` → `parseLocaleStrict(name without "locale_" and ".json")`; **anything else → `Locale.ENGLISH`** (`:140-146`).
   2. Read the JSON object (`TranslationReader.readJsonTranslation`: a flat `{key: string}` read with Gson, values via `getAsString`, `sh/utils/TranslationReader.java:30-39`).
   3. For each entry: `Message.fromKey(key)`. Unknown key: if `locale != ENGLISH` → skip silently; for English → throw
      `IllegalArgumentException("No message enum found for key %s")` (`:60-69`). Otherwise `manager.addMessage(message, locale, value)`.
   4. Debug log `Loaded %d default message strings for locale %s`.
2. **Custom** (`:80-134`):
   1. Create `<dataFolder>/locales/repository` and `<dataFolder>/locales/custom`.
   2. For each bundled file: `writeIfNeeded(<repository>/<file>, content)`, which (re)writes only if the file is missing or its content differs (`SRHelpers.java:301-311`).
      The repository is an **export for admins to copy from; it is never read back.**
   3. For each regular file in `custom/` (no recursion) whose name ends with `.json`: on the first one log info
      `Found custom translations, loading...`; `locale = getTranslationLocale(fileName)`; for each entry: unknown key → warning
      `Skipping unknown message key %s` and skip; else `addMessage` (this overrides the bundled value for that locale). Debug
      `Loaded %d custom message strings for locale %s`.
3. `manager.verifyValid()` (`LocaleManager.java:34-48`): every `Message` must have at least one entry, else
   `IllegalStateException("Message %s not found")`; and every message must have an `ENGLISH` entry, else
   `IllegalStateException("Message %s does not have a default translation")`.

### 5.2 Storage

`LocaleManager` (`LocaleManager.java:25-58`): `EnumMap<Message, HashMap<Locale, String>>`; `BASE_LOCALE = Locale.ENGLISH`;
`addMessage` overwrites. The map is a singleton and **is never cleared**, so on `/sr reload` a key removed from a custom file keeps its old
custom value until restart.

### 5.3 Lookup — `getMessage(locale, key)` (`LocaleManager.java:50-57`)

1. `map.get(Locale.of(locale.language, locale.country))`, i.e. language plus region (script and variant dropped);
2. otherwise `map.get(Locale.of(locale.language))`;
3. otherwise `map.get(ENGLISH)`.

The fallback works **per key**, so a partially translated locale falls back key by key.

### 5.4 Which locale a sender gets

| Sender | Locale | Source |
|---|---|---|
| Console, command block, other non-player | `messages.consoleLocale` (default `en`) | `AbstractSRCommandSender.java:37-40` |
| Player, `messages.perIssuerLocale: true` (default) | client locale (`Player#getLocale`, e.g. `de_de`), parsed; if unparsable → `messages.locale` | `WrapperPlayer.java:36-48` |
| Player, `perIssuerLocale: false` | `messages.locale` (default `en`) | same |
| Permission descriptions (Bukkit registration) | `messages.locale` | `SRBukkitInit.java:245,251` |
| Bukkit command descriptions (`@RootDescription`) | English | `SRCommandManager.java:206-210` |
| Cloud built-in captions (syntax errors etc.) | `SRCommandSender::getLocale` → Cloud's own bundles | `SRCommandManager.java:137-138` (06) |

The client locale is read **each time a message is rendered**, not cached.

---

## 6. Shipped locales (`loc/`, 60 files)

`locale.json` (English, the base, 190 keys) plus 59 translations: `af, ar, ast, az, ba, be, bg, br, bs, ca, cs, cy, da, de, de_AT, de_CH, el,
en_PT (pirate), eo, es, es_AR, et, fa, fi, fil, fo, fr, he, hi, hr, hu, id, it, ja, ka, ko, lol (LOLCAT), lt, lv, nl, no, pl, pt, pt_BR, ro, ru, sk, sl,
sr, sr_Latn, sv, th, tr, tt, uk, vi, zh_cn, zh_hk, zh_tw` (each `locale_<code>.json`).

Coverage at this commit:
- Every translation lacks `skinsrestorer.admincommand_status_summary_version` (so it falls back to English).
- `locale_he.json` also lacks `admincommand_info_player`, `help_sr_create_custom`, `help_sr_purge_old_data`, `help_sr_dump`. `locale_da.json` has 188 keys.
- Some translations contain **empty strings, which suppress the message** for those players (§4.3 step 3):
  `locale_az.json` `help_skull_random`, `locale_id.json` `skin_search_message` and `skin_edit_message` (so `/skin search` and `/skin edit`
  print **nothing** for Indonesian clients), `locale_th.json` `help_skin_set`.
- Parsing notes: `locale_sr_Latn` → `Locale.of("sr","Latn")` (region `LATN`), which never matches a Minecraft client locale.
  `zh_cn`/`zh_hk`/`zh_tw` match the clients' `zh_cn` etc.; `en_PT` matches `en_pt`; `lol` matches `lol_us` via the language fallback; `no` does not match the
  Minecraft client codes `nb_no`/`nn_no` (they fall back to English).

**Port note:** embed all 60 JSON files verbatim (e.g. `include_str!`) and implement §5.1-§5.3. Translations are data and can be copied as-is
(GPL-3.0, like the code).

---

## 7. Complete English catalogue (`loc/locale.json`, 190 keys, in file order = enum order)

"Parent" is the wrapper template (§4.3). "Placeholders" lists the non-standard tags in the text. A placeholder can also be
supplied without appearing in the text, see 06 for each call. "Used at" lists every direct `Message.X` reference in
`shared/`, `bukkit/`, `multiver/` and the proxies (file:line). Keys whose "Used at" is empty are listed in §8.

| # | Enum constant (`Message.java:line`) | Key | Parent | Placeholders | English text (verbatim, `locale.json`) | Used at |
|---|---|---|---|---|---|---|
| 1 | `PREFIX_FORMAT` (:29) | `skinsrestorer.prefix_format` | — | `<message>` | `<yellow>[<dark_green>SkinsRestorer</dark_green>] <message>` | SkinsRestorerLocale.java:84 |
| 2 | `HELP_SKIN` (:30) | `skinsrestorer.help_skin` | — | — | `Changes your own skin.` | SkinCommand.java:81, SkinCommand.java:123 |
| 3 | `HELP_SKINS` (:31) | `skinsrestorer.help_skins` | — | — | `Opens the skins GUI.` | GUICommand.java:47, GUICommand.java:48 |
| 4 | `HELP_SR` (:32) | `skinsrestorer.help_sr` | — | — | `Admin commands for SkinsRestorer.` | SRProxyCommand.java:42, SRProxyCommand.java:62, SRCommand.java:88, SRCommand.java:125 |
| 5 | `HELP_SKIN_HELP` (:33) | `skinsrestorer.help_skin_help` | — | — | `Shows this help command.` | *(no direct reference)* |
| 6 | `HELP_SKIN_SET` (:34) | `skinsrestorer.help_skin_set` | — | — | `Changes your skin.` | SkinCommand.java:137, SkinCommand.java:318 |
| 7 | `HELP_SKIN_SET_OTHER` (:35) | `skinsrestorer.help_skin_set_other` | — | — | `Sets the skin for a target player.` | SkinCommand.java:145, SkinCommand.java:326, SkinCommand.java:334 |
| 8 | `HELP_SKIN_SET_URL` (:36) | `skinsrestorer.help_skin_set_url` | — | — | `Changes your skin from a URL.` | SkinCommand.java:358 |
| 9 | `HELP_SKIN_CLEAR` (:37) | `skinsrestorer.help_skin_clear` | — | — | `Clears your skin.` | SkinCommand.java:153 |
| 10 | `HELP_SKIN_CLEAR_OTHER` (:38) | `skinsrestorer.help_skin_clear_other` | — | — | `Clears the skin of a target player.` | SkinCommand.java:162 |
| 11 | `HELP_SKIN_RANDOM` (:39) | `skinsrestorer.help_skin_random` | — | — | `Gives a random skin.` | SkinCommand.java:203 |
| 12 | `HELP_SKIN_RANDOM_OTHER` (:40) | `skinsrestorer.help_skin_random_other` | — | — | `Sets a random skin for a target player.` | SkinCommand.java:211 |
| 13 | `HELP_SKIN_SEARCH` (:41) | `skinsrestorer.help_skin_search` | — | — | `Searches for skins by tag.` | SkinCommand.java:226 |
| 14 | `HELP_SKIN_EDIT` (:42) | `skinsrestorer.help_skin_edit` | — | — | `Opens an online editor for your current skin.` | SkinCommand.java:235 |
| 15 | `HELP_SKIN_UPDATE` (:43) | `skinsrestorer.help_skin_update` | — | — | `Updates your skin.` | SkinCommand.java:253 |
| 16 | `HELP_SKIN_UPDATE_OTHER` (:44) | `skinsrestorer.help_skin_update_other` | — | — | `Updates the skin of a target player.` | SkinCommand.java:261 |
| 17 | `HELP_SKIN_UNDO` (:45) | `skinsrestorer.help_skin_undo` | — | — | `Restores your previous skin.` | SkinCommand.java:372, SkinCommand.java:426 |
| 18 | `HELP_SKIN_UNDO_OTHER` (:46) | `skinsrestorer.help_skin_undo_other` | — | — | `Restores the previous skin of a target player.` | SkinCommand.java:380, SkinCommand.java:434 |
| 19 | `HELP_SKIN_FAVOURITE` (:47) | `skinsrestorer.help_skin_favourite` | — | — | `Saves your skin as a favourite.` | SkinCommand.java:462, SkinCommand.java:509 |
| 20 | `HELP_SKIN_FAVOURITE_OTHER` (:48) | `skinsrestorer.help_skin_favourite_other` | — | — | `Saves the skin of a target player as a favourite.` | SkinCommand.java:470, SkinCommand.java:517 |
| 21 | `HELP_SKIN_UPLOAD` (:49) | `skinsrestorer.help_skin_upload` | — | — | `Uploads your skin to SkinsRestorer.` | SkinCommand.java:246 |
| 22 | `HELP_SR_RELOAD` (:50) | `skinsrestorer.help_sr_reload` | — | — | `Reloads the configuration file.` | SRCommand.java:132 |
| 23 | `HELP_SR_STATUS` (:51) | `skinsrestorer.help_sr_status` | — | — | `Checks the API services that SkinsRestorer uses.` | SRProxyCommand.java:69, SRCommand.java:173 |
| 24 | `HELP_SR_DROP` (:52) | `skinsrestorer.help_sr_drop` | — | — | `Removes player or skin data from the database.` | SRCommand.java:180, SRCommand.java:201 |
| 25 | `HELP_SR_INFO` (:53) | `skinsrestorer.help_sr_info` | — | — | `Shows information about a player or skin.` | SRCommand.java:219, SRCommand.java:229 |
| 26 | `HELP_SR_APPLY_SKIN` (:54) | `skinsrestorer.help_sr_apply_skin` | — | — | `Reapplies the skin of a target player.` | SRCommand.java:333 |
| 27 | `HELP_SR_CREATE_CUSTOM` (:55) | `skinsrestorer.help_sr_create_custom` | — | — | `Creates a custom server-wide skin.` | SRCommand.java:352, SRCommand.java:359, SRCommand.java:381 |
| 28 | `HELP_SR_PURGE_OLD_DATA` (:56) | `skinsrestorer.help_sr_purge_old_data` | — | — | `Removes skin data older than the specified number of days.` | SRCommand.java:397 |
| 29 | `HELP_SR_DUMP` (:57) | `skinsrestorer.help_sr_dump` | — | — | `Uploads support data to bytebin.lucko.me.` | SRProxyCommand.java:76, SRCommand.java:408 |
| 30 | `HELP_SKULL` (:58) | `skinsrestorer.help_skull` | — | — | `Gives you a skull.` | SkullCommand.java:79, SkullCommand.java:113 |
| 31 | `HELP_SKULL_HELP` (:59) | `skinsrestorer.help_skull_help` | — | — | `Skull commands for SkinsRestorer.` | *(no direct reference)* |
| 32 | `HELP_SKULL_GET` (:60) | `skinsrestorer.help_skull_get` | — | — | `Gives you a skull.` | SkullCommand.java:120, SkullCommand.java:158 |
| 33 | `HELP_SKULL_GET_OTHER` (:61) | `skinsrestorer.help_skull_get_other` | — | — | `Gives a skull to another player.` | SkullCommand.java:128, SkullCommand.java:166, SkullCommand.java:174 |
| 34 | `HELP_SKULL_GET_URL` (:62) | `skinsrestorer.help_skull_get_url` | — | — | `Gives you a skull from a skin URL.` | SkullCommand.java:198 |
| 35 | `HELP_SKULL_RANDOM` (:63) | `skinsrestorer.help_skull_random` | — | — | `Gives you a random skull.` | SkullCommand.java:136 |
| 36 | `HELP_SKULL_RANDOM_OTHER` (:64) | `skinsrestorer.help_skull_random_other` | — | — | `Gives a random skull to another player.` | SkullCommand.java:144 |
| 37 | `SUCCESS_GENERIC` (:65) | `skinsrestorer.success_generic` | `PREFIX_FORMAT` | `<message>` | `<dark_green><message>` | *(no direct reference)* |
| 38 | `INFO_USE_QUOTES` (:66) | `skinsrestorer.info_use_quotes` | `SUCCESS_GENERIC` | — | `Put quotation marks around URLs. Example: <yellow>/skin set "https://example.com/skin.png"</yellow><newline>Press Tab to add the quotation marks automatically.` | *(no direct reference)* |
| 39 | `SUCCESS_SKIN_CHANGE` (:67) | `skinsrestorer.success_skin_change` | `SUCCESS_GENERIC` | `<skin_head>` | `Your skin changed. <white><skin_head></white>` | SkinCommand.java:347 |
| 40 | `SUCCESS_SKIN_CHANGE_OTHER` (:68) | `skinsrestorer.success_skin_change_other` | `SUCCESS_GENERIC` | `<name>`, `<skin_head>` | `You changed the skin of <yellow><name></yellow>. <white><skin_head></white>` | SkinCommand.java:347 |
| 41 | `SUCCESS_SKULL_GET` (:69) | `skinsrestorer.success_skull_get` | `SUCCESS_GENERIC` | `<skin_head>` | `You received a skull. <white><skin_head></white>` | SkullCommand.java:186 |
| 42 | `SUCCESS_SKULL_GET_OTHER` (:70) | `skinsrestorer.success_skull_get_other` | `SUCCESS_GENERIC` | `<name>`, `<skin_head>` | `You gave <yellow><name></yellow> a skull. <white><skin_head></white>` | SkullCommand.java:186 |
| 43 | `SUCCESS_SKIN_CLEAR` (:71) | `skinsrestorer.success_skin_clear` | `SUCCESS_GENERIC` | `<skin_head>` | `Your skin was cleared. <white><skin_head></white>` | SkinCommand.java:187 |
| 44 | `SUCCESS_SKIN_CLEAR_OTHER` (:72) | `skinsrestorer.success_skin_clear_other` | `SUCCESS_GENERIC` | `<name>`, `<skin_head>` | `The skin of <yellow><name></yellow> was cleared. <white><skin_head></white>` | SkinCommand.java:187 |
| 45 | `SUCCESS_UPDATING_SKIN` (:73) | `skinsrestorer.success_updating_skin` | `SUCCESS_GENERIC` | `<skin_head>` | `Your skin was updated. <white><skin_head></white>` | SkinCommand.java:302 |
| 46 | `SUCCESS_UPDATING_SKIN_OTHER` (:74) | `skinsrestorer.success_updating_skin_other` | `SUCCESS_GENERIC` | `<name>`, `<skin_head>` | `The skin of <yellow><name></yellow> was updated. <white><skin_head></white>` | SkinCommand.java:302 |
| 47 | `SUCCESS_SKIN_UNDO` (:75) | `skinsrestorer.success_skin_undo` | `SUCCESS_GENERIC` | `<skin>`, `<timestamp>`, `<skin_head>` | `Your skin returned to <yellow><skin></yellow> from <yellow><timestamp></yellow>. <white><skin_head></white>` | SkinCommand.java:414 |
| 48 | `SUCCESS_SKIN_UNDO_OTHER` (:76) | `skinsrestorer.success_skin_undo_other` | `SUCCESS_GENERIC` | `<name>`, `<skin>`, `<timestamp>`, `<skin_head>` | `The skin of <yellow><name></yellow> returned to <yellow><skin></yellow> from <yellow><timestamp></yellow>. <white><skin_head></white>` | SkinCommand.java:414 |
| 49 | `SUCCESS_SKIN_FAVOURITE` (:77) | `skinsrestorer.success_skin_favourite` | `SUCCESS_GENERIC` | `<skin>`, `<skin_head>` | `You added <yellow><skin></yellow> to your favourites. <white><skin_head></white>` | SkinCommand.java:497 |
| 50 | `SUCCESS_SKIN_FAVOURITE_OTHER` (:78) | `skinsrestorer.success_skin_favourite_other` | `SUCCESS_GENERIC` | `<skin>`, `<name>`, `<skin_head>` | `You added <yellow><skin></yellow> to the favourites of <yellow><name></yellow>. <white><skin_head></white>` | SkinCommand.java:497 |
| 51 | `SUCCESS_SKIN_UNFAVOURITE` (:79) | `skinsrestorer.success_skin_unfavourite` | `SUCCESS_GENERIC` | `<skin>`, `<timestamp>`, `<skin_head>` | `You removed <yellow><skin></yellow> from your favourites. It was added on <yellow><timestamp></yellow>. <white><skin_head></white>` | SkinCommand.java:488 |
| 52 | `SUCCESS_SKIN_UNFAVOURITE_OTHER` (:80) | `skinsrestorer.success_skin_unfavourite_other` | `SUCCESS_GENERIC` | `<skin>`, `<name>`, `<timestamp>`, `<skin_head>` | `You removed <yellow><skin></yellow> from the favourites of <yellow><name></yellow>. It was added on <yellow><timestamp></yellow>. <white><skin_head></white>` | SkinCommand.java:488 |
| 53 | `SUCCESS_ADMIN_APPLYSKIN` (:81) | `skinsrestorer.success_admin_applyskin` | `SUCCESS_GENERIC` | — | `The player skin was refreshed.` | SRCommand.java:343 |
| 54 | `SUCCESS_ADMIN_CREATECUSTOM` (:82) | `skinsrestorer.success_admin_createcustom` | `SUCCESS_GENERIC` | `<skin>` | `The skin <yellow><skin></yellow> was created.` | SRCommand.java:373 |
| 55 | `SUCCESS_ADMIN_SETCUSTOMNAME` (:83) | `skinsrestorer.success_admin_setcustomname` | `SUCCESS_GENERIC` | `<skin>`, `<display_name>` | `The skin <yellow><skin></yellow> is now named <yellow><display_name></yellow>.` | SRCommand.java:386 |
| 56 | `SUCCESS_ADMIN_DROP` (:84) | `skinsrestorer.success_admin_drop` | `SUCCESS_GENERIC` | `<type>`, `<target>` | `Removed <type> data for <target>.` | SRCommand.java:196, SRCommand.java:214 |
| 57 | `SUCCESS_ADMIN_RELOAD` (:85) | `skinsrestorer.success_admin_reload` | `SUCCESS_GENERIC` | — | `The configuration and locale files were reloaded.` | SRCommand.java:147 |
| 58 | `SUCCESS_OFFLINE_MODE_SKIN_WARNING_IGNORED` (:86) | `skinsrestorer.success_offline_mode_skin_warning_ignored` | `SUCCESS_GENERIC` | — | `You will no longer see the offline-mode launcher warning.` | SkinCommand.java:553 |
| 59 | `SUCCESS_HISTORY_LINE` (:87) | `skinsrestorer.success_history_line` | — | `<skin>`, `<skin_id>`, `<timestamp>`, `<skin_head>` | `<dark_green>- <hover:show_text:'<dark_green>Click to use <yellow><skin></yellow>'><click:run_command:/skin set "<skin_id>"><yellow><skin></yellow></click></hover> from <yellow><timestamp></yellow> <white><skin_head></white>` | SkinCommand.java:448, SkinCommand.java:531 |
| 60 | `SUCCESS_FAVOURITES_LINE` (:88) | `skinsrestorer.success_favourites_line` | — | `<skin>`, `<skin_id>`, `<timestamp>`, `<skin_head>` | `<dark_green>- <hover:show_text:'<dark_green>Click to use <yellow><skin></yellow>'><click:run_command:/skin set "<skin_id>"><yellow><skin></yellow></click></hover> from <yellow><timestamp></yellow> <white><skin_head></white>` | *(no direct reference)* |
| 61 | `ERROR_GENERIC` (:89) | `skinsrestorer.error_generic` | `PREFIX_FORMAT` | `<message>` | `<dark_red>Error<dark_gray>: <red><message>` | ComponentHelper.java:101, SRCommand.java:240 |
| 62 | `ERROR_GENERIC_SKIN` (:90) | `skinsrestorer.error_generic_skin` | `ERROR_GENERIC` | — | `The skin request failed. Try again later.` | *(no direct reference)* |
| 63 | `ERROR_NO_UNDO` (:91) | `skinsrestorer.error_no_undo` | `ERROR_GENERIC` | — | `You have no previous skin to restore.` | SkinCommand.java:390, SkinCommand.java:399 |
| 64 | `ERROR_NO_SKIN_TO_FAVOURITE` (:92) | `skinsrestorer.error_no_skin_to_favourite` | `ERROR_GENERIC` | — | `You have no skin to add to your favourites.` | SkinCommand.java:480 |
| 65 | `ERROR_SKIN_DISABLED` (:93) | `skinsrestorer.error_skin_disabled` | `ERROR_GENERIC` | — | `This skin is disabled by an administrator.` | SkinPermissionManager.java:46 |
| 66 | `ERROR_SKINURL_DISALLOWED` (:94) | `skinsrestorer.error_skinurl_disallowed` | `ERROR_GENERIC` | — | `The administrator does not allow skin URLs from this domain.` | SkinPermissionManager.java:55 |
| 67 | `ERROR_UPDATING_SKIN` (:95) | `skinsrestorer.error_updating_skin` | `ERROR_GENERIC` | — | `The skin update failed. Try again later.` | SkinCommand.java:195, SkinCommand.java:279 |
| 68 | `ERROR_UPDATING_URL` (:96) | `skinsrestorer.error_updating_url` | `ERROR_GENERIC` | — | `You cannot update a skin from a custom URL.<newline><red>Use /skin url to request it again.` | *(no direct reference)* |
| 69 | `ERROR_UPDATING_CUSTOMSKIN` (:97) | `skinsrestorer.error_updating_customskin` | `ERROR_GENERIC` | — | `You cannot update a custom skin.` | *(no direct reference)* |
| 70 | `ERROR_INVALID_URLSKIN` (:98) | `skinsrestorer.error_invalid_urlskin` | `ERROR_GENERIC` | — | `The skin URL or file format is invalid.<newline><red>Upload the skin on this page:<newline><red><underlined><hover:show_text:'<dark_green>Click to open'><click:open_url:'https://skinsrestorer.net/upload'>https://skinsrestorer.net/upload</click></hover></underlined>.` | MineSkinAPIImpl.java:172, SkullCommand.java:202, SkullCommand.java:253, SkinCommand.java:363, SkinCommand.java:593 |
| 71 | `ERROR_ADMIN_APPLYSKIN` (:99) | `skinsrestorer.error_admin_applyskin` | `ERROR_GENERIC` | — | `The player skin refresh failed.` | *(no direct reference)* |
| 72 | `ERROR_MS_FULL` (:100) | `skinsrestorer.error_ms_full` | `ERROR_GENERIC` | — | `MineSkin timed out while it uploaded your skin. Try again later.` | MineSkinAPIImpl.java:155 |
| 73 | `ERROR_MS_API_FAILED` (:101) | `skinsrestorer.error_ms_api_failed` | `ERROR_GENERIC` | — | `MineSkin is overloaded. Try again later.` | MineSkinAPIImpl.java:107, MineSkinAPIImpl.java:177 |
| 74 | `ERROR_MS_API_KEY_INVALID` (:102) | `skinsrestorer.error_ms_api_key_invalid` | `ERROR_GENERIC` | — | `The MineSkin API key is invalid. Contact the server owner.` | MineSkinAPIImpl.java:170 |
| 75 | `ERROR_MS_UNKNOWN` (:103) | `skinsrestorer.error_ms_unknown` | `ERROR_GENERIC` | — | `MineSkin returned an unknown error.` | *(no direct reference)* |
| 76 | `ERROR_NO_HISTORY` (:104) | `skinsrestorer.error_no_history` | `ERROR_GENERIC` | — | `You have no skin history.` | SkinCommand.java:441, SkinCommand.java:524 |
| 77 | `ERROR_NO_FAVOURITES` (:105) | `skinsrestorer.error_no_favourites` | `ERROR_GENERIC` | — | `You have no favourite skins.` | *(no direct reference)* |
| 78 | `ERROR_PLAYER_REFRESH_NO_MAPPING` (:106) | `skinsrestorer.error_player_refresh_no_mapping` | `ERROR_GENERIC` | — | `SkinsRestorer does not support this Minecraft version. Ask the server administrator to update SkinsRestorer.` | MappingSkinRefresher.java:92 |
| 79 | `NOT_CONNECTED_TO_SERVER` (:107) | `skinsrestorer.not_connected_to_server` | `PREFIX_FORMAT` | — | `<red>You are not connected to any server.` | SRCommandManager.java:163 |
| 80 | `DIVIDER` (:108) | `skinsrestorer.divider` | — | — | `<dark_aqua>----------------------------------------------` | SRCommandService.java:56, SRCommandService.java:83, SRCommandService.java:93, SRCommand.java:222, SRCommand.java:224, SRCommand.java:235, SRCommand.java:237, SkinCommand.java:445, SkinCommand.java:456, SkinCommand.java:528, SkinCommand.java:539 |
| 81 | `ADMINCOMMAND_STATUS_CHECKING` (:109) | `skinsrestorer.admincommand_status_checking` | `PREFIX_FORMAT` | — | `<gray>Running service checks...` | SRCommandService.java:54 |
| 82 | `ADMINCOMMAND_STATUS_UUID_API` (:110) | `skinsrestorer.admincommand_status_uuid_api` | `PREFIX_FORMAT` | `<count>`, `<total>` | `<gray>Available UUID APIs: <count>/<total>` | SRCommandService.java:65 |
| 83 | `ADMINCOMMAND_STATUS_PROFILE_API` (:111) | `skinsrestorer.admincommand_status_profile_api` | `PREFIX_FORMAT` | `<count>`, `<total>` | `<gray>Available profile APIs: <count>/<total>` | SRCommandService.java:69 |
| 84 | `ADMINCOMMAND_STATUS_WORKING` (:112) | `skinsrestorer.admincommand_status_working` | `PREFIX_FORMAT` | — | `<green>All required services are available.` | SRCommandService.java:75 |
| 85 | `ADMINCOMMAND_STATUS_DEGRADED` (:113) | `skinsrestorer.admincommand_status_degraded` | `PREFIX_FORMAT` | — | `<yellow>Some required services are unavailable. Some features will not work.` | SRCommandService.java:80 |
| 86 | `ADMINCOMMAND_STATUS_BROKEN` (:114) | `skinsrestorer.admincommand_status_broken` | `PREFIX_FORMAT` | — | `<red>All required services are unavailable. You cannot request new skins.` | SRCommandService.java:77 |
| 87 | `ADMINCOMMAND_STATUS_FIREWALL` (:115) | `skinsrestorer.admincommand_status_firewall` | `PREFIX_FORMAT` | — | `<red>A firewall probably blocks the required connections.<newline>Read https://skinsrestorer.net/firewall for help.` | SRCommandService.java:78 |
| 88 | `ADMINCOMMAND_STATUS_SUMMARY_VERSION` (:116) | `skinsrestorer.admincommand_status_summary_version` | `PREFIX_FORMAT` | `<version>` | `<gray>SkinsRestorer <gold>v<version>` | SRCommandService.java:84 |
| 89 | `ADMINCOMMAND_STATUS_SUMMARY_SERVER` (:117) | `skinsrestorer.admincommand_status_summary_server` | `PREFIX_FORMAT` | `<version>` | `<gray>Server: <gold><version>` | SRCommandService.java:85 |
| 90 | `ADMINCOMMAND_STATUS_SUMMARY_PROXYMODE` (:118) | `skinsrestorer.admincommand_status_summary_proxymode` | `PREFIX_FORMAT` | `<proxy_mode>` | `<gray>Proxy Mode: <gold><proxy_mode>` | SRCommandService.java:89 |
| 91 | `ADMINCOMMAND_STATUS_SUMMARY_COMMIT` (:119) | `skinsrestorer.admincommand_status_summary_commit` | `PREFIX_FORMAT` | `<hash>` | `<gray>Commit: <gold><hash>` | SRCommandService.java:92 |
| 92 | `ADMINCOMMAND_DROP_PLAYER_NOT_FOUND` (:120) | `skinsrestorer.admincommand_drop_player_not_found` | `PREFIX_FORMAT` | `<player>` | `<red>Player <yellow><player></yellow> not found.` | SRCommand.java:186 |
| 93 | `ADMINCOMMAND_DROP_UUID_ERROR` (:121) | `skinsrestorer.admincommand_drop_uuid_error` | `PREFIX_FORMAT` | — | `<red>SkinsRestorer failed to get the player UUID from Mojang.` | SRCommand.java:192 |
| 94 | `ADMINCOMMAND_DROP_SKIN_NOT_FOUND` (:122) | `skinsrestorer.admincommand_drop_skin_not_found` | `PREFIX_FORMAT` | `<skin>` | `<red>Skin <yellow><skin></yellow> not found.` | SRCommand.java:206 |
| 95 | `ADMINCOMMAND_INFO_CHECKING` (:123) | `skinsrestorer.admincommand_info_checking` | `PREFIX_FORMAT` | — | `<gray>Collecting requested data...` | SRCommand.java:221, SRCommand.java:234 |
| 96 | `ADMINCOMMAND_INFO_PLAYER` (:124) | `skinsrestorer.admincommand_info_player` | — | `<uuid>`, `<identifier>`, `<variant>`, `<type>` | `<gray>Player UUID: <gold><uuid><newline><gray>Skin Identifier: <gold><identifier><newline><gray>Skin Variant: <gold><variant><newline><gray>Skin Type: <gold><type>` | SRCommand.java:252 |
| 97 | `ADMINCOMMAND_INFO_INVALID_UUID` (:125) | `skinsrestorer.admincommand_info_invalid_uuid` | `PREFIX_FORMAT` | — | `<red>Enter a player UUID.` | SRCommand.java:247 |
| 98 | `ADMINCOMMAND_INFO_NO_SET_SKIN` (:126) | `skinsrestorer.admincommand_info_no_set_skin` | `PREFIX_FORMAT` | — | `<red>This player has no assigned skin.` | SRCommand.java:256 |
| 99 | `ADMINCOMMAND_INFO_URL_SKIN` (:127) | `skinsrestorer.admincommand_info_url_skin` | — | `<url>`, `<mine_skin_id>` | `<gray>URL Skin: <gold><click:open_url:'<url>'><url></click><newline><gray>MineSkin ID: <gold><mine_skin_id>` | SRCommand.java:286 |
| 100 | `ADMINCOMMAND_INFO_HARDCODED_SKIN` (:128) | `skinsrestorer.admincommand_info_hardcoded_skin` | — | `<skin>` | `<gray>Hardcoded Skin: <gold><skin>` | SRCommand.java:296 |
| 101 | `ADMINCOMMAND_INFO_CUSTOM_SKIN` (:129) | `skinsrestorer.admincommand_info_custom_skin` | — | `<skin>` | `<gray>Custom Skin: <gold><skin>` | SRCommand.java:306 |
| 102 | `ADMINCOMMAND_INFO_PLAYER_SKIN` (:130) | `skinsrestorer.admincommand_info_player_skin` | — | `<skin>`, `<timestamp>`, `<expires>` | `<gray>Player Skin: <gold><skin><newline><gray>Timestamp: <gold><timestamp><newline><gray>Expires: <gold><expires>` | SRCommand.java:321 |
| 103 | `ADMINCOMMAND_INFO_GENERIC` (:131) | `skinsrestorer.admincommand_info_generic` | — | `<url>`, `<variant>`, `<uuid>`, `<name>`, `<request_time>` | `<gray>Texture URL: <gold><click:open_url:'<url>'><url></click><newline><gray>Variant: <gold><variant><newline><gray>Profile UUID: <gold><uuid><newline><gray>Profile Name: <gold><name><newline><gray>Request time: <gold><request_time>` | SRCommand.java:268 |
| 104 | `ADMINCOMMAND_PURGEOLDDATA_SUCCESS` (:132) | `skinsrestorer.admincommand_purgeolddata_success` | `PREFIX_FORMAT` | — | `<green>Old skin data was removed.` | SRCommand.java:400 |
| 105 | `ADMINCOMMAND_PURGEOLDDATA_ERROR` (:133) | `skinsrestorer.admincommand_purgeolddata_error` | `PREFIX_FORMAT` | — | `<dark_red>SkinsRestorer failed to remove the old skin data.` | SRCommand.java:402 |
| 106 | `ADMINCOMMAND_DUMP_UPLOADING` (:134) | `skinsrestorer.admincommand_dump_uploading` | `PREFIX_FORMAT` | — | `<green>Uploading data to bytebin.lucko.me...` | SRCommandService.java:98 |
| 107 | `ADMINCOMMAND_DUMP_SUCCESS` (:135) | `skinsrestorer.admincommand_dump_success` | `PREFIX_FORMAT` | `<url>` | `<green>Support data uploaded: <yellow><click:open_url:'<url>'><url></click>` | SRCommandService.java:101 |
| 108 | `ADMINCOMMAND_DUMP_ERROR` (:136) | `skinsrestorer.admincommand_dump_error` | `PREFIX_FORMAT` | — | `<red>SkinsRestorer failed to upload support data to bytebin.lucko.me.` | SRCommandService.java:103, SRCommandService.java:107 |
| 109 | `COMMAND_SERVER_NOT_ALLOWED_MESSAGE` (:137) | `skinsrestorer.command_server_not_allowed_message` | `PREFIX_FORMAT` | `<server>` | `<red>Commands are disabled on the server <server>.` | SRCommandManager.java:174 |
| 110 | `COMMAND_UNKNOWN_PLAYER` (:138) | `skinsrestorer.command_unknown_player` | — | `<name>` | `Unknown player: <name>` | PlayerSelectorArgumentParser.java:97 |
| 111 | `COMMAND_NO_TARGETS_SUPPLIED` (:139) | `skinsrestorer.command_no_targets_supplied` | — | — | `Enter at least one target player.` | PlayerSelectorArgumentParser.java:106 |
| 112 | `PLAYER_HAS_NO_PERMISSION_SKIN` (:140) | `skinsrestorer.player_has_no_permission_skin` | `PREFIX_FORMAT` | — | `<dark_red>Error<dark_gray>: <red>You do not have permission to use this skin.` | SkinPermissionManager.java:42 |
| 113 | `PLAYER_HAS_NO_PERMISSION_URL` (:141) | `skinsrestorer.player_has_no_permission_url` | `PREFIX_FORMAT` | — | `<dark_red>Error<dark_gray>: <red>You do not have permission to use skin URLs.` | SkinPermissionManager.java:51 |
| 114 | `NOT_PREMIUM` (:142) | `skinsrestorer.not_premium` | `PREFIX_FORMAT` | — | `<dark_red>Error<dark_gray>: <red>No paid Minecraft account has this name.` | SkullCommand.java:226, SRCommand.java:368, SkinCommand.java:573 |
| 115 | `ONLY_ALLOWED_ON_CONSOLE` (:143) | `skinsrestorer.only_allowed_on_console` | `PREFIX_FORMAT` | — | `<dark_red>Error<dark_gray>: <red>Run this command from the console.` | SRCommandManager.java:213 |
| 116 | `ONLY_ALLOWED_ON_PLAYER` (:144) | `skinsrestorer.only_allowed_on_player` | `PREFIX_FORMAT` | — | `<dark_red>Error<dark_gray>: <red>Run this command in the game.` | SRCommandManager.java:144 |
| 117 | `INVALID_PLAYER` (:145) | `skinsrestorer.invalid_player` | `PREFIX_FORMAT` | `<input>` | `<dark_red>Error<dark_gray>: <red><input> is not a valid username or URL.` | *(no direct reference)* |
| 118 | `SKIN_COOLDOWN` (:146) | `skinsrestorer.skin_cooldown` | `PREFIX_FORMAT` | `<time>` | `<dark_red>Error<dark_gray>: <red>You can change your skin again in <yellow><time></yellow>.` | SRCommandManager.java:111 |
| 119 | `MS_UPLOADING_SKIN` (:147) | `skinsrestorer.ms_uploading_skin` | `PREFIX_FORMAT` | — | `<dark_green>Uploading the skin. This can take a few minutes.` | SkullCommand.java:219, SkinCommand.java:566 |
| 120 | `WAIT_A_MINUTE` (:148) | `skinsrestorer.wait_a_minute` | `PREFIX_FORMAT` | — | `<dark_red>Error<dark_gray>: <red>Too many skin requests. Wait one minute, then try again.` | *(no direct reference)* |
| 121 | `PERMISSION_PLAYER_WILDCARD` (:149) | `skinsrestorer.permission_player_wildcard` | — | — | `Wildcard permission for players` | PermissionGroup.java:32 |
| 122 | `PERMISSION_COMMAND` (:150) | `skinsrestorer.permission_command` | — | — | `Use the main /skin commands.` | PermissionRegistry.java:25, PermissionRegistry.java:27 |
| 123 | `PERMISSION_COMMAND_SET` (:151) | `skinsrestorer.permission_command_set` | — | — | `Change your skin.` | PermissionRegistry.java:29 |
| 124 | `PERMISSION_COMMAND_SET_URL` (:152) | `skinsrestorer.permission_command_set_url` | — | — | `Change your skin with a URL.` | PermissionRegistry.java:31 |
| 125 | `PERMISSION_COMMAND_CLEAR` (:153) | `skinsrestorer.permission_command_clear` | — | — | `Clear your skin.` | PermissionRegistry.java:32 |
| 126 | `PERMISSION_COMMAND_RANDOM` (:154) | `skinsrestorer.permission_command_random` | — | — | `Set a random skin.` | PermissionRegistry.java:34 |
| 127 | `PERMISSION_COMMAND_UPDATE` (:155) | `skinsrestorer.permission_command_update` | — | — | `Update your skin.` | PermissionRegistry.java:38 |
| 128 | `PERMISSION_COMMAND_UNDO` (:156) | `skinsrestorer.permission_command_undo` | — | — | `Restore your previous skin.` | PermissionRegistry.java:40 |
| 129 | `PERMISSION_COMMAND_FAVOURITE` (:157) | `skinsrestorer.permission_command_favourite` | — | — | `Add a skin to your favourites.` | PermissionRegistry.java:42 |
| 130 | `PERMISSION_COMMAND_SEARCH` (:158) | `skinsrestorer.permission_command_search` | — | — | `Search for skins.` | PermissionRegistry.java:36 |
| 131 | `PERMISSION_COMMAND_EDIT` (:159) | `skinsrestorer.permission_command_edit` | — | — | `Edit your skin.` | PermissionRegistry.java:37 |
| 132 | `PERMISSION_COMMAND_GUI` (:160) | `skinsrestorer.permission_command_gui` | — | — | `Open the skins GUI.` | PermissionRegistry.java:28 |
| 133 | `PERMISSION_ADMIN_WILDCARD` (:161) | `skinsrestorer.permission_admin_wildcard` | — | — | `Wildcard permission for admins` | PermissionGroup.java:48 |
| 134 | `PERMISSION_ADMINCOMMAND` (:162) | `skinsrestorer.permission_admincommand` | — | — | `Use the main /sr commands.` | PermissionRegistry.java:26 |
| 135 | `PERMISSION_COMMAND_SET_OTHER` (:163) | `skinsrestorer.permission_command_set_other` | — | — | `Set another player's skin.` | PermissionRegistry.java:30 |
| 136 | `PERMISSION_COMMAND_CLEAR_OTHER` (:164) | `skinsrestorer.permission_command_clear_other` | — | — | `Clear another player's skin.` | PermissionRegistry.java:33 |
| 137 | `PERMISSION_COMMAND_RANDOM_OTHER` (:165) | `skinsrestorer.permission_command_random_other` | — | — | `Set a random skin for another player.` | PermissionRegistry.java:35 |
| 138 | `PERMISSION_COMMAND_UPDATE_OTHER` (:166) | `skinsrestorer.permission_command_update_other` | — | — | `Update another player's skin.` | PermissionRegistry.java:39 |
| 139 | `PERMISSION_COMMAND_UNDO_OTHER` (:167) | `skinsrestorer.permission_command_undo_other` | — | — | `Restore another player's previous skin.` | PermissionRegistry.java:41 |
| 140 | `PERMISSION_COMMAND_FAVOURITE_OTHER` (:168) | `skinsrestorer.permission_command_favourite_other` | — | — | `Add a skin to another player's favourites.` | PermissionRegistry.java:43 |
| 141 | `PERMISSION_ADMINCOMMAND_RELOAD` (:169) | `skinsrestorer.permission_admincommand_reload` | — | — | `Use /sr reload.` | PermissionRegistry.java:49 |
| 142 | `PERMISSION_ADMINCOMMAND_STATUS` (:170) | `skinsrestorer.permission_admincommand_status` | — | — | `Use /sr status.` | PermissionRegistry.java:50 |
| 143 | `PERMISSION_ADMINCOMMAND_DROP` (:171) | `skinsrestorer.permission_admincommand_drop` | — | — | `Remove player or skin data.` | PermissionRegistry.java:51 |
| 144 | `PERMISSION_ADMINCOMMAND_INFO` (:172) | `skinsrestorer.permission_admincommand_info` | — | — | `View information about a player or skin.` | PermissionRegistry.java:52 |
| 145 | `PERMISSION_ADMINCOMMAND_APPLYSKIN` (:173) | `skinsrestorer.permission_admincommand_applyskin` | — | — | `Reapply another player's skin.` | PermissionRegistry.java:53 |
| 146 | `PERMISSION_ADMINCOMMAND_CREATECUSTOM` (:174) | `skinsrestorer.permission_admincommand_createcustom` | — | — | `Create a custom global skin from a URL.` | PermissionRegistry.java:54 |
| 147 | `PERMISSION_ADMINCOMMAND_PURGEOLDDATA` (:175) | `skinsrestorer.permission_admincommand_purgeolddata` | — | — | `Remove old skin data.` | PermissionRegistry.java:55 |
| 148 | `PERMISSION_ADMINCOMMAND_DUMP` (:176) | `skinsrestorer.permission_admincommand_dump` | — | — | `Upload server information with /sr dump.` | PermissionRegistry.java:56 |
| 149 | `PERMISSION_ADMINCOMMAND_SKULL` (:177) | `skinsrestorer.permission_admincommand_skull` | — | — | `Use the main /skull commands.` | *(no direct reference)* |
| 150 | `PERMISSION_ADMINCOMMAND_SKULL_GET` (:178) | `skinsrestorer.permission_admincommand_skull_get` | — | — | `Get a skull.` | PermissionRegistry.java:44 |
| 151 | `PERMISSION_ADMINCOMMAND_SKULL_GET_URL` (:179) | `skinsrestorer.permission_admincommand_skull_get_url` | — | — | `Get a skull from a URL.` | PermissionRegistry.java:46 |
| 152 | `PERMISSION_ADMINCOMMAND_SKULL_RANDOM` (:180) | `skinsrestorer.permission_admincommand_skull_random` | — | — | `Get a random skull.` | PermissionRegistry.java:47 |
| 153 | `PERMISSION_ADMINCOMMAND_SKULL_GET_OTHER` (:181) | `skinsrestorer.permission_admincommand_skull_get_other` | — | — | `Give another player a skull.` | PermissionRegistry.java:45 |
| 154 | `PERMISSION_ADMINCOMMAND_SKULL_RANDOM_OTHER` (:182) | `skinsrestorer.permission_admincommand_skull_random_other` | — | — | `Give another player a random skull.` | PermissionRegistry.java:48 |
| 155 | `PERMISSION_BYPASSCOOLDOWN` (:183) | `skinsrestorer.permission_bypasscooldown` | — | — | `Bypass the command cooldown in the configuration.` | PermissionRegistry.java:58 |
| 156 | `PERMISSION_BYPASSDISABLED` (:184) | `skinsrestorer.permission_bypassdisabled` | — | — | `Use skins that the configuration disables.` | PermissionRegistry.java:59 |
| 157 | `PERMISSION_OWNSKIN` (:185) | `skinsrestorer.permission_ownskin` | — | — | `Set your own skin.` | PermissionRegistry.java:60 |
| 158 | `SKINSMENU_OPEN` (:186) | `skinsrestorer.skinsmenu_open` | `PREFIX_FORMAT` | — | `<dark_green>Opening the skins menu...` | GUICommand.java:51 |
| 159 | `SKINSMENU_TITLE_SELECT` (:187) | `skinsrestorer.skinsmenu_title_select` | — | — | `<blue>Select a Menu` | PageType.java:31 |
| 160 | `SKINSMENU_TITLE_MAIN` (:188) | `skinsrestorer.skinsmenu_title_main` | — | `<page_number>` | `<blue>Skins Menu - Page <page_number>` | PageType.java:32 |
| 161 | `SKINSMENU_TITLE_HISTORY` (:189) | `skinsrestorer.skinsmenu_title_history` | — | `<page_number>` | `<blue>History Menu - Page <page_number>` | PageType.java:33 |
| 162 | `SKINSMENU_TITLE_FAVOURITES` (:190) | `skinsrestorer.skinsmenu_title_favourites` | — | `<page_number>` | `<blue>Favourites Menu - Page <page_number>` | PageType.java:34 |
| 163 | `SKINSMENU_NEXT_PAGE` (:191) | `skinsrestorer.skinsmenu_next_page` | — | — | `<green><bold>»</bold> <gray>Next Page</gray> <bold>»</bold>` | SharedGUI.java:114 |
| 164 | `SKINSMENU_PREVIOUS_PAGE` (:192) | `skinsrestorer.skinsmenu_previous_page` | — | — | `<yellow><bold>«</bold> <gray>Previous Page</gray> <bold>«</bold>` | SharedGUI.java:75 |
| 165 | `SKINSMENU_CLEAR_SKIN` (:193) | `skinsrestorer.skinsmenu_clear_skin` | — | — | `<red><bold>[</bold> <gray>Remove Skin</gray> <bold>]</bold>` | SharedGUI.java:102 |
| 166 | `SKINSMENU_SELECT_SKIN` (:194) | `skinsrestorer.skinsmenu_select_skin` | — | — | `<gray>Click to select this skin` | GUIUtils.java:84 |
| 167 | `SKINSMENU_HISTORY_LORE` (:195) | `skinsrestorer.skinsmenu_history_lore` | — | `<time>` | `<blue>Skin from <time>` | GUIStorage.java:167 |
| 168 | `SKINSMENU_SET_FAVOURITE_LORE` (:196) | `skinsrestorer.skinsmenu_set_favourite_lore` | — | — | `<gray>Shift + click to add to favourites` | GUIUtils.java:89 |
| 169 | `SKINSMENU_REMOVE_FAVOURITE_LORE` (:197) | `skinsrestorer.skinsmenu_remove_favourite_lore` | — | — | `<gray>Shift + click to remove from favourites` | GUIUtils.java:87 |
| 170 | `SKINSMENU_FAVOURITE_SINCE_LORE` (:198) | `skinsrestorer.skinsmenu_favourite_since_lore` | — | `<time>` | `<blue>Favourite since <time>` | GUIUtils.java:91 |
| 171 | `SKINSMENU_NO_PERMISSION` (:199) | `skinsrestorer.skinsmenu_no_permission` | — | — | `<red>You do not have permission to use this skin.` | GUIUtils.java:97 |
| 172 | `SKINSMENU_MAIN_BUTTON` (:200) | `skinsrestorer.skinsmenu_main_button` | — | — | `<aqua><bold>[</bold> <gray>Skins Menu</gray> <bold>]</bold>` | SharedGUI.java:129 |
| 173 | `SKINSMENU_HISTORY_BUTTON` (:201) | `skinsrestorer.skinsmenu_history_button` | — | — | `<aqua><bold>[</bold> <gray>History Menu</gray> <bold>]</bold>` | SharedGUI.java:141 |
| 174 | `SKINSMENU_FAVOURITES_BUTTON` (:202) | `skinsrestorer.skinsmenu_favourites_button` | — | — | `<aqua><bold>[</bold> <gray>Favourites Menu</gray> <bold>]</bold>` | SharedGUI.java:153 |
| 175 | `SKINSMENU_BACK_SELECT_BUTTON` (:203) | `skinsrestorer.skinsmenu_back_select_button` | — | — | `<yellow><bold>«</bold> <gray>Select Menu</gray> <bold>«</bold>` | SharedGUI.java:88 |
| 176 | `SKIN_SEARCH_MESSAGE` (:204) | `skinsrestorer.skin_search_message` | `PREFIX_FORMAT` | `<search>` | `<dark_green>Find skins tagged <green><search></green>:<newline><green><hover:show_text:'<dark_green>Click to open'><click:open_url:'https://namemc.com/minecraft-skins/tag/<search>'>https://namemc.com/minecraft-skins/tag/<search></click></hover><newline><newline><aqua>Browse all tags: https://namemc.com/minecraft-skins/tag<newline>Set a skin with its link:<newline>/skin https://namemc.com/skin/` | SkinCommand.java:230 |
| 177 | `SKIN_EDIT_MESSAGE` (:205) | `skinsrestorer.skin_edit_message` | `PREFIX_FORMAT` | `<url>` | `<dark_green>Edit your skin with <u><aqua><hover:show_text:'<dark_green>Click to open'><click:open_url:'<url>'>this online editor</click></hover></aqua></u>.<newline><dark_green>Learn how to apply the edited skin:<newline><green><hover:show_text:'<dark_green>Click to open'><click:open_url:'https://skinsrestorer.net/skinedit'>https://skinsrestorer.net/skinedit</click></hover>` | SkinCommand.java:239 |
| 178 | `SKIN_UPLOAD_MESSAGE` (:206) | `skinsrestorer.skin_upload_message` | `PREFIX_FORMAT` | — | `<dark_green>Upload your skin at <u><aqua><hover:show_text:'<dark_green>Click to open upload page'><click:open_url:'https://skinsrestorer.net/upload'>https://skinsrestorer.net/upload</click></hover></aqua></u>` | SkinCommand.java:248 |
| 179 | `OFFLINE_MODE_SKIN_WARNING` (:207) | `skinsrestorer.offline_mode_skin_warning` | — | — | `<yellow>⚠</yellow> <gold>Some third-party launchers override SkinsRestorer skins.</gold> <yellow>This includes TLauncher and SKLauncher.</yellow> <gray>If you use one of these launchers, read the fix: <aqua><underlined><hover:show_text:'<gray>Click to open'><click:open_url:'https://skinsrestorer.net/docs/troubleshooting/launcher-issues'>https://skinsrestorer.net/docs/troubleshooting/launcher-issues</click></hover></underlined></aqua> <dark_gray>[<yellow><hover:show_text:'<gray>Do not show this again'><click:run_command:/skin notification ignore-cracked-client>hide</click></hover></yellow><dark_gray>]` | OfflineModeWarningService.java:71 |
| 180 | `NO_SKIN_DATA` (:208) | `skinsrestorer.no_skin_data` | `PREFIX_FORMAT` | — | `<dark_red>Error<dark_gray>: <red>No skin data was found.` | SRCommand.java:281, SRCommand.java:290, SRCommand.java:315, SRCommand.java:327 |
| 181 | `OUTDATED` (:209) | `skinsrestorer.outdated` | `PREFIX_FORMAT` | `<platform>` | `<dark_red>Your <platform> uses an outdated version of SkinsRestorer.<newline><red>Download the latest version from Modrinth:<newline><yellow><hover:show_text:'<dark_green>Click to open'><click:open_url:'https://modrinth.com/plugin/skinsrestorer'>https://modrinth.com/plugin/skinsrestorer</click></hover>` | AdminInfoListenerAdapter.java:45 |
| 182 | `UNSUPPORTED_JAVA` (:210) | `skinsrestorer.unsupported_java` | `PREFIX_FORMAT` | `<version>`, `<platform>` | `<dark_red>SkinsRestorer does not support Java <version> on <platform>.<newline><red>Install Java 17 or later. Older Minecraft servers, including Minecraft 1.8, can use Java 17.<newline><red>Read the console for more information.` | AdminInfoListenerAdapter.java:50 |
| 183 | `DURATION_DAY` (:211) | `skinsrestorer.duration_day` | — | — | ` day` | SRHelpers.java:265 |
| 184 | `DURATION_DAYS` (:212) | `skinsrestorer.duration_days` | — | — | ` days` | SRHelpers.java:265 |
| 185 | `DURATION_HOUR` (:213) | `skinsrestorer.duration_hour` | — | — | ` hour` | SRHelpers.java:270 |
| 186 | `DURATION_HOURS` (:214) | `skinsrestorer.duration_hours` | — | — | ` hours` | SRHelpers.java:270 |
| 187 | `DURATION_MINUTE` (:215) | `skinsrestorer.duration_minute` | — | — | ` minute` | SRHelpers.java:275 |
| 188 | `DURATION_MINUTES` (:216) | `skinsrestorer.duration_minutes` | — | — | ` minutes` | SRHelpers.java:275 |
| 189 | `DURATION_SECOND` (:217) | `skinsrestorer.duration_second` | — | — | ` second` | SRHelpers.java:280 |
| 190 | `DURATION_SECONDS` (:218) | `skinsrestorer.duration_seconds` | — | — | ` seconds` | SRHelpers.java:280 |

`SUCCESS_GENERIC` and `PREFIX_FORMAT` have no direct use: they are reached only as parents. `ERROR_GENERIC` is used directly by
`ComponentHelper.sendException` and as a parent.

---

## 8. Keys never referenced at this commit

These keys must still exist in the catalogue, because `verifyValid` requires every enum constant (§5.1). Nothing sends them:

| Key | Note |
|---|---|
| `HELP_SKIN_HELP`, `HELP_SKULL_HELP` | Help subcommands have no `@CommandDescription` (see 06) |
| `INFO_USE_QUOTES` | The URL-quoting hint is not wired up |
| `SUCCESS_FAVOURITES_LINE` | The favourites listing prints `SUCCESS_HISTORY_LINE` instead (e.g. `SkinCommand.java:531`); both texts are identical |
| `ERROR_NO_FAVOURITES` | The favourites listing with no entries sends `ERROR_NO_HISTORY` instead (e.g. `SkinCommand.java:524`) |
| `ERROR_GENERIC_SKIN`, `ERROR_UPDATING_URL`, `ERROR_UPDATING_CUSTOMSKIN`, `ERROR_ADMIN_APPLYSKIN`, `ERROR_MS_UNKNOWN`, `INVALID_PLAYER`, `WAIT_A_MINUTE` | Legacy keys, unused |
| `PERMISSION_ADMINCOMMAND_SKULL` | `PermissionRegistry.SKULL` uses `PERMISSION_COMMAND` instead (`PermissionRegistry.java:27`) |

A 1:1 port should keep the wrong-key behaviour of the two favourites messages (or deliberately fix it and record the deviation).

---

## 9. Port checklist (Pumpkin/Rust)

1. `Message` enum with 190 variants, key = `skinsrestorer.<snake_name>`, and a `parent` per §7.
2. Locale store: `HashMap<Message, HashMap<LocaleTag, String>>`; normalise tags as language lower-case and region upper-case; lookup
   lang+region → lang → `en`; an empty string means suppress.
3. A MiniMessage renderer that supports at least: the named colours, `bold`/`b`, `u`/`underlined`, `newline`, `hover:show_text:'…'`
   (nested MiniMessage inside quotes), `click:run_command:…`, `click:open_url:'…'` (quoted and unquoted forms), closing tags, unclosed tags
   (style runs to the end), placeholder tags (unparsed, parsed and component), and literal fallback for unknown tags. The output is a
   Minecraft text component (Pumpkin `TextComponent`).
4. Parent wrapping with `<message>` injection that inherits the parent's style, and `messages.disablePrefix` skipping only `PREFIX_FORMAT`.
5. Per-sender locale per §5.4. Pumpkin exposes the client locale through client information (the settings packet); console uses `messages.consoleLocale`.
6. Permission nodes per §2.3-2.5, registered with defaults (PLAYER members: everyone; the rest: op). Per-skin nodes are checked
   dynamically and have default op/false.
7. `canSetSkin` exactly as in §2.7. Check order matters for which error the player sees.
8. GUI strings go through the legacy `§` serializer on Bukkit. On Pumpkin, use text components directly for item names and lore, but
   **force `italic: false`** if you want the Bukkit look: Bukkit's legacy display names (see 08 §5.2) are what the Java plugin shows.

---

## 10. Quirks and edge cases

1. **The group-fallback logic in `Permission.checkPermission` never runs on Bukkit**, because Bukkit returns booleans, not tristates (§1.2).
   On platforms that return `UNDEFINED`, `getGrantedBy` returns a `HashSet` and its iteration order is unspecified. For a PLAYER-member node
   both `PLAYER` and `ADMIN` match. If `ADMIN` is visited first and `skinsrestorer.admin` is explicitly **denied**, the node is denied even though
   the default group would have granted it. Behaviour can differ between JVM runs.
2. `skinsrestorer.command.skull` (the `/skull` root) is in **no** group. Non-op players therefore cannot use `/skull`, even though every subcommand node
   is in ADMIN. Its description is the `/skin` text (`PERMISSION_COMMAND`).
3. `skinsrestorer.ownskin` is in no group: with per-skin permissions on, ordinary players cannot set their own name's skin unless granted it.
4. `/sr reload`, `/sr purgeolddata`, `/sr dump` nodes are in no group. `skinsrestorer.admin` does **not** grant them on Bukkit (they are not in
   its children), only op status or explicit grants do.
5. The per-skin node uses the **raw input** lower-cased (`Locale.ROOT`): for URL input the node is `skinsrestorer.skin.https://…`; for GUI
   clicks it is the identifier, e.g. `skinsrestorer.skin.sr-recommendation-<id>` or `skinsrestorer.skin.<uuid>` for player skins (08 §4.2).
6. The disabled-skins check compares the **raw input** with `equalsIgnoreCase`; a disabled skin can be reached through another spelling
   (URL, UUID, `sr-recommendation-…`) or from the GUI by identifier.
7. The URL allow-list is a raw `startsWith`: `https://i.imgur.com.evil.example/x.png` passes with the default list.
8. An empty string in any locale suppresses the message silently. Four bundled translations already do this (§6). An admin can rely on it
   in custom files.
9. `getMessageRequired` turns a suppressed message into an empty component. GUI items whose name is suppressed get `setDisplayName("")`, which CraftBukkit treats
   as "no custom name", so the vanilla item name shows.
10. The custom folder accepts **any** `*.json`. A name not starting with `locale_` is treated as English (e.g. `my.json` overrides English).
    `locale_a_b_c.json` throws during load (`parseLocaleStrict`), and that aborts plugin start or reload.
11. A bundled English key with no enum throws, but a custom file's unknown key only warns (§5.1).
12. `/sr reload` never removes previously loaded custom strings (§5.2).
13. `Placeholder.parsed` is used for values that can come from users or the network, such as `timestamp` and `time`. They are date strings, so this
    is harmless in practice, but `page_number` and `platform` are parsed too. A port that substitutes text literally behaves the same for these values.
14. The child `<message>` component inherits the parent's open style. In `ERROR_GENERIC` the child is red unless it sets its own colour. In
    `PREFIX_FORMAT` the text after `] ` is yellow unless the child sets a colour. In the English file every message whose direct parent is
    `PREFIX_FORMAT` starts with its own colour tag, but a translation or custom string without one renders yellow.
15. Command-block output is scheduled to the main thread (`runSync`), so it arrives **after** messages sent synchronously from the same command.
16. Locale `no` never matches Minecraft's `nb_no`; `sr_Latn` never matches anything (§6).
17. `durationFormat` uses `toDaysPart`, so durations of 30+ days stay in days (no months), and sub-second remainders are dropped (`1.9 s` →
    `1 second`).

---

## 11. Called from / calls into

| This area | Interacts with | Where specified |
|---|---|---|
| `sender.sendMessage(Message, resolvers)` | Every command (06), GUI open message `SKINSMENU_OPEN` (08), join notices `OUTDATED`/`UNSUPPORTED_JAVA`/`OFFLINE_MODE_SKIN_WARNING` (09 §1), refresher error `ERROR_PLAYER_REFRESH_NO_MAPPING` (`bk/refresher/MappingSkinRefresher.java:92`, 09 §3) | 06, 08, 09 |
| `SkinPermissionManager.canSetSkin` | `SkinCommand.setSkin` (`:558`), `SkullCommand` (`:211`), `GUIUtils.getGUIPage` (`:75`) | 06, 08 |
| `hasPermission(PermissionRegistry)` | Cloud permission predicates from `@CommandPermission`, the cooldown bypass `BYPASS_COOLDOWN` (`SRCommandManager.java:112`), GUI history and favourites sources (`GUIStorage.java:140,175`) | 06, 08 |
| `MessageConfig` keys `messages.locale`, `messages.consoleLocale`, `messages.disablePrefix`, `messages.perIssuerLocale`, `messages.dateFormat` | Defined and loaded by ConfigMe | storage/API/config spec |
| `CommandConfig` keys `commands.perSkinPermissions`, `commands.perSkinPermissionsConsent`, `commands.disabledSkins.*`, `commands.restrictSkinUrls.*`, `commands.forceDefaultPermissions`; `AdvancedConfig` `advanced.playerHeadChatObjects` | Read here | storage/API/config spec |
| `ValidationUtil.validSkinUrl(input)` | URL detection inside `canSetSkin` | storage/API/config spec (utils) |
| `MineSkinExceptionShared(Message)` | Thrown by `MineSkinAPIImpl` | storage/API/config spec (connections) |
| `SRPlugin.loadLocales()` → `MessageLoader.loadMessages()` | Startup order (09 §1), `/sr reload` (06) | 06, 09 |
| `SRServerPlayer.sendToMessageChannel` / `SRProxyPlayer.sendToMessageChannel` | Proxy plugin messaging, channel `sr:messagechannel` | 09 §4 |
| `BukkitComponentHelper.toLegacy` | GUI titles, names and lore | 08 §5 |
| `SRHelpers.durationFormat` / `formatEpochSeconds` | Cooldown message (06 §2), history/favourites/undo/info timestamps (06), GUI lore (08) | 06, 08 |
