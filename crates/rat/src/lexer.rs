use crate::{
    diagnostic::{Diagnostic, LIMIT},
    source::{SourceId, Span},
    token::{assignment, precedence, Token, TokenKind::*},
};
const OPS: &[&str] = &[
    "**=", "//=", "**", "//", "=>", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=",
    "%=",
];
fn boundary<'a>(out: &mut Vec<Token<'a>>, span: Span, forced: bool) {
    if let Some(t) = out.last() {
        if !matches!(t.kind, Eos | Eof)
            && (t.kind == ExprEnd || !matches!(t.text, "{" | "}" | ":"))
            && (forced || (!assignment(t.text) && precedence(t.text) == 0 && t.text != ","))
        {
            out.push(Token {
                kind: Eos,
                text: "<EOS>",
                span,
            });
        }
    }
}
pub fn lex(source: SourceId, s: &str) -> Result<Vec<Token<'_>>, Vec<Diagnostic>> {
    let mut out: Vec<Token> = vec![];
    enum Brace {
        Block,
        Lambda(usize),
        Dict,
        Interpolation(usize),
    }
    let mut braces = vec![];
    let mut errors = vec![];
    let mut depth = 0usize;
    let span = |start, end| Span { source, start, end };
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if errors.len() >= LIMIT {
            break;
        }
        let kind = match c {
            '\n' | '\r' => {
                let crlf = c == '\r' && s[i + 1..].starts_with('\n');
                if crlf {
                    chars.next();
                }
                if depth == 0 {
                    boundary(&mut out, span(i, i + 1 + usize::from(crlf)), false)
                }
                continue;
            }
            c if c.is_whitespace() => continue,
            '#' => {
                while chars.next_if(|(_, x)| *x != '\n' && *x != '\r').is_some() {}
                continue;
            }
            '/' if chars.next_if(|(_, x)| *x == '*').is_some() => {
                loop {
                    match chars.next() {
                        Some((_, '*')) if chars.next_if(|(_, x)| *x == '/').is_some() => break,
                        Some((j, '\n')) if depth == 0 => boundary(
                            &mut out,
                            span(if s[..j].ends_with('\r') { j - 1 } else { j }, j + 1),
                            false,
                        ),
                        None => {
                            errors.push(Diagnostic::new(
                                span(i, s.len()),
                                "E002",
                                "закройте комментарий */",
                            ));
                            break;
                        }
                        _ => (),
                    }
                }
                continue;
            }
            '"' | '}' if c == '"' || matches!(braces.last(), Some(Brace::Interpolation(_))) => {
                let mut template = c == '}';
                if template {
                    braces.pop();
                    depth = depth.saturating_sub(1);
                    out.push(Token {
                        kind: Symbol,
                        text: "<END_EXPR>",
                        span: span(i, i + 1),
                    })
                }
                let mut part = i + 1;
                loop {
                    match chars.peek().copied() {
                        None | Some((_, '\r' | '\n')) => {
                            errors.push(Diagnostic::new(span(i, i + 1), "E003", "закройте строку"));
                            break;
                        }
                        Some((j, '"')) => {
                            chars.next();
                            if template {
                                if j > part {
                                    out.push(Token {
                                        kind: Piece,
                                        text: &s[part..j],
                                        span: span(part, j),
                                    })
                                }
                                out.push(Token {
                                    kind: Symbol,
                                    text: "<END_STR>",
                                    span: span(j, j + 1),
                                })
                            } else {
                                out.push(Token {
                                    kind: String,
                                    text: &s[i..j + 1],
                                    span: span(i, j + 1),
                                })
                            }
                            break;
                        }
                        Some((j, '\\')) => {
                            chars.next();
                            if chars
                                .next_if(|(_, x)| matches!(x, 'n' | 't' | '"' | '\\' | '$'))
                                .is_none()
                                && errors.len() < LIMIT
                            {
                                errors.push(Diagnostic::new(
                                    span(j, j + 1),
                                    "E004",
                                    "неизвестная escape-последовательность",
                                ))
                            }
                        }
                        Some((j, '$')) => {
                            chars.next();
                            if !template {
                                out.push(Token {
                                    kind: Template,
                                    text: "<STR>",
                                    span: span(i, i + 1),
                                });
                                template = true
                            }
                            if j > part {
                                out.push(Token {
                                    kind: Piece,
                                    text: &s[part..j],
                                    span: span(part, j),
                                })
                            }
                            if chars.next_if(|(_, x)| *x == '{').is_some() {
                                out.push(Token {
                                    kind: Symbol,
                                    text: "<EXPR>",
                                    span: span(j, j + 2),
                                });
                                braces.push(Brace::Interpolation(j));
                                depth += 1;
                                break;
                            }
                            if chars
                                .next_if(|(_, x)| x.is_ascii_alphabetic() || *x == '_')
                                .is_none()
                            {
                                if errors.len() < LIMIT {
                                    errors.push(Diagnostic::new(
                                        span(j, j + 1),
                                        "E005",
                                        "после $ нужно имя или выражение в фигурных скобках",
                                    ))
                                }
                                part = j + 1;
                                continue;
                            }
                            while chars
                                .next_if(|(_, x)| x.is_ascii_alphanumeric() || *x == '_')
                                .is_some()
                            {}
                            part = chars.peek().map_or(s.len(), |x| x.0);
                            out.push(Token {
                                kind: Ident,
                                text: &s[j + 1..part],
                                span: span(j + 1, part),
                            })
                        }
                        _ => {
                            chars.next();
                        }
                    }
                }
                continue;
            }
            c if c.is_ascii_digit() => {
                while chars.next_if(|(_, x)| x.is_ascii_digit()).is_some() {}
                if matches!(chars.peek(),Some((j,'.')) if s.as_bytes().get(j+1).is_some_and(u8::is_ascii_digit))
                {
                    chars.next();
                    while chars.next_if(|(_, x)| x.is_ascii_digit()).is_some() {}
                    Float
                } else {
                    Int
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                while chars
                    .next_if(|(_, x)| x.is_ascii_alphanumeric() || *x == '_')
                    .is_some()
                {}
                match &s[i..chars.peek().map_or(s.len(), |x| x.0)] {
                    "fn" | "async" | "return" | "true" | "false" | "None" | "and" | "or"
                    | "not" | "await" | "if" | "else" | "while" | "for" | "in" | "class"
                    | "import" | "from" | "as" | "break" | "continue" | "assert" | "try"
                    | "except" | "finally" | "switch" | "case" | "default" | "test" => Keyword,
                    _ => Ident,
                }
            }
            _ => {
                if let Some(op) = OPS.iter().find(|op| s[i..].starts_with(**op)) {
                    for _ in 1..op.len() {
                        chars.next();
                    }
                } else if !("()[]{}:.,+-*/%=<>!".contains(c) || s[i..].starts_with("$s")) {
                    errors.push(Diagnostic::new(
                        span(i, i + c.len_utf8()),
                        "E001",
                        "неожиданный символ",
                    ));
                    continue;
                }
                match c {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth = depth.saturating_sub(1),
                    '{' => {
                        let step = matches!(
                            out.as_slice(),
                            [
                                ..,
                                Token { text: ",", .. },
                                Token { kind: Ident, .. },
                                Token { text: "+", .. },
                                Token { text: "+", .. }
                            ]
                        );
                        let dict = !step
                            && out.last().is_some_and(|t| {
                                assignment(t.text)
                                    || (precedence(t.text) > 0 && t.text != "=>")
                                    || matches!(
                                        t.text,
                                        "(" | "["
                                            | ","
                                            | ":"
                                            | "return"
                                            | "in"
                                            | "case"
                                            | "switch"
                                            | "<EXPR>"
                                    )
                            });
                        if out.last().is_some_and(|t| t.text == "=>") {
                            braces.push(Brace::Lambda(depth));
                            depth = 0
                        } else if dict {
                            depth += 1;
                            braces.push(Brace::Dict)
                        } else {
                            braces.push(Brace::Block)
                        }
                    }
                    '}' => {
                        let brace = braces.pop();
                        if let Some(Brace::Lambda(saved)) = brace {
                            boundary(&mut out, span(i, i), true);
                            depth = saved;
                            out.push(Token {
                                kind: ExprEnd,
                                text: "}",
                                span: span(i, i + 1),
                            });
                            continue;
                        }
                        if let Some(Brace::Dict) = brace {
                            depth = depth.saturating_sub(1);
                            out.push(Token {
                                kind: ExprEnd,
                                text: "}",
                                span: span(i, i + 1),
                            });
                            continue;
                        } else {
                            depth = 0;
                            boundary(&mut out, span(i, i), true)
                        }
                    }
                    _ => (),
                }
                Symbol
            }
        };
        let end = chars.peek().map_or(s.len(), |x| x.0);
        out.push(Token {
            kind,
            text: &s[i..end],
            span: span(i, end),
        });
    }
    if let Some(j) = braces.iter().find_map(|b| {
        if let Brace::Interpolation(j) = b {
            Some(*j)
        } else {
            None
        }
    }) {
        errors.insert(
            0,
            Diagnostic::new(span(j, j + 2), "E005", "закройте интерполяцию символом }"),
        )
    }
    let end = span(s.len(), s.len());
    boundary(&mut out, end, true);
    out.push(Token {
        kind: Eof,
        text: "",
        span: end,
    });
    errors.truncate(LIMIT);
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}
