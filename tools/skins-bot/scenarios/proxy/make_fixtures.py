#!/usr/bin/env python3
"""Writes the plugin messages a SkinsRestorer proxy sends (sr:messagechannel) as hex files.

An independent implementation of the Java wire format (spec05 §4): DataOutput.writeUTF with
modified UTF-8, big-endian ints, GZIPOutputStream for openGUI. The Rust decoder in
crates/skins-core/src/proxy.rs is checked against these bytes by the proxy_mode scenarios.
Run: python3 make_fixtures.py (rewrites the *.hex files next to it)."""
import base64, gzip, io, json, struct, uuid, os

def utf(s):
    out = bytearray()
    for ch in s:
        c = ord(ch)
        if c == 0:
            out += b"\xc0\x80"
        elif c < 0x80:
            out.append(c)
        elif c < 0x800:
            out += bytes([0xC0 | (c >> 6), 0x80 | (c & 0x3F)])
        elif c < 0x10000:
            out += bytes([0xE0 | (c >> 12), 0x80 | ((c >> 6) & 0x3F), 0x80 | (c & 0x3F)])
        else:
            c -= 0x10000
            for u in (0xD800 + (c >> 10), 0xDC00 + (c & 0x3FF)):
                out += bytes([0xE0 | (u >> 12), 0x80 | ((u >> 6) & 0x3F), 0x80 | (u & 0x3F)])
    return struct.pack(">H", len(out)) + bytes(out)

def i32(n): return struct.pack(">i", n)
def boolean(b): return b"\x01" if b else b"\x00"

def textures(hash_):
    j = {"textures": {"SKIN": {"url": "https://textures.minecraft.net/texture/" + hash_}}}
    return base64.b64encode(json.dumps(j).encode()).decode()

def prop(hash_): return utf(textures(hash_)) + utf("c2lnbmF0dXJl")
def ident(i, variant, typ): return utf(i) + (boolean(True) + utf(variant) if variant else boolean(False)) + utf(typ)

def action_set_skin(i): return utf("setSkin") + ident(i, None, "custom")
def action_open_page(p, t): return utf("openPage") + i32(p) + utf(t)

def item(material, name, lore, tex, glow, handlers):
    out = utf(material) + utf(name) + i32(len(lore)) + b"".join(utf(l) for l in lore)
    out += (boolean(True) + utf(tex)) if tex else boolean(False)
    out += boolean(glow) + i32(len(handlers))
    for kind, actions, close in handlers:
        out += utf(kind) + i32(len(actions)) + b"".join(actions) + boolean(close)
    return out

def inventory():
    items = {
        0: item("skull", json.dumps({"text": "Proxy Knight", "color": "gold"}), [json.dumps({"text": "from the proxy"})],
                "ab" * 32, True, [("left", [action_set_skin("knight"), action_open_page(0, "main")], False)]),
        13: item("barrier", json.dumps({"text": "Proxy Close"}), [], None, False,
                 [("left", [utf("clearSkin")], True), ("right", [utf("zzzUnknownAction")], False)]),
    }
    raw = i32(3) + utf(json.dumps({"text": "Proxy Menu"})) + i32(len(items))
    for slot, it in sorted(items.items()):
        raw += i32(slot) + it
    return raw

files = {
    "v3_ack.hex": utf("skinUpdateV3") + prop("1" * 64) + boolean(True)
        + uuid.UUID("11111111-2222-3333-4444-555555555555").bytes + utf("15.12.7"),
    "v3_noack.hex": utf("skinUpdateV3") + prop("2" * 64) + boolean(False),
    "v2.hex": utf("SkinUpdateV2") + prop("3" * 64),
    "give_skull.hex": utf("giveSkull") + utf(json.dumps({"text": "Proxy Skull", "color": "gold"})) + utf("4" * 64),
    "open_gui.hex": utf("openGUI") + gzip.compress(inventory(), mtime=0),
    "unknown.hex": utf("somethingNew"),
    "garbage.hex": b"\x00\x05ab",
}
here = os.path.dirname(os.path.abspath(__file__))
for name, data in files.items():
    with open(os.path.join(here, name), "w") as f:
        f.write(data.hex() + "\n")
    print(name, len(data), "bytes")
