use super::{object, Profile};
use crate::{
    mir::*,
    runtime::{Number, Value},
};
type Result<T> = std::result::Result<T, String>;
#[derive(Default)]
struct Arm {
    text: Vec<u32>,
    calls: Vec<(usize, &'static str)>,
    labels: Vec<usize>,
    branches: Vec<(usize, usize)>,
    dispatch: usize,
}
fn branch(from: usize, to: usize) -> Result<u32> {
    let offset = to as i64 - from as i64;
    if !(-(1 << 25)..1 << 25).contains(&offset) {
        return Err("переход ARM64 вне диапазона".into());
    }
    Ok(0x14000000 | (offset as u32 & 0x03ffffff))
}
impl Arm {
    fn jump(&mut self, label: usize) {
        self.branches.push((self.text.len(), label));
        self.text.push(0)
    }
    fn dispatch(&mut self) -> Result<()> {
        self.text.push(branch(self.text.len(), self.dispatch)?);
        Ok(())
    }
    // ADR x0, literal ; B after_literal ; данные ; MOV x1, длина ; BL helper.
    fn call(&mut self, name: &'static str, args: impl serde::Serialize) -> Result<()> {
        let mut data = serde_json::to_vec(&args).map_err(|e| e.to_string())?;
        let n = u32::try_from(data.len()).map_err(|_| "слишком большой литерал")?;
        data.resize((data.len() + 3) & !3, 0);
        self.text
            .extend([0x10000040, branch(0, 1 + data.len() / 4)?]);
        self.text.extend(
            data.chunks_exact(4)
                .map(|w| u32::from_le_bytes(w.try_into().unwrap())),
        );
        self.text.push(0xd2800001 | ((n & 65535) << 5));
        if n > 65535 {
            self.text.push(0xf2a00001 | ((n >> 16) << 5))
        }
        self.calls.push((self.text.len(), name));
        self.text.push(0x94000000);
        Ok(())
    }
    fn checked(&mut self) -> Result<()> {
        self.text.push(0xb4000040); // cbz x0, +8
        self.dispatch()
    }
    fn target(&mut self, base: usize, t: usize, guarded: bool) -> Result<()> {
        if guarded {
            self.call("rat_jump", t)?;
            self.dispatch()
        } else {
            self.jump(base + t);
            Ok(())
        }
    }
}
pub(super) fn compile(m: &Mir, profile: Profile) -> Result<Vec<u8>> {
    let mut count = 0;
    let mut layout = vec![];
    for f in m {
        layout.push((f.source, f.registers.len(), &f.captures, count));
        count += f.code.len()
            + f.code
                .iter()
                .flat_map(|b| &b.body)
                .filter(|i| matches!(i.op, Op::Call(..) | Op::Invoke(..)))
                .count();
    }
    let mut a = Arm {
        labels: vec![usize::MAX; count],
        ..Arm::default()
    };
    // Сохраняем fp и lr на стеке с выравниванием 16 байт.
    a.text.extend([0xa9bf7bfd, 0x910003fd]);
    // x2 указывает на второй вход в этот образ. Поток задачи получает
    // в x0 индекс блока и входит через ту же таблицу переходов.
    a.text
        .extend([0x10000042, 0x14000004, 0xa9bf7bfd, 0x910003fd]);
    let worker = a.text.len();
    a.text.push(0);
    a.call("rat_start_v2", layout.as_slice())?;
    a.text.push(0xb5000040);
    a.jump(0);
    // x0 = 1 успех, 2 ошибка, 3 + индекс блока для динамического перехода.
    a.dispatch = a.text.len();
    a.text[worker] = branch(worker, a.dispatch)?;
    a.text.extend([0x10000069, 0x8b000929, 0xd61f0120]);
    let table = a.text.len();
    a.text.extend([0, 0, 0]);
    for i in 0..count {
        a.jump(i)
    }
    let exit = a.text.len();
    a.text[table] = branch(table, exit)?;
    a.text[table + 1] = branch(table + 1, exit + 2)?;
    a.text[table + 2] = branch(table + 2, exit)?;
    a.text
        .extend([0x52800020, 0x14000002, 0x52800000, 0xa8c17bfd, 0xd65f03c0]);
    for (fi, f) in m.iter().enumerate() {
        let base = layout[fi].3;
        let mut resume = f.code.len();
        let guarded = f.code.iter().any(|b| matches!(b.end, End::Guard(_)));
        for (bi, b) in f.code.iter().enumerate() {
            a.labels[base + bi] = a.text.len();
            for ins in &b.body {
                let d = ins.dst;
                let s = ins.span;
                use Op::*;
                match &ins.op {
                    Spawn(f, c, args, io) => a.call("rat_spawn", (d, s, f, c, args, io))?,
                    ParallelMap(f, list, cb) => a.call("rat_map", (d, s, f, list, cb))?,
                    Assert(r) => a.call("rat_assert", (d, s, r))?,
                    Caught => a.call("rat_caught", (d, s))?,
                    New(c, r, v) => a.call("rat_new", (d, s, c, r, v))?,
                    Field(r, n) => a.call("rat_field", (d, s, r, n))?,
                    Write(r, n, v) => a.call("rat_write", (d, s, r, n, v))?,
                    Closure(i, v) => a.call("rat_closure", (d, s, i, v))?,
                    Bind(r) => a.call("rat_bind", (d, s, r))?,
                    Native(i, v) => a.call("rat_native", (d, s, i, v))?,
                    Builtin(i, v) => a.call("rat_builtin", (d, s, i, v))?,
                    RangeTest(x, y, z) => a.call("rat_range", (d, s, x, y, z))?,
                    Copy(r) => a.call("rat_copy", (d, s, r))?,
                    Unary(op, r) => a.call("rat_unary", (d, s, op, r))?,
                    Binary(x, op, y) => {
                        let alu = match op.as_str() {
                            "+" => Some(0x8b010002), // add x2,x0,x1
                            "-" => Some(0xcb010002), // sub x2,x0,x1
                            "*" => Some(0x9b017c02), // mul x2,x0,x1
                            _ => None,
                        };
                        if let Some(word) = alu.filter(|_| matches!(profile, Profile::Fast)) {
                            a.call("rat_pair", (x, y))?;
                            let slow = a.text.len();
                            a.text.extend([0, word]);
                            a.call("rat_small", (d, s))?;
                            let done = a.text.len();
                            a.text.push(0);
                            a.text[slow] = 0xb4000001 | (((a.text.len() - slow) as u32) << 5);
                            a.call("rat_binary", (d, s, x, op, y))?;
                            a.text[done] = branch(done, a.text.len())?;
                        } else {
                            a.call("rat_binary", (d, s, x, op, y))?
                        }
                    }
                    Print(r) => a.call("rat_print", (d, s, r))?,
                    PrintInline(r) => a.call("rat_print_inline", (d, s, r))?,
                    Constant(k) => {
                        let (kind, text) = match &f.constants[*k] {
                            Value::Unit => (0, String::new()),
                            Value::None => (1, String::new()),
                            Value::Bool(b) => (2, b.to_string()),
                            Value::Str(t) => (3, t.clone()),
                            Value::Number(Number::Int(i)) => (4, i.to_string()),
                            Value::Number(Number::Float(x)) => (5, x.to_bits().to_string()),
                            _ => return Err("ссылка на кучу в константе AOT".into()),
                        };
                        a.call("rat_literal", (d, s, kind, text))?
                    }
                    Call(i, args) | Invoke(i, _, args) => {
                        let closure = if let Invoke(_, r, _) = ins.op {
                            Some(r)
                        } else {
                            None
                        };
                        a.call("rat_call", (d, s, i, closure, args, resume))?;
                        a.checked()?;
                        a.jump(layout[*i].3);
                        a.labels[base + resume] = a.text.len();
                        resume += 1;
                        continue;
                    }
                }
                a.checked()?;
            }
            match &b.end {
                End::Guard(g) => {
                    a.call("rat_guard", g)?;
                    a.jump(base + g.body)
                }
                End::Resume => {
                    a.call("rat_resume", ())?;
                    a.dispatch()?
                }
                End::Return(r) => {
                    a.call("rat_return", r)?;
                    a.dispatch()?
                }
                End::Jump(t) => {
                    if guarded || *t != bi + 1 || matches!(profile, Profile::Debug) {
                        a.target(base, *t, guarded)?
                    }
                }
                End::Branch(r, x, y) => {
                    a.call("rat_test", r)?;
                    let at = a.text.len();
                    a.text.push(0);
                    a.target(base, *x, guarded)?;
                    a.text[at] = 0xb4000000 | (((a.text.len() - at) as u32) << 5);
                    a.target(base, *y, guarded)?
                }
            }
        }
    }
    if a.text.len() >= 1 << 25 {
        return Err("превышен размер текста ARM64".into());
    }
    for (at, label) in a.branches {
        let to = *a
            .labels
            .get(label)
            .filter(|&&t| t < a.text.len())
            .ok_or("неверная метка AOT")?;
        a.text[at] = branch(at, to)?
    }
    object::encode(&a.text, &a.calls)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aot_branch_limits() {
        assert_eq!(branch(1, 0), Ok(0x17ffffff));
        assert!(branch(0, 1 << 25).is_err());
        assert!(branch(1 << 25, 0).is_ok());
    }
}
