#!/usr/bin/env python3
"""Download PX files per the discovery manifest, through each office's
API convention (POST format:px for pxweb-style APIs, SSB flat /table/id).

Verifies each file is raw PC-Axis (starts with a known keyword),
records byte size and dimension count, writes corpus/manifest.json.

Usage: .venv/bin/python tools/download_corpus.py [--limit N]
"""

import json
import sys
import time
import urllib.request
from pathlib import Path
from typing import Optional

CORPUS = Path('corpus')
MANIFEST = Path('tools/px_manifest.json')


def office_url(entry: dict) -> tuple[str, Optional[dict]]:
    """Return (request_url, payload). payload != None means POST."""
    if entry['office'] == 'Norway':
        # SSB v0: POST {"query":[],"response":{"format":"px"}} to /table/<id>
        return entry['url'], {'query': [], 'response': {'format': 'px'}}
    # pxweb/SCB doris: same POST shape against the table path
    return entry['url'].rsplit('/', 0)[0] + '/' + entry['table'], {
        'query': [],
        'response': {'format': 'px'},
    }


def main() -> None:
    limit = (
        int(sys.argv[sys.argv.index('--limit') + 1]) if '--limit' in sys.argv else None
    )
    entries = json.loads(MANIFEST.read_text())
    if limit:
        entries = entries[:limit]
    CORPUS.mkdir(exist_ok=True)
    ok, fail = 0, 0
    report = []
    for i, entry in enumerate(entries):
        url, payload = office_url(entry)
        name = f'{entry["office"]}__{entry["table"].replace("/", "_").replace(".px", "")}.px'
        dest = CORPUS / name
        try:
            if payload is not None:
                req = urllib.request.Request(
                    url,
                    data=json.dumps(payload).encode(),
                    headers={
                        'Content-Type': 'application/json',
                        'User-Agent': 'pcaxispy-corpus-builder/0.1',
                    },
                )
            else:
                req = urllib.request.Request(
                    url, headers={'User-Agent': 'pcaxispy-corpus-builder/0.1'}
                )
            with urllib.request.urlopen(req, timeout=60) as r:
                data = r.read()
            head = data[:200].decode('utf-8', errors='replace').upper()
            if not any(
                k in head for k in ('CHARSET', 'AXIS-VERSION', 'TITLE', 'CODEPAGE')
            ):
                raise ValueError(f'not PC-Axis: {data[:80]!r}')
            dest.write_bytes(data)
            ok += 1
            report.append({'name': name, 'bytes': len(data), 'status': 'ok', **entry})
        except Exception as exc:
            fail += 1
            report.append({'name': name, 'bytes': 0, 'status': f'FAIL: {exc}', **entry})
            print(f'[{i + 1}/{len(entries)}] FAIL {name}: {exc}', file=sys.stderr)
        time.sleep(0.4)  # politeness
    (CORPUS / 'manifest.json').write_text(
        json.dumps(report, indent=1, ensure_ascii=False)
    )
    print(f'Done: {ok} ok, {fail} failed')


if __name__ == '__main__':
    main()
