"""Big-file performance measurement (152 MB / 67.1M-cell fixture).

Not a pytest: too slow/heavy for the suite. Run manually:
    .venv/bin/python tests/perf_bigfile.py
"""

import resource
import time
from pathlib import Path

from pcaxispy import PxFile

BIG = Path(__file__).parent / 'data' / 'px-x-0102010000_101.px'
OUT = Path('/tmp/big.parquet')


def main() -> None:
    t0 = time.perf_counter()
    px = PxFile(BIG)
    t1 = time.perf_counter()
    # Metadata-only construction since issue #1: DATA values are
    # validated (counted against the dimension product) but not
    # retained, so peak RSS here is the file text + metadata.
    rss_after_meta = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1e6
    print(f'METADATA   : {t1 - t0:6.1f} s  ({px.n_rows} rows)')

    df = px.to_polars()
    t2 = time.perf_counter()
    print(
        f'TO_POLARS  : {t2 - t1:6.1f} s  ({len(df)} rows, {df.estimated_size("gb"):.2f} GB)'
    )

    t2 = time.perf_counter()
    px.to_polars().write_parquet(OUT)
    t3 = time.perf_counter()
    print(f'TO_PARQUET : {t3 - t2:6.1f} s  ({OUT.stat().st_size / 1e9:.2f} GB file)')

    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1e6
    print(f'RSS@meta   : {rss_after_meta:6.2f} GB')
    print(f'PEAK RSS   : {peak:6.2f} GB')


if __name__ == '__main__':
    main()
