use crate::{
    diagnostic::Diagnostic,
    hir::{Hir, Kind as K, Statement as S, Stmt, SymbolId},
    runtime::{Builtin, Number, Value},
    source::Span,
    stdlib::Native,
    types::{Instance, Ty},
};
use std::{collections::HashSet, fs, io::Write, path::Path};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net11.0</TargetFramework>
    <EnableDefaultCompileItems>false</EnableDefaultCompileItems>
  </PropertyGroup>
  <ItemGroup>
    <Compile Include="Program.cs" />
  </ItemGroup>
</Project>
"#;

pub fn command(args: &[String], help: &str) -> Result<(), String> {
    let Some((target, rest)) = args.split_first() else {
        return Err(help.into());
    };
    let project = match target.as_str() {
        "dotnet" => true,
        "csharp" => false,
        _ => return Err(help.into()),
    };
    let (input, out) = match rest {
        [] => (".", None),
        [p] if !p.starts_with('-') => (p.as_str(), None),
        [flag, o] if flag == "-o" => (".", Some(o)),
        [p, flag, o] if flag == "-o" && !p.starts_with('-') => (p.as_str(), Some(o)),
        _ => return Err(help.into()),
    };
    let mut path = Path::new(input).to_owned();
    let mut root = None;
    if path.is_dir() {
        let p = crate::project::Project::open(&path)?;
        path = p.entry;
        root = Some(p.root)
    }
    let mut sources = crate::modules::Sources::default();
    let program = sources.load(&path, root.as_deref())?;
    let render = |e| sources.render(&e, &program);
    let h = crate::semantic::resolve(&program, None).map_err(render)?;
    let typed = crate::semantic::check(&h).map_err(render)?;
    let code = generate(&program, &h, &typed.instances).map_err(render)?;
    let dest = out.map_or_else(
        || path.with_extension(if project { "dotnet" } else { "cs" }),
        Into::into,
    );
    let write = || -> std::io::Result<()> {
        let files = if project {
            fs::create_dir_all(&dest)?;
            vec![
                (dest.join("Program.cs"), code.as_str()),
                (dest.join("App.csproj"), PROJECT),
            ]
        } else {
            vec![(dest.clone(), code.as_str())]
        };
        let mut pending = vec![];
        for (file, data) in files {
            match fs::symlink_metadata(&file) {
                Ok(m) if m.is_file() && fs::read(&file)? == data.as_bytes() => (),
                Ok(_) => {
                    return Err(std::io::Error::other(format!(
                        "{} уже существует, выберите другой путь -o",
                        file.display()
                    )))
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => pending.push((file, data)),
                Err(e) => return Err(e),
            }
        }
        for (file, data) in pending {
            fs::File::create_new(file)?.write_all(data.as_bytes())?
        }
        Ok(())
    };
    write().map_err(|e| format!("E700 {}: {e}", dest.display()))
}

fn unsupported(s: Span) -> Diagnostic {
    Diagnostic::new(
        s,
        "E701",
        "Экспорт C# пока не поддерживает эту конструкцию. Используйте rat run.",
    )
}
fn ty(t: &Ty, s: Span) -> Result<String, Diagnostic> {
    Ok(match t {
        Ty::Str => "string",
        Ty::Bool => "bool",
        Ty::Float => "double",
        Ty::List(t) => return element(t, s),
        Ty::Int => "BigInteger",
        Ty::Unit => "void",
        _ => return Err(unsupported(s)),
    }
    .to_owned())
}

// Список чисел; таблица — список таких же списков на уровне глубже.
fn element(t: &Ty, s: Span) -> Result<String, Diagnostic> {
    Ok(match t {
        Ty::Int | Ty::Var(_) => "List<BigInteger>".into(),
        Ty::Float => "List<double>".into(),
        Ty::List(inner) => format!("List<{}>", element(inner, s)?),
        _ => return Err(unsupported(s)),
    })
}

fn generate(
    p: &crate::ast::Program,
    h: &Hir,
    instances: &[Instance],
) -> Result<String, Diagnostic> {
    // Только функции встроенного модуля получают имена алгоритмов.
    let sort_source = p
        .links
        .iter()
        .find(|((_, name), _)| name.starts_with("#sort."))
        .map(|(_, i)| p.functions[*i].span.source);
    let names: Vec<_> = instances
        .iter()
        .enumerate()
        .map(|(i, inst)| {
            if let Some(f) = p
                .functions
                .get(inst.function)
                .filter(|f| Some(f.span.source) == sort_source)
            {
                return match f.name.as_str() {
                    "bubble" => "BubbleSort",
                    "insertion" => "InsertionSort",
                    "selection" => "SelectionSort",
                    "quick" => "QuickSort",
                    "comb" => "CombSort",
                    "swap" => "Swap",
                    "key" => "Key",
                    "keyMatrix" => "KeyMatrix",
                    "zeros" => "Zeros",
                    "matrix" => "Matrix",
                    "fill" => "Fill",
                    "fillMatrix" => "FillMatrix",
                    "fillPairs" => "FillPairs",
                    _ => return format!("F{i}"),
                }
                .to_owned();
            }
            format!("F{i}")
        })
        .collect();
    let mut code = String::from(
        r#"using System;
using System.Numerics;
using System.Collections.Generic;
using System.Linq;
using System.Globalization;

static class Program
{
    static string Read(string prompt = "")
    {
        Console.Write(prompt);
        return Console.ReadLine() ?? throw new System.IO.EndOfStreamException();
    }

    static string Show(object value)
    {
        if (value is bool flag) return flag ? "true" : "false";
        if (value is string text) return text;
        if (value is System.Collections.IEnumerable items) return "[" + string.Join(", ", items.Cast<object>().Select(Show)) + "]";
        if (value is double number && double.IsInteger(number)) return number.ToString("F1");
        return value.ToString();
    }

    static T Pop<T>(List<T> items)
    {
        T last = items[^1];
        items.RemoveAt(items.Count - 1);
        return last;
    }

    // SplitMix64 и отбрасывание остатка повторяют randint из Ratato.
    static ulong randomState = (ulong)System.Diagnostics.Stopwatch.GetTimestamp() ^ (ulong)Random.Shared.NextInt64();

    static ulong NextBits()
    {
        randomState += 0x9E3779B97F4A7C15;
        var x = randomState;
        x = (x ^ (x >> 30)) * 0xBF58476D1CE4E5B9;
        x = (x ^ (x >> 27)) * 0x94D049BB133111EB;
        return x ^ (x >> 31);
    }

    static BigInteger RandInt(BigInteger low, BigInteger high)
    {
        if (high < low || low < new BigInteger(long.MinValue) || high > new BigInteger(long.MaxValue)) throw new System.IO.InvalidDataException("E304");
        var width = unchecked((ulong)(long)high - (ulong)(long)low + 1);
        var x = NextBits();
        if (width != 0)
        {
            while (x < unchecked(0UL - width) % width) x = NextBits();
            x %= width;
        }
        return new BigInteger(unchecked((long)(low) + unchecked((long)x)));
    }

    static BigInteger FloorDiv(BigInteger a, BigInteger b)
    {
        var q = BigInteger.DivRem(a, b, out var r);
        return r.Sign != 0 && r.Sign != b.Sign ? q - 1 : q;
    }

    static void Main()
    {
        CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        F0();
    }
"#,
    );
    for (i, inst) in instances.iter().enumerate() {
        let f = &h.functions[inst.function];
        if f.asynchronous || !f.captures.is_empty() {
            return Err(unsupported(f.span));
        }
        let mut locals: Vec<_> = (0..inst.locals.len()).map(|n| format!("v{n}")).collect();
        // Встроенные алгоритмы используют проверенные имена без затенения.
        if Some(f.span.source) == sort_source {
            for id in inst.expressions.keys() {
                let e = &h.expressions[*id];
                if let K::Load(slot) = e.kind {
                    if let Some(crate::ast::Expr {
                        kind: crate::ast::ExprKind::Name(name),
                        ..
                    }) = p.exprs.iter().find(|x| x.span == e.span)
                    {
                        locals[slot.0] = name.clone();
                    }
                }
            }
        }
        let params = inst
            .locals
            .iter()
            .take(f.params)
            .enumerate()
            .map(|(n, t)| Ok(format!("{} {}", ty(t, f.span)?, locals[n])))
            .collect::<Result<Vec<_>, Diagnostic>>()?;
        code.push_str(&format!(
            "\n    static {} {}({})\n    {{\n",
            ty(&inst.result, f.span)?,
            names[i],
            params.join(", ")
        ));
        // Слоты параметров объявлены в сигнатуре функции.
        let mut declared: HashSet<_> = (0..f.params).map(SymbolId).collect();
        Emitter {
            h,
            inst,
            names: &names,
            locals: &locals,
        }
        .block(&f.body, 2, &mut code, &mut declared)?;
        code.push_str("    }\n");
    }
    code.push_str("}\n");
    Ok(code)
}

struct Emitter<'a> {
    h: &'a Hir<'a>,
    inst: &'a Instance,
    names: &'a [String],
    locals: &'a [String],
}
impl Emitter<'_> {
    fn expr(&self, id: usize) -> Result<String, Diagnostic> {
        let e = &self.h.expressions[id];
        let bad = || unsupported(e.span);
        let args = |ids: &[usize]| {
            ids.iter()
                .map(|&x| self.expr(x))
                .collect::<Result<Vec<_>, _>>()
        };
        Ok(match &e.kind {
            K::Literal(Value::Str(s)) => serde_json::to_string(s)
                .map_err(|_| bad())?
                .replace('\u{85}', "\\u0085")
                .replace('\u{2028}', "\\u2028")
                .replace('\u{2029}', "\\u2029"),
            K::Literal(Value::Number(Number::Int(n))) if i32::try_from(n).is_ok() => {
                format!("new BigInteger({n})")
            }
            K::Literal(Value::Number(Number::Int(n))) => format!("BigInteger.Parse(\"{n}\")"),
            K::Literal(Value::Bool(b)) => b.to_string(),
            K::Literal(Value::Number(Number::Float(n))) if n.is_finite() => format!("{n:?}d"),
            K::Builtin(Builtin::List, a) => format!(
                "new {} {{ {} }}",
                ty(self.inst.expressions.get(&id).ok_or_else(bad)?, e.span)?,
                args(a)?.join(", ")
            ),
            K::Builtin(Builtin::Get, a)
                if matches!(self.inst.expressions.get(&a[0]), Some(Ty::List(_))) =>
            {
                format!("{}[(int)({})]", self.expr(a[0])?, self.expr(a[1])?)
            }
            K::Builtin(Builtin::Set, a)
                if matches!(self.inst.expressions.get(&a[0]), Some(Ty::List(_))) =>
            {
                format!(
                    "{}[(int)({})] = {}",
                    self.expr(a[0])?,
                    self.expr(a[1])?,
                    self.expr(a[2])?
                )
            }
            K::Field(x, n)
                if n == "length" && matches!(self.inst.expressions.get(x), Some(Ty::List(_))) =>
            {
                format!("new BigInteger({}.Count)", self.expr(*x)?)
            }
            K::Builtin(Builtin::Snapshot, a) => format!(
                "new {}({})",
                ty(self.inst.expressions.get(&id).ok_or_else(bad)?, e.span)?,
                self.expr(a[0])?
            ),
            K::Builtin(Builtin::Length, a) => match self.inst.expressions.get(&a[0]) {
                Some(Ty::List(_)) => format!("new BigInteger({}.Count)", self.expr(a[0])?),
                Some(Ty::Str) => format!("new BigInteger({}.Length)", self.expr(a[0])?),
                _ => return Err(bad()),
            },
            K::Method(x, n, a) if matches!(self.inst.expressions.get(x), Some(Ty::List(_))) => {
                match n.as_str() {
                    "pop" => format!("Pop({})", self.expr(*x)?),
                    "push" => format!("{}.Add({})", self.expr(*x)?, self.expr(a[0])?),
                    _ => return Err(bad()),
                }
            }
            K::Load(slot) => self.locals[slot.0].clone(),
            K::Native(Native::Input, a) => format!("Read({})", args(a)?.join(", ")),
            K::Native(Native::RandInt, a) => format!("RandInt({})", args(a)?.join(", ")),
            K::Builtin(Builtin::Format, a) => format!(
                "(\"\"{})",
                args(a)?
                    .iter()
                    .map(|v| format!(" + Show({v})"))
                    .collect::<String>()
            ),
            K::Call(_, a) => format!(
                "{}({})",
                self.names[*self.inst.calls.get(&id).ok_or_else(bad)?],
                args(a)?.join(", ")
            ),
            K::Unary(op, x) => {
                let op = match *op {
                    "-" | "+" | "!" => *op,
                    "not" => "!",
                    _ => return Err(bad()),
                };
                format!("({op}{})", self.expr(*x)?)
            }
            K::Binary(a, "//", b) if self.inst.expressions.get(&id) == Some(&Ty::Int) => {
                format!("FloorDiv({}, {})", self.expr(*a)?, self.expr(*b)?)
            }
            K::Binary(a, op, b) => {
                if matches!(self.inst.expressions.get(a), Some(Ty::List(_))) {
                    return Err(bad());
                }
                let op = match *op {
                    "+" | "-" | "==" | "!=" | "&&" | "||" => *op,
                    "*" | "<" | ">" | "<=" | ">="
                        if matches!(self.inst.expressions.get(a), Some(Ty::Int | Ty::Float))
                            && self.inst.expressions.get(a) == self.inst.expressions.get(b) =>
                    {
                        *op
                    }
                    "and" => "&&",
                    "or" => "||",
                    _ => return Err(bad()),
                };
                format!("({} {op} {})", self.expr(*a)?, self.expr(*b)?)
            }
            _ => return Err(bad()),
        })
    }

    // declared перечисляет слоты, уже объявленные в этом блоке и внешних.
    fn block(
        &self,
        body: &[Stmt],
        depth: usize,
        out: &mut String,
        declared: &mut HashSet<SymbolId>,
    ) -> Result<(), Diagnostic> {
        let pad = "    ".repeat(depth);
        for s in body {
            let line = match &s.kind {
                S::Bind(v, _) | S::Store(v, _) if self.inst.locals.get(v.0) == Some(&Ty::Unit) => {
                    return Err(unsupported(s.span))
                }
                S::Return(Some(_)) if self.inst.result == Ty::Unit => {
                    return Err(unsupported(s.span))
                }
                S::Assert(x) => format!(
                    "if (!({})) throw new System.IO.InvalidDataException(\"E307 AssertionError: условие не выполнено\");",
                    self.expr(*x)?
                ),
                // Скрытые слоты и переменные из другой ветки объявляются на месте.
                S::Bind(v, x) | S::Store(v, x) => {
                    let keyword = if declared.insert(*v) { "var " } else { "" };
                    format!("{keyword}{} = {};", self.locals[v.0], self.expr(*x)?)
                }
                S::Eval(x) => match self.h.expressions[*x].kind {
                    K::Print(a) => format!("Console.WriteLine(Show({}));", self.expr(a)?),
                    K::PrintInline(a) => format!("Console.Write(Show({}));", self.expr(a)?),
                    K::Call(..) | K::Native(..) | K::Method(..) | K::Builtin(Builtin::Set, _) => {
                        format!("{};", self.expr(*x)?)
                    }
                    _ => format!("_ = {};", self.expr(*x)?),
                },
                S::Return(None) => "return;".into(),
                S::Return(Some(x)) => format!("return {};", self.expr(*x)?),
                S::Break => "break;".into(),
                S::Continue => "continue;".into(),
                S::For(slot, [start, end, step], body) if matches!(&self.h.expressions[*step].kind,K::Literal(Value::Number(Number::Int(n))) if *n==1.into()) =>
                {
                    let v = &self.locals[slot.0];
                    out.push_str(&format!("{pad}for (BigInteger {v} = {}, end_{v} = {}; {v} < end_{v}; {v}++)\n{pad}{{\n",self.expr(*start)?,self.expr(*end)?));
                    self.block(body, depth + 1, out, &mut declared.clone())?;
                    "}".into()
                }
                S::While(x, b) | S::If(x, b, _) => {
                    let keyword = if matches!(s.kind, S::While(..)) {
                        "while"
                    } else {
                        "if"
                    };
                    out.push_str(&format!("{pad}{keyword} ({})\n{pad}{{\n", self.expr(*x)?));
                    self.block(b, depth + 1, out, &mut declared.clone())?;
                    if let S::If(_, _, other) = &s.kind {
                        if !other.is_empty() {
                            out.push_str(&format!("{pad}}}\n{pad}else\n{pad}{{\n"));
                            self.block(other, depth + 1, out, &mut declared.clone())?;
                        }
                    }
                    "}".into()
                }
                _ => return Err(unsupported(s.span)),
            };
            out.push_str(&format!("{pad}{line}\n"));
        }
        Ok(())
    }
}

#[test]
fn csharp_export() {
    let p = crate::parse("fn twice(x) = x * 2\nfn main() { println twice(5) }").unwrap();
    let h = crate::semantic::resolve(&p, None).unwrap();
    let typed = crate::semantic::check(&h).unwrap();
    let code = generate(&p, &h, &typed.instances).unwrap();
    assert!(code.contains("static BigInteger F1(BigInteger v0)"));
    assert!(code.contains("Console.WriteLine(Show(F1("));
}

#[test]
fn csharp_rejects_void_assignment() {
    let p = crate::parse("fn greet() { println \"Hi\" }\nx = greet()\n").unwrap();
    let h = crate::semantic::resolve(&p, None).unwrap();
    let typed = crate::semantic::check(&h).unwrap();
    assert_eq!(generate(&p, &h, &typed.instances).unwrap_err().code, "E701");
}

// Программа со встроенными функциями массивов и сортировки.
#[cfg(test)]
fn export(text: &str) -> String {
    let p = crate::modules::Sources::default()
        .input(Path::new("."), text.to_owned())
        .unwrap();
    let h = crate::semantic::resolve(&p, None).unwrap();
    let typed = crate::semantic::check(&h).unwrap();
    generate(&p, &h, &typed.instances).unwrap()
}

// Вызовы функций без имени алгоритма, кроме главной программы F0.
#[cfg(test)]
fn unnamed(code: &str) -> Vec<String> {
    let mut found = vec![];
    let mut rest = code;
    while let Some(at) = rest.find('F') {
        let tail = &rest[at + 1..];
        let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && digits != "0" && tail[digits.len()..].starts_with('(') {
            found.push(format!("F{digits}"));
        }
        rest = &tail[digits.len()..];
    }
    found
}

// Первое присваивание слота vN внутри функции объявляет его.
#[cfg(test)]
fn assert_declared(code: &str) {
    let name = |text: &str| -> String {
        text.chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect()
    };
    let mut seen: HashSet<String> = HashSet::new();
    for line in code.lines() {
        let text = line.trim_start();
        if text.starts_with("static ") {
            seen.clear();
        }
        let slot = name(text.strip_prefix("var ").unwrap_or(text));
        if slot.len() > 1 && slot.starts_with('v') && slot[1..].bytes().all(|c| c.is_ascii_digit())
        {
            assert!(text.starts_with("var ") || seen.contains(&slot), "{line}");
            seen.insert(slot);
        }
    }
}

#[test]
fn csharp_sort_export() {
    let code = export(include_str!("../../../examples/sort_all.rat"));
    for name in [
        "static List<BigInteger> BubbleSort(List<BigInteger> a)",
        "static List<BigInteger> InsertionSort(List<BigInteger> a)",
        "static List<BigInteger> SelectionSort(List<BigInteger> a)",
        "static List<BigInteger> QuickSort(List<BigInteger> a)",
        "static List<BigInteger> CombSort(List<BigInteger> a)",
        "static void Swap(List<BigInteger> a, BigInteger i, BigInteger j)",
        "static BigInteger Key(List<BigInteger> a, BigInteger i)",
    ] {
        assert_eq!(code.matches(name).count(), 1, "{name}");
    }
    assert!(unnamed(&code).is_empty(), "{code}");
    assert_declared(&code);
}

// Таблица сортируется по первому столбцу, строки переносятся целиком.
#[test]
fn csharp_sort_table_export() {
    let code = export(include_str!("../../../examples/arrays.rat"));
    for name in [
        "static List<BigInteger> QuickSort(List<BigInteger> a)",
        "static List<List<BigInteger>> CombSort(List<List<BigInteger>> a)",
        "static BigInteger KeyMatrix(List<List<BigInteger>> a, BigInteger i)",
        "static List<List<BigInteger>> Matrix(BigInteger size)",
        "static List<List<BigInteger>> FillPairs(",
    ] {
        assert_eq!(code.matches(name).count(), 1, "{name}");
    }
    for name in [
        "Zeros(",
        "Fill(",
        "RandInt(",
        "var v2 = new List<List<BigInteger>>(v1);",
    ] {
        assert!(code.contains(name), "{name}");
    }
    assert!(unnamed(&code).is_empty(), "{code}");
    assert_declared(&code);
}

// Лямбды в библиотеке сортировки не проходят экспорт C# и дают E701.
#[test]
fn sort_library_has_no_closures() {
    let text = include_str!("../../../runtime/sort.rat");
    assert!(!text.contains("=>"), "{text}");
}

#[test]
fn csharp_rejects_text_list() {
    let p = crate::modules::Sources::default()
        .input(Path::new("."), "println [\"hello\"]".to_owned())
        .unwrap();
    let h = crate::semantic::resolve(&p, None).unwrap();
    let typed = crate::semantic::check(&h).unwrap();
    assert_eq!(generate(&p, &h, &typed.instances).unwrap_err().code, "E701");
}
