use crate::{ast::Id, diagnostic::Diagnostic, hir::*, source::Span};
use rat::runtime::Builtin as B;
use rat::runtime::{Number, Op, Value};
use std::collections::{HashMap, HashSet};
type Result<T> = std::result::Result<T, Diagnostic>;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TyVar(pub(crate) usize);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Task(Box<Ty>),
    Json,
    Object(usize, Vec<(String, Ty)>),
    Closure(usize, Vec<Ty>),
    Int,
    Float,
    Bool,
    Str,
    Unit,
    List(Box<Ty>),
    Dict(Box<Ty>),
    Optional(Box<Ty>),
    Var(TyVar),
}
use Ty::*;
impl Ty {
    fn contains(&self, v: TyVar) -> bool {
        match self {
            Var(x) => *x == v,
            Task(x) | List(x) | Dict(x) | Optional(x) => x.contains(v),
            Object(_, fields) => fields.iter().any(|(_, t)| t.contains(v)),
            Closure(_, env) => env.iter().any(|t| t.contains(v)),
            _ => false,
        }
    }
    fn numeric(&self) -> bool {
        matches!(self, Int | Float)
    }
}
#[derive(Default)]
struct Solver(Vec<Option<Ty>>);
struct Constraint {
    left: Ty,
    right: Ty,
    span: Span,
    reason: &'static str,
}
impl Solver {
    fn fresh(&mut self) -> Ty {
        let id = self.0.len();
        self.0.push(None);
        Var(TyVar(id))
    }
    fn normalize(&self, t: &Ty) -> Ty {
        let mut t = t;
        while let Var(v) = t {
            if let Some(next) = &self.0[v.0] {
                t = next
            } else {
                break;
            }
        }
        if let Object(c, fields) = t {
            Object(
                *c,
                fields
                    .iter()
                    .map(|(n, t)| (n.clone(), self.normalize(t)))
                    .collect(),
            )
        } else if let Closure(f, env) = t {
            Closure(*f, env.iter().map(|t| self.normalize(t)).collect())
        } else if let Task(x) = t {
            Task(Box::new(self.normalize(x)))
        } else if let List(x) = t {
            List(Box::new(self.normalize(x)))
        } else if let Dict(x) = t {
            Dict(Box::new(self.normalize(x)))
        } else if let Optional(inner) = t {
            Optional(Box::new(self.normalize(inner)))
        } else {
            t.clone()
        }
    }
    fn unify(&mut self, c: Constraint) -> Result<()> {
        let a = self.normalize(&c.left);
        let b = self.normalize(&c.right);
        if a == b {
            return Ok(());
        }
        match (a, b) {
            (Var(v), t) | (t, Var(v)) => {
                if t.contains(v) {
                    return Err(Diagnostic::new(c.span, "E203", "циклический тип"));
                }
                self.0[v.0] = Some(t);
                Ok(())
            }
            (Object(i, x), Object(j, y))
                if i == j && x.iter().map(|f| &f.0).eq(y.iter().map(|f| &f.0)) =>
            {
                for ((_, left), (_, right)) in x.into_iter().zip(y) {
                    self.unify(Constraint { left, right, ..c })?;
                }
                Ok(())
            }
            (Task(x), Task(y))
            | (List(x), List(y))
            | (Dict(x), Dict(y))
            | (Optional(x), Optional(y)) => self.unify(Constraint {
                left: *x,
                right: *y,
                ..c
            }),
            _ => Err(Diagnostic::new(c.span, "E201", c.reason)),
        }
    }
}
#[derive(Debug, PartialEq)]
pub struct Instance {
    pub function: usize,
    pub locals: Vec<Ty>,
    pub result: Ty,
    pub expressions: HashMap<Id, Ty>,
    pub calls: HashMap<Id, usize>,
}
#[derive(Default, Debug, PartialEq)]
pub struct Typed {
    pub instances: Vec<Instance>,
}
#[derive(Default)]
struct Flow {
    narrow: HashSet<SymbolId>,
}
#[derive(Default)]
struct Checker {
    solver: Solver,
    typed: Typed,
    cache: HashMap<(usize, Vec<Ty>), usize>,
    depth: usize,
}
pub fn check(h: &Hir<'_>) -> Result<Typed> {
    let mut c = Checker::default();
    c.instance(h, h.entry, vec![])?;
    for (i, f) in h.functions.iter().enumerate() {
        if f.params == 0 && f.captures.is_empty() {
            c.instance(h, i, vec![])?;
        }
    }
    for inst in &mut c.typed.instances {
        let span = h.functions[inst.function].span;
        for t in inst
            .locals
            .iter_mut()
            .chain([&mut inst.result])
            .chain(inst.expressions.values_mut())
        {
            *t = c.solver.normalize(t);
            if matches!(t, Var(_)) {
                return Err(Diagnostic::new(
                    span,
                    "E203",
                    "тип не определён, проверьте рекурсивный возврат",
                ));
            }
        }
    }
    Ok(c.typed)
}
impl Checker {
    fn equal(&mut self, left: Ty, right: Ty, span: Span, reason: &'static str) -> Result<()> {
        self.solver.unify(Constraint {
            left,
            right,
            span,
            reason,
        })
    }
    fn instance(&mut self, h: &Hir<'_>, f: usize, args: Vec<Ty>) -> Result<usize> {
        let key = (f, args);
        if let Some(i) = self.cache.get(&key) {
            return Ok(*i);
        }
        let func = &h.functions[f];
        if self.depth >= 48 || self.typed.instances.len() >= 1024 {
            return Err(Diagnostic::new(
                func.span,
                "E206",
                "достигнут предел специализации",
            ));
        }
        if key.1.len() != func.params + func.captures.len() {
            return Err(Diagnostic::new(
                func.span,
                "E204",
                "неверное число аргументов",
            ));
        }
        let mut locals = key.1[..func.params].to_vec();
        locals.resize_with(func.slots, || self.solver.fresh());
        for (slot, t) in func.captures.iter().zip(&key.1[func.params..]) {
            locals[slot.0] = t.clone()
        }
        let id = self.typed.instances.len();
        self.cache.insert(key, id);
        self.typed.instances.push(Instance {
            function: f,
            locals,
            result: self.solver.fresh(),
            expressions: HashMap::new(),
            calls: HashMap::new(),
        });
        self.depth += 1;
        let returns = self.block(h, id, &func.body, &mut Flow::default())?;
        self.depth -= 1;
        if !returns {
            let ret = self.typed.instances[id].result.clone();
            self.equal(ret, Unit, func.span, "не все пути возвращают значение")?
        }
        Ok(id)
    }
    fn block(&mut self, h: &Hir<'_>, i: usize, body: &[Stmt], flow: &mut Flow) -> Result<bool> {
        let mut returns = false;
        for s in body {
            match &s.kind {
                Statement::Assert(x) => {
                    let t = self.expr(h, i, *x, flow)?;
                    self.equal(t, Bool, s.span, "assert требует bool")?
                }
                Statement::Try(block, catches, cleanup) => {
                    self.depth += 1;
                    let mut done = self.block(
                        h,
                        i,
                        block,
                        &mut Flow {
                            narrow: flow.narrow.clone(),
                        },
                    )?;
                    flow.invalidate(block);
                    for handler in catches {
                        if let Some(slot) = handler.slot {
                            self.typed.instances[i].locals[slot.0] = Str
                        }
                        done &= self.block(
                            h,
                            i,
                            &handler.body,
                            &mut Flow {
                                narrow: flow.narrow.clone(),
                            },
                        )?;
                        flow.invalidate(&handler.body)
                    }
                    self.block(h, i, cleanup, flow)?;
                    self.depth -= 1;
                    returns |= done
                }
                Statement::Break | Statement::Continue => {}
                Statement::For(slot, args, block) => {
                    for x in args {
                        let t = self.expr(h, i, *x, flow)?;
                        self.equal(t, Int, h.expressions[*x].span, "range требует целые числа")?
                    }
                    self.equal(
                        self.typed.instances[i].locals[slot.0].clone(),
                        Int,
                        s.span,
                        "счётчик должен быть int",
                    )?;
                    flow.invalidate(block);
                    self.depth += 1;
                    self.block(
                        h,
                        i,
                        block,
                        &mut Flow {
                            narrow: flow.narrow.clone(),
                        },
                    )?;
                    self.depth -= 1;
                }
                Statement::While(x, block) => {
                    flow.invalidate(block);
                    let test = self.expr(h, i, *x, flow)?;
                    self.equal(
                        test,
                        Bool,
                        s.span,
                        "после while нужна проверка, например count < 5",
                    )?;
                    let mut inner = Flow {
                        narrow: flow.narrow.clone(),
                    };
                    if let Kind::Binary(l, "!=", r) = h.expressions[*x].kind {
                        if let (Kind::Load(slot), Kind::Literal(Value::None)) =
                            (&h.expressions[l].kind, &h.expressions[r].kind)
                        {
                            inner.narrow.insert(*slot);
                        }
                    }
                    self.depth += 1;
                    self.block(h, i, block, &mut inner)?;
                    self.depth -= 1;
                }
                Statement::Switch(x, arms) => {
                    let key = self.expr(h, i, *x, flow)?;
                    let mut exhaustive = false;
                    let mut exit = false;
                    self.depth += 1;
                    for (label, block) in arms {
                        if let Some(id) = label {
                            let ty = self.expr(h, i, *id, flow)?;
                            self.binary(key.clone(), "==", ty, h.expressions[*id].span)?;
                        } else {
                            exhaustive = true
                        }
                        let mut inner = Flow {
                            narrow: flow.narrow.clone(),
                        };
                        exit = self.block(h, i, block, &mut inner)?;
                        flow.invalidate(block);
                    }
                    self.depth -= 1;
                    returns |= exhaustive && exit && !arms.iter().any(|(_, b)| has_break(b));
                }
                Statement::Bind(slot, value) | Statement::Store(slot, value) => {
                    let rhs = self.expr(h, i, *value, flow)?;
                    let old = self
                        .solver
                        .normalize(&self.typed.instances[i].locals[slot.0]);
                    let target = match old {
                        Optional(inner) if !matches!(rhs, Optional(_)) => *inner,
                        t => t,
                    };
                    self.equal(
                        target,
                        rhs,
                        s.span,
                        "у переменной уже есть другой тип. Для нового значения выберите другое имя",
                    )?;
                    flow.narrow.remove(slot);
                }
                Statement::Eval(x) => {
                    self.expr(h, i, *x, flow)?;
                }
                Statement::Return(x) => {
                    let value = match x {
                        Some(x) => self.expr(h, i, *x, flow)?,
                        None => Unit,
                    };
                    self.equal(
                        self.typed.instances[i].result.clone(),
                        value,
                        s.span,
                        "несовместимые типы возврата",
                    )?;
                    returns = true
                }
                Statement::If(test, yes, no) => {
                    let t = self.expr(h, i, *test, flow)?;
                    self.equal(
                        t,
                        Bool,
                        s.span,
                        "в if нужна проверка с ответом true или false, например answer == \"да\"",
                    )?;
                    let mut other = Flow {
                        narrow: flow.narrow.clone(),
                    };
                    if let Kind::Binary(l, op, r) = h.expressions[*test].kind {
                        if let (Kind::Load(slot), Kind::Literal(Value::None)) =
                            (&h.expressions[l].kind, &h.expressions[r].kind)
                        {
                            if op == "!=" {
                                flow.narrow.insert(*slot);
                            } else if op == "==" {
                                other.narrow.insert(*slot);
                            }
                        }
                    }
                    self.depth += 1;
                    let a = self.block(h, i, yes, flow)?;
                    let b = self.block(h, i, no, &mut other)?;
                    self.depth -= 1;
                    if a {
                        *flow = other
                    } else if !b {
                        flow.narrow.retain(|v| other.narrow.contains(v))
                    }
                    returns |= a && b;
                }
            }
        }
        Ok(returns)
    }
    fn expr(&mut self, h: &Hir<'_>, i: usize, id: Id, flow: &Flow) -> Result<Ty> {
        let e = &h.expressions[id];
        let span = e.span;
        if self.depth >= 72 {
            return Err(Diagnostic::new(
                span,
                "E206",
                "слишком глубокая специализация",
            ));
        }
        self.depth += 1;
        let t = match &e.kind {
            Kind::Native(op, ids) => {
                let args = ids
                    .iter()
                    .map(|x| self.expr(h, i, *x, flow))
                    .collect::<Result<Vec<_>>>()?;
                op.check(&args, span)?
            }
            Kind::Builtin(op, ids) => {
                let args = ids
                    .iter()
                    .map(|x| self.expr(h, i, *x, flow))
                    .collect::<Result<Vec<_>>>()?;
                self.builtin(*op, &args, span)?
            }
            Kind::Closure(f, slots) => Closure(
                *f,
                slots
                    .iter()
                    .map(|slot| {
                        self.solver
                            .normalize(&self.typed.instances[i].locals[slot.0])
                    })
                    .collect(),
            ),
            Kind::Invoke(c, args) => {
                let callee = self.expr(h, i, *c, flow)?;
                let values = args
                    .iter()
                    .map(|a| self.expr(h, i, *a, flow))
                    .collect::<Result<Vec<_>>>()?;
                let target = self.callback(h, callee, values, span)?;
                self.typed.instances[i].calls.insert(id, target);
                task_result(
                    h.functions[self.typed.instances[target].function].asynchronous,
                    self.typed.instances[target].result.clone(),
                )
            }
            Kind::New(class, parent, fields) => {
                let mut layout = vec![];
                if let Some(base) = parent {
                    let Object(_, inherited) = self.expr(h, i, *base, flow)? else {
                        return Err(bad(span));
                    };
                    layout = inherited;
                }
                for (name, value) in fields {
                    let ty = self.expr(h, i, *value, flow)?;
                    if let Some((_, existing)) = layout.iter().find(|(key, _)| key == name) {
                        self.equal(existing.clone(), ty, span, "тип поля родителя изменился")?
                    } else {
                        layout.push((name.clone(), ty))
                    }
                }
                Object(*class, layout)
            }
            Kind::Field(base, name) if (name == "length" || name == "Lentgh") => {
                let receiver = self.expr(h, i, *base, flow)?;
                if let Object(_, fields) = receiver {
                    fields
                        .into_iter()
                        .find(|(k, _)| k == name)
                        .ok_or_else(|| Diagnostic::new(span, "E106", "неизвестное поле"))?
                        .1
                } else {
                    self.builtin(B::Length, &[receiver], span)?
                }
            }
            Kind::Field(base, name) | Kind::Write(base, name, _) => {
                let receiver = self.expr(h, i, *base, flow)?;
                if matches!(receiver, Optional(_)) {
                    return Err(optional(span));
                }
                let Object(_, fields) = receiver else {
                    return Err(bad(span));
                };
                let ty = fields
                    .into_iter()
                    .find(|(key, _)| key == name)
                    .ok_or_else(|| Diagnostic::new(span, "E106", "неизвестное поле"))?
                    .1;
                if let Kind::Write(_, _, value) = &e.kind {
                    let t = self.expr(h, i, *value, flow)?;
                    self.equal(ty, t, span, "тип поля изменился")?;
                    Unit
                } else {
                    ty
                }
            }
            Kind::Method(base, name, args) => {
                let receiver = self.expr(h, i, *base, flow)?;
                let mut values = args
                    .iter()
                    .map(|a| self.expr(h, i, *a, flow))
                    .collect::<Result<Vec<_>>>()?;
                let missing = || Diagnostic::new(span, "E209", "метод отсутствует у этого типа");
                let result = match receiver {
                    Object(c, _) => {
                        let f = *h.classes[c].methods.get(name).ok_or_else(missing)?;
                        values.insert(0, receiver);
                        if values.len() != h.functions[f].params {
                            return Err(arity(span));
                        }
                        let target = self.instance(h, f, values.clone())?;
                        let ret = self.typed.instances[target].result.clone();
                        let mut current = f;
                        while let Some(&parent) = h.classes[c].overrides.get(&current) {
                            let prev = self.instance(h, parent, values.clone())?;
                            let inherited = self.typed.instances[prev].result.clone();
                            self.equal(ret.clone(), inherited, span, "несовместимые типы возврата")
                                .map_err(|_| {
                                    Diagnostic::new(
                                        span,
                                        "E208",
                                        "переопределение меняет тип результата",
                                    )
                                })?;
                            current = parent;
                        }
                        self.typed.instances[i].calls.insert(id, target);
                        task_result(h.functions[f].asynchronous, ret)
                    }
                    List(_) if matches!(name.as_str(), "pop" | "push") => {
                        let op = if name == "pop" { B::Pop } else { B::Push };
                        values.insert(0, receiver);
                        if !op.accepts(values.len()) {
                            return Err(arity(span));
                        }
                        self.builtin(op, &values, span)?
                    }
                    List(elem)
                        if matches!(name.as_str(), "map" | "filter" | "reduce" | "#parallel") =>
                    {
                        let reduce = name == "reduce";
                        if values.len() != if reduce { 2 } else { 1 } {
                            return Err(arity(span));
                        }
                        if reduce
                            && matches!(values[0], Closure(..))
                            && !matches!(values[1], Closure(..))
                        {
                            values.swap(0, 1)
                        }
                        let callback = values.pop().ok_or_else(|| arity(span))?;
                        let mut params = values.clone();
                        params.push(*elem.clone());
                        let target = self.callback(h, callback, params, span)?;
                        let function = &h.functions[self.typed.instances[target].function];
                        if function.asynchronous {
                            return Err(Diagnostic::new(
                                span,
                                "E210",
                                "для map нужна обычная функция",
                            ));
                        }
                        if name == "#parallel" {
                            check_captures(h, function, span)?;
                        }
                        let ret = self.solver.normalize(&self.typed.instances[target].result);
                        let result = match name.as_str() {
                            "filter" => {
                                self.equal(
                                    ret,
                                    Bool,
                                    span,
                                    "в filter нужна проверка, например x => x > 0",
                                )?;
                                List(elem)
                            }
                            "reduce" => {
                                self.equal(
                                    ret,
                                    values[0].clone(),
                                    span,
                                    "тип накопителя изменился",
                                )?;
                                values[0].clone()
                            }
                            _ => {
                                if ret == Unit {
                                    return Err(bad(span));
                                }
                                List(Box::new(ret))
                            }
                        };
                        self.typed.instances[i].calls.insert(id, target);
                        result
                    }
                    Optional(_) => return Err(optional(span)),
                    _ => return Err(missing()),
                };
                result
            }
            Kind::Literal(value) => match value {
                Value::Task(_) | Value::Object(..) | Value::Closure(..) => return Err(bad(span)),
                Value::List(_) | Value::Dict(_) => return Err(bad(span)),
                Value::Number(Number::Int(_)) => Int,
                Value::Number(Number::Float(_)) => Float,
                Value::Str(_) => Str,
                Value::Unit => Unit,
                Value::Bool(_) => Bool,
                Value::Json(_) => Json,
                Value::None => Optional(Box::new(self.solver.fresh())),
            },
            Kind::Load(slot) => {
                let ty = self
                    .solver
                    .normalize(&self.typed.instances[i].locals[slot.0]);
                match ty {
                    Optional(x) if flow.narrow.contains(slot) => *x,
                    t => t,
                }
            }
            Kind::Print(x) | Kind::PrintInline(x) => {
                let t = self.expr(h, i, *x, flow)?;
                if matches!(t, Optional(_)) {
                    return Err(optional(span));
                }
                if matches!(t, Task(_)) {
                    return Err(Diagnostic::new(
                        span,
                        "E210",
                        "дождитесь ответа: print(await task)",
                    ));
                }
                if matches!(t, Unit) {
                    return Err(bad(span));
                }
                Unit
            }
            Kind::Unary(op, x) => {
                let a = self.expr(h, i, *x, flow)?;
                if *op == "sleep" {
                    self.equal(a, Int, span, "укажите время в целых миллисекундах")?;
                    Task(Box::new(Unit))
                } else if matches!(*op, "await" | "cancel") {
                    let Task(t) = a else {
                        return Err(Diagnostic::new(
                            span,
                            "E210",
                            "здесь нужна задача, например await sleep(100)",
                        ));
                    };
                    if *op == "cancel" {
                        Unit
                    } else {
                        *t
                    }
                } else if *op == "parallel" {
                    match &h.expressions[*x].kind {
                        Kind::Call(..) | Kind::Invoke(..) => (),
                        _ => {
                            return Err(Diagnostic::new(
                                span,
                                "E210",
                                "после parallel вызовите функцию, например parallel square(3)",
                            ))
                        }
                    }
                    if matches!(a, Task(_)) {
                        return Err(Diagnostic::new(span, "E210", "async уже запускает задачу"));
                    }
                    let target = self.typed.instances[i].calls[x];
                    check_captures(h, &h.functions[self.typed.instances[target].function], span)?;
                    Task(Box::new(a))
                } else if matches!(*op, "!" | "not") {
                    self.equal(a, Bool, span, "отрицание требует bool")?;
                    Bool
                } else if a.numeric() {
                    a
                } else if matches!(a, Optional(_)) {
                    return Err(optional(span));
                } else {
                    return Err(bad(span));
                }
            }
            Kind::Binary(l, op, r) => {
                let a = self.expr(h, i, *l, flow)?;
                let b = self.expr(h, i, *r, flow)?;
                self.binary(a, op, b, span)?
            }
            Kind::Call(f, args) => {
                let args = args
                    .iter()
                    .map(|x| self.expr(h, i, *x, flow))
                    .collect::<Result<Vec<_>>>()?;
                let f = match args.first() {
                    Some(Ty::List(t)) if matches!(**t, Ty::List(_)) => {
                        h.matrix_methods.get(f).unwrap_or(f)
                    }
                    _ => f,
                };
                let target = self.instance(h, *f, args)?;
                self.typed.instances[i].calls.insert(id, target);
                task_result(
                    h.functions[*f].asynchronous,
                    self.typed.instances[target].result.clone(),
                )
            }
        };
        self.depth -= 1;
        let t = self.solver.normalize(&t);
        self.typed.instances[i].expressions.insert(id, t.clone());
        Ok(t)
    }
    fn callback(
        &mut self,
        h: &Hir<'_>,
        callee: Ty,
        mut args: Vec<Ty>,
        span: Span,
    ) -> Result<usize> {
        let Closure(f, env) = callee else {
            return Err(bad(span));
        };
        if h.functions[f].params != args.len() {
            return Err(arity(span));
        }
        args.extend(env);
        self.instance(h, f, args)
    }
    fn builtin(&mut self, op: B, args: &[Ty], span: Span) -> Result<Ty> {
        let item = || Diagnostic::new(span, "E201", "проверьте тип коллекции, ключа или индекса");
        match op {
            B::List | B::Dict => {
                let elem = self.solver.fresh();
                let dict = matches!(op, B::Dict);
                for (i, t) in args.iter().enumerate() {
                    if *t == Unit {
                        return Err(item());
                    }
                    if dict && i % 2 == 0 {
                        self.equal(t.clone(), Str, span, "ключ словаря должен быть строкой")?
                    } else {
                        self.equal(
                            elem.clone(),
                            t.clone(),
                            span,
                            "элементы коллекции должны иметь одинаковый тип",
                        )?
                    }
                }
                Ok(if dict {
                    Dict(Box::new(elem))
                } else {
                    List(Box::new(elem))
                })
            }
            B::Format => {
                for t in args {
                    if matches!(t, Optional(_)) {
                        return Err(optional(span));
                    }
                    if *t == Unit {
                        return Err(item());
                    }
                }
                Ok(Str)
            }
            _ => {
                let base = self.solver.normalize(&args[0]);
                let (elem, key) = match &base {
                    List(t) => (t.as_ref().clone(), Int),
                    Dict(t) => (t.as_ref().clone(), Str),
                    Str => (Str, Int),
                    Optional(_) => return Err(optional(span)),
                    _ => return Err(item()),
                };
                match op {
                    B::Length => Ok(Int),
                    B::Snapshot => Ok(List(Box::new(if matches!(base, Dict(_)) {
                        Str
                    } else {
                        elem
                    }))),
                    B::Pop if matches!(base, List(_)) => Ok(Optional(Box::new(elem))),
                    B::Push if matches!(base, List(_)) => {
                        if args[1] == Unit {
                            return Err(item());
                        }
                        self.equal(elem, args[1].clone(), span, "push меняет тип элементов")?;
                        Ok(Unit)
                    }
                    B::Get | B::Set => {
                        self.equal(
                            args[1].clone(),
                            key,
                            span,
                            "для списка и строки нужен int, для словаря str",
                        )?;
                        if matches!(op, B::Get) {
                            return Ok(elem);
                        }
                        if base == Str || args[2] == Unit {
                            return Err(item());
                        }
                        self.equal(
                            elem,
                            args[2].clone(),
                            span,
                            "присваивание меняет тип элементов",
                        )?;
                        Ok(Unit)
                    }
                    _ => Err(item()),
                }
            }
        }
    }
    fn binary(&mut self, mut a: Ty, op: &str, mut b: Ty, span: Span) -> Result<Ty> {
        if matches!(op, "==" | "!=") {
            if !(a.numeric() && b.numeric()) {
                self.equal(a, b, span, "несовместимые типы при сравнении")?
            }
            return Ok(Bool);
        }
        if matches!(a, Optional(_)) || matches!(b, Optional(_)) {
            return Err(optional(span));
        }
        if matches!(op, "and" | "or" | "&&" | "||") {
            self.equal(a, Bool, span, "ожидался bool")?;
            self.equal(b, Bool, span, "ожидался bool")?;
            return Ok(Bool);
        }
        if matches!(a, Var(_)) || matches!(b, Var(_)) {
            self.equal(a.clone(), b.clone(), span, "несовместимые операнды")?;
            a = self.solver.normalize(&a);
            b = self.solver.normalize(&b)
        }
        if a == Str && b == Str && op == "+" {
            return Ok(Str);
        }
        if !a.numeric() || !b.numeric() {
            return Err(bad(span));
        }
        if matches!(op, "<" | ">" | "<=" | ">=") {
            return Ok(Bool);
        }
        let op = Op::parse(op).ok_or_else(|| bad(span))?;
        match op.float_result(a == Float, b == Float) {
            Some(true) => Ok(Float),
            Some(false) => Ok(Int),
            None => Err(bad(span)),
        }
    }
}
fn bad(span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "E201",
        "эти значения нельзя использовать вместе. Проверьте числа и кавычки",
    )
}
fn optional(span: Span) -> Diagnostic {
    Diagnostic::new(span, "E202", "сначала проверьте значение через != None")
}

#[test]
fn types_occurs_check() {
    let mut solver = Solver::default();
    let t = solver.fresh();
    let span = Span {
        source: crate::source::SourceId(0),
        start: 1,
        end: 3,
    };
    let err = solver
        .unify(Constraint {
            left: t.clone(),
            right: Optional(Box::new(t)),
            span,
            reason: "присваивание",
        })
        .unwrap_err();
    assert_eq!(err.code, "E203");
    assert_eq!(err.span, span);
}

impl Flow {
    fn invalidate(&mut self, body: &[Stmt]) {
        for s in body {
            match &s.kind {
                Statement::Bind(slot, _) | Statement::Store(slot, _) => {
                    self.narrow.remove(slot);
                }
                Statement::Try(b, h, f) => {
                    self.invalidate(b);
                    for c in h {
                        self.invalidate(&c.body)
                    }
                    self.invalidate(f)
                }
                Statement::If(_, a, b) => {
                    self.invalidate(a);
                    self.invalidate(b)
                }
                Statement::While(_, b) | Statement::For(_, _, b) => self.invalidate(b),
                Statement::Switch(_, cases) => {
                    for (_, b) in cases {
                        self.invalidate(b)
                    }
                }
                _ => (),
            }
        }
    }
}
fn has_break(body: &[Stmt]) -> bool {
    body.iter().any(|s| match &s.kind {
        Statement::Try(b, h, _) => has_break(b) || h.iter().any(|c| has_break(&c.body)),
        Statement::Break => true,
        Statement::If(_, a, b) => has_break(a) || has_break(b),
        _ => false,
    })
}

fn task_result(asynchronous: bool, t: Ty) -> Ty {
    if asynchronous {
        Ty::Task(Box::new(t))
    } else {
        t
    }
}

// Запрещаем запись в захваченный слот и изменение коллекции через захват.
fn check_captures(h: &Hir<'_>, f: &Function, span: Span) -> Result<()> {
    fn writes(h: &Hir<'_>, cap: &[SymbolId], body: &[Stmt]) -> bool {
        let nested = |b: &[Stmt]| writes(h, cap, b);
        let external =
            |id: Id| matches!(h.expressions[id].kind,Kind::Load(slot) if cap.contains(&slot));
        body.iter().any(|s| match &s.kind {
            Statement::Store(slot, _) | Statement::Bind(slot, _) => cap.contains(slot),
            Statement::Eval(id) => match &h.expressions[*id].kind {
                Kind::Method(base, name, _) if matches!(name.as_str(), "push" | "pop") => {
                    external(*base)
                }
                Kind::Builtin(B::Set, args) => external(args[0]),
                Kind::Write(base, ..) => external(*base),
                _ => false,
            },
            Statement::If(_, a, b) => nested(a) || nested(b),
            Statement::For(_, _, b) | Statement::While(_, b) => nested(b),
            Statement::Switch(_, cases) => cases.iter().any(|c| nested(&c.1)),
            Statement::Try(b, handlers, end) => {
                nested(b) || nested(end) || handlers.iter().any(|c| nested(&c.body))
            }
            _ => false,
        })
    }
    if !f.captures.is_empty() && writes(h, &f.captures, &f.body) {
        return Err(Diagnostic::new(
            span,
            "E211",
            "не меняйте внешнюю переменную в параллельной задаче, верните результат",
        ));
    }
    Ok(())
}
fn arity(span: Span) -> Diagnostic {
    Diagnostic::new(span, "E204", "неверное число аргументов")
}
