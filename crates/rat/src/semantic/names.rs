use super::*;
use crate::{runtime::Builtin as B, stdlib::Native};
use ast::{ExprKind as A, StmtKind as S};
use hir::{Kind as K, Statement as T, SymbolId as Slot};
static PASS: Pass = Pass(
    include_str!("../../../../compiler/names.rat"),
    OnceLock::new(),
);
#[derive(Default)]
struct Input<'a> {
    rows: Vec<Row>,
    spans: Vec<Span>,
    operators: Vec<&'a str>,
}
impl<'a> Input<'a> {
    fn pos(&mut self, s: Span, op: &'a str) -> usize {
        self.spans.push(s);
        self.operators.push(op);
        self.spans.len() - 1
    }
    fn block(&mut self, body: &'a [ast::Stmt]) -> usize {
        let mut kids = vec![];
        for s in body {
            let pos = self.pos(
                s.span,
                if let S::Assign(_, op, _) = &s.kind {
                    op.trim_end_matches('=')
                } else {
                    ""
                },
            );
            let node = |tag| Row::new(tag, pos);
            let row = match &s.kind {
                S::Assert(x) => node("Assert").pair(*x, NONE),
                S::Throws(n, b) => node("Throws").text(n).pair(self.block(b), NONE),
                S::Try(b, hs, c) => {
                    let mut ids = vec![];
                    for h in hs {
                        let row = node("Handler")
                            .text(&h.name)
                            .pair(NONE, self.block(&h.body))
                            .words(h.alias.iter().cloned().collect());
                        ids.push(push(&mut self.rows, row))
                    }
                    node("Try").pair(self.block(b), self.block(c)).kids(ids)
                }
                S::Break => node("Break"),
                S::Continue => node("Continue"),
                S::While(x, b) => node("While").pair(*x, self.block(b)),
                S::For(n, x, b) => node("For").text(n).pair(*x, self.block(b)),
                S::Switch(x, arms) => {
                    let mut ids = vec![];
                    for (label, b) in arms {
                        let row = node("Arm").pair(label.unwrap_or(NONE), self.block(b));
                        ids.push(push(&mut self.rows, row))
                    }
                    node("Switch").pair(*x, NONE).kids(ids)
                }
                S::If(x, y, n) => node("If")
                    .pair(*x, NONE)
                    .kids(vec![self.block(y), self.block(n)]),
                S::Print(t) => node("Print").text(t),
                S::Assign(x, _, y) => node("Assign").text(self.operators[pos]).pair(*x, *y),
                S::Expr(x) => node("Eval").pair(*x, NONE),
                S::Return(x) => node("Return").pair(x.unwrap_or(NONE), NONE),
            };
            kids.push(push(&mut self.rows, row))
        }
        push(&mut self.rows, Row::new("Block", 0).kids(kids))
    }
    fn encode(&mut self, p: &'a ast::Program, selected: Option<usize>) {
        self.pos(START, "");
        self.rows.resize_with(p.exprs.len(), || Row::new("", 0));
        for (id, e) in p.exprs.iter().enumerate() {
            let pos = self.pos(
                e.span,
                match &e.kind {
                    A::Binary(_, op, _) | A::Unary(op, _) | A::Name(op) => op,
                    _ => "",
                },
            );
            let node = |tag| Row::new(tag, pos);
            self.rows[id] = match &e.kind {
                A::Name(n) => node("Name").text(n),
                A::Lambda(ns, b) => node("Lambda").words(ns.clone()).pair(self.block(b), NONE),
                A::New(c, parent, fields) => node("New")
                    .pair(*c, parent.unwrap_or(NONE))
                    .kids(fields.iter().map(|x| x.1).collect())
                    .words(fields.iter().map(|x| x.0.clone()).collect()),
                A::Group(x) => node("Group").pair(*x, NONE),
                A::Unary(op, x) => node("Unary").text(op).pair(*x, NONE),
                A::Binary(x, op, y) => node("Binary").text(op).pair(*x, *y),
                A::Call(x, args) => node("Call").pair(*x, NONE).kids(args.clone()),
                A::Field(x, n) => node("Field").text(n).pair(*x, NONE),
                A::Index(x, y) => node("Builtin").text("Get").kids(vec![*x, *y]),
                A::Template(xs) => node("Builtin").text("Format").kids(xs.clone()),
                A::List(xs) => node("Builtin").text("List").kids(xs.clone()),
                A::Dict(xs) => node("Builtin").text("Dict").kids(xs.clone()),
                _ => node("Literal").pair(id, NONE),
            }
        }
        let mut globals = vec![];
        for ((module, name), id) in &p.links {
            globals.push(push(
                &mut self.rows,
                Row::new("Function", 0).text(name).pair(*id, *module),
            ))
        }
        for (i, ((module, name), op)) in p.natives.iter().enumerate() {
            globals.push(push(
                &mut self.rows,
                Row::new("Native", 0)
                    .text(name)
                    .pair(i, *module)
                    .kids(vec![(0..=2).find(|n| op.accepts(*n)).unwrap_or(NONE)]),
            ))
        }
        let mut classes = vec![];
        for c in &p.classes {
            let ctor = &p.functions[c.ctor];
            let pos = self.pos(ctor.span, "");
            let mut methods = vec![];
            for (name, id) in &c.methods {
                let f = &p.functions[*id];
                let m = Row::new("Method", self.pos(f.span, ""))
                    .text(name)
                    .pair(*id, f.params.len());
                methods.push(push(&mut self.rows, m));
            }
            let mut words = vec![c.parent.clone().unwrap_or_default()];
            if let Some(ast::Stmt {
                kind: S::Return(Some(id)),
                ..
            }) = ctor.body.first()
            {
                if let A::New(_, _, fields) = &p.exprs[*id].kind {
                    words.extend(fields.iter().map(|(name, _)| name.clone()));
                }
            }
            classes.push(push(
                &mut self.rows,
                Row::new("Class", pos)
                    .text(&c.name)
                    .pair(c.ctor, ctor.span.source.0)
                    .kids(methods)
                    .words(words),
            ));
        }
        let layouts = push(&mut self.rows, Row::new("Classes", 0).kids(classes));
        for f in &p.functions {
            let module = f.span.source.0;
            let src = Row::new("Function", self.pos(f.span, ""))
                .text(&f.name)
                .pair(self.block(&f.body), module)
                .words(f.params.clone());
            globals.push(push(&mut self.rows, src))
        }
        self.rows.push(
            Row::new("Module", 0)
                .pair(selected.unwrap_or(NONE), layouts)
                .kids(globals),
        )
    }
    fn expr(&self, p: &ast::Program, n: &Row, natives: &[Native]) -> Result<hir::Expr<'a>> {
        let span = self.spans[n.pos];
        let (a, b) = (n.a, n.b);
        let args = || n.kids.clone();
        let op = || self.operators[n.pos];
        let bad = || Diagnostic::new(span, "E207", "некорректный числовой литерал");
        let kind = match n.tag.as_str() {
            "Literal" => K::Literal(match &p.exprs[a].kind {
                A::Int(x) => V::Number(Number::Int(x.parse().map_err(|_| bad())?)),
                A::Float(x) => V::Number(Number::Float(x.parse().map_err(|_| bad())?)),
                A::Text(t) => V::Str(t.clone()),
                A::Bool(x) => V::Bool(*x),
                A::NoneLiteral => V::None,
                _ => return Err(invalid()),
            }),
            "Zero" | "One" => K::Literal(V::Number(Number::Int(i32::from(n.tag == "One").into()))),
            "False" | "True" => K::Literal(V::Bool(n.tag == "True")),
            "Text" => K::Literal(V::Str(n.text.clone())),
            "Load" => K::Load(Slot(a)),
            "Closure" => K::Closure(a, n.kids.iter().copied().map(Slot).collect()),
            "Unary" => K::Unary(
                match n.text.as_str() {
                    "sleep" => "sleep",
                    "cancel" => "cancel",
                    _ => op(),
                },
                a,
            ),
            "Binary" => K::Binary(a, op(), b),
            "Field" => K::Field(a, n.text.clone()),
            "Write" => K::Write(a, n.text.clone(), b),
            "Method" => K::Method(a, n.text.clone(), args()),
            "New" => K::New(a, opt(b), n.words.iter().cloned().zip(args()).collect()),
            "Builtin" => K::Builtin(
                match n.text.as_str() {
                    "List" => B::List,
                    "Dict" => B::Dict,
                    "Format" => B::Format,
                    "Get" => B::Get,
                    "Set" => B::Set,
                    "Snapshot" => B::Snapshot,
                    "Length" => B::Length,
                    _ => return Err(invalid()),
                },
                args(),
            ),
            "Native" => K::Native(if a == NONE { Native::Input } else { natives[a] }, args()),
            "Call" => K::Call(a, args()),
            "Invoke" => K::Invoke(a, args()),
            "Print" => K::Print(a),
            "PrintInline" => K::PrintInline(a),
            _ => return Err(invalid()),
        };
        Ok(hir::Expr { kind, span })
    }
    fn body(&self, rows: &[Row], id: usize) -> Result<Vec<hir::Stmt>> {
        let body = |i| self.body(rows, i);
        rows[id]
            .kids
            .iter()
            .map(|&i| {
                let n = &rows[i];
                let (a, b) = (n.a, n.b);
                let kind = match n.tag.as_str() {
                    "Assert" => T::Assert(a),
                    "Break" => T::Break,
                    "Continue" => T::Continue,
                    "Eval" => T::Eval(a),
                    "Return" => T::Return(opt(a)),
                    "Bind" => T::Bind(Slot(a), b),
                    "Store" => T::Store(Slot(a), b),
                    "While" => T::While(a, body(b)?),
                    "If" => T::If(a, body(n.kids[0])?, body(n.kids[1])?),
                    "For" => T::For(
                        Slot(a),
                        n.kids.as_slice().try_into().map_err(|_| invalid())?,
                        body(b)?,
                    ),
                    "Switch" => T::Switch(
                        a,
                        n.kids
                            .iter()
                            .map(|&i| Ok((opt(rows[i].a), body(rows[i].b)?)))
                            .collect::<Result<_>>()?,
                    ),
                    "Try" => T::Try(
                        body(a)?,
                        n.kids
                            .iter()
                            .map(|&i| {
                                let h = &rows[i];
                                Ok(hir::Handler {
                                    name: h.text.clone(),
                                    slot: opt(h.a).map(Slot),
                                    body: body(h.b)?,
                                })
                            })
                            .collect::<Result<_>>()?,
                        body(b)?,
                    ),
                    _ => return Err(invalid()),
                };
                Ok(hir::Stmt {
                    kind,
                    span: self.spans[n.pos],
                })
            })
            .collect()
    }
}
pub fn resolve(p: &ast::Program, selected: Option<usize>) -> Result<hir::Hir<'_>> {
    let mut input = Input::default();
    input.encode(p, selected);
    let mut out = PASS.run(std::mem::take(&mut input.rows))?;
    let meta = out.pop().ok_or_else(invalid)?;
    if meta.tag != "Done" {
        let (code, message) = match meta.tag.as_str() {
            "cycle" => ("E105", "цикл наследования"),
            "parent" => ("E100", "неизвестный родительский класс"),
            "field" => ("E102", "повторное поле"),
            "override" => ("E208", "переопределение меняет число параметров"),
            "duplicate" => ("E102", "повторное имя функции"),
            "param" => ("E102", "повторный параметр"),
            "lambda" => ("E102", "повторный параметр лямбды"),
            "main" => ("E103", "нужна функция main"),
            "mainParams" => ("E103", "main не принимает параметры"),
            "early" => ("E101", "чтение до присваивания"),
            "unknown" => ("E100", "неизвестное имя"),
            "loop" => (
                "E104",
                "break требует цикл или switch, continue требует цикл",
            ),
            "cleanup" => ("E109", "выход из finally или assert throws запрещён"),
            "shadow" => ("E201", "переменная не является функцией"),
            "range" => ("E204", "range принимает от одного до трёх аргументов"),
            "arity" => ("E204", "неверное число аргументов"),
            "one" => ("E204", "нужен один аргумент"),
            "read" => (
                "E204",
                "read принимает одну подсказку или вызывается без аргументов",
            ),
            "parallelMap" => ("E204", "пример: числа.parallel().map(x => x * 2)"),
            "unsupported" => ("E205", "для этой конструкции пока доступен только ast"),
            "deep" => ("E016", "слишком глубокое выражение"),
            _ => return Err(invalid()),
        };
        return Err(Diagnostic::new(input.spans[meta.pos], code, message));
    }
    let (out, layouts) = out.split_at(
        out.len()
            .checked_sub(3 * p.classes.len())
            .ok_or_else(invalid)?,
    );
    let classes = layouts
        .chunks_exact(3)
        .map(|c| crate::classes::Layout {
            fields: c[0].words.iter().cloned().collect(),
            methods: c[1]
                .words
                .iter()
                .cloned()
                .zip(c[1].kids.iter().copied())
                .collect(),
            overrides: c[2]
                .kids
                .chunks_exact(2)
                .map(|pair| (pair[0], pair[1]))
                .collect(),
        })
        .collect();
    let (funcs, rest) = out.split_at(meta.a);
    let (exprs, blocks) = rest.split_at(meta.b);
    let natives: Vec<_> = p.natives.values().copied().collect();
    let expressions = exprs
        .iter()
        .map(|n| input.expr(p, n, &natives))
        .collect::<Result<_>>()?;
    let functions = funcs
        .iter()
        .enumerate()
        .map(|(i, f)| {
            Ok(hir::Function {
                asynchronous: p.functions.get(i).is_some_and(|f| f.asynchronous),
                captures: f.kids.iter().copied().map(Slot).collect(),
                params: f.words.len(),
                slots: f.b,
                body: input.body(blocks, f.a)?,
                span: input.spans[f.pos],
            })
        })
        .collect::<Result<_>>()?;
    Ok(hir::Hir {
        matrix_methods: p.matrix_methods.clone(),
        functions,
        expressions,
        classes,
        entry: meta.pos,
    })
}
