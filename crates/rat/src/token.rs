use crate::source::Span;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TokenKind {
    Ident,
    Keyword,
    Int,
    Float,
    String,
    Template,
    Piece,
    ExprEnd,
    Symbol,
    Eos,
    Eof,
}
#[derive(Clone, Copy, Debug)]
pub struct Token<'a> {
    pub kind: TokenKind,
    pub text: &'a str,
    pub span: Span,
}
pub fn assignment(s: &str) -> bool {
    matches!(s, "=" | "+=" | "-=" | "*=" | "/=" | "//=" | "%=" | "**=")
}
pub fn precedence(s: &str) -> u8 {
    match s {
        "=>" => 1,
        "or" | "||" => 2,
        "and" | "&&" => 3,
        "==" | "!=" | "<" | "<=" | ">" | ">=" => 5,
        "+" | "-" => 6,
        "*" | "/" | "//" | "%" => 7,
        "**" => 9,
        _ => 0,
    }
}
