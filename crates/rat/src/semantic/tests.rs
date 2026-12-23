use super::*;
use std::path::Path;

fn compare(p: &ast::Program, entry: Option<usize>) -> Result<()> {
    let old = resolver::resolve_at(p, entry);
    let new = resolve(p, entry);
    let (a, b) = match (old, new) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(a), Err(b)) => {
            assert_eq!(format!("{a:?}"), format!("{b:?}"));
            return Err(b);
        }
        (a, b) => panic!(
            "результаты анализа расходятся: {:?}, {:?}",
            a.err(),
            b.err()
        ),
    };
    assert_eq!(a.entry, b.entry);
    assert_eq!(a.classes, b.classes);
    assert_eq!(format!("{:?}", a.functions), format!("{:?}", b.functions));
    assert_eq!(
        format!("{:?}", a.expressions),
        format!("{:?}", b.expressions)
    );
    let ta = types::check(&a);
    let tb = check(&b);
    if ta.is_err() || tb.is_err() {
        assert_eq!(
            format!("{:?}", ta.err()),
            format!("{:?}", tb.as_ref().err())
        );
        return Err(tb.unwrap_err());
    }
    assert_eq!(ta.as_ref().unwrap(), tb.as_ref().unwrap());
    let old = mir::lower(&a, &ta.unwrap());
    let new = lower(&b, &tb.unwrap())?;
    assert_eq!(old.len(), new.len());
    // Номера блоков, регистров, константы и диапазоны должны совпасть точно.
    for (x, y) in old.iter().zip(&new) {
        assert_eq!(format!("{x:?}"), format!("{y:?}"));
    }
    bytecode::verify_mir(&new, START)
}
fn source(text: &str) -> ast::Program {
    crate::modules::Sources::default()
        .input(Path::new("."), text.to_string())
        .unwrap()
}
#[test]
fn semantic_examples() {
    for name in [
        "classes",
        "start",
        "squares",
        "collections",
        "control",
        "dialog",
        "modules/main",
        "neuron",
        "numbers",
        "parallel",
        "stdlib",
        "tasks",
        "welcome",
    ] {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../examples/{name}.rat"));
        let mut p = crate::modules::Sources::default()
            .load(&file, None)
            .unwrap();
        compare(&p, None).unwrap();
        for test in std::mem::take(&mut p.tests) {
            let index = p.functions.len();
            p.functions.push(test);
            compare(&p, Some(index)).unwrap();
            p.functions.pop();
        }
    }
}
#[test]
fn semantic_guide() {
    for block in include_str!("../../../../docs/GUIDE.md")
        .split("```ratato\n")
        .skip(1)
    {
        let src = block.split_once("\n```").unwrap().0;
        let p = source(src);
        compare(&p, None).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    }
}
#[test]
fn semantic_branches() {
    for src in [
        "fn main(){x=2\nf=a=>b=>a+b+x\nprint(f(2)(3))}",
        "fn main(){x=[1,2]\nx[0]+=3\nprint(x.reduce(0,(a,b)=>a+b))}",
        "fn main(){f=x=>x+1\nt=parallel f(1)\nprint(await t)}",
        "fn main(){x=1\nwhile x<5 and x!=3 {x+=1\nif x==2 {continue}\nbreak}}",
        "fn main(){try{1/0}except Error as e{print(e)}finally{print(1)}}",
        "fn main(){print(false or true and true)\nreturn\nprint(0)}",
        "fn main(){assert throws DivisionError {1/0}}",
        "fn main(){x=[1]\nprint(\"$x\")}",
    ] {
        compare(&source(src), None).unwrap_or_else(|e| panic!("{src}: {e:?}"))
    }
}
#[test]
fn semantic_diagnostics() {
    for (src, code) in [
        ("fn main(){print(\"🐀\")\nprint(missing)}", "E100"),
        ("fn main(){print(score)\nscore=1}", "E101"),
        ("fn main(){x=x+1}", "E101"),
        ("class A():B(){} class B():A(){} fn main(){}", "E105"),
        ("class A():Unknown(){} fn main(){}", "E100"),
        ("class A(x){x=1} fn main(){}", "E102"),
        (
            "class A(){fn value(){return 1}} class B():A(){fn value(x){return x}} fn main(){}",
            "E208",
        ),
        ("fn main(){break}", "E104"),
        ("fn main(){continue}", "E104"),
        ("fn main(){try{1}finally{return}}", "E109"),
        ("fn main(){read(1,2)}", "E204"),
        ("fn main(){for x in range() {print(x)}}", "E204"),
        ("fn main(){print(1+true)}", "E201"),
        ("fn main(){x=[1]\nx.parallel(2).map(a=>a)}", "E204"),
        ("fn main(){f=(x,x)=>x}", "E102"),
        ("fn f(a,a){} fn main(){}", "E102"),
        ("fn main(){} fn main(){}", "E102"),
        ("fn testMain(){}", "E103"),
        ("fn main(a){}", "E103"),
        ("fn main(){if true {x=42}\nprint(x)}", "E100"),
    ] {
        assert_eq!(compare(&source(src), None).unwrap_err().code, code, "{src}")
    }
}

#[test]
fn semantic_compiler_modules() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compiler/semantic_test.rat");
    let p = crate::modules::Sources::default()
        .load(&path, None)
        .unwrap();
    compare(&p, None).unwrap();
}

#[test]
fn semantic_type_errors() {
    for (src, code) in [
        ("price = 5\nprice = \"five\"", "E201"),
        ("print 1 + \"2\"", "E201"),
        ("print read(1)", "E201"),
        ("if 3\nprint 1\nend", "E201"),
        ("x = []\nx.push(x)", "E203"),
        ("fn f(x) = f(x)\nprint f(1)", "E203"),
        ("x = [1]\nprint x.pop()", "E202"),
        ("x = [1]\nprint x.filter(n=>n+1)", "E201"),
        ("x = [1]\nx[0]=false", "E201"),
        ("print await 2", "E210"),
        ("print sleep(10)", "E210"),
        ("print parallel 5", "E210"),
        ("x=[1]\nx.parallel().map(a=>{x.push(2)\nreturn a})", "E211"),
        (
            "class A(){fn f(){return 1}} class B():A(){fn f(){return true}} fn main(){B().f()}",
            "E208",
        ),
        ("from std.math import sqrt\nprint sqrt(\"9\")", "E201"),
        ("print 2**1.5", "E201"),
        ("fn x(a)\nif a\nreturn 1\nend\nend\nprint x(true)", "E201"),
    ] {
        assert_eq!(compare(&source(src), None).unwrap_err().code, code, "{src}")
    }
}
