# Corpus

Real-world PC-Axis files harvested from statistical-office APIs, to
serve as a wide regression corpus for the parser. Distinct from
`tests/data/` (hand-pinned fixtures) and `tests/fixtures/`
(synthetic edge cases): this directory is machine-harvested and
refreshable, and NOT committed wholesale — only selected files get
promoted to `tests/data/` after proving interesting.

## Sources

Harvested via `tools/discover_px_tables.py` (JSON tree walk) and
`tools/download_corpus.py` (POST `{"query":[],"response":{"format":"px"}}`,
the pxweb convention; SSB uses the same shape on flat /table/<id>).

| Office | API | Notes |
|---|---|---|
| Iceland (Hagstofa) | px.hagstofa.is pxweb | is/en LANGUAGES, UTF-8 |
| Sweden (SCB) | api.scb.se doris | iso-8859-1 declared |
| Norway (SSB) | data.ssb.no v0 | iso-8859-1 declared |
| Finland (StatFin) | statfin.stat.fi pxweb | fi/sv/en variants |

Offices that no longer serve raw PX over plain HTTP (Denmark's new
statbank API, Ireland CSO, Albania INSTAT, Austria, Hungary KSH,
Scotland, Croatia DZS, Cyprus, Malta as of 2026-12) are excluded;
the remaining seven fixtures in `tests/data/` (INE Spain, StatFin,
BFS Switzerland) cover those encodings already.

## Usage

    .venv/bin/python tools/discover_px_tables.py     # refresh table list
    .venv/bin/python tools/download_corpus.py        # fetch all files
    cargo run --release --example parse_check corpus/*.px

`corpus/manifest.json` records byte sizes, sources and per-file
status after each harvest.
