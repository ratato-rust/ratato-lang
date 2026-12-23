use crate::{
    ast::{self, ExprKind as A, Id, StmtKind as S},
    diagnostic::Diagnostic,
    hir::*,
    source::Span,
};
use rat::runtime::Builtin as B;
use rat::runtime::{Number, Value};
use std::collections::{HashMap, HashSet};
type Result<T> = std::result::Result<T, Diagnostic>;
#[derive(Default)]
struct Scope<'a> {
    defined: HashMap<&'a str, SymbolId>,
    pending: HashSet<&'a str>,
}
struct Boundary {
    base: usize,
    saved: usize,
    captures: Vec<(SymbolId, SymbolId)>,
}
struct Resolver<'a> {
    classes: Vec<crate::classes::Layout>,
    owner: Option<usize>,
    boundaries: Vec<Boundary>,
    extra: Vec<Function>,
    p: &'a ast::Program,
    functions: HashMap<(usize, &'a str), usize>,
    cleanup: Option<(usize, usize)>,
    scopes: Vec<Scope<'a>>,
    loops: usize,
    switches: usize,
    slots: usize,
    expressions: Vec<Expr<'a>>,
}
pub fn resolve(p: &ast::Program) -> Result<Hir<'_>> {
    resolve_at(p, None)
}
pub fn resolve_at(p: &ast::Program, selected: Option<usize>) -> Result<Hir<'_>> {
    let mut r = Resolver {
        cleanup: None,
        classes: crate::classes::layouts(p)?,
        owner: None,
        boundaries: vec![],
        extra: vec![],
        p,
        functions: p
            .links
            .iter()
            .map(|((id, n), f)| ((*id, n.as_str()), *f))
            .collect(),
        scopes: vec![],
        loops: 0,
        switches: 0,
        slots: 0,
        expressions: vec![],
    };
    for (i, f) in p.functions.iter().enumerate() {
        if p.natives.contains_key(&(f.span.source.0, f.name.clone()))
            || f.name == "print"
            || r.functions.insert((f.span.source.0, &f.name), i).is_some()
        {
            return Err(Diagnostic::new(f.span, "E102", "повторное имя функции"));
        }
    }
    let entry = selected
        .or_else(|| r.functions.get(&(0, "main")).copied())
        .ok_or_else(|| {
            Diagnostic::new(
                crate::source::Span {
                    source: crate::source::SourceId(0),
                    start: 0,
                    end: 0,
                },
                "E103",
                "нужна функция main",
            )
        })?;
    let mut functions = vec![];
    for (i, f) in p.functions.iter().enumerate() {
        if entry == i && !f.params.is_empty() {
            return Err(Diagnostic::new(
                f.span,
                "E103",
                "main не принимает параметры",
            ));
        }
        r.owner = p
            .classes
            .iter()
            .position(|c| c.methods.iter().any(|(_, id)| *id == i));
        r.slots = f.params.len();
        let mut params = Scope::default();
        for (index, name) in f.params.iter().enumerate() {
            if params.defined.insert(name, SymbolId(index)).is_some() {
                return Err(Diagnostic::new(f.span, "E102", "повторный параметр"));
            }
        }
        r.scopes.push(params);
        let body = r.block(&f.body)?;
        r.scopes.pop();
        functions.push(Function {
            asynchronous: f.asynchronous,
            captures: vec![],
            params: f.params.len(),
            slots: r.slots,
            body,
            span: f.span,
        })
    }
    functions.extend(r.extra);
    Ok(Hir {
        matrix_methods: p.matrix_methods.clone(),
        classes: r.classes,
        functions,
        entry,
        expressions: r.expressions,
    })
}
impl<'a> Resolver<'a> {
    fn lookup(&mut self, name: &str) -> Option<SymbolId> {
        let (scope, mut slot) = self
            .scopes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, s)| s.defined.get(name).map(|id| (i, *id)))?;
        // Каждая промежуточная лямбда передаёт ту же ячейку следующей.
        for i in 0..self.boundaries.len() {
            if self.boundaries[i].base <= scope {
                continue;
            }
            if let Some((_, local)) = self.boundaries[i]
                .captures
                .iter()
                .find(|(outer, _)| *outer == slot)
            {
                slot = *local;
                continue;
            }
            let count = if i + 1 == self.boundaries.len() {
                &mut self.slots
            } else {
                &mut self.boundaries[i + 1].saved
            };
            let local = SymbolId(*count);
            *count += 1;
            self.boundaries[i].captures.push((slot, local));
            slot = local;
        }
        Some(slot)
    }
    fn field(&self, name: &str) -> bool {
        self.owner
            .is_some_and(|o| self.classes[o].fields.contains(name))
    }
    fn receiver(&mut self, span: Span) -> Result<Id> {
        let slot = self
            .lookup("self")
            .ok_or_else(|| self.missing("self", span))?;
        Ok(self.node(span, Kind::Load(slot)))
    }
    fn lambda(
        &mut self,
        names: &'a [String],
        body: &'a [ast::Stmt],
        span: Span,
    ) -> Result<Kind<'a>> {
        let mut scope = Scope::default();
        for (i, n) in names.iter().enumerate() {
            if scope.defined.insert(n, SymbolId(i)).is_some() {
                return Err(Diagnostic::new(span, "E102", "повторный параметр лямбды"));
            }
        }
        let cleanup = std::mem::take(&mut self.cleanup);
        let (loops, switches) = (self.loops, self.switches);
        self.loops = 0;
        self.switches = 0;
        self.boundaries.push(Boundary {
            base: self.scopes.len(),
            saved: self.slots,
            captures: vec![],
        });
        self.slots = names.len();
        self.scopes.push(scope);
        let body = self.block(body)?;
        self.scopes.pop();
        let boundary = self.boundaries.pop().ok_or_else(|| unsupported(span))?;
        let (outer, captures) = boundary.captures.into_iter().unzip();
        let f = self.p.functions.len() + self.extra.len();
        self.extra.push(Function {
            asynchronous: false,
            params: names.len(),
            slots: self.slots,
            captures,
            body,
            span,
        });
        self.slots = boundary.saved;
        self.loops = loops;
        self.cleanup = cleanup;
        self.switches = switches;
        Ok(Kind::Closure(f, outer))
    }
    fn missing(&self, name: &str, span: Span) -> Diagnostic {
        if self.scopes.iter().any(|s| s.pending.contains(name)) {
            Diagnostic::new(span, "E101", "чтение до присваивания")
        } else {
            Diagnostic::new(span, "E100", "неизвестное имя")
        }
    }
    fn restricted(&mut self, body: &'a [ast::Stmt]) -> Result<Vec<Stmt>> {
        let old = self.cleanup.replace((self.loops, self.switches));
        let result = self.block(body);
        self.cleanup = old;
        result
    }
    fn block(&mut self, body: &'a [ast::Stmt]) -> Result<Vec<Stmt>> {
        let mut scope = Scope::default();
        for s in body {
            if let S::Assign(id, _, _) = s.kind {
                if let A::Name(n) = &self.p.exprs[id].kind {
                    scope.pending.insert(n);
                }
            }
        }
        let level = self.scopes.len();
        self.scopes.push(scope);
        let mut out = vec![];
        for s in body {
            let span = s.span;
            let kind = match &s.kind {
                S::Return(_) | S::Break | S::Continue
                    if self.cleanup.is_some_and(|(loops, switches)| match s.kind {
                        S::Break => self.loops + self.switches == loops + switches,
                        S::Continue => self.loops == loops,
                        _ => true,
                    }) =>
                {
                    return Err(Diagnostic::new(
                        span,
                        "E109",
                        "выход из finally или assert throws запрещён",
                    ))
                }
                S::Assert(x) => Statement::Assert(self.expr(*x, 0)?),
                S::Throws(name, block) => {
                    let no = self.node(span, Kind::Literal(Value::Bool(false)));
                    let flag = self.save(no, span, &mut out);
                    let yes = self.node(span, Kind::Literal(Value::Bool(true)));
                    let handler = Handler {
                        name: name.clone(),
                        slot: None,
                        body: vec![Stmt {
                            span,
                            kind: Statement::Store(flag, yes),
                        }],
                    };
                    let protected = self.restricted(block)?;
                    out.push(Stmt {
                        span,
                        kind: Statement::Try(protected, vec![handler], vec![]),
                    });
                    Statement::Assert(self.node(span, Kind::Load(flag)))
                }
                S::Try(block, handlers, cleanup) => {
                    let protected = self.block(block)?;
                    let mut catches = vec![];
                    for h in handlers {
                        let mut scope = Scope::default();
                        let slot = h.alias.as_ref().map(|n| {
                            let id = SymbolId(self.slots);
                            self.slots += 1;
                            scope.defined.insert(n, id);
                            id
                        });
                        self.scopes.push(scope);
                        let body = self.block(&h.body)?;
                        self.scopes.pop();
                        catches.push(Handler {
                            name: h.name.clone(),
                            slot,
                            body,
                        })
                    }
                    let tail = self.restricted(cleanup)?;
                    Statement::Try(protected, catches, tail)
                }
                S::Break if self.loops + self.switches > 0 => Statement::Break,
                S::Continue if self.loops > 0 => Statement::Continue,
                S::Break | S::Continue => {
                    return Err(Diagnostic::new(
                        span,
                        "E104",
                        "break требует цикл или switch, continue требует цикл",
                    ))
                }
                S::While(test, body) => {
                    let test = self.expr(*test, 0)?;
                    self.loops += 1;
                    let block = self.block(body)?;
                    self.loops -= 1;
                    Statement::While(test, block)
                }
                S::For(name, iter, body) => {
                    let range = match &self.p.exprs[*iter].kind {
                        A::Call(c, args) if matches!(&self.p.exprs[*c].kind,A::Name(n) if n=="range") => {
                            Some(args)
                        }
                        _ => None,
                    };
                    let mut snapshot = None;
                    let ids = if let Some(args) = range {
                        if !(1..=3).contains(&args.len()) {
                            return Err(Diagnostic::new(
                                span,
                                "E204",
                                "range принимает от одного до трёх аргументов",
                            ));
                        }
                        let mut ids = vec![];
                        if args.len() == 1 {
                            ids.push(
                                self.node(
                                    span,
                                    Kind::Literal(Value::Number(Number::Int(0.into()))),
                                ),
                            )
                        }
                        for arg in args {
                            ids.push(self.expr(*arg, 0)?)
                        }
                        if ids.len() == 2 {
                            ids.push(
                                self.node(
                                    span,
                                    Kind::Literal(Value::Number(Number::Int(1.into()))),
                                ),
                            )
                        }
                        [ids[0], ids[1], ids[2]]
                    } else {
                        // Снимок коллекции и обычный цикл по индексам.
                        let src = self.expr(*iter, 0)?;
                        let seq = self.node(span, Kind::Builtin(B::Snapshot, vec![src]));
                        let hidden = self.save(seq, span, &mut out);
                        snapshot = Some(hidden);
                        let load = self.node(span, Kind::Load(hidden));
                        [
                            self.node(span, Kind::Literal(Value::Number(Number::Int(0.into())))),
                            self.node(span, Kind::Builtin(B::Length, vec![load])),
                            self.node(span, Kind::Literal(Value::Number(Number::Int(1.into())))),
                        ]
                    };
                    let slot = SymbolId(self.slots);
                    self.slots += 1;
                    let mut scope = Scope::default();
                    scope.defined.insert(name, slot);
                    self.scopes.push(scope);
                    self.loops += 1;
                    let block = self.block(body)?;
                    self.loops -= 1;
                    self.scopes.pop();
                    if let Some(seq) = snapshot {
                        let index = SymbolId(self.slots);
                        self.slots += 1;
                        let list = self.node(span, Kind::Load(seq));
                        let pos = self.node(span, Kind::Load(index));
                        let value = self.node(span, Kind::Builtin(B::Get, vec![list, pos]));
                        let mut body = block;
                        body.insert(
                            0,
                            Stmt {
                                span,
                                kind: Statement::Bind(slot, value),
                            },
                        );
                        Statement::For(index, ids, body)
                    } else {
                        Statement::For(slot, ids, block)
                    }
                }
                S::Switch(test, arms) => {
                    let test = self.expr(*test, 0)?;
                    self.switches += 1;
                    let mut cases = vec![];
                    for (label, body) in arms {
                        cases.push((
                            label.map(|x| self.expr(x, 0)).transpose()?,
                            self.block(body)?,
                        ))
                    }
                    self.switches -= 1;
                    Statement::Switch(test, cases)
                }
                S::Print(text) => {
                    if self.lookup("print").is_some() {
                        return Err(Diagnostic::new(
                            span,
                            "E201",
                            "переменная не является функцией",
                        ));
                    }
                    let value = self.node(span, Kind::Literal(Value::Str(text.clone())));
                    Statement::Eval(self.node(span, Kind::Print(value)))
                }
                S::Expr(id) => Statement::Eval(self.expr(*id, 0)?),
                S::Return(value) => {
                    Statement::Return(value.map(|id| self.expr(id, 0)).transpose()?)
                }
                S::If(test, yes, no) => {
                    Statement::If(self.expr(*test, 0)?, self.block(yes)?, self.block(no)?)
                }
                S::Assign(target, op, rhs)
                    if matches!(self.p.exprs[*target].kind, A::Index(..)) =>
                {
                    let A::Index(base, key) = self.p.exprs[*target].kind else {
                        return Err(unsupported(span));
                    };
                    let mut obj = self.expr(base, 0)?;
                    let mut idx = self.expr(key, 0)?;
                    let value = if op == "=" {
                        self.expr(*rhs, 0)?
                    } else {
                        let a = self.save(obj, span, &mut out);
                        let b = self.save(idx, span, &mut out);
                        obj = self.node(span, Kind::Load(a));
                        idx = self.node(span, Kind::Load(b));
                        let left = self.node(span, Kind::Builtin(B::Get, vec![obj, idx]));
                        let right = self.expr(*rhs, 0)?;
                        self.node(span, Kind::Binary(left, &op[..op.len() - 1], right))
                    };
                    Statement::Eval(self.node(span, Kind::Builtin(B::Set, vec![obj, idx, value])))
                }
                S::Assign(target, op, rhs)
                    if matches!(self.p.exprs[*target].kind, A::Field(..))
                        || matches!(&self.p.exprs[*target].kind,A::Name(n) if self.field(n)&&self.lookup(n).is_none()) =>
                {
                    let (mut obj, name) = match &self.p.exprs[*target].kind {
                        A::Field(base, n) => (self.expr(*base, 0)?, n),
                        A::Name(n) => (self.receiver(span)?, n),
                        _ => return Err(unsupported(span)),
                    };
                    let value = if op == "=" {
                        self.expr(*rhs, 0)?
                    } else {
                        let tmp = self.save(obj, span, &mut out);
                        obj = self.node(span, Kind::Load(tmp));
                        let left = self.node(span, Kind::Field(obj, name.clone()));
                        let right = self.expr(*rhs, 0)?;
                        self.node(span, Kind::Binary(left, &op[..op.len() - 1], right))
                    };
                    Statement::Eval(self.node(span, Kind::Write(obj, name.clone(), value)))
                }
                S::Assign(target, op, rhs) => {
                    let A::Name(name) = &self.p.exprs[*target].kind else {
                        return Err(unsupported(span));
                    };
                    let old = self.lookup(name);
                    let load = if op != "=" {
                        Some(self.expr(*target, 0)?)
                    } else {
                        None
                    };
                    let mut value = self.expr(*rhs, 0)?;
                    if let Some(left) = load {
                        value = self.node(span, Kind::Binary(left, &op[..op.len() - 1], value))
                    }
                    let slot = old.unwrap_or_else(|| {
                        let id = SymbolId(self.slots);
                        self.slots += 1;
                        self.scopes[level].defined.insert(name, id);
                        id
                    });
                    if old.is_none() {
                        Statement::Bind(slot, value)
                    } else {
                        Statement::Store(slot, value)
                    }
                }
            };
            out.push(Stmt { span, kind })
        }
        self.scopes.pop();
        Ok(out)
    }
    fn save(&mut self, value: Id, span: Span, out: &mut Vec<Stmt>) -> SymbolId {
        let id = SymbolId(self.slots);
        self.slots += 1;
        out.push(Stmt {
            span,
            kind: Statement::Store(id, value),
        });
        id
    }
    fn node(&mut self, span: Span, kind: Kind<'a>) -> Id {
        let id = self.expressions.len();
        self.expressions.push(Expr { span, kind });
        id
    }
    fn expr(&mut self, id: Id, depth: usize) -> Result<Id> {
        let ast::Expr { kind, span } = &self.p.exprs[id];
        let span = *span;
        if depth >= 64 {
            return Err(Diagnostic::new(span, "E016", "слишком глубокое выражение"));
        }
        let d = depth + 1;
        let k = match kind {
            A::Name(n) => {
                if let Some(v) = self.lookup(n) {
                    Kind::Load(v)
                } else if self.field(n) {
                    Kind::Field(self.receiver(span)?, n.clone())
                } else if let Some(f) = self.functions.get(&(span.source.0, n.as_str())) {
                    Kind::Closure(*f, vec![])
                } else if n == "read" {
                    Kind::Native(crate::stdlib::Native::Input, vec![])
                } else {
                    return Err(self.missing(n, span));
                }
            }
            A::Lambda(params, body) => self.lambda(params, body, span)?,
            A::New(class, parent, fields) => Kind::New(
                *class,
                parent.map(|x| self.expr(x, d)).transpose()?,
                fields
                    .iter()
                    .map(|(n, x)| Ok((n.clone(), self.expr(*x, d)?)))
                    .collect::<Result<_>>()?,
            ),
            A::Int(x) => Kind::Literal(Value::Number(Number::Int(
                x.parse().map_err(|_| invalid_number(span))?,
            ))),
            A::Float(x) => Kind::Literal(Value::Number(Number::Float(
                x.parse().map_err(|_| invalid_number(span))?,
            ))),
            A::Text(x) => Kind::Literal(Value::Str(x.clone())),
            A::Bool(x) => Kind::Literal(Value::Bool(*x)),
            A::NoneLiteral => Kind::Literal(Value::None),
            A::Group(x) => return self.expr(*x, d),
            A::Unary(op, x) => Kind::Unary(op, self.expr(*x, d)?),
            A::Binary(_, op, _) if op == "=>" => return Err(unsupported(span)),
            A::Binary(l, op, r) => Kind::Binary(self.expr(*l, d)?, op, self.expr(*r, d)?),
            A::List(items) | A::Dict(items) | A::Template(items) => {
                let op = match kind {
                    A::List(_) => B::List,
                    A::Dict(_) => B::Dict,
                    _ => B::Format,
                };
                Kind::Builtin(
                    op,
                    items
                        .iter()
                        .map(|x| self.expr(*x, d))
                        .collect::<Result<_>>()?,
                )
            }
            A::Index(a, b) => Kind::Builtin(B::Get, vec![self.expr(*a, d)?, self.expr(*b, d)?]),
            A::Field(base, name) => Kind::Field(self.expr(*base, d)?, name.clone()),
            A::Call(c, args) => {
                if let A::Field(base, name) = &self.p.exprs[*c].kind {
                    if name == "map" {
                        if let A::Call(head, empty) = &self.p.exprs[*base].kind {
                            if let A::Field(list, method) = &self.p.exprs[*head].kind {
                                if method == "parallel" {
                                    if !empty.is_empty() || args.len() != 1 {
                                        return Err(Diagnostic::new(
                                            span,
                                            "E204",
                                            "пример: числа.parallel().map(x => x * 2)",
                                        ));
                                    }
                                    let list = self.expr(*list, d)?;
                                    let cb = self.expr(args[0], d)?;
                                    return Ok(self.node(
                                        span,
                                        Kind::Method(list, "#parallel".into(), vec![cb]),
                                    ));
                                }
                            }
                        }
                    }
                    let obj = self.expr(*base, d)?;
                    let values = args
                        .iter()
                        .map(|id| self.expr(*id, d))
                        .collect::<Result<_>>()?;
                    return Ok(self.node(span, Kind::Method(obj, name.clone(), values)));
                }
                let callee = &self.p.exprs[*c];
                let direct = match &callee.kind {
                    A::Name(n) if self.lookup(n).is_none() => Some(n),
                    _ => None,
                };
                let Some(n) = direct else {
                    let func = self.expr(*c, d)?;
                    let args = args
                        .iter()
                        .map(|id| self.expr(*id, d))
                        .collect::<Result<_>>()?;
                    return Ok(self.node(span, Kind::Invoke(func, args)));
                };
                if self
                    .owner
                    .is_some_and(|o| self.classes[o].methods.contains_key(n))
                {
                    let receiver = self.receiver(span)?;
                    let args = args
                        .iter()
                        .map(|id| self.expr(*id, d))
                        .collect::<Result<_>>()?;
                    return Ok(self.node(span, Kind::Method(receiver, n.clone(), args)));
                }
                if let Some(&op) = self.p.natives.get(&(span.source.0, n.clone())) {
                    if !op.accepts(args.len()) {
                        return Err(Diagnostic::new(span, "E204", "неверное число аргументов"));
                    }
                    let ids = args
                        .iter()
                        .map(|id| self.expr(*id, d))
                        .collect::<Result<_>>()?;
                    return Ok(self.node(span, Kind::Native(op, ids)));
                }
                if matches!(n.as_str(), "sleep" | "cancel")
                    && !self.functions.contains_key(&(span.source.0, n.as_str()))
                {
                    if args.len() != 1 {
                        return Err(Diagnostic::new(span, "E204", "нужен один аргумент"));
                    }
                    let arg = self.expr(args[0], d)?;
                    return Ok(self.node(span, Kind::Unary(n, arg)));
                }
                if n == "read" && !self.functions.contains_key(&(span.source.0, n.as_str())) {
                    if args.len() > 1 {
                        return Err(Diagnostic::new(
                            span,
                            "E204",
                            "read принимает одну подсказку или вызывается без аргументов",
                        ));
                    }
                    Kind::Native(
                        crate::stdlib::Native::Input,
                        args.iter()
                            .map(|id| self.expr(*id, d))
                            .collect::<Result<_>>()?,
                    )
                } else if (n == "print" || n == "println") && args.len() == 1 {
                    if n == "print" {
                        Kind::PrintInline(self.expr(args[0], d)?)
                    } else {
                        Kind::Print(self.expr(args[0], d)?)
                    }
                } else {
                    let f = *self
                        .functions
                        .get(&(span.source.0, n.as_str()))
                        .ok_or_else(|| self.missing(n, callee.span))?;
                    if args.len() != self.p.functions[f].params.len() {
                        return Err(Diagnostic::new(span, "E204", "неверное число аргументов"));
                    }
                    Kind::Call(
                        f,
                        args.iter()
                            .map(|x| self.expr(*x, d))
                            .collect::<Result<_>>()?,
                    )
                }
            }
        };
        Ok(self.node(span, k))
    }
}
fn unsupported(span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "E205",
        "для этой конструкции пока доступен только ast",
    )
}

fn invalid_number(span: Span) -> Diagnostic {
    Diagnostic::new(span, "E207", "некорректный числовой литерал")
}
