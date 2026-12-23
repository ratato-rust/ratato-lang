from pathlib import Path
import json
import os
import platform
import re
import shutil
import subprocess
import tempfile
import time
import urllib.parse

root = Path(__file__).resolve().parents[1]
binary = Path(os.environ.get("CARGO_TARGET_DIR","target")).resolve() / "debug" / ("rat.exe" if os.name=="nt" else "rat")

aot = platform.system() == "Darwin" and platform.machine() == "arm64"
aot_profile = os.environ.get("RAT_AOT_PROFILE", "debug")
compared = 0

def compare_native(source, vm, stdin=""):
    global compared
    with tempfile.TemporaryDirectory() as work:
        app = Path(work) / "native"
        result = subprocess.run([binary, "build", source, "--profile", aot_profile, "-o", app], capture_output=True, timeout=30)
        if result.returncode == 0:
            # Изолируем успешную запись от файла, созданного запуском VM.
            cwd = work if vm.returncode == 0 else Path(source).parent
            result = subprocess.run([app], cwd=cwd, input=stdin.encode(), capture_output=True, timeout=15)
        elif app.exists() or b"E50" in result.stderr:
            raise AssertionError((source,result.stderr))
        def signature(proc):
            code = re.search(rb"\bE[0-9]{3}\b", proc.stderr)
            return proc.returncode, proc.stdout, code[0] if code else None
        if signature(result) != signature(vm):
            raise AssertionError((source,signature(vm),signature(result),result.stderr[:500]))
        compared += 1

def check(args, expected="", error=None, fragment=None, stdin="", timeout=10):
    r = subprocess.run([binary, *args], input=stdin.encode(), capture_output=True, timeout=timeout)
    if r.returncode != int(error is not None):
        raise AssertionError((args, r.returncode, r.stderr))
    if fragment is not None:
        if fragment not in r.stdout.decode():
            raise AssertionError((args, r.stdout))
    elif r.stdout != expected.encode():
        raise AssertionError((args, r.stdout, expected))
    if (error is None and r.stderr) or (error is not None and error.encode() not in r.stderr):
        raise AssertionError((args, r.stderr))
    if aot and args[0] == "run":
        compare_native(args[1], r, stdin)
    print("OK", *args)

if aot:
    with tempfile.TemporaryDirectory() as work:
        folder = Path(work)
        (folder/"librat.a").symlink_to(binary.with_name("librat.a"))
        stage1, stage2 = folder/"ratc1", folder/"ratc2"
        check(["build","--compiler",root/"compiler","-o",stage1], timeout=30)
        subprocess.run([stage1,"--compiler",root/"compiler","-o",stage2],check=True,timeout=30)
        src = root/"examples/ask.rat"
        data = "Анна 🐀\r\n".encode()
        vm = subprocess.run([binary,"run",src],input=data,capture_output=True,check=True,timeout=10)
        for compiler in [stage1,stage2]:
            app = compiler.with_name(compiler.name + "-program")
            command = [compiler,src,"--profile","fast","-o",app]
            subprocess.run(command,check=True,timeout=30)
            failed = subprocess.run(command,capture_output=True,timeout=10)
            assert failed.returncode == 1 and "уже существует" in failed.stderr.decode()
            actual = subprocess.run([app],input=data,capture_output=True,check=True,timeout=10)
            assert (actual.stdout,actual.stderr)==(vm.stdout,vm.stderr)
        print("OK stage1 stage2")

with tempfile.TemporaryDirectory() as work:
    src = Path(work) / "native.rat"
    src.write_text("""fn choose(){
        try {try {return 7} finally {println(1)}} finally {println(2)}
    }
    fn main(){
        println(choose())
        for i in range(3){
            try {if i==0 {continue}
                 if i==1 {break}} finally {println(i)}
        }
    }""",encoding="utf-8")
    check(["run",src],"1\n2\n7\n0\n1\n")
    src.write_text("""fn make(){
        a=[42]
        return ()=>a[0]
    }
    fn main(){
        read=make()
        for i in range(1200){tmp=[i]}
        println(read())
    }""",encoding="utf-8")
    check(["run",src],"42\n")
    src.write_text("""fn main(){
        println(-2147483648 * -2147483648)
        println(2147483647 + 2147483647)
        println(-2147483648 - 1)
        println(2**100 + 7)
    }""",encoding="utf-8")
    check(["run",src],"4611686018427387904\n4294967294\n-2147483649\n1267650600228229401496703205383\n")

hello = root/"tests/hello.rat"
check(["check", root/"examples/dialog.rat"])
check(["run", root/"compiler/selftest.rat"],"OK\n")
# В этот пример входят три модуля компилятора, в том числе весь вывод типов.
check(["run", root/"compiler/semantic_test.rat"],"OK\n", timeout=30)
check(["run", root/"examples/start.rat"],"Как тебя зовут? Привет, Маша!\nСколько будет 2 + 3? Верно!\n",stdin="Маша\n5\n")
check(["run", root/"examples/squares.rat"],"1\n4\n9\n")
check(["run",hello], "Hello, Ratato!\n")
check(["run",root/"examples/welcome.rat"], "Привет, Ratato!\n🐀\n")
check(["ast",hello], fragment="Print")
check(["check",hello])
check(["unknown", hello], error="Usage: rat")
with tempfile.TemporaryDirectory() as work:
    src = Path(work)/"bad file.rat"
    check(["run", src], error=str(src))
    src.write_bytes(hello.read_bytes())
    check(["run", src], "Hello, Ratato!\n")
    for code, diagnostic in [
        ("", "E011"),
        ("fn person(a,b){return a,b}", "E011"),
        ('fn main(){ println("bad) }', "E003"),
        ('fn main(){println("NO")} @', "E001"),
        ('fn main(){println("NO") print()}', "E011"),
        ('fn main(){println("NO")\nprint()}', "E012"),
        ("/* missing", "E002"),
        ("fn main() {} extra", "E027"),
        ("if true\n    println 1", "E025"),
        ("println 1\nfn f(x) = x", "E026"),
        ('println "ошибка"\nprintln 2+"3"', "E201"),
    ]:
        src.write_text(code, encoding="utf-8")
        check(["run", src], error=diagnostic)
    src.write_text('fn main(){println("NO")\na=1}', encoding="utf-8")
    check(["check", src])
    check(["run", src], "NO\n")
    src.write_text('fn main(){println("NO")\na=1+"x"}', encoding="utf-8")
    check(["run", src], error="E201")

frontend = root / "examples/frontend.rat"
check(["ast", frontend], fragment="Field")
check(["check", frontend], error="E100")
check(["run", frontend], error="E100")
check(["check", root / "examples/numbers.rat"])
with tempfile.TemporaryDirectory() as work:
    src = Path(work) / "types.rat"
    for body, error in [
        ("a=4+5\nprintln(a)", None),
        ("a=1/0", None),
        ("a=1\na=\"x\"", "E201"),
        ("println(abc)", "E100"),
        ("println(a)\na=1", "E101"),
        ("a=None\nprintln(a+1)", "E202"),
    ]:
        src.write_text("fn main(){\n" + body + "\n}", encoding="utf-8")
        check(["check", src], error=error)

check(["run", root / "examples/numbers.rat"], "10\n")
with tempfile.TemporaryDirectory() as work:
    src = Path(work) / "vm.rat"
    src.write_text('fn main(){println(2+3*4)}', encoding="utf-8")
    check(["check", src])
    check(["mir", src], fragment="Binary")
    check(["run", src], "14\n")
    src.write_text('fn main(){println(1/0)}', encoding="utf-8")
    check(["check", src])
    check(["run", src], error="E300")
    src.write_text('fn main(){println(-7//3)\nprintln(-7%3)\nprintln(2**100)\nprintln(9223372036854775807+1)}', encoding="utf-8")
    check(["run", src], "-3\n2\n1267650600228229401496703205376\n9223372036854775808\n")
    src.write_text('fn f(x){println(x)\nreturn x}\nfn main(){println(f(2)-f(1))\nprintln(false and f(1/0)==0)}', encoding="utf-8")
    check(["run", src], "2\n1\n1\nfalse\n")
    src.write_text('fn fact(n){if n==0{return 1}\nreturn n*fact(n-1)} fn main(){println(fact(6))}', encoding="utf-8")
    check(["run", src], "720\n")
    src.write_text('fn main(){println("a"+"b")\nprintln(3/2)\nprintln(true or 1/0==0)}', encoding="utf-8")
    check(["run", src], "ab\n1.5\ntrue\n")
    src.write_text('fn main(){println("ok")\nprintln(1//0)}', encoding="utf-8")
    check(["run", src], "ok\n", error="E300")
    src.write_text('fn f(){return f()+1} fn main(){f()}', encoding="utf-8")
    check(["run", src], error="E302")

with tempfile.TemporaryDirectory() as work:
    src = Path(work) / "flow.rat"
    for body, output in [
        (Path("tests/output.rat").read_text(), "a1b\n\nc"),
        ("s=0\nfor i in range(5){s+=i}\nprintln(s)", "10\n"),
        ("n=[4,5,6]\nfor i = 0, i < n.Lentgh, i++ {println n[i]}", "4\n5\n6\n"),
        ("i=8\nm=6\nfor i=0,i<m,i++{if i==0{continue}\nm=3\nprintln i}\nprintln i", "1\n2\n8\n"),
        ("for i=2,i<2,i++{println i}\nfor j=0,j<5,j++{println j\nbreak}", "0\n"),
        ("for i in range(3,0,-1){println(i)}", "3\n2\n1\n"),
        ("x=0\nwhile x<5{x+=1\nif x==2{continue}\nif x==4{break}\nprintln(x)}", "1\n3\n"),
        ("switch 2 {case 1: println(1)\ncase 2: println(2)\ncase 3: println(3)\nbreak\ndefault: println(4)}", "2\n3\n"),
        ("for i in range(3){switch i{case 0: continue\ncase 1: break\ndefault: println(7)}println(i)}", "1\n7\n2\n"),
        ("i=8\nn=3\nfor i in range(n){n=0\nprintln(i)}println(i)", "0\n1\n2\n8\n"),
    ]:
        src.write_text("fn main(){\n" + body + "\n}", encoding="utf-8")
        check(["check", src])
        check(["run", src], output)
    for body, code in [
        ("for i in range(1,2,0){}", "E304"),
        ("break", "E104"), ("continue", "E104"),
        ("for i in range(){}", "E204"), ("f(1,2)", "E204"),
        ("for i=0,i<3,i+{}", "E011"), ("for i=0,1,i++{}", "E201"),
        ("while 1{}", "E201"), ("for i in range(true){}", "E201"),
        ("switch 1{default: break\ncase 1: break}", "E019"),
    ]:
        src.write_text("fn f(x){return x} fn main(){" + body + "}", encoding="utf-8")
        check(["run", src], error=code)
    src.write_text('fn fail(){return 1/0==0} fn sum(x,y){return x+y} fn main(){println(false and fail())\nprintln(sum(2,3))\nprintln(sum("a","b"))}', encoding="utf-8")
    check(["run", src], "false\n5\nab\n")

check(["run", root / "examples/control.rat"], "10\n3\n2\n1\nСтарт!\n")

# Полные программы в руководстве должны давать обещанный вывод.
guide = (root / "docs/GUIDE.md").read_text(encoding="utf-8")
check(["docs","--text"],guide)
check(["docs","--text","sort"],fragment='numbers.sort("Расчёской")')
check(["docs","--text","read"],fragment="Ввод с клавиатуры")
check(["docs","--text","неттакойтемы"],error="не найдена")
check(["docs","неттакойтемы"],error="не найдена")
check(["docs","--bad"],error="Usage")
check(["docs","--site","--text"],error="Usage")
check(["docs","--site","sort"],error="Usage")
# Сайт собирается из того же руководства и лежит в одном файле без сети.
with tempfile.TemporaryDirectory() as work:
    site = Path(work) / "Мой сайт"
    check(["docs","--site","-o",site], str(site / "index.html") + "\n")
    html = (site / "index.html").read_text(encoding="utf-8")
    # Внешних ресурсов нет: ссылки на GitHub допустимы, загрузок из сети сайт не делает.
    assert '<meta name="generator" content="rat ' in html and 'src="http' not in html and "<link " not in html
    assert html.count('<figure class="example">') > 40 and html.count("<table>") >= 10
    # Ссылки на файлы репозитория ведут на GitHub, а не в пустоту рядом со страницей.
    assert 'href="../' not in html and 'href="https://github.com/ratato-rust/ratato-lang/blob/main/examples/' in html
    # rat docs открывает сайт в браузере из BROWSER, домашний каталог изолирован.
    if os.name != "nt":
        home = Path(work) / "home"
        home.mkdir()
        capture, browser = home / "browser.txt", home / "browser.sh"
        browser.write_text('#!/bin/sh\nprintf "%s\\n" "$1" > "$CAPTURE"\n')
        browser.chmod(0o755)
        env = dict(os.environ, HOME=str(home), XDG_DATA_HOME="", BROWSER=str(browser), CAPTURE=str(capture))
        for topic, anchor in [("sort", "сортировка"), ("Циклы", "циклы"), (None, "")]:
            capture.unlink(missing_ok=True)
            r = subprocess.run([binary, "docs", *([topic] if topic else [])], env=env, capture_output=True, timeout=10)
            assert r.returncode == 0 and not r.stderr, (r.returncode, r.stderr, r.stdout)
            for _ in range(50):
                if capture.exists():
                    break
                time.sleep(0.1)
            # Кириллица якоря кодируется в адресе percent-записью.
            url = capture.read_text().strip()
            assert url.startswith("file://") and urllib.parse.unquote(url).endswith("index.html" + ("#" + anchor if anchor else "")), url
            assert r.stdout.decode().strip() == urllib.parse.unquote(url).split("#")[0][7:], r.stdout
        # Сайт той же версии, например скачанный установщиком, не перезаписывается.
        page = next(home.rglob("index.html"))
        page.write_text("<!-- скачан установщиком -->\n" + page.read_text(encoding="utf-8"), encoding="utf-8")
        subprocess.run([binary, "docs"], env=env, capture_output=True, check=True, timeout=10)
        assert page.read_text(encoding="utf-8").startswith("<!-- скачан установщиком -->")
        r = subprocess.run([binary, "docs"], env=dict(env, BROWSER="/нет-такой-программы"), capture_output=True, timeout=10)
        assert r.returncode == 1 and "Не удалось открыть браузер" in r.stderr.decode() and "rat docs --text" in r.stderr.decode(), r.stderr
        # --site без -o записывает сайт в то же место и печатает путь.
        r = subprocess.run([binary, "docs", "--site"], env=env, capture_output=True, timeout=10)
        text = page.read_text(encoding="utf-8")
        assert r.returncode == 0 and r.stdout.decode().strip() == str(page), (r.returncode, r.stderr, r.stdout, page)
        assert text.startswith("<!doctype html>") and 'content="rat ' in text, text[:120]
with tempfile.TemporaryDirectory() as work:
    src = Path(work)/"sort.rat"
    lines=["println [].sort()"]
    expected=["[]"]
    for method in ["Пузырьком","Вставками","Выбором","Быстрая","Расчёской"]:
        for values in [[5,-3,5,0,9],[1],[2,2,2],[9,8,7,6,5],[1,2,3]]:
            lines.append(f'println {values}.sort("{method}")')
            expected.append(str(sorted(values)))
    lines.extend(["numbers=[3,1,2]", "alias=numbers", "result=numbers.sort()", "result.push(4)", "println alias"])
    expected.append("[1, 2, 3, 4]")
    lines.extend(['a=[1]','a.pop()','println a.sort()', 'println [3.5,1.5].sort()'])
    expected.extend(["[]","[1.5, 3.5]"])
    src.write_text("\n".join(lines),encoding="utf-8")
    check(["run",src],"\n".join(expected)+"\n")
    dest = Path(work) / "sort-app"
    check(["compile", "dotnet", src, "-o", dest])
    check(["compile", "csharp", src, "-o", dest / "Program.cs"])
    code = (dest / "Program.cs").read_text()
    for name in ("BubbleSort", "InsertionSort", "SelectionSort", "QuickSort", "CombSort"):
        assert code.count(f"static List<BigInteger> {name}(") == 1
    if os.environ.get("RAT_TEST_DOTNET") == "1":
        net = subprocess.run(["dotnet", "run", "--project", dest], capture_output=True, timeout=60, check=True)
        assert net.stdout.decode().splitlines() == expected, net.stdout
    # Примеры с пятью алгоритмами: в C# остаются имена функций, а не F1, F2.
    for name in ["sort_all", "sort"]:
        example = root / "examples" / f"{name}.rat"
        dest = Path(work) / f"example-{name}-app"
        check(["compile", "dotnet", example, "-o", dest])
        code = (dest / "Program.cs").read_text()
        assert "static BigInteger Key(" in code and "static void Swap(" in code, code
        assert not re.search(r"\bF[1-9]\d*\(", code), code
        if os.environ.get("RAT_TEST_DOTNET") == "1":
            vm = subprocess.run([binary, "run", example], capture_output=True, check=True, timeout=10)
            net = subprocess.run(["dotnet", "run", "--project", dest], capture_output=True, check=True, timeout=60)
            assert net.stdout == vm.stdout, (name, net.stdout, vm.stdout)
    src.write_text('[2,1].sort("неизвестная")',encoding="utf-8")
    check(["check",src],error="E204")
    check(["docs","--text","array"],fragment="[$size:30]")
    lines = [
        "n=2", "a=[$size:n+1]", "alias=a.random(7,7)", "alias[1]=0",
        "println a.sort()", "println [$size:0].random(1,2).sort()",
        "b[,]=[$size:3]", "b[0,0]=1", "assert b[1,0]==0",
        "b.random(-3,-3)", "assert b[2,1]==-3",
        "b.random(2,2).(-7,-7).sort()", "println b", "assert b[1][1]==-7",
    ]
    expected = ["[0, 7, 7]", "[]", "[[2, -7], [2, -7], [2, -7]]"]
    for method in ["Пузырьком","Вставками","Выбором","Быстрая","Расчёской"]:
        lines.append(f'println [[9,1],[-1,5],[2,4]].sort("{method}")')
        expected.append("[[-1, 5], [2, 4], [9, 1]]")
    src.write_text("\n".join(lines),encoding="utf-8")
    check(["run",src],"\n".join(expected)+"\n")
    # Таблица экспортируется как список списков, вывод .NET совпадает с Ratato.
    dest = Path(work) / "array-app"
    check(["compile", "dotnet", src, "-o", dest])
    code = (dest / "Program.cs").read_text()
    assert "static List<List<BigInteger>> CombSort(" in code and "static BigInteger KeyMatrix(" in code, code
    if os.environ.get("RAT_TEST_DOTNET") == "1":
        net = subprocess.run(["dotnet", "run", "--project", dest], capture_output=True, check=True, timeout=60)
        assert net.stdout.decode().splitlines() == expected, net.stdout
    # Случайные числа в .NET другие, поэтому проверяем длину, границы и порядок.
    arrays = root / "examples/arrays.rat"
    dest = Path(work) / "arrays-app"
    check(["compile", "dotnet", arrays, "-o", dest])
    assert "static List<List<BigInteger>> FillPairs(" in (dest / "Program.cs").read_text()
    if os.environ.get("RAT_TEST_DOTNET") == "1":
        net = subprocess.run(["dotnet", "run", "--project", dest], capture_output=True, check=True, timeout=60)
        numbers, *pairs = [json.loads(line) for line in net.stdout.decode().splitlines()]
        assert len(numbers) == 30 and numbers == sorted(numbers) and all(1 <= x <= 500 for x in numbers), numbers
        assert len(pairs) == 20 and all(len(p) == 2 and 1 <= p[0] <= 500 and -100 <= p[1] <= 100 for p in pairs), pairs
        assert [p[0] for p in pairs] == sorted(p[0] for p in pairs), pairs
    for body, error in [
        ("x=[$size:-1]", "E307"), ("x=[$size:2]\nx.random(5,1)", "E307"),
        ("x[,]=[$size:1]\nprintln x[0,2]", "E305"),
        ("x[,]=[$size:1]\nx.random(1,2).(5,1)", "E307"),
        ("x=[$size:1]\nx.(2,3)", "E204"),
    ]:
        src.write_text(body,encoding="utf-8")
        check(["run",src],error=error)
programs = re.findall(r"(?:^```stdin\n([^`]*?)^```\n\n)?^```ratato\n(.*?)^```\n\n```text\n(.*?)^```$", guide, re.M | re.S)
if not programs or len(programs) != guide.count("```ratato\n"):
    raise AssertionError("Проверьте пары программа/вывод в docs/GUIDE.md")
with tempfile.TemporaryDirectory() as work:
    for index, (stdin, source, output) in enumerate(programs, 1):
        src = Path(work) / f"guide-{index}.rat"
        src.write_text(source, encoding="utf-8")
        check(["check", src])
        check(["run", src], output, stdin=stdin)
        if 'test "граница скидки"' in source:
            check(["test",src],"PASS граница скидки\nPASS деление на ноль\nПройдено: 2\n")

with tempfile.TemporaryDirectory() as work:
    src = Path(work) / "collections.rat"
    for body, output in [
        ('a=[]\na.push(7)\na[0]+=2\nx=a.pop()\nif x!=None{println(x)}\nprintln(a.pop()==None)', "9\ntrue\n"),
        ('s="я🐀"\nprintln("$s: ${s.length} ${s[1]} ${2+3*4}")', "я🐀: 2 🐀 14\n"),
        ('d={}\nd["я"]=2\nd["а"]=3\nd["я"]=4\nfor k in d{println("$k=${d[k]}")}', "я=4\nа=3\n"),
        ('a=[1,2]\nb=a\nfor x in a{b.push(x)}println(a.length)',"4\n"),
        ('d={"x":[1,2]}\nprintln("${d["x"][1]}")',"2\n"),
    ]:
        src.write_text("fn main(){\n"+body+"\n}", encoding="utf-8")
        check(["check",src])
        check(["run",src],output)
    for body, code in [
        ('println([1][-1])',"E305"), ('println("я"[1])',"E305"),
        ('println({"x":1}["z"])',"E306"), ('a=[1,"x"]',"E201"),
        ('a=[]\na.push(a)',"E203"), ('println("${1+2")',"E005"),
        ('a=[1]\na[0]="x"',"E201"), ('a={1:true}',"E201"),
    ]:
        src.write_text("fn main(){"+body+"}", encoding="utf-8")
        check(["run",src],error=code)

check(["run", root / "examples/collections.rat"],
      "чай — 100 руб.\nкофе — 140 руб.\nчай — 100 руб.\nПозиций: 3. Итого: 340 руб.\n")

with tempfile.TemporaryDirectory() as work:
    src = Path(work) / "classes.rat"
    for program, output in [
        ('''class Animal(name) {
    fn voice(){return "?"}
    fn say(){return name + voice()}
}
class Dog(name) : Animal(name) {
    fn voice(){return "!"}
    fn greet(who){return who + name}
}
fn main(){
    d=Dog("Рекс")
    println(d.name)
    println(d.say())
    println(d.greet("Привет, "))
}''', "Рекс\nРекс!\nПривет, Рекс\n"),
        ('''fn counter(n){return () => {n+=1
return n}}
fn main(){c=counter(2)
println(c())
println(c())}''', "3\n4\n"),
        ('''fn main(){fs=[]
for i in range(3){fs.push(() => i)}
for f in fs{println(f())}}''', "0\n1\n2\n"),
        ('''fn main(){k=3
xs=[3,1,2].filter(x=>x!=1).map(x=>x*k)
println(xs)
println(xs.reduce(0,(a,b)=>a+b))}''', "[9, 6]\n15\n"),
    ]:
        src.write_text(program, encoding="utf-8")
        check(["check",src])
        check(["run",src],output)
    for program,code in [
        ("class A():B(){} class B():A(){} fn main(){}", "E105"),
        ("class A(){fn f(x){}} class B():A(){fn f(){}} fn main(){}", "E208"),
        ("class A(){} fn main(){A().missing()}", "E209"),
        ("fn main(){[1].filter(x=>x+1)}","E201"),
        ("fn main(){[1].reduce(x=>x)}","E204"),
    ]:
        src.write_text(program, encoding="utf-8")
        check(["run",src],error=code)

check(["run", root / "examples/classes.rat"], "Рекс: Гав!\nБим: Гав!\nСумма возрастов: 7\n")

check(["run", root/"tests/target.rat"], "Привет, Alex!\n")
check(["test", root/"tests/target.rat"], fragment="PASS граница")
with tempfile.TemporaryDirectory() as work:
    src = Path(work)/"main.rat"
    lib = Path(work)/"ops.rat"
    lib.write_text('fn twice(x){return x*2}\nfn main(){println("NO")}', encoding="utf-8")
    src.write_text('import ops as m\nfrom ops import twice\nfn main(){println(m.twice(twice(2)))}', encoding="utf-8")
    check(["run",src],"8\n")
    lib.write_text('import main\nfn f(){}',encoding="utf-8")
    check(["check",src],error="main.rat -> ops.rat -> main.rat")
    src.write_text('''fn fail(){return 1/0}
fn f(){try{return 7} finally{println("return")}}
fn main(){
 println(f())
 try { fail() } except IndexError {println("NO")} except DivisionError as e {println("caught")} finally {println("end")}
}
test "hidden" {assert false}''', encoding="utf-8")
    check(["run",src],"return\n7\ncaught\nend\n")
    check(["test",src],error="FAIL hidden")
    src.write_text('test "division" {assert throws DivisionError {println(1/0)}}',encoding="utf-8")
    check(["test",src],fragment="PASS division")
    src.write_text('fn bad(){println(1/0)} fn main(){try{bad()}finally{println("done")}}',encoding="utf-8")
    check(["run",src],"done\n",error="bad")

with tempfile.TemporaryDirectory() as work:
    src = Path(work)/"suite.rat"
    src.write_text('test "fail" {assert false}\ntest "next" {assert true}',encoding="utf-8")
    check(["test",src],"PASS next\n",error="FAIL fail")
    src.write_text('test "nothing" {assert throws Error {x=0}}',encoding="utf-8")
    check(["test",src],error="E307")
    src.write_text('fn main(){println("OK")} test "not compiled" {missing()}',encoding="utf-8")
    check(["run",src],"OK\n")
    check(["check",src],error="E100")
    package = Path(work)/"utils"
    package.mkdir()
    (package/"numbers.rat").write_text('fn id(x){return x}\nfn bad(){return 1/0}',encoding="utf-8")
    src.write_text('import utils.numbers\nfn main(){println(utils.numbers.id(4))}',encoding="utf-8")
    check(["run",src],"4\n")
    src.write_text('from utils.numbers import bad\nfn main(){bad()}',encoding="utf-8")
    check(["run",src],error="numbers.rat:2:17: E300")
    src.write_text('import missing\nfn main(){}',encoding="utf-8")
    check(["check",src],error="E108")

sample = root / "examples/modules/main.rat"
check(["run",sample],"150.0\nНет покупок\nРасчёт завершён\n")
check(["test",sample],"PASS средний чек\nPASS пустая корзина\nПройдено: 2\n")
with tempfile.TemporaryDirectory() as work:
    src = Path(work)/"isolated.rat"
    src.write_text('''class Box() {
    items = []
}
fn main(){println("NO")}
test "first" {
    b=Box()
    b.items.push(1)
    assert b.items.length==1
}
test "second" {
    b=Box()
    assert b.items.length==0
}''',encoding="utf-8")
    check(["test",src],"PASS first\nPASS second\nПройдено: 2\n")
check(["run", root / "tests/memory.rat"], "Луна\n")

with tempfile.TemporaryDirectory() as work:
    folder = Path(work)
    src = folder / "stdlib.rat"
    def standard(program, expected="", error=None):
        src.write_text(program, encoding="utf-8")
        check(["run",src],expected,error=error)

    standard("from std.math import sqrt\nfn main(){println(sqrt(81))}", "9.0\n")
    standard("import std.math\nfn main(){println(std.math.sqrt(-1))}",error="E304")
    standard('from std.math import sqrt\nfn main(){sqrt("9")}',error="E201")
    standard("import std.random as r\nfn main(){r.seed(42)\na=r.randint(-2,8)\nb=r.random()\nr.seed(42)\nassert a==r.randint(-2,8)\nassert b==r.random()\nassert b>=0 and b<1}")
    standard("import std.random as r\nfn main(){r.randint(5,1)}",error="E304")
    fs = 'import std.fs as fs\n'
    program=fs+'fn main(){fs.write("запись.txt","Привет 🐀")\nprintln(fs.read("запись.txt"))}'
    src.write_text(program,encoding="utf-8")
    check(["check",src])
    assert not (folder/"запись.txt").exists()
    check(["run",src],"Привет 🐀\n")
    assert (folder/"запись.txt").read_bytes()=="Привет 🐀".encode()
    standard(fs+'fn main(){fs.read("no-file")}',error="E303")
    standard(fs+'fn main(){fs.write("..","x")}',error="E303")
    (folder/"bad.txt").write_bytes(b"\xff")
    standard(fs+'fn main(){fs.read("bad.txt")}',error="E303")
    js = 'import std.json as json\n'
    standard(js+r'''fn main(){
        data=json.parse("{\"a\":[1,true,null,\"🐀\"]}")
        println(json.stringify(data))
        assert json.parse(json.stringify(data))==data
        println(json.stringify({"a":[1,2]}))
    }''','{"a":[1,true,null,"🐀"]}\n{"a":[1,2]}\n')
    for bad in ["NaN","01","1e","println(42)","["*1000+"]"*1000]:
        standard(js+'fn main(){json.parse("'+bad+'")}',error="E308")
    standard('from std.math import missing\nfn main(){}',error="E100")
    standard('from std.math import sqrt\nfn main(){sqrt()}',error="E204")
    standard(fs+'fn main(){fs.write("запись.txt","новое")}',error="E303")
    assert (folder/"запись.txt").read_bytes()=="Привет 🐀".encode()
    if os.name == "posix" and os.geteuid() != 0:
        locked = folder/"locked"
        locked.mkdir(mode=0o500)
        try:
            src.write_text(fs+'fn main(){fs.write("locked/data","x")}',encoding="utf-8")
            check(["run",src],error="нет прав доступа")
            assert not (locked/"data").exists()
        finally:
            locked.chmod(0o700)
    (folder/"large").write_bytes(b"x"*(1024*1024+1))
    standard(fs+'fn main(){fs.read("large")}',error="E303")
    standard(js+'fn main(){try {json.parse("1e400")} except JSONError {println("ошибка")}}',"ошибка\n")
    standard(js+'fn main(){println(json.stringify([1.25,0.5]))}',"[1.25,0.5]\n")
check(["run", root / "examples/stdlib.rat"], '{"length":5.0}\n')

# Alpha. Все записи ограничены временным рабочим каталогом.
check(["--help"], (root/"tests/cli.snap").read_text(encoding="utf-8"))
check(["--version"], "rat 0.4.0\n")
with tempfile.TemporaryDirectory() as work:
    folder = Path(work).resolve()

    def cli(*args, cwd=folder, stdin="", output="", error=None):
        result = subprocess.run([binary, *args], cwd=cwd, input=stdin.encode(),
                                capture_output=True, timeout=10)
        assert result.returncode == int(error is not None), (args, result.stderr)
        assert result.stdout == output.encode(), (args, result.stdout)
        if error is None:
            assert not result.stderr, result.stderr
        else:
            assert error.encode() in result.stderr, result.stderr

    cli("repl",stdin="fn square(x) = x * x\nif true\nprintln square(3)\nelse\nprintln 0\nend\n:quit\n",output="9\n")
    cli("repl",stdin="fn square(x) = x * x\nif true {\nprintln square(3)\n} else {\nprintln 0\n}\n:quit\n",output="9\n")
    # REPL не должен удерживать блокировку stdin при вызове read.
    cli("repl",stdin="async fn twice(x){return x*2}\nt=twice(21)\nawait t\n:quit\n",output="42\n")
    cli("repl", stdin='name=read("Имя? ")\nЛев\nname\n:quit\n', output="Имя? Лев\n")
    dialog = root / "examples/dialog.rat"
    commands = [[binary, "run", dialog]]
    if aot:
        cli("build",dialog,"-o",folder/"dialog")
        commands.append([folder/"dialog"])
    for command in commands:
        for answer, reply in [("да","Начинаем!"), ("нет","До встречи!"), ("","Ответь да или нет.")]:
            r = subprocess.run(command, input=f"Лев 🐀\r\n{answer}\n".encode(),capture_output=True,timeout=10)
            assert (r.returncode,r.stdout.decode(),r.stderr)==(0,f"Как тебя зовут? Привет, Лев 🐀!\nХочешь играть? {reply}\n",b""),r
    sample = folder/"input.rat"
    sample.write_text('name = read\nprintln(name)\nprintln\nprintln read',encoding="utf-8")
    check(["run", sample], "  Лев  \n\n🐀\n", stdin="  Лев  \r\n🐀")
    sample.write_text('read = "своё"\nprintln read',encoding="utf-8")
    check(["run",sample],"своё\n")
    sample.write_text('fn main(){println(read())}',encoding="utf-8")
    cli("run", sample, stdin="  007 ", output="  007 \n")
    cli("run", sample, stdin="\n", output="\n")
    cli("run", sample, error="E303")
    cli("run", sample, stdin="x"*(1024*1024+1)+"\n",error="E303")
    sample.write_text('fn main(){if read() = "да" {println(1)}}',encoding="utf-8")
    cli("check",sample,error="используйте == вместо =")
    sample.write_text('fn main(){if read() {println(1)}}',encoding="utf-8")
    cli("check",sample,error="true или false")
    sample.write_text('fn main(){read(42)}',encoding="utf-8")
    cli("check", sample,error="E201")
    sample.write_text('fn main(){read("a","b")}',encoding="utf-8")
    cli("check", sample,error="E204")
    sample.write_text('fn read(){return "своя"} fn main(){println(read())}',encoding="utf-8")
    cli("run",sample,output="своя\n")
    sample.write_text('from std.fs import read\nfn main(){println(read("data.txt"))}',encoding="utf-8")
    (folder/"data.txt").write_text("файл",encoding="utf-8")
    cli("run",sample,output="файл\n")
    sample.write_text('from std.text import codepoint\nfn main(){println(codepoint("🐀"))}',encoding="utf-8")
    cli("run",sample,output="128000\n")
    app = folder/"Мой проект"
    cli("new", app)
    assert (app/"assets").is_dir() and (app/"requirements.txt").is_file()
    assert "Мой проект" in (app/"ratato.toml").read_text(encoding="utf-8")
    cli("new", app, error="Мой проект")
    cli("init", cwd=app, error="Конфликт")
    cli("run", app, output="Привет, Ratato!\n")
    if aot:
        compare_native(app,subprocess.run([binary,"run",app],capture_output=True,timeout=10))
    cli("run", cwd=app, output="Привет, Ratato!\n")
    cli("test", cwd=app, output="PASS корень\nПройдено: 1\n")
    cli("check", app)
    check(["ast", app], fragment="Print")
    check(["mir", app], fragment="Print")
    (app/"src/lib.rat").write_text("fn twice(x){return x*2}",encoding="utf-8")
    extra = app/"tests/nested"
    extra.mkdir()
    (extra/"ok.rat").write_text('from src.lib import twice\ntest "два" {assert twice(1)==2}',encoding="utf-8")
    cli("test", app, output="PASS корень\nPASS два\nПройдено: 2\n")
    (extra/"bad.rat").write_text('test "сбой" {assert false}',encoding="utf-8")
    cli("test", app, output="PASS корень\nPASS два\n", error="E307")
    manifest = app/"ratato.toml"
    (app/"start.rat").write_text('fn main(){println(12)}',encoding="utf-8")
    content = manifest.read_text(encoding="utf-8")
    manifest.write_text(content.replace("src/main.rat","start.rat"),encoding="utf-8")
    cli("run",app,output="12\n")
    manifest.write_text("[project",encoding="utf-8")
    cli("run",app,error="ratato.toml")
    cli("run",error="ratato.toml")
    cli("init")
    cli("check")
    conflict=folder/"conflict"
    (conflict/"src").mkdir(parents=True)
    original=conflict/"src/main.rat"
    original.write_bytes(b"untouched")
    cli("init",conflict,error="Конфликт")
    assert original.read_bytes()==b"untouched" and not (conflict/"ratato.toml").exists()
    cli("repl",stdin="x = 40\nx + 2\n:quit\n",output="42\n")
    cli("repl",stdin="x=7\nx =\nx\nx=1 // 0\nx\n",output="7\n7\n",error="E300")
    cli("repl",stdin="x=5\nf=()=>x\nx+=1\nif true {\nx=99\nassert false\n}\nf()\n",output="6\n",error="E307")
    cli("repl",stdin='fn f(a){\nreturn a*2\n}\nf(21)\nif true {\n:cancel\n"Привет"\n',output="42\nПривет\n")
    cli("repl",stdin="x=5\n:reset\nx\n",error="E100")
    cli("repl",stdin="if true {\n",error="Незавершённая")
    cli("repl",stdin='import std.fs as fs\nfs.write("one", "один")\nfs.read("one")\n1+2\n',output="один\n3\n")
    cli("repl",stdin='import std.random as r\nr.seed(42)\nif true {\nr.random()\nassert false\n}\nr.randint(1,6)\n',output="2\n",error="E307")
    cli("repl",stdin='import std.fs as fs\nif true {\nfs.write("pending","ok")\nprintln("no")\nassert false\n}\n',error="E307")
    assert not (folder/"pending").exists()
    cli("repl",stdin='import std.fs as fs\nif true {\nfs.write("pending","ok")\nprintln(fs.read("pending"))\n}\n',output="ok\n")
    assert (folder/"pending").read_bytes()==b"ok"
    cli("repl",stdin="price = 120\ncount = 3\nprice * count\ncount += 1\nprice * count\ncount = 1 // 0\ncount\nfn twice(x) {\nreturn x * 2\n}\ntwice(price)\nfrom std.math import sqrt\nsqrt(81)\n",output="360\n480\n4\n240\n9.0\n",error="E300")
    cli("repl",stdin='x=1\nx="a"\nx\n',output="1\n",error="E201")
    cli("repl",stdin='import std.fs as fs\nif true {\nfs.write("a","1")\nfs.write("b","2")\n}\n',error="E303")
    assert not (folder/"a").exists() and not (folder/"b").exists()
    (folder/"assets/data").write_bytes(b"ok")
    (folder/"src/main.rat").write_text('import std.fs as fs\nfn main(){println(fs.read("assets/data"))}',encoding="utf-8")
    cli("run",output="ok\n")
    manifest.write_text(content.replace("src/main.rat","../src/main.rat"),encoding="utf-8")
    cli("run",app,error="ratato.toml")

with tempfile.TemporaryDirectory() as work:
    app = Path(work) / "standalone"
    check(["build", hello, "--target", "unsupported", "-o", app], error="E500")
    assert not app.exists()
    if aot:
        for profile in ("debug", "release", "size", "fast"):
            with tempfile.TemporaryDirectory() as tree:
                source = Path(tree) / "main.rat"
                source.write_text('fn main(){println(6*7)\nprintln(7-10)\nprintln(12+4)\nprintln(2+0)\nprintln(2147483648*3)\nprintln("a"+"b")}',encoding="utf-8")
                app = Path(work) / profile
                check(["build",source,"--profile",profile,"-o",app])
                check(["build",source,"-o",app], error="уже существует")
            native = subprocess.run([app], cwd=work, env={"PATH":""},capture_output=True,timeout=10)
            assert (native.returncode,native.stdout,native.stderr)==(0,b"42\n-3\n16\n2\n6442450944\nab\n",b""), native
# Таймауты ограничивают зависания и в режиме одного вычислительного потока.
with tempfile.TemporaryDirectory() as work:
    folder = Path(work)
    src = folder / "jobs.rat"
    def jobs(program, output="", error=None):
        src.write_text(program,encoding="utf-8")
        check(["run",src],output,error=error)

    jobs("""fn main(){
        t=sleep(60000)
        cancel(t)
        try {await t} except CancelledError {println("отменено")}
    }""","отменено\n")
    jobs("""async fn fail(){return 1/0}
    fn main(){
        job=fail()
        try {println(await job)} except DivisionError {println("ошибка")}
        finally {println("конец")}
    }""","ошибка\nконец\n")
    jobs("""async fn fail(){return 1/0}
    fn main(){job=fail()
    println(await job)}""",error="E300")
    trace = subprocess.run([binary,"run",src],capture_output=True,timeout=5).stderr.decode()
    assert "задача создана" in trace and "ожидание" in trace, trace
    jobs("""fn main(){total=0
        println([1,2].parallel().map(x=>{total+=x
        return total}))}""",error="E211")
    jobs("fn main(){await 2}",error="E210")
    jobs("fn main(){await sleep(-1)}",error="E304")
    jobs("fn main(){t=sleep(1)\nawait t\nawait t}",error="E310")
    jobs("""fn main(){k=3
        xs=[1,2,3]
        println(xs.parallel().map(x=>x*k))}""","[3, 6, 9]\n")
    jobs("""async fn f(a){a.push(9)
        return a}
    fn main(){xs=[1,2]
        t=f(xs)
        xs.push(3)
        println(await t)
        println(xs)}""","[1, 2, 9]\n[1, 2, 3]\n")
    jobs("""fn work(x){if x==0{return 1/0}
        return 2/1}
    fn main(){println([1,0,2].parallel().map(work))}""",error="E300")
    jobs("""fn work(){while true {}}
    fn main(){t=parallel work()
        await sleep(20)
        cancel(t)
        try {await t} except CancelledError {println("ok")}}""","ok\n")
    jobs("""fn main(){a=[]
        for i in range(600){a.push(i)}
        b=a.parallel().map(x=>x*2)
        println(b.length)
        println(b[599])}""","600\n1198\n")
    check(["run",root/"examples/neuron.rat"],"[0, 0, 1, 3]\n")
    check(["check",src,"--threads=0"],error="--threads")
    # Общий тест ожидания и вложенного parallel. Лимит учитывает запуск процесса и оставляет запас до 4 последовательных ожиданий.
    src.write_text("""async fn waitFor(x) {
        await sleep(400)
        return x
    }
    fn square(x){return x*x}
    fn nested(x){t=parallel square(x)
        return await t}
    fn delayed(x){await sleep((4-x)*10)
        println(x)
        return x*2}
    async fn main(){
        println("ready")
        a=waitFor(1)
        b=waitFor(2)
        c=waitFor(3)
        d=waitFor(4)
        println(await a+await b+await c+await d)
        t=parallel nested(7)
        println(await t)
        println([1,2,3].parallel().map(delayed))
    }""",encoding="utf-8")
    commands=[[binary,"run",src]]
    if aot:
        app=folder/"timers"
        check(["build",src,"--profile","fast","-o",app])
        commands.append([app])
    for command in commands:
        for threads in (1,3):
            start=time.monotonic()
            result=subprocess.run([*command,f"--threads={threads}"],capture_output=True,timeout=5)
            elapsed=time.monotonic()-start
            assert result.returncode==0 and not result.stderr, result
            assert result.stdout==b"ready\n10\n49\n1\n2\n3\n[2, 4, 6]\n",result
            assert 0.39 <= elapsed < 1.55, (command,elapsed)
            print("timers",threads,round(elapsed,3))
    src.write_text("""import std.fs as fs
    async fn load(path){return fs.read(path)}
    fn main(){t=load("data.txt")
        println(await t)}""",encoding="utf-8")
    (folder/"data.txt").write_text("Данные",encoding="utf-8")
    commands=[[binary,"run",src]]
    if aot:
        check(["build",src,"-o",folder/"reader"])
        commands.append([folder/"reader"])
    for command in commands:
        result=subprocess.run(command,cwd=folder,timeout=5,capture_output=True)
        assert result.returncode==0 and result.stdout=="Данные\n".encode(),result

print("VM/AOT", aot_profile, compared)

with tempfile.TemporaryDirectory() as work:
    dest = Path(work) / "app"
    source = root / "examples/start.rat"
    check(["compile", "dotnet", source, "-o", dest])
    check(["compile", "csharp", source, "-o", dest / "Program.cs"])
    code = dest / "Program.cs"
    assert "Привет" in code.read_text() and (dest / "App.csproj").exists()
    if os.environ.get("RAT_TEST_DOTNET") == "1":
        for answer in ("5", "6"):
            data = f"Маша\n{answer}\n".encode()
            vm = subprocess.run([binary, "run", source], input=data, capture_output=True, check=True, timeout=10)
            net = subprocess.run(["dotnet", "run", "--project", dest], input=data, capture_output=True, check=True, timeout=60)
            assert net.stdout == vm.stdout, (net.stdout, vm.stdout)
    code.write_text("// edited")
    check(["compile", "csharp", source, "-o", code], error="E700")
    assert code.read_text() == "// edited"
    unsupported = Path(work) / "list.rat"
    unsupported.write_text('println ["hello"]\n')
    check(["compile", "csharp", unsupported], error="E701")
    assert not unsupported.with_suffix(".cs").exists()
    check(["compile", "dotnet", source, "--bad", dest], error="Usage")
