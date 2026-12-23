//! Команда rat docs: сайт руководства в браузере, текст в терминале, запись сайта.
use crate::site;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const GUIDE: &str = include_str!("../../../docs/GUIDE.md");
const VERSION: &str = env!("CARGO_PKG_VERSION");

// rat docs [ТЕМА] открывает сайт, --text печатает текст, --site [-o КАТАЛОГ] записывает файл.
pub fn command(args: &[String], help: &str) -> Result<(), String> {
    let mut topic = None;
    let mut text = false;
    let mut write = false;
    let mut out = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--text" if !text => text = true,
            "--site" if !write => write = true,
            "-o" if out.is_none() => {
                out = Some(args.next().ok_or_else(|| usage(help))?);
            }
            name if topic.is_none() && !name.starts_with('-') => topic = Some(name),
            _ => return Err(usage(help)),
        }
    }
    if (text && (write || out.is_some())) || (write && topic.is_some()) {
        return Err(usage(help));
    }
    let topic = match topic {
        Some(name) if name != "all" => {
            Some(site::resolve(GUIDE, name).ok_or_else(|| not_found(name))?)
        }
        _ => None,
    };
    if text {
        return terminal(topic.as_ref());
    }
    let path = if write {
        // Без -o сайт записывается туда, откуда его открывает rat docs.
        let dir = match out {
            Some(dir) => PathBuf::from(dir.as_str()),
            None => site::directory()?,
        };
        store(&dir)?
    } else {
        ensure()?
    };
    // Путь к файлу печатается всегда: вкладку легко потерять, файл остаётся.
    println!("{}", path.display());
    if write {
        return Ok(());
    }
    let fragment = topic.map_or(String::new(), |t| t.id);
    launch(&site::file_url(&path, &fragment), &path)
}

fn usage(help: &str) -> String {
    help.trim_end().to_owned()
}

fn not_found(name: &str) -> String {
    format!("Тема «{name}» не найдена. Попробуйте rat docs sort, rat docs read или весь сайт командой rat docs")
}

fn terminal(topic: Option<&site::Topic>) -> Result<(), String> {
    let text = match topic {
        None => GUIDE,
        Some(topic) => site::section(GUIDE, topic),
    };
    match std::io::stdout().lock().write_all(text.as_bytes()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn store(dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("E710 {}: {e}", dir.display()))?;
    let file = dir.join("index.html");
    // Пишем рядом и переименовываем, чтобы читатель не увидел половину файла.
    let tmp = dir.join(format!("index.{}.tmp", std::process::id()));
    fs::write(&tmp, site::render(GUIDE, VERSION))
        .and_then(|()| fs::rename(&tmp, &file))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("E710 {}: {e}", file.display())
        })?;
    Ok(file)
}

// Скачанный установщиком сайт той же версии остаётся на месте.
fn ensure() -> Result<PathBuf, String> {
    let dir = site::directory()?;
    let file = dir.join("index.html");
    let marker = format!("content=\"rat {VERSION}\"").into_bytes();
    if fs::read(&file).is_ok_and(|data| data.windows(marker.len()).any(|w| w == marker)) {
        return Ok(file);
    }
    store(&dir)
}

// Программа из BROWSER получает адрес аргументом, иначе — средство самой системы.
fn launch(url: &str, path: &Path) -> Result<(), String> {
    let mut command = match std::env::var_os("BROWSER").filter(|b| !b.is_empty()) {
        Some(browser) => Command::new(browser),
        None if cfg!(target_os = "windows") => {
            let mut system = Command::new("cmd");
            system.args(["/C", "start", ""]);
            system
        }
        None => Command::new(if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        }),
    };
    command.arg(url).stdout(Stdio::null()).stderr(Stdio::null());
    if command.spawn().is_ok() {
        return Ok(());
    }
    Err(format!(
        "Не удалось открыть браузер. Сайт сохранён: {}. Откройте файл вручную или прочитайте руководство в терминале командой rat docs --text",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docs_usage() {
        let help = "Usage: rat КОМАНДА\n";
        for args in [
            vec!["--bad"],
            vec!["--text", "--site"],
            vec!["--text", "-o", "site"],
            vec!["--site", "sort"],
            vec!["-o"],
            vec!["sort", "list"],
            vec!["--site", "--site"],
        ] {
            let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
            assert_eq!(command(&args, help).unwrap_err(), "Usage: rat КОМАНДА");
        }
        assert_eq!(
            command(&["нет-такой-темы".to_owned()], help).unwrap_err(),
            "Тема «нет-такой-темы» не найдена. Попробуйте rat docs sort, rat docs read или весь сайт командой rat docs"
        );
    }
}
