use crate::source::Span;
pub type Id = usize;
#[derive(Debug, Default)]
pub struct Program {
    pub matrix_methods: std::collections::BTreeMap<usize, usize>,
    pub imports: Vec<Import>,
    pub tests: Vec<Function>,
    pub natives: std::collections::BTreeMap<(usize, String), crate::stdlib::Native>,
    pub links: std::collections::BTreeMap<(usize, String), usize>,
    pub classes: Vec<Class>,
    pub functions: Vec<Function>,
    pub exprs: Vec<Expr>,
}
#[derive(Debug, PartialEq)]
pub struct Function {
    pub asynchronous: bool,
    pub span: Span,
    pub name: String,
    pub params: Vec<String>,
    pub body: Vec<Stmt>,
}
#[derive(Debug, PartialEq)]
pub struct Stmt {
    pub span: Span,
    pub kind: StmtKind,
}
#[derive(Debug, PartialEq)]
pub enum StmtKind {
    Assert(Id),
    Throws(String, Vec<Stmt>),
    Try(Vec<Stmt>, Vec<Handler>, Vec<Stmt>),
    Break,
    Continue,
    While(Id, Vec<Stmt>),
    For(String, Id, Vec<Stmt>),
    Switch(Id, Vec<(Option<Id>, Vec<Stmt>)>),
    If(Id, Vec<Stmt>, Vec<Stmt>),
    Print(String),
    Assign(Id, String, Id),
    Expr(Id),
    Return(Option<Id>),
}
#[derive(Debug)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
}
#[derive(Debug, PartialEq)]
pub enum ExprKind {
    Lambda(Vec<String>, Vec<Stmt>),
    New(usize, Option<Id>, Vec<(String, Id)>),
    Name(String),
    Int(String),
    Float(String),
    Text(String),
    Bool(bool),
    NoneLiteral,
    List(Vec<Id>),
    Dict(Vec<Id>),
    Template(Vec<Id>),
    Group(Id),
    Unary(String, Id),
    Binary(Id, String, Id),
    Call(Id, Vec<Id>),
    Index(Id, Id),
    Field(Id, String),
}

#[derive(Debug)]
pub struct Class {
    pub name: String,
    pub parent: Option<String>,
    pub ctor: usize,
    pub methods: Vec<(String, usize)>,
}

#[derive(Debug)]
pub struct Import {
    pub span: Span,
    pub path: String,
    pub alias: String,
    pub names: Vec<String>,
}
#[derive(Debug, PartialEq)]
pub struct Handler {
    pub name: String,
    pub alias: Option<String>,
    pub body: Vec<Stmt>,
}

// Одна привязка для счётчика. Шаг в начале следующего прохода
// выполняется и после continue, но пропускается при break и return.
impl Program {
    pub fn counted_for(
        &mut self,
        span: Span,
        name: String,
        initial: Id,
        condition: Id,
        body: Vec<Stmt>,
    ) -> StmtKind {
        use ExprKind as E;
        use StmtKind as S;
        let mut expr = |kind| {
            let id = self.exprs.len();
            self.exprs.push(Expr { span, kind });
            id
        };
        let stmt = |kind| Stmt { span, kind };
        let first = || E::Name(format!("$first{}", span.start));
        let init = stmt(S::Assign(expr(first()), "=".into(), expr(E::Bool(true))));
        let clear = stmt(S::Assign(expr(first()), "=".into(), expr(E::Bool(false))));
        let step = stmt(S::Assign(
            expr(E::Name(name.clone())),
            "+=".into(),
            expr(E::Int("1".into())),
        ));
        let advance = stmt(S::If(expr(first()), vec![clear], vec![step]));
        let check = stmt(S::If(condition, body, vec![stmt(S::Break)]));
        let cycle = stmt(S::While(expr(E::Bool(true)), vec![advance, check]));
        S::For(name, expr(E::List(vec![initial])), vec![init, cycle])
    }
}
