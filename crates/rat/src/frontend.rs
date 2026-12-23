//! Загрузчик фронтенда на Ratato и адаптер между его таблицей узлов и AST.
use crate::{
    ast::*,
    bytecode::{self, Code},
    diagnostic::{Diagnostic, LIMIT},
    gc::{Heap, Node},
    mir, parser, resolver,
    runtime::{Number, Value as V},
    source::{SourceId, Span},
    types, vm,
};
use num_traits::ToPrimitive;
use std::cell::RefCell;

const LEXER: &str = include_str!("../../../compiler/lexer.rat");
const PARSER: &str = include_str!("../../../compiler/parser.rat");
const START: Span = Span {
    source: SourceId(0),
    start: 0,
    end: 0,
};
struct Engine {
    code: Code,
    input: usize,
    mode: usize,
}
impl Engine {
    fn bootstrap() -> Result<Self, String> {
        // Встроенные модули объединяются только для начальной сборки. Никаких
        // импортов из рабочего каталога пользователя на этом шаге нет.
        let source = format!(
            "{}\n{}\nfn main(){{return analyze(\"__source__\",false)}}",
            LEXER, PARSER
        );
        let render = |d: Diagnostic| d.render("<bootstrap>", &source);
        let mut p = parser::parse_into(&source, SourceId(0), Program::default())
            .map_err(|mut es| render(es.remove(0)))?;
        // lexer.rat уже объединён с parser.rat. Разрешаем только стандартные импорты.
        for import in std::mem::take(&mut p.imports) {
            if import.path == "lexer" {
                continue;
            }
            let exports =
                crate::stdlib::exports(&import.path).ok_or("неизвестный модуль фронтенда")?;
            for name in import.names {
                let op = exports
                    .iter()
                    .find(|(n, _)| *n == name)
                    .ok_or("неизвестное имя импорта")?
                    .1;
                p.natives.insert((0, name), op);
            }
        }
        let h = resolver::resolve(&p).map_err(render)?;
        let typed = types::check(&h).map_err(render)?;
        let code = bytecode::assemble(mir::lower(&h, &typed), START).map_err(render)?;
        let input = code[0]
            .constants
            .iter()
            .position(|v| matches!(v,V::Str(x) if x=="__source__"))
            .ok_or("source")?;
        let mode = code[0]
            .constants
            .iter()
            .position(|v| matches!(v, V::Bool(false)))
            .ok_or("mode")?;
        Ok(Self { code, input, mode })
    }
    fn run(&mut self, text: &str, heap: &mut Heap, tokens: bool) -> Result<V, Diagnostic> {
        self.code[0].constants[self.mode] = V::Bool(tokens);
        self.code[0].constants[self.input] = V::Str(text.to_owned());
        let result = vm::frontend(heap, &self.code, START);
        self.code[0].constants[self.input] = V::Str(String::new());
        result
    }
}
thread_local! {static ENGINE:RefCell<Result<Engine,String>>=RefCell::new(Engine::bootstrap());}

fn string(v: &V) -> Option<&str> {
    if let V::Str(t) = v {
        Some(t)
    } else {
        None
    }
}
fn number(v: &V) -> Option<usize> {
    if let V::Number(Number::Int(n)) = v {
        n.to_usize()
    } else {
        None
    }
}
struct Output<'a> {
    heap: &'a Heap,
    offsets: Vec<usize>,
    source: SourceId,
}
impl<'a> Output<'a> {
    fn field(&self, v: &V, key: &str) -> Option<&'a V> {
        let Node::Fields(fs) = self.heap.get(v.handle()?)? else {
            return None;
        };
        fs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    fn list(&self, v: &V, key: &str) -> Option<&'a [V]> {
        let Node::List(xs) = self.heap.get(self.field(v, key)?.handle()?)? else {
            return None;
        };
        Some(xs)
    }
    fn text(&self, v: &V, key: &str) -> Option<&'a str> {
        string(self.field(v, key)?)
    }
    fn span(&self, v: &V) -> Option<Span> {
        let pos = |key| self.offsets.get(number(self.field(v, key)?)?).copied();
        Some(Span {
            source: self.source,
            start: pos("a")?,
            end: pos("b")?,
        })
    }
    fn errors(&self, result: &V) -> Option<Vec<Diagnostic>> {
        self.list(result, "errors")?
            .iter()
            .take(LIMIT)
            .map(|e| {
                let detail = self.text(e, "text")?;
                let (code, message) = match self.text(e, "tag")? {
                    "E001" => ("E001", "неожиданный символ"),
                    "E002" => ("E002", "закройте комментарий */"),
                    "E003" => ("E003", "закройте строку"),
                    "E004" => ("E004", "неизвестная escape-последовательность"),
                    "E005" => (
                        "E005",
                        match detail {
                            "close" => "закройте интерполяцию символом }",
                            "expr" => "некорректная интерполяция",
                            _ => "после $ нужно имя или выражение в фигурных скобках",
                        },
                    ),
                    "E011" => (
                        "E011",
                        match detail {
                            "empty" => "ожидалась функция fn",
                            "(" => "ожидалась (",
                            ")" => "ожидалась )",
                            "]" => "ожидалась ]",
                            "{" => "ожидалась {",
                            "}" => "ожидалась }",
                            ":" => "ожидалось двоеточие",
                            "in" => "ожидалось in",
                            "," => "ожидалась запятая",
                            "+" => "ожидалось ++ после имени счётчика",
                            "counter" => "ожидалось имя счётчика цикла",
                            "fn" => "ожидалась fn",
                            _ => "ожидался конец инструкции",
                        },
                    ),
                    "E012" => ("E012", "print требует один аргумент"),
                    "E013" => (
                        "E013",
                        if detail == "not" {
                            "заключите отрицание в скобки"
                        } else {
                            "ожидалось выражение"
                        },
                    ),
                    "E014" => ("E014", "ожидалось имя"),
                    "E015" => ("E015", "слева нужны имя, поле или индекс"),
                    "E016" => (
                        "E016",
                        match detail {
                            "lambda" => "слишком много вложенных лямбд",
                            "block" => "слишком много вложенных блоков",
                            _ => "слишком глубокое выражение",
                        },
                    ),
                    "E017" => ("E017", "разделите сравнения через and"),
                    "E018" => ("E018", "ожидалось имя параметра перед =>"),
                    "E019" => (
                        "E019",
                        if detail == "last" {
                            "default допустим только один раз в конце switch"
                        } else {
                            "ожидался case, default или }"
                        },
                    ),
                    "E021" => ("E021", "после test нужна строка с именем"),
                    "E027" => (
                        "E027",
                        "перенесите команды внутрь main или уберите обёртку fn main()",
                    ),
                    "E025" => (
                        "E025",
                        "поставьте { после заголовка блока и } после последней команды",
                    ),
                    "E026" => (
                        "E026",
                        "пишите функции перед командами программы и проверьте скобки",
                    ),
                    "E024" => ("E024", "для сравнения в if используйте == вместо ="),
                    "E022" => ("E022", "после try нужен except или finally"),
                    _ => return None,
                };
                Some(Diagnostic::new(self.span(e)?, code, message))
            })
            .collect()
    }
    fn decode(&self, result: &V, mut program: Program) -> Option<Program> {
        use ExprKind as E;
        use StmtKind as S;
        let mut arena = Vec::<Part>::new();
        for r in self.list(result, "rows")? {
            let tag = self.text(r, "tag")?;
            let text = self.text(r, "text")?.to_owned();
            let span = self.span(r)?;
            let kids = self
                .list(r, "kids")?
                .iter()
                .map(number)
                .collect::<Option<Vec<_>>>()?;
            let mut words = self
                .list(r, "words")?
                .iter()
                .map(|x| string(x).map(str::to_owned))
                .collect::<Option<Vec<_>>>()?;
            let mut refs = kids
                .iter()
                .map(|i| arena.get_mut(*i).map(std::mem::take))
                .collect::<Option<Vec<_>>>()?
                .into_iter();
            let first = refs.next().unwrap_or_default();
            let part = match tag {
                "Block" => Part::Block(
                    first
                        .iter()
                        .chain(refs)
                        .map(Part::stmt)
                        .collect::<Option<_>>()?,
                ),
                "Arm" => Part::Arm(match first {
                    Part::Block(b) => (None, b),
                    x => (Some(x.id()?), refs.next()?.block()?),
                }),
                "Handler" => Part::Handler(Handler {
                    name: text,
                    alias: words.pop(),
                    body: first.block()?,
                }),
                "Function" | "AsyncFunction" | "Test" => {
                    let f = Function {
                        asynchronous: tag == "AsyncFunction",
                        span,
                        name: text,
                        params: words,
                        body: first.block()?,
                    };
                    if tag == "Test" {
                        program.tests.push(f);
                        Part::Empty
                    } else {
                        let index = program.functions.len();
                        program.functions.push(f);
                        Part::Method(index)
                    }
                }
                "Class" => {
                    let methods = first
                        .iter()
                        .chain(refs)
                        .map(|m| {
                            let Part::Method(i) = m else { return None };
                            Some((
                                program.functions.get(i)?.name.split_once('.')?.1.to_owned(),
                                i,
                            ))
                        })
                        .collect::<Option<_>>()?;
                    program.classes.push(Class {
                        name: text,
                        parent: words.pop().filter(|n| !n.is_empty()),
                        ctor: program.functions.len(),
                        methods,
                    });
                    Part::Empty
                }
                "Import" => {
                    let (alias, names) = words.split_first()?;
                    program.imports.push(Import {
                        span,
                        path: text,
                        alias: alias.clone(),
                        names: names.to_vec(),
                    });
                    Part::Empty
                }
                "Return" | "Assert" | "Break" | "Continue" | "Print" | "Expr" | "Assign" | "If"
                | "CountedFor" | "While" | "For" | "Switch" | "Try" | "Throws" => {
                    let kind = match tag {
                        "Return" => S::Return(if matches!(first, Part::Empty) {
                            None
                        } else {
                            Some(first.id()?)
                        }),
                        "Assert" => S::Assert(first.id()?),
                        "Break" => S::Break,
                        "Continue" => S::Continue,
                        "Print" => S::Print(text),
                        "Expr" => S::Expr(first.id()?),
                        "Assign" => S::Assign(first.id()?, text, refs.next()?.id()?),
                        "If" => S::If(
                            first.id()?,
                            refs.next()?.block()?,
                            match refs.next() {
                                Some(b) => b.block()?,
                                None => vec![],
                            },
                        ),
                        "While" => S::While(first.id()?, refs.next()?.block()?),
                        "CountedFor" => program.counted_for(
                            span,
                            text,
                            first.id()?,
                            refs.next()?.id()?,
                            refs.next()?.block()?,
                        ),
                        "For" => S::For(text, first.id()?, refs.next()?.block()?),
                        "Throws" => S::Throws(text, first.block()?),
                        "Switch" => S::Switch(
                            first.id()?,
                            refs.map(|x| if let Part::Arm(a) = x { Some(a) } else { None })
                                .collect::<Option<_>>()?,
                        ),
                        "Try" => {
                            let mut handlers = vec![];
                            let mut cleanup = vec![];
                            for x in refs {
                                match x {
                                    Part::Handler(h) => handlers.push(h),
                                    Part::Block(b) => cleanup = b,
                                    _ => return None,
                                }
                            }
                            S::Try(first.block()?, handlers, cleanup)
                        }
                        _ => return None,
                    };
                    Part::Stmt(Stmt { span, kind })
                }
                _ => {
                    let kind = match tag {
                        "Ident" => E::Name(text),
                        "Int" => E::Int(text),
                        "Float" => E::Float(text),
                        "String" | "Piece" => E::Text(text),
                        "Keyword" if text == "None" => E::NoneLiteral,
                        "Keyword" => E::Bool(text == "true"),
                        "Group" => E::Group(first.id()?),
                        "Unary" => E::Unary(text, first.id()?),
                        "Binary" => E::Binary(first.id()?, text, refs.next()?.id()?),
                        "Call" => E::Call(first.id()?, refs.map(Part::id).collect::<Option<_>>()?),
                        "Index" => E::Index(first.id()?, refs.next()?.id()?),
                        "Field" => E::Field(first.id()?, text),
                        "Lambda" => E::Lambda(words, first.block()?),
                        "List" | "Dict" | "Template" => {
                            let ids = first
                                .iter()
                                .chain(refs)
                                .map(Part::id)
                                .collect::<Option<_>>()?;
                            match tag {
                                "List" => E::List(ids),
                                "Dict" => E::Dict(ids),
                                _ => E::Template(ids),
                            }
                        }
                        "New" => {
                            let mut base = None;
                            let mut fields = vec![];
                            for (n, x) in words.into_iter().zip(first.iter().chain(refs)) {
                                if n.is_empty() {
                                    base = Some(x.id()?)
                                } else {
                                    fields.push((n, x.id()?))
                                }
                            }
                            E::New(program.classes.len(), base, fields)
                        }
                        _ => return None,
                    };
                    let i = program.exprs.len();
                    program.exprs.push(Expr { span, kind });
                    Part::Id(i)
                }
            };
            arena.push(part)
        }
        Some(program)
    }
}
#[derive(Default)]
enum Part {
    #[default]
    Empty,
    Id(Id),
    Stmt(Stmt),
    Block(Vec<Stmt>),
    Arm((Option<Id>, Vec<Stmt>)),
    Handler(Handler),
    Method(usize),
}
impl Part {
    fn iter(self) -> impl Iterator<Item = Self> {
        (!matches!(self, Self::Empty)).then_some(self).into_iter()
    }
    fn id(self) -> Option<Id> {
        if let Self::Id(i) = self {
            Some(i)
        } else {
            None
        }
    }
    fn stmt(self) -> Option<Stmt> {
        if let Self::Stmt(x) = self {
            Some(x)
        } else {
            None
        }
    }
    fn block(self) -> Option<Vec<Stmt>> {
        if let Self::Block(x) = self {
            Some(x)
        } else {
            None
        }
    }
}
fn analyze<T>(
    text: &str,
    source: SourceId,
    tokens: bool,
    decode: impl FnOnce(&Output<'_>, &V) -> Option<T>,
) -> Result<T, Vec<Diagnostic>> {
    let mut heap = Heap::default();
    let invalid = || {
        vec![Diagnostic::new(
            Span { source, ..START },
            "E023",
            "ошибка фронтенда Ratato",
        )]
    };
    let result = ENGINE.with(|cell| {
        let mut cache = cell.borrow_mut();
        match &mut *cache {
            Ok(engine) => engine.run(text, &mut heap, tokens).map_err(|e| {
                eprintln!(
                    "Фронтенд Ratato, байт {}: {} {}",
                    e.span.start, e.code, e.message
                );
                invalid()
            }),
            Err(e) => {
                eprintln!("{e}");
                Err(invalid())
            }
        }
    })?;
    let view = Output {
        heap: &heap,
        offsets: text
            .char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect(),
        source,
    };
    let errors = view.errors(&result).ok_or_else(invalid)?;
    if !errors.is_empty() {
        return Err(errors);
    }
    decode(&view, &result).ok_or_else(invalid)
}
pub fn parse_into(text: &str, source: SourceId, p: Program) -> Result<Program, Vec<Diagnostic>> {
    analyze(text, source, false, |view, result| view.decode(result, p))
}
pub fn lex(source: SourceId, text: &str) -> Result<Vec<crate::token::Token<'_>>, Vec<Diagnostic>> {
    use crate::token::{Token, TokenKind::*};
    analyze(text, source, true, |view, result| {
        view.list(result, "ts")?
            .iter()
            .map(|t| {
                let span = view.span(t)?;
                let kind = match view.text(t, "tag")? {
                    "Ident" => Ident,
                    "Int" => Int,
                    "Float" => Float,
                    "Keyword" => Keyword,
                    "String" => String,
                    "Template" => Template,
                    "Symbol" => Symbol,
                    "Piece" => Piece,
                    "ExprEnd" => ExprEnd,
                    "Eos" => Eos,
                    "Eof" => Eof,
                    _ => return None,
                };
                let raw = text.get(span.start..span.end)?;
                let value = match kind {
                    Eos => "<EOS>",
                    Template => "<STR>",
                    Symbol => match view.text(t, "text")? {
                        "<EXPR>" => "<EXPR>",
                        "<END_EXPR>" => "<END_EXPR>",
                        "<END_STR>" => "<END_STR>",
                        _ => raw,
                    },
                    _ => raw,
                };
                Some(Token {
                    kind,
                    text: value,
                    span,
                })
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn compare(src: &str) {
        let id = SourceId(7);
        let old = crate::lexer::lex(id, src);
        let new = lex(id, src);
        assert_eq!(format!("{old:?}"), format!("{new:?}"), "tokens: {src:.100}");
        let old = parser::parse_into(src, id, Program::default());
        let new = parse_into(src, id, Program::default());
        assert_eq!(format!("{old:?}"), format!("{new:?}"), "AST: {src:.100}");
    }
    #[test]
    fn frontend_self_parse() {
        compare(LEXER);
        compare(PARSER);
    }
    #[test]
    fn frontend_guide() {
        let guide = include_str!("../../../docs/GUIDE.md");
        for block in guide.split("```ratato\n").skip(1) {
            compare(block.split_once("\n```").unwrap().0)
        }
    }
    #[test]
    fn frontend_depth_and_recovery() {
        compare("fn main(){if answer = \"да\" {print(1)}}");
        for input in [
            "(".repeat(80),
            "-".repeat(80),
            "f(".repeat(80),
            "1**".repeat(80),
            ")\n".repeat(25),
        ] {
            compare(&format!("fn main(){{{input}1}}"));
        }
        compare("fn main(){print(\"🐀\")\r\nprint(\"+\")\r\nprint(\":\")}");
        compare("fn main(){a=\"\"\nb=\"=>\"\nif b==\"{\"{return}}");
    }
    #[test]
    fn frontend_short_forms() {
        for src in [
            "fn main() {} extra",
            "print 1+2",
            "print (2+3)*4",
            "print read \"Кто? \".length",
            "print [1,2,3]",
            "}",
            "name=read \"Кто? \"\r\nprint \"Привет, $name!\"",
            "fn double(x) = 2*x\nprint double(5)",
            "if true\nprint 1\nelse if false\nprint 2\nelse\nprint 3\nend",
            "if true\nprint 1",
            "fn f(x)\nreturn x\nend\nprint f(2)",
            "for x in [1,2]\nif x==1\nprint x\nend\nend",
            "end = 3\nwhile end>0\nprint end\nend-=1\nend",
            "print \"end\" # end\nprint \"if read\"",
            "if true\n{print(1)}",
            "print 2\nfn f() = 1",
        ] {
            compare(src)
        }
    }
    #[test]
    fn frontend_equivalence() {
        for src in [
            "",
            "/*",
            "fn main(){a=)\nb=]}",
            "fn main(){print()}",
            "fn main(){a<b<c}",
            "fn main(){1=x}",
            "fn main(){🐀\r\n@}",
            "fn main(){a=2**3**2\r\nb=1/*🐀\r\n*/c}",
            "fn f(x){return x,x}",
            "fn main(){if x==\"=>\" {print(\"+\")} else if x==\"{\" {return} else {print(0)}}",
            "fn main(){try{1/0}except Error as e{print(e)}finally{print(1)}}",
            "fn main(){print(\"🐀 $x ${1+2}\\n\")}",
            "fn main(){print(\"a ${x\")}",
            "fn main(){print(\"\\q\")}",
            "from std.fs import read, write\nfn main(){read(\"x\")}",
            "class A(x) {fn f(){return x}} class B(y):A(y){z=2} fn main(){print(B(1).f())}",
            include_str!("../../../examples/dialog.rat"),
            include_str!("../../../examples/tasks.rat"),
            include_str!("../../../examples/parallel.rat"),
            include_str!("../../../examples/control.rat"),
            include_str!("../../../examples/target.rat"),
        ] {
            compare(src)
        }
    }
}
