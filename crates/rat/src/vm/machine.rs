//! Мост между runtime/vm.rat и хранилищем значений программы.
//! Код контроллера и пользовательская программа выполняются в разных кучах.
use super::*;
use crate::{semantic::Row, stdlib::Context};
use num_traits::ToPrimitive;
use std::sync::OnceLock;

pub(super) trait Port {
    fn invoke(&mut self, command: &V, pc: &V, arg: &V) -> Result<i64>;
}

// Адреса остаются индексами исходного байткода. Участок обычных операций
// заканчивается перед вызовом, развилкой или выходом из блока.
fn describe(code: &Code, entry: usize, heap: &mut Heap) -> V {
    let mut table = vec![];
    for f in code {
        let mut row = Row::new("Function", f.registers.len()).pair(0, entry);
        let mut run_start = 0;
        for (pc, word) in f.code.iter().enumerate() {
            let (tag, a, b) = match word {
                Word::Exec(ins) => match &ins.op {
                    Op::Call(to, _) | Op::Invoke(to, ..) => ("Call", *to, 0),
                    _ => {
                        if run_start == pc {
                            row.kids.extend([1, 0])
                        } else {
                            row.kids[run_start * 2] += 1;
                            row.kids.extend([0, 0]);
                        }
                        row.words.push("Run".into());
                        continue;
                    }
                },
                Word::Exit(end, _) => match end {
                    End::Jump(t) => ("Jump", *t, 0),
                    End::Branch(_, yes, no) => ("Branch", *yes, *no),
                    End::Guard(g) => ("Guard", g.body, 0),
                    End::Resume => ("Resume", 0, 0),
                    End::Return(_) => ("Return", 0, 0),
                },
            };
            run_start = pc + 1;
            row.words.push(tag.into());
            row.kids.extend([a, b]);
        }
        table.push(row.encode(heap));
    }
    V::List(heap.alloc(Node::List(table)))
}

struct Guest<'a, 'ctx, W> {
    context: &'a mut Context<'ctx>,
    heap: &'a mut Heap,
    code: &'a Code,
    out: &'a mut W,
    span: Span,
    stack: Vec<Frame>,
    slots: usize,
    locals: &'a mut Locals,
    result: Option<Result<V>>,
}

pub(super) fn run(
    context: &mut Context,
    heap: &mut Heap,
    code: &Code,
    span: Span,
    out: &mut impl Write,
    locals: &mut Locals,
    stack: Vec<Frame>,
) -> Result<V> {
    static VM: OnceLock<(Code, usize)> = OnceLock::new();
    if VM.get().is_none() {
        let _ = VM.set(crate::semantic::controller()?);
    }
    let (controller, source) = VM.get().ok_or_else(|| invalid(span))?;
    let mut control = Heap::default();
    let mut input = Locals::default();
    input
        .values
        .push(describe(code, stack[0].function, &mut control));
    let slots = stack[0].regs.len();
    let mut guest = Guest {
        context,
        heap,
        code,
        out,
        span,
        stack,
        slots,
        locals,
        result: None,
    };
    drive(
        &mut Context::new(std::path::Path::new(".")),
        &mut control,
        controller,
        span,
        &mut std::io::sink(),
        &mut input,
        Engine::Controller(*source, &mut guest),
    )
    .map_err(|_| invalid(span))?;
    guest.result.ok_or_else(|| invalid(span))?
}

enum Step {
    Done(i64),
    Route(Transfer),
}
impl<W: Write> Guest<'_, '_, W> {
    fn step(&mut self, cmd: &str, pc: usize, arg: usize) -> Result<Step> {
        let span = self.span;
        let frame = self.stack.last_mut().ok_or_else(|| invalid(span))?;
        let f = &self.code[frame.function];
        match cmd {
            "Depth" => return Ok(Step::Done(self.stack.len() as i64)),
            "Position" => return Ok(Step::Done(frame.pc as i64)),
            _ => {}
        }
        if frame.pc != pc {
            return Err(invalid(span));
        }
        let word = f.code.get(pc).ok_or_else(|| invalid(span))?;
        if cmd == "Test" {
            let Word::Exit(End::Branch(r, ..), s) = word else {
                return Err(invalid(span));
            };
            let V::Bool(value) = frame.regs[r.0] else {
                return Err(invalid(*s));
            };
            return Ok(Step::Done(value as i64));
        }
        if cmd == "Run" {
            if arg == 0 || arg > f.code.len() - pc {
                return Err(invalid(span));
            }
            for word in &f.code[pc..pc + arg] {
                jobs::active(self.context, span)?;
                poll(self.heap, self.code, &self.stack, span)?;
                let Word::Exec(ins) = word else {
                    return Err(invalid(span));
                };
                if matches!(ins.op, Op::Call(..) | Op::Invoke(..)) {
                    return Err(invalid(span));
                }
                self.stack.last_mut().unwrap().pc += 1;
                apply(
                    self.context,
                    self.heap,
                    self.code,
                    self.out,
                    &mut self.stack,
                    &mut self.slots,
                    ins,
                )?;
            }
            return Ok(Step::Done(0));
        }
        jobs::active(self.context, span)?;
        poll(self.heap, self.code, &self.stack, span)?;
        let frame = self.stack.last_mut().unwrap();
        frame.pc += 1;
        match (cmd, word) {
            ("Enter", Word::Exec(ins)) if matches!(ins.op,Op::Call(t,_)|Op::Invoke(t,..) if t==arg) =>
            {
                apply(
                    self.context,
                    self.heap,
                    self.code,
                    self.out,
                    &mut self.stack,
                    &mut self.slots,
                    ins,
                )?;
                Ok(Step::Done(0))
            }
            ("Overflow", Word::Exec(ins)) => Err(Diagnostic::new(
                ins.span,
                "E302",
                "превышен предел стека VM",
            )),
            ("Guard", Word::Exit(End::Guard(g), _)) => {
                frame.guards.push(Active {
                    region: g.clone(),
                    caught: None,
                    pending: None,
                });
                frame.pc = g.body;
                Ok(Step::Done(0))
            }
            ("Resume", Word::Exit(End::Resume, s)) => frame
                .guards
                .pop()
                .and_then(|a| a.pending)
                .map(Step::Route)
                .ok_or_else(|| invalid(*s)),
            ("Jump", Word::Exit(End::Jump(t), _)) if arg == *t => {
                Ok(Step::Route(Transfer::Jump(arg)))
            }
            ("Jump", Word::Exit(End::Branch(_, x, y), _)) if arg == *x || arg == *y => {
                Ok(Step::Route(Transfer::Jump(arg)))
            }
            ("Return", Word::Exit(End::Return(r), _)) => Ok(Step::Route(Transfer::Return(
                r.map(|r| frame.regs[r.0].clone()).unwrap_or(V::Unit),
            ))),
            _ => Err(invalid(span)),
        }
    }
}
impl<W: Write> Port for Guest<'_, '_, W> {
    fn invoke(&mut self, command: &V, pc: &V, arg: &V) -> Result<i64> {
        let (V::Str(cmd), V::Number(N::Int(pc)), V::Number(N::Int(arg))) = (command, pc, arg)
        else {
            return Err(invalid(self.span));
        };
        let pc = pc.to_usize().ok_or_else(|| invalid(self.span))?;
        let arg = arg.to_usize().ok_or_else(|| invalid(self.span))?;
        let depth = self.stack.len();
        let action = match self.step(cmd, pc, arg) {
            Ok(Step::Done(status)) => return Ok(status),
            Ok(Step::Route(t)) => Ok(t),
            Err(e) => Err(e),
        };
        match transfer(
            action,
            self.heap,
            self.code,
            self.span,
            &mut self.stack,
            &mut self.slots,
            self.locals,
        ) {
            Ok(None) => {
                let normal = match cmd.as_str() {
                    "Return" => self.stack.len() + 1 == depth,
                    "Jump" => {
                        self.stack.len() == depth && self.stack.last().is_some_and(|f| f.pc == arg)
                    }
                    _ => false,
                };
                Ok(if normal { 0 } else { -2 })
            }
            Ok(Some(v)) => {
                self.result = Some(Ok(v));
                Ok(-1)
            }
            Err(e) => {
                self.result = Some(Err(e));
                Ok(-1)
            }
        }
    }
}
