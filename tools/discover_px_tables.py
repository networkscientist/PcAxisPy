#!/usr/bin/env python3
"""Discover PC-Axis tables from live pxweb/SCB/SSB APIs.

Walks the JSON trees of confirmed-working statistical offices,
samples tables with breadth (many subjects) rather than depth,
and writes a manifest of (office, path, url, title) tuples.

Usage: .venv/bin/python tools/discover_px_tables.py [manifest.json]
"""

import json
import sys
import time
import urllib.request
from pathlib import Path

SOURCES = [
    # (office, base_url, language_variant)
    ('Iceland', 'https://px.hagstofa.is/pxen/api/v1/en', 'pxweb'),
    ('Sweden', 'https://api.scb.se/OV0104/v1/doris/en/ssd', 'scb'),
    ('Norway', 'https://data.ssb.no/api/v0/no', 'ssb'),
    ('Finland', 'https://statfin.stat.fi/PXWeb/api/v1/en/StatFin', 'pxweb'),
]

MAX_PER_OFFICE = 30
MAX_PER_CATEGORY = 4


def fetch_json(url: str, timeout: int = 20) -> object:
    req = urllib.request.Request(
        url, headers={'User-Agent': 'pcaxispy-corpus-builder/0.1'}
    )
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read())


def walk_pxweb(base: str, office: str, out: list) -> None:
    """Depth-limited walk of a pxweb tree; sample tables per category."""
    per_cat: dict[str, int] = {}
    queue: list[str] = ['']
    while queue and sum(1 for e in out if e['office'] == office) < MAX_PER_OFFICE:
        rel = queue.pop(0)
        url = f'{base}{rel}'
        try:
            node = fetch_json(url)
        except Exception as exc:
            print(f'  skip {rel}: {exc}', file=sys.stderr)
            continue
        if not isinstance(node, list):
            continue
        cat = rel.split('/')[1] if rel.count('/') >= 1 else ''
        for item in node:
            if sum(1 for e in out if e['office'] == office) >= MAX_PER_OFFICE:
                break
            iid = item.get('id') or item.get('dbid')
            itype = item.get('type')
            if itype == 't':
                if per_cat.get(cat, 0) >= MAX_PER_CATEGORY:
                    continue
                per_cat[cat] = per_cat.get(cat, 0) + 1
                out.append(
                    {
                        'office': office,
                        'path': f'{rel}/{iid}',
                        'url': url,
                        'table': iid,
                        'title': item.get('text', ''),
                    }
                )
            elif itype == 'l' or 'dbid' in item:
                queue.append(f'{rel}/{iid}')
        time.sleep(0.3)  # be polite


def walk_ssb(base: str, office: str, out: list) -> None:
    """SSB v0: flat table ids under /table/. Curated popular ids
    (stable, documented on ssb.no)."""
    ssb_ids = [
        '05283',
        '07459',
        '07902',
        '08403',
        '08659',
        '09172',
        '03013',
        '10211',
        '10841',
        '11026',
        '11556',
        '12278',
    ]
    out.extend(
        {
            'office': office,
            'path': f'/table/{tid}',
            'url': f'{base}/table/{tid}',
            'table': tid,
            'title': '',
        }
        for tid in ssb_ids
    )


def main() -> None:
    manifest: list[dict] = []
    for office, base, kind in SOURCES:
        print(f'Walking {office} ({base}) ...')
        n_before = len(manifest)
        if kind == 'pxweb':
            walk_pxweb(base, office, manifest)
        elif kind == 'scb':
            walk_pxweb(base, office, manifest)  # doris is pxweb-shaped
        elif kind == 'ssb':
            walk_ssb(base, office, manifest)
        print(f'  {office}: {len(manifest) - n_before} tables')
        time.sleep(1)

    out_file = Path(sys.argv[1] if len(sys.argv) > 1 else 'tools/px_manifest.json')
    out_file.parent.mkdir(parents=True, exist_ok=True)
    out_file.write_text(json.dumps(manifest, indent=1, ensure_ascii=False))
    print(f'Wrote {len(manifest)} entries to {out_file}')


if __name__ == '__main__':
    main()
