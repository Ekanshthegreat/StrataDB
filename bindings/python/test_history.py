"""Run from the repository root after building the CLI and installing the wheel."""
from pathlib import Path
import subprocess
from importlib.util import find_spec
from tempfile import TemporaryDirectory
import unittest

from stratadb import History


class HistoryTests(unittest.TestCase):
    def test_restore_and_batch(self):
        with TemporaryDirectory() as folder:
            path = Path(folder) / 'quotes.wal'

            def write(*args):
                subprocess.run(['target/debug/strata', path, *args], check=True, capture_output=True)

            write('init')
            write('put', 'A', '42')
            write('put', 'A', '')
            before = History(path)
            write('delete', 'A')
            latest = History(path)
            self.assertEqual(before.snapshot, 2)
            self.assertEqual(before.get(b'A'), b'')
            self.assertIsNone(latest.get(b'A'))
            self.assertEqual(latest.get(b'A', at=1), b'42')
            self.assertEqual(latest.lookup_many([(b'A', 3), (b'A', 1), (b'A', 2), (b'B', 1)]),
                             [None, b'42', b'', None])
            with self.assertRaises(ValueError):
                before.lookup_many([(b'A', 1), (b'A', 3)])
            with self.assertRaises(ValueError):
                latest.get(b'A', at=4)
            path.write_bytes(path.read_bytes()[:-1])
            with self.assertRaises(OSError):
                History(path)


    @unittest.skipUnless(find_spec("pyarrow"), "requires the arrow extra")
    def test_historical_arrow_ranges(self):
        import pyarrow as pa
        import pyarrow.parquet as pq

        with TemporaryDirectory() as folder:
            path = Path(folder) / 'rows.wal'
            for args in [('init',), ('put', 'B', '42'), ('put', 'A', ''), ('delete', 'A')]:
                subprocess.run(['target/debug/strata', path, *args], check=True, capture_output=True)
            history = History(path)
            batch = history.scan_arrow(b'A', b'C', at=2)
            self.assertIsInstance(batch, pa.RecordBatch)
            self.assertEqual(batch.to_pydict(), {'key': [b'A', b'B'], 'value': [b'', b'42']})
            self.assertEqual(history.scan_arrow(b'A', b'B', at=2).num_rows, 1)
            empty = history.scan_arrow(b'A', b'B')
            self.assertEqual(empty.num_rows, 0)
            self.assertEqual(empty.schema, pa.schema([('key', pa.binary()), ('value', pa.binary())]))
            with self.assertRaises(ValueError):
                history.scan_arrow(b'C', b'A')
            with self.assertRaises(ValueError):
                history.scan_arrow(b'A', b'C', at=4)
            out = Path(folder) / 'snapshot.parquet'
            pq.write_table(pa.Table.from_batches([batch]), out)
            self.assertEqual(pq.read_table(out).to_pydict(), batch.to_pydict())


if __name__ == '__main__':
    unittest.main()
