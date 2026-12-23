use crate::{
    ast::*,
    diagnostic::{Diagnostic, LIMIT},
    lexer,
    source::{SourceId, Span},
    token::{assignment, precedence, Token, TokenKind},
};
use ExprKind::*;
type Result<T> = std::result::Result<T, Diagnostic>;
struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    i: usize,
    p: Program,
    nesting: usize,
    errors: Vec<Diagnostic>,
}
#[cfg(test)]
pub fn parse(s: &str) -> std::result::Result<Program, Vec<Diagnostic>> {
    parse_into(s, SourceId(0), Program::default())
}
pub fn parse_into(
    s: &str,
    source: SourceId,
    p: Program,
) -> std::result::Result<Program, Vec<Diagnostic>> {
    let mut a = Parser {
        tokens: lexer::lex(source, s)?,
        i: 0,
        p,
        nesting: 0,
        errors: vec![],
    };
    let mut has_main = false;
    while !a.eof() && a.errors.len() < LIMIT {
        let start = a.i;
        let item = if matches!(a.t().text, "import" | "from") {
            a.import()
        } else if a.t().text == "test" {
            a.test()
        } else if a.t().text == "class" {
            a.class()
        } else if matches!(a.t().text, "fn" | "async") {
            a.function().map(|f| {
                has_main |= f.name == "main";
                a.p.functions.push(f)
            })
        } else if has_main {
            Err(a.error(
                "E027",
                "перенесите команды внутрь main или уберите обёртку fn main()",
            ))
        } else {
            let from = a.t().span;
            a.statements(0, false).and_then(|body| {
                if !a.eof() {
                    return Err(a.error(
                        "E026",
                        "пишите функции перед командами программы и проверьте скобки",
                    ));
                }
                a.p.functions.push(Function {
                    name: "main".into(),
                    params: vec![],
                    body,
                    span: a.range(from),
                    asynchronous: false,
                });
                Ok(())
            })
        };
        match item {
            Ok(()) => (),
            Err(e) => {
                a.errors.push(e);
                if a.i == start {
                    a.i += 1
                }
                while !a.eof() && a.t().text != "fn" {
                    a.i += 1
                }
            }
        }
    }
    if a.p.functions.is_empty()
        && a.p.tests.is_empty()
        && a.p.imports.is_empty()
        && a.errors.is_empty()
    {
        a.errors.push(a.error("E011", "ожидалась функция fn"))
    }
    a.errors.truncate(LIMIT);
    if a.errors.is_empty() {
        Ok(a.p)
    } else {
        Err(a.errors)
    }
}
impl<'a> Parser<'a> {
    fn t(&self) -> Token<'a> {
        self.tokens[self.i]
    }
    fn eof(&self) -> bool {
        self.t().kind == TokenKind::Eof
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.t().text == s {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn error(&self, code: &'static str, msg: &'static str) -> Diagnostic {
        Diagnostic::new(self.t().span, code, msg)
    }
    fn expect(&mut self, s: &str) -> Result<()> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(self.error(
                "E011",
                match s {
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
            ))
        }
    }
    fn name(&mut self) -> Result<String> {
        let t = self.t();
        if t.kind != TokenKind::Ident {
            return Err(self.error("E014", "ожидалось имя"));
        }
        self.i += 1;
        Ok(t.text.into())
    }
    fn range(&self, start: Span) -> Span {
        start.through(self.tokens[self.i - 1].span)
    }
    fn params(&mut self) -> Result<Vec<String>> {
        self.expect("(")?;
        let mut params = vec![];
        if !self.eat(")") {
            loop {
                params.push(self.name()?);
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(")")?
        }
        Ok(params)
    }
    fn class(&mut self) -> Result<()> {
        let start = self.t().span;
        self.expect("class")?;
        let name = self.name()?;
        let params = self.params()?;
        let mut fields = vec![];
        for n in &params {
            let id = self.node(start, Name(n.clone()));
            fields.push((n.clone(), id))
        }
        let mut parent = None;
        let mut base = None;
        if self.eat(":") {
            let t = self.t();
            let n = self.name()?;
            let c = self.node(t.span, Name(n.clone()));
            self.expect("(")?;
            let args = self.items(")", 0)?;
            parent = Some(n);
            base = Some(self.node(t.span, Call(c, args)));
        }
        self.eat("<EOS>");
        self.expect("{")?;
        let mut methods = vec![];
        while !self.eat("}") {
            if matches!(self.t().text, "fn" | "async") {
                let mut f = self.function()?;
                methods.push((f.name.clone(), self.p.functions.len()));
                f.name = format!("{}.{}", name, f.name);
                f.params.insert(0, "self".into());
                self.p.functions.push(f);
            } else {
                let n = self.name()?;
                self.expect("=")?;
                let value = self.expr(1, 0)?;
                self.expect("<EOS>")?;
                fields.push((n, value))
            }
        }
        let span = self.range(start);
        let id = self.node(start, New(self.p.classes.len(), base, fields));
        self.p.classes.push(Class {
            name: name.clone(),
            parent,
            ctor: self.p.functions.len(),
            methods,
        });
        self.p.functions.push(Function {
            asynchronous: false,
            name,
            span,
            params,
            body: vec![Stmt {
                span,
                kind: StmtKind::Return(Some(id)),
            }],
        });
        Ok(())
    }
    fn lambda(&mut self, d: usize) -> Result<Vec<Stmt>> {
        if self.nesting >= 24 {
            return Err(self.error("E016", "слишком много вложенных лямбд"));
        }
        self.nesting += 1;
        let body = if self.t().text == "{" {
            self.block(d)?
        } else {
            let start = self.t().span;
            let x = self.expr(1, d)?;
            vec![Stmt {
                span: self.range(start),
                kind: StmtKind::Return(Some(x)),
            }]
        };
        self.nesting -= 1;
        Ok(body)
    }
    fn lambda_head(&self) -> bool {
        let mut tokens = self.tokens.iter().skip(self.i + 1);
        for t in tokens.by_ref() {
            if t.text == ")" {
                break;
            }
            if t.kind != TokenKind::Ident && t.text != "," {
                return false;
            }
        }
        tokens.next().is_some_and(|t| t.text == "=>")
    }
    fn import(&mut self) -> Result<()> {
        let start = self.t().span;
        let from = self.eat("from");
        if !from {
            self.expect("import")?
        }
        let mut path = self.name()?;
        while self.eat(".") {
            path.push('.');
            path.push_str(&self.name()?)
        }
        let mut names = vec![];
        let alias = if from {
            self.expect("import")?;
            loop {
                names.push(self.name()?);
                if !self.eat(",") {
                    break;
                }
            }
            String::new()
        } else if self.eat("as") {
            self.name()?
        } else {
            path.clone()
        };
        let span = self.range(start);
        self.expect("<EOS>")?;
        self.p.imports.push(Import {
            span,
            path,
            alias,
            names,
        });
        Ok(())
    }
    fn test(&mut self) -> Result<()> {
        let start = self.t().span;
        self.i += 1;
        let t = self.t();
        if t.kind != TokenKind::String {
            return Err(self.error("E021", "после test нужна строка с именем"));
        }
        let name = unescape(&t.text[1..t.text.len() - 1]);
        self.i += 1;
        let body = self.block(0)?;
        self.p.tests.push(Function {
            asynchronous: false,
            span: self.range(start),
            name,
            params: vec![],
            body,
        });
        Ok(())
    }
    fn function(&mut self) -> Result<Function> {
        let start = self.t().span;
        let asynchronous = self.eat("async");
        self.expect("fn")?;
        let name = self.name()?;
        let params = self.params()?;
        let body = if self.eat("=") {
            let from = self.t().span;
            let value = self.expr(1, 0)?;
            let span = self.range(from);
            self.expect("<EOS>")?;
            vec![Stmt {
                span,
                kind: StmtKind::Return(Some(value)),
            }]
        } else {
            self.block(0)?
        };
        Ok(Function {
            asynchronous,
            name,
            params,
            body,
            span: self.range(start),
        })
    }
    fn block(&mut self, depth: usize) -> Result<Vec<Stmt>> {
        self.read_block(depth, false)
    }
    fn read_block(&mut self, depth: usize, allow_else: bool) -> Result<Vec<Stmt>> {
        if depth >= 32 {
            return Err(self.error("E016", "слишком много вложенных блоков"));
        }
        if self.eat("<EOS>") && self.t().text != "{" {
            let lines = self.statements(depth, true)?;
            if allow_else && self.t().text == "else" {
                return Ok(lines);
            }
            if !self.eat("end") {
                return Err(self.error(
                    "E025",
                    "поставьте { после заголовка блока и } после последней команды",
                ));
            }
            self.expect("<EOS>")?;
            return Ok(lines);
        }
        self.expect("{")?;
        let body = self.statements(depth, false)?;
        self.expect("}")?;
        Ok(body)
    }
    fn statements(&mut self, depth: usize, plain: bool) -> Result<Vec<Stmt>> {
        if depth >= 32 {
            return Err(self.error("E016", "слишком много вложенных блоков"));
        }
        let mut body = vec![];
        while !self.eof()
            && !matches!(self.t().text, "}" | "case" | "default" | "fn")
            && self.errors.len() < LIMIT
        {
            if plain
                && (self.t().text == "else"
                    || (self.t().text == "end" && self.tokens[self.i + 1].kind == TokenKind::Eos))
            {
                break;
            }
            let start = self.t().span;
            if self.eat("while") {
                let condition = self.expr(1, 0)?;
                let block = self.block(depth + 1)?;
                body.push(Stmt {
                    span: self.range(start),
                    kind: StmtKind::While(condition, block),
                });
                continue;
            }
            if self.eat("for") {
                let name = self.name()?;
                if self.eat("=") {
                    let initial = self.expr(1, 0)?;
                    self.expect(",")?;
                    let condition = self.expr(1, 0)?;
                    self.expect(",")?;
                    if self.t().text != name {
                        return Err(self.error("E011", "ожидалось имя счётчика цикла"));
                    }
                    self.i += 1;
                    self.expect("+")?;
                    self.expect("+")?;
                    let block = self.block(depth + 1)?;
                    let span = self.range(start);
                    body.push(Stmt {
                        span,
                        kind: self.p.counted_for(span, name, initial, condition, block),
                    });
                    continue;
                }
                self.expect("in")?;
                let iter = self.expr(1, 0)?;
                let block = self.block(depth + 1)?;
                body.push(Stmt {
                    span: self.range(start),
                    kind: StmtKind::For(name, iter, block),
                });
                continue;
            }
            if self.eat("switch") {
                let key = self.expr(1, 0)?;
                self.eat("<EOS>");
                self.expect("{")?;
                let mut arms = vec![];
                let mut default = false;
                while !self.eat("}") {
                    if default {
                        return Err(
                            self.error("E019", "default допустим только один раз в конце switch")
                        );
                    }
                    let label = if self.eat("case") {
                        Some(self.expr(1, 0)?)
                    } else if self.eat("default") {
                        default = true;
                        None
                    } else {
                        return Err(self.error("E019", "ожидался case, default или }"));
                    };
                    self.expect(":")?;
                    arms.push((label, self.statements(depth + 1, false)?));
                }
                body.push(Stmt {
                    span: self.range(start),
                    kind: StmtKind::Switch(key, arms),
                });
                continue;
            }
            if self.eat("try") {
                let block = self.block(depth + 1)?;
                let mut handlers = vec![];
                while self.eat("except") {
                    let name = self.name()?;
                    let alias = if self.eat("as") {
                        Some(self.name()?)
                    } else {
                        None
                    };
                    handlers.push(Handler {
                        name,
                        alias,
                        body: self.block(depth + 1)?,
                    })
                }
                let cleanup = if self.eat("finally") {
                    self.block(depth + 1)?
                } else if handlers.is_empty() {
                    return Err(self.error("E022", "после try нужен except или finally"));
                } else {
                    vec![]
                };
                body.push(Stmt {
                    span: self.range(start),
                    kind: StmtKind::Try(block, handlers, cleanup),
                });
                continue;
            }
            if self.t().text == "assert"
                && self
                    .tokens
                    .get(self.i + 1)
                    .is_some_and(|t| t.text == "throws")
            {
                self.i += 2;
                let name = self.name()?;
                let block = self.block(depth + 1)?;
                body.push(Stmt {
                    span: self.range(start),
                    kind: StmtKind::Throws(name, block),
                });
                continue;
            }
            if self.t().text == "if" {
                body.push(self.conditional(depth)?);
                continue;
            }
            match self.statement().and_then(|s| {
                self.expect("<EOS>")?;
                Ok(s)
            }) {
                Ok(s) => body.push(s),
                Err(e) => {
                    self.errors.push(e);
                    while !self.eof() && !matches!(self.t().text, "}" | "<EOS>" | "fn") {
                        self.i += 1
                    }
                    self.eat("<EOS>");
                }
            }
        }
        Ok(body)
    }
    fn conditional(&mut self, depth: usize) -> Result<Stmt> {
        let start = self.t().span;
        self.expect("if")?;
        let id = self.expr(1, 0)?;
        if self.t().text == "=" {
            return Err(self.error("E024", "для сравнения в if используйте == вместо ="));
        }
        let yes = self.read_block(depth + 1, true)?;
        let no = if self.eat("else") {
            if self.t().text == "if" {
                vec![self.conditional(depth + 1)?]
            } else {
                self.block(depth + 1)?
            }
        } else {
            vec![]
        };
        Ok(Stmt {
            span: self.range(start),
            kind: StmtKind::If(id, yes, no),
        })
    }
    fn sized(&mut self, start: Span, d: usize, kind: &str) -> Result<ExprKind> {
        self.expect("$")?;
        self.expect("size")?;
        self.expect(":")?;
        let callee = self.node(start, Name(kind.into()));
        let count = self.expr(1, d)?;
        self.expect("]")?;
        Ok(Call(callee, vec![count]))
    }
    fn statement(&mut self) -> Result<Stmt> {
        let start = self.t().span;
        let kind = if self.t().kind == TokenKind::Ident
            && self.tokens[self.i + 1].text == "["
            && self.tokens[self.i + 2].text == ","
        {
            let name = self.name()?;
            let lhs = self.node(start, Name(name));
            self.i += 2;
            self.expect("]")?;
            self.expect("=")?;
            let pos = self.t().span;
            self.expect("[")?;
            let rhs = self.sized(pos, 1, "#matrix")?;
            StmtKind::Assign(lhs, "=".into(), self.node(pos, rhs))
        } else if self.eat("assert") {
            StmtKind::Assert(self.expr(1, 0)?)
        } else if self.eat("break") {
            StmtKind::Break
        } else if self.eat("continue") {
            StmtKind::Continue
        } else if self.eat("return") {
            StmtKind::Return(if self.t().kind == TokenKind::Eos {
                None
            } else {
                Some(self.expr(1, 0)?)
            })
        } else {
            if self.t().text == "println" && self.tokens[self.i + 1].kind == TokenKind::Eos {
                self.i += 1;
                return Ok(Stmt {
                    span: self.range(start),
                    kind: StmtKind::Print(String::new()),
                });
            }
            let left = if matches!(self.t().text, "print" | "println")
                && !assignment(self.tokens[self.i + 1].text)
                && !(self.t().span.end == self.tokens[self.i + 1].span.start
                    && matches!(self.tokens[self.i + 1].text, "(" | "["))
                && !matches!(self.tokens[self.i + 1].text, "." | "<EOS>" | "")
            {
                self.i += 1;
                let callee = self.node(start, Name(self.tokens[self.i - 1].text.into()));
                let arg = self.expr(1, 0)?;
                self.node(start, Call(callee, vec![arg]))
            } else {
                self.expr(1, 0)?
            };
            let op = self.t().text;
            if assignment(op) {
                if !matches!(self.p.exprs[left].kind, Name(_) | Index(..) | Field(..)) {
                    return Err(self.error("E015", "слева нужны имя, поле или индекс"));
                }
                self.i += 1;
                StmtKind::Assign(left, op.into(), self.expr(1, 0)?)
            } else {
                self.expression_statement(left)?
            }
        };
        Ok(Stmt {
            span: self.range(start),
            kind,
        })
    }
    fn expression_statement(&self, id: Id) -> Result<StmtKind> {
        if let Call(callee, args) = &self.p.exprs[id].kind {
            if matches!(&self.p.exprs[*callee].kind,Name(n) if n=="print" || n=="println") {
                if args.is_empty() && matches!(&self.p.exprs[*callee].kind,Name(n) if n=="println")
                {
                    return Ok(StmtKind::Print(String::new()));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        self.p.exprs[id].span,
                        "E012",
                        "print требует один аргумент",
                    ));
                }
                if let Text(value) = &self.p.exprs[args[0]].kind {
                    if matches!(&self.p.exprs[*callee].kind,Name(n) if n=="println") {
                        return Ok(StmtKind::Print(value.clone()));
                    }
                }
            }
        }
        Ok(StmtKind::Expr(id))
    }
    fn node(&mut self, start: Span, kind: ExprKind) -> Id {
        let id = self.p.exprs.len();
        self.p.exprs.push(Expr {
            span: self.range(start),
            kind,
        });
        id
    }
    fn items(&mut self, end: &str, d: usize) -> Result<Vec<Id>> {
        let mut args = vec![];
        while !self.eat(end) {
            args.push(self.expr(1, d)?);
            if !self.eat(",") {
                self.expect(end)?;
                break;
            }
        }
        Ok(args)
    }
    fn expr(&mut self, min: u8, depth: usize) -> Result<Id> {
        if depth >= 64 {
            return Err(self.error("E016", "слишком глубокое выражение"));
        }
        let d = depth + 1;
        let t = self.t();
        let start = t.span;
        let kind = match t.text {
            "read"
                if matches!(
                    self.tokens[self.i + 1].kind,
                    TokenKind::String | TokenKind::Template
                ) =>
            {
                self.i += 1;
                let callee = self.node(start, Name("read".into()));
                let arg = self.expr(11, d)?;
                Call(callee, vec![arg])
            }
            "<STR>" => {
                self.i += 1;
                let mut parts = vec![];
                while self.t().kind != TokenKind::Symbol || self.t().text != "<END_STR>" {
                    let seg = self.t();
                    match seg.kind {
                        TokenKind::Piece => {
                            self.i += 1;
                            parts.push(self.node(seg.span, Text(unescape(seg.text))))
                        }
                        TokenKind::Ident => {
                            self.i += 1;
                            parts.push(self.node(seg.span, Name(seg.text.into())))
                        }
                        _ => {
                            if !self.eat("<EXPR>") {
                                return Err(self.error("E005", "некорректная интерполяция"));
                            }
                            parts.push(self.expr(1, d)?);
                            self.expect("<END_EXPR>")?
                        }
                    }
                }
                self.i += 1;
                Template(parts)
            }
            "{" => {
                self.i += 1;
                let mut entries = vec![];
                while !self.eat("}") {
                    entries.push(self.expr(1, d)?);
                    self.expect(":")?;
                    entries.push(self.expr(1, d)?);
                    if !self.eat(",") {
                        self.expect("}")?;
                        break;
                    }
                }
                Dict(entries)
            }
            "(" if min == 1 && self.lambda_head() => {
                let names = self.params()?;
                self.expect("=>")?;
                Lambda(names, self.lambda(d)?)
            }
            "(" | "[" => {
                self.i += 1;
                if t.text == "[" {
                    if self.t().text == "$" {
                        self.sized(start, d, "#zeros")?
                    } else {
                        List(self.items("]", d)?)
                    }
                } else {
                    let x = self.expr(1, d)?;
                    self.expect(")")?;
                    Group(x)
                }
            }
            "await" | "parallel" => {
                self.i += 1;
                Unary(t.text.into(), self.expr(10, d)?)
            }
            "+" | "-" | "!" | "not" => {
                let bp = if matches!(t.text, "!" | "not") { 4 } else { 8 };
                if bp == 4 && min > 4 {
                    return Err(self.error("E013", "заключите отрицание в скобки"));
                }
                self.i += 1;
                Unary(t.text.into(), self.expr(bp, d)?)
            }
            _ => {
                let k = match t.kind {
                    TokenKind::Ident => Name(t.text.into()),
                    TokenKind::Int => Int(t.text.into()),
                    TokenKind::Float => Float(t.text.into()),
                    TokenKind::String => Text(unescape(&t.text[1..t.text.len() - 1])),
                    _ => match t.text {
                        "true" | "false" => Bool(t.text == "true"),
                        "None" => NoneLiteral,
                        _ => return Err(self.error("E013", "ожидалось выражение")),
                    },
                };
                self.i += 1;
                k
            }
        };
        let mut left = self.node(start, kind);
        // Короткий read получает только строку. Следующие операции относятся к ответу.
        if min == 11 {
            return Ok(left);
        }
        let mut compared = false;
        loop {
            let op = self.t().text;
            let next = match op {
                "(" => {
                    self.i += 1;
                    Call(left, self.items(")", d)?)
                }
                "[" => {
                    self.i += 1;
                    let mut index = self.expr(1, d)?;
                    if self.eat(",") {
                        left = self.node(start, Index(left, index));
                        index = self.expr(1, d)?;
                    }
                    self.expect("]")?;
                    Index(left, index)
                }
                "." => {
                    self.i += 1;
                    Field(
                        left,
                        if self.t().text == "(" {
                            "#range".into()
                        } else {
                            self.name()?
                        },
                    )
                }
                _ => {
                    let bp = precedence(op);
                    if bp < min {
                        break;
                    }
                    if bp == 5 {
                        if compared {
                            return Err(self.error("E017", "разделите сравнения через and"));
                        }
                        compared = true
                    }
                    if bp == 1 && !matches!(self.p.exprs[left].kind, Name(_)) {
                        return Err(self.error("E018", "ожидалось имя параметра перед =>"));
                    }
                    self.i += 1;
                    if bp == 1 {
                        let Name(name) = &self.p.exprs[left].kind else {
                            return Err(self.error("E018", "ожидалось имя"));
                        };
                        Lambda(vec![name.clone()], self.lambda(d)?)
                    } else {
                        let right = self.expr(if bp == 9 { bp } else { bp + 1 }, d)?;
                        Binary(left, op.into(), right)
                    }
                }
            };
            left = self.node(start, next)
        }
        Ok(left)
    }
}
fn unescape(raw: &str) -> String {
    let mut value = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(ch) = chars.next() {
                value.push(match ch {
                    'n' => '\n',
                    't' => '\t',
                    _ => ch,
                })
            }
        } else {
            value.push(c)
        }
    }
    value
}
