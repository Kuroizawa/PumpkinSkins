# Skin API for other plugins (IPC)

A Java API cannot be used from a WASM plugin, so PumpkinSkins offers the same operations over
Pumpkin IPC. Send JSON bytes with `send_ipc_message("PumpkinSkins", bytes)`; the reply is JSON
bytes. The full table, field shapes and Java equivalents are in the header comment of
`crates/skins-core/src/api.rs`; a working consumer is `examples/skins-api-consumer`.

- Request: `{"op": "<name>", ...}`, at most 64 KiB.
- Reply: `{"ok": true, ...}` or `{"ok": false, "error": "..."}`.
- `skin` = `{"identifier","type":"PLAYER|URL|CUSTOM","skinVariant":"CLASSIC|SLIM"}`;
  `property` = `{"value","signature"}`; `uuid` = hyphenated UUID text.
- Protocol version: `{"op":"version"}` answers `plugin`, `version`, `api` (currently 1).

Operations: `version`, `get_skin_id_of_player`, `set_skin_id_of_player`,
`remove_skin_id_of_player`, `get_skin_of_player`, `get_skin_data_by_identifier`,
`set_custom_skin_data`, `remove_skin_data`, `apply_skin_property`, `apply_skin_identifier`,
`apply_skin`, `subscribe_apply`, `unsubscribe_apply`.

Apply operations are queued to the game tick and answer at once (`applied` / `pending`).

## Apply event

After `subscribe_apply`, the subscriber is sent
`{"event":"skin_apply","player":"<uuid>","property":{...},"cancelled":false}` before each apply
and may reply `{"cancelled":true}` and/or `{"property":{...}}` (SkinApplyEvent semantics).
A plugin that is gone is dropped from the list.
