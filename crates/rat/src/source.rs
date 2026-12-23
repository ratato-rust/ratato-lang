#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "aot", derive(serde::Serialize, serde::Deserialize))]
pub struct SourceId(pub usize);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "aot", derive(serde::Serialize, serde::Deserialize))]
pub struct Span {
    pub source: SourceId,
    pub start: usize,
    pub end: usize,
}
impl Span {
    pub fn through(self, last: Self) -> Self {
        Self {
            end: last.end,
            ..self
        }
    }
    pub fn position(self, text: &str) -> (usize, usize) {
        let before = &text[..self.start];
        (
            before.matches('\n').count() + 1,
            before
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .chars()
                .count()
                + 1,
        )
    }
}
