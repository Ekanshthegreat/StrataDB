# Read a StrataDB log from Python

From the repository root in a Python 3.10+ virtual environment with Rust installed:

```sh
python -m pip install ./bindings/python
cargo build --locked --bin strata
python bindings/python/test_history.py
```

```python
from stratadb import History

prices = History("quotes.wal")
print(prices.snapshot)
print(prices.lookup_many([(b"AAPL", 1), (b"AAPL", 2)]))
```

Opening validates the entire log under a shared lock and loads history into
memory. Reopen to see new writes. Missing and deleted keys return `None`.
Empty values return `b""`. A future snapshot rejects the whole batch.
The extension releases the GIL during replay and batch lookup. Returning
bytes to Python still requires copies.

### Export a historical range

Install with `python -m pip install './bindings/python[arrow]'` for PyArrow.
The end key is exclusive. Deleted keys are omitted.

```python
import pyarrow as pa
import pyarrow.parquet as pq
from stratadb import History

history = History("quotes.wal")
batch = history.scan_arrow(b"A", b"B", at=2)
pq.write_table(pa.Table.from_batches([batch]), "snapshot.parquet")
```

The scan materializes the range and copies keys and values into binary
columns. Keep ranges small enough to fit in memory.
