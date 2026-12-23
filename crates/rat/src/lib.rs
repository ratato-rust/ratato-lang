mod frontend;
mod semantic;
mod site;
extern crate self as rat;
#[cfg(feature = "aot")]
mod aot;
mod ast;
mod bytecode;
mod classes;
mod collections;
mod csharp;
mod diagnostic;
mod docs;
pub mod gc;
mod hir;
mod lexer;
mod mir;
mod modules;
mod packages;
mod parser;
mod project;
mod repl;
mod resolver;
pub mod runtime;
mod source;
mod stdlib;
#[cfg(test)]
mod tests;
mod token;
mod types;
mod vm;
#[cfg(test)]
use diagnostic::Diagnostic;
#[cfg(test)]
use parser::parse;
use std::{env, io::Write};
pub fn cli() -> Result<(), String> {
    let mut args: Vec<_> = env::args().skip(1).collect();
    vm::jobs::configure(&mut args)?;
    const HELP: &str = include_str!("help.txt");
    let action = args.first().map(String::as_str).unwrap_or("--help");
    let path = std::path::Path::new(args.get(1).map(String::as_str).unwrap_or("."));
    match (action, args.len()) {
        ("docs", _) => return docs::command(&args[1..], HELP),
        ("--version", 1) => {
            println!("rat {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        ("--help" | "-h" | "help", 0 | 1) => {
            if cfg!(feature = "aot") {
                print!("{HELP}");
            } else {
                for line in HELP.lines().filter(|l| !l.starts_with("  build ")) {
                    println!("{line}")
                }
            }
            return Ok(());
        }
        ("install" | "uninstall", _) => {
            return packages::command(&args).map_err(|e| format!("E600 {e}"))
        }
        ("compile", _) => return csharp::command(&args[1..], HELP),
        ("new", 2) | ("init", 1 | 2) => return project::create(path, action == "new"),
        #[cfg(feature = "aot")]
        ("build", _) => return aot::build(&args[1..]),
        ("repl", 1) => return repl::run(),
        ("run" | "check" | "ast" | "mir" | "test", 1 | 2) => (),
        _ => return Err(HELP.trim_end().into()),
    }
    let mut files = vec![path.to_owned()];
    let mut root = None;
    if path.is_dir() {
        let project = project::Project::open(path)?;
        files[0] = project.entry.clone();
        if matches!(action, "test" | "check") {
            files.extend(project.tests()?)
        }
        root = Some(project.root);
    }
    let mut passed = 0;
    let mut errors = vec![];
    for path in files {
        if let Err(e) = file(action, &path, root.as_deref(), &mut passed) {
            errors.push(e)
        }
    }
    if action == "test" && errors.is_empty() {
        println!("Пройдено: {passed}")
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}
fn file(
    action: &str,
    path: &std::path::Path,
    root: Option<&std::path::Path>,
    total: &mut usize,
) -> Result<(), String> {
    let mut sources = modules::Sources::default();
    let mut program = sources.load(path, root)?;
    if action == "ast" {
        writeln!(std::io::stdout().lock(), "{program:#?}").map_err(|e| e.to_string())?;
        return Ok(());
    }
    let tests = std::mem::take(&mut program.tests);
    if action == "test" {
        let mut failures = vec![];
        let mut passed = 0;
        for mut test in tests.into_iter().filter(|t| t.span.source.0 == 0) {
            let name = test.name.clone();
            test.name = format!("test {name}");
            let entry = program.functions.len();
            program.functions.push(test);
            match compile(&program, &sources, Some(entry), "run") {
                Ok(()) => {
                    println!("PASS {name}");
                    passed += 1
                }
                Err(e) => failures.push(format!("FAIL {name}\n{e}")),
            }
            program.functions.pop();
        }
        if !failures.is_empty() {
            return Err(failures.join("\n"));
        }
        if passed == 0 {
            compile(&program, &sources, None, "check")?
        }
        *total += passed;
        return Ok(());
    }
    if action == "check" {
        for mut t in tests.into_iter().filter(|t| t.span.source.0 == 0) {
            t.name = format!("test {}", t.name);
            program.functions.push(t)
        }
        if !program
            .functions
            .iter()
            .any(|f| f.name == "main" && f.span.source.0 == 0)
        {
            if let Some(entry) = program
                .functions
                .iter()
                .position(|f| f.name.starts_with("test "))
            {
                return compile(&program, &sources, Some(entry), "check");
            }
        }
    }
    compile(&program, &sources, None, action)
}
fn compile(
    program: &ast::Program,
    sources: &modules::Sources,
    entry: Option<usize>,
    action: &str,
) -> Result<(), String> {
    let render = |e| sources.render(&e, program);
    let hir = semantic::resolve(program, entry).map_err(render)?;
    let typed = crate::semantic::check(&hir).map_err(render)?;
    if action == "check" {
        return Ok(());
    }
    let span = hir.functions[hir.entry].span;
    let m = crate::semantic::lower(&hir, &typed).map_err(render)?;
    if action == "mir" {
        writeln!(std::io::stdout().lock(), "{m:#?}").map_err(|e| e.to_string())?;
        return Ok(());
    }
    let code = bytecode::assemble(m, span).map_err(render)?;
    vm::run_in(
        sources.root(),
        &mut rat::gc::Heap::default(),
        &code,
        span,
        &mut std::io::stdout().lock(),
    )
    .map_err(render)?;
    Ok(())
}
