mod fs;
mod json;
mod math;
pub(crate) mod python;
mod random;
use crate::{diagnostic::Diagnostic, source::Span, types::Ty};
use rat::{
    gc::Heap,
    runtime::{Number as N, Value as V},
};
use std::path::Path;
type Result<T> = std::result::Result<T, Diagnostic>;
const LIMIT: usize = 1024 * 1024;
#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "aot", derive(serde::Serialize, serde::Deserialize))]
pub enum Native {
    Input,
    Codepoint,
    Sqrt,
    Sin,
    Cos,
    Seed,
    RandInt,
    Random,
    Read,
    Write,
    Parse,
    Stringify,
    PySqrt,
    PySin,
    PyCos,
}
use Native::*;
pub fn exports(module: &str) -> Option<&'static [(&'static str, Native)]> {
    Some(match module {
        "std.text" => &[("codepoint", Codepoint)],
        "python.math" => &[("sqrt", PySqrt), ("sin", PySin), ("cos", PyCos)],
        "std.math" => &[("sqrt", Sqrt), ("sin", Sin), ("cos", Cos)],
        "std.random" => &[("seed", Seed), ("randint", RandInt), ("random", Random)],
        "std.fs" => &[("read", Read), ("write", Write)],
        "std.json" => &[("parse", Parse), ("stringify", Stringify)],
        _ => return None,
    })
}
impl Native {
    pub fn accepts(self, n: usize) -> bool {
        n == match self {
            Input => return n <= 1,
            Random => 0,
            Write | RandInt => 2,
            _ => 1,
        }
    }
    pub fn check(self, args: &[Ty], s: Span) -> Result<Ty> {
        use Ty::*;
        Ok(match (self, args) {
            (Sqrt | Sin | Cos | PySqrt | PySin | PyCos, [Int | Float]) | (Random, []) => Float,
            (Seed, [Int]) | (Write, [Str, Str]) => Unit,
            (RandInt, [Int, Int]) => Int,
            (Input, [] | [Str]) | (Read, [Str]) => Str,
            (Input, _) => {
                return Err(Diagnostic::new(
                    s,
                    "E201",
                    "подсказка read должна быть строкой, например read(\"Имя? \")",
                ))
            }
            (Codepoint, [Str]) => Int,
            (Parse, [Str]) => Json,
            (Stringify, [t]) if json::supported(t) => Str,
            _ => {
                return Err(Diagnostic::new(
                    s,
                    "E201",
                    "неверный тип аргумента стандартной функции",
                ))
            }
        })
    }
}
#[derive(Clone)]
pub struct Context<'a> {
    pub(crate) root: &'a Path,
    pub(crate) runner: Option<crate::vm::jobs::Runner>,
    pub(crate) task_depth: usize,
    pub(crate) stop: Option<std::sync::Arc<crate::vm::jobs::Cancellation>>,
    rng: random::Generator,
    deferred: bool,
    pending: Option<fs::Pending>,
}
impl<'a> Context<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self {
            root,
            runner: None,
            stop: None,
            task_depth: 0,
            rng: random::Generator::default(),
            deferred: false,
            pending: None,
        }
    }
    pub fn interactive(root: &'a Path) -> Self {
        Self {
            deferred: true,
            ..Self::new(root)
        }
    }
    pub fn commit(&mut self) -> Result<()> {
        if let Some(file) = self.pending.take() {
            file.commit()?;
        }
        Ok(())
    }
    pub fn call(&mut self, op: Native, args: &[&V], heap: &Heap, s: Span) -> Result<V> {
        if self.stop.is_some() && matches!(op, Input | Write) {
            return Err(Diagnostic::new(
                s,
                "E310",
                "ввод с клавиатуры и запись файла выполняйте в главной программе",
            ));
        }
        match (op, args) {
            (Codepoint, [V::Str(t)]) => {
                let mut chars = t.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Ok(V::Number(N::Int((c as u32).into()))),
                    _ => Err(Diagnostic::new(s, "E304", "codepoint требует один символ")),
                }
            }
            (Input, []) => input("", s),
            (Input, [V::Str(prompt)]) => input(prompt, s),
            (PySqrt | PySin | PyCos, [V::Number(n)]) => python::call(self, op, n, s),
            (Sqrt | Sin | Cos, [V::Number(n)]) => math::eval(op, n, s),
            (Seed | RandInt | Random, _) => self.rng.eval(op, args, s),
            (Read, [V::Str(path)]) => match &self.pending {
                Some(file) => file.read(self.root, path, s),
                None => fs::read(self.root, path, s),
            },
            (Write, [V::Str(path), V::Str(text)]) => {
                if self.pending.is_some() {
                    return Err(Diagnostic::new(
                        s,
                        "E303",
                        "REPL допускает одну запись за команду",
                    ));
                }
                let file = fs::Pending::prepare(self.root, path, text, s)?;
                if self.deferred {
                    self.pending = Some(file);
                    Ok(V::Unit)
                } else {
                    file.commit()
                }
            }
            (Parse, [V::Str(text)]) => json::parse(text, s),
            (Stringify, [v]) => json::stringify(heap, v, s),
            _ => Err(crate::bytecode::invalid(s)),
        }
    }
}
#[cfg(test)]
const TEST_SPAN: Span = Span {
    source: crate::source::SourceId(0),
    start: 0,
    end: 0,
};

fn input(prompt: &str, s: Span) -> Result<V> {
    use std::io::{self, BufRead, Read as _, Write};
    let failed = |_| Diagnostic::new(s, "E303", "ошибка чтения строки или вывода приглашения");
    let mut out = io::stdout().lock();
    out.write_all(prompt.as_bytes())
        .and_then(|_| out.flush())
        .map_err(failed)?;
    drop(out);
    let mut line = Vec::new();
    let mut stdin = io::stdin().lock();
    let count = (&mut stdin)
        .take((LIMIT + 2) as u64)
        .read_until(b'\n', &mut line)
        .map_err(failed)?;
    if count == 0 {
        return Err(Diagnostic::new(s, "E303", "конец ввода"));
    }
    if line.ends_with(b"\n") {
        line.pop();
        if line.ends_with(b"\r") {
            line.pop();
        }
    } else if count > LIMIT {
        let mut chunk = Vec::new();
        while (&mut stdin)
            .take(8192)
            .read_until(b'\n', &mut chunk)
            .map_err(failed)?
            != 0
        {
            if chunk.ends_with(b"\n") {
                break;
            }
            chunk.clear();
        }
    }
    if line.len() > LIMIT {
        return Err(Diagnostic::new(s, "E303", "строка длиннее 1 МиБ"));
    }
    String::from_utf8(line)
        .map(V::Str)
        .map_err(|_| Diagnostic::new(s, "E303", "ожидалась строка UTF-8"))
}
