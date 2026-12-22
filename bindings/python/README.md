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
