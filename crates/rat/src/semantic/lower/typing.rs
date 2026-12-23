//! Передаёт HIR проверке типов и восстанавливает таблицу специализаций.
use super::*;
static PASS: Pass = Pass(
    include_str!("../../../../../compiler/types.rat"),
    OnceLock::new(),
);
pub fn check(h: &hir::Hir<'_>) -> Result<Typed> {
    let mut input = Input::default();
    for id in 0..h.expressions.len() {
        input.ids.insert(id, id);
    }
    for id in 0..h.expressions.len() {
        input.expression(h, id);
    }
    let mut functions = vec![];
    for f in &h.functions {
        let mut params = vec![f.params];
        params.extend(f.captures.iter().map(|x| x.0));
        let header = Row::new("Function", input.pos(f.span, NONE))
            .text(if f.asynchronous { "async" } else { "" })
            .pair(f.slots, input.body(&f.body))
            .kids(params);
        functions.push(push(&mut input.rows, header));
    }
    let mut classes = vec![];
    for c in &h.classes {
        let links = push(
            &mut input.rows,
            Row::new("Overrides", 0).kids(c.overrides.iter().flat_map(|(&k, &v)| [k, v]).collect()),
        );
        let (names, ids) = c.methods.iter().map(|(n, &f)| (n.clone(), f)).unzip();
        classes.push(push(
            &mut input.rows,
            Row::new("Class", 0)
                .pair(links, NONE)
                .words(names)
                .kids(ids),
        ))
    }
    let layouts = push(&mut input.rows, Row::new("Classes", 0).kids(classes));
    input
        .rows
        .push(Row::new("Module", 0).pair(h.entry, layouts).kids(functions));
    let mut out = PASS.run(input.rows)?;
    let meta = out.pop().ok_or_else(invalid)?;
    if meta.tag != "Done" {
        return Err(diagnostic(input.positions[meta.pos].0, &meta.tag));
    }
    // Каждый составной тип ссылается только на предыдущие строки.
    let mut table: Vec<Ty> = vec![];
    let mut typed = Typed::default();
    for (i, row) in out.into_iter().enumerate() {
        let get = |id: usize| table.get(id).cloned().ok_or_else(invalid);
        let parts = || {
            row.kids
                .iter()
                .copied()
                .map(get)
                .collect::<Result<Vec<_>>>()
        };
        let inner = || get(*row.kids.first().ok_or_else(invalid)?).map(Box::new);
        if i < meta.a {
            table.push(match row.tag.as_str() {
                "Var" => Ty::Var(types::TyVar(row.b)),
                "Int" => Ty::Int,
                "Float" => Ty::Float,
                "Str" => Ty::Str,
                "Unit" => Ty::Unit,
                "Bool" => Ty::Bool,
                "Json" => Ty::Json,
                "Optional" => Ty::Optional(inner()?),
                "List" => Ty::List(inner()?),
                "Dict" => Ty::Dict(inner()?),
                "Task" => Ty::Task(inner()?),
                "Object" => Ty::Object(row.a, row.words.into_iter().zip(parts()?).collect()),
                "Closure" => Ty::Closure(row.a, parts()?),
                _ => return Err(invalid()),
            });
        } else if row.tag == "Instance" {
            typed.instances.push(Instance {
                function: row.a,
                locals: parts()?,
                result: get(row.b)?,
                expressions: HashMap::new(),
                calls: HashMap::new(),
            });
        } else if row.tag == "Expression" {
            let inst = typed.instances.last_mut().ok_or_else(invalid)?;
            inst.expressions.insert(row.pos, get(row.a)?);
            if let Some(target) = opt(row.b) {
                inst.calls.insert(row.pos, target);
            }
        } else {
            return Err(invalid());
        }
    }
    Ok(typed)
}
fn diagnostic(span: Span, reason: &str) -> Diagnostic {
    let (code, message) = match reason {
        "cycle" => ("E203", "циклический тип"),
        "unknown" => ("E203", "тип не определён, проверьте рекурсивный возврат"),
        "limit" => ("E206", "достигнут предел специализации"),
        "depth" => ("E206", "слишком глубокая специализация"),
        "arity" => ("E204", "неверное число аргументов"),
        "paths" => ("E201", "не все пути возвращают значение"),
        "assertBool" => ("E201", "assert требует bool"),
        "range" => ("E201", "range требует целые числа"),
        "counter" => ("E201", "счётчик должен быть int"),
        "whileBool" => ("E201", "после while нужна проверка, например count < 5"),
        "assign" => (
            "E201",
            "у переменной уже есть другой тип. Для нового значения выберите другое имя",
        ),
        "returnType" => ("E201", "несовместимые типы возврата"),
        "ifBool" => (
            "E201",
            "в if нужна проверка с ответом true или false, например answer == \"да\"",
        ),
        "parentField" => ("E201", "тип поля родителя изменился"),
        "field" => ("E106", "неизвестное поле"),
        "write" => ("E201", "тип поля изменился"),
        "method" => ("E209", "метод отсутствует у этого типа"),
        "override" => ("E208", "переопределение меняет тип результата"),
        "asyncMap" => ("E210", "для map нужна обычная функция"),
        "filter" => ("E201", "в filter нужна проверка, например x => x > 0"),
        "reduce" => ("E201", "тип накопителя изменился"),
        "wait" => ("E210", "дождитесь ответа: print(await task)"),
        "sleep" => ("E201", "укажите время в целых миллисекундах"),
        "task" => ("E210", "здесь нужна задача, например await sleep(100)"),
        "call" => (
            "E210",
            "после parallel вызовите функцию, например parallel square(3)",
        ),
        "twice" => ("E210", "async уже запускает задачу"),
        "notBool" => ("E201", "отрицание требует bool"),
        "item" => ("E201", "проверьте тип коллекции, ключа или индекса"),
        "key" => ("E201", "ключ словаря должен быть строкой"),
        "elements" => ("E201", "элементы коллекции должны иметь одинаковый тип"),
        "push" => ("E201", "push меняет тип элементов"),
        "index" => ("E201", "для списка и строки нужен int, для словаря str"),
        "set" => ("E201", "присваивание меняет тип элементов"),
        "compare" => ("E201", "несовместимые типы при сравнении"),
        "bool" => ("E201", "ожидался bool"),
        "operands" => ("E201", "несовместимые операнды"),
        "bad" => (
            "E201",
            "эти значения нельзя использовать вместе. Проверьте числа и кавычки",
        ),
        "optional" => ("E202", "сначала проверьте значение через != None"),
        "capture" => (
            "E211",
            "не меняйте внешнюю переменную в параллельной задаче, верните результат",
        ),
        "prompt" => (
            "E201",
            "подсказка read должна быть строкой, например read(\"Имя? \")",
        ),
        "native" => ("E201", "неверный тип аргумента стандартной функции"),
        _ => return invalid(),
    };
    Diagnostic::new(span, code, message)
}
