use crate::{
    ast::Id,
    hir::{Hir, Kind, Statement, Stmt},
    source::Span,
    types::{Instance, Ty, Typed},
};
use rat::runtime::{Builtin, Value};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "aot", derive(serde::Serialize, serde::Deserialize))]
pub struct Register(pub usize);
#[derive(Debug, Clone)]
pub enum Op {
    Spawn(usize, Option<Register>, Vec<Register>, bool),
    ParallelMap(usize, Register, Register),
    Assert(Register),
    Caught,
    New(usize, Option<Register>, Vec<(String, Register)>),
    Field(Register, String),
    Write(Register, String, Register),
    Closure(usize, Vec<Register>),
    Invoke(usize, Register, Vec<Register>),
    Bind(Register),
    Native(crate::stdlib::Native, Vec<Register>),
    Builtin(rat::runtime::Builtin, Vec<Register>),
    RangeTest(Register, Register, Register),
    Constant(usize),
    Copy(Register),
    Unary(String, Register),
    Binary(Register, String, Register),
    Print(Register),
    PrintInline(Register),
    Call(usize, Vec<Register>),
}
#[derive(Debug, Clone)]
pub struct Instruction {
    pub dst: Register,
    pub op: Op,
    pub span: Span,
}
#[derive(Debug, Clone)]
pub enum End {
    Guard(Guard),
    Resume,
    Return(Option<Register>),
    Jump(usize),
    Branch(Register, usize, usize),
}
#[derive(Debug, Clone)]
pub struct BasicBlock {
    pub body: Vec<Instruction>,
    pub end: End,
    pub span: Span,
}
#[derive(Debug, Clone)]
pub struct Function<B> {
    pub source: usize,
    pub captures: Vec<usize>,
    pub params: usize,
    pub registers: Vec<Ty>,
    pub constants: Vec<Value>,
    pub code: B,
}
pub type Mir = Vec<Function<Vec<BasicBlock>>>;
struct Builder<'a> {
    breaks: Vec<Vec<usize>>,
    loops: Vec<usize>,
    h: &'a Hir<'a>,
    inst: &'a Instance,
    typed: &'a Typed,
    f: Function<Vec<BasicBlock>>,
}
pub fn lower(h: &Hir<'_>, typed: &Typed) -> Mir {
    typed
        .instances
        .iter()
        .map(|inst| {
            let src = &h.functions[inst.function];
            let mut b = Builder {
                breaks: vec![],
                loops: vec![],
                h,
                inst,
                typed,
                f: Function {
                    source: inst.function,
                    captures: src.captures.iter().map(|s| s.0).collect(),
                    params: src.params,
                    registers: inst.locals.clone(),
                    constants: vec![],
                    code: vec![],
                },
            };
            b.start(src.span);
            b.body(&src.body);
            b.f
        })
        .collect()
}
impl Builder<'_> {
    fn start(&mut self, span: Span) -> usize {
        let index = self.f.code.len();
        self.f.code.push(BasicBlock {
            body: vec![],
            end: End::Return(None),
            span,
        });
        index
    }
    fn current(&self) -> usize {
        self.f.code.len() - 1
    }
    fn end(&mut self, index: usize, end: End, span: Span) {
        let b = &mut self.f.code[index];
        b.end = end;
        b.span = span
    }
    fn emit(&mut self, dst: Register, op: Op, span: Span) {
        let i = self.current();
        self.f.code[i].body.push(Instruction { dst, op, span })
    }
    fn expr(&mut self, id: Id) -> Register {
        let e = &self.h.expressions[id];
        let span = e.span;
        let op = match &e.kind {
            Kind::Builtin(Builtin::Format, args) => {
                // Следующая подстановка может изменить уже выведенную коллекцию.
                let mut parts = Vec::with_capacity(args.len());
                for id in args {
                    let value = self.expr(*id);
                    if matches!(self.inst.expressions[id], Ty::List(_) | Ty::Dict(_)) {
                        let text = self.scratch(Ty::Str);
                        self.emit(
                            text,
                            Op::Builtin(Builtin::Format, vec![value]),
                            self.h.expressions[*id].span,
                        );
                        parts.push(text)
                    } else {
                        parts.push(value)
                    }
                }
                Op::Builtin(Builtin::Format, parts)
            }
            Kind::Native(op, args) => Op::Native(*op, args.iter().map(|x| self.expr(*x)).collect()),
            Kind::Builtin(op, args) => {
                Op::Builtin(*op, args.iter().map(|x| self.expr(*x)).collect())
            }
            Kind::Load(slot) => Op::Copy(Register(slot.0)),
            Kind::New(c, parent, fields) => Op::New(
                *c,
                parent.map(|x| self.expr(x)),
                fields
                    .iter()
                    .map(|(n, x)| (n.clone(), self.expr(*x)))
                    .collect(),
            ),
            Kind::Field(base, name)
                if (name == "length" || name == "Lentgh")
                    && !matches!(self.inst.expressions[base], Ty::Object(..)) =>
            {
                Op::Builtin(Builtin::Length, vec![self.expr(*base)])
            }
            Kind::Field(base, name) => Op::Field(self.expr(*base), name.clone()),
            Kind::Write(base, name, value) => {
                Op::Write(self.expr(*base), name.clone(), self.expr(*value))
            }
            Kind::Closure(f, slots) => {
                Op::Closure(*f, slots.iter().map(|s| Register(s.0)).collect())
            }
            Kind::Invoke(func, args) => {
                let closure = self.expr(*func);
                let regs = args.iter().map(|x| self.expr(*x)).collect();
                self.call(id, Some(closure), regs)
            }
            Kind::Method(base, name, args) => {
                let receiver = self.expr(*base);
                let values: Vec<_> = args.iter().map(|x| self.expr(*x)).collect();
                if let Ty::List(elem) = &self.inst.expressions[base] {
                    if name == "#parallel" {
                        let dst = self.temp(id);
                        self.emit(
                            dst,
                            Op::ParallelMap(self.inst.calls[&id], receiver, values[0]),
                            span,
                        );
                        return dst;
                    }
                    if matches!(name.as_str(), "pop" | "push") {
                        let mut regs = vec![receiver];
                        regs.extend(values);
                        let dst = self.temp(id);
                        self.emit(
                            dst,
                            Op::Builtin(
                                if name == "pop" {
                                    Builtin::Pop
                                } else {
                                    Builtin::Push
                                },
                                regs,
                            ),
                            span,
                        );
                        return dst;
                    }
                    return self.transform(id, name, receiver, args, values, *elem.clone());
                }
                let mut params = vec![receiver];
                params.extend(values);
                self.call(id, None, params)
            }
            Kind::Literal(value) => {
                let k = self.f.constants.len();
                self.f.constants.push(value.clone());
                Op::Constant(k)
            }
            Kind::Print(x) => Op::Print(self.expr(*x)),
            Kind::PrintInline(x) => Op::PrintInline(self.expr(*x)),
            Kind::Unary("parallel", x) => {
                let (closure, args) = match &self.h.expressions[*x].kind {
                    Kind::Call(_, args) => (None, args),
                    Kind::Invoke(func, args) => (Some(self.expr(*func)), args),
                    _ => unreachable!("checked parallel call"),
                };
                Op::Spawn(
                    self.inst.calls[x],
                    closure,
                    args.iter().map(|x| self.expr(*x)).collect(),
                    false,
                )
            }
            Kind::Unary(op, x) => Op::Unary((*op).into(), self.expr(*x)),
            Kind::Binary(l, op, r) if matches!(*op, "and" | "or" | "&&" | "||") => {
                let left = self.expr(*l);
                let dst = self.temp(id);
                self.emit(dst, Op::Copy(left), span);
                let test = self.current();
                let rhs = self.start(span);
                let right = self.expr(*r);
                self.emit(dst, Op::Copy(right), span);
                let last = self.current();
                let join = self.start(span);
                self.end(last, End::Jump(join), span);
                let (yes, no) = if matches!(*op, "and" | "&&") {
                    (rhs, join)
                } else {
                    (join, rhs)
                };
                self.end(test, End::Branch(left, yes, no), span);
                return dst;
            }
            Kind::Binary(l, op, r) => Op::Binary(self.expr(*l), (*op).into(), self.expr(*r)),
            Kind::Call(_, args) => {
                let regs = args.iter().map(|a| self.expr(*a)).collect();
                self.call(id, None, regs)
            }
        };
        let dst = self.temp(id);
        self.emit(dst, op, span);
        dst
    }
    fn call(&self, id: Id, closure: Option<Register>, args: Vec<Register>) -> Op {
        let target = self.inst.calls[&id];
        if self.h.functions[self.typed.instances[target].function].asynchronous {
            Op::Spawn(target, closure, args, true)
        } else if let Some(r) = closure {
            Op::Invoke(target, r, args)
        } else {
            Op::Call(target, args)
        }
    }
    fn temp(&mut self, id: Id) -> Register {
        let r = Register(self.f.registers.len());
        self.f.registers.push(self.inst.expressions[&id].clone());
        r
    }
    // Разворачиваем методы списка в обычный цикл MIR. Аргументы уже вычислены слева направо.
    fn transform(
        &mut self,
        id: Id,
        name: &str,
        receiver: Register,
        args: &[Id],
        values: Vec<Register>,
        elem: Ty,
    ) -> Register {
        let span = self.h.expressions[id].span;
        let reduce = name == "reduce";
        let cb = usize::from(reduce && !matches!(self.inst.expressions[&args[0]], Ty::Closure(..)));
        let callback = values[cb];
        let result = self.temp(id);
        let initial = if reduce {
            Op::Copy(values[1 - cb])
        } else {
            Op::Builtin(Builtin::List, vec![])
        };
        self.emit(result, initial, span);
        let seq = self.scratch(Ty::List(Box::new(elem.clone())));
        self.emit(seq, Op::Builtin(Builtin::Snapshot, vec![receiver]), span);
        let limit = self.scratch(Ty::Int);
        self.emit(limit, Op::Builtin(Builtin::Length, vec![seq]), span);
        let mut integer = |n: i32| {
            let dst = self.scratch(Ty::Int);
            let k = self.f.constants.len();
            self.f
                .constants
                .push(Value::Number(rat::runtime::Number::Int(n.into())));
            self.emit(dst, Op::Constant(k), span);
            dst
        };
        let cursor = integer(0);
        let one = integer(1);
        let from = self.current();
        let head = self.start(span);
        self.end(from, End::Jump(head), span);
        let test = self.scratch(Ty::Bool);
        self.emit(test, Op::RangeTest(cursor, limit, one), span);
        let body = self.start(span);
        let item = self.scratch(elem);
        self.emit(item, Op::Builtin(Builtin::Get, vec![seq, cursor]), span);
        self.emit(cursor, Op::Binary(cursor, "+".into(), one), span);
        let params = if reduce {
            vec![result, item]
        } else {
            vec![item]
        };
        let output = match (name, &self.inst.expressions[&id]) {
            ("filter", _) => self.scratch(Ty::Bool),
            ("map", Ty::List(t)) => self.scratch(*t.clone()),
            _ => result,
        };
        self.emit(
            output,
            Op::Invoke(self.inst.calls[&id], callback, params),
            span,
        );
        if !reduce {
            let value = if name == "filter" {
                let keep = self.start(span);
                self.end(body, End::Branch(output, keep, head), span);
                item
            } else {
                output
            };
            let unit = self.scratch(Ty::Unit);
            self.emit(unit, Op::Builtin(Builtin::Push, vec![result, value]), span);
        }
        self.end(self.current(), End::Jump(head), span);
        let exit = self.start(span);
        self.end(head, End::Branch(test, body, exit), span);
        result
    }
    fn scratch(&mut self, ty: Ty) -> Register {
        let r = Register(self.f.registers.len());
        self.f.registers.push(ty);
        r
    }
    fn snapshot(&mut self, id: Id, span: Span) -> Register {
        let src = self.expr(id);
        let dst = self.temp(id);
        self.emit(dst, Op::Copy(src), span);
        dst
    }
    fn loop_body(
        &mut self,
        head: usize,
        test: Register,
        body: &[Stmt],
        range: Option<(Register, Register, Register)>,
        span: Span,
    ) {
        let from = self.current();
        let yes = self.start(span);
        if let Some((slot, cursor, step)) = range {
            // Отдельный курсор: изменение переменной внутри тела не меняет последовательность.
            self.emit(slot, Op::Bind(cursor), span);
            self.emit(cursor, Op::Binary(cursor, "+".into(), step), span);
        }
        self.loops.push(head);
        self.breaks.push(vec![]);
        if !self.body(body) {
            self.end(self.current(), End::Jump(head), span)
        }
        self.loops.pop();
        let exit = self.start(span);
        self.end(from, End::Branch(test, yes, exit), span);
        self.patch_breaks(exit, span)
    }
    fn patch_breaks(&mut self, exit: usize, span: Span) {
        for pc in self.breaks.pop().unwrap_or_default() {
            self.end(pc, End::Jump(exit), span)
        }
    }
    fn switch(&mut self, x: Id, arms: &[(Option<Id>, Vec<Stmt>)], span: Span) -> bool {
        let key = self.snapshot(x, span);
        if arms.is_empty() {
            return false;
        }
        // Сначала цепочка сравнений, затем тела веток. Переход между телами обходит сравнения.
        let mut tests = vec![];
        for (label, _) in arms {
            if let Some(id) = label {
                if !tests.is_empty() {
                    self.start(span);
                }
                let value = self.expr(*id);
                let eq = self.scratch(Ty::Bool);
                self.emit(eq, Op::Binary(key, "==".into(), value), span);
                tests.push((self.current(), eq));
            }
        }
        let source = self.current();
        let mut entries = vec![];
        let mut fall = None;
        self.breaks.push(vec![]);
        for (_, body) in arms {
            let entry = self.start(span);
            entries.push(entry);
            if let Some(pc) = fall {
                self.end(pc, End::Jump(entry), span)
            }
            fall = if self.body(body) {
                None
            } else {
                Some(self.current())
            };
        }
        let default = entries.get(tests.len()).copied();
        let done =
            default.is_some() && fall.is_none() && self.breaks.last().is_some_and(Vec::is_empty);
        let exit = if done {
            self.current()
        } else {
            self.start(span)
        };
        if let Some(pc) = fall {
            self.end(pc, End::Jump(exit), span)
        }
        self.patch_breaks(exit, span);
        if tests.is_empty() {
            self.end(source, End::Jump(entries[0]), span)
        }
        for (i, (pc, eq)) in tests.iter().copied().enumerate() {
            let miss = if i + 1 < tests.len() {
                pc + 1
            } else {
                default.unwrap_or(exit)
            };
            self.end(pc, End::Branch(eq, entries[i], miss), span)
        }
        done
    }
    // true означает, что текущий путь завершён явным переходом.
    fn body(&mut self, body: &[Stmt]) -> bool {
        for s in body {
            match &s.kind {
                Statement::Assert(x) => {
                    let r = self.expr(*x);
                    let dst = self.scratch(Ty::Unit);
                    self.emit(dst, Op::Assert(r), s.span)
                }
                Statement::Try(block, catches, cleanup) => {
                    let entry = self.current();
                    let body = self.start(s.span);
                    let mut exits = vec![];
                    if !self.body(block) {
                        exits.push(self.current())
                    }
                    let mut handlers = vec![];
                    for h in catches {
                        let target = self.start(s.span);
                        handlers.push((h.name.clone(), target));
                        if let Some(slot) = h.slot {
                            self.emit(Register(slot.0), Op::Caught, s.span)
                        }
                        if !self.body(&h.body) {
                            exits.push(self.current())
                        }
                    }
                    let cleanup = if cleanup.is_empty() {
                        None
                    } else {
                        let start = self.start(s.span);
                        self.body(cleanup);
                        self.end(self.current(), End::Resume, s.span);
                        Some(start)
                    };
                    let end = self.f.code.len();
                    self.end(
                        entry,
                        End::Guard(Guard {
                            body,
                            handlers,
                            cleanup,
                            end,
                        }),
                        s.span,
                    );
                    if exits.is_empty() {
                        return true;
                    }
                    self.start(s.span);
                    for pc in exits {
                        self.end(pc, End::Jump(end), s.span)
                    }
                }
                Statement::Break => {
                    let pc = self.current();
                    if let Some(list) = self.breaks.last_mut() {
                        list.push(pc)
                    }
                    return true;
                }
                Statement::Continue => {
                    if let Some(&head) = self.loops.last() {
                        self.end(self.current(), End::Jump(head), s.span)
                    }
                    return true;
                }
                Statement::While(x, body) => {
                    let from = self.current();
                    let head = self.start(s.span);
                    self.end(from, End::Jump(head), s.span);
                    let test = self.expr(*x);
                    self.loop_body(head, test, body, None, s.span)
                }
                Statement::For(slot, [a, b, c], body) => {
                    let cursor = self.snapshot(*a, s.span);
                    let stop = self.snapshot(*b, s.span);
                    let step = self.snapshot(*c, s.span);
                    let from = self.current();
                    let head = self.start(s.span);
                    self.end(from, End::Jump(head), s.span);
                    let test = self.scratch(Ty::Bool);
                    self.emit(test, Op::RangeTest(cursor, stop, step), s.span);
                    self.loop_body(
                        head,
                        test,
                        body,
                        Some((Register(slot.0), cursor, step)),
                        s.span,
                    )
                }
                Statement::Switch(x, arms) => {
                    if self.switch(*x, arms, s.span) {
                        return true;
                    }
                }
                Statement::Bind(slot, x) => {
                    let v = self.expr(*x);
                    self.emit(Register(slot.0), Op::Bind(v), s.span)
                }
                Statement::Store(slot, x) => {
                    let v = self.expr(*x);
                    self.emit(Register(slot.0), Op::Copy(v), s.span)
                }
                Statement::Eval(x) => {
                    self.expr(*x);
                }
                Statement::Return(x) => {
                    let v = x.map(|id| self.expr(id));
                    self.end(self.current(), End::Return(v), s.span);
                    return true;
                }
                Statement::If(x, a, b) => {
                    let test = self.expr(*x);
                    let from = self.current();
                    let yes = self.start(s.span);
                    let ret_a = self.body(a);
                    let last_a = self.current();
                    let no = self.start(s.span);
                    self.end(from, End::Branch(test, yes, no), s.span);
                    let ret_b = self.body(b);
                    let last_b = self.current();
                    if ret_a && ret_b {
                        return true;
                    }
                    let join = self.start(s.span);
                    if !ret_a {
                        self.end(last_a, End::Jump(join), s.span)
                    }
                    if !ret_b {
                        self.end(last_b, End::Jump(join), s.span)
                    }
                }
            }
        }
        false
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "aot", derive(serde::Serialize, serde::Deserialize))]
pub struct Guard {
    pub body: usize,
    pub handlers: Vec<(String, usize)>,
    pub cleanup: Option<usize>,
    pub end: usize,
}
