# 06 — Command layer (SkinsRestorer @ 162ed40)

Behavioural spec of every command SkinsRestorer registers, the Incendo Cloud wrapper it uses, and the
user-visible strings each one sends. Write the Rust port from this file. You should not need to open the
Java source.

Paths are relative to `shared/src/main/java/net/skinsrestorer/shared/` unless they start with a module name
(`bukkit/…`, `api/…`). Locale lines are in `shared/src/main/resources/locales/locale.json` (cited as
`locale.json:N`). Cloud library sources are cited by upstream file name (Incendo `cloud` / `cloud-minecraft` /
`cloud-translations`, versions per `gradle/libs.versions.toml:19-39`: cloud-paper 2.0.1, cloud-annotations
2.1.0, cloud-minecraft-extras 2.0.1, processors-cooldown/requirements 1.0.0-rc.1, translations 1.0.0-SNAPSHOT).

---

## 1. Architecture overview

### 1.1 Classes

| Class | Role |
|---|---|
| `commands/SkinCommand.java` | `/skin` tree (player skin management). |
| `commands/SRCommand.java` | `/sr` / `/skinsrestorer` admin tree (full mode). |
| `commands/SRProxyCommand.java` | Reduced `/sr` tree for a backend server in proxy mode (help, status, dump). |
| `commands/SkullCommand.java` | `/skull` tree (gives player heads). |
| `commands/GUICommand.java` | `/skins` (opens the GUI). |
| `commands/SoundProvider.java` | Interface `playSound(SRPlayer)`, plus a `NoopSoundProvider`. Called by the skin applier, not by commands directly. |
| `commands/library/SRCommandManager.java` | Wraps a Cloud `CommandManager`. Registers parsers, annotation modifiers, exception handlers, post-processors, and the storage-backed cooldown manager. |
| `commands/library/SRCommandService.java` | Shared bodies of `/sr status` and `/sr dump`. |
| `commands/library/CommandHelpService.java` | Help output (Cloud `MinecraftHelp`). |
| `commands/library/CustomCooldownProcessor.java` | Post-processor that **only checks** cooldowns. Cooldowns are created manually. |
| `commands/library/PlayerSelector.java` + `types/PlayerSelectorArgumentParser.java` | The `<selector>` argument type. |
| `commands/library/ConsoleOnlyRequirement.java` + `annotations/ConsoleOnly.java` | Requirement: the sender must not be a player. |
| `commands/library/SRMessageException.java` | `IllegalArgumentException` that carries `Function<SkinsRestorerLocale, ComponentString>` (`SRMessageException.java:27-31`). |
| `commands/library/annotations/*` | `@CommandPermission(PermissionRegistry)`, `@CommandDescription(Message)`, `@RootDescription(Message)`, `@SRCooldownGroup(String)`, `@UndismissedOfflineModeWarning(PermissionRegistry)`, `@ConsoleOnly`. |

### 1.2 Sender model

- `SRCommandSender` is any sender. `SRPlayer extends SRCommandSender` is a player. On a proxy the player
  is `SRProxyPlayer`; on a server it is `SRServerPlayer`.
- A Cloud command method whose first parameter is `SRPlayer` has Cloud *sender type* `SRPlayer`. If any
  other sender (console) runs it, Cloud raises `InvalidCommandSenderException`. SR maps that to
  `ONLY_ALLOWED_ON_PLAYER` (see §2.4).
- `sender.sendMessage(Message, TagResolver...)` resolves the message in the sender's locale. If the
  translation is the empty string, **nothing is sent** (`subjects/AbstractSRCommandSender.java:43-51`).
  Console locale = config `messages.consoleLocale` (`AbstractSRCommandSender.java:38-40`). Player
  locale is in 07-subjects-permissions-messages.md.
- Parent wrapping (`subjects/messages/SkinsRestorerLocale.java:71-92`): after a message is deserialised
  from MiniMessage with its resolvers, if `Message.parent != null` the result is placed as `<message>` into
  the parent's template, recursively. If the parent is `PREFIX_FORMAT` and `messages.disablePrefix` is
  true, the prefix is skipped. Parents are declared in `subjects/messages/Message.java:29-218`:
  - `SUCCESS_*` (except the two `*_LINE` keys), `INFO_USE_QUOTES` → `SUCCESS_GENERIC` → `PREFIX_FORMAT`.
  - `ERROR_*` → `ERROR_GENERIC` → `PREFIX_FORMAT`.
  - `NOT_CONNECTED_TO_SERVER`, `ADMINCOMMAND_*` (except `ADMINCOMMAND_INFO_PLAYER`, `_URL_SKIN`,
    `_HARDCODED_SKIN`, `_CUSTOM_SKIN`, `_PLAYER_SKIN`, `_GENERIC`), `COMMAND_SERVER_NOT_ALLOWED_MESSAGE`,
    `PLAYER_HAS_NO_PERMISSION_SKIN`, `PLAYER_HAS_NO_PERMISSION_URL`, `NOT_PREMIUM`,
    `ONLY_ALLOWED_ON_CONSOLE`, `ONLY_ALLOWED_ON_PLAYER`, `INVALID_PLAYER`, `SKIN_COOLDOWN`,
    `MS_UPLOADING_SKIN`, `WAIT_A_MINUTE`, `SKINSMENU_OPEN`, `SKIN_SEARCH_MESSAGE`, `SKIN_EDIT_MESSAGE`,
    `SKIN_UPLOAD_MESSAGE`, `NO_SKIN_DATA`, `OUTDATED`, `UNSUPPORTED_JAVA` → `PREFIX_FORMAT`.
  - No parent (sent raw): `DIVIDER`, `SUCCESS_HISTORY_LINE`, `SUCCESS_FAVOURITES_LINE`,
    `ADMINCOMMAND_INFO_PLAYER`, `ADMINCOMMAND_INFO_URL_SKIN`, `ADMINCOMMAND_INFO_HARDCODED_SKIN`,
    `ADMINCOMMAND_INFO_CUSTOM_SKIN`, `ADMINCOMMAND_INFO_PLAYER_SKIN`, `ADMINCOMMAND_INFO_GENERIC`,
    `COMMAND_UNKNOWN_PLAYER`, `COMMAND_NO_TARGETS_SUPPLIED`, `OFFLINE_MODE_SKIN_WARNING`, all `HELP_*`,
    `PERMISSION_*`, `SKINSMENU_*` (except `SKINSMENU_OPEN`), and `DURATION_*`.
- Locale key = `"skinsrestorer." + enumName.toLowerCase()` (`Message.java:220`).

Wrapper templates:
- `PREFIX_FORMAT` `locale.json:2`: `<yellow>[<dark_green>SkinsRestorer</dark_green>] <message>`
- `SUCCESS_GENERIC` `locale.json:38`: `<dark_green><message>`
- `ERROR_GENERIC` `locale.json:62`: `<dark_red>Error<dark_gray>: <red><message>`

Placeholder kinds: `Placeholder.unparsed` inserts literal text. `Placeholder.parsed` inserts the value
**as MiniMessage**, so tags inside it are interpreted. `Placeholder.component` inserts a ready component.
This spec says which kind each placeholder uses because the difference is visible to users.

### 1.3 The `<skin_head>` placeholder

Most success messages pass `skin_head` =
`AdvancedConfig.emptyIfPlayerHeadChatObjectsDisabled(settings, Component.object(ObjectContents.playerHead().profileProperty(property("textures", value, signature)).build()))`
(for example `SkinCommand.java:189-191`). If config `advanced.playerHeadChatObjects` (default **false**,
`config/AdvancedConfig.java:62`) is false, the placeholder is `Component.empty()`
(`AdvancedConfig.java:64-70`). Otherwise it is a player-head chat object component (MC 1.21.9+ "object"
text component) built from the given texture property. `SkullCommand` also sets `.name(targetName)`
(`SkullCommand.java:190`). A port may render an empty string when the option is off. With the option on,
emit a player-head object text component, or empty if the target client or server cannot handle one.

---

## 2. The Cloud wrapper (`SRCommandManager`)

Constructor `commands/library/SRCommandManager.java:86-219`. The steps run in this order.

### 2.1 Construction steps

1. `commandManager = platform.createCommandManager()` (`:90`). Bukkit: `LegacyPaperCommandManager` with
   `ExecutionCoordinator.commonPoolExecutor()` for execution and `nonSchedulingExecutor()` for
   suggestions. Asynchronous completions are enabled if available
   (`bukkit/src/main/java/net/skinsrestorer/bukkit/SRBukkitAdapter.java:95-115`). **Every command body
   runs off the main thread, on the ForkJoin common pool.** Velocity and the mod platforms use
   `ExecutionCoordinator.asyncCoordinator()` (`velocity/.../SRVelocityAdapter.java:65-76`,
   `mod/common/.../SRModAdapter.java:86-95`). Command bodies call blocking storage and HTTP directly; they
   do not schedule work themselves.
2. `annotationParser = new AnnotationParser<>(commandManager, SRCommandSender.class)` (`:91`).
3. Cooldown repository: `CooldownRepository.mapping(sender -> player.getUniqueId() /* else throw IllegalArgumentException("Only SRPlayer is supported") */, StorageBackendRepository)` (`:92-101`). Profiles are kept in the storage backend (§2.6).
4. A single-thread daemon `ScheduledExecutorService` named `SkinsRestorer-Cooldown-Cleanup` (`:102-105`).
5. `CooldownManager` configuration (`:106-113`):
   - creation listener: schedule `CooldownDeletionTask(group, profile)` after `instance.duration().toSeconds()` seconds.
   - active-cooldown listener: `sender.sendMessage(Message.SKIN_COOLDOWN, Placeholder.parsed("time", SRHelpers.durationFormat(locale, sender, remainingTime)))`.
   - bypass: `!(sender instanceof SRPlayer) || sender.hasPermission(PermissionRegistry.BYPASS_COOLDOWN)`. Console and other non-player senders always bypass. Players bypass with `skinsrestorer.bypasscooldown`.
6. Startup cleanup (`:115-129`): for each UUID in `StorageAdapter.getAllCooldownProfiles()` (or `List.of()` if storage is not loaded, via `reference.getOrDefaultThrowing`, `:221-223`), and for each stored cooldown: `secondsUntilDeletion = (creationTime + duration).getEpochSecond() - SRHelpers.getEpochSecond()`. If `> 0`, schedule deletion after that many seconds. Otherwise delete it now (`StorageAdapter.removeCooldown(uuid, groupName)`). A `StorageException` here becomes a `RuntimeException`, which aborts plugin start.
7. Brigadier, if present: `setNativeNumberSuggestions(true)` and `BrigadierSetting.FORCE_EXECUTABLE = true` (`:131-135`).
8. Caption providers: `TranslationBundle.core(SRCommandSender::getLocale)` and `MinecraftExtrasTranslationBundle.minecraftExtras(SRCommandSender::getLocale)` (`:137-138`). Cloud's own error and help texts are therefore localised by the cloud-translations bundles. The English texts are in §2.4 and §3.
9. Exception handlers (`MinecraftExceptionHandler`, `:140-148`): `.defaultHandlers()`, then two overrides:
   - `InvalidCommandSenderException` → the `ONLY_ALLOWED_ON_PLAYER` message (`:143-144`).
   - `SRMessageException` → the component from `exception.getMessageSupplier().apply(locale)` (`:145-146`). See quirk Q1: parser failures never reach this handler.
   - The caption formatter is MiniMessage.
10. Post-processor A, the proxy server allow-list (`:150-177`). Only acts when the sender is an `SRProxyPlayer`. See §2.5.
11. Post-processor B, `CustomCooldownProcessor` (`:178`). See §2.6.
12. Parsers: `EnumParser.enumParser(SkinVariant.class)` (`:180`). `PlayerSelectorArgumentParser` for `PlayerSelector` (`:181`).
13. Annotation builder modifiers (`:182-210`):
    - `@CommandPermission(p)` → `builder.permission(PredicatePermission.of(CloudKey.of(p.permissionString), c -> c.hasPermission(p)))`.
    - `@UndismissedOfflineModeWarning(p)` → `builder.permission(PredicatePermission.of(key "undismissed_offline_mode_warning", sender -> sender instanceof SRPlayer player && sender.hasPermission(p) && !playerStorage.isOfflineModeWarningDismissed(player.getUniqueId())))`.
    - `@CommandDescription(m)` → `builder.commandDescription(Description.of(m.getKey()))`. The description string is the **locale key**, for example `skinsrestorer.help_skin_set`. Help output translates it (§3).
    - `@SRCooldownGroup(name)` → `builder.meta(CustomCooldownProcessor.META_COOLDOWN_GROUP /* key "cloud:cooldown_duration" */, CooldownGroup.named(name))`.
    - `@RootDescription(m)` → `builder.meta(BUKKIT_DESCRIPTION /* key "bukkit_description" */, legacy-formatted English text of m)`. Cloud-bukkit uses this as the Bukkit `/help` description of the root command.
14. Post-processor C: `RequirementPostprocessor.of(ConsoleOnlyRequirement.REQUIREMENT_KEY, (ctx, req) -> ctx.sender().sendMessage(Message.ONLY_ALLOWED_ON_CONSOLE))`, bound to `@ConsoleOnly` (`:211-218`). `ConsoleOnlyRequirement.evaluateRequirement = !(sender instanceof SRPlayer)` (`ConsoleOnlyRequirement.java:36-39`).

`bukkit/src/main/java/org/incendo/cloud/bukkit/BukkitParsers.java:5-13` shadows the cloud-bukkit class of the
same name with an empty `register` method. As a result **none of Cloud's Bukkit-native parsers (player,
world, …) are registered**, and only SR's own parsers exist.

### 2.2 Execution pipeline order (port this exactly)

For an input line, Cloud does the following:

1. **Tree parse.** Literals are matched case-insensitively against the primary name and its aliases.
   Literal children win over variable children at the same depth. Arguments are parsed. Errors at this
   stage:
   - Root not registered → `NoSuchCommandException`. `MinecraftExceptionHandler` has no handler for it,
     so it is rethrown to the platform, which shows its own "unknown command". Only happens via
     `SRCommandManager.execute` (§4.17).
   - No child matches and the node has no command (or there is input left) → `InvalidSyntaxException`.
   - The command's permission fails → `NoPermissionException`. Cloud checks the permission when it
     resolves the command node, before argument parsing for that node.
   - Wrong sender type → `InvalidCommandSenderException`.
   - Argument parser failure → `ArgumentParseException(cause)`.
2. **Post-processors.** Cloud's `ServicePipeline` sorts implementations: the default implementation first,
   then by execution order, then by registration order. It then **polls from the end**
   (`ServiceSpigot` `queue.sort(null); while ((wrapper = queue.pollLast()) != null)`). The **last
   registered post-processor runs first**, and Cloud's default accepting post-processor runs last. The
   effective order is:
   1. ConsoleOnly requirement (C). If it fails: send `ONLY_ALLOWED_ON_CONSOLE` and interrupt.
   2. Cooldown check (B). If on cooldown: send `SKIN_COOLDOWN` and interrupt.
   3. Proxy server allow-list (A). If blocked: send the message and interrupt.
   4. Command body.
3. Exceptions thrown by the command body are wrapped in `CommandExecutionException` and get the default
   "internal error" handler (§2.4).

### 2.3 Argument types

| Java parameter | Cloud parser | Consumes | Notes |
|---|---|---|---|
| `String x` (no annotation) | `StringParser` SINGLE | one whitespace-delimited token | `/sr drop … <target>`, `/sr info … <input>`, `/sr createcustom <skinName>`, `setcustomname <skinName>` |
| `@Quoted String` | `StringParser` QUOTED | If the input starts with `"` the content up to the closing `"` is taken (regex `"(?<inner>(?:[^"\\]|\\.)*)"`, backslash escapes allowed). The same applies to `'`. Otherwise one token. | `<skinName>`, `<url>`, `<skinInput>` |
| `@Greedy String` | `StringParser` GREEDY | all remaining input, spaces included | `search <searchString>`, `help [query]`, `setcustomname … <displayName>` |
| `int` | `IntegerParser` | one token, range `Integer.MIN_VALUE..Integer.MAX_VALUE` | `purgeolddata <days>` (negative values accepted) |
| `SkinVariant` | `EnumParser` | one token. Case-insensitive match on `CLASSIC` / `SLIM` (`api/.../SkinVariant.java:20-23`). | Suggestions are `classic`, `slim`. |
| `PlayerSelector` | `PlayerSelectorArgumentParser` | one token | §5 |
| `@Nullable SkinVariant` in `[skinVariant]` | optional | | `null` if omitted |
| `[query]` | optional greedy | | `null` if omitted |

### 2.4 Error messages produced by the wrapper

English Cloud captions come from cloud-translations `core/lang/messages.properties` and
`minecraft/extras/lang/messages.properties`. They are formatted by MiniMessage (`ComponentCaptionFormatter.miniMessage()`).

| Situation | Handler | Output (English) |
|---|---|---|
| Console runs a player-only command | SR override `SRCommandManager.java:143-144` | `ONLY_ALLOWED_ON_PLAYER` `locale.json:117`: `<dark_red>Error<dark_gray>: <red>Run this command in the game.` (with prefix) |
| Player runs `@ConsoleOnly` (`/sr purgeolddata`) | requirement post-processor `:211-214` | `ONLY_ALLOWED_ON_CONSOLE` `locale.json:116`: `<dark_red>Error<dark_gray>: <red>Run this command from the console.` (with prefix) |
| Permission predicate false | Cloud default `NoPermissionException` handler | red text: `I'm sorry, but you do not have permission to perform this command.` (`exception.no_permission`) |
| Invalid syntax | Cloud default | red: `Invalid command syntax. Correct command syntax is: <syntax>.` (`exception.invalid_syntax`). `<syntax>` = `"/" + correctSyntax`, gray, with special characters highlighted white (`MinecraftExceptionHandler.createDefaultInvalidSyntaxHandler`). |
| Argument parse failure (any parser, including the selector) | Cloud default `ArgumentParseException` handler | red: `Invalid command argument: <cause>.` (`exception.invalid_argument`). `<cause>` = `getMessage(cause)`, gray if no colour. For Cloud `ParserException`s it is their caption, for example `'<input>' is not one of the following: classic, slim` for the enum, or `'<input>' is not a valid number in the range -2147483648 to 2147483647` for int. For `SRMessageException` see Q1. |
| Exception thrown inside a command body | Cloud default `CommandExecutionException` handler | red: `An internal error occurred while attempting to perform this command.` Hover shows the message and stack trace plus `    Click to copy` (gray italic). Click copies the stack trace. The cause stack trace is printed to stderr. |
| On cooldown | §2.6 | `SKIN_COOLDOWN` `locale.json:119`: `<dark_red>Error<dark_gray>: <red>You can change your skin again in <yellow><time></yellow>.` (with prefix). This text is also used for `/skull`. |
| Proxy: blocked server | §2.5 | `COMMAND_SERVER_NOT_ALLOWED_MESSAGE` `locale.json:110`: `<red>Commands are disabled on the server <server>.` (`<server>` unparsed) |
| Proxy: not connected | §2.5 | `NOT_CONNECTED_TO_SERVER` `locale.json:80`: `<red>You are not connected to any server.` |

**Unknown subcommand.** On `/sr`, `/skull` (partly), and `/skins` there is no catch-all variable child,
so an unknown word gives `InvalidSyntaxException`. The syntax is
`commandSyntaxFormatter.apply(sender, parsedArguments, root)` (`CommandTree.java` 2.0.0 ~L360-366): the
parsed chain followed by the node's children. On `/skin` and `/skull` an unknown first word is **not** an
error. It is taken as `<skinName>` (§4.3, §7.2).

### 2.5 Proxy command-server restriction (post-processor A, `SRCommandManager.java:150-177`)

Applies only when the sender is an `SRProxyPlayer` (Velocity/Bungee). Not applicable to a Pumpkin server,
but kept here for completeness:

1. If `proxy.notAllowedCommandServers.enabled` (default `true`, `config/ProxyConfig.java:32`) is false →
   continue.
2. `currentServer = proxyPlayer.getCurrentServer()`. If it is empty:
   - if `!proxy.notAllowedCommandServers.ifNoServerBlockCommand` (default `true`, `:34`), log debug
     `"Player %s is not connected to any server, so the command will be blocked."`, send
     `NOT_CONNECTED_TO_SERVER`, and interrupt.
   - return. **The condition is inverted: the command is blocked when the option is *false*** (Q7).
3. `inList = proxy.notAllowedCommandServers.list` (default `["auth"]`, `:41`) `.contains(server)`.
   `shouldBlock = proxy.notAllowedCommandServers.allowList (default false, :39) != inList`. If blocked,
   send `COMMAND_SERVER_NOT_ALLOWED_MESSAGE{server}` and interrupt.

This applies to **every** SR command, including `/sr`.

### 2.6 Cooldowns

Groups: `"skin"` (`SkinCommand.java:85-86`, used by every `/skin` subcommand that has `@SRCooldownGroup`)
and `"skull"` (`SkullCommand.java:83-84`).

**Check** (`CustomCooldownProcessor.java:42-70`). It runs before every command whose meta contains a group:
1. No group meta → return.
2. `bypassCooldown(context)` is true (non-player, or has `skinsrestorer.bypasscooldown`) → return.
3. `profile = repository.getProfile(sender)` → `StorageBackedProfile(uuid)`.
4. `instance = profile.getCooldown(group)`. This reads **all** cooldowns from storage
   (`StorageAdapter.getCooldowns(uuid)`) and returns the first whose group name equals the command's group
   name (`SRCommandManager.java:287-294`). The group name is read by reflection from
   `CooldownGroup.NamedCooldownGroup.name` (`:276-285`).
5. If an instance exists: `remaining = Duration.between(now(clock), creationTime + duration)`. Call the
   active listener, which sends `SKIN_COOLDOWN{time}`. Then `ConsumerService.interrupt()`, so the command
   does not run.
   - **Expiry is not compared here.** A cooldown blocks for as long as its row exists in storage. Rows are
     removed by the scheduled `CooldownDeletionTask` or by the startup sweep. A row can therefore still
     block for a moment after it should have expired. `durationFormat` then shows `1 second` (Q5).

**Creation** (`SRCommandManager.setCooldown`, `:229-249`). It is called explicitly by command bodies
through `SkinCommand.setCoolDown` / `SkullCommand.setCoolDown` (`SkinCommand.java:600-604`,
`SkullCommand.java:260-264`):
1. Only if the **sender** is an `SRPlayer`. Console never gets a cooldown. The cooldown is put on the
   *sender*, even when the target is another player.
2. Duration = `Duration.of(config int seconds, SECONDS)`. Build `CooldownInstance{profile, group,
   duration, creationTime = Instant.now(clock)}`. `profile.setCooldown(group, instance)` →
   `StorageAdapter.setCooldown(uuid, groupName, creationTime, duration)` (`:296-300`). This overwrites the
   previous row for that group (storage semantics are in the storage/API/config spec).
3. Fire the creation listeners → schedule deletion after `duration.toSeconds()` seconds
   (`StorageAdapter.removeCooldown(uuid, groupName)`).
4. Cooldowns are created **even for players who have the bypass permission**. Bypass only skips the check.

Config (`config/CommandConfig.java`):

| Key | Default | Range | Used by |
|---|---|---|---|
| `commands.skinChangeCooldown` | 30 | 0..MAX | `/skin` success (`:47`) |
| `commands.skinErrorCooldown` | 5 | 0..MAX | `/skin` failure (`:56`) |
| `commands.skullGetCooldown` | 30 | 0..MAX | `/skull` success (`:54`) |
| `commands.skullErrorCooldown` | 5 | 0..MAX | `/skull` failure (`:57`) |

A value of 0 still writes a row with zero duration. Deletion is scheduled after 0 s, so it is effectively
no cooldown, apart from a tiny race.

**Remaining-time format** (`utils/SRHelpers.java:252-284`):
1. If the duration is negative, zero, or `getSeconds()==0` → use 1 second.
2. `days = toDaysPart`, `hours = toHoursPart`, `minutes = toMinutesPart`, `seconds = toSecondsPart`.
   Sub-second precision is truncated.
3. For each of days, hours, minutes that is `> 0`, append `N` + plain text of `DURATION_DAY`/`DURATION_DAYS`
   (singular iff `N == 1`) + `" "`. Then append seconds if `seconds > 0` **or nothing has been appended
   yet**.
4. `trim()`. English units (`locale.json:184-191`) begin with a space: `" day"`, `" days"`, `" hour"`,
   `" hours"`, `" minute"`, `" minutes"`, `" second"`, `" seconds"`. Examples: `29 seconds`,
   `1 minute 5 seconds`, `2 hours`, `1 second`.
5. The result is inserted with `Placeholder.parsed("time", …)`.

---

## 3. Help generation (`CommandHelpService`)

### 3.1 Root help: `sendRootHelp(sender, name)` (`CommandHelpService.java:37-51`)

Builds `MinecraftHelp` with:
- `commandPrefix = "/" + name + " help"`, for example `/skin help`.
- Message provider = Cloud caption registry with the MiniMessage formatter (cloud-translations help keys below).
- `descriptionDecorator(s, d) = locale.getMessageRequired(s, Message.fromKey(d).orElseThrow())`. The stored
  description key is translated in the sender's locale **without** any parent wrapping, because `HELP_*`
  messages have no parent.
- `commandFilter`: `c.rootComponent().name().equals(name) && !c.commandDescription().description().isEmpty()`.
  Commands without `@CommandDescription` never appear. Those are: `/skin` root, `/skin menu|gui`,
  `/skin notification ignore-cracked-client`, `/sr` root, `/sr docs permissions`, `/skull` root.
- `maxResultsPerPage(Integer.MAX_VALUE)`, so the root help is always one page.
- Then `queryCommands("", sender)`.

### 3.2 Query help: `sendQueryHelp(sender, name, query)` (`:53-66`)

Same as root help, but the page size is the default `6` (`MinecraftHelp.DEFAULT_MAX_RESULTS_PER_PAGE`) and
it calls `queryCommands(query == null ? "" : query, sender)`.

### 3.3 Cloud `MinecraftHelp` behaviour (needed for 1:1 output)

Colours: primary GOLD, highlight GREEN, alternateHighlight YELLOW, text GRAY, accent DARK_GRAY. Header and
footer width is 46.

- `queryCommands(raw)`: if the last space-separated token parses as an int, it is the page number and the
  query is the text before it. Otherwise page = 1 and query = raw.
- The handler (`StandardHelpHandler.query`) works with the list of commands that pass the filter **and**
  that the sender may use: permission passes and the sender type matches. Console is not shown
  player-only commands. The list is sorted by syntax string.
  - Empty query → **index**: every such command.
  - Otherwise the **first query token is matched against root command aliases**, not against
    subcommands. `/skin help set` gives *no results*, while `/skin help skin set` gives the verbose page
    for `skin set …`. (Q3)
  - A prefix match on the root alias without an exact match → index of the matching commands.
  - An exact match → walk the tree by literal and variable tokens. You end at either a verbose single
    command result or a "multiple" result (child list).
- Syntax strings (`StandardCommandSyntaxFormatter`): the literal's **primary name only** (aliases are not
  shown). Required arguments as `<name>`, optional as `[name]`. Example:
  `skin set <skinName> <selector> <skinVariant>`.
- **Index output:**
  1. Paginated header: strikethrough gold `-` × side, then ` Help (<page>/<pages>) `, then the same
     dashes. side = `(46 - len(title)) / 2`.
  2. `Showing search results for query: "/<query>"` (gray, query green).
  3. `└─ Available Commands:` (branch dark gray, text gray).
  4. One line per command: `   ├─ /<syntax>` (`└─` for the last line of the page). The syntax is green,
     with special characters yellow. Hover = translated description (gray). Click =
     `run_command "/<name> help <syntax>"`.
  5. Footer: a plain line of 46 strikethrough dashes when there is only one page. Otherwise
     `[←]` / `[→]` buttons. Their hovers are `Click for previous page` / `Click for next page` and they run
     `"/<name> help [<query> ]<page±1>"`.
  6. Out-of-range page: `Error: Page <page> is not in range. Must be in range [1, <max_pages>]`.
- **Empty index:** basic header ` Help `, then `No results for query: "/<query>"`, then the footer line.
- **Verbose output** (single command): basic header, the "Showing search results" line, then
  `└─ Command: /<syntax>`, then `   ├─ Description: <translated description>` (`└─` if the command has
  only the root component). Then, if it has arguments, `   └─ Arguments:` and for each argument
  `       ├─ <syntax>` + ` (Optional)` if optional. Footer.
- **Multiple output:** paginated header, "Showing search results" line, `└─ /<longest path>`, then one
  line per child suggestion, indented by `len(longestPath)` spaces: `├─ /<suggestion>`. Hover =
  `Click to show help for this command`. Click = `"/<name> help <suggestion>"`.

English help captions (cloud-translations `minecraft/extras/lang/messages.properties`): `help`=`Help`,
`command`=`Command`, `description`=`Description`, `no_description`=`No description`,
`arguments`=`Arguments`, `optional`=`Optional`,
`showing_results_for_query`=`Showing search results for query`,
`no_results_for_query`=`No results for query`, `available_commands`=`Available Commands`,
`click_to_show_help`=`Click to show help for this command`,
`page_out_of_range`=`Error: Page <page> is not in range. Must be in range [1, <max_pages>]`,
`click_for_next_page`=`Click for next page`, `click_for_previous_page`=`Click for previous page`.

> Porting advice: Pumpkin has no Cloud. Reproduce the *index* (root help) faithfully: header, query line,
> "Available Commands", and one clickable line per permitted, sender-compatible, described command, sorted
> by syntax. Implement the query behaviour too, including the root-alias quirk, or document the deviation.

### 3.4 Help-query suggestions (`:68-77`)

`suggestHelpQueries(sender, name)` = `commandManager.createHelpHandler().queryRootIndex(sender).entries()`,
filtered to the root name, mapped to `CommandEntry::syntax`. For example `["skin clear", "skin clear <selector>", …]`.
The suggestions include the root word, which makes the root-alias query work. The filter is not applied
here, so commands without a description (for example `skin menu`) are suggested too. Permission and sender
type still filter.

### 3.5 Custom help (`/skin` only)

If `commands.customHelp.enabled` (default `false`, `CommandConfig.java:106`), then `/skin` **and**
`/skin help [query]` send each line of `commands.customHelp.message` (default
`["<yellow>Skin plugin Help", "<gray>---------------------", "<gray>/skin set <skin> - <yellow>Set your skin"]`,
`:110-114`). Each line is parsed as MiniMessage and sent raw, with no prefix
(`SkinCommand.java:107-111, 126-130`). The config comment says only `/skin` without arguments is changed,
but the code also replaces `/skin help` (Q4).

---

## 4. Commands

Format of each entry: **syntax** · Java method · permission (`@CommandPermission`) · sender type ·
cooldown group · help description key.

Permission nodes are in `subjects/permissions/PermissionRegistry.java:25-60`. Group defaults are in §6.

### 4.0 Registration (which trees exist)

`plugin/SRPlugin.java:109-130`:
- `initCommands()`: always registers `SRCommand`. It registers `SkinCommand` unless
  `commands.disableSkinCommand` (default false, `CommandConfig.java:121`), `SkullCommand` unless
  `commands.disableSkullCommand` (`:128`), and `GUICommand` unless `commands.disableGUICommand` (`:135`).
- `initProxyCommands()`: registers **only** `SRProxyCommand`.

Who calls which:
- Server platforms (`plugin/SRServerPlugin.java:88-138`): if `proxyMode` (§4.0.1) → `initProxyCommands()`
  (`:118`). Otherwise `loadStorage`, `registerAPI`, floodgate, then `initCommands()` (`:131`).
- Proxy platforms (`plugin/SRProxyPlugin.java:42`): always `initCommands()`.
- The config toggles are read once at startup. `/sr reload` does not register or unregister commands.

4.0.1 Proxy-mode detection (`SRServerPlugin.java:63-86`): `server.proxyMode.detection` (ENABLED / DISABLED /
AUTO, default AUTO). AUTO checks the files `enableProxyMode.txt` (→ true) and then `disableProxyMode.txt`
(→ false), each with the warning `"Proxy mode files are deprecated, please use the config file instead."`.
Otherwise it uses `serverAdapter.determineProxy()`.

### 4.1 `/skin` (root)

`SkinCommand.rootCommand` (`:103-114`) · `skinsrestorer.command` (SKIN) · any sender · no cooldown.
1. Increment metrics `SKIN_ROOT_HELP`.
2. If custom help is enabled → send the custom lines (§3.5) and return.
3. `helpService.sendRootHelp(sender, "skin")`.

`@RootDescription(HELP_SKIN)`: `Changes your own skin.` (`locale.json:3`).

### 4.2 `/skin help [query]`

`:121-133` · SKIN · any · no cooldown · desc `HELP_SKIN`. Query is greedy and optional. Suggestions
provider `help_queries_skin` (§3.4).
1. Metrics `SKIN_HELP`.
2. Custom help enabled → custom lines, return.
3. `sendQueryHelp(sender, "skin", query)`.

### 4.3 `/skin <skinName>` and `/skin <skinName> <selector>`

- `/skin <skinName>` → `onSkinSetShort` (`:135-141`) · `skinsrestorer.command.set` (SKIN_SET) · **player
  only** · group `skin` · desc `HELP_SKIN_SET`.
  Calls `onSkinSetOther(player, skinName, PlayerSelector.singleton(player), null)`. This is the 4-argument
  core in §4.9.
- `/skin <skinName> <selector>` → `onSkinSetShortOther` (`:143-149`) · `skinsrestorer.command.set.other`
  (SKIN_SET_OTHER) · **player only** (the first parameter is `SRPlayer`, so console must use
  `/skin set <skin> <selector>`) · group `skin` · desc `HELP_SKIN_SET_OTHER`. Calls
  `onSkinSetOther(player, skinName, selector, null)`.
- `<skinName>` is `@Quoted`. Because literals win, `/skin clear`, `/skin random`, `/skin help` and the
  other subcommand words are never treated as a skin name. Use `/skin set clear` for a skin with such a
  name.

### 4.4 `/skin clear|reset` and `/skin clear|reset <selector>`

- Self: `onSkinClear` (`:151-158`) · `skinsrestorer.command.clear` · player · group `skin` · desc
  `HELP_SKIN_CLEAR`. Increments metrics `SKIN_CLEAR`, then calls the "other" form with the singleton
  selector. The "other" form increments `SKIN_CLEAR` again, so a self-clear counts twice.
- Other: `onSkinClearOther` (`:160-199`) · `skinsrestorer.command.clear.other` · any sender · group `skin` ·
  desc `HELP_SKIN_CLEAR_OTHER`.

Algorithm (`onSkinClearOther`):
1. Metrics `SKIN_CLEAR`.
2. For each `target` UUID in `selector.resolve(sender)`, in order:
   1. `targetPlayer = adapter.getPlayer(sender, target)` (online lookup by UUID).
      `targetName = targetPlayer.name` or else `target.toString()`.
   2. `playerStorage.removeSkinIdOfPlayer(target)` (sets the stored skin identifier to null; storage spec).
   3. try:
      - If the target is online: `property = playerStorage.getSkinForPlayer(target, name)`. This is the
        2-argument default with `isOnlineMode=false` (`api/.../PlayerStorage.java:96-98`). It resolves the
        "natural" skin: premium skin lookup or default skins (storage spec). `newSkin =
        property.orElse(HardcodedSkins.STEVE.getProperty())`.
        `skinApplier.applySkin(player, property.orElse(PropertyUtils.EMPTY_SKIN))`. This applies and plays
        the sound (§8).
      - Otherwise `newSkin = STEVE` (no apply).
      - Send `senderEqual ? SUCCESS_SKIN_CLEAR : SUCCESS_SKIN_CLEAR_OTHER` with `name` (unparsed
        targetName) and `skin_head` (newSkin).
      - `setCoolDown(sender, skinChangeCooldown)`.
   4. catch `DataRequestException`: `logger.severe("Error while clearing skin", e)`, send
      `ERROR_UPDATING_SKIN`, `setCoolDown(sender, skinErrorCooldown)`. **Continue** with the next target.
      Clear is the only loop that does not abort on a failure.

`senderEqual(sender, uuid)` = the sender is an `SRPlayer` and its UUID equals `uuid`. Console is never equal
(`:606-614`).

Messages:
- `SUCCESS_SKIN_CLEAR` `locale.json:48`: `Your skin was cleared. <white><skin_head></white>`
- `SUCCESS_SKIN_CLEAR_OTHER` `:49`: `The skin of <yellow><name></yellow> was cleared. <white><skin_head></white>`
- `ERROR_UPDATING_SKIN` `:68`: `The skin update failed. Try again later.`

### 4.5 `/skin random` and `/skin random <selector>`

- Self (`:201-207`) · `skinsrestorer.command.random` · player · `skin` · `HELP_SKIN_RANDOM`.
- Other (`:209-222`) · `skinsrestorer.command.random.other` · any · `skin` · `HELP_SKIN_RANDOM_OTHER`.

Algorithm:
1. Metrics `SKIN_RANDOM`.
2. `rec = recommendationsState.getRandomRecommendation()`. This is a uniformly random entry of the loaded
   recommendation list, or empty if the list is empty (`connections/RecommendationsState.java:119-125`).
3. Empty → `logger.warning("No random skins available, skipping")` and return. **The sender gets no message
   and no cooldown is set.**
4. `onSkinSetOther(sender, "sr-recommendation-" + rec.getSkinId(), selector)` (3-argument form → §4.9 with
   variant null). `SkinStorageImpl.RECOMMENDATION_PREFIX = "sr-recommendation-"`
   (`storage/SkinStorageImpl.java:56`). The **same** random skin is used for every target. The success
   message's `<skin>` shows the raw `sr-recommendation-<id>` string.

### 4.6 `/skin search <searchString>`

`:224-231` · `skinsrestorer.command.search` · any · `skin` · `HELP_SKIN_SEARCH`. Greedy.
1. Metrics `SKIN_SEARCH`.
2. Send `SKIN_SEARCH_MESSAGE` with `search` = unparsed search string.
No cooldown is **set** by this command. The pre-check still applies because the group meta is present.

`SKIN_SEARCH_MESSAGE` `locale.json:140`:
`<dark_green>Find skins tagged <green><search></green>:<newline><green><hover:show_text:'<dark_green>Click to open'><click:open_url:'https://namemc.com/minecraft-skins/tag/<search>'>https://namemc.com/minecraft-skins/tag/<search></click></hover><newline><newline><aqua>Browse all tags: https://namemc.com/minecraft-skins/tag<newline>Set a skin with its link:<newline>/skin https://namemc.com/skin/`

### 4.7 `/skin edit`

`:233-242` · `skinsrestorer.command.edit` · player · `skin` · `HELP_SKIN_EDIT`.
1. Metrics `SKIN_EDIT`.
2. `prop = adapter.getSkinProperty(player)` (the textures currently on the live game profile) `.orElse(STEVE)`.
3. `url = "https://minecraft.novaskin.me/?skin=%s".formatted(PropertyUtils.getSkinTextureUrl(prop))`.
4. Send `SKIN_EDIT_MESSAGE` with `url` as a **parsed** placeholder.

`locale.json:141`:
`<dark_green>Edit your skin with <u><aqua><hover:show_text:'<dark_green>Click to open'><click:open_url:'<url>'>this online editor</click></hover></aqua></u>.<newline><dark_green>Learn how to apply the edited skin:<newline><green><hover:show_text:'<dark_green>Click to open'><click:open_url:'https://skinsrestorer.net/skinedit'>https://skinsrestorer.net/skinedit</click></hover>`

### 4.8 `/skin upload`

`:244-249` · `skinsrestorer.command.set.url` (SKIN_SET_URL) · player · **no cooldown group** ·
`HELP_SKIN_UPLOAD`. Sends `SKIN_UPLOAD_MESSAGE` `locale.json:142`:
`<dark_green>Upload your skin at <u><aqua><hover:show_text:'<dark_green>Click to open upload page'><click:open_url:'https://skinsrestorer.net/upload'>https://skinsrestorer.net/upload</click></hover></aqua></u>`

### 4.9 `/skin set|select <skinName> [<selector> [<skinVariant>]]` and the set core

- `set|select <skinName>` (`:316-322`) · `skinsrestorer.command.set` · player · `skin` · `HELP_SKIN_SET`
  → `onSkinSetOther(player, skinName, singleton)`.
- `set|select <skinName> <selector>` (`:324-330`) · `skinsrestorer.command.set.other` · any · `skin` ·
  `HELP_SKIN_SET_OTHER` → the 4-argument form with variant null.
- `set|select <skinName> <selector> <skinVariant>` (`:332-354`) · `skinsrestorer.command.set.other` ·
  any · `skin` · `HELP_SKIN_SET_OTHER`. The variant can only be given together with an explicit selector.
  For yourself, give your own name as the selector, which requires `.set.other`.

**Core `onSkinSetOther(sender, skinName, selector, variant)`** (`:336-354`):
1. Metrics `SKIN_SET`.
2. For each `target` in `selector.resolve(sender)`:
   1. `targetPlayer = adapter.getPlayer(sender, target)`. `targetName` = name, or the UUID string.
   2. `applied = setSkin(sender, target, skinName, variant, insertHistory=true)`.
   3. Empty → **`return`**. Remaining targets are skipped.
   4. Send `senderEqual ? SUCCESS_SKIN_CHANGE : SUCCESS_SKIN_CHANGE_OTHER` with `name` (unparsed),
      `skin` (unparsed **raw input string**), and `skin_head` (applied property).

**`setSkin(sender, target, input, variant, insertHistory)`** (`:556-598`):
1. `permissionManager.canSetSkin(sender, input)` (§4.9.1). If it returns a message → send it and return
   empty. **No cooldown is set.**
2. try:
   1. If `ValidationUtil.validSkinUrl(input)` → send `MS_UPLOADING_SKIN`.
   2. `opt = skinStorage.findOrCreateSkinData(input, variant)` (storage spec). It sanitises namemc URLs,
      parses the `player:` / `custom:` prefixes, looks up hardcoded, custom, URL and player data, and
      otherwise creates the skin (MineSkin for URLs, Mojang for names, recommendation for the
      `sr-recommendation-` prefix). It returns `Optional<InputDataResult{identifier, property}>`.
   3. Empty → send `NOT_PREMIUM`, return empty. **No error cooldown is set** because this returns before
      step 5.
   4. `targetPlayer = adapter.getPlayer(sender, target)`.
      `playerStorage.setSkinIdOfPlayer(target, identifier)`. If online →
      `skinApplier.applySkin(player, property)` (sound, §8).
   5. `setCoolDown(sender, skinChangeCooldown)`.
   6. If `insertHistory && targetPlayer online && senderEqual(sender, target)` →
      `playerStorage.pushToHistory(target, HistoryData.of(SRHelpers.getEpochSecond(), identifier))`. The
      push is skipped if the top entry equals this identifier, or if `commands.maxHistoryLength <= 0`.
      History is then trimmed (storage spec). A skin that another player sets for you, or that is set
      while you are offline, does not enter your history.
   7. Return `Optional.of(property)`.
3. catch `DataRequestException e` → `ComponentHelper.sendException(e, sender, locale, logger)` (§4.9.2).
4. catch `MineSkinException e` → `logger.debug(SEVERE, "Could not generate skin url: %s".formatted(input), e)`,
   then send `ERROR_INVALID_URLSKIN`. **The specific MineSkin message (`ERROR_MS_FULL`, …) is discarded.**
5. After a caught exception: `setCoolDown(sender, skinErrorCooldown)`, return empty.

**4.9.1 `SkinPermissionManager.canSetSkin(sender, input)`** (`subjects/permissions/SkinPermissionManager.java:36-60`).
The checks run in this order on the **raw input** (the prefix is not stripped and namemc URLs are not
sanitised):
1. Per-skin permissions are active iff `commands.perSkinPermissions` (default false, `CommandConfig.java:88`)
   **and** `commands.perSkinPermissionsConsent` equalsIgnoreCase `"I will follow the rules"`
   (`CommandConfig.java:72, 80`; `SkinPermissionManager.java:62-68`). If active, and the sender lacks
   `skinsrestorer.skin.<input.toLowerCase(Locale.ROOT)>` (`PermissionRegistry.forSkin`, `:70-72`), and
   NOT (the sender has `skinsrestorer.ownskin` and is a player and input equalsIgnoreCase the player's own
   name) → `PLAYER_HAS_NO_PERMISSION_SKIN`.
2. `commands.disabledSkins.enabled` (default false, `:70`) and the input equalsIgnoreCase any entry of
   `commands.disabledSkins.list` (default `["steve","owner"]`, `:71`), and no `skinsrestorer.bypassdisabled`
   → `ERROR_SKIN_DISABLED`.
3. If `validSkinUrl(input)`:
   - no `skinsrestorer.command.set.url` → `PLAYER_HAS_NO_PERMISSION_URL`.
   - `commands.restrictSkinUrls.enabled` (default false, `:58`) and the input does **not** `startsWith` any
     entry of `commands.restrictSkinUrls.list` → `ERROR_SKINURL_DISALLOWED`. Default list (`:60-69`):
     `https://i.imgur.com`, `http://i.imgur.com`, `https://storage.googleapis.com`,
     `http://storage.googleapis.com`, `https://cdn.discordapp.com`, `http://cdn.discordapp.com`,
     `https://textures.minecraft.net`, `http://textures.minecraft.net`.
4. Otherwise allowed.

`ValidationUtil.validSkinUrl(s)` (`utils/ValidationUtil.java:46-53`): true if `s` starts with
`"skinsrestorer-axolotl://"`, or if `URI.create(s).toURL()` succeeds with protocol exactly `http` or
`https` (`SRHelpers.parseURL`, `utils/SRHelpers.java:166-172`). Java URI parsing rules apply: spaces and
illegal characters make it invalid. The protocol comparison is case-sensitive after Java lower-cases the
scheme.

**4.9.2 `ComponentHelper.sendException(t, sender, locale, logger)`** (`subjects/messages/ComponentHelper.java:94-106`):
- If `t` is a `TranslatableException` (only `MineSkinExceptionShared` is one) → its own message key with
  args.
- Otherwise `logger.warning("An unexpected error occurred while executing a command", t)` and send
  `ERROR_GENERIC` with `message` = **unparsed** `getRootCause(t).getMessage()` (`SRHelpers.java:63-69`
  walks `getCause()` to the bottom). Example output: `[SkinsRestorer] Error: Failed to get UUID for player: Foo`.
  If the root cause has a null message, the placeholder is the text `null` (inferred; Java string
  conversion of null).
- Message empty → nothing is sent.

Messages:
- `SUCCESS_SKIN_CHANGE` `locale.json:40`: `Your skin changed. <white><skin_head></white>`
- `SUCCESS_SKIN_CHANGE_OTHER` `:41`: `You changed the skin of <yellow><name></yellow>. <white><skin_head></white>`
- `MS_UPLOADING_SKIN` `:120`: `<dark_green>Uploading the skin. This can take a few minutes.`
- `NOT_PREMIUM` `:115`: `<dark_red>Error<dark_gray>: <red>No paid Minecraft account has this name.`
- `ERROR_INVALID_URLSKIN` `:71`: `The skin URL or file format is invalid.<newline><red>Upload the skin on this page:<newline><red><underlined><hover:show_text:'<dark_green>Click to open'><click:open_url:'https://skinsrestorer.net/upload'>https://skinsrestorer.net/upload</click></hover></underlined>.`
- `PLAYER_HAS_NO_PERMISSION_SKIN` `:113`: `<dark_red>Error<dark_gray>: <red>You do not have permission to use this skin.`
- `PLAYER_HAS_NO_PERMISSION_URL` `:114`: `<dark_red>Error<dark_gray>: <red>You do not have permission to use skin URLs.`
- `ERROR_SKIN_DISABLED` `:66`: `This skin is disabled by an administrator.`
- `ERROR_SKINURL_DISALLOWED` `:67`: `The administrator does not allow skin URLs from this domain.`
- `ERROR_GENERIC` `:62` (see §1.2).

### 4.10 `/skin url <url> [skinVariant]`

`:356-368` · `skinsrestorer.command.set.url` · player · `skin` · `HELP_SKIN_SET_URL`. `<url>` is `@Quoted`.
1. Metrics `SKIN_URL`.
2. `!validSkinUrl(url)` → send `ERROR_INVALID_URLSKIN`, return. **No cooldown is set.**
3. `onSkinSetOther(player, url, singleton(player), skinVariant)` → §4.9. Metrics `SKIN_SET` is also
   incremented.

`skinVariant` null means "let MineSkin or the stored URL index decide" (storage spec). `INFO_USE_QUOTES`
(`locale.json:39`) is defined but **never sent**. The `quotesHelpCache` field in `SRCommand.java:92` is
unused.

### 4.11 `/skin update|refresh` and `/skin update|refresh <selector>`

- Self (`:251-257`) · `skinsrestorer.command.update` · player · `skin` · `HELP_SKIN_UPDATE`.
- Other (`:259-314`) · `skinsrestorer.command.update.other` · any · `skin` · `HELP_SKIN_UPDATE_OTHER`.

Algorithm:
1. Metrics `SKIN_UPDATE`.
2. For each `target`:
   1. `targetPlayer`, `targetName` as before.
   2. try:
      1. `currentSkin = online ? playerStorage.getSkinIdForPlayer(target, name)` (2-argument, isOnlineMode
         false. Includes premium and default lookups when no skin is set, which may do network I/O)
         `: playerStorage.getSkinIdOfPlayer(target)` (stored only).
      2. If present:
         - `SkinType.PLAYER` → `updated = skinStorage.updatePlayerSkinData(skin.getPlayerUniqueId())`.
           This forces a fresh Mojang profile fetch, ignoring expiry (`SkinStorageImpl.java:96-98`). If
           empty → send `ERROR_UPDATING_SKIN` and **`return`**. Remaining targets are skipped and **no
           cooldown is set**. Otherwise `newSkin = updated`.
         - Other types (URL / CUSTOM / LEGACY) → `newSkin = skinStorage.getSkinDataByIdentifier(skin).orElse(STEVE)`.
           Nothing is refetched.
      3. Else `newSkin = STEVE`.
      4. If online: `newActive = currentSkin.isEmpty() ? empty : playerStorage.getSkinForPlayer(target, name)`.
         `newSkin = newActive.orElse(STEVE)`.
         `skinApplier.applySkin(player, newActive.orElse(PropertyUtils.EMPTY_SKIN))` (sound).
      5. Send `senderEqual ? SUCCESS_UPDATING_SKIN : SUCCESS_UPDATING_SKIN_OTHER` with `name` and
         `skin_head` (newSkin).
      6. `setCoolDown(sender, skinChangeCooldown)`.
   3. catch `DataRequestException` → `sendException`, `setCoolDown(sender, skinErrorCooldown)`. The loop
      continues.

Messages: `SUCCESS_UPDATING_SKIN` `locale.json:50`: `Your skin was updated. <white><skin_head></white>`.
`SUCCESS_UPDATING_SKIN_OTHER` `:51`: `The skin of <yellow><name></yellow> was updated. <white><skin_head></white>`.
`ERROR_UPDATING_URL` / `ERROR_UPDATING_CUSTOMSKIN` / `ERROR_PLAYER_REFRESH_NO_MAPPING` are defined but
never used by commands.

### 4.12 `/skin undo|revert` and `/skin undo|revert <selector>`

- Self (`:370-376`) · `skinsrestorer.command.undo` · player · `skin` · `HELP_SKIN_UNDO`.
- Other (`:378-422`) · `skinsrestorer.command.undo.other` · any · `skin` · `HELP_SKIN_UNDO_OTHER`.

Algorithm:
1. Metrics `SKIN_UNDO`.
2. For each `target`:
   1. `targetPlayer` / `targetName`.
   2. `h = playerStorage.getTopOfHistory(target, 0)`. This returns empty if `0 >= commands.maxHistoryLength`,
      otherwise the newest entry (`storage/PlayerStorageImpl.java:77-91`). Empty → send `ERROR_NO_UNDO`
      and **`return`**.
   3. `current = playerStorage.getSkinIdOfPlayer(target)`. If present and `current.equals(h.identifier)`:
      1. `h2 = getTopOfHistory(target, 1)`. Empty → `ERROR_NO_UNDO`, `return`.
      2. `playerStorage.removeFromHistory(target, h)`. This removes by **timestamp**:
         `removePlayerHistory(uuid, timestamp)` (`PlayerStorageImpl.java:136-138`).
      3. `h = h2`.
   4. `applied = setSkin(sender, target, h.identifier.getIdentifier(), h.identifier.getSkinVariant(), insertHistory=false)`.
      This runs the full permission and disabled-skin checks again on the identifier string. For a
      PLAYER-type identifier that string is the player's UUID string. Empty → `return`.
   5. Send `senderEqual ? SUCCESS_SKIN_UNDO : SUCCESS_SKIN_UNDO_OTHER` with `name` (unparsed), `skin`
      (component = `ComponentHelper.convertJsonToComponent(skinStorage.resolveSkinName(h.identifier))`;
      see storage spec: the last known name for players, the URL, or the custom display name /
      recommendation name), `timestamp` (**parsed** `SRHelpers.formatEpochSeconds(settings, h.timestamp,
      sender.getLocale())`), and `skin_head` (applied).

Timestamp format (`SRHelpers.java:234-241`):
`new SimpleDateFormat(messages.dateFormat /* default "dd MMMM yyyy", MessageConfig.java:54 */, senderLocale).format(new Date(ms))`.

Messages: `ERROR_NO_UNDO` `locale.json:64`: `You have no previous skin to restore.`
`SUCCESS_SKIN_UNDO` `:42`: `Your skin returned to <yellow><skin></yellow> from <yellow><timestamp></yellow>. <white><skin_head></white>`.
`SUCCESS_SKIN_UNDO_OTHER` `:43`: `The skin of <yellow><name></yellow> returned to <yellow><skin></yellow> from <yellow><timestamp></yellow>. <white><skin_head></white>`.

### 4.13 `/skin history` and `/skin history <selector>`

- Self (`:424-430`) · `skinsrestorer.command.undo` (the **undo** permission) · player · `skin` · desc
  `HELP_SKIN_UNDO` (shown in help as "Restores your previous skin.").
- Other (`:432-458`) · `skinsrestorer.command.undo.other` · any · `skin` · desc `HELP_SKIN_UNDO_OTHER`.

Algorithm:
1. Metrics `SKIN_HISTORY`.
2. For each `target`:
   1. `list = playerStorage.getHistoryEntries(target, 0, Integer.MAX_VALUE)`. The effective limit is
      `maxHistoryLength`. Order is as the storage returns it (newest first, per storage spec).
   2. Empty → send `ERROR_NO_HISTORY`, **`return`**.
   3. Send `DIVIDER`.
   4. For each entry: `resolved = skinStorage.getSkinDataByIdentifier(entry.identifier).orElse(STEVE)`.
      Send `SUCCESS_HISTORY_LINE` with `timestamp` (parsed, formatted as above), `skin_id` (**parsed**
      `identifier.getIdentifier()`), `skin` (component, resolveSkinName), and `skin_head` (resolved).
   5. Send `DIVIDER`.
- **No cooldown is set** by history. The pre-check still applies.

Messages:
- `DIVIDER` `locale.json:81`: `<dark_aqua>----------------------------------------------`
- `ERROR_NO_HISTORY` `:77`: `You have no skin history.`
- `SUCCESS_HISTORY_LINE` `:60`: `<dark_green>- <hover:show_text:'<dark_green>Click to use <yellow><skin></yellow>'><click:run_command:/skin set "<skin_id>"><yellow><skin></yellow></click></hover> from <yellow><timestamp></yellow> <white><skin_head></white>`

### 4.14 `/skin favourite` and `/skin favourite <selector>` (toggle)

- Self (`:460-466`) · `skinsrestorer.command.favourite` · player · `skin` · `HELP_SKIN_FAVOURITE`.
- Other (`:468-505`) · `skinsrestorer.command.favourite.other` · any · `skin` · `HELP_SKIN_FAVOURITE_OTHER`.

Algorithm:
1. Metrics `SKIN_FAVOURITE`.
2. For each `target`:
   1. `targetPlayer` / `targetName`.
   2. `current = playerStorage.getSkinIdOfPlayer(target)` (explicitly set skin only). Empty → send
      `ERROR_NO_SKIN_TO_FAVOURITE`, **`return`**.
   3. `resolved = getSkinDataByIdentifier(current).orElse(STEVE)`.
   4. `fav = playerStorage.getFavouriteData(target, current)`. This searches the first
      `commands.maxFavouriteLength` favourites.
   5. If present: `playerStorage.removeFavourite(target, fav.identifier)`. Send
      `senderEqual ? SUCCESS_SKIN_UNFAVOURITE : SUCCESS_SKIN_UNFAVOURITE_OTHER` with `name`, `skin`
      (component resolveSkinName(current)), `timestamp` (parsed, fav.timestamp), and `skin_head`.
   6. Else: `playerStorage.addFavourite(target, FavouriteData.of(SRHelpers.getEpochSecond(), current))`.
      This silently does nothing if `maxFavouriteLength <= 0` or the skin is already a favourite. After
      adding, the list is trimmed to the max. Send `SUCCESS_SKIN_FAVOURITE` / `_OTHER` with `name`,
      `skin`, and `skin_head`. **The message is sent even if nothing was stored** (Q10).
- No cooldown is set.

Config: `commands.maxHistoryLength` default `SharedGUI.HEAD_COUNT_PER_PAGE`,
`commands.maxFavouriteLength` default `HEAD_COUNT_PER_PAGE * 5` (`CommandConfig.java:94, 100`).
HEAD_COUNT_PER_PAGE is in 08-gui.md.

Messages:
- `ERROR_NO_SKIN_TO_FAVOURITE` `locale.json:65`: `You have no skin to add to your favourites.`
- `SUCCESS_SKIN_FAVOURITE` `:44`: `You added <yellow><skin></yellow> to your favourites. <white><skin_head></white>`
- `SUCCESS_SKIN_FAVOURITE_OTHER` `:45`: `You added <yellow><skin></yellow> to the favourites of <yellow><name></yellow>. <white><skin_head></white>`
- `SUCCESS_SKIN_UNFAVOURITE` `:46`: `You removed <yellow><skin></yellow> from your favourites. It was added on <yellow><timestamp></yellow>. <white><skin_head></white>`
- `SUCCESS_SKIN_UNFAVOURITE_OTHER` `:47`: `You removed <yellow><skin></yellow> from the favourites of <yellow><name></yellow>. It was added on <yellow><timestamp></yellow>. <white><skin_head></white>`

### 4.15 `/skin favourites` and `/skin favourites <selector>` (list)

- Self (`:507-513`) · `skinsrestorer.command.favourite` · player · `skin` · desc `HELP_SKIN_FAVOURITE`.
- Other (`:515-541`) · `.favourite.other` · any · `skin` · `HELP_SKIN_FAVOURITE_OTHER`.

Same as history (§4.13), with these differences: metrics `SKIN_FAVOURITES`, and
`list = playerStorage.getFavouriteEntries(target, 0, Integer.MAX_VALUE)`. **An empty list sends
`ERROR_NO_HISTORY`** ("You have no skin history."), not `ERROR_NO_FAVOURITES`. **Each line uses
`SUCCESS_HISTORY_LINE`**, not `SUCCESS_FAVOURITES_LINE`. Both texts are currently identical
(`locale.json:60-61`). `ERROR_NO_FAVOURITES` `:78` (`You have no favourite skins.`) is never sent.

### 4.16 `/skin menu|gui`

`:543-547` · `skinsrestorer.command.gui` (SKINS) · player · no group · **no description** (hidden from
help).
→ `commandManager.execute(player, "skins")`. This dispatches `/skins` through the full Cloud pipeline
again (`SRCommandManager.java:251-253`), so permission and processors apply. If `/skins` is not
registered (`disableGUICommand`), the `NoSuchCommandException` has no Minecraft handler and is lost in the
returned future. The player sees nothing.

### 4.17 `/skin notification ignore-cracked-client`

`:549-554` · permission = the `@UndismissedOfflineModeWarning(SKIN)` predicate: the sender is a player,
has `skinsrestorer.command`, **and** `!playerStorage.isOfflineModeWarningDismissed(uuid)` · player · no
group · no description.
1. `playerStorage.setOfflineModeWarningDismissed(uuid, true)`.
2. Send `SUCCESS_OFFLINE_MODE_SKIN_WARNING_IGNORED` `locale.json:59`: `You will no longer see the offline-mode launcher warning.`

Running it again after dismissal fails the permission predicate. The player gets Cloud's no-permission
message, and the command is hidden from completion. The command is the click target of
`OFFLINE_MODE_SKIN_WARNING` (`locale.json:143`, `…<click:run_command:/skin notification ignore-cracked-client>hide</click>…`).
That warning is sent by `listeners/OfflineModeWarningService.java:71` (see 09-platform-login-apply.md).

### 4.18 `/skins`

`GUICommand.onDefault` (`commands/GUICommand.java:46-54`) · root literal `skins`, no aliases ·
`skinsrestorer.command.gui` · player · no cooldown · desc and root desc `HELP_SKINS` (`Opens the skins GUI.`).
1. Send `SKINSMENU_OPEN` `locale.json:122`: `<dark_green>Opening the skins menu...`
2. `platformAdapter.openGUI(player, sharedGUI.createGUIPage(player, guiStorage.getGUIPage(player, 0, PageType.SELECT)))`.
   Page index 0, the SELECT page type. On Bukkit, `openGUI` opens the inventory on the player's thread
   (`SRBukkitAdapter.java:185-189`). See 08-gui.md.
3. Metrics `SKIN_GUI`.

There is no `/skins help` and no subcommand. Any extra argument is invalid syntax.

### 4.19 `/sr|skinsrestorer` (root) and `/sr help [query]`

`SRCommand.java:112-128` · `skinsrestorer.admincommand` (SR) · any. Root → `sendRootHelp(sender, "sr")`.
Help → `sendQueryHelp(sender, "sr", query)` with suggestions `help_queries_sr`. Description and root
description: `HELP_SR` `Admin commands for SkinsRestorer.` (`locale.json:5`). There is no custom-help
override.

### 4.20 `/sr reload`

`:130-148` · `skinsrestorer.admincommand.reload` · any · `HELP_SR_RELOAD` (`Reloads the configuration file.`).
1. `plugin.loadConfig()` (re-reads config.yml and runs the config sanity checks).
2. try `plugin.loadLocales()`. On `IOException`: `logger.severe("Failed to load locales", e)`.
3. try `plugin.loadStorage()`. On `InitializeException`: `logger.severe("Failed to load storage", e)`.
4. Send `SUCCESS_ADMIN_RELOAD` `locale.json:58`: `The configuration and locale files were reloaded.`
   This is sent **even if steps 2 or 3 failed**.

### 4.21 `/sr docs permissions`

`:150-169` · SR permission · any · no description (hidden). It prints Markdown table rows as plain-text
components:
1. For each `PermissionRegistry` in enum order: ``| `<node>` | <plain English-locale-of-sender description> |``.
2. For each `PermissionGroup` (PLAYER, ADMIN): ``| `<base>` / `<wildcard>` | <description> | `<parent base perms…>`, `<child nodes…>` |``.
   The children are joined with `", "`, each wrapped in backticks.

### 4.22 `/sr status`

`:171-176` → `SRCommandService.executeStatus` (`library/SRCommandService.java:53-94`) ·
`skinsrestorer.admincommand.status` · any · `HELP_SR_STATUS`.
1. Send `ADMINCOMMAND_STATUS_CHECKING` `locale.json:82`: `<gray>Running service checks...`
2. Send `DIVIDER`.
3. `response = serviceCheckerService.checkServices()` (blocking HTTP; see the storage/API/config spec). For
   each result message: if `!success || dev.debug` (`config/DevConfig.java:29`), send the message string
   parsed as MiniMessage, raw.
4. `ADMINCOMMAND_STATUS_UUID_API` `:83`: `<gray>Available UUID APIs: <count>/<total>`. The values are
   parsed: success and total counts of type UUID.
5. `ADMINCOMMAND_STATUS_PROFILE_API` `:84`: `<gray>Available profile APIs: <count>/<total>` (type PROFILE).
6. If `allFullySuccessful()` → `ADMINCOMMAND_STATUS_WORKING` `:85`:
   `<green>All required services are available.` Else if `minOneServiceUnavailable()` →
   `ADMINCOMMAND_STATUS_BROKEN` `:87` `<red>All required services are unavailable. You cannot request new skins.`
   followed by `ADMINCOMMAND_STATUS_FIREWALL` `:88`
   `<red>A firewall probably blocks the required connections.<newline>Read https://skinsrestorer.net/firewall for help.`
   Else `ADMINCOMMAND_STATUS_DEGRADED` `:86`
   `<yellow>Some required services are unavailable. Some features will not work.`
7. `DIVIDER`.
8. `ADMINCOMMAND_STATUS_SUMMARY_VERSION` `:89`: `<gray>SkinsRestorer <gold>v<version>` (`BuildData.VERSION`).
9. `ADMINCOMMAND_STATUS_SUMMARY_SERVER` `:90`: `<gray>Server: <gold><version>` (`adapter.getPlatformVersion()`;
   on Bukkit `server.getVersion()`).
10. If an `SRServerPlugin` exists (server platforms only): `ADMINCOMMAND_STATUS_SUMMARY_PROXYMODE` `:91`
    `<gray>Proxy Mode: <gold><proxy_mode>` (`"true"`/`"false"`).
11. `ADMINCOMMAND_STATUS_SUMMARY_COMMIT` `:92`: `<gray>Commit: <gold><hash>` (`BuildData.COMMIT_SHORT`).
12. `DIVIDER`.

All placeholders here are `parsed`. All these keys have the prefix parent (except DIVIDER).

`minOneServiceUnavailable` and the other result helpers belong to the connections spec. The naming is
confusing: the "broken" branch is taken when `minOneServiceUnavailable()` returns true.

### 4.23 `/sr drop|remove player <target>`

`:178-197` · `skinsrestorer.admincommand.drop` · any · `HELP_SR_DROP` (`Removes player or skin data from the database.`).
`<target>` is a single-word string. Algorithm:
1. try: `id = cacheStorage.getUUID(target, false)` (name → UUID via cache or Mojang; storage spec).
   - Empty → send `ADMINCOMMAND_DROP_PLAYER_NOT_FOUND{player=unparsed target}`, return.
   - `playerStorage.removeSkinIdOfPlayer(id)`.
2. catch `DataRequestException` → send `ADMINCOMMAND_DROP_UUID_ERROR`, return. Nothing is logged.
3. Send `SUCCESS_ADMIN_DROP{type="player", target=target}` (both unparsed).

A UUID cannot be passed as `<target>` (it is looked up as a name). History, favourites and the cached skin
are untouched. The online player's applied skin does not change.

Messages: `ADMINCOMMAND_DROP_PLAYER_NOT_FOUND` `locale.json:93`: `<red>Player <yellow><player></yellow> not found.`.
`ADMINCOMMAND_DROP_UUID_ERROR` `:95`: `<red>SkinsRestorer failed to get the player UUID from Mojang.`.
`SUCCESS_ADMIN_DROP` `:57`: `Removed <type> data for <target>.`

### 4.24 `/sr drop|remove skin <target>`

`:199-215` · same permission and description.
1. `opt = skinStorage.findSkinData(target)` (lookup only, never creates; storage spec).
2. Empty → `ADMINCOMMAND_DROP_SKIN_NOT_FOUND{skin=unparsed target}` `locale.json:94`:
   `<red>Skin <yellow><skin></yellow> not found.`, return.
3. `skinStorage.removeSkinData(result.getIdentifier())`. It dispatches on type: PLAYER → `removePlayerSkinData`,
   URL → `removeURLSkinData(url, variant)`, CUSTOM → `removeCustomSkinData`, LEGACY → `removeLegacySkinData`
   (`SkinStorageImpl.java:396-404`). Hardcoded skins resolve to CUSTOM identifiers, so "removing" one
   deletes a non-existent custom row.
4. `SUCCESS_ADMIN_DROP{type="skin", target}`.

### 4.25 `/sr info|props|lookup player <input>`

`:217-225` · `skinsrestorer.admincommand.info` · any · `HELP_SR_INFO` (`Shows information about a player or skin.`).
1. Send `ADMINCOMMAND_INFO_CHECKING` `locale.json:96`: `<gray>Collecting requested data...`
2. Send `DIVIDER`.
3. `getPlayerInfoMessage(input)` (`:244-257`):
   - `UUIDUtils.tryParseUniqueId(input)` (§5.3). Empty → `ADMINCOMMAND_INFO_INVALID_UUID` `:98`:
     `<red>Enter a player UUID.`
   - `playerStorage.getSkinIdOfPlayer(uuid)`. Present → `ADMINCOMMAND_INFO_PLAYER` `:97` (no prefix):
     `<gray>Player UUID: <gold><uuid><newline><gray>Skin Identifier: <gold><identifier><newline><gray>Skin Variant: <gold><variant><newline><gray>Skin Type: <gold><type>`
     with all values **parsed**: uuid string, `identifier.getIdentifier()`, `String.valueOf(variant)`
     (`"null"`, `CLASSIC` or `SLIM`, upper case), and `skinType.toString()` (`PLAYER`/`URL`/`CUSTOM`/`LEGACY`).
     Absent → `ADMINCOMMAND_INFO_NO_SET_SKIN` `:99`: `<red>This player has no assigned skin.`
4. Send `DIVIDER`.

### 4.26 `/sr info|props|lookup skin <input>`

`:227-242`, `:259-329` · same permission and description.
1. try: `message = getSkinInfoMessage(input)`. **All lookups happen first, before the "Collecting…" line
   is sent.**
   - If `validSkinUrl(input)` (the raw input; namemc URLs are not sanitised):
     1. `idx = StorageAdapter.getURLSkinIndex(input)`. Empty → `NO_SKIN_DATA`.
     2. `data = StorageAdapter.getURLSkinData(input, idx.variant)`. Present → `ADMINCOMMAND_INFO_URL_SKIN`
        `locale.json:100`: `<gray>URL Skin: <gold><click:open_url:'<url>'><url></click><newline><gray>MineSkin ID: <gold><mine_skin_id>`
        (url = input, parsed; mine_skin_id parsed), then the generic block (below). Absent → `NO_SKIN_DATA`.
   - Else:
     1. `HardcodedSkins.getHardcodedSkin(input)` present → `ADMINCOMMAND_INFO_HARDCODED_SKIN` `:101`:
        `<gray>Hardcoded Skin: <gold><skin>` (skin = identifier string, parsed) plus generic.
     2. `StorageAdapter.getCustomSkinData(input)` (raw, not lower-cased) present →
        `ADMINCOMMAND_INFO_CUSTOM_SKIN` `:102`: `<gray>Custom Skin: <gold><skin>` (skin = input) plus generic.
     3. `cacheStorage.getUUID(input, false)` empty → `NO_SKIN_DATA`.
     4. `StorageAdapter.getPlayerSkinData(uuid)` present → `ADMINCOMMAND_INFO_PLAYER_SKIN` `:103`:
        `<gray>Player Skin: <gold><skin><newline><gray>Timestamp: <gold><timestamp><newline><gray>Expires: <gold><expires>`.
        `skin` = input. `timestamp = formatEpochSeconds(data.timestamp)`.
        `expires = formatEpochSeconds(data.timestamp + storage.skinExpiresAfter minutes * 60)`
        (`config/StorageConfig.java:60`, default 15). All parsed. Then generic. Absent → `NO_SKIN_DATA`.
2. Send `ADMINCOMMAND_INFO_CHECKING`, then `DIVIDER`, then the message(s), then `DIVIDER`.
3. catch `StorageException | DataRequestException` → `logger.severe("Failed to get data", e)`, send
   `ERROR_GENERIC` **with no `<message>` resolver**. The `<message>` tag is then left unresolved: MiniMessage
   renders an unknown tag as literal text, so the result is roughly `Error: <message>` (inference) (Q11).

Generic block `sendGenericSkinInfoMessage` (`:259-274`): `profile = PropertyUtils.getSkinProfileData(prop)`,
`url = getSkinTextureUrl`, `variant = getSkinVariant(prop).name().toLowerCase()`,
`uuid = UUIDUtils.convertToDashed(profile.profileId)`, `name = profile.profileName`,
`request_time = formatEpochMillis(profile.timestamp)` (milliseconds). It sends `ADMINCOMMAND_INFO_GENERIC` `:104`:
`<gray>Texture URL: <gold><click:open_url:'<url>'><url></click><newline><gray>Variant: <gold><variant><newline><gray>Profile UUID: <gold><uuid><newline><gray>Profile Name: <gold><name><newline><gray>Request time: <gold><request_time>`
(all parsed).

`NO_SKIN_DATA` `:144`: `<dark_red>Error<dark_gray>: <red>No skin data was found.` (with prefix).

### 4.27 `/sr applyskin <selector>`

`:331-348` · `skinsrestorer.admincommand.applyskin` · any · `HELP_SR_APPLY_SKIN` (`Reapplies the skin of a target player.`).
For each `target`:
1. `targetPlayer = adapter.getPlayer(sender, target)`. Offline → `continue`, silently.
2. try `skinApplier.applySkin(player)`. This is the 1-argument form: `playerStorage.getSkinForPlayer(uuid, name)`,
   then apply `orElse(EMPTY_SKIN)`, which plays the sound (`shared/api/SharedSkinApplier.java:47-52`).
   Send `SUCCESS_ADMIN_APPLYSKIN{player=unparsed name}` `locale.json:54`: `The player skin was refreshed.`
   The text does not use `<player>`.
3. catch `DataRequestException` → `sendException`. The loop continues.

No cooldown. `ERROR_ADMIN_APPLYSKIN` is never used.

### 4.28 `/sr createcustom <skinName> <skinInput> [<skinVariant>]`

`:350-377` · `skinsrestorer.admincommand.createcustom` · any · `HELP_SR_CREATE_CUSTOM` (`Creates a custom server-wide skin.`).
`<skinName>` is a single word. `<skinInput>` is `@Quoted`. The variant is a separate overload (the
3-argument form).
1. try `resp = skinStorage.findOrCreateSkinData(skinInput, variant)`.
2. Empty → send `NOT_PREMIUM`, return.
3. `skinStorage.setCustomSkinData(skinName, resp.property)`. The name is lower-cased
   (`CustomSkinData.sanitizeCustomSkinName`) and stored with displayName null. **Any existing display name
   is lost.**
4. Send `SUCCESS_ADMIN_CREATECUSTOM{skin=unparsed skinName as typed}` `locale.json:55`:
   `The skin <yellow><skin></yellow> was created.`
5. catch `DataRequestException | MineSkinException` → `sendException`. MineSkin errors are translated here,
   for example `ERROR_MS_FULL` `:73`, `ERROR_MS_API_FAILED` `:74`, `ERROR_MS_API_KEY_INVALID` `:75`,
   `ERROR_INVALID_URLSKIN`.

There is no `canSetSkin` check, no URL validation, no `MS_UPLOADING_SKIN` message, and no cooldown.

### 4.29 `/sr setcustomname <skinName> <displayName>`

`:379-392` · `skinsrestorer.admincommand.createcustom` · any · desc `HELP_SR_CREATE_CUSTOM`. `<displayName>`
is greedy.
1. `cs = ComponentHelper.parseMiniMessageToJsonString(displayName)`. MiniMessage from the admin is
   interpreted.
2. try `skinStorage.setCustomSkinDisplayName(skinName, cs)` (lower-cases the name). If no such custom skin
   exists it throws **`IllegalArgumentException("Skin not found")`** (`SkinStorageImpl.java:210-218`), which
   is *not* caught. Cloud shows "An internal error occurred while attempting to perform this command." with
   the stack-trace hover (Q12).
3. Send `SUCCESS_ADMIN_SETCUSTOMNAME{skin=unparsed skinName, display_name=component}` `locale.json:56`:
   `The skin <yellow><skin></yellow> is now named <yellow><display_name></yellow>.`
4. catch `StorageException` → `sendException` (ERROR_GENERIC with the root-cause message).

### 4.30 `/sr purgeolddata <days>`

`:394-404` · `@ConsoleOnly` · `skinsrestorer.admincommand.purgeolddata` · any sender type, but the
requirement rejects players · `HELP_SR_PURGE_OLD_DATA` (`Removes skin data older than the specified number of days.`).
`skinStorage.purgeOldSkins(days)`. It computes `Instant.now().minus(days, DAYS).getEpochSecond()` and calls
`StorageAdapter.purgeStoredOldSkins(ts)`. It returns true unless a `StorageException` occurs, in which case
it logs `"Failed to purge old skins"` (`SkinStorageImpl.java:424-435`).
- true → `ADMINCOMMAND_PURGEOLDDATA_SUCCESS` `locale.json:105`: `<green>Old skin data was removed.`
- false → `ADMINCOMMAND_PURGEOLDDATA_ERROR` `:106`: `<dark_red>SkinsRestorer failed to remove the old skin data.`

Permission is checked during parse, before the console-only requirement. A player without the node gets
"no permission". A player with it gets `ONLY_ALLOWED_ON_CONSOLE`.

### 4.31 `/sr dump`

`:406-411` → `SRCommandService.executeDump` (`SRCommandService.java:96-109`) · `skinsrestorer.admincommand.dump`
· any · `HELP_SR_DUMP` (`Uploads support data to bytebin.lucko.me.`).
1. Send `ADMINCOMMAND_DUMP_UPLOADING` `locale.json:107`: `<green>Uploading data to bytebin.lucko.me...`
2. try `key = dumpService.dump()` (connections spec).
   - Present → `ADMINCOMMAND_DUMP_SUCCESS{url=parsed "https://bytebin.lucko.me/" + key}` `:108`:
     `<green>Support data uploaded: <yellow><click:open_url:'<url>'><url></click>`
   - Empty → `ADMINCOMMAND_DUMP_ERROR` `:109`: `<red>SkinsRestorer failed to upload support data to bytebin.lucko.me.`
3. catch `IOException | DataRequestException` → `logger.severe("Failed to dump data", e)`, then `ADMINCOMMAND_DUMP_ERROR`.

### 4.32 Proxy-mode `/sr` (`SRProxyCommand`)

`commands/SRProxyCommand.java:41-80`. Same root and aliases `sr|skinsrestorer`, root description `HELP_SR`.
Only these are registered: root (SR → root help), `help [query]` (SR, `HELP_SR`), `status`
(SR_STATUS → §4.22), and `dump` (SR_DUMP → §4.31). In proxy mode `/skin`, `/skull` and `/skins` are not
registered on the backend at all.

### 4.33 `/skull` (root) and `/skull help [query]`

`SkullCommand.java:100-116` · `skinsrestorer.command.skull` (SKULL) · any. Root → `sendRootHelp(sender, "skull")`.
Help → `sendQueryHelp` with suggestions `help_queries_skull`, desc `HELP_SKULL` (`Gives you a skull.`,
`locale.json:23`). `HELP_SKULL_HELP` (`:24`) is unused. **SKULL is in no permission group** (§6), so on
Bukkit it defaults to op.

### 4.34 `/skull <skinName>`, `/skull <skinName> <selector>`

- `<skinName>` (`:118-124`) · `skinsrestorer.admincommand.skull.get` · player · group `skull` ·
  `HELP_SKULL_GET` → `onSkullGetOther(player, skinName, singleton, null)`.
- `<skinName> <selector>` (`:126-132`) · `skinsrestorer.admincommand.skull.get.other` · **player** ·
  `skull` · `HELP_SKULL_GET_OTHER`.

### 4.35 `/skull random`, `/skull random <selector>`

- Self (`:134-140`) · `skinsrestorer.admincommand.skull.random` · player · `skull` · `HELP_SKULL_RANDOM`.
- Other (`:142-154`) · `skinsrestorer.admincommand.skull.random.other` · any · `skull` · `HELP_SKULL_RANDOM_OTHER`.
Same as §4.5: no recommendation → log warning `"No random skins available, skipping"` and return
silently. Otherwise call `onSkullGetOther(sender, "sr-recommendation-" + id, selector)`.

### 4.36 `/skull get|give <skinName> [<selector> [<skinVariant>]]`

- `get|give <skinName>` (`:156-162`) · `.skull.get` · player · `skull` · `HELP_SKULL_GET`.
- `get|give <skinName> <selector>` (`:164-170`) · `.skull.get.other` · any · `skull` · `HELP_SKULL_GET_OTHER`.
- `get|give <skinName> <selector> <skinVariant>` (`:172-194`) · `.skull.get.other` · any · `skull` · `HELP_SKULL_GET_OTHER`.

**Core `onSkullGetOther(sender, skinName, selector, variant)`** (`:176-194`). There is no metrics call.
For each target:
1. `targetPlayer` / `targetName`.
2. `given = giveSkull(sender, target, skinName, variant)`. Empty → **`return`**.
3. Send `senderEqual ? SUCCESS_SKULL_GET : SUCCESS_SKULL_GET_OTHER` with `name` (unparsed), `skin`
   (unparsed raw input), and `skin_head` (player-head object with `.name(targetName)` and the property).

**`giveSkull(sender, target, input, variant)`** (`:209-258`):
1. `canSetSkin(sender, input)`. The **skin** permission rules apply to skulls too, including
   `skinsrestorer.command.set.url` for URLs and the disabled-skin list. If it returns a message → send it
   and return empty. No cooldown.
2. try:
   1. URL → `MS_UPLOADING_SKIN`.
   2. `opt = skinStorage.findOrCreateSkinData(input, variant)`. Empty → `NOT_PREMIUM`, return empty (no
      cooldown).
   3. `targetPlayer = adapter.getPlayer(sender, target)`. Offline → return empty **silently** (`// TODO: Send message`),
      with no cooldown. Offline UUID targets therefore stop the whole loop.
   4. `itemName = PLAYER/LEGACY/CUSTOM → input` (raw input, for example `"Notch"` or
      `"sr-recommendation-…"`), `URL → "Custom skull"`.
   5. `adapter.giveSkullItem(target, new GiveSkullChannelPayload(ComponentHelper.convertPlainToJson(itemName), PropertyUtils.getSkinTextureHash(property)))`.
      On Bukkit: build a PLAYER_HEAD ItemStack, set its skull texture from the hash, set the display name
      to the legacy-formatted name, and call `inventory.addItem`. Overflow is silently dropped
      (`SRBukkitAdapter.java:137-148`). On a proxy it is a plugin message to the backend. See
      09-platform-login-apply.md.
   6. `setCoolDown(sender, skullGetCooldown)`.
   7. Return the property.
3. catch `DataRequestException` → `sendException`. catch `MineSkinException` → debug log
   `"Could not generate skin url: %s"` and send `ERROR_INVALID_URLSKIN`.
4. `setCoolDown(sender, skullErrorCooldown)`, return empty.

Skulls never touch player storage or history, and never play a sound.

Messages: `SUCCESS_SKULL_GET` `locale.json:52`: `You received a skull. <white><skin_head></white>`.
`SUCCESS_SKULL_GET_OTHER` `:53`: `You gave <yellow><name></yellow> a skull. <white><skin_head></white>`.

### 4.37 `/skull url <url> [skinVariant]`

`:196-207` · `skinsrestorer.admincommand.skull.get.url` · player · `skull` · `HELP_SKULL_GET_URL`.
1. `!validSkinUrl(url)` → `ERROR_INVALID_URLSKIN`, return (no cooldown).
2. `onSkullGetOther(player, url, singleton, variant)`. `canSetSkin` additionally requires
   `skinsrestorer.command.set.url`. The `.skull.get.url` permission alone is not enough.

### 4.38 Command and alias summary table

| Input | Perm node | Sender | Group |
|---|---|---|---|
| `/skin` | skinsrestorer.command | any | – |
| `/skin help [query]` | skinsrestorer.command | any | – |
| `/skin <skin>` | skinsrestorer.command.set | player | skin |
| `/skin <skin> <sel>` | skinsrestorer.command.set.other | player | skin |
| `/skin clear\|reset` | skinsrestorer.command.clear | player | skin |
| `/skin clear\|reset <sel>` | skinsrestorer.command.clear.other | any | skin |
| `/skin random` | skinsrestorer.command.random | player | skin |
| `/skin random <sel>` | skinsrestorer.command.random.other | any | skin |
| `/skin search <text…>` | skinsrestorer.command.search | any | skin |
| `/skin edit` | skinsrestorer.command.edit | player | skin |
| `/skin upload` | skinsrestorer.command.set.url | player | – |
| `/skin update\|refresh` | skinsrestorer.command.update | player | skin |
| `/skin update\|refresh <sel>` | skinsrestorer.command.update.other | any | skin |
| `/skin set\|select <skin>` | skinsrestorer.command.set | player | skin |
| `/skin set\|select <skin> <sel>` | skinsrestorer.command.set.other | any | skin |
| `/skin set\|select <skin> <sel> <variant>` | skinsrestorer.command.set.other | any | skin |
| `/skin url <url> [variant]` | skinsrestorer.command.set.url | player | skin |
| `/skin undo\|revert` | skinsrestorer.command.undo | player | skin |
| `/skin undo\|revert <sel>` | skinsrestorer.command.undo.other | any | skin |
| `/skin history` | skinsrestorer.command.undo | player | skin |
| `/skin history <sel>` | skinsrestorer.command.undo.other | any | skin |
| `/skin favourite` | skinsrestorer.command.favourite | player | skin |
| `/skin favourite <sel>` | skinsrestorer.command.favourite.other | any | skin |
| `/skin favourites` | skinsrestorer.command.favourite | player | skin |
| `/skin favourites <sel>` | skinsrestorer.command.favourite.other | any | skin |
| `/skin menu\|gui` | skinsrestorer.command.gui | player | – |
| `/skin notification ignore-cracked-client` | predicate (§4.17) | player | – |
| `/skins` | skinsrestorer.command.gui | player | – |
| `/sr\|skinsrestorer` | skinsrestorer.admincommand | any | – |
| `/sr help [query]` | skinsrestorer.admincommand | any | – |
| `/sr reload` | skinsrestorer.admincommand.reload | any | – |
| `/sr docs permissions` | skinsrestorer.admincommand | any | – |
| `/sr status` | skinsrestorer.admincommand.status | any | – |
| `/sr drop\|remove player <name>` | skinsrestorer.admincommand.drop | any | – |
| `/sr drop\|remove skin <input>` | skinsrestorer.admincommand.drop | any | – |
| `/sr info\|props\|lookup player <uuid>` | skinsrestorer.admincommand.info | any | – |
| `/sr info\|props\|lookup skin <input>` | skinsrestorer.admincommand.info | any | – |
| `/sr applyskin <sel>` | skinsrestorer.admincommand.applyskin | any | – |
| `/sr createcustom <name> <input> [variant]` | skinsrestorer.admincommand.createcustom | any | – |
| `/sr setcustomname <name> <display…>` | skinsrestorer.admincommand.createcustom | any | – |
| `/sr purgeolddata <days>` | skinsrestorer.admincommand.purgeolddata | console only | – |
| `/sr dump` | skinsrestorer.admincommand.dump | any | – |
| `/skull` / `/skull help [query]` | skinsrestorer.command.skull | any | – |
| `/skull <skin>` | skinsrestorer.admincommand.skull.get | player | skull |
| `/skull <skin> <sel>` | skinsrestorer.admincommand.skull.get.other | player | skull |
| `/skull random` | skinsrestorer.admincommand.skull.random | player | skull |
| `/skull random <sel>` | skinsrestorer.admincommand.skull.random.other | any | skull |
| `/skull get\|give <skin>` | skinsrestorer.admincommand.skull.get | player | skull |
| `/skull get\|give <skin> <sel> [variant]` | skinsrestorer.admincommand.skull.get.other | any | skull |
| `/skull url <url> [variant]` | skinsrestorer.admincommand.skull.get.url | player | skull |

There are no other subcommands at this commit. There is no `/sr setskinall`, `/sr props` as a separate
command (it is an alias of info), or `/sr purge` other than `purgeolddata`.

---

## 5. Player selector (`<selector>`)

### 5.1 Parse (`library/types/PlayerSelectorArgumentParser.java:44-107`)

1. `start = input.cursor()`. `string = input.readString()` reads one whitespace-delimited token.
2. `players = platform.getOnlinePlayers(sender)`. On Bukkit this is all online players, with no visibility
   filter (`SRBukkitAdapter.java:248-250`).
3. Split `string` on the regex `\+`. This is Java `split`: trailing empty strings are dropped, leading and
   middle empties are kept. For each part `p`:
   1. `p` equalsIgnoreCase `"-all"` → add `Selector(ALL_PLAYERS)` and continue.
   2. `p` equalsIgnoreCase `"-random"` → add `Selector(RANDOM_PLAYER)` and continue.
   3. `UUIDUtils.tryParseUniqueId(p)` present → add `UniqueId(uuid)` and continue. The player may be
      offline.
   4. The first online player whose name **equals** `p` (case-sensitive) → add `Player` and continue.
   5. The first online player whose name **equalsIgnoreCase** `p` → add `Player` and continue.
   6. Otherwise: move the cursor back to the start of this part, and fail with
      `SRMessageException(COMMAND_UNKNOWN_PLAYER{name=unparsed p})`. `locale.json:111`:
      `Unknown player: <name>` (no parent). Offline player names are **not** accepted. Use a UUID.
4. If at least one part was resolved → success. Otherwise (for example the input `"+"`, which splits to
   an empty array) set the cursor to `start` and fail with `SRMessageException(COMMAND_NO_TARGETS_SUPPLIED)`.
   `locale.json:112`: `Enter at least one target player.`
5. `@a`, `@p`, `@r`, `@s` and other vanilla selectors are **not** supported. They are parsed as names and
   give "Unknown player: @a".

See Q1 for how these failures are actually displayed.

### 5.2 Resolve (`library/PlayerSelector.java:32-72`)

Runs when the command executes, not when it is parsed:
- Results go into a `LinkedHashSet<UUID>` in token order, so duplicates are removed and first-seen order
  is kept.
- `Player(p)` → `p.uuid`. `UniqueId(u)` → `u`.
- `ALL_PLAYERS` → the UUIDs of all online players.
- `RANDOM_PLAYER` → one uniformly random online player (`SRHelpers.getRandomEntry(Collection)`,
  `SRHelpers.java:135-146`). **With nobody online, `nextInt(0)` throws `IllegalArgumentException`**, which
  surfaces as Cloud's internal-error message.
- `PlayerSelector.singleton(player)` is used for the "self" forms.
- `-all` with nobody online resolves to an empty set. The loop does nothing and no message is sent.

### 5.3 `UUIDUtils.tryParseUniqueId(s)` (`utils/UUIDUtils.java:26-41`)

`UUID.fromString(s)`. Java accepts lenient forms with 5 dash-separated hex groups of any length up to the
limits, for example `1-1-1-1-1`. On failure, if `len == 32`, dashes are inserted at 8, 12, 16 and 20 and
parsing is retried. Otherwise empty.

### 5.4 Suggestions (`:109-131`)

Candidates are `"-all"`, `"-random"`, then the names of online players. If the sender is a player, only
players it `canSee` are included. `last` = the remaining input after the last `+`, and `prefix` = the input
up to and including the last `+`. A candidate `n` is suggested as `prefix + n` if
`n.toLowerCase(ROOT).startsWith(last.toLowerCase(ROOT))`.

Other suggestion providers: help queries (§3.4), enum values (`classic`, `slim`). Cloud gives no
suggestions for string arguments, so there are none for `<skinName>`.

---

## 6. Permissions (node strings and defaults)

Full model: 07-subjects-permissions-messages.md. The nodes are in `PermissionRegistry.java:25-60` (§4.38).
`forSkin(name)` = `skinsrestorer.skin.<name>`. Also `skinsrestorer.bypasscooldown`,
`skinsrestorer.bypassdisabled`, `skinsrestorer.ownskin`.

Groups (`PermissionGroup.java:29-69`):
- **PLAYER**: base `skinsrestorer.player`, wildcard `skinsrestorer.command.*`. Grants SKIN, SKIN_SET,
  SKIN_SET_URL, SKIN_CLEAR, SKIN_UNDO, SKIN_FAVOURITE, SKIN_RANDOM, SKIN_UPDATE, SKIN_SEARCH, SKIN_EDIT,
  and SKINS. This is the default group.
- **ADMIN**: base `skinsrestorer.admin`, wildcard `skinsrestorer.admincommand.*`, parent PLAYER. Grants SR,
  all `*_OTHER` skin nodes, SR_STATUS, SR_DROP, SR_INFO, SR_APPLY_SKIN, SR_CREATE_CUSTOM, all SKULL_GET* and
  SKULL_RANDOM* nodes, BYPASS_COOLDOWN, and BYPASS_DISABLED.
- **In no group:** SKULL (`skinsrestorer.command.skull`), SR_RELOAD, SR_PURGE_OLD_DATA, SR_DUMP, OWN_SKIN.

`Permission.checkPermission(predicate)` (`subjects/permissions/Permission.java:33-58`):
1. If the platform answers TRUE or FALSE for the node itself, use that answer.
2. If it is UNDEFINED, go through each group that grants the node. The DEFAULT group (PLAYER) → true.
   Otherwise the group's base node's explicit answer, then the wildcard's explicit answer.
3. Otherwise false.

On Bukkit the predicate is `Tristate.fromBoolean(sender.hasPermission(p))`
(`bukkit/.../wrapper/WrapperCommandSender.java:55-57`), so it is never UNDEFINED. Defaults come from the
registered Bukkit permissions instead. Group base and wildcard nodes are registered with default TRUE for
PLAYER and OP for ADMIN, with the children set. Individual nodes are registered with Bukkit's default (OP)
(`bukkit/.../SRBukkitInit.java:242-259`). On platforms without default permissions,
`commands.forceDefaultPermissions` (default true, `CommandConfig.java:40`) makes the platform answer
UNDEFINED, so the group logic grants PLAYER nodes to everyone (see 07).

---

## 7. Parsing and dispatch details a re-implementation must match

1. Literal vs variable: at each level literal children are tried first (case-insensitive, with aliases).
   `/skin <x>` is the fallback for any first word that is not a literal.
2. In `/skin` the reserved first words are `help`, `clear`, `reset`, `random`, `search`, `edit`,
   `upload`, `update`, `refresh`, `set`, `select`, `url`, `undo`, `revert`, `history`, `favourite`,
   `favourites`, `menu`, `gui`, and `notification`. In `/skull` they are `help`, `random`, `get`, `give`,
   and `url`.
3. `/skin <skin> <selector>` vs `/skin <skin>`: these are chosen by the number of tokens. Extra tokens
   after the last argument cause invalid syntax, for example `/skin a b c`. The exception is a greedy
   argument.
4. Quoting: `<skinName>`, `<url>`, `<skinInput>` accept `"..."` or `'...'` containing spaces. Escaped
   quotes inside are allowed by the regex. Unquoted values read up to the next whitespace, and URLs work
   unquoted. On Paper with Brigadier the client-side highlighter may mark `:` or `/` in unquoted quoted-mode
   strings as errors, which is why `INFO_USE_QUOTES` exists. Cloud still parses them server-side
   (inference).
5. Permission is evaluated per command. Cloud's no-permission message appears when the matched command's
   permission fails. A sender lacking `skinsrestorer.command` can still run `/skin set x` if they have
   `skinsrestorer.command.set`. Each command node carries its own permission, and the root permission
   only guards `/skin` with no arguments.
6. The sender-type check happens in Cloud *before* the post-processors. Console `/skin x` gives
   `ONLY_ALLOWED_ON_PLAYER`, not a cooldown.
7. Metrics counter increments (`MetricsCounter.CommandType.*`) are noted per command. They are harmless to
   omit.

---

## 8. Sound playback

- `SoundProvider.playSound(player)` is called **only** from `SharedSkinApplier.applySkin(P, SkinProperty)`
  after `access.applySkin(...)` (`shared/api/SharedSkinApplier.java:59-65`). Every overload funnels
  there: `applySkin(P)` and `applySkin(P, SkinIdentifier)` (the latter only if data exists). From commands
  this covers `/skin set|url|random|undo|<skin>` (target online), `/skin clear`, `/skin update` (target
  online), and `/sr applyskin`. The sound plays for the **target** player, not the sender, and it plays
  even when the "applied" property is `EMPTY_SKIN`. Success or failure of the command does not matter.
  There is no failure sound. Skull commands never play a sound.
- Bukkit implementation (`bukkit/.../utils/SoundUtil.java:37-59`):
  1. `server.sound.enabled` (default `true`, `config/ServerConfig.java:53`) false → return.
  2. `sound = server.sound.value` (default `"ENTITY_PLAYER_TELEPORT, 0.7"`, `:59`).
     `record = SoundParser.parse(sound)`. Null → `logger.warning("Invalid sound value in config: %s")` and
     return.
  3. Debug log `"Playing sound for player: %s"`. Play `XSound.of(record.sound)` in category
     `record.category` with volume and pitch, **to that player only** (at the player's location).
- `SoundParser.parse(s)` (`shared/sound/SoundParser.java:134-196`):
  1. Null, empty, or equalsIgnoreCase `"none"` → null (sound disabled).
  2. Remove all spaces, then split on `,`. The custom splitter drops empty segments between consecutive
     commas but keeps a trailing segment (`:37-65`).
  3. Part 0 = name. A leading `~` → `publicSound = true` and the `~` is stripped. Empty →
     `IllegalArgumentException("No sound name specified: " + s)`.
  4. `category@name`: the category is upper-cased, default `"MASTER"`. The name is upper-cased, then
     `withSound` lower-cases it again.
  5. Part 1 = volume float (default 1.0). Part 2 = pitch float (default 1.0). Part 3 = seed long. A bad
     number → `NumberFormatException("Invalid number '<x>' for sound volume|pitch|seed '<s>'")`. This is
     thrown, not logged.
  - The default value gives sound `entity_player_teleport`, volume 0.7, pitch 1.0, category MASTER.
  - A Pumpkin port maps `entity_player_teleport` to `minecraft:entity.player.teleport`. XSound maps
    legacy and modern names.
- Proxies and Velocity/Bungee use `NoopSoundProvider`.

---

## 9. Quirks and edge cases

- **Q1 – The selector error shows "null".** `PlayerSelectorArgumentParser` returns
  `ArgumentParseResult.failure(new SRMessageException(…))`. Cloud wraps it in
  `ArgumentParseException(cause)` (`CommandTree.java` 2.0.0 L615). `ExceptionController.handleException`
  walks only the class hierarchy of the thrown exception and never its `getCause()`. So SR's
  `SRMessageException` handler (`SRCommandManager.java:145-146`) does not fire. The default
  `ArgumentParseException` handler runs and prints `Invalid command argument: <cause>.`, where `<cause>`
  comes from `getMessage(cause)`. `SRMessageException` is built by a Lombok constructor with no super
  message, so `getMessage()` is null and Cloud prints the literal `null`. The probable visible result is
  red `Invalid command argument: null.`, derived from reading the code and not verified in game. The
  intent is `Unknown player: <name>` or `Enter at least one target player.`. **Recommendation:** implement
  the intended messages, and wrap them in `Invalid command argument: … .` only if byte-exact parity with
  the bug is wanted.
- **Q2 – A failed target aborts the loop.** In set, undo, history, favourite, favourites and every skull
  command, a failure for one target `return`s and the rest are skipped. Clear, update (DataRequest path)
  and applyskin continue. Update's `ERROR_UPDATING_SKIN` path also returns.
- **Q3 – Help queries match root names.** `/skin help set` → "No results for query: "/set"".
  `/skin help skin set` works. Tab-completion suggestions include the root word.
- **Q4 – Custom help also replaces `/skin help …`,** even though the config comment says it does not.
- **Q5 – Cooldown expiry depends on row deletion.** The check does not compare the end time; it relies
  on the deletion task. If the scheduler is late, the player sees "1 second". If the deletion task fails
  (storage error), the cooldown stays until the next startup sweep. The cooldown is stored per sender, so
  an admin setting other players' skins goes on cooldown themselves unless bypassed. Bypass players still
  get rows written.
- **Q6 – Which failures set the error cooldown.** Only exception paths do: DataRequest or MineSkin in
  setSkin and giveSkull, DataRequest in clear and update. `canSetSkin` refusals, `NOT_PREMIUM` (unknown
  player), invalid URL, `ERROR_NO_UNDO`, `ERROR_UPDATING_SKIN` from `updatePlayerSkinData`-empty, offline
  skull target, and random with no recommendations set **no cooldown at all**. Search, edit, history,
  favourite and favourites never set any cooldown, but they are still *blocked* by an existing `skin`
  cooldown. Upload, menu and notification are never blocked.
- **Q7 – Proxy `ifNoServerBlockCommand` is inverted** (§2.5).
- **Q8 – Console and short forms.** `/skin <skin> <selector>` and `/skull <skin> <selector>` are
  player-only. Console must use `/skin set …` or `/skull get …`.
- **Q9 – `history` and `favourites` cross-wiring.** `history` uses the undo permissions and the undo help
  text. `favourites` (list) uses `ERROR_NO_HISTORY` and `SUCCESS_HISTORY_LINE`.
- **Q10 – A favourite add can report success without storing.** This happens when
  `maxFavouriteLength <= 0`, and also when the list was full and the trim removed the new entry (storage
  semantics).
- **Q11 – `/sr info skin` storage error** sends `ERROR_GENERIC` without a `message` resolver. Also,
  "Collecting requested data..." is printed *after* the (possibly slow) lookup.
- **Q12 – `/sr setcustomname` on a missing skin** gives Cloud's internal-error message with a stack trace
  in the hover, because the `IllegalArgumentException` is uncaught.
- **Q13 – Per-skin permission uses the raw input.** URLs need `skinsrestorer.skin.<lowercased url>`.
  `player:Foo` needs `skinsrestorer.skin.player:foo`. Random skins need
  `skinsrestorer.skin.sr-recommendation-<id>`. Undo of a player skin needs
  `skinsrestorer.skin.<uuid-string>`. The disabled list is also compared against the raw input.
- **Q14 – Undo of a PLAYER-type history entry** calls `setSkin` with the UUID string as input, which goes
  through `findOrCreateSkinData(uuidString)`. Whether a UUID string resolves is up to the storage layer
  (storage/API/config spec). The history line's click command `/skin set "<uuid>"` relies on the same
  thing.
- **Q15 – Success messages show the raw input.** `<skin>` in `SUCCESS_SKIN_CHANGE_OTHER` and in skull
  messages is the raw input, which can be a URL or `sr-recommendation-…`. Undo and favourite use the
  resolved display name.
- **Q16 – `/skin clear` for an offline target** shows a Steve head, and nothing is reapplied. `/skin update`
  for an offline target with a custom skin only reads data.
- **Q17 – `/sr drop player` takes names only, looked up via Mojang/cache.** It only clears the skin id;
  the online skin stays until the next apply.
- **Q18 – `/sr createcustom` resets the display name** set earlier by `setcustomname`.
- **Q19 – `-random` with nobody online** gives an internal error (§5.2). `-all` with nobody online does
  nothing silently.
- **Q20 – `@a` / `@p` are not selectors** here. Only `-all`, `-random`, names, UUIDs, and `+`-joined
  combinations work.
- **Q21 – Threading.** Bodies run on async executors. Several storage reads and writes and network calls
  happen without synchronisation, and two concurrent commands from the same player can interleave. The
  cooldown is written only after success or failure, so two rapid commands can both pass the cooldown
  check (race).
- **Q22 – Unused message keys** (do not invent behaviour for them): `INFO_USE_QUOTES`,
  `SUCCESS_FAVOURITES_LINE`, `ERROR_NO_FAVOURITES`, `ERROR_GENERIC_SKIN`, `ERROR_UPDATING_URL`,
  `ERROR_UPDATING_CUSTOMSKIN`, `ERROR_ADMIN_APPLYSKIN`, `INVALID_PLAYER`, `WAIT_A_MINUTE`,
  `HELP_SKIN_HELP`, `HELP_SKULL_HELP`. Some may be used outside commands, for example by
  storage/connections.
- **Q23 – `/skin menu` when `/skins` is disabled** does nothing visible.
- **Q24 – Purge.** `/sr purgeolddata` takes negative days, which gives a future cutoff and purges
  everything older than that. A player with the permission sees the console-only error, while a player
  without it sees "no permission".
- **Q25 – The "other" forms include the sender.** `/skin set X <myself>` counts as self:
  `senderEqual` → the "your skin" message, and history is pushed if the sender is online. Console is
  never "self".
- **Q26 – The sound plays even when nothing visibly changes.** For example `/skin clear` applies
  `EMPTY_SKIN`, and `/sr applyskin` re-applies the same skin.

---

## 10. Called from / calls into

- **07-subjects-permissions-messages.md**: `SRCommandSender`/`SRPlayer` (locale, `hasPermission`,
  `sendMessage`), the `Permission.checkPermission` tristate/group logic, `PermissionGroup` defaults,
  `forceDefaultPermissions`, `SkinsRestorerLocale` (parent wrapping, empty-message suppression,
  per-issuer locale), `ComponentHelper` conversions, the `Message` enum, and `locale.json`.
- **08-gui.md**: `/skins` → `GUIStorage.getGUIPage(player, 0, PageType.SELECT)`,
  `SharedGUI.createGUIPage`, `SRPlatformAdapter.openGUI`, and `SharedGUI.HEAD_COUNT_PER_PAGE` (history and
  favourite limits). The GUI listener re-enters commands through `SRCommandManager` (`GUIActionListener`).
- **09-platform-login-apply.md**: `SharedSkinApplier.applySkin` (all overloads), `SkinApplierAccess`,
  `SoundProvider` implementations, `SRPlatformAdapter.getPlayer/getOnlinePlayers/getSkinProperty/giveSkullItem/openGUI/getPlatformVersion`,
  `createCommandManager` and the execution coordinator, `OfflineModeWarningService` (the source of the
  `ignore-cracked-client` click), proxy mode detection, and `SRServerPlugin`/`SRProxyPlugin` startup
  (`initCommands`/`initProxyCommands`).
- **Storage/API/config spec** (other agent): `SkinStorageImpl.findOrCreateSkinData`, `findSkinData`,
  `getSkinDataByIdentifier`, `resolveSkinName`, `updatePlayerSkinData`, `setCustomSkinData`,
  `setCustomSkinDisplayName`, `removeSkinData`, `purgeOldSkins`, `RECOMMENDATION_PREFIX`;
  `PlayerStorageImpl.getSkinIdOfPlayer`, `setSkinIdOfPlayer`, `removeSkinIdOfPlayer`,
  `getSkinForPlayer`/`getSkinIdForPlayer` (2-argument, `isOnlineMode=false`), `getTopOfHistory`,
  `getHistoryEntries`, `pushToHistory`, `removeFromHistory`, `getFavouriteData`, `getFavouriteEntries`,
  `addFavourite`, `removeFavourite`, `isOfflineModeWarningDismissed`, `setOfflineModeWarningDismissed`;
  `CacheStorage.getUUID(name, false)`; `StorageAdapter.getURLSkinIndex`, `getURLSkinData`,
  `getCustomSkinData`, `getPlayerSkinData`, `setCooldown`, `removeCooldown`, `getCooldowns`,
  `getAllCooldownProfiles`; `RecommendationsState.getRandomRecommendation/getRecommendation`;
  `HardcodedSkins` (STEVE, `getHardcodedSkin`); `PropertyUtils` (`EMPTY_SKIN`, `getSkinTextureUrl`,
  `getSkinTextureHash`, `getSkinProfileData`, `getSkinVariant`); `MineSkinAPI` and its exceptions;
  `ServiceCheckerService.checkServices`; `DumpService.dump`; `SRPlugin.loadConfig/loadLocales/loadStorage`;
  and all config keys cited here (`commands.*`, `messages.dateFormat`/`disablePrefix`/`consoleLocale`,
  `advanced.playerHeadChatObjects`, `server.sound.*`, `server.proxyMode.*`, `proxy.notAllowedCommandServers.*`,
  `storage.skinExpiresAfter`, `dev.debug`).
