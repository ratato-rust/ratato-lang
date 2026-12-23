pub(crate) mod jobs;
mod machine;
#[cfg(feature = "aot")]
mod native;
use crate::collections::stale;
use crate::{
    bytecode::{invalid, verify, Code, Word},
    diagnostic::Diagnostic,
    mir::{End, Guard, Op, Register},
    source::Span,
};
use rat::gc::{Handle, Heap, Node};
use rat::runtime::{ArithmeticError, Number as N, Op as Math, Value as V};
use std::{collections::HashMap, io::Write};
type Result<T> = std::result::Result<T, Diagnostic>;
fn arithmetic(e: ArithmeticError, span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        e.code(),
        match e {
            ArithmeticError::Division => "DivisionError: деление на ноль",
            ArithmeticError::Range => "RangeError: число за пределами допустимого диапазона",
        },
    )
}
fn binary(heap: &Heap, a: &V, op: &str, b: &V, s: Span) -> Result<V> {
    if let (V::Number(x), V::Number(y)) = (a, b) {
        if let Some(math) = Math::parse(op) {
            return x
                .binary(math, y)
                .map(V::Number)
                .map_err(|e| arithmetic(e, s));
        }
        let cmp = match (x, y) {
            (N::Int(i), N::Int(j)) => i.partial_cmp(j),
            _ => x
                .float()
                .map_err(|e| arithmetic(e, s))?
                .partial_cmp(&y.float().map_err(|e| arithmetic(e, s))?),
        };
        use std::cmp::Ordering::*;
        return Ok(V::Bool(match op {
            "==" => cmp == Some(Equal),
            "!=" => cmp != Some(Equal),
            "<" => cmp == Some(Less),
            ">" => cmp == Some(Greater),
            "<=" => matches!(cmp, Some(Less | Equal)),
            ">=" => matches!(cmp, Some(Greater | Equal)),
            _ => return Err(invalid(s)),
        }));
    }
    match (a, op, b) {
        (V::Str(x), "+", V::Str(y)) => Ok(V::Str(format!("{x}{y}"))),
        (_, "==" | "!=", _) => Ok(V::Bool(
            heap.equal(a, b).map_err(|_| stale(s))? == (op == "=="),
        )),
        _ => Err(invalid(s)),
    }
}
enum Transfer {
    Jump(usize),
    Return(V),
    Raise(Diagnostic),
}
struct Active {
    region: Guard,
    caught: Option<Diagnostic>,
    pending: Option<Transfer>,
}
struct Frame {
    guards: Vec<Active>,
    cells: HashMap<usize, Handle>,
    function: usize,
    pc: usize,
    regs: Vec<V>,
    dest: Option<Register>,
}
impl Frame {
    fn store(&mut self, heap: &mut Heap, r: Register, v: V, span: Span) -> Result<()> {
        if let Some(&h) = self.cells.get(&r.0) {
            let Some(Node::Cell(cell)) = heap.get_mut(h) else {
                return Err(stale(span));
            };
            *cell = v.clone()
        }
        self.regs[r.0] = v;
        Ok(())
    }
    fn roots(&self, out: &mut Vec<Handle>) {
        out.extend(self.regs.iter().filter_map(V::handle));
        out.extend(self.cells.values());
        for active in &self.guards {
            if let Some(e) = &active.caught {
                error_roots(e, out)
            }
            match &active.pending {
                Some(Transfer::Return(v)) => out.extend(v.handle()),
                Some(Transfer::Raise(e)) => error_roots(e, out),
                _ => (),
            }
        }
    }
}
fn error_roots(mut e: &Diagnostic, out: &mut Vec<Handle>) {
    loop {
        out.extend(e.payload);
        if let Some(cause) = e.cause.as_deref() {
            e = cause
        } else {
            break;
        }
    }
}
fn cell(heap: &Heap, h: Handle, span: Span) -> Result<V> {
    match heap.get(h) {
        Some(Node::Cell(v)) => Ok(v.clone()),
        _ => Err(stale(span)),
    }
}
fn collect(
    heap: &mut Heap,
    code: &Code,
    stack: &[Frame],
    mut roots: Vec<Handle>,
    span: Span,
) -> Result<()> {
    for f in code {
        roots.extend(f.constants.iter().filter_map(V::handle))
    }
    for frame in stack {
        frame.roots(&mut roots)
    }
    heap.collect(roots).map_err(|e| match e {
        crate::gc::CollectError::Stale(_) => stale(span),
        crate::gc::CollectError::Runtime => invalid(span),
    })?;
    Ok(())
}
// Все выделенные значения уже записаны в регистры или опубликованы как корни.
fn poll(heap: &mut Heap, code: &Code, stack: &[Frame], span: Span) -> Result<()> {
    if heap.due() {
        collect(heap, code, stack, vec![], span)?
    }
    Ok(())
}
#[cfg(test)]
pub fn run(heap: &mut Heap, code: &Code, span: Span, out: &mut impl Write) -> Result<V> {
    run_in(std::path::Path::new("."), heap, code, span, out)
}
pub fn run_in(
    root: &std::path::Path,
    heap: &mut Heap,
    code: &Code,
    span: Span,
    out: &mut impl Write,
) -> Result<V> {
    run_program(root, heap, code, span, out, Engine::User)
}
pub(crate) fn frontend(heap: &mut Heap, code: &Code, span: Span) -> Result<V> {
    run_program(
        std::path::Path::new("."),
        heap,
        code,
        span,
        &mut std::io::sink(),
        Engine::Bootstrap,
    )
}
fn run_program(
    root: &std::path::Path,
    heap: &mut Heap,
    code: &Code,
    span: Span,
    out: &mut impl Write,
    engine: Engine,
) -> Result<V> {
    verify(code, span)?;
    // Внешний создатель байткода может передать ссылки в пуле констант.
    // Проверяем весь достижимый граф до первого побочного эффекта.
    if code
        .iter()
        .flat_map(|f| &f.constants)
        .any(|v| v.handle().is_some())
    {
        collect(heap, code, &[], vec![], span)?;
    }
    let result = drive(
        &mut crate::stdlib::Context::new(root),
        heap,
        code,
        span,
        out,
        &mut Locals::default(),
        engine,
    );
    let mut roots = vec![];
    match &result {
        Ok(v) => roots.extend(v.handle()),
        Err(e) => error_roots(e, &mut roots),
    }
    collect(heap, code, &[], roots, span)?;
    result
}
#[derive(Default, Clone)]
pub struct Locals {
    pub values: Vec<V>,
    cells: HashMap<usize, Handle>,
}
pub fn resume(
    context: &mut crate::stdlib::Context,
    heap: &mut Heap,
    code: &Code,
    span: Span,
    locals: &mut Locals,
    count: usize,
) -> Result<Vec<u8>> {
    verify(code, span)?;
    let mut out = vec![];
    context.runner = None;
    let value = drive(context, heap, code, span, &mut out, locals, Engine::User)?;
    context.runner = None;
    if value != V::Unit {
        writeln!(out, "{}", crate::collections::render(heap, &value, span)?)
            .map_err(|_| invalid(span))?;
    }
    locals.values.truncate(count);
    locals.cells.retain(|i, _| *i < count);
    let roots = locals
        .values
        .iter()
        .filter_map(V::handle)
        .chain(locals.cells.values().copied())
        .collect();
    collect(heap, code, &[], roots, span)?;
    context.commit()?;
    Ok(out)
}
enum Engine<'a> {
    User,
    Bootstrap,
    Controller(usize, &'a mut dyn machine::Port),
}
fn drive(
    context: &mut crate::stdlib::Context,
    heap: &mut Heap,
    code: &Code,
    span: Span,
    out: &mut impl Write,
    locals: &mut Locals,
    mut engine: Engine,
) -> Result<V> {
    if code[0].captures.len() != locals.values.len() {
        return Err(invalid(span));
    }
    locals.values.resize(code[0].registers.len(), V::Unit);
    let stack = vec![Frame {
        guards: vec![],
        cells: std::mem::take(&mut locals.cells),
        function: 0,
        pc: 0,
        regs: std::mem::take(&mut locals.values),
        dest: None,
    }];
    if matches!(engine, Engine::User) {
        return machine::run(context, heap, code, span, out, locals, stack);
    }
    let mut stack = stack;
    let mut slots = stack[0].regs.len();
    loop {
        let result = execute(
            context,
            heap,
            code,
            span,
            out,
            (&mut stack, &mut slots),
            &mut engine,
        );
        if let Some(value) = transfer(result, heap, code, span, &mut stack, &mut slots, locals)? {
            return Ok(value);
        }
    }
}
fn guard_step(active: &Active, action: &Transfer, span: Span) -> Result<crate::semantic::Row> {
    use crate::semantic::{Pass, Row};
    static PASS: Pass = Pass(
        include_str!("../../../runtime/exceptions.rat"),
        std::sync::OnceLock::new(),
    );
    let region = &active.region;
    let action = match action {
        Transfer::Jump(t) => Row::new("Jump", *t),
        Transfer::Return(_) => Row::new("Return", 0),
        Transfer::Raise(e) => Row::new("Raise", 0).text(e.exception()),
    }
    .pair(
        active.caught.is_some() as usize,
        active.pending.is_some() as usize,
    );
    let region = Row::new("Region", region.cleanup.unwrap_or(usize::MAX))
        .pair(region.body, region.end)
        .words(
            region
                .handlers
                .iter()
                .map(|(name, _)| name.clone())
                .collect(),
        )
        .kids(region.handlers.iter().map(|(_, target)| *target).collect());
    PASS.run(vec![action, region])?
        .pop()
        .ok_or_else(|| invalid(span))
}
fn transfer(
    result: Result<Transfer>,
    heap: &mut Heap,
    code: &Code,
    span: Span,
    stack: &mut Vec<Frame>,
    slots: &mut usize,
    locals: &mut Locals,
) -> Result<Option<V>> {
    let mut action = match result {
        Ok(action) => action,
        Err(mut err) => {
            if matches!(err.code, "E400" | "E401" | "E398") {
                return Err(err);
            }
            let payload = heap.alloc(Node::Error(err.message.to_owned()));
            err.payload = Some(payload);
            if heap.due() {
                collect(heap, code, stack, vec![payload], err.span)?
            }
            for frame in stack.iter().rev() {
                let f = &code[frame.function];
                let loc = match f.code.get(frame.pc.saturating_sub(1)) {
                    Some(Word::Exec(ins)) => ins.span,
                    Some(Word::Exit(_, s)) => *s,
                    None => span,
                };
                err.trace
                    .push(crate::diagnostic::Trace::Call(f.source, loc));
            }
            Transfer::Raise(err)
        }
    };
    // Один механизм выхода для перехода, возврата и исключения, включая вложенные finally.
    loop {
        let frame = stack.last_mut().ok_or_else(|| invalid(span))?;
        if let Some(active) = frame.guards.last_mut() {
            let step = guard_step(active, &action, span)?;
            if step.tag == "Jump" {
                frame.pc = step.pos;
                break;
            }
            if step.tag == "Catch" {
                let Transfer::Raise(e) = action else {
                    return Err(invalid(span));
                };
                frame.pc = step.pos;
                active.caught = Some(e);
                break;
            }
            if let Transfer::Raise(err) = &mut action {
                let cause = match active.pending.take() {
                    Some(Transfer::Raise(e)) => Some(e),
                    _ => active.caught.take(),
                };
                if let Some(previous) = cause {
                    let mut tail = err;
                    while let Some(ref mut c) = tail.cause {
                        tail = c
                    }
                    tail.cause = Some(Box::new(previous))
                }
            }
            if step.tag == "Finally" {
                active.pending = Some(action);
                frame.pc = step.pos;
                break;
            }
            if step.tag != "Leave" {
                return Err(invalid(span));
            }
            frame.guards.pop();
            continue;
        }
        if let Transfer::Jump(t) = action {
            frame.pc = t;
            break;
        }
        let dest = frame.dest;
        *slots -= frame.regs.len();
        if dest.is_none() {
            locals.values = std::mem::take(&mut frame.regs);
            locals.cells = std::mem::take(&mut frame.cells);
        }
        stack.pop();
        if let Some(caller) = stack.last_mut() {
            for (slot, h) in &caller.cells {
                caller.regs[*slot] = cell(heap, *h, span)?
            }
        }
        match action {
            Transfer::Return(value) => {
                if let Some(dst) = dest {
                    stack
                        .last_mut()
                        .ok_or_else(|| invalid(span))?
                        .store(heap, dst, value, span)?;
                    break;
                } else {
                    return Ok(Some(value));
                }
            }
            Transfer::Raise(e) if stack.is_empty() => return Err(e),
            _ => (),
        }
    }
    Ok(None)
}
fn execute(
    context: &mut crate::stdlib::Context,
    heap: &mut Heap,
    code: &Code,
    span: Span,
    out: &mut impl Write,
    storage: (&mut Vec<Frame>, &mut usize),
    engine: &mut Engine,
) -> Result<Transfer> {
    let (stack, slots) = storage;
    loop {
        jobs::active(context, span)?;
        poll(heap, code, stack, span)?;

        let frame = stack.last_mut().ok_or_else(|| invalid(span))?;
        let f = &code[frame.function];
        let word = f.code.get(frame.pc).ok_or_else(|| invalid(span))?;
        frame.pc += 1;
        let get = |r: &Register| &frame.regs[r.0];
        match word {
            Word::Exit(End::Guard(g), _) => {
                frame.guards.push(Active {
                    region: g.clone(),
                    caught: None,
                    pending: None,
                });
                frame.pc = g.body;
            }
            Word::Exit(End::Resume, s) => {
                return frame
                    .guards
                    .pop()
                    .and_then(|a| a.pending)
                    .ok_or_else(|| invalid(*s))
            }
            Word::Exit(End::Jump(to), _) => return Ok(Transfer::Jump(*to)),
            Word::Exit(End::Branch(r, a, b), s) => {
                let V::Bool(test) = get(r) else {
                    return Err(invalid(*s));
                };
                return Ok(Transfer::Jump(if *test { *a } else { *b }));
            }
            Word::Exit(End::Return(r), _) => {
                return Ok(Transfer::Return(
                    r.as_ref().map(get).cloned().unwrap_or(V::Unit),
                ))
            }
            Word::Exec(ins) => {
                if let (Engine::Controller(source, port), Op::Call(target, args)) =
                    (&mut *engine, &ins.op)
                {
                    if code[*target].source == *source {
                        let [command, pc, arg] = args.as_slice() else {
                            return Err(invalid(span));
                        };
                        let value = port.invoke(get(command), get(pc), get(arg))?;
                        frame.store(heap, ins.dst, V::Number(N::Int(value.into())), span)?;
                        continue;
                    }
                }
                apply(context, heap, code, out, stack, slots, ins)?
            }
        }
    }
}
fn apply(
    context: &mut crate::stdlib::Context,
    heap: &mut Heap,
    code: &Code,
    out: &mut impl Write,
    stack: &mut Vec<Frame>,
    slots: &mut usize,
    ins: &crate::mir::Instruction,
) -> Result<()> {
    let depth = stack.len();
    let frame = stack.last_mut().ok_or_else(|| invalid(ins.span))?;
    let f = &code[frame.function];
    let get = |r: &Register| &frame.regs[r.0];
    let s = ins.span;
    let value = match &ins.op {
        Op::Spawn(target, closure, args, io) => {
            let env = closure.map(|r| get(&r).clone());
            let args = args.iter().map(get).collect::<Vec<_>>();
            jobs::spawn(context, code, heap, *target, (env.as_ref(), args), *io, s)?
        }
        Op::ParallelMap(target, list, cb) => {
            let values = (get(list).clone(), get(cb).clone());
            jobs::map(context, code, heap, *target, values, out, s)?
        }
        Op::Unary(op, r) if op == "await" || op == "cancel" || op == "sleep" => {
            let value = get(r).clone();
            jobs::unary(context, heap, &value, op, out, s)?
        }
        Op::Assert(r) => {
            if !matches!(get(r), V::Bool(true)) {
                return Err(Diagnostic::new(
                    s,
                    "E307",
                    "AssertionError: условие не выполнено",
                ));
            }
            V::Unit
        }
        Op::Caught => {
            let e = frame
                .guards
                .last()
                .and_then(|g| g.caught.as_ref())
                .ok_or_else(|| invalid(s))?;
            let Some(Node::Error(message)) = e.payload.and_then(|h| heap.get(h)) else {
                return Err(stale(s));
            };
            V::Str(message.clone())
        }
        Op::RangeTest(a, b, c) => {
            let (V::Number(N::Int(i)), V::Number(N::Int(stop)), V::Number(N::Int(step))) =
                (get(a), get(b), get(c))
            else {
                return Err(invalid(s));
            };
            V::Bool(match step.sign() {
                num_bigint::Sign::NoSign => {
                    return Err(Diagnostic::new(s, "E304", "ValueError: нулевой шаг range"))
                }
                num_bigint::Sign::Plus => i < stop,
                num_bigint::Sign::Minus => i > stop,
            })
        }
        Op::Native(op, args) => {
            context.call(*op, &args.iter().map(get).collect::<Vec<_>>(), heap, s)?
        }
        Op::Builtin(op, args) => {
            crate::collections::eval(heap, *op, &args.iter().map(get).collect::<Vec<_>>(), s)?
        }
        Op::New(c, base, fields) => {
            let mut data = vec![];
            if let Some(parent) = base {
                let V::Object(_, obj) = get(parent) else {
                    return Err(invalid(s));
                };
                let Some(Node::Fields(fields)) = heap.get(*obj) else {
                    return Err(stale(s));
                };
                data = fields.clone()
            }
            for (n, r) in fields {
                if !data.iter().any(|(key, _)| key == n) {
                    data.push((n.clone(), get(r).clone()))
                }
            }
            V::Object(*c, heap.alloc(Node::Fields(data)))
        }
        Op::Field(base, name) => {
            let V::Object(_, obj) = get(base) else {
                return Err(invalid(s));
            };
            let Some(Node::Fields(fields)) = heap.get(*obj) else {
                return Err(stale(s));
            };
            fields
                .iter()
                .find(|(k, _)| k == name)
                .ok_or_else(|| invalid(s))?
                .1
                .clone()
        }
        Op::Write(base, name, value) => {
            let V::Object(_, obj) = get(base) else {
                return Err(invalid(s));
            };
            let Some(Node::Fields(fields)) = heap.get_mut(*obj) else {
                return Err(stale(s));
            };
            fields
                .iter_mut()
                .find(|(k, _)| k == name)
                .ok_or_else(|| invalid(s))?
                .1 = get(value).clone();
            V::Unit
        }
        Op::Closure(f, slots) => {
            let mut env = Vec::with_capacity(slots.len());
            for r in slots {
                let current = &mut stack[depth - 1];
                let handle = *current
                    .cells
                    .entry(r.0)
                    .or_insert_with(|| heap.alloc(Node::Cell(current.regs[r.0].clone())));
                env.push(handle);
                // Даже частично созданное окружение уже достижимо через cells.
                poll(heap, code, stack, s)?;
            }
            let value = V::Closure(*f, heap.alloc(Node::Env(env)));
            stack[depth - 1].store(heap, ins.dst, value, s)?;
            return Ok(());
        }
        Op::Bind(r) => {
            let v = get(r).clone();
            frame.cells.remove(&ins.dst.0);
            v
        }
        Op::Constant(k) => f.constants[*k].clone(),
        Op::Copy(r) => get(r).clone(),
        Op::Unary(op, x) => match (op.as_str(), get(x)) {
            ("!", V::Bool(b)) | ("not", V::Bool(b)) => V::Bool(!b),
            ("+", v @ V::Number(_)) => v.clone(),
            ("-", V::Number(N::Int(n))) => V::Number(N::Int(-n)),
            ("-", V::Number(N::Float(n))) => V::Number(N::Float(-n)),
            _ => return Err(invalid(s)),
        },
        Op::Binary(a, op, b) => binary(heap, get(a), op, get(b), s)?,
        Op::Print(r) | Op::PrintInline(r) => {
            let text = crate::collections::render(heap, get(r), s)?;
            if matches!(ins.op, Op::Print(_)) {
                writeln!(out, "{text}")
            } else {
                out.write_all(text.as_bytes()).and_then(|_| out.flush())
            }
            .map_err(|_| Diagnostic::new(s, "E303", "ошибка записи stdout"))?;
            V::Unit
        }
        Op::Call(target, args) | Op::Invoke(target, _, args) => {
            let count = code[*target].registers.len();

            if *slots + count > 1_000_000 || depth >= 1024 {
                return Err(Diagnostic::new(s, "E302", "превышен предел стека VM"));
            }
            *slots += count;
            let mut regs = vec![V::Unit; count];
            for (slot, arg) in regs.iter_mut().zip(args) {
                *slot = get(arg).clone()
            }
            let mut cells = HashMap::new();
            let callee = &code[*target];
            if let Op::Invoke(_, r, _) = &ins.op {
                let V::Closure(f, env) = get(r) else {
                    return Err(invalid(s));
                };
                let Some(Node::Env(env)) = heap.get(*env) else {
                    return Err(stale(s));
                };
                if *f != callee.source || env.len() != callee.captures.len() {
                    return Err(invalid(s));
                }
                for (&slot, &h) in callee.captures.iter().zip(env) {
                    regs[slot] = cell(heap, h, s)?;
                    cells.insert(slot, h);
                }
            }
            stack.push(Frame {
                guards: vec![],
                cells,
                function: *target,
                pc: 0,
                regs,
                dest: Some(ins.dst),
            });
            return Ok(());
        }
    };
    frame.store(heap, ins.dst, value, s)?;
    Ok(())
}

// Как в REPL, начальный кадр получает уже заполненный локальный слот.
pub(crate) fn compiler_pass(heap: &mut Heap, code: &Code, input: V, span: Span) -> Result<V> {
    let mut locals = Locals::default();
    locals.values.push(input);
    drive(
        &mut crate::stdlib::Context::new(std::path::Path::new(".")),
        heap,
        code,
        span,
        &mut std::io::sink(),
        &mut locals,
        Engine::Bootstrap,
    )
}
