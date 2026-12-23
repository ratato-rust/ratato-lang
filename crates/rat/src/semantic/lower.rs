mod typing;
use super::*;
use crate::runtime::Builtin as B;
use hir::{Kind as K, Statement as S};
use mir::{BasicBlock, End, Function, Guard, Instruction, Op, Register as R};
use std::collections::HashMap;
use types::{Instance, Ty, Typed};
pub use typing::check;
static PASS: Pass = Pass(
    include_str!("../../../../compiler/mir.rat"),
    OnceLock::new(),
);

#[derive(Default)]
struct Input {
    rows: Vec<Row>,
    positions: Vec<(Span, usize)>,
    ids: HashMap<usize, usize>,
}
impl Input {
    fn pos(&mut self, span: Span, id: usize) -> usize {
        self.positions.push((span, id));
        self.positions.len() - 1
    }
    // Номера выражений локальны для специализации. Недостижимая ветвь
    // может не иметь типов, поэтому не требуем их при передаче тела.
    fn id(&self, id: usize) -> usize {
        self.ids.get(&id).copied().unwrap_or(NONE)
    }
    fn expression(&mut self, h: &hir::Hir<'_>, id: usize) -> usize {
        let e = &h.expressions[id];
        let pos = self.pos(e.span, id);
        let node = |tag| Row::new(tag, pos);
        let arg = |x: &usize| self.id(*x);
        let args = |xs: &[usize]| xs.iter().map(arg).collect();
        let row = match &e.kind {
            K::Native(op, xs) => node("Native").text(&format!("{op:?}")).kids(args(xs)),
            K::Builtin(op, xs) => node("Builtin").text(&format!("{op:?}")).kids(args(xs)),
            K::New(c, parent, fields) => node("New")
                .pair(*c, parent.as_ref().map(arg).unwrap_or(NONE))
                .kids(fields.iter().map(|x| arg(&x.1)).collect())
                .words(fields.iter().map(|x| x.0.clone()).collect()),
            K::Field(x, n) => node("Field").text(n).pair(arg(x), NONE),
            K::Write(x, n, y) => node("Write").text(n).pair(arg(x), arg(y)),
            K::Method(x, n, xs) => node("Method").text(n).pair(arg(x), NONE).kids(args(xs)),
            K::Closure(f, slots) => node("Closure")
                .pair(*f, NONE)
                .kids(slots.iter().map(|s| s.0).collect()),
            K::Invoke(x, xs) => node("Invoke").pair(arg(x), NONE).kids(args(xs)),
            K::Load(s) => node("Load").pair(s.0, NONE),
            K::Literal(v) => node("Literal").text(match v {
                V::Number(Number::Int(_)) => "Int",
                V::Number(Number::Float(_)) => "Float",
                V::Bool(_) => "Bool",
                V::Str(_) => "Str",
                V::None => "None",
                V::Unit => "Unit",
                V::Json(_) => "Json",
                _ => "Invalid",
            }),
            K::Unary(op, x) => node("Unary").text(op).pair(arg(x), NONE),
            K::Binary(x, op, y) => node("Binary").text(op).pair(arg(x), arg(y)),
            K::Print(x) => node("Print").pair(arg(x), NONE),
            K::PrintInline(x) => node("PrintInline").pair(arg(x), NONE),
            K::Call(f, xs) => node("Call")
                .pair(*f, h.matrix_methods.get(f).copied().unwrap_or(NONE))
                .kids(args(xs)),
        };
        self.rows.push(row);
        pos
    }
    fn expressions(&mut self, h: &hir::Hir<'_>, t: &Typed, inst: &Instance) {
        self.ids.clear();
        let offset = self.rows.len();
        let mut ids: Vec<_> = inst.expressions.keys().copied().collect();
        ids.sort_unstable();
        for (i, &id) in ids.iter().enumerate() {
            self.ids.insert(id, offset + 2 * i);
        }
        for id in ids {
            let pos = self.expression(h, id);
            let node = |tag| Row::new(tag, pos);
            let kind = match inst.expressions[&id] {
                Ty::Object(..) => "Object",
                Ty::List(_) => "List",
                Ty::Dict(_) => "Dict",
                Ty::Closure(..) => "Closure",
                _ => "Other",
            };
            let target = inst.calls.get(&id).copied().unwrap_or(NONE);
            let asynchronous =
                target != NONE && h.functions[t.instances[target].function].asynchronous;
            self.rows
                .push(node("Type").text(kind).pair(target, asynchronous as usize))
        }
    }
    fn body(&mut self, body: &[hir::Stmt]) -> usize {
        let mut kids = vec![];
        for s in body {
            let pos = self.pos(s.span, NONE);
            let node = |tag| Row::new(tag, pos);
            let row = match &s.kind {
                S::Assert(x) => node("Assert").pair(self.id(*x), NONE),
                S::Try(b, hs, c) => {
                    let mut ids = vec![];
                    for h in hs {
                        let row = node("Handler")
                            .text(&h.name)
                            .pair(h.slot.map(|s| s.0).unwrap_or(NONE), self.body(&h.body));
                        ids.push(push(&mut self.rows, row))
                    }
                    node("Try").pair(self.body(b), self.body(c)).kids(ids)
                }
                S::Break => node("Break"),
                S::Continue => node("Continue"),
                S::While(x, b) => node("While").pair(self.id(*x), self.body(b)),
                S::For(slot, xs, b) => node("For")
                    .pair(slot.0, self.body(b))
                    .kids(xs.iter().map(|x| self.id(*x)).collect()),
                S::Switch(x, arms) => {
                    let mut ids = vec![];
                    for (label, b) in arms {
                        let row = node("Arm")
                            .pair(label.map(|x| self.id(x)).unwrap_or(NONE), self.body(b));
                        ids.push(push(&mut self.rows, row))
                    }
                    node("Switch").pair(self.id(*x), NONE).kids(ids)
                }
                S::If(x, y, n) => node("If")
                    .pair(self.id(*x), NONE)
                    .kids(vec![self.body(y), self.body(n)]),
                S::Bind(s, x) => node("Bind").pair(s.0, self.id(*x)),
                S::Store(s, x) => node("Store").pair(s.0, self.id(*x)),
                S::Eval(x) => node("Eval").pair(self.id(*x), NONE),
                S::Return(x) => node("Return").pair(x.map(|x| self.id(x)).unwrap_or(NONE), NONE),
            };
            kids.push(push(&mut self.rows, row))
        }
        push(&mut self.rows, Row::new("Body", 0).kids(kids))
    }
}
fn end(row: Row) -> Result<End> {
    let xs = &row.kids;
    Ok(match row.text.as_str() {
        "Return" => End::Return(xs.first().copied().map(R)),
        "Jump" => End::Jump(xs[0]),
        "Branch" => End::Branch(R(xs[0]), xs[1], xs[2]),
        "Resume" => End::Resume,
        "Guard" => End::Guard(Guard {
            body: row.a,
            cleanup: opt(row.b),
            end: *xs.last().ok_or_else(invalid)?,
            handlers: row.words.into_iter().zip(xs.iter().copied()).collect(),
        }),
        _ => return Err(invalid()),
    })
}
fn operation(row: Row, h: &hir::Hir<'_>, id: usize, constants: &mut Vec<V>) -> Result<Op> {
    let mut args: Vec<_> = row.kids.into_iter().map(R).collect();
    let target = row.b;
    Ok(match row.tag.as_str() {
        "Literal" | "Zero" | "One" => {
            let value = if row.tag == "Literal" {
                let K::Literal(v) = &h.expressions[id].kind else {
                    return Err(invalid());
                };
                v.clone()
            } else {
                V::Number(Number::Int(i32::from(row.tag == "One").into()))
            };
            constants.push(value);
            Op::Constant(constants.len() - 1)
        }
        "Native" => {
            let K::Native(op, _) = h.expressions[id].kind else {
                return Err(invalid());
            };
            Op::Native(op, args)
        }
        "Builtin" => Op::Builtin(
            match row.text.as_str() {
                "List" => B::List,
                "Dict" => B::Dict,
                "Format" => B::Format,
                "Get" => B::Get,
                "Set" => B::Set,
                "Snapshot" => B::Snapshot,
                "Length" => B::Length,
                "Push" => B::Push,
                "Pop" => B::Pop,
                _ => return Err(invalid()),
            },
            args,
        ),
        "Call" | "Invoke" | "Async" | "Spawn" => {
            let closure = opt(args.pop().ok_or_else(invalid)?.0).map(R);
            match row.tag.as_str() {
                "Call" => Op::Call(target, args),
                "Invoke" => Op::Invoke(target, closure.ok_or_else(invalid)?, args),
                _ => Op::Spawn(target, closure, args, row.tag == "Async"),
            }
        }
        "ParallelMap" => Op::ParallelMap(target, args[0], args[1]),
        "New" => {
            let parent = if args.len() > row.words.len() {
                Some(args.remove(0))
            } else {
                None
            };
            Op::New(target, parent, row.words.into_iter().zip(args).collect())
        }
        "Closure" => Op::Closure(target, args),
        "Field" => Op::Field(args[0], row.text),
        "Write" => Op::Write(args[0], row.text, args[1]),
        "Unary" => Op::Unary(row.text, args[0]),
        "Binary" => Op::Binary(args[0], row.text, args[1]),
        "RangeTest" => Op::RangeTest(args[0], args[1], args[2]),
        "Print" => Op::Print(args[0]),
        "PrintInline" => Op::PrintInline(args[0]),
        "Assert" => Op::Assert(args[0]),
        "Copy" => Op::Copy(args[0]),
        "Bind" => Op::Bind(args[0]),
        "Caught" => Op::Caught,
        _ => return Err(invalid()),
    })
}
pub fn lower(h: &hir::Hir<'_>, t: &Typed) -> Result<mir::Mir> {
    let mut input = Input::default();
    let mut functions = vec![];
    for inst in &t.instances {
        let f = &h.functions[inst.function];
        input.expressions(h, t, inst);
        let row = Row::new("Function", input.pos(f.span, NONE))
            .pair(inst.locals.len(), input.body(&f.body));
        functions.push(push(&mut input.rows, row))
    }
    input.rows.push(Row::new("Module", 0).kids(functions));
    let mut result = mir::Mir::new();
    for row in PASS.run(input.rows)? {
        let (span, id) = input.positions[row.pos];
        if row.tag == "Function" {
            let inst = &t.instances[result.len()];
            let src = &h.functions[inst.function];
            result.push(Function {
                source: inst.function,
                params: src.params,
                captures: src.captures.iter().map(|s| s.0).collect(),
                registers: inst.locals.clone(),
                constants: vec![],
                code: vec![],
            });
            continue;
        }
        let index = result.len() - 1;
        let f = result.last_mut().ok_or_else(invalid)?;
        match row.tag.as_str() {
            "Block" => f.code.push(BasicBlock {
                body: vec![],
                end: end(row)?,
                span,
            }),
            "Register" => {
                let ty = match row.text.as_str() {
                    "Value" => t.instances[index].expressions[&id].clone(),
                    "Element" => {
                        let Ty::List(elem) = &t.instances[index].expressions[&id] else {
                            return Err(invalid());
                        };
                        *elem.clone()
                    }
                    "Bool" => Ty::Bool,
                    "Int" => Ty::Int,
                    "Unit" => Ty::Unit,
                    "Str" => Ty::Str,
                    _ => return Err(invalid()),
                };
                f.registers.push(ty)
            }
            _ => {
                let dst = R(row.a);
                let op = operation(row, h, id, &mut f.constants)?;
                f.code
                    .last_mut()
                    .ok_or_else(invalid)?
                    .body
                    .push(Instruction { dst, op, span })
            }
        }
    }
    Ok(result)
}
