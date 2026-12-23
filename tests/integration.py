"""Локальные пакеты и изолированный мост CPython. Запускаем только собственные примеры."""
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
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
        if "--python" in sys.argv:
            bridge(path)
        else:
            packages(path)
