use super::*;
use std::{
    fs::{File, OpenOptions},
    io::{Read as _, Write as _},
    path::PathBuf,
};
fn error(s: Span) -> Diagnostic {
    Diagnostic::new(
        s,
        "E303",
        "проверьте путь, права, UTF-8 и размер файла (до 1 МиБ)",
    )
}
fn io_error(s: Span, e: std::io::Error) -> Diagnostic {
    use std::io::ErrorKind::*;
    Diagnostic::new(
        s,
        "E303",
        match e.kind() {
            NotFound => "файл или каталог не найден",
            AlreadyExists => "файл уже существует",
            PermissionDenied => "нет прав доступа к файлу",
            InvalidData => "содержимое файла не в UTF-8",
            _ => "ошибка файловой системы",
        },
    )
}
fn resolve(root: &Path, name: &str, s: Span) -> Result<PathBuf> {
    let path = Path::new(name);
    if !path.components().all(|c| {
        matches!(
            c,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    }) {
        return Err(error(s));
    }
    let dir = root
        .join(path.parent().ok_or_else(|| error(s))?)
        .canonicalize()
        .map_err(|e| io_error(s, e))?;
    if !dir.starts_with(root) {
        return Err(error(s));
    }
    Ok(dir.join(path.file_name().ok_or_else(|| error(s))?))
}
pub(super) fn read(root: &Path, name: &str, s: Span) -> Result<V> {
    let path = resolve(root, name, s)?;
    let meta = path.symlink_metadata().map_err(|e| io_error(s, e))?;
    if !meta.is_file() || meta.len() > LIMIT as u64 {
        return Err(error(s));
    }
    let mut text = String::new();
    File::open(path)
        .and_then(|f| f.take(LIMIT as u64 + 1).read_to_string(&mut text))
        .map_err(|e| io_error(s, e))?;
    if text.len() > LIMIT {
        return Err(error(s));
    }
    Ok(V::Str(text))
}
#[derive(Clone)]
pub(super) struct Pending {
    path: PathBuf,
    text: String,
    span: Span,
}
impl Pending {
    pub(super) fn prepare(root: &Path, name: &str, text: &str, s: Span) -> Result<Self> {
        let path = resolve(root, name, s)?;
        if text.len() > LIMIT {
            return Err(error(s));
        }
        match path.symlink_metadata() {
            Ok(_) => return Err(Diagnostic::new(s, "E303", "файл уже существует")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(io_error(s, e)),
        }
        Ok(Self {
            path,
            text: text.to_owned(),
            span: s,
        })
    }
    pub(super) fn read(&self, root: &Path, name: &str, s: Span) -> Result<V> {
        if resolve(root, name, s)? == self.path {
            return Ok(V::Str(self.text.clone()));
        }
        read(root, name, s)
    }
    pub(super) fn commit(self) -> Result<V> {
        let Self {
            path,
            text,
            span: s,
        } = self;
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| io_error(s, e))?;
        f.write_all(text.as_bytes()).map_err(|e| io_error(s, e))?;
        Ok(V::Unit)
    }
}
#[test]
fn stdlib_fs_denial() {
    assert_eq!(
        resolve(Path::new("."), "../outside", TEST_SPAN)
            .unwrap_err()
            .code,
        "E303"
    );
}
