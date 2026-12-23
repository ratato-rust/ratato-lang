//! Неперемещающая куча одной VM. Сборка разрешена только между операциями
//! с полностью опубликованными корнями.
use crate::runtime::Value;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_HEAP: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Handle {
    owner: u64,
    index: usize,
    generation: u64,
}

#[derive(Debug, Clone)]
pub enum Node {
    List(Vec<Value>),
    Dict(Vec<(String, Value)>),
    Fields(Vec<(String, Value)>),
    Cell(Value),
    Env(Vec<Handle>),
    Error(String),
}

impl Value {
    pub fn handle(&self) -> Option<Handle> {
        match self {
            Self::Object(_, h) | Self::Closure(_, h) | Self::List(h) | Self::Dict(h) => Some(*h),
            Self::Task(_)
            | Self::Json(_)
            | Self::Number(_)
            | Self::Str(_)
            | Self::Bool(_)
            | Self::Unit
            | Self::None => None,
        }
    }
}
impl Node {
    fn edges(&self, work: &mut Vec<Handle>) {
        match self {
            Self::List(xs) => work.extend(xs.iter().filter_map(Value::handle)),
            Self::Dict(xs) | Self::Fields(xs) => {
                work.extend(xs.iter().filter_map(|(_, v)| v.handle()))
            }
            Self::Cell(v) => work.extend(v.handle()),
            Self::Env(env) => work.extend(env),
            Self::Error(_) => (),
        }
    }
}
#[derive(Clone)]
struct Slot {
    generation: u64,
    node: Option<Node>,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub live: usize,
    pub slots: usize,
    pub allocations: usize,
    pub freed: usize,
    pub cycles: usize,
    pub peak: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub struct StaleHandle(pub Handle);
#[derive(Debug, PartialEq, Eq)]
pub enum CollectError {
    Stale(Handle),
    Runtime,
}
pub struct Heap {
    owner: u64,
    slots: Vec<Slot>,
    free: Vec<usize>,
    stats: Stats,
    limit: usize,
    stress: bool,
    dirty: bool,
    scratch: bool,
}
const MIN_LIMIT: usize = 256;
impl Default for Heap {
    fn default() -> Self {
        Self {
            owner: NEXT_HEAP.fetch_add(1, Ordering::Relaxed),
            slots: vec![],
            free: vec![],
            stats: Stats::default(),
            limit: MIN_LIMIT,
            stress: false,
            dirty: false,
            scratch: false,
        }
    }
}
// Рабочая память самого планировщика освобождается целиком после вызова.
// Для неё не запускаются ни новый планировщик, ни рекурсивный обход GC.
fn page(first: usize) -> Vec<usize> {
    use crate::semantic::{Pass, Row};
    static MEMORY: Pass = Pass(
        include_str!("../../../runtime/memory.rat"),
        std::sync::OnceLock::new(),
    );
    let mut plans = MEMORY
        .run_in(vec![Row::new("Allocate", first)], Heap::scratch())
        .expect("ошибка встроенного распределителя Ratato");
    let plan = plans.pop().expect("нет страницы памяти");
    assert!(
        plans.is_empty()
            && plan.tag == "Page"
            && plan.pos == first
            && !plan.kids.is_empty()
            && plan
                .kids
                .iter()
                .rev()
                .copied()
                .eq(first..first + plan.kids.len()),
        "неверный план выделения памяти"
    );
    plan.kids
}
impl Heap {
    fn scratch() -> Self {
        Self {
            scratch: true,
            limit: usize::MAX,
            ..Self::default()
        }
    }

    /// Снимок для короткой транзакции REPL. Новые ссылки при ошибке отбрасываются.
    pub fn transaction<T, E>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, E>) -> Result<T, E> {
        let snapshot = (
            self.slots.clone(),
            self.free.clone(),
            self.stats,
            self.limit,
            self.dirty,
        );
        let result = f(self);
        if result.is_err() {
            (self.slots, self.free, self.stats, self.limit, self.dirty) = snapshot;
        }
        result
    }
    /// VM запрашивает сборку в первой безопасной точке после каждой аллокации.
    pub fn stress() -> Self {
        Self {
            stress: true,
            ..Self::default()
        }
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    pub fn due(&self) -> bool {
        self.dirty && (self.stress || self.stats.live >= self.limit)
    }
    /// Выделение не запускает сборку посреди операции. После публикации
    /// возвращённой ссылки проверьте due() и передайте collect() все корни.
    pub fn alloc(&mut self, node: Node) -> Handle {
        if self.free.is_empty() && !self.scratch {
            self.free = page(self.slots.len());
            self.slots.reserve(self.free.len());
        }
        let index = self.free.pop().unwrap_or(self.slots.len());
        if index == self.slots.len() {
            self.slots.push(Slot {
                generation: 0,
                node: None,
            });
        }
        let slot = &mut self.slots[index];
        debug_assert!(slot.node.is_none());
        slot.node = Some(node);
        let generation = slot.generation;
        self.stats.slots = self.slots.len();
        self.stats.allocations += 1;
        self.stats.live += 1;
        self.stats.peak = self.stats.peak.max(self.stats.live);
        self.dirty = true;
        Handle {
            owner: self.owner,
            index,
            generation,
        }
    }
    pub fn get(&self, h: Handle) -> Option<&Node> {
        let slot = self.slots.get(h.index)?;
        if h.owner != self.owner || slot.generation != h.generation {
            return None;
        }
        slot.node.as_ref()
    }
    pub fn get_mut(&mut self, h: Handle) -> Option<&mut Node> {
        let slot = self.slots.get_mut(h.index)?;
        if h.owner != self.owner || slot.generation != h.generation {
            return None;
        }
        slot.node.as_mut()
    }
    /// При ошибке обхода очистка не начинается. Корни должны принадлежать этой куче.
    pub fn collect(
        &mut self,
        roots: impl IntoIterator<Item = Handle>,
    ) -> Result<Stats, CollectError> {
        use crate::semantic::{Pass, Row};
        static GC: Pass = Pass(
            include_str!("../../../runtime/gc.rat"),
            std::sync::OnceLock::new(),
        );
        let count = self.slots.len();
        // Невалидная ссылка становится отдельным номером. Ошибка возникает
        // только при достижении её из корня, до освобождения первой ячейки.
        let mut bad = Vec::new();
        let mut index = |h: Handle| {
            if self.get(h).is_some() {
                h.index
            } else {
                bad.push(h);
                count + bad.len() - 1
            }
        };
        let roots = roots.into_iter().map(&mut index).collect();
        let mut offsets = vec![0];
        let mut edges = Vec::new();
        let mut occupied = Vec::new();
        let mut children = Vec::new();
        for slot in &self.slots {
            occupied.push(slot.node.is_some() as usize);
            if let Some(node) = &slot.node {
                node.edges(&mut children);
                edges.extend(children.drain(..).map(&mut index));
            }
            offsets.push(edges.len());
        }
        let input = vec![
            Row::new("Roots", 0).kids(roots),
            Row::new("Offsets", 0).kids(offsets),
            Row::new("Edges", 0).kids(edges),
            Row::new("Occupied", 0).kids(occupied),
        ];
        // Рабочая куча живёт один проход и освобождается целиком. Она не
        // вызывает сборщик рекурсивно при обходе больших графов.
        let scratch = Heap::scratch();
        let result = GC
            .run_in(input, scratch)
            .map_err(|_| CollectError::Runtime)?;
        let [plan] = result.as_slice() else {
            return Err(CollectError::Runtime);
        };
        if plan.tag == "Invalid" {
            return Err(CollectError::Stale(
                *bad.get(plan.pos).ok_or(CollectError::Runtime)?,
            ));
        }
        if plan.tag != "Free"
            || plan.kids.windows(2).any(|w| w[0] >= w[1])
            || plan
                .kids
                .iter()
                .any(|&i| self.slots.get(i).is_none_or(|s| s.node.is_none()))
        {
            return Err(CollectError::Runtime);
        }
        for &index in &plan.kids {
            let slot = &mut self.slots[index];
            slot.node = None;
            self.stats.live -= 1;
            self.stats.freed += 1;
            // Исчерпанное поколение оставляем пустым навсегда.
            if let Some(next) = slot.generation.checked_add(1) {
                slot.generation = next;
                self.free.push(index)
            }
        }
        self.stats.cycles += 1;
        self.dirty = false;
        self.limit = plan.pos;
        Ok(self.stats)
    }

    /// Равенство коллекций остаётся структурным. Повторные пары завершают обход циклов.
    pub fn equal(&self, left: &Value, right: &Value) -> Result<bool, StaleHandle> {
        let mut todo = vec![(left, right)];
        let mut seen = HashSet::new();
        while let Some((a, b)) = todo.pop() {
            let (Some(x), Some(y)) = (a.handle(), b.handle()) else {
                if a != b {
                    return Ok(false);
                }
                continue;
            };
            match (a, b) {
                (Value::Object(i, _), Value::Object(j, _))
                | (Value::Closure(i, _), Value::Closure(j, _))
                    if i == j => {}
                (Value::List(_), Value::List(_)) | (Value::Dict(_), Value::Dict(_)) => (),
                _ => return Ok(false),
            }
            if !seen.insert((x, y)) {
                continue;
            }
            let lookup = |h| self.get(h).ok_or(StaleHandle(h));
            match (lookup(x)?, lookup(y)?) {
                (Node::List(a), Node::List(b)) if a.len() == b.len() => {
                    todo.extend(a.iter().zip(b))
                }
                (Node::Dict(a), Node::Dict(b)) | (Node::Fields(a), Node::Fields(b))
                    if a.len() == b.len() =>
                {
                    for ((k, v), (l, w)) in a.iter().zip(b) {
                        if k != l {
                            return Ok(false);
                        }
                        todo.push((v, w))
                    }
                }
                (Node::Env(a), Node::Env(b)) if a.len() == b.len() => {
                    for (&l, &r) in a.iter().zip(b) {
                        let (Node::Cell(v), Node::Cell(w)) = (lookup(l)?, lookup(r)?) else {
                            return Ok(false);
                        };
                        todo.push((v, w))
                    }
                }
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gc_cycle_and_stale_handle() {
        let mut heap = Heap::default();
        let a = heap.alloc(Node::List(vec![]));
        let b = heap.alloc(Node::List(vec![Value::List(a)]));
        let Node::List(items) = heap.get_mut(a).unwrap() else {
            panic!()
        };
        items.push(Value::List(b));
        assert_eq!(heap.collect([a]).unwrap().live, 2);
        assert_eq!(heap.collect([]).unwrap().live, 0);
        assert_eq!(heap.collect([]).unwrap().freed, 2);
        let fresh = heap.alloc(Node::Cell(Value::Bool(true)));
        assert_eq!(fresh.index, b.index);
        assert_ne!(fresh, b);
        assert!(heap.get(b).is_none());
        assert!(heap.get_mut(b).is_none());
        assert!(heap.collect([b]).is_err());
        assert!(heap.get(fresh).is_some());
        assert_eq!(heap.collect([fresh]).unwrap().freed, 2);
        assert!(Heap::default().get(fresh).is_none());
    }
    #[test]
    fn gc_capture_only_and_plateau() {
        let mut heap = Heap::default();
        let data = heap.alloc(Node::List(vec![Value::Bool(true)]));
        let cell = heap.alloc(Node::Cell(Value::List(data)));
        let env = heap.alloc(Node::Env(vec![cell]));
        for _ in 0..1000 {
            heap.alloc(Node::Cell(Value::Unit));
            let stats = heap.collect([env]).unwrap();
            assert_eq!((stats.live, stats.slots), (3, 4));
        }
        assert!(heap.get(data).is_some());
        assert_eq!(heap.collect([]).unwrap().freed, 1003);
    }
}

#[cfg(test)]
mod graph_tests {
    use super::*;

    #[test]
    fn gc_cycle_through_closure_on_every_allocation() {
        let mut heap = Heap::stress();
        for _ in 0..500 {
            let object = heap.alloc(Node::Fields(vec![]));
            heap.collect([object]).unwrap();
            let cell = heap.alloc(Node::Cell(Value::Object(0, object)));
            heap.collect([cell]).unwrap();
            let env = heap.alloc(Node::Env(vec![cell]));
            heap.collect([env]).unwrap();
            let Some(Node::Fields(fields)) = heap.get_mut(object) else {
                panic!()
            };
            fields.push(("callback".into(), Value::Closure(0, env)));
            assert_eq!(heap.collect([object]).unwrap().live, 3);
            assert_eq!(heap.collect([]).unwrap().live, 0);
            assert!(heap.get(cell).is_none());
        }
        let s = heap.stats();
        assert_eq!((s.allocations, s.freed, s.slots), (1500, 1500, 3));
    }

    #[test]
    fn gc_deep_chain_and_foreign_edge() {
        let mut heap = Heap::default();
        let mut other = Heap::default();
        let same = other.alloc(Node::Cell(Value::Unit));
        let mut head = heap.alloc(Node::List(vec![]));
        assert_eq!(head.index, same.index);
        assert!(other.get(head).is_none());
        for _ in 0..20_000 {
            head = heap.alloc(Node::List(vec![Value::List(head)]));
        }
        assert_eq!(heap.collect([head]).unwrap().live, 20_001);
        assert!(other.get(head).is_none());
        assert_eq!(heap.collect([]).unwrap().live, 0);

        let mut foreign = Heap::default();
        let bad = foreign.alloc(Node::List(vec![]));
        let kept = heap.alloc(Node::Cell(Value::Unit));
        let broken = heap.alloc(Node::List(vec![Value::List(bad)]));
        assert_eq!(
            heap.collect([broken]).unwrap_err(),
            CollectError::Stale(bad)
        );
        assert!(heap.get(kept).is_some());
        assert_eq!(heap.collect([kept]).unwrap().live, 1);
    }
}

#[test]
fn gc_ratato_matches_graph_reachability() {
    // Независимая проверка обхода на графах с циклами и общими потомками.
    for seed in 0..16 {
        let mut heap = Heap::default();
        let nodes: Vec<_> = (0..60).map(|_| heap.alloc(Node::List(vec![]))).collect();
        let mut graph = vec![vec![]; nodes.len()];
        for (i, edges) in graph.iter_mut().enumerate() {
            for j in 0..(i + seed) % 4 {
                edges.push((i * 17 + seed * 3 + j * 11) % nodes.len());
            }
            *heap.get_mut(nodes[i]).unwrap() =
                Node::List(edges.iter().map(|&n| Value::List(nodes[n])).collect());
        }
        let roots = [seed, seed + 20];
        let mut pending = roots.to_vec();
        let mut seen = HashSet::new();
        while let Some(i) = pending.pop() {
            if seen.insert(i) {
                pending.extend(&graph[i]);
            }
        }
        let stats = heap.collect(roots.map(|i| nodes[i])).unwrap();
        assert_eq!(stats.live, seen.len());
        for (i, h) in nodes.iter().enumerate() {
            assert_eq!(heap.get(*h).is_some(), seen.contains(&i));
        }
    }
}
