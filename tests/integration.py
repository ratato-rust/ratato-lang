"""Локальные пакеты и изолированный мост CPython. Запускаем только собственные примеры."""
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
BIN = Path(os.environ.get("CARGO_TARGET_DIR", ROOT/"target")).resolve()/"debug"/("rat.exe" if os.name=="nt" else "rat")
AOT = platform.system()=="Darwin" and platform.machine()=="arm64"
CLEAN = {k:v for k,v in os.environ.items() if k not in ("RAT_PYTHON","RAT_PYTHON_BRIDGE")}


def run(folder, *args, output=None, error=None, env=CLEAN, binary=BIN):
    p = subprocess.run([binary,*args], cwd=folder, env=env, capture_output=True, timeout=30)
    assert p.returncode == int(error is not None), (args,p.returncode,p.stderr[:500])
    if error:
        assert error.encode() in p.stderr and not p.stdout, (args,p.stderr,p.stdout)
    else:
        assert not p.stderr and (output is None or p.stdout.decode()==output), (args,p.stdout,p.stderr)


def guide(section):
    text=(ROOT/"docs/GUIDE.md").read_text(encoding="utf-8")
    return text.split("## "+section+"\n",1)[1].split("```rat\n",1)[1].split("```",1)[0]


def packages(folder):
    app = folder/"Моя игра"
    run(folder,"new",app)
    index = folder/"локальный индекс"
    shutil.copytree(ROOT/"tests/index",index)
    install = ("install","scores","--index",index)
    run(app,*install,output="Пакетов в проекте: 2\n")
    req = app/"requirements.txt"
    lock = app/"ratato.lock"
    initial = lock.read_bytes()
    assert req.read_text()=="scores\n"
    graph = json.loads(initial)
    assert graph["direct"]=={"scores":"1.0.0"}
    assert [p["name"] for p in graph["packages"]]==["scores","twice"]
    run(app,*install)
    assert lock.read_bytes()==initial
    (app/"src/main.rat").write_text(guide("Пакеты для проекта"),encoding="utf-8")
    run(app,"run",output="9\n")
    if AOT:
        run(app,"build",".","-o",folder/"native")
        run(app,output="9\n",binary=folder/"native")

    def refused(*args,reason):
        before = req.read_bytes()
        run(app,*args,error=reason)
        assert lock.read_bytes()==initial and req.read_bytes()==before

    archive = index/"scores-1.0.0.zip"
    ok = archive.read_bytes()
    archive.write_bytes(ok+b"!")
    refused(*install,reason="SHA-256")
    archive.write_bytes(ok)
    refused("install","twice==2.0.0",reason="конфликт версий")
    entries = json.loads((index/"index.json").read_bytes())
    for name,filename,reason in [("escape","../escaped.rat","недопустимый путь"),
                                 ("broken",None,"повреждённый архив")]:
        package=index/f"{name}-1.0.0.zip"
        if filename:
            with zipfile.ZipFile(package,"w") as z:
                z.writestr(filename,"println 0")
        else:
            package.write_bytes(b"bad")
        entries.append(dict(name=name,version="1.0.0",sha256=hashlib.sha256(package.read_bytes()).hexdigest()))
        (index/"index.json").write_text(json.dumps(entries))
        refused("install",name,reason=reason)
        assert not list(folder.rglob("escaped.rat"))
    hidden=index.rename(folder/"hidden")
    run(app,"install","-r","requirements.txt","--offline")
    assert lock.read_bytes()==initial
    run(app,"run",output="9\n")
    cached=app/".ratato/packages"/graph["packages"][0]["sha256"]
    saved=cached.read_bytes()
    cached.write_bytes(b"broken")
    refused("install","scores","--offline",reason="SHA-256")
    run(app,"run",error="SHA-256")
    cached.write_bytes(saved)
    missing=cached.rename(folder/"missing")
    refused("install","scores","--offline",reason="scores 1.0.0")
    missing.rename(cached)
    run(app,"uninstall","scores",output="Пакетов в проекте: 0\n")
    assert req.read_text()=="" and json.loads(lock.read_bytes())["packages"]==[]
    run(app,"run",error="E108")
    run(app,"install","scores","--offline")
    run(app,"run",output="9\n")
    hidden.rename(index)
    another=folder/"other"
    run(folder,"new",another)
    (another/"requirements.txt").write_text("# game\nscores==1.0.0\n")
    run(another,"install","-r","requirements.txt","--index",index)
    assert (another/"ratato.lock").read_bytes()==initial
    print("packages OK")


def installer(folder):
    """Установщик проверяется на локальном «релизе»: те же файлы, адреса file://."""
    folder = folder / "Дом с пробелом"
    folder.mkdir()
    home, dist = folder / "home", folder / "релиз"
    prefix = home / "программы"
    system = "macos" if platform.system() == "Darwin" else "linux"
    machine = {"arm64": "arm64", "aarch64": "arm64", "x86_64": "x86_64"}.get(platform.machine())
    assert machine, platform.machine()
    asset = f"rat-{system}-{machine}.tar.gz"
    version = subprocess.run([str(BIN), "--version"], capture_output=True, text=True, check=True).stdout.split()[1]
    stage = folder / "stage"
    stage.mkdir()
    shutil.copy2(BIN, stage / "rat")
    if BIN.with_name("librat.a").exists():
        shutil.copy2(BIN.with_name("librat.a"), stage / "librat.a")
    release = dist / "download" / f"v{version}"
    release.mkdir(parents=True)
    archive = release / asset
    with tarfile.open(archive, "w:gz") as tar:
        for item in sorted(stage.iterdir()):
            tar.add(item, arcname=item.name)
    sums = release / "SHA256SUMS"
    sums.write_text(f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {asset}\n")
    (dist / "latest").mkdir()
    (dist / "latest" / "download").symlink_to(Path("..") / "download" / f"v{version}")
    pages = folder / "pages"
    subprocess.run([str(BIN), "docs", "--site", "-o", str(pages)], check=True, capture_output=True, timeout=30)
    # Метка отличает сайт «из GitHub Pages» от собранного установщиком.
    page = pages / "index.html"
    page.write_text("<!-- скачан со страниц GitHub -->\n" + page.read_text(encoding="utf-8"), encoding="utf-8")

    def run(version="latest", docs=True, env=None):
        environment = dict(CLEAN, HOME=str(home), XDG_DATA_HOME="", RATATO_PREFIX=str(prefix),
                           RATATO_VERSION=version, RATATO_RELEASES_URL=dist.as_uri(),
                           RATATO_DOCS_URL=(pages / "index.html").as_uri() if docs else (folder / "нет").as_uri())
        environment.update(env or {})
        return subprocess.run(["sh", str(ROOT / "install.sh")], cwd=folder, env=environment, capture_output=True, text=True, timeout=120)

    # Установка без PATH, с обновлением до 'latest' и сайтом из Pages.
    installed = prefix / "rat"
    first = run("v" + version)
    assert first.returncode == 0, (first.stdout, first.stderr)
    assert installed.read_bytes() == BIN.read_bytes() and f"Установлено: rat {version}" in first.stdout
    assert "нет в PATH" in first.stdout and "rat docs" in first.stdout
    site = next(home.rglob("site/index.html"))
    assert site.read_text(encoding="utf-8").startswith("<!-- скачан со страниц GitHub -->"), site
    again = run()
    assert again.returncode == 0 and "Прежняя версия сохранена" in again.stdout, (again.stdout, again.stderr)
    assert sorted(p.name for p in prefix.glob("rat-backup-*/rat")) and installed.read_bytes() == BIN.read_bytes()
    # Повреждённый архив не устанавливается и не трогает программу.
    good = archive.read_bytes()
    before = installed.read_bytes()
    archive.write_bytes(good[:-64])
    broken = run(version)
    assert broken.returncode == 3 and "Контрольная сумма" in broken.stderr, (broken.returncode, broken.stderr)
    assert installed.read_bytes() == before
    archive.write_bytes(good)
    # Нет сборки, нет системы, нет сайта.
    missing = run("9.9.9")
    assert missing.returncode == 1 and "Проверьте тег" in missing.stderr, (missing.returncode, missing.stderr)
    # Тег может быть без v в начале, как у альфы 0.4.
    (dist / "download" / "0.4").symlink_to(f"v{version}")
    plain = run("0.4")
    assert plain.returncode == 0 and "Скачиваю Ratato 0.4 " in plain.stdout, (plain.returncode, plain.stdout, plain.stderr)
    # Стабильного релиза ещё нет: берётся последний из списка, включая альфы.
    alpha = folder / "альфа"
    (alpha / "download").mkdir(parents=True)
    (alpha / "download" / "0.4").symlink_to(dist / "download" / f"v{version}")
    listing, empty = alpha / "releases.json", alpha / "empty.json"
    listing.write_text(json.dumps([{"tag_name": "0.4", "prerelease": True}]), encoding="utf-8")
    empty.write_text("[]", encoding="utf-8")
    listed = run(env=dict(RATATO_RELEASES_URL=alpha.as_uri(), RATATO_LIST_URL=listing.as_uri()))
    assert listed.returncode == 0 and "Скачиваю Ratato 0.4 " in listed.stdout, (listed.stdout, listed.stderr)
    unlisted = run(env=dict(RATATO_RELEASES_URL=alpha.as_uri(), RATATO_LIST_URL=empty.as_uri()))
    assert unlisted.returncode == 1 and "Не удалось найти релиз" in unlisted.stderr, (unlisted.returncode, unlisted.stderr)
    partial = dist / "download" / "v0.0.1"
    partial.mkdir()
    (partial / "SHA256SUMS").write_text("")
    no_asset = run("0.0.1")
    assert no_asset.returncode == 1 and f"Готовой сборки {asset}" in no_asset.stderr, (no_asset.returncode, no_asset.stderr)
    fake = folder / "bin"
    fake.mkdir()
    uname = fake / "uname"
    uname.write_text('#!/bin/sh\ncase "$1" in -s) echo Plan9 ;; -m) echo mips ;; esac\n')
    uname.chmod(0o755)
    other = run(env=dict(PATH=f"{fake}{os.pathsep}{os.environ['PATH']}"))
    assert other.returncode == 2 and "Plan9" in other.stderr, (other.returncode, other.stderr)
    offline = run(version, docs=False)
    assert offline.returncode == 0 and "недоступен" in offline.stdout, (offline.stdout, offline.stderr)
    assert not site.read_text(encoding="utf-8").startswith("<!-- скачан")
    print("installer OK")


def without_python(folder):
    run(folder,"run",ROOT/"tests/hello.rat",env=dict(CLEAN,PATH=""),output="Hello, Ratato!\n")
    run(folder,"run",ROOT/"examples/python_math.rat",error="E311")
    print("without Python OK")


def bridge(folder):
    env=dict(os.environ)
    assert env.get("RAT_PYTHON") and env.get("RAT_PYTHON_BRIDGE")
    sample=ROOT/"examples/python_math.rat"
    assert sample.read_text(encoding="utf-8")==guide("Математика из Python")
    run(folder,"run",sample,env=env,output="10.0\n")
    run(folder,"run",sample,env=dict(env,RAT_PYTHON=str(folder/"missing")),error="E311")
    program=folder/"domain.rat"
    program.write_text("import python.math\nprintln python.math.sin(0) + python.math.cos(0)")
    run(folder,"run",program,env=env,output="1.0\n")
    program.write_text("from python.math import sqrt\nprintln sqrt(-1)")
    run(folder,"run",program,env=env,error="E304")
    program.write_text('from python.math import sqrt\nprintln sqrt("9")')
    run(folder,"check",program,env=env,error="E201")
    if AOT:
        run(folder,"build",sample,"-o",folder/"math",env=env)
        run(folder,binary=folder/"math",env=env,output="10.0\n")
        run(folder,binary=folder/"math",error="E311")
    print("PyO3 OK")


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as work:
        path=Path(work)
        without_python(path)
        if os.name != "nt":
            installer(path)
        if "--python" in sys.argv:
            bridge(path)
        else:
            packages(path)
