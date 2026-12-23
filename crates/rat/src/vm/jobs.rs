//! У каждой задачи своя куча. Между потоками передаются снимки аргументов,
//! а в обратную сторону — результат и накопленный вывод.
use super::*;
use crate::stdlib::Context;
use num_traits::ToPrimitive;
use rayon::prelude::*;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    time::Duration,
};
// Вложенная задача должна заметить отмену родителя даже во время
// выполнения на том же потоке через rayon::yield_now.
#[derive(Default)]
pub(crate) struct Cancellation {
    cancelled: AtomicBool,
    parent: Option<Arc<Cancellation>>,
}
impl Cancellation {
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire) || self.parent.as_ref().is_some_and(|p| p.stopped())
    }
}
type Stop = Arc<Cancellation>;
static THREADS: OnceLock<usize> = OnceLock::new();
static CPU: OnceLock<std::result::Result<rayon::ThreadPool, String>> = OnceLock::new();
static IO: OnceLock<std::io::Result<tokio::runtime::Runtime>> = OnceLock::new();

pub(crate) fn configure(args: &mut Vec<String>) -> std::result::Result<(), String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--threads" || args[i].starts_with("--threads=") {
            let option = args.remove(i);
            let value = if option == "--threads" && i < args.len() {
                args.remove(i)
            } else {
                option.strip_prefix("--threads=").unwrap_or("").into()
            };
            let n = value
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=256).contains(n))
                .ok_or("--threads ожидает число от 1 до 256")?;
            THREADS.set(n).map_err(|_| "укажите --threads один раз")?;
        } else {
            i += 1
        }
    }
    Ok(())
}
fn pool(s: Span) -> Result<&'static rayon::ThreadPool> {
    CPU.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(
                *THREADS
                    .get_or_init(|| std::thread::available_parallelism().map_or(1, usize::from)),
            )
            .build()
            .map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|_| Diagnostic::new(s, "E310", "не удалось запустить потоки вычислений"))
}
fn io(s: Span) -> Result<&'static tokio::runtime::Runtime> {
    IO.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_time()
            .build()
    })
    .as_ref()
    .map_err(|_| Diagnostic::new(s, "E310", "не удалось запустить Tokio"))
}

pub(super) struct Report {
    pub heap: Heap,
    pub result: Result<V>,
    pub output: Vec<u8>,
}
struct Job {
    origin: Span,
    stop: Stop,
    receiver: Mutex<Option<mpsc::Receiver<Report>>>,
    abort: Option<tokio::task::AbortHandle>,
}
impl Job {
    fn cancel(&self) {
        self.stop.cancelled.store(true, Ordering::Release);
        if let Ok(mut rx) = self.receiver.lock() {
            rx.take();
        }
        if let Some(abort) = &self.abort {
            abort.abort()
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel()
    }
}
#[derive(Clone)]
pub struct Task(Arc<Job>);
impl std::fmt::Debug for Task {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Task")
    }
}
impl PartialEq for Task {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
fn task(
    origin: Span,
    stop: Stop,
    receiver: mpsc::Receiver<Report>,
    abort: Option<tokio::task::AbortHandle>,
) -> V {
    V::Task(Task(Arc::new(Job {
        origin,
        stop,
        receiver: Mutex::new(Some(receiver)),
        abort,
    })))
}
pub(crate) fn active(context: &Context, s: Span) -> Result<()> {
    if context.stop.as_ref().is_some_and(|stop| stop.stopped()) {
        return Err(Diagnostic::new(s, "E398", "выполнение остановлено"));
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) enum Runner {
    Vm(Arc<Code>),
    #[cfg(feature = "aot")]
    Native(Arc<super::native::Image>),
}
impl Runner {
    fn code(&self) -> &Code {
        match self {
            Self::Vm(c) => c,
            #[cfg(feature = "aot")]
            Self::Native(image) => &image.code,
        }
    }
}
fn runner(ctx: &mut Context, code: &Code) -> Runner {
    ctx.runner
        .get_or_insert_with(|| Runner::Vm(Arc::new(code.clone())))
        .clone()
}

// Копируем только достижимые данные. Таблица сохраняет общие ссылки и циклы.
struct Snapshot<'a> {
    source: &'a Heap,
    dest: &'a mut Heap,
    seen: HashMap<Handle, V>,
    span: Span,
}
impl Snapshot<'_> {
    fn copy(&mut self, v: &V, depth: usize) -> Result<V> {
        let s = self.span;
        if depth > 64 {
            return Err(Diagnostic::new(s, "E310", "слишком глубокие данные задачи"));
        }
        if matches!(v, V::Task(_) | V::Closure(..)) {
            return Err(Diagnostic::new(
                s,
                "E310",
                "передавайте в задачу данные, а не задачу или функцию",
            ));
        }
        let Some(h) = v.handle() else {
            return Ok(v.clone());
        };
        if let Some(done) = self.seen.get(&h) {
            return Ok(done.clone());
        }
        let dest = self.dest.alloc(Node::List(vec![]));
        let result = match v {
            V::List(_) => V::List(dest),
            V::Dict(_) => V::Dict(dest),
            V::Object(i, _) => V::Object(*i, dest),
            _ => return Err(invalid(s)),
        };
        self.seen.insert(h, result.clone());
        let node = match self.source.get(h).ok_or_else(|| stale(s))? {
            Node::List(xs) => Node::List(
                xs.iter()
                    .map(|v| self.copy(v, depth + 1))
                    .collect::<Result<_>>()?,
            ),
            Node::Dict(xs) | Node::Fields(xs) => {
                let data = xs
                    .iter()
                    .map(|(k, v)| Ok((k.clone(), self.copy(v, depth + 1)?)))
                    .collect::<Result<_>>()?;
                if matches!(v, V::Dict(_)) {
                    Node::Dict(data)
                } else {
                    Node::Fields(data)
                }
            }
            _ => return Err(invalid(s)),
        };
        *self.dest.get_mut(dest).ok_or_else(|| stale(s))? = node;
        Ok(result)
    }
}
pub(super) struct Work {
    pub frame: Frame,
    pub depth: usize,
    pub heap: Heap,
    pub root: PathBuf,
    pub stop: Stop,
    pub span: Span,
}
struct Call {
    depth: usize,
    engine: Runner,
    target: usize,
    root: PathBuf,
    span: Span,
    stop: Stop,
}
impl Call {
    fn prepare(&self, source: &Heap, closure: Option<&V>, args: &[&V]) -> Result<Work> {
        let s = self.span;
        if self.depth > 32 {
            return Err(Diagnostic::new(s, "E310", "слишком много вложенных задач"));
        }
        let f = self
            .engine
            .code()
            .get(self.target)
            .ok_or_else(|| invalid(s))?;
        if args.len() > f.registers.len() {
            return Err(invalid(s));
        }
        let mut heap = Heap::default();
        let mut regs = vec![V::Unit; f.registers.len()];
        let mut copy = Snapshot {
            source,
            dest: &mut heap,
            seen: HashMap::new(),
            span: s,
        };
        for (slot, value) in regs.iter_mut().zip(args) {
            *slot = copy.copy(value, 0)?
        }
        if let Some(v) = closure {
            let V::Closure(index, env) = v else {
                return Err(invalid(s));
            };
            let Some(Node::Env(handles)) = source.get(*env) else {
                return Err(stale(s));
            };
            if *index != f.source || handles.len() != f.captures.len() {
                return Err(invalid(s));
            }
            for (&slot, &handle) in f.captures.iter().zip(handles) {
                regs[slot] = copy.copy(&cell(source, handle, s)?, 0)?
            }
        }
        let frame = Frame {
            guards: vec![],
            cells: HashMap::new(),
            function: self.target,
            pc: 0,
            regs,
            dest: None,
        };
        Ok(Work {
            depth: self.depth,
            frame,
            heap,
            root: self.root.clone(),
            stop: self.stop.clone(),
            span: s,
        })
    }
    fn run(&self, work: Work) -> Report {
        match &self.engine {
            Runner::Vm(code) => {
                let Work {
                    frame,
                    depth,
                    mut heap,
                    root,
                    stop,
                    span,
                } = work;
                let mut ctx = Context::new(&root);
                ctx.stop = Some(stop);
                ctx.task_depth = depth;
                ctx.runner = Some(self.engine.clone());
                let mut output = vec![];
                let result = machine::run(
                    &mut ctx,
                    &mut heap,
                    code,
                    span,
                    &mut output,
                    &mut Locals::default(),
                    vec![frame],
                );
                Report {
                    heap,
                    result,
                    output,
                }
            }
            #[cfg(feature = "aot")]
            Runner::Native(image) => super::native::worker(image.clone(), work),
        }
    }
}
fn publish(mut report: Report, heap: &mut Heap, out: &mut impl Write, s: Span) -> Result<V> {
    out.write_all(&report.output)
        .map_err(|_| Diagnostic::new(s, "E303", "ошибка записи stdout"))?;
    // Ссылки на объекты ошибки принадлежат только дочерней куче.
    if let Err(e) = &mut report.result {
        let mut cur = Some(e);
        while let Some(err) = cur {
            err.payload = None;
            cur = err.cause.as_deref_mut()
        }
    }
    Snapshot {
        source: &report.heap,
        dest: heap,
        seen: HashMap::new(),
        span: s,
    }
    .copy(&report.result?, 0)
}
pub(super) fn spawn(
    ctx: &mut Context,
    code: &Code,
    heap: &Heap,
    target: usize,
    input: (Option<&V>, Vec<&V>),
    asynchronous: bool,
    s: Span,
) -> Result<V> {
    let stop = Arc::new(Cancellation {
        parent: ctx.stop.clone(),
        ..Cancellation::default()
    });
    let call = Call {
        depth: ctx.task_depth + 1,
        engine: runner(ctx, code),
        target,
        root: ctx.root.to_owned(),
        span: s,
        stop: stop.clone(),
    };
    // Оставляем свободные потоки Tokio для системных вызовов. При
    // исчерпании лимита вложенная задача не должна навсегда ждать родителя.
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(256);
    let permit =
        if asynchronous {
            Some(SLOTS.try_acquire().map_err(|_| {
                Diagnostic::new(s, "E310", "одновременно запущено 256 async-функций")
            })?)
        } else {
            None
        };
    let work = call.prepare(heap, input.0, &input.1)?;
    let (tx, rx) = mpsc::channel();
    let start = move || {
        let _permit = permit;
        let _ = tx.send(call.run(work));
    };
    let abort = if asynchronous {
        Some(io(s)?.spawn_blocking(start).abort_handle())
    } else {
        pool(s)?.spawn(start);
        None
    };
    Ok(task(s, stop, rx, abort))
}
pub(super) fn map(
    ctx: &mut Context,
    code: &Code,
    heap: &mut Heap,
    target: usize,
    values: (V, V),
    out: &mut impl Write,
    s: Span,
) -> Result<V> {
    let (V::List(list), closure) = values else {
        return Err(invalid(s));
    };
    let Some(Node::List(items)) = heap.get(list) else {
        return Err(stale(s));
    };
    let call = Call {
        depth: ctx.task_depth + 1,
        engine: runner(ctx, code),
        target,
        root: ctx.root.to_owned(),
        span: s,
        stop: ctx.stop.clone().unwrap_or_default(),
    };
    // Ограничиваем число одновременно живых куч при длинном списке.
    let len = items.len();
    let mut results = Vec::with_capacity(len);
    for start in (0..len).step_by(256) {
        active(ctx, s)?;
        let Some(Node::List(items)) = heap.get(list) else {
            return Err(stale(s));
        };
        let end = (start + 256).min(len);
        let reports: Vec<_> = pool(s)?.install(|| {
            items[start..end]
                .par_iter()
                .map(|x| {
                    let work = call.prepare(heap, Some(&closure), &[x])?;
                    Ok(call.run(work))
                })
                .collect::<Result<Vec<_>>>()
        })?;
        for r in reports {
            results.push(publish(r, heap, out, s)?);
        }
    }
    Ok(V::List(heap.alloc(Node::List(results))))
}
pub(super) fn unary(
    ctx: &Context,
    heap: &mut Heap,
    v: &V,
    op: &str,
    out: &mut impl Write,
    s: Span,
) -> Result<V> {
    if op == "sleep" {
        let V::Number(N::Int(ms)) = v else {
            return Err(invalid(s));
        };
        let delay = ms.to_u64().filter(|n| *n <= 86_400_000).ok_or_else(|| {
            Diagnostic::new(s, "E304", "sleep ожидает от 0 до 86400000 миллисекунд")
        })?;
        let (tx, rx) = mpsc::channel();
        let abort = io(s)?
            .spawn(async move {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                let _ = tx.send(Report {
                    heap: Heap::default(),
                    result: Ok(V::Unit),
                    output: vec![],
                });
            })
            .abort_handle();
        return Ok(task(s, Arc::default(), rx, Some(abort)));
    }
    let V::Task(Task(job)) = v else {
        return Err(invalid(s));
    };
    if op == "cancel" {
        job.cancel();
        return Ok(V::Unit);
    }
    if job.stop.stopped() {
        let mut e = Diagnostic::new(s, "E309", "задача отменена");
        e.trace.push(crate::diagnostic::Trace::Task(job.origin, s));
        return Err(e);
    }
    let rx = job
        .receiver
        .lock()
        .map_err(|_| invalid(s))?
        .take()
        .ok_or_else(|| Diagnostic::new(s, "E310", "результат этой задачи уже получен"))?;
    loop {
        active(ctx, s)?;
        if job.stop.stopped() {
            return Err(Diagnostic::new(s, "E309", "задача отменена"));
        }
        // При одном потоке выполняем готовую работу, пока ждём вложенную задачу.
        let event = if rayon::current_thread_index().is_some() {
            match rx.try_recv() {
                Ok(report) => Ok(report),
                Err(mpsc::TryRecvError::Disconnected) => Err(mpsc::RecvTimeoutError::Disconnected),
                Err(mpsc::TryRecvError::Empty) => {
                    rayon::yield_now();
                    rx.recv_timeout(Duration::from_millis(1))
                }
            }
        } else {
            rx.recv_timeout(Duration::from_millis(10))
        };
        match event {
            Ok(report) => {
                return publish(report, heap, out, s).map_err(|mut error| {
                    error
                        .trace
                        .push(crate::diagnostic::Trace::Task(job.origin, s));
                    error
                })
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => return Err(Diagnostic::new(s, "E310", "задача завершилась без ответа")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: Span = Span {
        source: crate::source::SourceId(0),
        start: 0,
        end: 0,
    };
    #[test]
    fn tasks_cancel_releases_timer() {
        let ctx = Context::new(std::path::Path::new("."));
        let mut heap = Heap::stress();
        let mut out = vec![];
        let timer = unary(
            &ctx,
            &mut heap,
            &V::Number(N::Int(60000.into())),
            "sleep",
            &mut out,
            S,
        )
        .unwrap();
        let V::Task(Task(job)) = &timer else { panic!() };
        let abort = job.abort.clone().unwrap();
        unary(&ctx, &mut heap, &timer, "cancel", &mut out, S).unwrap();
        assert_eq!(
            unary(&ctx, &mut heap, &timer, "await", &mut out, S)
                .unwrap_err()
                .code,
            "E309"
        );
        assert!(job.receiver.lock().unwrap().is_none());
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !abort.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1))
        }
        assert!(abort.is_finished());
    }
    #[test]
    fn tasks_cancel_nested_worker() {
        let mut ctx = Context::new(std::path::Path::new("."));
        let root = Arc::new(Cancellation::default());
        let child = Arc::new(Cancellation {
            parent: Some(root.clone()),
            ..Cancellation::default()
        });
        let weak = Arc::downgrade(&child);
        ctx.stop = Some(child);
        let (tx, rx) = mpsc::channel();
        pool(S).unwrap().spawn(move || {
            while active(&ctx, S).is_ok() {
                std::thread::yield_now()
            }
            drop(ctx);
            tx.send(()).unwrap();
        });
        root.cancelled.store(true, Ordering::Release);
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(weak.upgrade().is_none());
    }
    #[test]
    fn tasks_drop_cancels_worker() {
        let stop = Arc::new(Cancellation::default());
        let (tx, rx) = mpsc::channel();
        let t = task(S, stop.clone(), rx, None);
        let alias = t.clone();
        drop(t);
        assert!(!stop.stopped());
        drop(alias);
        assert!(stop.stopped());
        assert!(tx
            .send(Report {
                heap: Heap::default(),
                result: Ok(V::Unit),
                output: vec![]
            })
            .is_err());
    }
}
