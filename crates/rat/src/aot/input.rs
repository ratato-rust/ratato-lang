//! Плоское представление проверенного MIR для Ratato. Все номера локальны
//! для исходной функции. Здесь нет адресов, имён runtime и формата процессора.
use super::Row;
use crate::{
    mir::*,
    runtime::{Number, Value},
};

fn registers(args: &[Register]) -> Vec<usize> {
    args.iter().map(|r| r.0).collect()
}
fn optional(r: Option<Register>) -> usize {
    r.map_or(usize::MAX, |r| r.0)
}

fn literal(value: &Value) -> Result<Row, String> {
    let (tag, text) = match value {
        Value::Unit => ("Unit", String::new()),
        Value::None => ("None", String::new()),
        Value::Bool(v) => ("Bool", v.to_string()),
        Value::Str(v) => ("Str", v.clone()),
        Value::Number(Number::Int(v)) => ("Int", v.to_string()),
        // Сохраняем точное представление, включая знак нуля.
        Value::Number(Number::Float(v)) => ("Float", v.to_bits().to_string()),
        _ => return Err("ссылка на кучу в константе MIR".into()),
    };
    Ok(Row::new(tag, 0).text(&text))
}

fn instruction(ins: &Instruction) -> Row {
    use Op::*;
    let op = |name| Row::new(name, ins.dst.0);
    match &ins.op {
        Constant(i) => op("Constant").pair(*i, 0),
        Spawn(f, c, args, io) => op("Spawn")
            .pair(*f, optional(*c))
            .kids(registers(args))
            .text(&io.to_string()),
        ParallelMap(f, list, cb) => op("ParallelMap").pair(*f, 0).kids(vec![list.0, cb.0]),
        Assert(r) => op("Assert").kids(vec![r.0]),
        Caught => op("Caught"),
        New(c, parent, fields) => op("New")
            .pair(*c, optional(*parent))
            .words(fields.iter().map(|(name, _)| name.clone()).collect())
            .kids(fields.iter().map(|(_, r)| r.0).collect()),
        Field(r, n) => op("Field").text(n).kids(vec![r.0]),
        Write(r, n, v) => op("Write").text(n).kids(vec![r.0, v.0]),
        Closure(i, v) => op("Closure").pair(*i, 0).kids(registers(v)),
        Bind(r) => op("Bind").kids(vec![r.0]),
        Native(i, v) => op("Native").text(&format!("{i:?}")).kids(registers(v)),
        Builtin(i, v) => op("Builtin").text(&format!("{i:?}")).kids(registers(v)),
        RangeTest(x, y, z) => op("RangeTest").kids(vec![x.0, y.0, z.0]),
        Copy(r) => op("Copy").kids(vec![r.0]),
        Unary(name, r) => op("Unary").text(name).kids(vec![r.0]),
        Binary(x, name, y) => op("Binary").text(name).kids(vec![x.0, y.0]),
        Print(r) => op("Print").kids(vec![r.0]),
        PrintInline(r) => op("PrintInline").kids(vec![r.0]),
        Call(i, args) => op("Call").pair(*i, usize::MAX).kids(registers(args)),
        Invoke(i, r, args) => op("Invoke").pair(*i, r.0).kids(registers(args)),
    }
}
fn end(e: &End) -> Row {
    match e {
        End::Guard(g) => Row::new("Guard", g.end)
            .pair(g.body, g.cleanup.unwrap_or(usize::MAX))
            .words(g.handlers.iter().map(|(name, _)| name.clone()).collect())
            .kids(g.handlers.iter().map(|(_, t)| *t).collect()),
        End::Resume => Row::new("Resume", 0),
        End::Return(r) => Row::new("Return", optional(*r)),
        End::Jump(t) => Row::new("Jump", *t),
        End::Branch(r, x, y) => Row::new("Branch", r.0).pair(*x, *y),
    }
}
pub(super) fn rows(m: &Mir, profile: &str, compiler: bool) -> Result<Vec<Row>, String> {
    let mut out = vec![Row::new("Mir", compiler as usize).text(profile)];
    for f in m {
        out.push(
            Row::new("Function", f.source)
                .pair(f.registers.len(), f.constants.len())
                .kids(f.captures.clone()),
        );
        for value in &f.constants {
            out.push(literal(value)?)
        }
        for b in &f.code {
            out.push(Row::new("Block", b.body.len()));
            for ins in &b.body {
                let s = ins.span;
                out.push(Row::new("Span", s.source.0).pair(s.start, s.end));
                out.push(instruction(ins));
            }
            out.push(end(&b.end));
        }
    }
    Ok(out)
}
