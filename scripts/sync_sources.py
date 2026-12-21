#!/usr/bin/env python3
"""Build the united Helix source catalogue from Hydra and Yamata.

The Hydra catalogue is behind Cloudflare, so this uses Yamata's mirror map:
each key is the original Hydra feed URL and each value is a working mirror.
Yamata's own catalogue is fetched from its public index. The result is a
single JSON file the launcher, website and wiki can consume.

Usage:
    python3 scripts/sync_sources.py
    python3 scripts/sync_sources.py --out data/sources.json --check
    python3 -m unittest scripts.test_sync_sources
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone
from pathlib import Path
from typing import Iterable

YAMATA_INDEX_URL = (
    "https://raw.githubusercontent.com/PowerIndex-x/yamata-launcher-links/"
    "main/sources/download-sources.json"
)
HYDRA_MIRROR_URL = (
    "https://raw.githubusercontent.com/PowerIndex-x/yamata-launcher-links/"
    "main/public/data/hydra-links-mirror.json"
)
USER_AGENT = "Helix-Source-Sync/1.0 (+https://github.com/SSIT2051/Helix)"


def fetch_json(url: str, timeout: int = 30) -> object:
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(request, timeout=timeout) as response:
        if response.status != 200:
            raise RuntimeError(f"{url} returned HTTP {response.status}")
        return json.load(response)


def normalize_url(url: str) -> str:
    parsed = urllib.parse.urlsplit(url.strip())
    if parsed.scheme not in ("http", "https") or not parsed.netloc:
        return ""
    path = parsed.path.rstrip("/") or "/"
    return urllib.parse.urlunsplit(
        (parsed.scheme.lower(), parsed.netloc.lower(), path, parsed.query, "")
    )


def slug(value: str) -> str:
    cleaned = re.sub(r"[^a-z0-9]+", "-", value.lower()).strip("-")
    return cleaned or "source"


DISPLAY_NAMES = {
    "fitgirl": "FitGirl",
    "steamrip": "SteamRip",
    "onlinefix": "OnlineFix",
    "dodi": "DODI",
    "xatab": "Xatab",
    "gog": "GOG",
    "atop-games": "Atop Games",
    "rexagames": "RexaGames",
    "empress": "EMPRESS",
    "kaoskrew": "KaOsKrew",
    "tinyrepacks": "TinyRepacks",
    "skidrow": "Skidrow",
    "rutor": "RuTor",
}


def humanize(stem: str) -> str:
    named = DISPLAY_NAMES.get(stem.lower())
    if named:
        return named
    words = re.sub(r"[_-]+", " ", stem).strip()
    if not words:
        return "Hydra source"
    return words.title()


def hydra_entries(mirror: dict[str, str]) -> list[dict]:
    entries: list[dict] = []
    for original, mirror_url in mirror.items():
        original = normalize_url(original)
        mirror_url = normalize_url(mirror_url)
        if not original or not mirror_url:
            continue
        stem = Path(urllib.parse.urlsplit(original).path).stem
        entries.append(
            {
                "id": f"hydra-{slug(stem)}",
                "title": humanize(stem),
                "description": "Hydra community source feed",
                "url": original,
                "mirrorUrl": mirror_url,
                "origins": ["hydra"],
                "tags": ["hydra"],
                "feed": True,
            }
        )
    return entries


def yamata_entries(index: Iterable[dict]) -> list[dict]:
    entries: list[dict] = []
    for source in index:
        if not isinstance(source, dict):
            continue
        title = str(source.get("title") or "").strip()
        url = normalize_url(str(source.get("url") or ""))
        if not title or not url:
            continue
        tags = [str(tag) for tag in source.get("tags", []) if isinstance(tag, str)]
        entries.append(
            {
                "id": f"yamata-{slug(title)}",
                "title": title,
                "description": str(source.get("description") or "").strip(),
                "url": url,
                "origins": ["yamata"],
                "tags": tags,
                "feed": True,
            }
        )
    return entries


def merge_sources(*groups: Iterable[dict]) -> list[dict]:
    merged: dict[str, dict] = {}
    for group in groups:
        for entry in group:
            key = normalize_url(entry.get("url", ""))
            if not key:
                continue
            current = merged.get(key)
            if current is None:
                merged[key] = dict(entry)
                continue
            origins = set(current.get("origins", [])) | set(entry.get("origins", []))
            current["origins"] = sorted(origins)
            tags = set(current.get("tags", [])) | set(entry.get("tags", []))
            current["tags"] = sorted(tags)
            if not current.get("description") and entry.get("description"):
                current["description"] = entry["description"]
            if not current.get("mirrorUrl") and entry.get("mirrorUrl"):
                current["mirrorUrl"] = entry["mirrorUrl"]
    return sorted(merged.values(), key=lambda row: (row["title"].lower(), row["id"]))


def check_url(url: str, timeout: int = 20) -> str:
    request = urllib.request.Request(
        url, headers={"User-Agent": USER_AGENT}, method="GET"
    )
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            response.read(1)
            return "ok" if response.status == 200 else f"http-{response.status}"
    except urllib.error.HTTPError as error:
        return f"http-{error.code}"
    except Exception as error:  # noqa: BLE001 - status is data, not a failure
        return f"error-{type(error).__name__}"


def build_catalogue(index: object, mirror: object, check: bool = False) -> dict:
    if not isinstance(index, list):
        raise RuntimeError("Yamata index is not a JSON array")
    if not isinstance(mirror, dict):
        raise RuntimeError("Hydra mirror is not a JSON object")
    sources = merge_sources(hydra_entries(mirror), yamata_entries(index))
    if check:
        for source in sources:
            source["status"] = check_url(source.get("mirrorUrl") or source["url"])
    return {
        "generatedAt": datetime.now(timezone.utc).replace(microsecond=0).isoformat(),
        "count": len(sources),
        "sources": sources,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default="data/sources.json", help="output JSON path")
    parser.add_argument(
        "--check",
        action="store_true",
        help="request each feed and record its status (slower)",
    )
    parser.add_argument(
        "--index-url", default=YAMATA_INDEX_URL, help="Yamata catalogue URL"
    )
    parser.add_argument(
        "--mirror-url", default=HYDRA_MIRROR_URL, help="Hydra mirror-map URL"
    )
    args = parser.parse_args(argv)

    catalogue = build_catalogue(
        fetch_json(args.index_url), fetch_json(args.mirror_url), check=args.check
    )
    output = Path(args.out)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(
        json.dumps(catalogue, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(f"wrote {catalogue['count']} sources to {output}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
