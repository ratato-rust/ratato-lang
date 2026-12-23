// ABI v1. Нативные переходы выбирают блоки, runtime владеет значениями и корнями GC.
use super::*;
use crate::{
    mir::{Function, Instruction},
    source::SourceId,
    types::Ty,
};
use serde::de::DeserializeOwned;
use std::{cell::RefCell, sync::Arc};
type Entry = extern "C" fn(usize) -> usize;
pub(crate) struct Image {
    pub(super) code: Code,
    bases: Vec<usize>,
    root: &'static std::path::Path,
    entry: Entry,
}
type Layout = (usize, usize, Vec<usize>, usize);
struct State {
    result: Option<Result<V>>,
    output: Vec<u8>,
    code: Code,
    bases: Vec<usize>,
    stack: Vec<Frame>,
    heap: Heap,
    slots: usize,
    context: crate::stdlib::Context<'static>,
}
thread_local! {static STATE:RefCell<Option<State>>=const{RefCell::new(None)};}
const ENTRY: Span = Span {
    source: SourceId(0),
    start: 0,
    end: 0,
};
// Единственный вызывающий — генератор. x0 указывает на неизменяемые
// данные исполняемого образа, x1 не выходит за границы литерала.
fn read<T: DeserializeOwned>(p: *const u8, n: usize) -> T {
    let bytes = unsafe { std::slice::from_raw_parts(p, n) };
    serde_json::from_slice(bytes).expect("Ratato ABI v1")
}
#[no_mangle]
extern "C" fn rat_start_v2(p: *const u8, n: usize, entry: Entry) -> usize {
    if let Err(e) = jobs::configure(&mut std::env::args().skip(1).collect()) {
        eprintln!("{e}");
        return 2;
    }
    let layout: Vec<Layout> = read(p, n);
    let bases: Vec<usize> = layout.iter().map(|x| x.3).collect();
    let code: Code = layout
        .into_iter()
        .map(|(source, count, captures, _)| Function {
            source,
            captures,
            params: 0,
            registers: vec![Ty::Unit; count],
            constants: vec![],
            code: vec![],
        })
        .collect();
    let slots = code[0].registers.len();
    let frame = Frame {
        guards: vec![],
        cells: HashMap::new(),
        function: 0,
        pc: 0,
        regs: vec![V::Unit; slots],
        dest: None,
    };
    let Ok(root) = std::env::current_dir() else {
        return 2;
    };
    static ROOT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    let root = ROOT.get_or_init(|| root);
    let mut context = crate::stdlib::Context::new(root);
    context.runner = Some(jobs::Runner::Native(Arc::new(Image {
        root,
        entry,
        code: code.clone(),
        bases: bases.clone(),
    })));
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            result: None,
            output: vec![],
            code,
            bases,
            stack: vec![frame],
            heap: Heap::default(),
            slots,
            context,
        })
    });
    0
}
impl State {
    fn frame(&mut self) -> &mut Frame {
        self.stack.last_mut().unwrap()
    }
    fn route(&mut self, r: Result<Transfer>, s: Span) -> Result<usize> {
        if let Some(value) = transfer(
            r,
            &mut self.heap,
            &self.code,
            s,
            &mut self.stack,
            &mut self.slots,
            &mut Locals::default(),
        )? {
            self.result = Some(Ok(value));
            return Ok(1);
        }
        let f = self.stack.last().unwrap();
        Ok(3 + self.bases[f.function] + f.pc)
    }
    fn op(&mut self, dst: Register, span: Span, op: Op) -> Result<usize> {
        jobs::active(&self.context, span)?;
        poll(&mut self.heap, &self.code, &self.stack, span)?;
        let mut stdout = std::io::stdout();
        let mut out: &mut dyn Write = if self.context.stop.is_some() {
            &mut self.output
        } else {
            &mut stdout
        };
        let result = apply(
            &mut self.context,
            &mut self.heap,
            &self.code,
            &mut out,
            &mut self.stack,
            &mut self.slots,
            &Instruction { dst, span, op },
        );
        match result {
            Ok(()) => Ok(0),
            Err(e) => self.route(Err(e), span),
        }
    }
}
pub(super) fn worker(image: Arc<Image>, work: jobs::Work) -> jobs::Report {
    let jobs::Work {
        frame,
        heap,
        stop,
        depth,
        span,
        ..
    } = work;
    let start = 3 + image.bases[frame.function];
    let mut context = crate::stdlib::Context::new(image.root);
    context.stop = Some(stop);
    context.task_depth = depth;
    context.runner = Some(jobs::Runner::Native(image.clone()));
    let state = State {
        result: None,
        output: vec![],
        slots: frame.regs.len(),
        stack: vec![frame],
        heap,
        context,
        code: image.code.clone(),
        bases: image.bases.clone(),
    };
    STATE.with(|slot| {
        let previous = slot.replace(Some(state));
        (image.entry)(start);
        let done = slot.replace(previous).unwrap();
        jobs::Report {
            heap: done.heap,
            result: done.result.unwrap_or_else(|| Err(invalid(span))),
            output: done.output,
        }
    })
}
fn run(f: impl FnOnce(&mut State) -> Result<usize>) -> usize {
    // Во время ожидания Rayon может запустить другую задачу на этом же потоке.
    STATE.with(|cell| {
        let mut state = cell.take().unwrap();
        let result = match f(&mut state) {
            Ok(status) => status,
            Err(e) => {
                if state.context.stop.is_some() {
                    state.result = Some(Err(e))
                } else {
                    eprintln!("{} byte {}: {}", e.code, e.span.start, e.message);
                    for trace in e.trace {
                        let crate::diagnostic::Trace::Task(created, awaited) = trace else {
                            continue;
                        };
                        eprintln!(
                            "задача создана: byte {}\nожидание: byte {}",
                            created.start, awaited.start
                        )
                    }
                }
                2
            }
        };
        cell.replace(Some(state));
        result
    })
}
macro_rules! helper {
    ($name:ident,$arg:pat,$body:expr) => {
        #[no_mangle]
        extern "C" fn $name(p: *const u8, n: usize) -> usize {
            let $arg = read(p, n);
            run($body)
        }
    };
}
macro_rules! operation {
 ($name:ident, $kind:ident, $($arg:ident),+) => {
 helper!($name,(dst,span,$($arg),+),|state|state.op(dst,span,Op::$kind($($arg),+)));
 };
}
operation!(rat_spawn, Spawn, f, c, args, io);
operation!(rat_map, ParallelMap, f, list, cb);
operation!(rat_assert, Assert, r);
operation!(rat_new, New, c, b, fields);
operation!(rat_field, Field, r, name);
operation!(rat_write, Write, r, name, v);
operation!(rat_closure, Closure, f, args);
operation!(rat_bind, Bind, r);
operation!(rat_native, Native, f, args);
operation!(rat_builtin, Builtin, f, args);
operation!(rat_range, RangeTest, a, b, c);
operation!(rat_copy, Copy, r);
operation!(rat_unary, Unary, op, r);
operation!(rat_binary, Binary, a, op, b);
operation!(rat_print, Print, r);
operation!(rat_print_inline, PrintInline, r);
helper!(rat_caught, (dst, s), |st| st.op(dst, s, Op::Caught));
helper!(rat_literal, (dst, s, kind, text), |st| {
    let text: String = text;
    let v = match kind {
        0u8 => V::Unit,
        1 => V::None,
        2 => V::Bool(text == "true"),
        3 => V::Str(text),
        4 => V::Number(N::Int(text.parse().unwrap())),
        _ => V::Number(N::Float(f64::from_bits(text.parse().unwrap()))),
    };
    let f = st.frame().function;
    st.code[f].constants = vec![v];
    st.op(dst, s, Op::Constant(0))
});
helper!(rat_call, (dst, s, f, closure, args, pc), |st| {
    st.frame().pc = pc;
    st.op(
        dst,
        s,
        match closure {
            Some(r) => Op::Invoke(f, r, args),
            None => Op::Call(f, args),
        },
    )
});
helper!(rat_test, Register(r), |st| Ok(usize::from(matches!(
    st.frame().regs[r],
    V::Bool(true)
))));
helper!(rat_guard, region, |st| {
    st.frame().guards.push(Active {
        region,
        caught: None,
        pending: None,
    });
    Ok(0)
});
helper!(rat_jump, target, |st| st
    .route(Ok(Transfer::Jump(target)), ENTRY));
helper!(rat_return, r, |st| {
    let r: Option<Register> = r;
    let v = r.map(|r| st.frame().regs[r.0].clone()).unwrap_or(V::Unit);
    st.route(Ok(Transfer::Return(v)), ENTRY)
});
helper!(rat_resume, (), |st| {
    let action = st
        .frame()
        .guards
        .pop()
        .and_then(|a| a.pending)
        .ok_or_else(|| invalid(ENTRY))?;
    st.route(Ok(action), ENTRY)
});

// Darwin arm64 возвращает пару в x0 и x1. Ноль в x1 выбирает общий путь.
// Для двух i32 даже произведение точно представимо в i64.
#[repr(C)]
struct Pair(i64, i64);
#[no_mangle]
extern "C" fn rat_pair(p: *const u8, n: usize) -> Pair {
    use num_traits::ToPrimitive;
    let (Register(a), Register(b)) = read(p, n);
    STATE.with(|cell| {
        let state = cell.borrow();
        let regs = &state.as_ref().unwrap().stack.last().unwrap().regs;
        let small = |i: usize| match &regs[i] {
            V::Number(N::Int(v)) => v.to_i32(),
            _ => None,
        };
        match (small(a), small(b)) {
            (Some(x), Some(y)) => Pair(x.into(), y.into()),
            _ => Pair(0, 0),
        }
    })
}
#[no_mangle]
extern "C" fn rat_small(p: *const u8, n: usize, value: i64) -> usize {
    let (dst, s) = read(p, n);
    run(|st| {
        jobs::active(&st.context, s)?;
        poll(&mut st.heap, &st.code, &st.stack, s)?;
        st.stack.last_mut().unwrap().store(
            &mut st.heap,
            dst,
            V::Number(N::Int(value.into())),
            s,
        )?;
        Ok(0)
    })
}

// Вход нативного компилятора. Каждый проход получает отдельную кучу.
// Второй вход образа запускает блок 0, минуя повторную инициализацию.
#[no_mangle]
extern "C" fn rat_compiler_start(p: *const u8, n: usize, entry: Entry) -> usize {
    use crate::semantic::Row;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = crate::aot::build_with(&args, |input| {
        if rat_start_v2(p, n, entry) != 0 {
            return Err("не удалось запустить компилятор".into());
        }
        STATE.with(|cell| {
            let mut slot = cell.borrow_mut();
            let st = slot.as_mut().unwrap();
            let rows = input
                .into_iter()
                .map(|row| row.encode(&mut st.heap))
                .collect();
            let value = V::List(st.heap.alloc(crate::gc::Node::List(rows)));
            st.frame().regs[0] = value;
        });
        let status = entry(3);
        let state = STATE
            .with(|cell| cell.take())
            .ok_or("нет состояния компилятора")?;
        let Some(Ok(V::List(id))) = state.result else {
            return Err(format!("ошибка прохода Ratato ({status})"));
        };
        let Some(crate::gc::Node::List(rows)) = state.heap.get(id) else {
            return Err("нет результата прохода".into());
        };
        rows.iter()
            .map(|v| {
                Row::decode(&state.heap, v).ok_or_else(|| "неверная строка компилятора".into())
            })
            .collect()
    });
    match result {
        Ok(()) => 1,
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}
