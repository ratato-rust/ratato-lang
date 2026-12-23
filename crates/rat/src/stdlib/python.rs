//! Мост загружается только в отдельном изолированном процессе CPython.
//! В Python передаются имя разрешённой функции и число, без кода программы.
use super::*;
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const DRIVER: &str = r#"
import importlib.machinery as loaders, importlib.util as util, sys
loader = loaders.ExtensionFileLoader("ratato_python", sys.argv[1])
spec = util.spec_from_loader(loader.name, loader)
bridge = util.module_from_spec(spec)
loader.exec_module(bridge)
try:
    print(bridge.calculate(sys.argv[2], float(sys.argv[3])))
except (ValueError, OverflowError):
    sys.exit(34)
"#;
fn location(key: &str, s: Span) -> Result<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file())
        .ok_or_else(|| {
            Diagnostic::new(
                s,
                "E311",
                "для python.math задайте абсолютные пути RAT_PYTHON и RAT_PYTHON_BRIDGE",
            )
        })
}
pub(crate) fn configured(s: Span) -> Result<(PathBuf, PathBuf)> {
    Ok((
        location("RAT_PYTHON", s)?,
        location("RAT_PYTHON_BRIDGE", s)?,
    ))
}
pub(super) fn call(ctx: &Context, op: Native, n: &N, s: Span) -> Result<V> {
    let name = match op {
        PySqrt => "sqrt",
        PySin => "sin",
        PyCos => "cos",
        _ => return Err(crate::bytecode::invalid(s)),
    };
    let (python, bridge) = configured(s)?;
    let bad = || {
        Diagnostic::new(
            s,
            "E311",
            "не удалось запустить python.math, проверьте интерпретатор и мост PyO3",
        )
    };
    let domain = || Diagnostic::new(s, "E304", "число вне области определения функции");
    let x = n.float().map_err(|_| domain())?;
    let mut child = Command::new(python)
        .args(["-I", "-S", "-c", DRIVER])
        .arg(bridge)
        .arg(name)
        .arg(x.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| bad())?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.code() == Some(34) {
                    return Err(domain());
                }
                if !status.success() {
                    return Err(bad());
                }
                break;
            }
            Ok(None)
                if start.elapsed() < Duration::from_secs(5)
                    && crate::vm::jobs::active(ctx, s).is_ok() =>
            {
                std::thread::sleep(Duration::from_millis(5))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                crate::vm::jobs::active(ctx, s)?;
                return Err(Diagnostic::new(
                    s,
                    "E312",
                    "python.math не ответил за 5 секунд",
                ));
            }
        }
    }
    let mut text = String::new();
    child
        .stdout
        .take()
        .ok_or_else(bad)?
        .take(128)
        .read_to_string(&mut text)
        .map_err(|_| bad())?;
    let value = text.trim().parse::<f64>().map_err(|_| bad())?;
    if !value.is_finite() {
        return Err(domain());
    }
    Ok(V::Number(N::Float(value)))
}
