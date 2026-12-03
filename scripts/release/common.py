"""Shared helpers for the store and release scripts: signed tokens without third-party packages (openssl does
the signing), and an HTTP client that, in dry-run mode, only prints what it would send.

Dry run is the default everywhere: a script talks to a real service only with --apply AND its credentials.
"""
import base64
import json
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request


def b64url(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def _openssl_sign(key_pem, message):
    with tempfile.NamedTemporaryFile("w", suffix=".pem") as f:
        f.write(key_pem)
        f.flush()
        return subprocess.run(["openssl", "dgst", "-sha256", "-sign", f.name], input=message, capture_output=True, check=True).stdout


def der_to_raw(der, size=32):
    """ECDSA signatures from openssl are DER (SEQUENCE of two INTEGERs); JWT wants r||s, fixed width."""
    assert der[0] == 0x30
    i = 2 if der[1] < 0x80 else 2 + (der[1] & 0x7F)
    out = b""
    for _ in range(2):
        assert der[i] == 0x02
        n = der[i + 1]
        v = der[i + 2 : i + 2 + n].lstrip(b"\x00")
        out += v.rjust(size, b"\x00")
        i += 2 + n
    return out


def jwt(alg, key_pem, claims, headers=None):
    """alg is ES256 (App Store Connect) or RS256 (Google service accounts)."""
    head = {"alg": alg, "typ": "JWT", **(headers or {})}
    signing_input = f"{b64url(json.dumps(head, separators=(',', ':')).encode())}.{b64url(json.dumps(claims, separators=(',', ':')).encode())}".encode()
    sig = _openssl_sign(key_pem, signing_input)
    if alg == "ES256":
        sig = der_to_raw(sig)
    return f"{signing_input.decode()}.{b64url(sig)}"


class Client:
    """HTTP with a dry-run mode. `transport(method, url, headers, body) -> (status, json_or_None)` is injectable."""

    def __init__(self, apply, transport=None, log=print):
        self.apply = apply
        self.transport = transport or self._urllib
        self.log = log
        self.calls = []

    @staticmethod
    def _urllib(method, url, headers, body):
        data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
        h = dict(headers)
        if isinstance(body, (dict, list)):
            h.setdefault("Content-Type", "application/json")
        req = urllib.request.Request(url, data=data, headers=h, method=method)
        try:
            with urllib.request.urlopen(req, timeout=300) as r:
                raw = r.read()
                return r.status, (json.loads(raw) if raw and raw[:1] in b"{[" else None)
        except urllib.error.HTTPError as e:
            raw = e.read()
            try:
                return e.code, json.loads(raw)
            except ValueError:
                return e.code, {"error": raw.decode(errors="replace")[:500]}

    def call(self, method, url, headers=None, body=None, ok=(200, 201, 204), placeholder=None):
        shown = body if isinstance(body, (dict, list, type(None))) else f"<{len(body)} bytes>"
        self.calls.append((method, url, shown))
        if not self.apply:
            self.log(f"[dry run] {method} {url} {json.dumps(shown) if shown is not None else ''}")
            return placeholder if placeholder is not None else {}
        status, payload = self.transport(method, url, headers or {}, body)
        if status not in ok:
            raise SystemExit(f"{method} {url} -> {status}: {json.dumps(payload)[:800]}")
        return payload or {}


def poll(fn, what, timeout=2400, every=30, sleep=time.sleep, now=time.time):
    end = now() + timeout
    while True:
        got = fn()
        if got:
            return got
        if now() > end:
            raise SystemExit(f"timed out waiting for {what}")
        sleep(every)


def die(msg):
    print(f"error: {msg}", file=sys.stderr)
    raise SystemExit(2)
