//! Локальный индекс и установка по содержимому. Код из архива не исполняется.
//! Только ratato.lock делает проверенный объект кеша доступным для импорта.
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

type Result<T> = std::result::Result<T, String>;
const LIMIT: u64 = 1024 * 1024;
const MAX: usize = 256;
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Package {
    name: String,
    version: Version,
    sha256: String,
    #[serde(default)]
    dependencies: BTreeMap<String, Version>,
}
#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Lock {
    source: PathBuf,
    direct: BTreeMap<String, Version>,
    packages: Vec<Package>,
}
impl Package {
    fn file(&self) -> String {
        format!("{}-{}.zip", self.name, self.version)
    }
    fn validate(&self) -> Result<()> {
        valid_name(&self.name)?;
        if self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(format!("неверная сумма SHA-256 для {}", self.name));
        }
        for name in self.dependencies.keys() {
            valid_name(name)?
        }
        Ok(())
    }
    fn module(&self, bytes: &[u8]) -> Result<String> {
        self.validate()?;
        if format!("{:x}", Sha256::digest(bytes)) != self.sha256 {
            return Err(format!("не совпала сумма SHA-256 для {}", self.file()));
        }
        let bad = || format!("повреждённый архив {}", self.file());
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| bad())?;
        if zip.len() != 1 {
            return Err("в архиве ожидается один модуль .rat".into());
        }
        let mut file = zip.by_index(0).map_err(|_| bad())?;
        if !file.is_file()
            || file.enclosed_name().is_none()
            || file.name_raw() != format!("{}.rat", self.name).as_bytes()
        {
            return Err(format!("недопустимый путь в архиве {}", self.file()));
        }
        if file.size() > LIMIT
            || file.compression() != zip::CompressionMethod::Stored
            || file.encrypted()
        {
            return Err(bad());
        }
        let mut text = String::new();
        (&mut file)
            .take(LIMIT + 1)
            .read_to_string(&mut text)
            .map_err(|_| bad())?;
        if text.len() as u64 != file.size() {
            return Err(bad());
        }
        Ok(text)
    }
}
fn valid_name(s: &str) -> Result<()> {
    if s.is_empty()
        || s.len() > 64
        || !s
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_alphabetic() || b == b'_' || (i > 0 && b.is_ascii_digit()))
        || matches!(s, "std" | "python")
    {
        return Err(format!("недопустимое имя пакета {s}"));
    }
    Ok(())
}
fn read(path: &Path) -> Result<Vec<u8>> {
    let fail = || format!("не удалось прочитать {}", path.display());
    if !path.symlink_metadata().map_err(|_| fail())?.is_file() {
        return Err(fail());
    }
    let mut bytes = vec![];
    fs::File::open(path)
        .map_err(|_| fail())?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| fail())?;
    if bytes.len() as u64 > LIMIT {
        return Err(format!("файл больше 1 МиБ: {}", path.display()));
    }
    Ok(bytes)
}
fn directory(root: &Path, create: bool) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for name in [".ratato", "packages"] {
        path.push(name);
        if create && !path.exists() {
            fs::create_dir(&path).map_err(|e| e.to_string())?
        }
        if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(format!("нужен каталог кеша без ссылок {}", path.display()));
        }
    }
    Ok(path)
}
fn stage(path: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    if bytes.len() as u64 > LIMIT {
        return Err("файл больше 1 МиБ".into());
    }
    let mut f =
        NamedTempFile::new_in(path.parent().ok_or("неверный путь")?).map_err(|e| e.to_string())?;
    f.write_all(bytes)
        .and_then(|_| f.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    Ok(f)
}
fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    stage(path, bytes)?
        .persist(path)
        .map_err(|e| e.to_string())?;
    Ok(())
}
fn lock(root: &Path) -> Result<Lock> {
    let path = root.join("ratato.lock");
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(Lock::default());
    }
    let lock: Lock =
        serde_json::from_slice(&read(&path)?).map_err(|e| format!("ratato.lock: {e}"))?;
    for p in &lock.packages {
        p.validate()?
    }
    Ok(lock)
}
fn spec(text: &str) -> Result<(&str, Option<Version>)> {
    let (name, version) = match text.trim().split_once("==") {
        Some((n, v)) => (
            n,
            Some(Version::parse(v).map_err(|_| format!("нужна точная версия {text}"))?),
        ),
        None => (text.trim(), None),
    };
    valid_name(name)?;
    Ok((name, version))
}
type Requirements = BTreeMap<String, Option<Version>>;
fn requirements(text: &str) -> Result<Requirements> {
    let mut result = Requirements::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (name, version) = spec(line)?;
        if result.insert(name.into(), version).is_some() {
            return Err(format!("повтор или конфликт версий {name}"));
        }
    }
    Ok(result)
}
fn resolve(index: &[Package], old: &Lock, direct: &Requirements, source: PathBuf) -> Result<Lock> {
    let mut queue: VecDeque<_> = direct.iter().map(|(n, v)| (n.clone(), v.clone())).collect();
    let mut selected = BTreeMap::<String, Package>::new();
    while let Some((name, requested)) = queue.pop_front() {
        if let Some(p) = selected.get(&name) {
            if requested.is_some_and(|v| v != p.version) {
                return Err(format!("конфликт версий {name}"));
            }
            continue;
        }
        if selected.len() >= MAX {
            return Err("слишком много зависимостей".into());
        }
        let pinned = old.packages.iter().find(|p| p.name == name);
        let wanted = requested.as_ref().or_else(|| pinned.map(|p| &p.version));
        let p = index
            .iter()
            .filter(|p| p.name == name && wanted.is_none_or(|v| *v == p.version))
            .max_by_key(|p| &p.version)
            .ok_or_else(|| {
                format!(
                    "в индексе нет пакета {name} {}",
                    wanted.map(ToString::to_string).unwrap_or_default()
                )
            })?;
        if pinned.is_some_and(|prev| prev.version == p.version && prev != p) {
            return Err(format!(
                "изменились данные закреплённой версии {}",
                p.file()
            ));
        }
        for (dep, version) in &p.dependencies {
            if direct
                .get(dep)
                .and_then(Option::as_ref)
                .is_some_and(|v| v != version)
            {
                return Err(format!(
                    "конфликт версий {dep}: {} требует {version}",
                    p.name
                ));
            }
            queue.push_front((dep.clone(), Some(version.clone())))
        }
        selected.insert(name, p.clone());
    }
    let direct = direct
        .keys()
        .map(|n| (n.clone(), selected[n].version.clone()))
        .collect();
    Ok(Lock {
        source,
        direct,
        packages: selected.into_values().collect(),
    })
}
pub fn command(args: &[String]) -> Result<()> {
    let root = crate::project::Project::open(Path::new("."))?.root;
    let cache = directory(&root, true)?;
    let guard_path = cache.join("install.guard");
    if guard_path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err("недопустимый файл блокировки".into());
    }
    let guard = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(guard_path)
        .map_err(|e| e.to_string())?;
    fs2::FileExt::try_lock_exclusive(&guard).map_err(|_| "установка уже идёт")?;
    let req = root.join("requirements.txt");
    let original = if req.exists() {
        String::from_utf8(read(&req)?).map_err(|_| "requirements.txt должен быть UTF-8")?
    } else {
        String::new()
    };
    let mut updated = original.clone();
    let mut index = None;
    let mut offline = false;
    let mut words = vec![];
    let mut it = args[1..].iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--index" => index = Some(PathBuf::from(it.next().ok_or("укажите каталог индекса")?)),
            "--offline" => offline = true,
            _ => words.push(arg.as_str()),
        }
    }
    let old = lock(&root)?;
    let removing = args[0] == "uninstall";
    if removing && (index.is_some() || offline) {
        return Err("rat uninstall NAME".into());
    }
    match words.as_slice() {
        ["-r", "requirements.txt"] if !removing => (),
        [arg] => {
            let (name, version) = spec(arg)?;
            if removing && version.is_some() {
                return Err("укажите только имя пакета".into());
            }
            let current = requirements(&original)?;
            if removing {
                if !current.contains_key(name) {
                    return Err(format!("{name} не входит в прямые зависимости"));
                }
                updated = original
                    .split_inclusive('\n')
                    .filter(|line| {
                        line.split('#')
                            .next()
                            .unwrap_or("")
                            .trim()
                            .split("==")
                            .next()
                            != Some(name)
                    })
                    .collect();
            } else if let Some(previous) = current.get(name) {
                if version.is_some() && previous != &version {
                    return Err(format!("конфликт версий {name}, измените requirements.txt"));
                }
            } else {
                if !updated.is_empty() && !updated.ends_with('\n') {
                    updated.push('\n')
                }
                updated.push_str(arg);
                updated.push('\n')
            }
        }
        _ => {
            return Err(
                "rat install NAME или rat install -r requirements.txt или rat uninstall NAME"
                    .into(),
            )
        }
    }
    let direct = requirements(&updated)?;
    if offline && index.is_some() {
        return Err("используйте --offline без --index".into());
    }
    let source = if let Some(path) = index {
        path
    } else if old.source.as_os_str().is_empty() {
        root.join("index")
    } else {
        old.source.clone()
    };
    let source = if source.is_absolute() {
        source
    } else {
        root.join(source)
    };
    let index_data = cache.join("index.json");
    let bytes = if removing {
        serde_json::to_vec(&old.packages).map_err(|e| e.to_string())?
    } else if offline {
        if index_data.exists() {
            read(&index_data)?
        } else {
            serde_json::to_vec(&old.packages).map_err(|e| e.to_string())?
        }
    } else {
        read(&source.join("index.json"))?
    };
    let entries: Vec<Package> =
        serde_json::from_slice(&bytes).map_err(|e| format!("index.json: {e}"))?;
    let mut seen = std::collections::BTreeSet::new();
    for p in &entries {
        p.validate()?;
        if !seen.insert((&p.name, &p.version)) {
            return Err(format!("повтор версии {}", p.file()));
        }
    }
    let next = resolve(&entries, &old, &direct, source)?;
    for p in &next.packages {
        let object = cache.join(&p.sha256);
        let bytes = if offline || removing {
            read(&object).map_err(|_| format!("в кеше нет {} {}", p.name, p.version))?
        } else {
            read(&next.source.join(p.file()))?
        };
        p.module(&bytes)?;
        if !offline && !removing && read(&object).ok().as_ref() != Some(&bytes) {
            save(&object, &bytes)?
        }
    }
    if !removing && !offline {
        save(&index_data, &bytes)?
    }
    let path = root.join("ratato.lock");
    let pending = stage(
        &path,
        &serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?,
    )?;
    if original != updated {
        save(&req, updated.as_bytes())?
    }
    if let Err(e) = pending.persist(&path) {
        if original != updated {
            save(&req, original.as_bytes())?
        }
        return Err(e.to_string());
    }
    println!("Пакетов в проекте: {}", next.packages.len());
    Ok(())
}

pub fn module(root: &Path, name: &str) -> Result<Option<(PathBuf, String)>> {
    let lock = lock(root)?;
    let Some(p) = lock.packages.iter().find(|p| p.name == name) else {
        return Ok(None);
    };
    let cache = directory(root, false)?;
    let bytes =
        read(&cache.join(&p.sha256)).map_err(|_| format!("в кеше нет {} {}", name, p.version))?;
    let text = p.module(&bytes)?;
    Ok(Some((
        cache.join(&p.sha256).join(format!("{name}.rat")),
        text,
    )))
}
