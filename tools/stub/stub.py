#!/usr/bin/env python3
"""Local stub of every web service PumpkinSkins talks to (test harness only, loopback only).

The plugin's test-only host map (docs/BOT_TESTING.md) sends `https://<host>/<path>` to
`http://127.0.0.1:<port>/<host>/<path>`; this server answers per host. The behaviour is a
"mode", switched at runtime with `GET /__mode/<mode>` (all hosts) or `GET /__mode/<host>/<mode>`
(one host). `GET /__reset` clears the modes. Every request is appended to --log as
`<METHOD> /<host>/<path> mode=<mode>`.

Modes: ok 500 429 429nr 404 204 empty truncated wrongtype garbage redirect big slow hang drop
Modes only market.pumpkinmc.org knows (the Pumpkin Marketplace's check-update): current (no update),
lagging (update_available true, but a version older than the plugin's), unknownplugin (the real 404 with
its plain-text body), badrequest (the real 400), nofields (200 with an empty JSON object).
"""
import argparse
import base64
import hashlib
import itertools
import json
import sys
import threading
import time
from urllib.parse import parse_qs, urlsplit
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MODES = {}
LOCK = threading.Lock()
LOG = None
HOSTS = {
    "api.minecraftservices.com", "api.mojang.com", "sessionserver.mojang.com",
    "eclipse.skinsrestorer.net", "account.ely.by", "skinsystem.ely.by", "api.mineskin.org",
    "axolotl.skinsrestorer.net", "cool-skins.skinsrestorer.net", "market.pumpkinmc.org",
}


def unknown(name):
    """Names no service knows: `nobody*` (scenario fixtures) and the test bots `SkinsBot*`, which
    have no account at the real services either (the 1.0.2 suite, run against Mojang, got no skin
    for them), so a login does not suddenly find a premium skin for the bot."""
    n = name.lower()
    return n.startswith("nobody") or n.startswith("skinsbot")


def md5hex(s):
    return hashlib.md5(s.encode()).hexdigest()


def dashed(h):
    return f"{h[:8]}-{h[8:12]}-{h[12:16]}-{h[16:20]}-{h[20:]}"


def prop(seed):
    tex = {"textures": {"SKIN": {"url": "https://textures.minecraft.net/texture/" + md5hex(seed) * 2}}}
    return {"name": "textures", "value": base64.b64encode(json.dumps(tex).encode()).decode(), "signature": "c2ln"}


def vkey(v):
    """A version as a tuple of its leading numeric parts ("1.1.2-SNAPSHOT" -> (1, 1, 2))."""
    out = []
    for part in v.split("."):
        digits = "".join(itertools.takewhile(str.isdigit, part))
        if not digits:
            break
        out.append(int(digits))
    return tuple(out)


LATEST = "15.99.0"  # far ahead of the plugin's own version


def market(query, mode):
    """market.pumpkinmc.org/api/v1/rest/check-update: the answers seen on the real service."""
    q = {k: v[0] for k, v in parse_qs(query, keep_blank_values=True).items()}
    text = lambda st, t: (st, "text/plain; charset=utf-8", t.encode())
    if mode == "badrequest" or not q.get("plugin_name") or not q.get("current_version"):
        return text(400, "Missing query parameter")
    if mode == "unknownplugin" or q["plugin_name"] != "PumpkinSkins":
        return text(404, "Plugin not found on Pumpkin Market")
    api = q.get("api_version", "0.2.0")
    cur = q["current_version"]
    if mode == "nofields":
        return (200, "application/json", b"{}")
    if mode == "current":
        latest, avail = cur, False
    elif mode == "lagging":
        latest, avail = "0.9.0", True
    else:
        latest, avail = LATEST, vkey(LATEST) > vkey(cur)
    return (200, "application/json", json.dumps({"update_available": avail, "latest_version": latest, "api_version": api}).encode())


def respond_ok(host, method, path, body, mode="ok", query=""):
    """The normal answer of one service, or (status, content-type, bytes)."""
    parts = [p for p in path.split("?")[0].split("/") if p]
    js = lambda o, st=200: (st, "application/json", json.dumps(o).encode())
    if host == "api.minecraftservices.com":
        try:
            names = json.loads(body or "[]")
        except ValueError:
            names = []
        return js([{"id": md5hex(n.lower()), "name": n} for n in names if not unknown(n)])
    if host == "sessionserver.mojang.com":
        u = parts[-1]
        return js({"id": u, "name": "Stub" + u[:6], "properties": [prop(u)]})
    if host == "eclipse.skinsrestorer.net":
        key = parts[-1]
        if parts[1] == "uuid":
            if unknown(key):
                return js({"exists": False, "uuid": None})
            return js({"exists": True, "uuid": dashed(md5hex(key.lower()))})
        p = prop(key)
        return js({"exists": True, "skinProperty": {"value": p["value"], "signature": p["signature"]}})
    if host == "account.ely.by":
        if "profiles" in parts:
            n = parts[-1]
            if unknown(n):
                return (204, "application/json", b"")
            return js({"id": md5hex(n.lower()), "name": n})
        u = parts[-1]
        return js({"id": u, "name": "Stub" + u[:6], "properties": [prop(u)]})
    if host == "skinsystem.ely.by":
        n = parts[-1]
        return js({"id": md5hex(n.lower()), "name": n, "properties": [prop(n)]})
    if host == "api.mineskin.org":
        try:
            url = json.loads(body or "{}").get("url", "")
        except ValueError:
            url = ""
        p = prop(url)
        return js({"success": True, "skin": {"uuid": md5hex(url), "texture": {"data": {"value": p["value"], "signature": p["signature"]}}},
                   "rateLimit": {"next": {"relative": 10}}})
    if host == "market.pumpkinmc.org":
        return market(query, mode)
    if host == "cool-skins.skinsrestorer.net":
        return js([])
    return js({"error": "unknown host"}, 404)


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"

    def log_message(self, *a):
        pass

    def _send(self, st, ctype, data, extra=None):
        self.send_response(st)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def _handle(self):
        n = int(self.headers.get("Content-Length") or 0)
        if "chunked" in (self.headers.get("Transfer-Encoding") or "").lower():
            raw = b""
            while True:
                size = int((self.rfile.readline().strip() or b"0").split(b";")[0], 16)
                if size == 0:
                    self.rfile.readline()
                    break
                raw += self.rfile.read(size)
                self.rfile.readline()
            body = raw.decode("utf-8", "replace")
        else:
            body = self.rfile.read(n).decode("utf-8", "replace") if n else ""
        path = self.path
        if path.startswith("/__"):
            parts = [p for p in path.split("?")[0].split("/") if p]
            with LOCK:
                if parts[0] == "__reset":
                    MODES.clear()
                elif parts[0] == "__mode" and len(parts) == 2:
                    MODES["*"] = parts[1]
                elif parts[0] == "__mode" and len(parts) == 3:
                    MODES[parts[1]] = parts[2]
            return self._send(200, "text/plain", b"ok")
        segs = [p for p in path.split("?")[0].split("/") if p]
        host = segs[0] if segs else ""
        rest = "/" + "/".join(segs[1:])
        with LOCK:
            mode = MODES.get(host) or MODES.get("*") or "ok"
        query = urlsplit(path).query
        if LOG:
            with open(LOG, "a") as f:
                # the query is logged for the marketplace only (its parameters are what the plugin sends)
                shown = rest + ("?" + query if query and host == "market.pumpkinmc.org" else "")
                f.write(f"{self.command} /{host}{shown} mode={mode}"
                        + (f" body={body[:200]}" if body else "") + "\n")
        if host not in HOSTS:
            return self._send(404, "text/plain", b"unknown host")
        if mode == "500":
            return self._send(500, "text/plain", b"internal error")
        if mode == "429":
            return self._send(429, "application/json", b'{"error":"TooManyRequests"}', {"Retry-After": "1"})
        if mode == "429nr":
            return self._send(429, "application/json", b'{"error":"TooManyRequests"}')
        if mode == "404":
            return self._send(404, "application/json", b'{"error":"NotFound"}')
        if mode == "204":
            return self._send(204, "text/plain", b"")
        if mode == "empty":
            return self._send(200, "application/json", b"")
        if mode == "wrongtype":
            return self._send(200, "text/html", b"<html><body>captive portal</body></html>")
        if mode == "garbage":
            return self._send(200, "application/json", b"{{{ not json")
        if mode == "redirect":
            return self._send(302, "text/plain", b"", {"Location": f"/{host}/redirected"})
        if mode == "truncated":
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", "5000")
            self.end_headers()
            self.wfile.write(b'{"id":"abc')
            return
        if mode == "big":
            chunk = b"x" * 65536
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(10 * 1024 * 1024))
            self.end_headers()
            try:
                for _ in range(160):
                    self.wfile.write(chunk)
            except OSError:
                pass
            return
        if mode == "slow":
            data = b'{"id":"0123456789abcdef0123456789abcdef","name":"Slow"}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            try:
                for b in data:
                    self.wfile.write(bytes([b]))
                    self.wfile.flush()
                    time.sleep(0.5)
            except OSError:
                pass
            return
        if mode == "hang":
            time.sleep(120)
            return
        if mode == "drop":
            self.connection.close()
            return
        st, ctype, data = respond_ok(host, self.command, rest, body, mode, query)
        return self._send(st, ctype, data)

    do_GET = do_POST = do_PUT = do_DELETE = _handle


def main():
    global LOG
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, required=True)
    ap.add_argument("--log")
    a = ap.parse_args()
    LOG = a.log
    srv = ThreadingHTTPServer(("127.0.0.1", a.port), H)
    srv.daemon_threads = True
    print(f"stub listening on 127.0.0.1:{a.port}", flush=True)
    srv.serve_forever()


if __name__ == "__main__":
    sys.exit(main())
