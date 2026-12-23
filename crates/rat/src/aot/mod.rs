mod input;
#[cfg(test)]
mod object;
use crate::semantic::{Pass, Row};
use crate::{bytecode, modules, project};
use std::sync::OnceLock;
use std::{fs, path::Path, process::Command};
#[cfg(test)]
mod reference;
#[cfg(test)]
#[derive(Clone, Copy)]
enum Profile {
    Debug,
    Release,
    Size,
    Fast,
}

const BACKEND: &str = concat!(
    include_str!("../../../../compiler/prepare.rat"),
    "\n",
    include_str!("../../../../compiler/arm64.rat"),
    "\n",
    include_str!("../../../../compiler/macho.rat"),
    "\n",
    include_str!("../../../../compiler/build.rat")
);
static PASS: Pass = Pass(BACKEND, OnceLock::new());
type Rows = Result<Vec<Row>, String>;
fn diagnostic(e: crate::diagnostic::Diagnostic) -> String {
    format!("{} byte {}: {}", e.code, e.span.start, e.message)
}
pub fn build(args: &[String]) -> Result<(), String> {
    build_with(args, |input| PASS.run(input).map_err(diagnostic))
}
pub(crate) fn build_with(
    args: &[String],
    mut run: impl FnMut(Vec<Row>) -> Rows,
) -> Result<(), String> {
    let host = cfg!(all(target_os = "macos", target_arch = "aarch64"));
    let request = Row::new("Args", host as usize).words(args.to_vec());
    let plan = run(vec![request])?;
    if let [error] = plan.as_slice() {
        if error.tag == "Error" {
            return Err(error.text.clone());
        }
    }
    let Some((output, steps)) = plan.split_first() else {
        return Err("пустой план сборки".into());
    };
    if output.tag != "Output" {
        return Err("нет пути сборки".into());
    }
    let out = Path::new(&output.text);
    if out.symlink_metadata().is_ok() {
        return Err("выходной файл уже существует".into());
    }
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = tempfile::Builder::new()
        .prefix(".rat-link-")
        .tempdir_in(parent.canonicalize().map_err(system)?)
        .map_err(system)?;
    let object = dir.path().join("main.o");
    let executable = dir.path().join("app");
    let mut sdk = None;
    for (index, step) in steps.iter().enumerate() {
        match step.tag.as_str() {
            "Program" | "Compiler" => {
                let [source] = step.words.as_slice() else {
                    return Err("нет исходного файла".into());
                };
                let compiler = step.tag == "Compiler";
                let m = load(Path::new(source), compiler)?;
                let chunks = run(input::rows(&m, &step.text, compiler)?)?;
                fs::write(&object, encode(&chunks)?).map_err(system)?;
            }
            "SDK" => sdk = Some(sdk_path()?),
            "Link" => link(&step.words, sdk.as_deref(), &object, &executable)?,
            "Publish" if index + 1 == steps.len() => {
                return fs::hard_link(&executable, out).map_err(system)
            }
            _ => return Err(format!("неверный шаг сборки {}", step.tag)),
        }
    }
    Err("нет завершающего шага сборки".into())
}
fn system(e: std::io::Error) -> String {
    format!("E501: {e}")
}

// Универсальная запись числовых блоков. Разметку файла задаёт Ratato.
fn encode(parts: &[Row]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    for part in parts {
        match part.tag.as_str() {
            "LE32" => {
                for &n in &part.kids {
                    bytes.extend(
                        u32::try_from(n)
                            .map_err(|_| "слово вне диапазона u32")?
                            .to_le_bytes(),
                    );
                }
            }
            "Bytes" => {
                for &n in &part.kids {
                    bytes.push(u8::try_from(n).map_err(|_| "байт вне диапазона u8")?);
                }
            }
            _ => return Err("неизвестный формат данных".into()),
        }
    }
    if bytes.is_empty() {
        return Err("пустой объектный файл".into());
    }
    Ok(bytes)
}
fn load(path: &Path, compiler: bool) -> Result<crate::mir::Mir, String> {
    let mut sources = modules::Sources::default();
    let mut program = if compiler {
        let root = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        sources.compiler(&root)?
    } else {
        let project = path
            .is_dir()
            .then(|| project::Project::open(path))
            .transpose()?;
        sources.load(
            project.as_ref().map_or(path, |p| &p.entry),
            project.as_ref().map(|p| p.root.as_path()),
        )?
    };
    program.tests.clear();
    let render = |e| sources.render(&e, &program);
    let mut h = crate::semantic::resolve(&program, None).map_err(render)?;
    let typed = crate::semantic::check(&h).map_err(render)?;
    // Как и у встроенных проходов, аргумент главной функции передаёт хост.
    if compiler {
        h.functions[h.entry].body.remove(0);
    }
    let mut m = crate::semantic::lower(&h, &typed).map_err(render)?;
    if compiler {
        m[0].captures = vec![0];
    }
    bytecode::verify_mir(&m, h.functions[h.entry].span).map_err(render)?;
    Ok(m)
}
fn sdk_path() -> Result<String, String> {
    let sdk = Command::new("/usr/bin/xcrun")
        .arg("--show-sdk-path")
        .output()
        .map_err(system)?;
    if !sdk.status.success() {
        return Err("E501: отсутствует SDK macOS".into());
    }
    Ok(String::from_utf8_lossy(&sdk.stdout).trim().to_owned())
}
fn link(
    args: &[String],
    sdk: Option<&str>,
    object: &Path,
    executable: &Path,
) -> Result<(), String> {
    let mut ld = Command::new("/usr/bin/ld");
    // У компилятора нет произвольного доступа к командам или путям записи.
    if args.first().map(String::as_str) != Some("Output") {
        return Err("нет выхода ld".into());
    }
    // Фиксируем путь до разбора остальных флагов, чтобы неполный флаг
    // не поглотил -o и не оставил a.out в рабочем каталоге.
    ld.arg("-o").arg(executable);
    for arg in &args[1..] {
        match arg.as_str() {
            "SDK" => ld.arg(sdk.ok_or("не указан SDK")?),
            "Runtime" => ld.arg(
                std::env::current_exe()
                    .map_err(system)?
                    .with_file_name("librat.a"),
            ),
            "Object" => ld.arg(object),
            "-arch" | "arm64" | "-platform_version" | "macos" | "11.0" | "-syslibroot"
            | "-dead_strip" | "-S" | "-x" | "-lSystem" | "-liconv" => ld.arg(arg),
            _ => return Err(format!("E501: неизвестный аргумент ld {arg}")),
        };
    }
    let result = ld.output().map_err(system)?;
    if !result.status.success() {
        return Err(format!("E501: {}", String::from_utf8_lossy(&result.stderr)));
    }
    Ok(())
}

#[test]
fn aot_ratato_matches_reference() {
    let m = crate::semantic::pass_mir(BACKEND).unwrap();
    for (name, profile) in [
        ("debug", Profile::Debug),
        ("fast", Profile::Fast),
        ("release", Profile::Release),
        ("size", Profile::Size),
    ] {
        let input = input::rows(&m, name, false).unwrap();
        let actual = encode(&PASS.run(input).unwrap()).unwrap();
        let expected = reference::compile(&m, profile).unwrap();
        assert!(actual == expected, "различается профиль {name}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    static MACH: Pass = Pass(
        concat!(
            include_str!("../../../../compiler/macho.rat"),
            "\nfn transform(input){return machObject(input[0],input[1])}"
        ),
        OnceLock::new(),
    );
    fn object_bytes(words: &[u32], calls: &[(usize, &str)]) -> Result<Vec<u8>, String> {
        let code = Row::new("Code", 0).kids(words.iter().map(|&x| x as usize).collect());
        let links = Row::new("Links", 0)
            .kids(calls.iter().map(|x| x.0).collect())
            .words(calls.iter().map(|x| x.1.to_string()).collect());
        encode(&MACH.run(vec![code, links]).map_err(diagnostic)?)
    }
    #[test]
    fn aot_macho_alignment_and_symbols() {
        let bl = 0x94000000;
        for (words, calls) in [
            (vec![0], vec![]),
            (vec![bl, bl], vec![(0, "rat_print"), (1, "rat_print")]),
            (vec![bl, 0, bl], vec![(0, "rat_start_v2"), (2, "rat_print")]),
        ] {
            assert_eq!(
                object_bytes(&words, &calls).unwrap(),
                object::encode(&words, &calls).unwrap()
            );
        }
    }
    #[test]
    fn aot_macho_invalid_calls() {
        assert!(object_bytes(&[], &[]).is_err());
        assert!(object_bytes(&[0], &[(0, "rat_print")]).is_err());
        for sites in [vec![1], vec![0, 0]] {
            let calls: Vec<_> = sites.into_iter().map(|i| (i, "rat_print")).collect();
            assert!(object_bytes(&[0x94000000], &calls).is_err());
        }
    }
    #[test]
    fn aot_reject_invalid_build_steps() {
        let folder = tempfile::tempdir().unwrap();
        let out = folder.path().join("app");
        for step in ["Unknown", "Link", "Publish"] {
            let result = build_with(&[], |_| {
                Ok(vec![
                    Row::new("Output", 0).text(out.to_str().unwrap()),
                    Row::new(step, 0).words(vec!["Output".into(), "-o".into()]),
                ])
            });
            assert!(result.is_err());
            assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
        }
        assert!(encode(&[Row::new("Bytes", 0).kids(vec![256])]).is_err());
    }
}

#[test]
fn aot_prepare_mir_fixtures() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = dir.path().join("calls.rat");
    fs::write(
        &fixture,
        r#"
fn main() {
    offset = 1
    twice = n => n * 2 + offset
    try {
        print twice(later(3))
        print 1 / 0
    } except DivisionError {
        print "é中🐀\n\t\"\\"
    } finally {print -0.5}
    print 123456789012345678901234567890
}
fn later(x) {return x + 1}
"#,
    )
    .unwrap();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for path in [
        fixture,
        examples.join("classes.rat"),
        examples.join("parallel.rat"),
        examples.join("tasks.rat"),
    ] {
        let m = load(&path, false).unwrap();
        for (name, profile) in [("debug", Profile::Debug), ("fast", Profile::Fast)] {
            let code = PASS.run(input::rows(&m, name, false).unwrap()).unwrap();
            let actual = encode(&code).unwrap();
            let expected = reference::compile(&m, profile).unwrap();
            assert!(actual == expected, "{} {name}", path.display());
        }
    }
}

#[test]
fn aot_prepare_long_utf8_literal() {
    // Размер больше 65535 байт требует второй инструкции загрузки длины.
    // Подменяем значение в MIR, чтобы проверять упаковку отдельно от лексера.
    let mut m = crate::semantic::pass_mir("fn transform(input){return \"sample\"}").unwrap();
    let mut changed = false;
    for value in m.iter_mut().flat_map(|f| &mut f.constants) {
        if let crate::runtime::Value::Str(text) = value {
            if text == "sample" {
                *text = "aé中🐀".repeat(6600) + "\0\u{8}\u{c}\n\r\t\"\\";
                changed = true;
            }
        }
    }
    assert!(changed);
    let code = PASS.run(input::rows(&m, "debug", false).unwrap()).unwrap();
    let actual = encode(&code).unwrap();
    let expected = reference::compile(&m, Profile::Debug).unwrap();
    assert!(actual == expected);
}
