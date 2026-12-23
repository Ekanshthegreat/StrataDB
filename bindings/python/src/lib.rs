//! Read one validated log into an immutable Python view.
use engine::{journal::Journal, Error, MemTable};
use pyo3::{
    exceptions::PyValueError,
    prelude::*,
    types::{PyBytes, PyList},
};
use std::path::PathBuf;

#[pyclass(frozen, module = "stratadb")]
struct History {
    table: MemTable,
}

#[pymethods]
impl History {
    #[new]
    fn new(py: Python<'_>, path: PathBuf) -> PyResult<Self> {
        let table = py.detach(move || Journal::read(path))?;
        Ok(Self { table })
    }

    #[getter]
    fn snapshot(&self) -> u64 {
        self.table.snapshot()
    }

    #[pyo3(signature = (key, *, at=None))]
    fn get<'py>(
        &self,
        py: Python<'py>,
        key: &[u8],
        at: Option<u64>,
    ) -> PyResult<Option<Bound<'py, PyBytes>>> {
        let value = self
            .table
            .get_at(key, at.unwrap_or(self.snapshot()))
            .map_err(|_| PyValueError::new_err("future snapshot"))?;
        Ok(value.map(|bytes| PyBytes::new(py, bytes)))
    }

    /// Export visible entries in [start, end) in bytewise order.
    #[pyo3(signature = (start, end, *, at=None))]
    fn scan_arrow<'py>(
        &self,
        py: Python<'py>,
        start: &[u8],
        end: &[u8],
        at: Option<u64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let arrow = py.import("pyarrow")?;
        let rows = py
            .detach(|| {
                self.table
                    .scan_at(start, end, at.unwrap_or(self.snapshot()))
            })
            .map_err(|err| match err {
                Error::InvalidRange => PyValueError::new_err("reversed range"),
                _ => PyValueError::new_err("future snapshot"),
            })?;

        // Name the type explicitly so an empty snapshot stays binary, not null.
        let binary = arrow.call_method0("binary")?;
        let column = |index: usize| {
            let values = PyList::new(
                py,
                rows.iter()
                    .map(|(key, value)| PyBytes::new(py, [key, value][index])),
            )?;
            arrow.call_method1("array", (values, &binary))
        };
        let columns = PyList::new(py, [column(0)?, column(1)?])?;
        arrow
            .getattr("RecordBatch")?
            .call_method1("from_arrays", (columns, vec!["key", "value"]))
    }

    /// Look up a batch of (key, snapshot) pairs in input order.
    fn lookup_many(
        &self,
        py: Python<'_>,
        queries: Vec<(Vec<u8>, u64)>,
    ) -> PyResult<Vec<Option<Py<PyBytes>>>> {
        let results = py
            .detach(|| {
                queries
                    .iter()
                    .map(|(key, at)| self.table.get_at(key, *at))
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(|_| PyValueError::new_err("future snapshot"))?;
        Ok(results
            .into_iter()
            .map(|value| value.map(|v| PyBytes::new(py, v).unbind()))
            .collect())
    }
}

#[pymodule]
fn stratadb(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<History>()
}
