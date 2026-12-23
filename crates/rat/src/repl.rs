use crate::{
    bytecode, frontend, hir::Statement, modules::Sources, source::SourceId, stdlib::Context,
    token::TokenKind, vm,
};
use rat::gc::Heap;
use std::{
    io::{self, IsTerminal, Write},
    path::Path,
};

#[derive(Default)]
struct History {
    declarations: String,
    body: String,
    statements: usize,
    lambdas: bool,
}
struct Session<'a> {
    history: History,
    heap: Heap,
    locals: vm::Locals,
    context: Context<'a>,
    root: &'a Path,
}
impl<'a> Session<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            history: History::default(),
            heap: Heap::default(),
            locals: vm::Locals::default(),
            context: Context::interactive(root),
            root,
        }
    }
    fn eval(&mut self, line: &str) -> Result<Vec<u8>, String> {
        let old = &self.history;
        let mut body = old.body.clone();
        let mut declarations = old.declarations.clone();
        let tokens = frontend::lex(SourceId(0), line).map_err(|e| e[0].render("<repl>", line))?;
        let first = tokens.first().map(|t| t.text).unwrap_or("");
        let decl = matches!(first, "async" | "fn" | "class" | "import" | "from");
        if old.lambdas && matches!(first, "async" | "fn" | "class") {
            return Err("Объявляйте функции и классы до лямбд или начните с :reset".into());
        }
        let target = if decl { &mut declarations } else { &mut body };
        target.push_str(line);
        target.push('\n');
        if body.len() + declarations.len() > 1024 * 1024 {
            return Err("История превысила 1 МиБ. Используйте :reset".into());
        }
        let mut sources = Sources::default();
        let p = sources.input(self.root, format!("{declarations}fn main() {{\n{body}\n}}"))?;
        let render = |e| sources.render(&e, &p);
        let mut h = crate::semantic::resolve(&p, None).map_err(render)?;
        let typed = crate::semantic::check(&h).map_err(render)?;
        let f = &mut h.functions[h.entry];
        let count = f.slots;
        let statements = f.body.len();
        if statements < old.statements || has_return(&f.body) {
            return Err("В REPL используйте выражение без return".into());
        }
        // Проверяем историю целиком, но генерируем инструкции только для новой команды.
        f.body.drain(..old.statements);
        if let Some(last) = f.body.last_mut() {
            if let Statement::Eval(id) = last.kind {
                last.kind = Statement::Return(Some(id))
            }
        }
        let span = f.span;
        let mut m = crate::semantic::lower(&h, &typed).map_err(render)?;
        m[0].captures = (0..self.locals.values.len()).collect();
        let code = bytecode::assemble(m, span).map_err(render)?;
        let mut locals = self.locals.clone();
        let mut context = self.context.clone();
        let output = self
            .heap
            .transaction(|heap| vm::resume(&mut context, heap, &code, span, &mut locals, count))
            .map_err(render)?;
        self.locals = locals;
        self.context = context;
        self.history = History {
            body,
            declarations,
            statements,
            lambdas: h.functions.len() > p.functions.len(),
        };
        Ok(output)
    }
}
fn has_return(body: &[crate::hir::Stmt]) -> bool {
    use Statement::*;
    body.iter().any(|s| match &s.kind {
        Return(_) => true,
        While(_, body) | For(_, _, body) => has_return(body),
        If(_, a, b) => has_return(a) || has_return(b),
        Try(body, handlers, end) => {
            has_return(body) || handlers.iter().any(|h| has_return(&h.body)) || has_return(end)
        }
        Switch(_, cases) => cases.iter().any(|(_, body)| has_return(body)),
        _ => false,
    })
}
fn incomplete(input: &str) -> bool {
    let Ok(tokens) = frontend::lex(SourceId(0), input) else {
        return false;
    };
    let header = tokens
        .first()
        .is_some_and(|t| matches!(t.text, "fn" | "async" | "if" | "for" | "while" | "try"));
    let mut stack = vec![];
    for t in tokens.into_iter().filter(|t| t.kind == TokenKind::Symbol) {
        match t.text {
            "{" => stack.push("}"),
            "[" => stack.push("]"),
            "(" => stack.push(")"),
            "}" | "]" | ")" if stack.pop() != Some(t.text) => return false,
            _ => (),
        }
    }
    if !stack.is_empty() {
        return true;
    }
    // Для блоков без скобок решение о продолжении принимает тот же парсер.
    header
        && frontend::parse_into(input, SourceId(0), Default::default()).is_err_and(|errors| {
            errors
                .iter()
                .any(|e| e.code == "E025" && e.span.start == input.len())
        })
}
pub fn run() -> Result<(), String> {
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut session = Session::new(&root);
    let interactive = io::stdin().is_terminal();
    let mut out = io::stdout().lock();
    let mut input = String::new();
    let mut failed = false;
    loop {
        if interactive {
            write!(out, "{}", if input.is_empty() { ">>> " } else { "... " })
                .and_then(|_| out.flush())
                .map_err(|e| e.to_string())?;
        }
        let mut line = String::new();
        if io::stdin()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            if !input.is_empty() {
                return Err("Незавершённая команда REPL".into());
            }
            break;
        };
        let line = line.trim_end_matches(['\r', '\n']);
        match line.trim() {
            ":quit" | ":exit" => break,
            ":cancel" => {
                input.clear();
                continue;
            }
            ":reset" => {
                input.clear();
                session = Session::new(&root);
                continue;
            }
            "" if input.is_empty() => continue,
            _ => (),
        }
        input.push_str(line);
        input.push('\n');
        if incomplete(&input) {
            continue;
        }
        match session.eval(&input) {
            Ok(bytes) => out
                .write_all(&bytes)
                .and_then(|_| out.flush())
                .map_err(|e| e.to_string())?,
            Err(e) => {
                failed = true;
                eprintln!("{e}")
            }
        }
        input.clear();
    }
    if failed && !interactive {
        return Err("REPL завершён с ошибками".into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repl_rollback() {
        let mut s = Session::new(Path::new("."));
        s.eval("a = [1]").unwrap();
        assert!(s.eval("a[0] = 2\nassert false").is_err());
        assert_eq!(s.eval("a[0]").unwrap(), b"1\n");
    }
    #[test]
    fn repl_multiline() {
        assert!(incomplete("fn square(x) {"));
        assert!(!incomplete("print(\"{\")"));
        assert!(!incomplete("x = [)"));
    }
}
