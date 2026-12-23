//! Только числа пересекают границу отдельного процесса CPython.
use pyo3::prelude::*;

#[pyfunction]
fn calculate(py: Python<'_>, name: &str, x: f64) -> PyResult<f64> {
    if !matches!(name, "sqrt" | "cos" | "sin") {
        return Err(pyo3::exceptions::PyValueError::new_err("unknown operation"));
    }
    py.import("math")?.getattr(name)?.call1((x,))?.extract()
}

#[pymodule]
fn ratato_python(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(calculate, module)?)
}
