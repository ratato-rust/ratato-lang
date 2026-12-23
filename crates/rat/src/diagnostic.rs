use crate::source::Span;
pub const LIMIT: usize = 20;
#[derive(Debug)]
pub enum Trace {
    Call(usize, Span),
    Task(Span, Span),
}
#[derive(Debug)]
pub struct Diagnostic {
    pub payload: Option<rat::gc::Handle>,
    pub trace: Vec<Trace>,
    pub cause: Option<Box<Diagnostic>>,
    pub span: Span,
    pub code: &'static str,
    pub message: &'static str,
}
impl Diagnostic {
    pub fn new(span: Span, code: &'static str, message: &'static str) -> Self {
        Self {
            payload: None,
            trace: vec![],
            cause: None,
            span,
            code,
            message,
        }
    }
    pub fn render(&self, file: &str, text: &str) -> String {
        let (line, col) = self.span.position(text);
        format!(
            "{file}:{line}:{col}: {} byte {}: {}",
            self.code, self.span.start, self.message
        )
    }
}
impl Diagnostic {
    pub fn exception(&self) -> &'static str {
        match self.code {
            "E300" => "DivisionError",
            "E301" => "RangeError",
            "E302" => "StackError",
            "E303" => "IOError",
            "E304" => "ValueError",
            "E305" => "IndexError",
            "E306" => "KeyError",
            "E309" => "CancelledError",
            "E308" => "JSONError",
            "E307" => "AssertionError",
            _ => "Error",
        }
    }
}
