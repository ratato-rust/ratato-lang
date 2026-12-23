//! Сайт руководства: GUIDE.md превращается в один HTML-файл без внешних ресурсов.
use std::{fmt::Write as _, path::PathBuf};

const CSS: &str = include_str!("site.css");
const JS: &str = include_str!("site.js");
// В логотипе встречается последовательность `"#`, поэтому ограничитель с двумя решётками.
const LOGO: &str = include_str!("../../../ratato-logo.svg");
const KEYWORDS: &[&str] = &[
    "fn", "async", "return", "true", "false", "None", "and", "or", "not", "await", "if", "else",
    "while", "for", "in", "class", "import", "from", "as", "break", "continue", "assert", "try",
    "except", "finally", "switch", "case", "default", "test",
];
const COMMANDS: &[&str] = &["println", "print", "read", "range"];
// Относительные ссылки руководства ведут в файлы репозитория, на сайте их заменяет этот адрес.
const SOURCE: &str = "https://github.com/ratato-rust/ratato-lang";

// Якорь заголовка совпадает с GitHub и со ссылками внутри руководства.
pub fn anchor(title: &str) -> String {
    let mut id = String::new();
    for c in title.chars() {
        if c == ' ' {
            id.push('-');
        } else if c.is_alphanumeric() || c == '-' || c == '_' {
            id.extend(c.to_lowercase());
        }
    }
    id
}

#[derive(Debug, PartialEq)]
pub struct Topic {
    pub title: String,
    pub id: String,
    pub line: usize,
    pub depth: usize,
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let depth = line.chars().take_while(|c| *c == '#').count();
    ((1..=3).contains(&depth) && line[depth..].starts_with(' '))
        .then(|| (depth, line[depth..].trim()))
}

// Заголовки второго и третьего уровня; повторные названия получают номер, как на GitHub.
pub fn topics(guide: &str) -> Vec<Topic> {
    let mut seen: Vec<String> = vec![];
    guide
        .lines()
        .enumerate()
        .filter_map(|(n, line)| {
            let (depth, title) = heading(line)?;
            (depth > 1).then(|| {
                let base = anchor(title);
                let id = match seen.iter().filter(|id| **id == base).count() {
                    0 => base,
                    n => format!("{base}-{n}"),
                };
                seen.push(id.clone());
                Topic {
                    title: title.to_owned(),
                    id,
                    line: n,
                    depth,
                }
            })
        })
        .collect()
}

// Короткие имена тем и поиск заголовка по части названия.
pub fn resolve(guide: &str, name: &str) -> Option<Topic> {
    let needle = match name {
        "array" | "matrix" | "random" => "массивы заданного размера",
        "sort" => "сортировка",
        "print" | "println" => "запуск",
        "if" => "условия",
        "for" | "while" => "циклы",
        "fn" => "функции",
        "try" => "обработка исключений",
        "read" => "ввод с клавиатуры",
        "list" => "списки",
        "build" => "нативная сборка",
        other => {
            return topics(guide)
                .into_iter()
                .find(|t| t.title.to_lowercase().contains(&other.to_lowercase()))
        }
    };
    topics(guide)
        .into_iter()
        .find(|t| t.title.to_lowercase().contains(needle))
}

// Раздел от заголовка до следующего заголовка того же или более высокого уровня.
pub fn section<'a>(guide: &'a str, topic: &Topic) -> &'a str {
    let end = guide
        .lines()
        .enumerate()
        .skip(topic.line + 1)
        .find(|(_, line)| heading(line).is_some_and(|(depth, _)| depth <= topic.depth))
        .map_or(guide.len(), |(n, _)| line_offset(guide, n));
    &guide[line_offset(guide, topic.line)..end]
}

fn line_offset(text: &str, line: usize) -> usize {
    text.lines().take(line).map(|l| l.len() + 1).sum()
}

fn escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

// Ссылка ../README.md#якорь ведёт из docs/GUIDE.md в файл репозитория. Рядом со страницей сайта
// репозитория нет, поэтому она превращается в адрес файла на GitHub, папка — в адрес дерева.
fn source_link(target: &str) -> String {
    if target.starts_with('#') || target.contains("://") {
        return target.to_owned();
    }
    let (path, fragment) = target.split_once('#').unwrap_or((target, ""));
    let from_docs = format!("docs/{path}");
    let mut parts = vec![];
    for part in from_docs.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    let kind = if parts.last().is_some_and(|name| name.contains('.')) {
        "blob"
    } else {
        "tree"
    };
    let fragment = if fragment.is_empty() {
        String::new()
    } else {
        format!("#{fragment}")
    };
    format!("{SOURCE}/{kind}/main/{}{fragment}", parts.join("/"))
}

// Жирный шрифт, код и ссылки. Остальное экранируется как текст HTML.
fn inline(text: &str, out: &mut String) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let rest = &b[i..];
        if rest.starts_with(b"**") {
            if let Some(n) = rest[2..].windows(2).position(|w| w == b"**") {
                out.push_str("<strong>");
                inline(&text[i + 2..i + 2 + n], out);
                out.push_str("</strong>");
                i += n + 4;
                continue;
            }
        }
        if rest.starts_with(b"`") {
            if let Some(n) = rest[1..].iter().position(|&c| c == b'`') {
                let code = &text[i + 1..i + 1 + n];
                // Короткая вставка не разрывается переносом строки.
                out.push_str(if code.chars().count() >= 30 {
                    "<code class=\"long\">"
                } else {
                    "<code>"
                });
                escaped(out, code);
                out.push_str("</code>");
                i += n + 2;
                continue;
            }
        }
        if rest.starts_with(b"[") {
            let link = rest[1..]
                .iter()
                .position(|&c| c == b']')
                .filter(|&n| rest[n + 1..].starts_with(b"]("))
                .and_then(|n| {
                    rest[n + 3..]
                        .iter()
                        .position(|&c| c == b')')
                        .map(|m| (n, m))
                });
            if let Some((n, m)) = link {
                out.push_str("<a href=\"");
                escaped(out, &source_link(&text[i + n + 3..i + n + 3 + m]));
                out.push_str("\">");
                inline(&text[i + 1..i + 1 + n], out);
                out.push_str("</a>");
                i += n + m + 4;
                continue;
            }
        }
        let c = text[i..].chars().next().unwrap();
        escaped(out, &c.to_string());
        i += c.len_utf8();
    }
}

#[derive(Debug, PartialEq)]
enum Block {
    Heading(usize, String),
    Paragraph(String),
    Bullets(Vec<String>),
    Table(Vec<Vec<String>>),
    Code(String, String),
    Html(String),
}

fn cells(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|c| c.trim().to_owned())
        .collect()
}

// Очередную строку забирает тот, кто узнал начало своей конструкции.
fn take(
    lines: &mut std::iter::Peekable<std::str::Lines<'_>>,
    start: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut out = vec![];
    while lines.peek().is_some_and(|l| start(l)) {
        out.push(lines.next().unwrap().to_owned());
    }
    out
}

fn blocks(guide: &str) -> Vec<Block> {
    let mut out = vec![];
    let mut lines = guide.lines().peekable();
    while let Some(&line) = lines.peek() {
        if line.starts_with("```") {
            lines.next();
            let lang = line
                .strip_prefix("```")
                .unwrap_or_default()
                .trim()
                .to_owned();
            let body = take(&mut lines, |l| !l.starts_with("```"));
            lines.next();
            out.push(Block::Code(lang, body.join("\n")));
        } else if let Some((depth, title)) = heading(line) {
            lines.next();
            out.push(Block::Heading(depth, title.to_owned()));
        } else if line.starts_with('|') {
            let rows = take(&mut lines, |l| l.starts_with('|'))
                .iter()
                .map(|l| cells(l))
                .filter(|row| !row.iter().all(|c| c.starts_with('-')))
                .collect();
            out.push(Block::Table(rows));
        } else if line.starts_with("- ") {
            let items = take(&mut lines, |l| l.starts_with("- "))
                .iter()
                .map(|l| l[2..].trim().to_owned())
                .collect();
            out.push(Block::Bullets(items));
        } else if line.starts_with('<') {
            out.push(Block::Html(lines.next().unwrap().to_owned()));
        } else if line.trim().is_empty() {
            lines.next();
        } else {
            let text = take(&mut lines, |l| {
                !l.trim().is_empty()
                    && !l.starts_with("```")
                    && !l.starts_with('|')
                    && !l.starts_with("- ")
                    && !l.starts_with('<')
                    && heading(l).is_none()
            });
            out.push(Block::Paragraph(text.join(" ")));
        }
    }
    out
}

// Подсветка не требует успешного разбора: в руководстве есть неполные фрагменты.
fn highlight(code: &str) -> String {
    let b = code.as_bytes();
    let mut out = String::with_capacity(code.len() * 2);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let (class, end) = if c == b'#' {
            ("c", code[i..].find('\n').map_or(code.len(), |n| i + n))
        } else if c == b'"' {
            let mut end = i + 1;
            while end < b.len() && !matches!(b[end], b'"' | b'\n') {
                end += if b[end] == b'\\' { 2 } else { 1 };
            }
            ("s", (end + 1).min(code.len()))
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let mut end = i;
            while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'_') {
                end += 1;
            }
            let word = &code[i..end];
            (
                if KEYWORDS.contains(&word) {
                    "k"
                } else if COMMANDS.contains(&word) {
                    "b"
                } else {
                    ""
                },
                end,
            )
        } else if c.is_ascii_digit() {
            (
                "n",
                i + code[i..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .map(char::len_utf8)
                    .sum::<usize>(),
            )
        } else {
            let c = code[i..].chars().next().unwrap();
            escaped(&mut out, &c.to_string());
            i += c.len_utf8();
            continue;
        };
        if class.is_empty() {
            escaped(&mut out, &code[i..end]);
        } else {
            let _ = write!(out, "<span class=\"{class}\">");
            escaped(&mut out, &code[i..end]);
            out.push_str("</span>");
        }
        i = end;
    }
    out
}

// Язык блока и подпись к нему; перечисленные блоки выводятся как простой текст.
const LABELS: &[(&str, &str)] = &[
    ("", "Результат"),
    ("text", "Результат"),
    ("sh", "Терминал"),
    ("toml", "ratato.toml"),
];

fn code(out: &mut String, lang: &str, text: &str, copy: bool) {
    let label = LABELS
        .iter()
        .find(|(l, _)| *l == lang)
        .map_or("Ratato", |(_, label)| label);
    let plain = LABELS.iter().any(|(l, _)| *l == lang);
    out.push_str("<div class=\"pane\"><div class=\"bar\"><span>");
    escaped(out, label);
    out.push_str("</span>");
    if copy {
        out.push_str("<button type=\"button\" class=\"copy\">Копировать</button>");
    }
    out.push_str("</div><pre");
    if plain {
        out.push_str(" class=\"out\"");
    }
    out.push_str("><code>");
    if plain {
        escaped(out, text);
    } else {
        out.push_str(&highlight(text));
    }
    out.push_str("</code></pre></div>");
}

// Программа и её результат рядом; ввод показан над результатом.
fn example(out: &mut String, lang: &str, program: &str, input: Option<&str>, result: &str) {
    out.push_str("<figure class=\"example\">");
    code(out, lang, program, true);
    out.push_str("<div class=\"result\">");
    if let Some(input) = input {
        out.push_str("<p class=\"input\">Вы вводите<code>");
        escaped(out, input);
        out.push_str("</code></p>");
    }
    code(out, "text", result, false);
    out.push_str("</div></figure>\n");
}

fn navigation(topics: &[Topic]) -> String {
    let mut out = String::from("<ul>");
    for (n, t) in topics.iter().enumerate() {
        match (t.depth, n) {
            (2, 0) => out.push_str("<li>"),
            (2, _) => {
                if topics[n - 1].depth == 3 {
                    out.push_str("</ul>");
                }
                out.push_str("</li><li>")
            }
            (_, 0) => out.push_str("<li>"),
            _ if topics[n - 1].depth == 2 => out.push_str("<ul><li>"),
            _ => out.push_str("</li><li>"),
        }
        let _ = write!(out, "<a href=\"#{}\">", t.id);
        escaped(&mut out, &t.title);
        out.push_str("</a>");
    }
    if topics.iter().any(|t| t.depth == 2) {
        if topics[topics.len() - 1].depth == 3 {
            out.push_str("</ul>");
        }
        out.push_str("</li>");
    }
    out.push_str("</ul>");
    out
}

pub fn render(guide: &str, version: &str) -> String {
    let blocks = blocks(guide);
    let first = blocks
        .iter()
        .position(|b| matches!(b, Block::Heading(d, _) if *d == 2))
        .unwrap_or(blocks.len());
    let title = blocks
        .iter()
        .find_map(|b| match b {
            Block::Heading(1, title) => Some(title.as_str()),
            _ => None,
        })
        .unwrap_or("Руководство");
    let headings = topics(guide);
    let nav = navigation(&headings);
    let logo = LOGO
        .replace("xmlns=\"http://www.w3.org/2000/svg\" ", "")
        .replace("#000", "currentColor")
        .replace("<svg ", "<svg class=\"logo\" ");
    let mut out = String::with_capacity(guide.len() * 3 + CSS.len() + JS.len() + 16_384);
    out.push_str("<!doctype html>\n<html lang=\"ru\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"generator\" content=\"rat ");
    escaped(&mut out, version);
    out.push_str("\">\n<title>");
    escaped(&mut out, title);
    out.push_str(" · Ratato</title>\n<style>\n");
    out.push_str(CSS);
    out.push_str("\n</style>\n<script>\ntry{var t=localStorage.getItem('ratato-theme');document.documentElement.dataset.theme=t=='light'||t=='dark'?t:matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light'}catch(e){}\n</script>\n</head>\n<body>\n<a class=\"skip\" href=\"#main\">Перейти к содержанию</a>\n<header class=\"top\">\n<a class=\"brand\" href=\"#main\">");
    out.push_str(&logo);
    out.push_str("<span>Ratato</span><small>");
    escaped(&mut out, version);
    out.push_str("</small></a>\n<label class=\"search\"><input id=\"search\" type=\"search\" placeholder=\"Поиск по руководству\" autocomplete=\"off\" aria-label=\"Поиск по руководству\"><kbd>/</kbd><div id=\"results\" hidden></div></label>\n<button id=\"theme\" type=\"button\" aria-label=\"Переключить тему\">◐</button>\n</header>\n<details class=\"menu\"><summary>Содержание</summary><nav aria-label=\"Оглавление\">");
    out.push_str(&nav);
    out.push_str(
        "</nav></details>\n<div class=\"layout\">\n<aside><nav aria-label=\"Оглавление\">",
    );
    out.push_str(&nav);
    let _ = write!(
        out,
        "</nav></aside>\n<main id=\"main\">\n<div class=\"hero\">\n<h1>"
    );
    escaped(&mut out, title);
    out.push_str("</h1>\n");
    for b in &blocks[..first] {
        match b {
            Block::Paragraph(text) => {
                out.push_str("<p>");
                inline(text, &mut out);
                out.push_str("</p>\n")
            }
            Block::Html(line) => {
                out.push_str(line);
                out.push('\n')
            }
            _ => (),
        }
    }
    out.push_str("</div>\n<article>\n");
    let mut open = false;
    let mut heading_n = 0;
    let mut n = first;
    while n < blocks.len() {
        let (k, html) = match &blocks[n] {
            Block::Heading(depth, title) => {
                let id = &headings[heading_n].id;
                heading_n += 1;
                let kind = if *depth == 2 { "chapter" } else { "topic" };
                let mut html = String::from(if open { "</section>" } else { "" });
                open = true;
                let _ = write!(html, "<section class=\"{kind}\"><h{depth} id=\"{id}\">");
                inline(title, &mut html);
                let _ = writeln!(html, "<a class=\"mark\" href=\"#{id}\" aria-label=\"Ссылка на раздел\">#</a></h{depth}>");
                (1, html)
            }
            Block::Paragraph(text) => {
                let mut html = String::from("<p>");
                inline(text, &mut html);
                html.push_str("</p>\n");
                (1, html)
            }
            Block::Bullets(items) => {
                let mut html = String::from("<ul>");
                for item in items {
                    html.push_str("<li>");
                    inline(item, &mut html);
                    html.push_str("</li>");
                }
                html.push_str("</ul>\n");
                (1, html)
            }
            Block::Table(rows) if rows.is_empty() => (1, String::new()),
            Block::Table(rows) => {
                let mut html = String::from("<div class=\"table\"><table><thead><tr>");
                for cell in &rows[0] {
                    html.push_str("<th scope=\"col\">");
                    inline(cell, &mut html);
                    html.push_str("</th>");
                }
                html.push_str("</tr></thead><tbody>");
                for row in &rows[1..] {
                    html.push_str("<tr>");
                    for cell in row {
                        html.push_str("<td>");
                        inline(cell, &mut html);
                        html.push_str("</td>");
                    }
                    html.push_str("</tr>");
                }
                html.push_str("</tbody></table></div>\n");
                (1, html)
            }
            Block::Html(line) => (1, format!("{line}\n")),
            // Ввод, программа и результат образуют один пример.
            Block::Code(lang, text) if lang == "stdin" => match (&blocks[n + 1], &blocks[n + 2]) {
                (Block::Code(program_lang, program), Block::Code(result_lang, result))
                    if program_lang == "ratato" && result_lang == "text" =>
                {
                    let mut html = String::new();
                    example(&mut html, program_lang, program, Some(text), result);
                    (3, html)
                }
                _ => (1, snippet(lang, text)),
            },
            Block::Code(lang, text) => match blocks.get(n + 1) {
                Some(Block::Code(result_lang, result))
                    if result_lang == "text"
                        && matches!(lang.as_str(), "ratato" | "rat" | "sh") =>
                {
                    let mut html = String::new();
                    example(&mut html, lang, text, None, result);
                    (2, html)
                }
                _ => (1, snippet(lang, text)),
            },
        };
        out.push_str(&html);
        n += k;
    }
    if open {
        out.push_str("</section>");
    }
    out.push_str("\n</article>\n<footer><p>Руководство встроено в команду <code>rat docs</code>. Сайт собирается из того же текста командой <code>rat docs --site</code>.</p><p>Ratato ");
    escaped(&mut out, version);
    out.push_str("</p></footer>\n</main>\n</div>\n<script>\n");
    out.push_str(JS);
    out.push_str("\n</script>\n</body>\n</html>\n");
    out
}

fn snippet(lang: &str, text: &str) -> String {
    let mut html = String::from("<figure class=\"snippet\">");
    code(&mut html, lang, text, lang != "stdin");
    html.push_str("</figure>\n");
    html
}

// Каталог сайта там, где система хранит данные пользователя.
pub fn directory() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir).join("ratato/site"));
    }
    let home = std::env::var_os(if cfg!(target_os = "windows") {
        "LOCALAPPDATA"
    } else {
        "HOME"
    })
    .filter(|v| !v.is_empty())
    .ok_or("Не найден домашний каталог. Задайте HOME или укажите -o КАТАЛОГ.")?;
    let base = PathBuf::from(home);
    Ok(if cfg!(target_os = "macos") {
        base.join("Library/Application Support/Ratato/site")
    } else if cfg!(target_os = "windows") {
        base.join("Ratato/site")
    } else {
        base.join(".local/share/ratato/site")
    })
}

// Адрес файла для браузера: пробелы и буквы любого алфавита кодируются.
pub fn file_url(path: &std::path::Path, fragment: &str) -> String {
    fn encode(out: &mut String, text: &str, keep: &str) {
        for b in text.bytes() {
            if b.is_ascii_alphanumeric() || keep.contains(b as char) {
                out.push(b as char);
            } else {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    let path = path.to_string_lossy().replace('\\', "/");
    let mut url = String::from("file://");
    if !path.starts_with('/') {
        url.push('/');
    }
    encode(&mut url, &path, "/:._~-");
    if !fragment.is_empty() {
        url.push('#');
        encode(&mut url, fragment, "-_");
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(markdown: &str) -> String {
        render(markdown, "0.0.0")
    }

    // Сколько примеров и отдельных блоков кода должно получиться из руководства.
    // Программа и соседний результат образуют пример; текст между ними разрушает пару.
    fn figures(guide: &str) -> (usize, usize) {
        let mut kinds = vec![];
        let mut open = false;
        for line in guide.lines() {
            if let Some(lang) = line.strip_prefix("```") {
                if !open {
                    kinds.push(lang.trim());
                }
                open = !open;
            } else if !open && !line.trim().is_empty() && kinds.last() != Some(&"") {
                kinds.push("");
            }
        }
        let (mut examples, mut snippets, mut n) = (0, 0, 0);
        while n < kinds.len() {
            let is = |k: usize, kind: &str| kinds.get(n + k) == Some(&kind);
            let program = matches!(kinds[n], "ratato" | "rat" | "sh");
            if is(0, "stdin") && is(1, "ratato") && is(2, "text") {
                examples += 1;
                n += 3;
            } else if program && is(1, "text") {
                examples += 1;
                n += 2;
            } else {
                snippets += usize::from(!kinds[n].is_empty());
                n += 1;
            }
        }
        (examples, snippets)
    }

    #[test]
    fn site_anchor_matches_links() {
        assert_eq!(anchor("Экспорт в C#"), "экспорт-в-c");
        let guide = include_str!("../../../docs/GUIDE.md");
        let ids: Vec<String> = topics(guide).into_iter().map(|t| t.id).collect();
        let links: Vec<&str> = guide
            .split("](#")
            .skip(1)
            .map(|rest| rest.split(')').next().unwrap())
            .collect();
        assert!(links.len() > 30);
        for link in links {
            assert!(ids.contains(&link.to_owned()), "ссылка #{link}");
        }
    }

    #[test]
    fn site_links_repo_files_to_github() {
        let html = page("# T\n\n[пример](../examples/squares.rat), [сборка](../README.md#быстрая-сборка-ratato), [папка](../examples/modules), [решение](ADR.md), [внешняя](https://github.com/ratato-rust/ratato-lang/releases) и [якорь](#t).\n");
        let base = "https://github.com/ratato-rust/ratato-lang/";
        for (text, href) in [
            ("пример", "blob/main/examples/squares.rat"),
            ("сборка", "blob/main/README.md#быстрая-сборка-ratato"),
            ("папка", "tree/main/examples/modules"),
            ("решение", "blob/main/docs/ADR.md"),
        ] {
            assert!(
                html.contains(&format!("<a href=\"{base}{href}\">{text}</a>")),
                "{text}"
            );
        }
        assert!(html.contains(
            "<a href=\"https://github.com/ratato-rust/ratato-lang/releases\">внешняя</a>"
        ));
        assert!(html.contains("<a href=\"#t\">якорь</a>"));
        // В настоящем руководстве много ссылок на файлы, и ни одна не осталась относительной.
        let guide = render(include_str!("../../../docs/GUIDE.md"), "0.0.0");
        assert!(!guide.contains("href=\"../") && !guide.contains("href=\"ADR.md\""));
        assert!(guide.contains(&format!("{base}blob/main/examples/")));
        assert!(guide.contains(&format!("{base}blob/main/docs/ADR.md\"")));
        // Каждая ссылка ведёт на файл, который действительно лежит в репозитории.
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let files = format!("{base}blob/main/");
        let linked: Vec<&str> = guide
            .match_indices(&files)
            .map(|(at, _)| guide[at + files.len()..].split('"').next().unwrap())
            .collect();
        assert!(linked.len() > 20);
        for file in linked {
            assert!(
                root.join(file.split('#').next().unwrap()).is_file(),
                "{file}"
            );
        }
    }

    #[test]
    fn site_resolves_topics_and_sections() {
        let guide = "## Запуск\n\nтекст запуска\n\n### Сортировка\n\nпузырьком\n\n## Числа\n\nдругая глава\n";
        let sort = resolve(guide, "sort").unwrap();
        assert_eq!(
            (sort.title.as_str(), sort.id.as_str()),
            ("Сортировка", "сортировка")
        );
        assert_eq!(section(guide, &sort), "### Сортировка\n\nпузырьком\n\n");
        let run = resolve(guide, "ЗАПУСК").unwrap();
        assert_eq!(
            section(guide, &run),
            "## Запуск\n\nтекст запуска\n\n### Сортировка\n\nпузырьком\n\n"
        );
        assert!(resolve(guide, "нет такой темы").is_none());
    }

    #[test]
    fn site_renders_markup_and_escapes() {
        let html = page("# Заголовок <>\n\nТекст **жирный**, `a < b` и [ссылка](#заголовок).\n\n## Таблица\n\n| Команда | Действие |\n|---|---|\n| `run` | Запуск |\n\n- первый\n- второй\n\n\n`короткий код` и `очень длинная вставка кода в абзаце`.\n");
        assert!(html.contains("<h1>Заголовок &lt;&gt;</h1>"));
        assert!(html.contains("<p>Текст <strong>жирный</strong>, <code>a &lt; b</code> и <a href=\"#заголовок\">ссылка</a>.</p>"));
        assert!(html.contains("<th scope=\"col\">Команда</th><th scope=\"col\">Действие</th></tr></thead><tbody><tr><td><code>run</code></td><td>Запуск</td>"));
        assert!(html.contains("<li>первый</li><li>второй</li>"));
        assert!(
            html.contains("<code>короткий код</code>")
                && html.contains("<code class=\"long\">очень длинная вставка кода в абзаце</code>")
        );
        assert!(html.contains("<h2 id=\"таблица\">Таблица<a class=\"mark\" href=\"#таблица\""));
        assert!(!html.contains("<>"));
    }

    #[test]
    fn site_joins_program_with_output() {
        let html = page("# T\n\n## A\n\n```ratato\nprintln \"Привет\"\n# комментарий\n```\n\n```text\nПривет\n```\n\n## B\n\n```sh\nrat run a.rat\n```\n\n```text\nok\n```\n\n```toml\nname = \"a\"\n```\n\n```text\nдерево\n```\n");
        assert_eq!(html.matches("<figure class=\"example\">").count(), 2);
        assert_eq!(html.matches("<figure class=\"snippet\">").count(), 2);
        assert!(html.contains("<span class=\"b\">println</span> <span class=\"s\">&quot;Привет&quot;</span>\n<span class=\"c\"># комментарий</span>"));
        assert!(html.contains("<span>Терминал</span>"));
        assert!(html
            .contains("<span>Результат</span></div><pre class=\"out\"><code>Привет</code></pre>"));
        assert!(html.contains("<pre class=\"out\"><code>name = &quot;a&quot;</code></pre>"));
    }

    #[test]
    fn site_shows_input() {
        let html = page("## A\n\n```stdin\nМаша\n5\n```\n\n```ratato\nprintln read\n```\n\n```text\nМаша\n```\n");
        assert!(html
            .contains("<p class=\"input\">Вы вводите<code>Маша\n5</code></p><div class=\"pane\">"));
        assert_eq!(html.matches("<figure class=\"example\">").count(), 1);
    }

    #[test]
    fn site_is_deterministic_and_self_contained() {
        let guide = include_str!("../../../docs/GUIDE.md");
        let html = render(guide, "1.2.3");
        assert_eq!(html, render(guide, "1.2.3"));
        assert!(html.contains("<meta name=\"generator\" content=\"rat 1.2.3\">"));
        assert!(!html.contains("src=\"http") && !html.contains("<link "));
        let (examples, snippets) = figures(guide);
        assert!(examples > 40 && snippets > 5, "{examples} {snippets}");
        assert_eq!(html.matches("<figure class=\"example\">").count(), examples);
        assert_eq!(html.matches("<figure class=\"snippet\">").count(), snippets);
        assert_eq!(
            html.matches("<section class=\"chapter\">").count()
                + html.matches("<section class=\"topic\">").count()
                + html.matches("</section>").count(),
            topics(guide).len() * 2
        );
    }

    #[test]
    fn site_file_url() {
        let url = file_url(
            std::path::Path::new("/tmp/Моя книга/site/index.html"),
            "сортировка",
        );
        assert_eq!(url, "file:///tmp/%D0%9C%D0%BE%D1%8F%20%D0%BA%D0%BD%D0%B8%D0%B3%D0%B0/site/index.html#%D1%81%D0%BE%D1%80%D1%82%D0%B8%D1%80%D0%BE%D0%B2%D0%BA%D0%B0");
        assert_eq!(
            file_url(std::path::Path::new("/a.b/c-d~e_"), ""),
            "file:///a.b/c-d~e_"
        );
        assert_eq!(
            file_url(std::path::Path::new("C:\\Users\\М\\index.html"), ""),
            "file:///C:/Users/%D0%9C/index.html"
        );
    }
}
