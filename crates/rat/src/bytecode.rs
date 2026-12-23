use crate::types::Ty;
use crate::{diagnostic::Diagnostic, mir::*, source::Span};
use rat::runtime::{Number, Value};
use std::collections::HashMap;
#[derive(Debug, Clone)]
pub enum Word {
    Exec(Instruction),
    Exit(End, Span),
}
pub type Code = Vec<Function<Vec<Word>>>;
type Result<T> = std::result::Result<T, Diagnostic>;
pub fn invalid(span: Span) -> Diagnostic {
    Diagnostic::new(span, "E400", "некорректный модуль MIR или байткод")
}
struct View<'a> {
    body: Vec<&'a Instruction>,
    end: &'a End,
    span: Span,
}
struct Verifier<'a> {
    blocks: HashMap<usize, View<'a>>,
    pending: Vec<usize>,
    params: &'a [usize],
    regs: &'a [Ty],
    constants: &'a [Value],
    incoming: HashMap<usize, Vec<bool>>,
}
impl<'a> Verifier<'a> {
    fn new<B>(params: &'a [usize], f: &'a Function<B>, span: Span) -> Result<Self> {
        let regs = f.registers.len();
        if f.params > regs {
            return Err(invalid(span));
        }
        let mut init = vec![false; regs];
        init[..f.params].fill(true);
        for slot in &f.captures {
            if *slot >= regs || init[*slot] {
                return Err(invalid(span));
            }
            init[*slot] = true
        }
        Ok(Self {
            blocks: HashMap::new(),
            pending: vec![0],
            params,
            regs: &f.registers,
            constants: &f.constants,
            incoming: HashMap::from([(0, init)]),
        })
    }
    fn block(
        &mut self,
        pc: usize,
        body: impl Iterator<Item = &'a Instruction>,
        end: &'a End,
        span: Span,
    ) {
        self.blocks.insert(
            pc,
            View {
                body: body.collect(),
                end,
                span,
            },
        );
    }
    fn finish(mut self, span: Span, limit: usize) -> Result<()> {
        while let Some(pc) = self.pending.pop() {
            let view = self.blocks.get(&pc).ok_or_else(|| invalid(span))?;
            let span = view.span;
            let mut init = self.incoming[&pc].clone();
            for ins in &view.body {
                let err = || invalid(ins.span);
                let read = |r: &Register| {
                    if init.get(r.0) == Some(&true) {
                        Ok(())
                    } else {
                        Err(err())
                    }
                };
                let dst = self.regs.get(ins.dst.0).ok_or_else(err)?;
                match &ins.op {
                    Op::Caught => {
                        if *dst != Ty::Str {
                            return Err(err());
                        }
                    }
                    Op::Assert(r) => {
                        read(r)?;
                        if self.regs[r.0] != Ty::Bool {
                            return Err(err());
                        }
                    }
                    Op::RangeTest(a, b, c) => {
                        read(a)?;
                        read(b)?;
                        read(c)?;
                        if *dst != Ty::Bool {
                            return Err(err());
                        }
                    }
                    Op::Native(op, args) => {
                        if !op.accepts(args.len()) {
                            return Err(err());
                        }
                        for r in args {
                            read(r)?
                        }
                    }
                    Op::Builtin(op, args) => {
                        if !op.accepts(args.len()) {
                            return Err(err());
                        }
                        for r in args {
                            read(r)?
                        }
                    }
                    Op::Constant(n) => {
                        let value = self.constants.get(*n).ok_or_else(err)?;
                        if !matches!(
                            (value, dst),
                            (Value::Number(Number::Int(_)), Ty::Int)
                                | (Value::Number(Number::Float(_)), Ty::Float)
                                | (Value::Str(_), Ty::Str)
                                | (Value::Bool(_), Ty::Bool)
                                | (Value::None, Ty::Optional(_))
                                | (Value::Unit, Ty::Unit)
                        ) {
                            return Err(err());
                        }
                    }
                    Op::New(_, parent, fields) => {
                        if let Some(r) = parent {
                            read(r)?
                        }
                        for (_, r) in fields {
                            read(r)?
                        }
                    }
                    Op::Closure(_, env) => {
                        for r in env {
                            read(r)?
                        }
                    }
                    Op::Write(obj, _, value) => {
                        read(obj)?;
                        read(value)?
                    }
                    Op::Bind(x) | Op::Field(x, _) | Op::Copy(x) => read(x)?,
                    Op::Print(x) | Op::PrintInline(x) => {
                        read(x)?;
                        if *dst != Ty::Unit {
                            return Err(err());
                        }
                    }
                    Op::Unary(op, x) => {
                        read(x)?;
                        if !matches!(
                            op.as_str(),
                            "!" | "not" | "+" | "-" | "sleep" | "await" | "cancel"
                        ) {
                            return Err(err());
                        }
                    }
                    Op::Binary(x, op, y) => {
                        if rat::runtime::Op::parse(op).is_none()
                            && !matches!(op.as_str(), "==" | "!=" | "<" | ">" | "<=" | ">=")
                        {
                            return Err(err());
                        }
                        read(x)?;
                        read(y)?
                    }
                    Op::ParallelMap(f, list, closure) => {
                        read(list)?;
                        read(closure)?;
                        if self.params.get(*f) != Some(&1) || !matches!(dst, Ty::List(_)) {
                            return Err(err());
                        }
                    }
                    Op::Call(f, args) | Op::Invoke(f, _, args) | Op::Spawn(f, _, args, _) => {
                        if let Op::Spawn(_, closure, _, _) = &ins.op {
                            if !matches!(dst, Ty::Task(_)) {
                                return Err(err());
                            }
                            if let Some(r) = closure {
                                read(r)?
                            }
                        }
                        if let Op::Invoke(_, r, _) = &ins.op {
                            read(r)?
                        }
                        if self.params.get(*f) != Some(&args.len()) {
                            return Err(err());
                        }
                        for a in args {
                            read(a)?
                        }
                    }
                }

                init[ins.dst.0] = true
            }
            // Повторно проверяем блок, если новый путь уменьшил набор определённых регистров.
            let mut edge = |target: usize| -> Result<()> {
                if !self.blocks.contains_key(&target) {
                    return Err(invalid(span));
                }
                if let Some(bits) = self.incoming.get_mut(&target) {
                    let mut changed = false;
                    for (bit, other) in bits.iter_mut().zip(&init) {
                        if *bit && !*other {
                            *bit = false;
                            changed = true
                        }
                    }
                    if changed {
                        self.pending.push(target)
                    }
                } else {
                    self.incoming.insert(target, init.clone());
                    self.pending.push(target)
                }
                Ok(())
            };

            match view.end {
                End::Resume => (),
                End::Guard(g) => {
                    if g.body <= pc || g.end <= g.body || g.end > limit {
                        return Err(invalid(span));
                    }
                    edge(g.body)?;
                    let mut prev = g.body;
                    for t in g.handlers.iter().map(|(_, t)| *t).chain(g.cleanup) {
                        if t <= prev || t >= g.end {
                            return Err(invalid(span));
                        }
                        edge(t)?;
                        prev = t
                    }
                }
                End::Return(Some(r)) if init.get(r.0) != Some(&true) => return Err(invalid(span)),
                End::Return(_) => (),
                End::Jump(t) => edge(*t)?,
                End::Branch(r, a, b) => {
                    if init.get(r.0) != Some(&true)
                        || !matches!(self.regs[r.0], Ty::Bool | Ty::Optional(_))
                    {
                        return Err(invalid(span));
                    }
                    edge(*a)?;
                    edge(*b)?
                }
            }
        }
        if self.incoming.len() != self.blocks.len() {
            return Err(invalid(span));
        }
        Ok(())
    }
}
pub fn verify_mir(m: &Mir, span: Span) -> Result<()> {
    let params: Vec<_> = m.iter().map(|f| f.params).collect();
    if params.first() != Some(&0) {
        return Err(invalid(span));
    }
    for f in m {
        let mut v = Verifier::new(&params, f, span)?;
        for (i, b) in f.code.iter().enumerate() {
            v.block(i, b.body.iter(), &b.end, b.span)
        }
        v.finish(span, f.code.len())?;
    }
    Ok(())
}
pub fn assemble(m: Mir, span: Span) -> Result<Code> {
    let params: Vec<_> = m.iter().map(|f| f.params).collect();
    if params.first() != Some(&0) {
        return Err(invalid(span));
    }
    m.into_iter()
        .map(|f| {
            let mut v = Verifier::new(&params, &f, span)?;
            let mut offsets = vec![];
            let mut pc = 0;
            for (i, b) in f.code.iter().enumerate() {
                v.block(i, b.body.iter(), &b.end, b.span);
                offsets.push(pc);
                pc += b.body.len() + 1;
            }
            v.finish(span, f.code.len())?;
            offsets.push(pc);
            let mut code = Vec::with_capacity(pc);
            for b in f.code {
                code.extend(b.body.into_iter().map(Word::Exec));
                let end = match b.end {
                    End::Guard(mut g) => {
                        g.body = offsets[g.body];
                        g.end = offsets[g.end];
                        g.cleanup = g.cleanup.map(|t| offsets[t]);
                        for (_, target) in &mut g.handlers {
                            *target = offsets[*target]
                        }
                        End::Guard(g)
                    }
                    End::Jump(t) => End::Jump(offsets[t]),
                    End::Branch(r, a, b) => End::Branch(r, offsets[a], offsets[b]),
                    e => e,
                };
                code.push(Word::Exit(end, b.span))
            }
            Ok(Function {
                source: f.source,
                captures: f.captures,
                params: f.params,
                registers: f.registers,
                constants: f.constants,
                code,
            })
        })
        .collect()
}
pub fn verify(code: &Code, span: Span) -> Result<()> {
    let params: Vec<_> = code.iter().map(|f| f.params).collect();
    if params.first() != Some(&0) {
        return Err(invalid(span));
    }
    for f in code {
        let mut v = Verifier::new(&params, f, span)?;
        let mut start = 0;
        for (i, word) in f.code.iter().enumerate() {
            if let Word::Exit(end, loc) = word {
                let body = f.code[start..i].iter().filter_map(|w| match w {
                    Word::Exec(x) => Some(x),
                    _ => None,
                });
                v.block(start, body, end, *loc);
                start = i + 1;
            }
        }
        if start != f.code.len() {
            return Err(invalid(span));
        }
        v.finish(span, f.code.len())?;
    }
    Ok(())
}
