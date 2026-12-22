"""Run from the repository root after building the CLI and installing the wheel."""
from pathlib import Path
import subprocess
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


if __name__ == '__main__':
    unittest.main()
