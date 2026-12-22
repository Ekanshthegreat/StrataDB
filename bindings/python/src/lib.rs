//! Read one validated log into an immutable Python view.
use engine::{journal::Journal, MemTable};
use pyo3::{exceptions::PyValueError, prelude::*, types::PyBytes};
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
