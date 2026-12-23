use crate::{ast::Id, source::Span};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SymbolId(pub usize);
#[derive(Debug)]
pub struct Hir<'a> {
    pub matrix_methods: std::collections::BTreeMap<usize, usize>,
    pub functions: Vec<Function>,
    pub expressions: Vec<Expr<'a>>,
    pub classes: Vec<crate::classes::Layout>,
    pub entry: usize,
}
#[derive(Debug)]
pub struct Function {
    pub asynchronous: bool,
    pub captures: Vec<SymbolId>,
    pub params: usize,
    pub slots: usize,
    pub body: Vec<Stmt>,
    pub span: Span,
}
#[derive(Debug)]
pub struct Stmt {
    pub kind: Statement,
    pub span: Span,
}
#[derive(Debug)]
pub enum Statement {
    Assert(Id),
    Try(Vec<Stmt>, Vec<Handler>, Vec<Stmt>),
    Break,
    Continue,
    While(Id, Vec<Stmt>),
    For(SymbolId, [Id; 3], Vec<Stmt>),
    Switch(Id, Vec<(Option<Id>, Vec<Stmt>)>),
    Bind(SymbolId, Id),
    Store(SymbolId, Id),
    Eval(Id),
    Return(Option<Id>),
    If(Id, Vec<Stmt>, Vec<Stmt>),
}
#[derive(Debug)]
pub struct Expr<'a> {
    pub span: Span,
    pub kind: Kind<'a>,
}
#[derive(Debug)]
pub enum Kind<'a> {
    Native(crate::stdlib::Native, Vec<Id>),
    Builtin(rat::runtime::Builtin, Vec<Id>),
    New(usize, Option<Id>, Vec<(String, Id)>),
    Field(Id, String),
    Write(Id, String, Id),
    Method(Id, String, Vec<Id>),
    Closure(usize, Vec<SymbolId>),
    Invoke(Id, Vec<Id>),
    Load(SymbolId),
    Literal(rat::runtime::Value),
    Unary(&'a str, Id),
    Binary(Id, &'a str, Id),
    Print(Id),
    PrintInline(Id),
    Call(usize, Vec<Id>),
}

#[derive(Debug)]
pub struct Handler {
    pub name: String,
    pub slot: Option<SymbolId>,
    pub body: Vec<Stmt>,
}
