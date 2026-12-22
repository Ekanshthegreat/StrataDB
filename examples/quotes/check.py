"""Compare the Rust replay example with a DuckDB query over a Parquet copy."""
from pathlib import Path
from random import Random
import subprocess
from tempfile import TemporaryDirectory

import duckdb

HERE = Path(__file__).resolve().parent


def generated(seed, count):
    rng = Random(seed)
    rows = []
    for i in range(count):
        symbol = rng.choice(('A', 'AA', 'ABC', 'XYZ'))
        kind = rng.choice(('Q', 'Q', 'D', 'T', 'T'))
        # Small domains force revisions, equal timestamps and out-of-order arrivals.
        ts = rng.randrange(16)
        source = i if kind == 'T' else rng.randrange(4)
        ticks = 0 if kind == 'D' else rng.randrange(-20, 101)
        rows.append(f'{kind}\t{symbol}\t{ts}\t{source}\t{ticks}\n')
    return ''.join(rows)


def check(data):
    with TemporaryDirectory() as folder, duckdb.connect() as db:
        root = Path(folder)
        result = subprocess.run(
            ['cargo', 'run', '--locked', '--quiet', '--example', 'quotes', '--', root / 'session.wal'],
            cwd=HERE.parents[1], input=data, text=True, stdout=subprocess.PIPE, check=True,
        )
        actual = []
        for line in result.stdout.splitlines():
            seq, bid = line.split('\t')
            actual.append((int(seq), None if bid == 'NA' else int(bid)))

        rows = [(seq, *line.split('\t')) for seq, line in enumerate(data.splitlines(), 1)]
        db.execute('CREATE TABLE tape(seq BIGINT, kind VARCHAR, symbol VARCHAR, '
                   'ts UBIGINT, source_id UBIGINT, price BIGINT)')
        db.executemany('INSERT INTO tape VALUES (?, ?, ?, ?, ?, ?)', rows)
        path = str(root / 'events.parquet')
        db.table('tape').write_parquet(path)
        db.read_parquet(path).create_view('events')
        expected = db.execute((HERE / 'reference.sql').read_text()).fetchall()
        if len(actual) != len(expected):
            raise AssertionError(f'trade count differs: {len(actual)} vs {len(expected)}')
        for rust, sql in zip(actual, expected):
            if rust != sql:
                raise AssertionError(f'Rust {rust}, DuckDB {sql}')
        print(f'{len(rows)} events, {len(actual)} trades matched')


if __name__ == '__main__':
    check((HERE / 'session.tsv').read_text())
    check(generated(seed=42, count=1000))
