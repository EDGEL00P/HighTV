#!/usr/bin/env python3
"""Keyless, read-only provider health audit for HighTV.

Probes every public endpoint the app depends on with anonymous requests only
(no API keys, no credentials, no user data). Writes:
  - site/public/status.json  (machine-readable snapshot, served by the site)
  - audit.md          (markdown table used as the GitHub issue body)
  - stdout + $GITHUB_STEP_SUMMARY (human-readable summary)
Exit code 1 when any check fails.
"""
from __future__ import annotations

import concurrent.futures
import json
import os
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

UA = "HighTV-Audit/0.1 (+https://github.com/EDGEL00P/HighTV)"
TIMEOUT = 20
JSON_MAX = 4_000_000


def _loads(data: bytes):
    return json.loads(data.decode("utf-8", "replace"))


def _ok_status(allowed):
    def check(status, _ctype, _data):
        return None if status in allowed else f"HTTP {status}, expected one of {sorted(allowed)}"
    return check


def _json_check(allowed, predicate, label):
    def check(status, _ctype, data):
        if status not in allowed:
            return f"HTTP {status}, expected one of {sorted(allowed)}"
        try:
            doc = _loads(data)
        except Exception as exc:  # noqa: BLE001
            return f"invalid JSON: {exc}"
        return None if predicate(doc) else f"JSON shape check failed: {label}"
    return check


def _head_magic(expected: bytes):
    def check(status, _ctype, data):
        if status not in (200, 206):
            return f"HTTP {status}, expected 200/206"
        return None if data.startswith(expected) else f"body does not start with {expected!r}"
    return check


def _text_start(expected: bytes):
    def check(status, _ctype, data):
        if status != 200:
            return f"HTTP {status}, expected 200"
        return None if data.lstrip().startswith(expected) else f"body does not start with {expected!r}"
    return check


CHECKS = [
    {
        "name": "playlist (IPTV Nexus best.m3u)",
        "url": "https://dearbulut.github.io/iptv/playlists/best.m3u",
        "read": 4096,
        "check": _text_start(b"#EXTM3U"),
    },
    {
        "name": "guide (IPTV Nexus guide.xml.gz)",
        "url": "https://dearbulut.github.io/iptv/epg/guide.xml.gz",
        "headers": {"Range": "bytes=0-31"},
        "read": 32,
        "check": _head_magic(b"\x1f\x8b"),
    },
    {
        "name": "StreamX search",
        "url": "https://api.streamx.qzz.io/search?q=matrix&type=movie&skip=0",
        "read": JSON_MAX,
        "check": _json_check({200}, lambda d: isinstance(d, dict) and isinstance(d.get("metas"), list), "metas[]"),
    },
    {
        "name": "StreamX detail",
        "url": "https://api.streamx.qzz.io/meta/movie/tt0133093",
        "read": JSON_MAX,
        "check": _json_check({200}, lambda d: isinstance(d, dict) and isinstance(d.get("meta"), dict), "meta{}"),
    },
    {
        "name": "Zilean DMM",
        "url": "https://zileanfortheweebs.midnightignite.me/dmm/filtered?Query=The%20Matrix",
        "read": JSON_MAX,
        "check": _json_check({200}, lambda d: isinstance(d, list), "JSON array"),
    },
    {
        "name": "iTunes podcast search",
        "url": "https://itunes.apple.com/search?term=matrix&media=podcast&entity=podcast&limit=1",
        "read": JSON_MAX,
        "check": _json_check({200}, lambda d: isinstance(d, dict) and isinstance(d.get("results"), list), "results[]"),
    },
    {
        "name": "Open-Meteo forecast",
        "url": "https://api.open-meteo.com/v1/forecast?latitude=-27.47&longitude=153.03&current=temperature_2m",
        "read": JSON_MAX,
        "check": _json_check({200}, lambda d: isinstance(d, dict) and isinstance(d.get("current"), dict), "current{}"),
    },
    {
        "name": "TheSportsDB eventsday (demo key 123)",
        "url": "https://www.thesportsdb.com/api/v1/json/123/eventsday.php?d=" + datetime.now(timezone.utc).strftime("%Y-%m-%d"),
        "read": JSON_MAX,
        "check": _json_check({200}, lambda d: isinstance(d, dict) and "events" in d, "events key"),
    },
    {
        "name": "Online Radios stations",
        "url": "https://www.onlineradios.app/api/v1/stations?limit=2",
        "read": JSON_MAX,
        "check": _json_check({200}, lambda d: isinstance(d, list) or isinstance(d, dict), "JSON body"),
    },
    {
        "name": "ipwho.is lookup",
        "url": "https://ipwho.is/",
        "read": JSON_MAX,
        "check": _json_check({200}, lambda d: isinstance(d, dict) and d.get("success") is True, "success=true"),
    },
    {
        "name": "MySubs search",
        "url": "https://www.mysubs.org/api/v1/search?q=matrix&page=1",
        "read": JSON_MAX,
        "check": _json_check({200}, lambda d: isinstance(d, (list, dict)), "JSON body"),
    },
    {
        "name": "TorBox API route alive (no key -> 401)",
        "url": "https://api.torbox.app/v1/api/user/me",
        "check": _ok_status({200, 401}),
    },
    {
        "name": "Real-Debrid API route alive (no key -> 401)",
        "url": "https://api.real-debrid.com/rest/1.0/user",
        "check": _ok_status({200, 401}),
    },
    {
        "name": "Premiumize API route alive (no key -> 200 envelope / 401)",
        "url": "https://www.premiumize.me/api/account/info",
        "check": _ok_status({200, 401}),
    },
    {
        "name": "TMDb API route alive (no key -> 401)",
        "url": "https://api.themoviedb.org/3/configuration",
        "check": _ok_status({200, 401}),
    },
    {
        "name": "Fanart.tv API route alive (bad key -> 401)",
        "url": "https://webservice.fanart.tv/v3/movies/603",
        "check": _ok_status({200, 401}),
    },
    {
        "name": "RPDB host alive",
        "url": "https://api.ratingposterdb.com/",
        "check": _ok_status({200, 302, 401, 403}),
    },
    {
        "name": "Curated wallpaper (picsum)",
        "url": "https://picsum.photos/64/64",
        "read": 32,
        "check": _ok_status({200}),
    },
]


def probe(item):
    started = time.monotonic()
    url = item["url"]
    headers = {"User-Agent": UA}
    headers.update(item.get("headers", {}))
    status, ctype, data, error = 0, "", b"", None
    try:
        req = urllib.request.Request(url, headers=headers, method=item.get("method", "GET"))
        with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:  # noqa: S310 - fixed https URLs
            status = resp.status
            ctype = resp.headers.get("Content-Type", "")
            limit = item.get("read", 0)
            data = resp.read(limit) if limit else b""
    except urllib.error.HTTPError as exc:
        status = exc.code
        ctype = exc.headers.get("Content-Type", "") if exc.headers else ""
        error = None  # HTTP status is meaningful; check() decides pass/fail
    except Exception as exc:  # noqa: BLE001
        error = f"{type(exc).__name__}: {exc}"
    ms = int((time.monotonic() - started) * 1000)
    detail = error
    if detail is None:
        detail = item["check"](status, ctype, data) or ""
        detail = "" if status and not detail else detail
    ok = not detail
    if not ok and status and not error:
        detail = item["check"](status, ctype, data) or detail
    return {
        "name": item["name"],
        "url": url,
        "status": status,
        "ok": ok,
        "detail": "" if ok else (detail or "check failed"),
        "ms": ms,
    }


def main() -> int:
    started_at = datetime.now(timezone.utc)
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        results = list(pool.map(probe, CHECKS))
    failed = [r for r in results if not r["ok"]]

    status_doc = {
        "checkedAt": started_at.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "total": len(results),
        "failed": len(failed),
        "checks": results,
    }
    status_path = Path("site/public/status.json")
    status_path.parent.mkdir(parents=True, exist_ok=True)
    status_path.write_text(json.dumps(status_doc, indent=2) + "\n", encoding="utf-8")

    lines = [
        f"Provider health audit — {status_doc['checkedAt']} — {len(results) - len(failed)}/{len(results)} OK",
        "",
        "| Check | Status | HTTP | ms | Detail |",
        "| --- | --- | --- | --- | --- |",
    ]
    for r in results:
        detail = r["detail"].replace("|", "\\|").replace("\n", " ")
        lines.append(
            f"| {r['name']} | {'OK' if r['ok'] else 'FAIL'} | {r['status']} | {r['ms']} | {detail} |"
        )
    report = "\n".join(lines) + "\n"
    Path("audit.md").write_text(report, encoding="utf-8")
    print(report)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as fh:
            fh.write(report)
    output = os.environ.get("GITHUB_OUTPUT")
    if output:
        with open(output, "a", encoding="utf-8") as fh:
            fh.write(f"failed={len(failed)}\n")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())