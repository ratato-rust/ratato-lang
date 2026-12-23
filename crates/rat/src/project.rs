use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, String>;
fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}
const MAIN: &str = "println \"Привет, Ratato!\"\n";
const TEST: &str =
    "from std.math import sqrt\n\ntest \"корень\" {\n    assert sqrt(81) == 9.0\n}\n";
pub fn create(root: &Path, new: bool) -> Result<()> {
    if new {
        fs::create_dir(root).map_err(|e| io(root, e))?;
    }
    let root = root.canonicalize().map_err(|e| io(root, e))?;
    let name = root
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Недопустимое имя проекта")?;
    let manifest = format!(
        "[project]\nname = {}\nversion = \"0.1.0\"\ntype = \"app\"\nentry = \"src/main.rat\"\n",
        toml::Value::String(name.into())
    );
    let files = [
        ("ratato.toml", manifest.as_str()),
        ("requirements.txt", ""),
        ("src/main.rat", MAIN),
        ("tests/basic.rat", TEST),
    ];
    let dirs = ["src", "tests", "assets"].map(|d| root.join(d));
    for d in &dirs {
        if d.try_exists().map_err(|e| io(d, e))?
            && !d.symlink_metadata().map_err(|e| io(d, e))?.is_dir()
        {
            return Err(format!("Конфликт: {}", d.display()));
        }
    }
    for (file, _) in files {
        let p = root.join(file);
        match p.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(io(&p, e)),
            Ok(_) => return Err(format!("Конфликт: {}", p.display())),
        }
    }
    for d in dirs {
        if !d.is_dir() {
            fs::create_dir(&d).map_err(|e| io(&d, e))?;
        }
    }
    for (file, data) in files {
        let path = root.join(file);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut f| f.write_all(data.as_bytes()))
            .map_err(|e| io(&path, e))?;
    }
    Ok(())
}
pub struct Project {
    pub root: PathBuf,
    pub entry: PathBuf,
}
impl Project {
    pub fn open(dir: &Path) -> Result<Self> {
        let root = dir.canonicalize().map_err(|e| io(dir, e))?;
        let file = root.join("ratato.toml");
        let data = fs::read_to_string(&file).map_err(|e| io(&file, e))?;
        let doc = data
            .parse::<toml::Value>()
            .map_err(|e| format!("ratato.toml: {e}"))?;
        let field = |k: &str| {
            doc.get("project")
                .and_then(|p| p.get(k))
                .and_then(|v| v.as_str())
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| format!("ratato.toml: ожидается project.{k}"))
        };
        field("name")?;
        field("version")?;
        if field("type")? != "app" {
            return Err("ratato.toml: ожидается тип app".into());
        }
        let path = Path::new(field("entry")?);
        if path.is_absolute() {
            return Err("ratato.toml: нужен относительный путь".into());
        }
        let entry = root.join(path).canonicalize().map_err(|e| io(path, e))?;
        if !entry.starts_with(&root)
            || !entry.is_file()
            || !entry.extension().is_some_and(|e| e == "rat")
        {
            return Err("ratato.toml: нужен файл .rat внутри проекта".into());
        }
        Ok(Self { root, entry })
    }
    pub fn tests(&self) -> Result<Vec<PathBuf>> {
        let mut result = vec![];
        let mut dirs = vec![self.root.join("tests")];
        while let Some(d) = dirs.pop() {
            if !d.try_exists().map_err(|e| io(&d, e))? {
                continue;
            }
            if !d.symlink_metadata().map_err(|e| io(&d, e))?.is_dir() {
                return Err("Ожидается каталог tests".into());
            }
            for item in fs::read_dir(&d).map_err(|e| io(&d, e))? {
                let item = item.map_err(|e| io(&d, e))?;
                let t = item.file_type().map_err(|e| io(&d, e))?;
                let p = item.path();
                if t.is_dir() {
                    dirs.push(p)
                } else if t.is_file()
                    && p.extension().is_some_and(|e| e == "rat")
                    && p != self.entry
                {
                    result.push(p)
                }
            }
        }
        result.sort();
        Ok(result)
    }
}
