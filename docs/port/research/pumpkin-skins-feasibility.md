# Feasibility: SkinsRestorer-style skin changes on Pumpkin (plugin API WIT v0.1)

Date: 2026-12-06. Read-only source study; nothing here was executed against a server or client.

**Sources and path abbreviations**

| Abbrev. | Path (under `~/Documents/Github/PumpkinSkins/.reference/`) | What it is |
|---|---|---|
| `WIT/` | `pumpkin/crates/pumpkin-plugin-wit/v0.1/` | the WIT we compile against (tag `0.2.2+26.3-26.60`; identical on master, see WorldInAJar `docs/port/UPSTREAM.md:13-17`) |
| `H1/` | `pumpkin-master/crates/pumpkin-wasm-host-v0_1/src/` | v0.1 host of the server we run (master `f8a6960`) |
| `CORE/` | `pumpkin-master/crates/pumpkin-core/src/` | server logic (master) |
| `RT/` | `pumpkin-master/crates/pumpkin-wasm-host/src/` | wasmtime linker, permissions |
| `PR/` | `pumpkin-master/crates/pumpkin-plugin-runtime/src/` | guest-call admission |
| `W2/` | `pumpkin-master/crates/pumpkin-plugin-wit/v0.2/` | future API (feature-gated, not loadable by our binary) |
| `SR/` | `skinsrestorer/` | reference behaviour |

Labels: **[SRC]** read in source. **[EXT]** checked against upstream crate source online (docs.rs). **[CLIENT]** vanilla client
behaviour from knowledge of the client code, not verifiable here. **UNVERIFIED** inference.

---

## 0. Verdict table

| # | Question | Verdict on our server (v0.1, master f8a6960) |
|---|---|---|
| 1a | Read a player's profile (uuid, name, `textures` value + signature) | **WORKS**: `get-id`, `get-name`, `get-skin` |
| 1b | Replace the `textures` property server-side so the server uses it for every later send | **WORKS**: `player.set-skin(player-skin)` swaps `gameprofile.properties` (an `ArcSwap`); every later tab-list ADD reads it |
| 1c | Change the profile in a login event | **WORKS indirectly**: call `set-skin` inside `player-login-event` (before any properties leave the server). The events themselves carry no profile. |
| 2a | Send Player Info **Update** (add with properties) | **IMPOSSIBLE in v0.1**: variant exists but has no serializer arm (silently dropped); its `properties` type cannot even hold a textures property |
| 2b | Send Player Info **Remove**, Remove Entities, Spawn Entity, Metadata, head rot, rel. moves, Abilities, Experience, Health, Mob effect, Game Event, Change Difficulty, Transfer | **WORKS** (supported arms) |
| 2c | Send Respawn, Synchronize Player Position, Set Held Slot, Set Equipment, Container Content, Set Player Inventory, Update Attributes, Teleport Entity | **IMPOSSIBLE in v0.1** (dropped) |
| 3 | Player sees their **own** new skin without reconnecting | **IMPOSSIBLE in v0.1** (needs a PlayerInfo ADD for self, which the server only sends at join). **WORKAROUND: reconnect** via `player.transfer(host, port)` |
| 4 | **Other** players see the new skin immediately | **WORKS with a workaround**: `set-skin`, then move the player to another world and back (`player.teleport(.., other_world)` twice); the server re-sends tab ADD + entity spawn to every viewer. Alternative: `transfer` (also fixes self) |
| 5 | Player head item with a skin in a chest GUI | **WORKS**: `ItemStack::new("player_head")` + `set_component(DataComponent::Profile, <network bytes>)`; signature optional for heads [CLIENT] |
| 6 | Outbound HTTPS (Mojang, MineSkin) | **WORKS**: `wasi:http@0.2` + plugin permission `http.outbound`; **non-blocking** only if the plugin starts the request, returns, and polls from a repeating scheduler task. A blocking wait stalls every v0.1 plugin call on the server. |
| 7 | Apply the skin at login before anybody sees the old one | **WORKS** for skins already in plugin storage (`set-skin` in `player-login-event`). **IMPOSSIBLE** to hold the login open while an HTTP fetch runs (no async event; waiting inside a handler blocks all plugins) → fetch in `async-player-pre-login-event`, apply in `player-login-event` if ready, else apply later with the refresh of #4 |
| 8 | Storage | JSON/flat files in the data folder: **WORKS** (`fs.read.data`/`fs.write.data`). SQLite: **UNVERIFIED** (C toolchain for wasip2, file locking). MySQL/PostgreSQL: **UNVERIFIED, not recommended** (blocking drivers over `wasi:sockets` would hold the global guest permit) |
| 8 | Localisation | Player locale **WORKS** (`player.get-locale()` → `"de_de"`); host `i18n.translate` is **BROKEN** for almost every locale (falls back to `en_us`) → translate in the guest |
| 8 | Bedrock viewers | Java skin changes are **not visible to Bedrock** viewers (Bedrock skin is converted once at join, before `player-login-event`; no v0.1 API to update it) |
| 9 | Future | v0.2 adds `java-player.send-raw-packet(id, bytes)` and `packet-sent-event.extra-packets` → full SkinsRestorer parity (remove/add info, respawn, position) once the server is built with `plugin-v0_2` |

---

## 1. Profile properties

### 1.1 What the API offers [SRC]

```wit
// WIT/player.wit:105-111
record player-skin {
    value: string,               // base64 textures JSON
    signature: option<string>,   // Mojang signature
}
// WIT/player.wit:1158-1163 (resource player)
get-skin: func() -> option<player-skin>;
/// Note: this only updates the fields, it doesn't reload the skin.
set-skin: func(skin: player-skin);
// WIT/player.wit:1166-1168
get-skin-parts: func() -> skin-parts;   set-skin-parts: func(parts: skin-parts);
// WIT/player.wit:841-843
get-id: func () -> uuid;   get-name: func () -> string;
```

Rust (wit-bindgen naming): `player.get_skin() -> Option<PlayerSkin>`, `player.set_skin(&PlayerSkin { value, signature })`.

Host on master (`H1/player.rs:2542-2570`):
- `get_skin` reads `player.gameprofile.properties.load()` and returns the property named `textures`.
- `set_skin` clones the property list, removes every `textures` entry, pushes the new one and
  `player.gameprofile.properties.store(Arc::new(properties))`. It sends **no packet**.
- `set_skin_parts` (`H1/player.rs:2600-2640`) updates `config.skin_parts` and calls `send_client_information()`,
  which updates the synced metadata (skin-layer byte) for viewers (`CORE/entity/player.rs:6243-6260`).

`GameProfile.properties` is `ArcSwap<Vec<Property>>` (`CORE/net/mod.rs:48`), so the change is visible to every
later reader. There is **no** API to change uuid or name. Only the `textures` property can be written (other
properties survive untouched).

### 1.2 Does the server use the new value later? Yes — every tab-list ADD reads the live profile

Every place where the server builds a Player-Info ADD reads `gameprofile.properties.load()` at send time:

| Moment | Code | Recipients | Plugin can observe |
|---|---|---|---|
| Player T joins | `CORE/world/mod.rs:4146-4164` (`AddPlayer { properties: &gameprofile.properties.load() }`, `broadcast_editioned` = **every player in T's world, T included**) | all in world + T | `PlayerJoinEvent` fires **after** this (`CORE/world/mod.rs:4561` → `announce_player_join` `:4028-4036`) |
| T joins: existing players sent to T | `CORE/world/mod.rs:4176-4262` (per player `p.gameprofile.properties.load()`) | T only | same |
| T arrives in another world (teleport, cross-world `teleport`, portal, cross-dimension respawn) | `add_arriving_player` `CORE/world/mod.rs:5613-5634` → `with_player_list_entry` `:5585-5611` | everyone in the destination world **except T**; T receives the entries of the destination's existing players | `PlayerChangeWorldEvent` (before), `PlayerChangedWorldEvent` (after, `CORE/entity/player.rs:5258-5265`) |
| Viewer V arrives in T's world | same function, loop at `:5622-5627` | V | same events for V |
| Entity spawn when T enters V's tracking range | entity tracker (`CORE/world/entity_tracker.rs` pairing: metadata `:725`, equipment `:750`, passengers `:858`, head rot `:671-684`) | V | **no event** (`PlayerShowEntityEvent` is never fired, WorldInAJar skill `lifecycle-events.md:250`) — not needed: the client takes the skin from its PlayerInfo entry, not from the spawn packet |
| Same-world respawn | `respawn_entity` (`CORE/world/entity_tracker.rs:1231-1236`, called `CORE/world/mod.rs:5045-5048`): entity remove + spawn, **no** info ADD | viewers | `PlayerRespawnEvent` |
| Partial updates (display name, list order, latency, listed, gamemode, chat session) | `CORE/entity/player.rs:1256-1330`, `:6224`; `CORE/net/java/play/chat_message.rs:228` | world | n/a — they never carry properties |

Removal: `World::remove_player` (`CORE/world/mod.rs:5706-5750`) removes T from the list **first**, then broadcasts
`CRemovePlayerInfo([T])` and `CRemoveEntities([T.eid])` to the remaining players of that world (T itself gets nothing).

Consequences:
1. **After `set_skin`, everything the server sends from then on is correct.** A plugin never needs to "re-apply"
   an override on tracking/world-change/respawn, unlike a packet-rewriting design. Only entries the clients
   **already hold** are stale.
2. Pumpkin's tab list is **per world** (all broadcasts above go to `world.players`). Corner case: a client keeps
   entries of players in worlds it left (nothing removes them, `CRemovePlayerInfo` is only sent in `remove_player`;
   `grep CRemovePlayerInfo` in `CORE` has one call site). A later ADD for such a player is ignored by the vanilla
   client (`playerInfoMap.putIfAbsent`) [CLIENT]. The plugin fixes this by sending `CRemovePlayerInfo` itself (§4).

### 1.3 Login-path events (see §7 for order): none carries a profile

```wit
// WIT/event.wit:47-51
record player-login-event-data { player: player, kick-message: text-component, cancelled: bool }
// WIT/event.wit:967-973 (async) and :1113-1119 (sync): player-name, player-uuid (string), ip-address, kick-message, cancelled
// WIT/event.wit:35-39
record player-join-event-data { player: player, join-message: text-component, cancelled: bool }
```

`player-login-event` gives a live `player` handle **before** the join broadcast → `set_skin` there is the
SkinsRestorer "inject before spawn" equivalent (§7). `entity.wit`/`server.wit` contain no profile API.

---

## 2. Raw packets (v0.1)

```wit
// WIT/player.wit:1347-1355 (resource java-player)
send-packet: func(packet: java-packet);
send-custom-payload: func(channel: string, data: list<u8>);
```

Host (`H1/player.rs:3479-3497`): `serialize_java_packet(&packet, CURRENT_MC_VERSION)`; `None` → nothing is sent and
no error is returned. The serializer is one `match` in `H1/generated_packets.rs:17-1096` ending in `_ => None`
(`:1096`). The supported set on master is identical to the 26.60 list in the WorldInAJar skill
(`.agents/skills/pumpkin-plugin-dev/references/packets-virtual-entities.md:26-30`): 83 play variants + 7 config variants
(re-counted on master: 90 arms).

| Packet | WIT record (`WIT/java-packets.wit`) | Encoded on master? |
|---|---|---|
| Player Info Update | `c-player-info-update { actions: u8, players: list<player> }` (`:1744-1754`), `player-action::add-player(player-action-add-player { name, properties: list<property> })` (`:1666-1672`) | **NO** (no arm). Moreover `property` is the *attribute* record `{ id: s32, value: f64, modifiers }` (`:2113-2117`) → it cannot carry name/value/signature at all |
| Player Info Remove | `c-remove-player-info { players: list<uuid> }` (`:1786-1789`) | **YES** (`H1/generated_packets.rs:616-625`) |
| Remove Entities | `c-remove-entities { entity-ids: list<s32> }` (`:1866-1869`) | YES |
| Spawn Entity | `c-spawn-entity { entity-id, entity-uuid, r-type, position, velocity: string(JSON), pitch, yaw, head-yaw, data }` (`:2019-2029`) | YES (but a `player` spawn is dropped by the client without a PlayerInfo entry, which we cannot send) |
| Set Entity Metadata | `c-set-entity-metadata { entity-id, metadata: list<u8> }` | YES (raw bytes, caller appends `0xFF`) |
| Head Rotation / rel. move / rotation | `c-head-rot`, `c-update-entity-pos`, `-pos-rot`, `-rot` | YES |
| Teleport Entity (absolute) | `c-teleport-entity` (`:2073`) | NO |
| Set Equipment | `c-set-equipment { entity-id, equipment: list<tuple<u8,string>> }` (`:1945-1948`) | NO |
| Respawn | `c-respawn { player-spawn-info, data-kept: u8 }` (`:1881-1884`) | **NO** |
| Synchronize Player Position | `c-player-position { teleport-id, position, delta, yaw, pitch, relatives }` (`:1767-1784`) | **NO** |
| Set Held Slot | `c-set-selected-slot { slot: u8 }` (`:1959-1961`) | NO |
| Player Abilities | `c-player-abilities { flags, fly-speed, ... }` (`:1652`) | YES |
| Set Experience | `c-set-experience { progress, level, total-experience }` (`:1949-1953`) | YES |
| Set Health | `c-set-health { health, food, food-saturation }` (`:1954-1958`) | YES |
| Container content / slot / player inventory | `c-set-container-content` (`:1919`), `c-set-container-slot`, `c-set-player-inventory` (`:1966`) | NO |
| Update Attributes | `c-update-attributes` (`:2109`) | NO |
| Entity effect | `c-update-mob-effect { entity-id, effect-id, amplifier, duration, flags }` (`:2141`) | YES (effect-id = protocol id, needs a table) |
| Game Event | `c-game-event { event: u8, value: f32 }` (`:1336`) | YES |
| Change Difficulty | `c-change-difficulty` (`:834`) | YES |
| Transfer | `c-transfer` / `config-c-transfer` | YES (`H1/generated_packets.rs:976`, `:78`) — but use the `player.transfer` host call instead |

**Packet-event rewriting is no way out.** `packet-sent-event-data` (`WIT/event.wit:368-374`) lets a blocking handler
set `packet-id`/`raw-payload` (`H1/events/server.rs:107-114`), but for clients on the current protocol the server
ignores the rewrite and only honours `cancelled` (`CORE/net/java/mod.rs:525-570`: `if current_version { return
(Some(packet_data), extras) }`). The `extra_packets` field that could inject arbitrary packets exists in core
(`CORE/plugin/api/events/server/packet.rs:35`) but is **not** in the v0.1 record (only in v0.2, §9).

**Higher-level host calls that (partly) refresh** [SRC]:

| Host call | What the server does | Useful? |
|---|---|---|
| `player.hide-player(other)` / `show-player(other)` (`WIT/player.wit:1199-1201`) | only edits a `HashSet` (`CORE/entity/player.rs:4913-4925`); nothing reads it except `can_see` | **No** (SkinsRestorer's hide/show trick does nothing here) |
| `player.set-gamemode` | sends `UPDATE_GAME_MODE` only (`CORE/entity/player.rs:6219-6233`) | No |
| `player.respawn()` (`WIT/player.wit:991-992`, `H1/player.rs:3061-3074`) | `respawn_player(self, alive=false)` (`CORE/entity/player.rs:5924-5933`): moves to the respawn point, **clears inventory and XP unless keepInventory** (`CORE/world/mod.rs:5026-5029`), sends `CRespawn` with data-kept 0, re-spawns the entity for viewers, no info ADD | **No — destructive** |
| `player.teleport(pos, yaw, pitch, other_world)` (`WIT/player.wit:988`) | same world: position only (`CORE/entity/player.rs:8423-8441`); other world: **detached** `teleport_world` task (`:8442-8446`) | **Yes** — the world-change refresh of §4 |
| `player.teleport-world(..)` (`H1/player.rs:3034-3059`) | same, but `block_on` inside the guest call (deadlock risk with plugin generators, WorldInAJar skill pitfall 12) | avoid |
| `player.transfer(host, port)` (`WIT/player.wit:1003`, `H1/player.rs:2827-2844`) | `CTransfer` → client reconnects | **Yes** — the self refresh of §3 |

---

## 3. Apply-to-self

### 3.1 Why the SkinsRestorer sequence cannot be reproduced

SkinsRestorer (`SR/mappings/mc-26-1-spigot/...`, lines 38-77) does: `ClientboundPlayerInfoRemovePacket(self)` →
`ClientboundPlayerInfoUpdatePacket.createPlayerInitializing(self)` → `ClientboundRespawnPacket(KEEP_ALL_DATA)` →
`connection.teleport` → `sendAllPlayerInfo` + mob effects. The client takes the local player's skin from its
**own PlayerInfo entry** (`AbstractClientPlayer.getSkin()` → `getPlayerInfo()`), and a Respawn creates a new
`LocalPlayer` that re-reads that entry [CLIENT].

On v0.1:
- Remove(self): possible (`CRemovePlayerInfo`).
- **Add(self) with new properties: impossible** — the plugin cannot send it (§2) and the server sends T an ADD
  for T **only in `spawn_java_player`** (join, `CORE/world/mod.rs:4164`). `add_arriving_player` explicitly excludes
  the arriving player (`:5616`, `:5622-5626`).
- Respawn / position sync: not sendable; the server sends them itself on a world change.

Sending only `CRemovePlayerInfo(self)` to T would leave the client without an entry for itself → default
Steve/Alex skin and likely broken spectator/tab state [CLIENT]. **Do not do that.**

So: **without reconnecting, T keeps seeing their old skin (F5, inventory model) until they relog.**

### 3.2 Recommended: reconnect via transfer (fixes self and others in one step)

```
1. player.set_skin(&PlayerSkin{value, signature})        // and persist the choice to storage
2. mark uuid in plugin state: "transferring" (hide leave/join messages, re-apply skin at login)
3. java.send_system_message("Applying skin…") (optional)
4. player.transfer(&host, port)                          // host = JavaPlayer::get_server_address(), port from config
5. on PlayerLeaveEvent for a "transferring" uuid: set cancelled = true (hides the leave message only)
6. on PlayerLoginEvent: set_skin from storage (as for every login, §7)
7. on PlayerJoinEvent for a "transferring" uuid: cancelled = true (hides the join message), clear the mark
```

Evidence: `accepts_transfers` defaults to `true` (`pumpkin-master/crates/pumpkin-config/src/lib.rs:276-279`, `:318`); a
transfer handshake is refused only when it is false (`CORE/net/java/handshake.rs:21-31`). Leave/join cancel only hides
the message (WorldInAJar skill `lifecycle-events.md:175-176`). The player is saved on disconnect and reloaded on login
(`CORE/lib.rs:259-275`), as on any relog.

Cost and side effects: a full reconnect (client "transferring/loading" screen, all chunks resent, ~1–3 s); chat
session, open GUI and riding state are lost; the port is not known to the plugin (`get-server-address` returns the
handshake host only, `WIT/player.wit:1341-1342`) → config key. **Race:** the new login is kicked with "duplicate login"
if it reaches `encryption_response` (`CORE/net/java/login/encryption_response.rs:92-118`) before the old player was
removed (`server.remove_player` runs last, `CORE/lib.rs:274`). Expected to be rare (the client must redo TCP +
encryption, and in online mode the Mojang `join` call) — experiment #2.

### 3.3 Fallbacks

- **F1 (default if transfer is disabled): "others now, yourself after relog".** Do §4 and tell the player.
- **F2: world round trip only** (§4) — gives T a dimension-change (it looks like a refresh) but T's own skin is still
  the old one; not worth it for self.

### 3.4 If you do a world round trip anyway: what the server resends and what the plugin must resend

`teleport_world` (`CORE/entity/player.rs:5121-5265`) sends, in order: `CRespawn(KEEP_ALL_DATA)` (`:5186-5203`),
permission level, `add_arriving_player` (`:5238`), abilities (`:5240`), `CSetSelectedSlot` (`:5242-5244`), the player
screen handler (full inventory sync, `:5246`), health (`:5248`), world info (border/time/spawn, `:5250`), centre chunk
(`:5251`), then `request_teleport` (position sync with teleport id; moves are ignored until the client confirms,
`:5268-5300`). Chunks are resent by Pumpkin's own chunk loader after `change_world_chunks` (`:5165`). **Not resent:**
experience and status-effect icons [SRC: absent from the list] → the plugin re-sends `CSetExperience` (from
`get-experience-progress/level/points`, `WIT/player.wit:1129-1133`) and `CUpdateMobEffect` (from
`get-active-effects`, `WIT/player.wit:1018`; needs a WIT-enum → protocol-id table) after `PlayerChangedWorldEvent`.
The server tolerates this because **it** sends the Respawn; a plugin-sent Respawn is impossible anyway.

---

## 4. Apply-to-others

### 4.1 Recommended: world round trip of the target ("teleport refresh", same idea as SkinsRestorer's `teleportOtherRefresh`, `SR/bukkit/.../SkinApplierBukkit.java:136-140`)

```
0. setup (on_load): server.create_world("pumpkinskins_limbo", Dimension::Overworld) + world.set_chunk_generator(<empty generator>)
   (void world: cheap chunks; must be re-created on every start)
1. T.set_skin(new)
2. hygiene: for every online Java player V NOT in T's world: V.send_packet(CRemovePlayerInfo{players:[T.uuid]})
   (drops stale entries so a later server ADD is not ignored, §1.2)
3. remember (pos, yaw, pitch, world name) of T; T.teleport(pos', None, None, limbo)   // detached, other world
   → server: old world broadcasts CRemovePlayerInfo(T)+CRemoveEntities(T) to its players (CORE/world/mod.rs:5747-5752)
4. on PlayerChangedWorldEvent(T, to = limbo): T.teleport(pos, Some(yaw), Some(pitch), original_world)
   → server: add_arriving_player broadcasts ADD(T, new properties) to every player of the original world,
     then the entity tracker re-spawns T with metadata (skin layers), equipment, passengers, head rotation
5. on PlayerChangedWorldEvent(T, to = original): resend XP + effects to T (§3.4), clear the pending mark
```

Notes and risks:
- Do not cancel `PlayerTeleportEvent` during this (client hangs, skill `lifecycle-events.md:178`).
- Other plugins see two `PlayerChangeWorldEvent`s for T.
- Passengers/vehicle: Pumpkin's behaviour on a cross-world teleport while riding is UNVERIFIED → dismount first.
- The plugin itself must not run `teleport_world` (blocking) from a handler while the limbo world needs plugin
  chunk generation; `player.teleport` is detached (`CORE/entity/player.rs:8442-8446`).
- Visible to T: two short dimension changes; to viewers: T vanishes and reappears.

### 4.2 Viewer-only refresh without moving T: impossible

Removing T's entry/entity for a viewer is possible (`CRemovePlayerInfo`, `CRemoveEntities`), but the re-add needs a
Player Info ADD that only the server can send (§1.2). The client drops a `player` spawn without an entry
(`CORE/world/mod.rs:4127-4128` comment). Entity-only respawns (`respawn_entity`) keep the stale entry.

### 4.3 Alternative: transfer (§3.2) — also refreshes others: disconnect broadcasts removal, the rejoin broadcasts ADD.

### 4.4 What the plugin must resend manually for viewers: nothing for 4.1/4.3 (the entity tracker pairing sends
metadata incl. skin-parts byte `PLAYER_MODE_CUSTOMISATION`, equipment, passengers, head rotation:
`CORE/world/entity_tracker.rs:671-750`, `:858`; status-effect particles are part of living metadata). Skin layers
can be changed separately with `set-skin-parts` (immediate, §1.1).

### 4.5 Bedrock viewers

The Bedrock skin of a Java player is converted once from the profile in a task spawned in `Server::add_player`
(`CORE/server/mod.rs:792-800`) **before** `PlayerLoginEvent` fires (`:817-830`) — it probably reads the original
properties (race, UNVERIFIED) — and is reused for every Bedrock tab/spawn (`CORE/world/mod.rs:5590-5611`,
`bedrock_skin.load()`). No v0.1 API updates it and no Bedrock clientbound skin packet is supported
(`H1/generated_packets.rs:3102-3440`). → **Bedrock viewers keep the original skin.** Bedrock players' own skins
are Bedrock skins (not a `textures` property) and are out of scope.

---

## 5. Player heads in GUIs

```wit
// WIT/item-stack.wit:35-36, 98-102
constructor(registry-key: string, count: u8);
set-component: func(component: data-component, value: list<u8>);     // data-component::profile (WIT/data-components.wit:77)
// WIT/gui.wit:8-37: gui { get-inventory, set-item, get-item, get-type, get-title, get-size, clear-items,
//                         set-allow-grab-items, set-allow-put-items }; player.open-gui(gui) consumes it
```

Host: `set_component` decodes the bytes with the **network** codec and silently ignores undecodable input
(`H1/item_stack.rs:662-681`). The `profile` codec (`pumpkin-master/crates/pumpkin-protocol/src/codec/data_component.rs:2915-3040`,
test bytes `:3651-3685`) is the vanilla `ResolvableProfile` wire format. Bytes for a textured head:

```
0x00                         partial profile
0x01 <varint len><name>      optional name (or 0x00)
0x00                         no uuid      (or 0x01 + 16 bytes)
0x01                         one property
<varint 8>"textures" <varint len><base64 value>
0x00                         no signature (or 0x01 + <varint len><signature>)
0x00 0x00 0x00 0x00          no texture / cape / elytra / model override
```

The WorldInAJar research ran this successfully on the server side (`docs/port/research/pumpkin-workarounds.md:18`,
`:334-341` [RUN there]). Unsigned `textures` on skulls are accepted by the vanilla client (only the
`textures.minecraft.net` domain matters) [CLIENT, UNVERIFIED here]; player skins in the tab list, in contrast,
**must be Mojang-signed** for other viewers (the 1.20.2+ client shows the default skin for insecure remote skins)
[CLIENT] — that is why MineSkin signing is needed for `set-skin`.

GUI rules (summarised from the WorldInAJar skill `items-gui-commands-permissions.md:133-252`, host unchanged on master):
chest screens `Generic9x1..9x6` (9–54 slots); set both allow-flags `false` **before** `open_gui` → tamper-proof menu;
`InventoryClickEvent` carries no GUI identity (track your own "open menu" map per player), `slot`/`click_type`/
`clicked_item` copies, only `cancelled` is applied; no close API (open another GUI or wait for Esc); one `Gui` per
viewer; `InventoryCloseEvent` fires synchronously inside `open_gui`. Paging = re-open a new `Gui` or rewrite slots via
the `Inventory` from `gui.get_inventory()` (taken before `open_gui`). Item names/lore via `set_custom_name`/`set_lore`.

---

## 6. HTTP

### 6.1 Mechanism and permission [SRC]

- The v0.1 linker includes WASI 0.2 and **`wasi:http` 0.2** (`RT/runtime.rs:324-332`:
  `wasmtime_wasi_http::p2::add_only_http_to_linker_async`). WASI 0.3 is not linked for v0.1.
- Outbound requests are allowed only with plugin permission **`http.outbound`**
  (`CORE/plugin/permissions.rs:36-39`; `RT/runtime.rs:448`, `:508`); otherwise `send_request` returns
  `HttpRequestDenied` (`pumpkin-master/crates/pumpkin-wasm-host-common/src/state.rs:240-259`). DNS and TLS are done
  by the host (wasmtime default hooks, rustls) — `network.dns`/`network.outbound` are **not** needed for wasi:http;
  `loopback_only` does not apply to it (it is only checked for sockets, `RT/runtime.rs:28-51`).
- Declare in `PluginMetadata.permissions` (`pumpkin/crates/pumpkin-plugin-api/src/lib.rs:223-236`):
  `["http.outbound", "fs.read.data", "fs.write.data"]` (constant `pumpkin_plugin_api::permissions::HTTP_OUTBOUND`, pinned crate `permissions.rs:35`).
- Approval (`CORE/plugin/mod.rs:1520-1585`): permissions listed in `[plugins] allowed_permissions` or
  `[plugins.overrides.<Name>] allowed_permissions` pass silently; otherwise a decision cached by wasm hash is used;
  otherwise, with `ask_permission_confirmation = true` (default, `pumpkin-config/src/plugins.rs`), an interactive
  console prompt (main thread only; otherwise denied, `CORE/plugin/mod.rs:845-900`); with it `false`, auto-approve.
  Server owners can block any permission (`blocked_permissions`).
- Proven in practice: the pumpkin-plugins update checker uses exactly this (`~/Documents/Github/pumpkin-plugins/tools/update-check/src/http-request.ts:1-75`, `http.ts:26-61`).

### 6.2 What blocks what [SRC]

- One global semaphore with **1 permit** admits a single root guest call for **all** v0.1 plugins
  (`PR/chain.rs:17-85`, shared policy `RT/runtime.rs:92`, acquired in `PR/executor.rs:673-697`). The permit is held for
  the whole guest call, including any time spent awaiting an async host function.
- So `pollable.block()` / a blocking `read` inside an event, command or task handler keeps the permit for the whole
  1–10 s exchange: every other plugin's handler (including tick-path events such as `PlayerMoveEvent` or tick
  events) waits → **server stall**.
- `outgoing-handler.handle` **spawns** the request as a tokio task and returns a pending future resource
  immediately [EXT: wasmtime-wasi-http 51 `p2/http_impl.rs`, `wasmtime_wasi::runtime::spawn(..)` +
  `HostFutureIncomingResponse::Pending`]. The request therefore makes progress **between** guest calls; resources
  live in the store's table across calls.
- No threads (`std::thread` spawn fails, WorldInAJar skill §1.4) and no async runtime in the guest.
- Scheduled tasks are spawned, not awaited by the tick (`RT/scheduler.rs:14-63`), but they still take the permit.

### 6.3 Recommended architecture: "start, return, poll"

```
command /skin set <name>:
  validate, enqueue Job{player uuid, kind}, reply "fetching…", return            // < 1 ms
one repeating task (period 1 tick, budget ~1 ms):
  for each job: state machine
    Start     → build OutgoingRequest (method, scheme Https, authority, path, headers: User-Agent, Content-Type,
                 MineSkin API key from config/env), write body (non-blocking OutputStream::write ≤ check_write, then
                 OutgoingBody::finish), RequestOptions{connect 5 s, first-byte 10 s, between-bytes 5 s},
                 outgoing_handler::handle(..) → FutureIncomingResponse                      (no wait)
    Waiting   → future.get(): None → keep waiting (also check own wall-clock deadline, e.g. 15 s)
    Reading   → incoming_body.stream(); InputStream::read(64 KiB) (non-blocking, may return 0 bytes) until
                 StreamError::Closed; cap the size
    Done      → parse JSON (serde_json), persist to storage, then apply (§3/§4) on this same tick
  drop every resource when done or on error (child resources before parents)
```

Keep jobs in plugin state keyed by id; never hold a lock across host calls (WorldInAJar skill §1.7). Use **one**
repeating task (closures leak per `schedule_*`, skill `lifecycle-events.md:272`). MineSkin `POST` with JSON
(`/v2/generate` with a URL) or multipart (upload) is plain body bytes — build multipart by hand.

Crates: use the **`wasi` crate (0.14.x, WASI 0.2 bindings: `wasi::http::outgoing_handler`, `wasi::http::types`,
`wasi::io::streams`)** and drive it manually as above. Not suitable: `reqwest 0.13` (no wasip2 backend — only
`wasm32-unknown-unknown` via JS, `~/.cargo/registry/.../reqwest-0.13.5/Cargo.toml:245-258`), `ureq` (blocking, needs
`wasi:sockets` + rustls/ring cross-compiled), `waki`/`wstd` (block in their executor → hold the permit). Check that
the host's wasi:http minor version (wasmtime 51, `pumpkin-master/Cargo.lock:5576-5578`) satisfies the import version
the `wasi` crate emits (semver-compatible 0.2.x expected; experiment #5).

---

## 7. Login timing

Order for a Java player (master) [SRC]:

| Step | Where | Plugin event | Blocking? / data |
|---|---|---|---|
| Login start, profile built. **Offline: properties = `[]`** | `CORE/net/java/login/login_start.rs:61-72` | – | – |
| Online: Mojang `hasJoined`, properties kept (bad texture URLs dropped) | `encryption_response.rs:63-67`, `:233`; `CORE/net/authentication.rs:186-209` | – | – |
| `AsyncPlayerPreLoginEvent` | `encryption_response.rs:144-160` (`fire(..).await` on the connection task) | `async-player-pre-login-event` | cancellable (kick); **name, uuid string, ip only** |
| `CLoginSuccess` (carries the original properties) | `:162-170` | – | – |
| configuration phase | – | (no plugin event) | – |
| `Server::add_player` → `PlayerLoginEvent` | `CORE/lib.rs:247-252` → `CORE/server/mod.rs:758-830` (`send_cancellable_blocking!`) | `player-login-event` | cancellable; **live `player` handle** |
| `spawn_java_player`: `CLogin`, **tab ADD with current properties to world + self**, others to joiner, chunks | `CORE/lib.rs:255-257`, `CORE/world/mod.rs:4047-4280` | – | – |
| `PlayerJoinEvent` | `CORE/world/mod.rs:4561` → `:4028-4036` | `player-join-event` | message only |

`PlayerPreLoginEvent` (sync) is never fired (skill `lifecycle-events.md:249`). Both events are awaited
(`CORE/plugin/mod.rs:2282-2316`), but waiting inside them for HTTP holds the global permit (§6.2): **a plugin cannot
delay a login for a fetch** without stalling the server.

Earliest safe point: **`set_skin` in `player-login-event`**. Nobody (including the joiner) has received a tab entry
yet, so everyone sees the new skin from the first frame. `CLoginSuccess` already carried the old properties, which
the client does not use for rendering [CLIENT, UNVERIFIED → experiment #1].

Login design:
```
async-player-pre-login (blocking=false): look up stored skin for uuid/name; if a refresh is due
   (e.g. "skin of player X" older than N hours, or no record and offline-mode default = own name), start an HTTP job
player-login (blocking=true, O(1)): if storage has a skin → set_skin (from the in-memory cache loaded in on_load)
job finishes later → store, set_skin, and if the player is already in play: §4 refresh (+ optional transfer)
```
Online mode: Mojang properties are already there; only apply when the player chose a different skin. Offline mode:
apply the stored skin or fetch the skin of the same-named premium account (SkinsRestorer default).

---

## 8. Storage and miscellaneous

- **Data folder**: `context.get_data_folder()` = `"data"`, a WASI preopen of `plugins/data/<Name>/`, read-only or
  read-write by `fs.read.data`/`fs.write.data` (`RT/runtime.rs:477-489`). `std::fs` works; write `.tmp` then
  `rename`. File I/O holds the permit: keep it small (cache in memory, write on change).
- **SQL**: SQLite needs a C build for wasip2 (e.g. `rusqlite` bundled + wasi-sdk) — no proven crate here, UNVERIFIED.
  MySQL/PostgreSQL need `network.outbound`/`network.tcp.connect` + `network.dns` (`RT/runtime.rs:54-78`, `:431`);
  `std::net` sockets work on wasip2 (PumpkinVoice binds UDP non-blocking: `~/Documents/Github/PumpkinVoice/src/net/udp/server.rs:38-39`,
  permissions `src/lib.rs:53-59`), but every existing driver is blocking or tokio-based → would hold the permit.
  Recommendation: JSON files now; a SQL backend only via a hand-written non-blocking protocol client (large effort).
- **IPC**: `send-ipc-message(recipient, bytes) -> result<result<bytes, string>>`, synchronous and re-entrant
  (`WIT/ipc.wit`); recipient = the other plugin's metadata name.
- **Localisation**: `player.get-locale()` returns the client string (`H1/player.rs:1330-1333`). Host
  `i18n.translate(key, locale)` maps the WIT enum through `format!("{:?}").to_lowercase()` → `"enus"`, which
  `Locale::from_str` does not know → falls back to `en_us` for all two-part locales (`H1/i18n.rs:25-33`,
  `pumpkin-master/crates/pumpkin-util/src/translation.rs:590-600`). → ship `lang/*.json` in the data folder and translate
  in the guest by `get_locale()`.
- **Commands**: see skill `items-gui-commands-permissions.md:292-430`. `ArgumentType::GameProfile` parses but its
  value is not exposed (`H1/commands/mod.rs:215-216`) → use `String(SingleWord)`; greedy strings and `Players` work;
  suggestions work on master (WorldInAJar skill top note); `require_with_handler_id` and `Uuid` args trap.
- **Permissions**: nodes must be `"<PluginName>:..."`; register with a default before checking; unregistered = false
  even for ops (skill §7).
- **Scheduler**: `schedule-delayed-task`, `schedule-repeating-task`, `cancel-task` only (`WIT/scheduler.wit`); one
  repeating task with a work queue.
- **Config reload**: no host API; read your own file from the data folder; `/skins reload` re-reads it.
- **Logging**: `tracing` macros.
- **Metadata**: `name, version, authors, description, dependencies, permissions` (`pumpkin-plugin-api/src/lib.rs:223-236`).
- **Bedrock**: see §4.5.

---

## 9. Future (v0.2 / master; not usable by our binary)

- v0.2 is feature-gated (`plugin-v0_2`, off; WorldInAJar `docs/port/UPSTREAM.md:20-28`) and targets `wasm32-wasip3`.
- `java-player.send-raw-packet(packet-id: s32, payload: list<u8>)` (`W2/player.wit:1456`; host
  `pumpkin-master/crates/pumpkin-wasm-host-v0_2/src/player.rs:3759-3773`, `try_enqueue_raw_packet_direct`) → a plugin
  could send PlayerInfoRemove + PlayerInfoUpdate(add with properties) + Respawn + Synchronize Position itself:
  **the full SkinsRestorer self-refresh without reconnect.**
- `packet-sent-event.extra-packets: list<raw-packet>` (`W2/event.wit:379-391`): inject packets after any sent packet.
- `async-player-pre-login-event` with get/set accessors (`W2/event.wit:1055`, `:2953-2954`).
- Ask upstream (generic wording, no plugin name): a v0.1-compatible host fix making `set-skin` (or a new
  `refresh-profile`) re-broadcast remove+add to viewers, and a `CPlayerInfoUpdate` serializer arm with a proper
  `profile-property` record.

---

## 10. Recommended designs

**(a) Server-side skin state.** Plugin storage is the source of truth (`uuid → {skin source, value, signature,
fetched_at}` + `name → cached Mojang/MineSkin texture`). Apply with `player.set_skin`. Never rely on packet overrides.

**(b) Apply to self.** Default: `player.transfer(address, port)` with join/leave messages hidden (§3.2). Config
option `refresh.self = transfer | relog-notice`. Fallback: tell the player to rejoin.

**(c) Apply to others.** Default: world round trip through a void limbo world (§4.1) + `CRemovePlayerInfo` hygiene
to players in other worlds + XP/effect resend. If (b) uses transfer, skip (c) (transfer does both).

**(d) Login flow.** Prefetch in `async-player-pre-login-event` (non-blocking job), `set_skin` from the in-memory cache
in `player-login-event`, late results applied with (c)/(b).

**(e) HTTP.** `wasi:http` via the `wasi` crate, permission `http.outbound`, start-and-poll state machine in one
repeating task, own deadlines, size caps, User-Agent and MineSkin key from config.

**(f) GUI heads.** `ItemStack::new("minecraft:player_head", 1)` + `set_component(Profile, bytes)` (§5), locked chest
GUI, own per-player menu map, paging by reopening.

**(g) Storage.** JSON files in `data/` with atomic writes and an in-memory cache; SQL deferred (UNVERIFIED feasibility).

---

## 11. Experiments, ordered by risk

1. **Self skin source** [highest]: join with a stored skin applied in `player-login-event`; confirm the joiner sees
   it in F5 (proves the client ignores `CLoginSuccess` properties) and others see it.
2. **Transfer to the same server**: `player.transfer(get_server_address(), port)`; watch for "duplicate login"
   kicks (online and offline mode), lost state, message hiding.
3. **World round trip**: viewers see the new skin; T's client survives two quick dimension changes (send the return
   teleport only after `PlayerChangedWorldEvent`); check XP bar and effect icons; riding players.
4. **Stale-entry hygiene**: viewer in another world gets the new skin when T later arrives (with and without our
   `CRemovePlayerInfo`).
5. **wasi:http from a v0.1 guest built with the `wasi` crate**: component imports resolve on load; permission prompt/
   approval; HTTPS to `api.mineskin.org` and `sessionserver.mojang.com`; polling across tasks; timeouts; body > 64 KiB.
6. **Signed vs unsigned**: unsigned textures via `set_skin` (others should see the default skin), signed MineSkin value.
7. **Head in GUI**: profile bytes with and without signature/name render in the chest GUI.
8. **Bedrock viewer** behaviour (expected: original skin).
9. `PlayerChangeWorldEvent` side effects on other installed plugins during the round trip.
