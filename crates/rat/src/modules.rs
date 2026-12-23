use crate::{
    ast::{ExprKind, Program},
    diagnostic::Diagnostic,
    frontend,
    source::SourceId,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Sources {
    project: Option<PathBuf>,
    files: Vec<(PathBuf, String)>,
    cache: HashMap<PathBuf, usize>,
    active: Vec<PathBuf>,
}
impl Sources {
    pub fn root(&self) -> &Path {
        self.project
            .as_deref()
            .unwrap_or_else(|| self.files[0].0.parent().unwrap())
    }
    pub fn load(&mut self, path: &Path, project: Option<&Path>) -> Result<Program, String> {
        self.project = project.map(Path::to_owned);
        let mut program = Program::default();
        let path = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let root = path.parent().ok_or("нет каталога модуля")?.to_owned();
        self.visit(project.unwrap_or(&root), path, &mut program)?;
        self.array_methods(&mut program)?;
        Ok(program)
    }
    #[cfg(feature = "aot")]
    pub fn compiler(&mut self, root: &Path) -> Result<Program, String> {
        let mut p = Program::default();
        let entry="from rows import rows\nfrom build import transform\nfn main(){input=rows()\nreturn transform(input)}";
        self.parse_file(root, root.join("<compiler>"), entry.into(), &mut p)?;
        Ok(p)
    }
    pub fn input(&mut self, root: &Path, text: String) -> Result<Program, String> {
        let mut p = Program::default();
        self.parse_file(root, root.join("<repl>"), text, &mut p)?;
        self.array_methods(&mut p)?;
        Ok(p)
    }
    fn visit(&mut self, root: &Path, path: PathBuf, p: &mut Program) -> Result<usize, String> {
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.visit_source(root, path, text, p)
    }
    fn visit_source(
        &mut self,
        root: &Path,
        path: PathBuf,
        text: String,
        p: &mut Program,
    ) -> Result<usize, String> {
        if let Some(pos) = self.active.iter().position(|v| v == &path) {
            let cycle = self.active[pos..]
                .iter()
                .chain([&path])
                .map(|v| v.strip_prefix(root).unwrap_or(v).display().to_string())
                .collect::<Vec<_>>()
                .join(" -> ");
            return Err(format!("E107 цикл импорта: {cycle}"));
        }
        if let Some(id) = self.cache.get(&path) {
            return Ok(*id);
        }
        if self.active.len() >= 64 {
            return Err("E107 превышена глубина импорта".into());
        }
        self.parse_file(root, path, text, p)
    }
    fn parse_file(
        &mut self,
        root: &Path,
        path: PathBuf,
        text: String,
        p: &mut Program,
    ) -> Result<usize, String> {
        let id = self.files.len();
        self.files.push((path.clone(), text));
        self.active.push(path.clone());
        let start = p.imports.len();
        *p = frontend::parse_into(&self.files[id].1, SourceId(id), std::mem::take(p)).map_err(
            |errors| {
                errors
                    .into_iter()
                    .map(|e| self.render(&e, p))
                    .collect::<Vec<_>>()
                    .join("\n")
            },
        )?;
        let mut aliases = HashSet::new();
        for index in start..p.imports.len() {
            let import = &p.imports[index];
            let span = import.span;
            if import.path == "python.math" {
                crate::stdlib::python::configured(span).map_err(|e| self.render(&e, p))?;
            }
            if let Some(exports) = crate::stdlib::exports(&import.path) {
                if !import.alias.is_empty() && !aliases.insert(import.alias.clone()) {
                    return Err(self.render(&Diagnostic::new(span, "E102", "повторный алиас"), p));
                }
                let mut found = 0;
                for &(name, op) in exports {
                    let key = if import.names.is_empty() {
                        format!("{}.{name}", import.alias)
                    } else if import.names.iter().any(|n| n == name) {
                        found += 1;
                        name.to_owned()
                    } else {
                        continue;
                    };
                    if p.links.contains_key(&(id, key.clone()))
                        || p.natives.insert((id, key), op).is_some()
                    {
                        return Err(self.render(
                            &Diagnostic::new(span, "E102", "повторное импортируемое имя"),
                            p,
                        ));
                    }
                }
                if found != import.names.len() {
                    return Err(self.render(
                        &Diagnostic::new(span, "E100", "в модуле нет указанного имени"),
                        p,
                    ));
                }
                continue;
            }
            if self.files[0].0.ends_with("<repl>") {
                return Err("REPL поддерживает только встроенные импорты".into());
            }
            let relative = PathBuf::from(import.path.replace('.', "/")).with_extension("rat");
            let local = path.parent().unwrap_or(root).join(&relative);
            let target = if local.exists() {
                local
            } else {
                root.join(relative)
            };
            let from_package = path.starts_with(root.join(".ratato/packages"));
            let package = if self.project.is_some() && (from_package || !target.exists()) {
                crate::packages::module(root, &import.path).map_err(|e| format!("E600 {e}"))?
            } else {
                None
            };
            let source = if let Some((path, text)) = package {
                self.visit_source(root, path, text, p)?
            } else {
                if from_package {
                    return Err(format!("E108 зависимость {} не установлена", import.path));
                }
                let target = target.canonicalize().map_err(|_| {
                    self.render(
                        &Diagnostic::new(span, "E108", "локальный модуль не найден"),
                        p,
                    )
                })?;
                if !target.starts_with(root) {
                    return Err(self.render(
                        &Diagnostic::new(span, "E108", "модуль за пределами проекта"),
                        p,
                    ));
                }
                self.visit(root, target, p)?
            };
            let import = &p.imports[index];
            let mut found = 0;
            if !import.alias.is_empty() && !aliases.insert(import.alias.clone()) {
                return Err(self.render(&Diagnostic::new(span, "E102", "повторный алиас"), p));
            }
            for (f, func) in p.functions.iter().enumerate() {
                if func.span.source.0 != source || func.name.contains('.') {
                    continue;
                }
                let key = if import.names.is_empty() {
                    format!("{}.{}", import.alias, func.name)
                } else if import.names.contains(&func.name) {
                    found += 1;
                    func.name.clone()
                } else {
                    continue;
                };
                if p.natives.contains_key(&(id, key.clone()))
                    || p.links.insert((id, key), f).is_some()
                {
                    return Err(self.render(
                        &Diagnostic::new(span, "E102", "повторное импортируемое имя"),
                        p,
                    ));
                }
            }
            if found != import.names.len() {
                return Err(self.render(
                    &Diagnostic::new(span, "E100", "в модуле нет указанного имени"),
                    p,
                ));
            }
        }
        // Разрешаем только полные пути, экспортированные явным import.
        for i in 0..p.exprs.len() {
            if p.exprs[i].span.source.0 != id || !matches!(p.exprs[i].kind, ExprKind::Field(..)) {
                continue;
            }
            let mut parts = vec![];
            let mut pos = i;
            while let ExprKind::Field(base, n) = &p.exprs[pos].kind {
                parts.push(n.as_str());
                pos = *base;
                if parts.len() > 64 {
                    break;
                }
            }
            if let ExprKind::Name(n) = &p.exprs[pos].kind {
                parts.push(n);
                parts.reverse();
                let full = parts.join(".");
                if p.links.contains_key(&(id, full.clone()))
                    || p.natives.contains_key(&(id, full.clone()))
                {
                    p.exprs[i].kind = ExprKind::Name(full)
                }
            }
        }
        self.active.pop();
        self.cache.insert(path, id);
        Ok(id)
    }
    // Встраиваем исходник библиотеки только в программы с операциями над массивами.
    fn array_methods(&mut self, p: &mut Program) -> Result<(), String> {
        use ExprKind::*;
        let mut calls = vec![];
        for (id, expr) in p.exprs.iter().enumerate() {
            let Call(callee, args) = &expr.kind else {
                continue;
            };
            if let Name(name) = &p.exprs[*callee].kind {
                if matches!(name.as_str(), "#zeros" | "#matrix") {
                    calls.push((
                        id,
                        *callee,
                        args.clone(),
                        if name == "#zeros" { "zeros" } else { "matrix" },
                    ));
                }
                continue;
            }
            let Field(base, method) = &p.exprs[*callee].kind else {
                continue;
            };
            if let Name(alias) = &p.exprs[*base].kind {
                let key = (expr.span.source.0, format!("{alias}.{method}"));
                if p.natives.contains_key(&key) || p.links.contains_key(&key) {
                    continue;
                }
            }
            if method == "#range" {
                let paired = || {
                    let Call(first, bounds) = &p.exprs[*base].kind else {
                        return None;
                    };
                    let Field(array, m) = &p.exprs[*first].kind else {
                        return None;
                    };
                    let ([lo, hi], [lo2, hi2]) = (bounds.as_slice(), args.as_slice()) else {
                        return None;
                    };
                    (m == "random").then(|| vec![*array, *lo, *hi, *lo2, *hi2])
                };
                if let Some(values) = paired() {
                    calls.push((id, *callee, values, "fillPairs"));
                    continue;
                }
                return Err(self.render(
                    &Diagnostic::new(
                        expr.span,
                        "E204",
                        "укажите два диапазона как .random(1, 500).(-100, 100)",
                    ),
                    p,
                ));
            }
            if !matches!(method.as_str(), "sort" | "random")
                || p.classes
                    .iter()
                    .any(|c| c.methods.iter().any(|(n, _)| n == method))
            {
                continue;
            }
            if method == "random" {
                if args.len() != 2 {
                    return Err(self.render(
                        &Diagnostic::new(
                            expr.span,
                            "E204",
                            "нужны две границы, например .random(1, 500)",
                        ),
                        p,
                    ));
                }
                calls.push((id, *callee, vec![*base, args[0], args[1]], "fill"));
                continue;
            }
            let choice = match args.as_slice() {
                [] => "Быстрая",
                [arg] => match &p.exprs[*arg].kind {
                    Text(name) => name.as_str(),
                    _ => "",
                },
                _ => "",
            };
            let name = match choice {
                "Пузырьком" => "bubble",
                "Вставками" => "insertion",
                "Выбором" => "selection",
                "Быстрая" => "quick",
                "Расчёской" => "comb",
                _ => {
                    let message = "sort() или sort с названием в кавычках — Пузырьком, Вставками, Выбором, Быстрая, Расчёской";
                    return Err(self.render(&Diagnostic::new(expr.span, "E204", message), p));
                }
            };
            calls.push((id, *callee, vec![*base], name));
        }
        if calls.is_empty() {
            return Ok(());
        }
        let source = self.files.len();
        let text = concat!(
            include_str!("../../../runtime/arrays.rat"),
            "\n",
            include_str!("../../../runtime/sort.rat")
        );
        self.files.push(("<sort>".into(), text.into()));
        *p = frontend::parse_into(text, SourceId(source), std::mem::take(p))
            .map_err(|errors| self.render(&errors[0], p))?;
        p.natives
            .insert((source, "randint".into()), crate::stdlib::Native::RandInt);
        let lookup = |name: &str| {
            p.functions
                .iter()
                .position(|f| f.span.source.0 == source && f.name == name)
                .ok_or("не найдена функция массива")
        };
        for name in ["key", "fill"] {
            p.matrix_methods
                .insert(lookup(name)?, lookup(&format!("{name}Matrix"))?);
        }
        for (id, callee, args, name) in calls {
            let base = args[0];
            // В пустом литерале нет элементов, для которых нужно выбирать сравнение.
            if args.len() == 1
                && !matches!(name, "zeros" | "matrix")
                && matches!(&p.exprs[base].kind,List(items) if items.is_empty())
            {
                p.exprs[id].kind = Group(base);
                continue;
            }
            let f = lookup(name)?;
            let key = format!("#sort.{name}");
            p.links.insert((p.exprs[id].span.source.0, key.clone()), f);
            p.exprs[callee].kind = Name(key);
            p.exprs[id].kind = Call(callee, args);
        }
        Ok(())
    }
    pub fn render(&self, e: &Diagnostic, p: &Program) -> String {
        let (file, text) = &self.files[e.span.source.0];
        let mut s = e.render(&file.display().to_string(), text);
        for trace in &e.trace {
            match trace {
                crate::diagnostic::Trace::Call(f, span) => {
                    let (file, text) = &self.files[span.source.0];
                    let (line, col) = span.position(text);
                    let name = p.functions.get(*f).map_or("<lambda>", |v| v.name.as_str());
                    s.push_str(&format!("\n  в {name} ({}:{line}:{col})", file.display()))
                }
                crate::diagnostic::Trace::Task(created, awaited) => {
                    for (label, span) in [("задача создана", created), ("ожидание", awaited)]
                    {
                        let (file, text) = &self.files[span.source.0];
                        let (line, col) = span.position(text);
                        s.push_str(&format!("\n  {label}: {}:{line}:{col}", file.display()))
                    }
                }
            }
        }
        if let Some(cause) = &e.cause {
            s.push_str(&format!("\nПричина: {}", self.render(cause, p)))
        }
        s
    }
}
