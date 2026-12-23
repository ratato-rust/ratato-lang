use super::*;
use ast::StmtKind;
use source::SourceId;
fn tree(body: &str) -> String {
    let p = parse(&format!("fn main(){{{body}}}")).unwrap();
    p.exprs
        .iter()
        .map(|e| format!("{:?}", e.kind))
        .collect::<Vec<_>>()
        .join(" ")
}
#[test]
fn frontend_snapshots() {
    assert_eq!(
        tree("a=2+3*4"),
        r#"Name("a") Int("2") Int("3") Int("4") Binary(2, "*", 3) Binary(1, "+", 4)"#
    );
    assert_eq!(
        tree("-2**2"),
        r#"Int("2") Int("2") Binary(0, "**", 1) Unary("-", 2)"#
    );
    assert_eq!(
        tree("2**3**2"),
        r#"Int("2") Int("3") Int("2") Binary(1, "**", 2) Binary(0, "**", 3)"#
    );
    assert_eq!(
        tree("f(1)[0].length"),
        r#"Name("f") Int("1") Call(0, [1]) Int("0") Index(2, 3) Field(4, "length")"#
    );
    assert_eq!(
        tree("a/*🐀\r\n*/b # test\nc"),
        r#"Name("a") Name("b") Name("c")"#
    );
}
#[test]
fn frontend_spans() {
    let t = lexer::lex(SourceId(7), "a=2+3*4\r\n\"🐀\"").unwrap();
    assert_eq!(
        t.iter()
            .map(|x| (x.span.start, x.span.end))
            .collect::<Vec<_>>(),
        [
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 4),
            (4, 5),
            (5, 6),
            (6, 7),
            (7, 9),
            (9, 15),
            (15, 15),
            (15, 15)
        ]
    );
    assert!(t.iter().all(|x| x.span.source == SourceId(7)));
    let p = parse("fn main(){a=2+3*4}").unwrap();
    let s = &p.functions[0].body[0];
    assert!(matches!(&s.kind,StmtKind::Assign(0,op,5) if op=="="));
    assert_eq!((s.span.start, s.span.end), (10, 17));
}
#[test]
fn hello() {
    let p = parse(include_str!("../../../tests/hello.rat")).unwrap();
    assert_eq!(
        p.functions[0].body[0].kind,
        StmtKind::Print("Hello, Ratato!".into())
    );
}
#[test]
fn unicode_and_comments() {
    assert_eq!(
        parse(include_str!("../../../examples/welcome.rat"))
            .unwrap()
            .functions[0]
            .body
            .len(),
        2
    );
}
#[test]
fn bad_programs() {
    for s in [
        "",
        "fn main() {",
        "/*",
        "fn main() {} extra",
        "fn main(){ print() }",
        "fn main(){a < b < c}",
        "fn main(){1=x}",
        "fn main(){a\n.length}",
        "fn main(){a b}",
        "fn main(){x=f(",
    ] {
        assert!(parse(s).is_err(), "{s}");
    }
}
#[test]
fn escape_and_offsets() {
    let tokens = lexer::lex(SourceId(0), "\"🐀\" # test").unwrap();
    assert_eq!(tokens[0].text, "\"🐀\"");
    let e = lexer::lex(SourceId(0), "\"🐀\"@").unwrap_err();
    assert_eq!(e[0].span.start, 6);
    assert_eq!(e[0].span.position("\"🐀\"@"), (1, 4));
    assert_eq!(
        parse(r#"fn main(){println("a\nb")}"#).unwrap().functions[0].body[0].kind,
        StmtKind::Print("a\nb".into())
    );
}
#[test]
fn frontend_recovery() {
    let e = parse("fn main(){a=)\nb=]}").unwrap_err();
    assert_eq!(e.iter().map(|x| x.span.start).collect::<Vec<_>>(), [12, 16]);
    assert_eq!(
        parse(&format!("fn main(){{{}1}}", "-".repeat(5000))).unwrap_err()[0].code,
        "E016"
    );
    assert_eq!(
        parse(&format!("fn main(){{{}}}", ")\n".repeat(99)))
            .unwrap_err()
            .len(),
        20
    );
}
#[test]
fn frontend_eos() {
    let p = parse(
        "fn f(x,y)\r\n{return x//y}\nfn main(){a=\n f(1,\n2) + # c\n3\na[\n0\n] **= -2\nb//=2}",
    )
    .unwrap();
    assert_eq!(p.functions[1].body.len(), 3);
}

#[test]
fn frontend_limits() {
    for s in ["(".repeat(4096), "f(".repeat(4096), "1**".repeat(4096)] {
        let errors = parse(&format!("fn main(){{{s}1}}")).unwrap_err();
        assert_eq!(errors[0].code, "E016");
    }
    let p = parse(&format!("fn main(){{a{}}}", ".x".repeat(10000))).unwrap();
    assert_eq!(p.exprs.len(), 10001);
}
#[test]
fn frontend_comments_and_logic() {
    let p = parse("fn main(){a/*🐀\r\n*/b # test\nc}").unwrap();
    assert_eq!(
        p.functions[0]
            .body
            .iter()
            .map(|s| &s.kind)
            .collect::<Vec<_>>(),
        [&StmtKind::Expr(0), &StmtKind::Expr(1), &StmtKind::Expr(2)]
    );
    assert_eq!(
        tree("not a==b or c&&d"),
        r#"Name("a") Name("b") Binary(0, "==", 1) Unary("not", 2) Name("c") Name("d") Binary(4, "&&", 5) Binary(3, "or", 6)"#
    );
    assert_eq!(
        tree("2**-3"),
        r#"Int("2") Int("3") Unary("-", 1) Binary(0, "**", 2)"#
    );
    let errors = parse("fn main(){🐀\r\n@}").unwrap_err();
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].span.end - errors[0].span.start, 4);
}

fn check_types(s: &str) -> Result<types::Typed, Diagnostic> {
    let p = parse(s).unwrap();
    types::check(&resolver::resolve(&p)?)
}
#[test]
fn types_inference() {
    use types::Ty;
    let t = check_types("fn main(){a=2+3*4\nb=a/2\nc=true and not false\nd=\"a\"+\"b\"}").unwrap();
    assert_eq!(
        t.instances[0].locals,
        [Ty::Int, Ty::Float, Ty::Bool, Ty::Str]
    );
}
#[test]
fn types_errors() {
    for (body, code) in [
        ("a=1\na=\"x\"", "E201"),
        ("println(x)\nx=1", "E101"),
        ("x=x+1", "E101"),
        ("x+=2", "E101"),
        ("println(missing)", "E100"),
        ("x=None\nprintln(x+1)", "E202"),
        ("if true {x=1}\nprintln(x)", "E100"),
        ("a=true+1", "E201"),
        ("x=None\nx=1\nprintln(x+1)", "E202"),
        ("a=1\na/=2", "E201"),
    ] {
        assert_eq!(
            check_types(&format!("fn main(){{{body}}}"))
                .unwrap_err()
                .code,
            code,
            "{body}"
        );
    }
}
#[test]
fn types_functions() {
    check_types("fn sum(x,y){return x+y}\nfn main(){a=sum(1,2)\nb=sum(\"a\",\"b\")}").unwrap();
    check_types("fn fact(n){if n==0{return 1}\nreturn n*fact(n-1)} fn main(){println(fact(4))}")
        .unwrap();
    check_types("fn main(){x=None\nx=3\nif x!=None {println(x+1)}}").unwrap();
    for s in [
        "fn f(){return 1\nreturn false} fn main(){}",
        "fn f(x){if x{return 1}} fn main(){f(true)}",
        "fn f(x,x){} fn main(){}",
        "fn f(){return f()} fn main(){f()}",
    ] {
        assert!(check_types(s).is_err(), "{s}")
    }
}
#[test]
fn types_flow() {
    check_types("fn main(){x=None\nif x==None {println(\"empty\")}}").unwrap();
    check_types("fn main(){x=1\nif true {x+=2}\nx+=3}").unwrap();
    for body in [
        "x=None\nx=1\nif x!=None{x=None\nprintln(x+2)}",
        "x=1\nif true {x=\"bad\"}",
        "x=None\nx=1\nif x!=None {println(x+1)}\nprintln(x+2)",
        "x=None\nprintln(x)",
    ] {
        assert!(
            check_types(&format!("fn main(){{{body}}}")).is_err(),
            "{body}"
        );
    }
    let t = check_types("fn id(x){return x} fn main(){id(1)\nid(2)\nid(true)}").unwrap();
    assert_eq!(t.instances.len(), 3);
}

fn vm_module(src: &str) -> (mir::Mir, source::Span) {
    let p = parse(src).unwrap();
    let h = resolver::resolve(&p).unwrap();
    let typed = types::check(&h).unwrap();
    (mir::lower(&h, &typed), h.functions[h.entry].span)
}
#[test]
fn vm_verifier() {
    use bytecode::Word;
    use mir::{End, Op, Register};
    let (mut m, span) = vm_module("fn main(){println(1)\nprintln(2)}");
    m[0].code[0].body[0].dst = Register(usize::MAX);
    assert_eq!(bytecode::assemble(m, span).unwrap_err().code, "E400");
    for op in [
        Op::Print(Register(4)),
        Op::Print(Register(3)),
        Op::Constant(99),
        Op::Call(0, vec![Register(0)]),
    ] {
        let (m, span) = vm_module("fn main(){println(1)\nprintln(2)}");
        let mut code = bytecode::assemble(m, span).unwrap();
        let Word::Exec(ins) = &mut code[0].code[3] else {
            panic!()
        };
        ins.op = op;
        let location = ins.span;
        let mut out = vec![];
        let err = vm::run(&mut rat::gc::Heap::default(), &code, span, &mut out).unwrap_err();
        assert_eq!(err.code, "E400");
        assert_eq!(err.span, location);
        assert!(out.is_empty())
    }
    let (m, span) = vm_module("fn main(){println(1)}");
    let mut code = bytecode::assemble(m, span).unwrap();
    code[0].code[2] = Word::Exit(End::Jump(17), span);
    assert!(bytecode::verify(&code, span).is_err());
}
#[test]
fn vm_branch_init() {
    use mir::{End, Register};
    let (mut m, span) = vm_module("fn main(){if true {a=1}}");
    m[0].code.last_mut().unwrap().end = End::Return(Some(Register(0)));
    assert!(bytecode::assemble(m, span).is_err());
}
#[test]
fn vm_result() {
    use rat::runtime::{Number, Value};
    let (m, span) = vm_module("fn main(){x=2\nif x>0{x*=3}else{x=0}\nreturn x}");
    let code = bytecode::assemble(m, span).unwrap();
    let mut out = vec![];
    assert_eq!(
        vm::run(&mut rat::gc::Heap::default(), &code, span, &mut out).unwrap(),
        Value::Number(Number::Int(6.into()))
    );
    assert!(out.is_empty());
}

#[test]
fn vm_loop_entry_must_initialize() {
    use mir::{Op, Register};
    let (mut m, span) = vm_module("fn main(){x=0\nwhile x<3{x+=1}}");
    // Убираем первую запись x. Запись на обратном ребре не помогает при первом входе.
    m[0].code[0].body.retain(|i| i.dst != Register(0));
    assert!(matches!(m[0].code[0].body[0].op, Op::Constant(_)));
    assert_eq!(bytecode::assemble(m, span).unwrap_err().code, "E400");
}
#[test]
fn vm_loop_and_switch() {
    let src = r#"fn mark(n){println(n)
return n}
fn main(){
for i in range(mark(1),mark(3),mark(1)){
    switch mark(i){
        case 1:
            println("one")
        case mark(2):
            println("next")
            break
        default:
            println("bad")
    }
}
}"#;
    let (m, span) = vm_module(src);
    let code = bytecode::assemble(m, span).unwrap();
    let mut out = vec![];
    vm::run(&mut rat::gc::Heap::default(), &code, span, &mut out).unwrap();
    assert_eq!(out, b"1\n3\n1\n1\none\nnext\n2\n2\nnext\n");
}
#[test]
fn vm_loop_scope() {
    for (src, code) in [
        ("fn main(){for i in range(3){}println(i)}", "E100"),
        ("fn main(){switch true{default: continue}}", "E104"),
    ] {
        let p = parse(src).unwrap();
        assert_eq!(resolver::resolve(&p).unwrap_err().code, code);
    }
    assert_eq!(
        parse("fn main(){switch 1{default: break\ndefault: break}}").unwrap_err()[0].code,
        "E019"
    );
}

#[test]
fn collections_order() {
    let source = r#"fn main(){
        prices = {
            "чай": 10,
            "вода": 20,
            "чай": 30,
        }
        prices["вода"] += 1
        for key in prices {
            prices["сок"] = 40
            println("$key=${prices[key]}")
        }
        println(prices.length)
    }"#;
    for _ in 0..5 {
        let (m, s) = vm_module(source);
        let mut out = vec![];
        vm::run(
            &mut rat::gc::Heap::default(),
            &bytecode::assemble(m, s).unwrap(),
            s,
            &mut out,
        )
        .unwrap();
        assert_eq!(out, "чай=30\nвода=21\n3\n".as_bytes());
    }
}

#[test]
fn collections_unicode() {
    let source = r#"fn main(){
    s="ё🐀"
    println("\$s $s ${s[0]} ${s.length}")
    for c in s { println(c) }
    println("${"вложено: $s"}")
}"#;
    let (m, s) = vm_module(source);
    let mut out = vec![];
    vm::run(
        &mut rat::gc::Heap::default(),
        &bytecode::assemble(m, s).unwrap(),
        s,
        &mut out,
    )
    .unwrap();
    assert_eq!(out, "$s ё🐀 ё 2\nё\n🐀\nвложено: ё🐀\n".as_bytes());
    let bad = r#"fn main(){println("🐀 ${unknown}")}"#;
    let err = check_types(bad).unwrap_err();
    assert_eq!(&bad[err.span.start..err.span.end], "unknown");
}
#[test]
fn collections_types() {
    for (body, code) in [
        ("a=[]\na.push(a)", "E203"),
        ("a={}\na[\"x\"]=a", "E203"),
        ("a=[]\na.push(1)\na.push(false)", "E201"),
        ("s=\"a\"\ns[0]=\"b\"", "E201"),
        ("a=[1]\na.pop(1)", "E204"),
    ] {
        assert_eq!(
            check_types(&format!("fn main(){{{body}}}"))
                .unwrap_err()
                .code,
            code
        );
    }
}

#[test]
fn collections_format_order() {
    let src = r#"fn add(xs){
    xs.push(2)
    return xs.length
}
fn main(){
    a=[1]
    println("$a ${add(a)} $a")
}"#;
    let (m, s) = vm_module(src);
    let mut out = vec![];
    vm::run(
        &mut rat::gc::Heap::default(),
        &bytecode::assemble(m, s).unwrap(),
        s,
        &mut out,
    )
    .unwrap();
    assert_eq!(out, b"[1] 2 [1, 2]\n");
}

fn run_objects(src: &str) -> String {
    let (m, span) = vm_module(src);
    let code = bytecode::assemble(m, span).unwrap();
    let mut bytes = vec![];
    vm::run(&mut rat::gc::Heap::default(), &code, span, &mut bytes).unwrap();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn objects_inherited() {
    let src = r#"class Animal(name){
 fn label(){return name + voice()}
 fn voice(){return "?"}
}
class Pet(name): Animal(name) {}
class Dog(name): Pet(name) {
 visits=0
 fn voice(){return "!"}
 fn rename(name){self.name=name
 visits+=1}
}
fn main(){
 d=Dog("Рекс")
 other=d
 other.rename("Шарик")
 println(d.label())
 println(d.visits)
}"#;
    assert_eq!(run_objects(src), "Шарик!\n1\n");
}
#[test]
fn objects_environment() {
    let src = r#"fn build(n){return x => () => {n+=x
return n}}
fn main(){
 make=build(1)
 a=make(2)
 b=make(10)
 println(a())
 println(b())
 println(a())
}"#;
    assert_eq!(run_objects(src), "3\n13\n15\n");
}
#[test]
fn objects_order() {
    let src = r#"fn main(){
 xs=[3,1,2]
 ys=xs.filter(x=>{println(x)
 return x>1}).map(x=>{println(x)
 return x*2})
 println(ys.reduce(10,(acc,x)=>acc-x))
 println(xs)
 println(xs.filter(x=>false).reduce(7,(a,b)=>a+b))
}"#;
    assert_eq!(run_objects(src), "3\n1\n2\n3\n2\n0\n[3, 1, 2]\n7\n");
}
#[test]
fn objects_collisions() {
    assert_eq!(run_objects("class Box(length){fn push(){return length}} fn main(){b=Box(4)\nprintln(b.length)\nprintln(b.push())}"),"4\n4\n");
}
#[test]
fn objects_signature() {
    let s = r#"class A(){fn size(){return 1}} class B():A(){fn size(){return "x"}} fn main(){println(B().size())}"#;
    assert_eq!(check_types(s).unwrap_err().code, "E208");
}

#[test]
fn objects_loop_bindings() {
    let src = r#"fn main(){
 readers=[]
 for i in [3,5,7] {
    copy=i+1
    readers.push(()=>copy)
 }
 println(readers.map(f=>f()))
}"#;
    assert_eq!(run_objects(src), "[4, 6, 8]\n");
}

#[test]
fn exceptions_cleanup_paths() {
    let src = r#"fn choose(){
    try {
        try { return 7 } finally {println("inner")}
    } finally { println("outer") }
}
fn main(){
    println(choose())
    for i in range(3) {
        try {
            if i==0 {continue}
            if i==1 {break}
        } finally {println(i)}
    }
    try {println("normal")} finally {println("last")}
}"#;
    assert_eq!(run_objects(src), "inner\nouter\n7\n0\n1\nnormal\nlast\n");
}

#[test]
fn exceptions_cause() {
    let (m, s) =
        vm_module("fn fail(){println(1/0)} fn main(){try{fail()}finally{println([1][3])}}");
    let code = bytecode::assemble(m, s).unwrap();
    let err = vm::run(&mut rat::gc::Heap::default(), &code, s, &mut vec![]).unwrap_err();
    assert_eq!(err.code, "E305");
    let cause = err.cause.unwrap();
    assert_eq!(cause.code, "E300");
    assert_eq!(cause.trace.len(), 2);
}

#[test]
fn exceptions_handlers() {
    let src = r#"fn main(){
try {
 try {println(1/0)}
 except Error as e {println(e)
    println([1][2])}
 except IndexError {println("wrong")}
 finally {println("once")}
} except IndexError {println("outer")}
}"#;
    let output = run_objects(src);
    assert!(output.starts_with("DivisionError"));
    assert!(output.ends_with("once\nouter\n"));
    assert!(!output.contains("wrong"));
}
#[test]
fn exceptions_assertions() {
    for src in [
        "fn main(){assert false}",
        "fn main(){assert throws DivisionError {x=42}}",
    ] {
        let (m, s) = vm_module(src);
        assert_eq!(
            vm::run(
                &mut rat::gc::Heap::default(),
                &bytecode::assemble(m, s).unwrap(),
                s,
                &mut vec![]
            )
            .unwrap_err()
            .code,
            "E307"
        );
    }
    assert_eq!(
        check_types("fn main(){try{}finally{return}}")
            .unwrap_err()
            .code,
        "E109"
    );
    assert!(check_types("fn main(){assert throws Error {return}}").is_err());
}

#[test]
fn exceptions_corrupt_handler() {
    let (m, span) = vm_module("fn main(){println(1)\ntry{println(1/0)}except Error{println(2)}}");
    let mut code = bytecode::assemble(m, span).unwrap();
    let guard = code[0]
        .code
        .iter_mut()
        .find_map(|word| match word {
            bytecode::Word::Exit(mir::End::Guard(g), _) => Some(g),
            _ => None,
        })
        .unwrap();
    guard.handlers[0].1 = usize::MAX;
    let mut output = vec![];
    assert_eq!(
        vm::run(&mut rat::gc::Heap::default(), &code, span, &mut output)
            .unwrap_err()
            .code,
        "E400"
    );
    assert!(output.is_empty());
}

#[test]
fn gc_vm_stress() {
    use rat::gc::Heap;
    let src = r#"class Box(data) {}
fn reader(){
    box=Box({"key":[40]})
    offset=2
    return () => box.data["key"][0]+offset
}
fn answer(){
    try {return [7]} finally {scratch=[1,2]}
}
fn main(){
    read=reader()
    for i in range(1200){
        unused=Box({"value":[i]})
    }
    println(read())
    println(answer())
    println([1,2]==[1,2])
    try {println(1/0)} except DivisionError as e {
        scratch=[0]
        println(e)
    }
}"#;
    let (m, s) = vm_module(src);
    let code = bytecode::assemble(m, s).unwrap();
    let mut baseline = vec![];
    for stress in [false, true] {
        let mut heap = if stress {
            Heap::stress()
        } else {
            Heap::default()
        };
        let mut out = vec![];
        vm::run(&mut heap, &code, s, &mut out).unwrap();
        let stats = heap.stats();
        assert_eq!(stats.live, 0);
        assert_eq!(stats.freed, stats.allocations);
        assert!(stats.allocations > 3600);
        if stress {
            assert_eq!(out, baseline);
            assert_eq!(stats.cycles, stats.allocations + 1);
            assert!(stats.peak < 32);
        } else {
            assert!(String::from_utf8_lossy(&out).starts_with("42\n[7]\ntrue\nDivisionError"));
            assert!(stats.cycles > 10);
            assert!(stats.peak <= 256);
            baseline = out;
        }
        println!("stress={stress} {stats:?}");
    }
}
#[test]
fn gc_vm_constant_and_result() {
    use rat::{
        gc::{Heap, Node},
        runtime::Value,
    };
    let (m, s) = vm_module("fn main(){return [true]}");
    let mut code = bytecode::assemble(m, s).unwrap();
    let mut heap = Heap::stress();
    let constant = heap.alloc(Node::List(vec![]));
    code[0].constants.push(Value::List(constant));
    let value = vm::run(&mut heap, &code, s, &mut vec![]).unwrap();
    let result = value.handle().unwrap();
    assert_eq!(heap.stats().live, 2);
    assert!(matches!(heap.get(result),Some(Node::List(v)) if v==&[Value::Bool(true)]));
    assert!(heap.get(constant).is_some());
    assert_eq!(heap.collect([]).unwrap().live, 0);
}
#[test]
fn gc_vm_error_chain() {
    use rat::gc::{Heap, Node};
    let (m, s) = vm_module("fn main(){try{println(1/0)}finally{x=[1]\nprintln(x[2])}}");
    let code = bytecode::assemble(m, s).unwrap();
    let mut heap = Heap::stress();
    let err = vm::run(&mut heap, &code, s, &mut vec![]).unwrap_err();
    assert_eq!(heap.stats().live, 2);
    let cause = err.cause.as_ref().unwrap();
    for e in [&err, cause] {
        assert!(matches!(heap.get(e.payload.unwrap()),Some(Node::Error(text)) if text==e.message));
    }
    assert_eq!(heap.collect([]).unwrap().live, 0);
}

#[test]
fn gc_reject_stale_constant_before_output() {
    use rat::{
        gc::{Heap, Node},
        runtime::Value,
    };
    let (m, s) = vm_module("fn main(){println(123)}");
    let mut code = bytecode::assemble(m, s).unwrap();
    let mut heap = Heap::default();
    let stale = heap.alloc(Node::List(vec![]));
    heap.collect([]).unwrap();
    code[0].constants.push(Value::List(stale));
    let mut out = vec![];
    let err = vm::run(&mut heap, &code, s, &mut out).unwrap_err();
    assert_eq!(err.code, "E401");
    assert!(out.is_empty());
}

#[test]
fn tasks_gc_isolation() {
    let (m, s) = vm_module(
        r#"
 async fn grow(xs){
     xs.push(9)
     for i in range(300){trash=[i]}
     return xs
 }
 fn main(){
     a=[1,2]
     t=grow(a)
     a.push(3)
     for i in range(40){junk=[i]}
     println(await t)
     println(a)
     k=3
     println(a.parallel().map(n=>n*k))
 }"#,
    );
    let code = bytecode::assemble(m, s).unwrap();
    let mut heap = rat::gc::Heap::stress();
    let mut bytes = vec![];
    vm::run(&mut heap, &code, s, &mut bytes).unwrap();
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        "[1, 2, 9]\n[1, 2, 3]\n[3, 6, 9]\n"
    );
    let stats = heap.stats();
    assert!(stats.cycles > 30);
    assert_eq!(stats.allocations, stats.freed);
    assert_eq!(stats.live, 0);
}

#[test]
fn tasks_reject_mutable_captures() {
    for src in [
        "fn main(){total=0\nxs=[1,2].parallel().map(x=>{total+=x\nreturn total})}",
        "fn main(){xs=[]\nf=()=>{xs.push(1)\nreturn 1}\nt=parallel f()}",
        "fn main(){xs=[0]\nys=[1].parallel().map(x=>{xs[0]=x\nreturn x})}",
    ] {
        assert_eq!(check_types(src).unwrap_err().code, "E211")
    }
    for src in [
        "fn main(){await 1}",
        "fn main(){parallel 3}",
        "fn main(){println(sleep(1))}",
    ] {
        assert_eq!(check_types(src).unwrap_err().code, "E210")
    }
}

#[test]
fn tasks_errors_and_gc() {
    let (m, s) = vm_module(
        "async fn fail(){tmp=[1]\nreturn 1/0}\nfn main(){job=fail()\nprintln(await job)}",
    );
    let code = bytecode::assemble(m, s).unwrap();
    let mut heap = rat::gc::Heap::stress();
    let err = vm::run(&mut heap, &code, s, &mut vec![]).unwrap_err();
    assert_eq!(err.code, "E300");
    assert!(err
        .trace
        .iter()
        .any(|e| matches!(e,diagnostic::Trace::Task(a,b) if a.start<b.start)));
    assert_eq!(heap.stats().live, 1);
    heap.collect(vec![]).unwrap();
    assert_eq!(heap.stats().live, 0);
}

#[test]
fn vm_ratato_stack_unwind() {
    let (m, s) = vm_module(
        r#"
fn primitive(x) = x + 1
fn down(n) {
    try {
        if n == 0 {return 1//n}
        return down(n-1)
    } finally {println n}
}
fn main() {
    try {println down(2)} except Error {println primitive(9)}
}"#,
    );
    let code = bytecode::assemble(m, s).unwrap();
    let mut out = vec![];
    vm::run(&mut rat::gc::Heap::default(), &code, s, &mut out).unwrap();
    assert_eq!(out, b"0\n1\n2\n10\n");
}

#[test]
fn vm_ratato_stack_limit() {
    let (m, s) =
        vm_module("fn down(n){if n==0{return 0}\nreturn down(n-1)}\nfn main(){println down(1024)}");
    let code = bytecode::assemble(m, s).unwrap();
    let err = vm::run(&mut rat::gc::Heap::default(), &code, s, &mut vec![]).unwrap_err();
    assert_eq!(err.code, "E302");
}
