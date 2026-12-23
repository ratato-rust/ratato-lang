"""Small, dependency-free Ratato project runner. Python >= 3.9."""
from pathlib import Path
import os
import re
import shutil
import tempfile
import subprocess
import sys
import time
from collections import deque

ROOT = Path(__file__).resolve().parents[1]
LOG = ROOT / ".ratato" / "logs"
PY = sys.executable
os.chdir(ROOT)


def stages():
    result = []
    for line in Path("PROGRESS.md").read_text(encoding="utf-8").splitlines():
        if re.match(r"^\|\s*\d", line):
            fields = [x.strip() for x in line.strip("|").split("|")]
            if len(fields) != 5 or fields[3] not in {"TODO", "ACTIVE", "BLOCKED", "DONE"}:
                raise ValueError(f"Bad stage: {line}")
            result.append(fields)
    if [r[0] for r in result] != [p.stem for p in sorted(Path("prompts").glob("[0-9][0-9].md"))] or not result:
        raise ValueError("Check PROGRESS.md and prompts")
    return result


def pack():
    for row in stages():
        path = Path("prompts") / (row[0] + ".md")
        data = path.read_text(encoding="utf-8")
        links = re.findall(r"skills/[a-z]+/SKILL.md", data)
        if row[2] not in data or not links or not all(Path(x).is_file() for x in links):
            raise ValueError(str(path))
    ids = re.findall(r"^- (\d\d) ", Path("docs/DECISIONS.md").read_text(encoding="utf-8"), re.M)
    if ids != [f"{i:02}" for i in range(1, 61)]:
        raise ValueError("Decision register")
    for path in ["README.md", "AGENTS.md", "MASTER_PROMPT.md", "HANDOFF.md", "docs/core.ebnf",
                 "docs/LANGUAGE.md", "Cargo.toml", "crates/rat/src/main.rs", "examples/hello.rat"]:
        if not Path(path).read_text(encoding="utf-8").strip():
            raise ValueError(path)
    print("OK: stages, skills, decisions, entry files")


def run(name, commands):
    LOG.mkdir(parents=True, exist_ok=True)
    file = LOG / (name + ".log")
    start = time.monotonic()
    env = os.environ.copy()
    env.setdefault("CARGO_BUILD_JOBS", "2")
    env["CARGO_TERM_COLOR"] = "never"
    code = 0
    with file.open("w", encoding="utf-8") as log:
        for i, cmd in enumerate(commands, 1):
            print(">", *cmd, file=log, flush=True)
            try:
                code = subprocess.run(cmd, stdout=log, stderr=subprocess.STDOUT, env=env).returncode
            except OSError as err:
                print(err, file=log)
                code = 127
            if code:
                break
    print(f"{name} {'FAIL' if code else 'PASS'} | exit={code} | {time.monotonic()-start:.2f}s")
    print(f"step {i}/{len(commands)} | {' '.join(cmd)[:160]}")
    print("log", file.relative_to(ROOT))
    return code if code >= 0 else 128 - code


def install_mac(out):
    dest = Path.home() / ".local/bin"
    dest.mkdir(parents=True, exist_ok=True)
    names = ("librat.a", "rat")
    with tempfile.TemporaryDirectory(dir=dest) as tmp:
        for name in names:
            shutil.copy2(out / name, Path(tmp) / name)
        backup = Path(tempfile.mkdtemp(prefix="rat-backup-", dir=dest))
        print("Резервная копия", backup)
        for name in names:
            if (dest / name).exists():
                shutil.copy2(dest / name, backup / name)
        for name in names:
            os.replace(Path(tmp) / name, dest / name)
    print("Установлено", dest / "rat")


def quick_build(args):
    if args not in (["ratato", "mac"], ["ratato", "win"]):
        print("build ratato mac | build ratato win", file=sys.stderr)
        return 2
    platform = args[1]
    cmd = ["cargo", "build", "--locked", "--release", "-p", "rat",
           "--target-dir", "target", "--bin", "rat"]
    out = ROOT / "target"
    if platform == "mac":
        if sys.platform != "darwin":
            print("Для установки нужна macOS", file=sys.stderr)
            return 2
        cmd.append("--lib")
        os.environ.pop("CARGO_BUILD_TARGET", None)
        commands = [cmd, [str(out / "release/rat"), "run", "tests/hello.rat"]]
    else:
        target = "x86_64-pc-windows-msvc" if os.name == "nt" else "x86_64-pc-windows-gnullvm"
        if os.name != "nt":
            os.environ.setdefault("CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER",
                                  "x86_64-w64-mingw32-clang")
        commands = [cmd + ["--target", target]]
        out /= target
    code = run("build" + platform, commands)
    if not code:
        if platform == "mac":
            install_mac(out / "release")
        else:
            print(out / "release/rat.exe")
    return code


def main(args):
    action = args[0] if args else "next"
    if action == "build":
        return quick_build(args[1:])
    if action == "next":
        for key, version, title, status, _ in stages():
            if status != "DONE":
                print(f"{key} {version} {status} — {title}\nprompts/{key}.md\npython3 tools/rat.py show {key}")
                return 0
        print("All stages marked DONE. Review docs/ECOSYSTEM.md.")
        return 0
    if action == "show" and len(args) == 2 and args[1] in {r[0] for r in stages()}:
        print(Path(f"prompts/{args[1]}.md").read_text(encoding="utf-8"))
        return 0
    if action == "pack":
        pack()
        return 0
    if action == "tail" and len(args) in (2, 3) and re.fullmatch("[a-z]+", args[1]):
        count = int(args[2]) if len(args) == 3 else 3
        with (LOG / (args[1] + ".log")).open(encoding="utf-8", errors="replace") as log:
            for line in deque(log, maxlen=max(1, min(200, count))):
                print(line.rstrip()[:500])
        return 0
    test = ["cargo", "test", "--workspace"]
    smoke = [PY, "tests/smoke.py"]
    integration = [PY, "tests/integration.py"]
    build = ["cargo", "build", "-p", "rat"]
    commands = {
        "test": [test + args[1:]],
        "smoke": [build, smoke, integration],
        "verify": [[PY, "tools/rat.py", "pack"], [PY, "tests/test_tools.py"],
                   ["cargo", "fmt", "--all", "--", "--check"], test,
                   ["cargo", "run", "--no-default-features", "-p", "rat", "--", "run", "tests/hello.rat"],
                   build, smoke, integration,
                   ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]],
        "bench": [["cargo", "build", "--release", "-p", "rat"], [PY, "benchmarks/startup.py"]],
        "selftest": [[PY, "tools/rat.py", "pack"], [PY, "tests/test_tools.py"]],
    }
    if action in commands:
        return run(action, commands[action])
    if action == "exec" and len(args) > 1:
        return run("exec", [args[1:]])
    print("build ratato mac|win | next | show NN | pack | test [filter] | smoke | verify | selftest | bench | tail NAME [N] | exec COMMAND...", file=sys.stderr)
    return 2


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (ValueError, OSError) as exc:
        print(exc, file=sys.stderr)
        sys.exit(2)
