//! The start-up facts of a parsed unit (spec/ast.md §25.7, WP-5687):
//! `ParsedUnit::into_static_init_facts` against the option that records the
//! same facts during the parse, its order against the one in the emitted
//! IR, and its refusals.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_abi::mangle::{AnonIds, mangle_decl};
use kiln_abi::startup::check_start_order;
use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::ids::DeclId;
use kiln_ast::static_init::{StaticDestruction, StaticInit};
use kiln_diag::{DiagId, Level};
use kiln_driver::front_end::{
    DiagRecord, FrontEndOptions, ParsedUnit, STATIC_INIT_FACTS_VERSION, StartEmission, StartPhase,
    StartupRefusal, StaticInitFacts, VariableStartup, run_front_end, run_front_end_unit,
};
use kiln_driver::{DesignatorOptions, designator_lookup};
use kiln_sema::stack_guard::{RED_ZONE, StackGuard};

fn kiln() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// The answer and the refusal can leave the front end's thread.
#[test]
fn the_answer_is_send() {
    fn assert_send<T: Send + 'static>() {}
    assert_send::<StaticInitFacts>();
    assert_send::<StartupRefusal>();
}

/// The program next to the two `compile_fail` examples of
/// `into_static_init_facts`: everything is read before the call, and the
/// answer leaves the closure.
#[test]
fn reads_before_the_call_compile() {
    let s = scratch::scratch("startup-reads");
    let main = write(&s, "main.cpp", "int f(); int a = f();\n");
    let r = run_front_end_unit("kiln++", &cl(&[], &main), FrontEndOptions::default(), |unit| {
        let view = unit.front_end();
        let declarations: Vec<DeclId> = view.ast.decls.ids().collect();
        let facts = unit.into_static_init_facts();
        (facts, declarations)
    });
    let (facts, declarations) = r.unwrap().value.unwrap();
    let facts = facts.unwrap();
    assert_eq!(facts.version, STATIC_INIT_FACTS_VERSION);
    assert_eq!((facts.variables.len(), facts.start_order.len()), (1, 1));
    assert!(declarations.contains(&facts.variables[0].decl));
}

fn write(dir: &Path, name: &str, bytes: &str) -> String {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p.to_str().unwrap().to_owned()
}

fn cl(extra: &[&str], main: &str) -> Vec<String> {
    let mut cl = vec!["-fsyntax-only".to_owned(), "-w".to_owned()];
    cl.extend(extra.iter().map(|&a| a.to_owned()));
    cl.push(main.to_owned());
    cl
}

/// What the tests look at of one unit.
#[derive(Debug, PartialEq)]
struct Seen {
    answer: Result<StaticInitFacts, StartupRefusal>,
    /// The symbol of every variable in `start_order`, with its entry.
    order: Vec<(String, StartPhase, StartEmission)>,
}

/// Takes the unit apart: checks what holds for every answer (spec/ast.md
/// §25.7) and returns it.
fn seen(unit: ParsedUnit<'_, '_>) -> Seen {
    /// What is known of a declaration before the call.
    struct Before {
        var: bool,
        local: bool,
        symbol: String,
    }
    let before: BTreeMap<DeclId, Before> = {
        let ast = unit.front_end().ast;
        let mut anon = AnonIds::default();
        let of = |d: DeclId| {
            let kind = ast.decls.get(d).kind();
            let var = matches!(kind, DeclKind::Var | DeclKind::VarTemplateSpecialization)
                && !ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX);
            let local = ast.is_function_local(d);
            let symbol = if var && !local { mangle_decl(ast, &mut anon, d) } else { String::new() };
            (d, Before { var, local, symbol })
        };
        ast.decls.ids().map(of).collect()
    };
    let answer = unit.into_static_init_facts();
    let mut order = Vec::new();
    if let Ok(facts) = &answer {
        for v in &facts.variables {
            // `None`: the call created it.
            assert!(before.get(&v.decl).is_some_and(|b| b.var), "{:?} was no variable", v.decl);
        }
        assert!(facts.variables.windows(2).all(|w| w[0].decl < w[1].decl));
        for e in &facts.start_order {
            assert!(facts.variables.iter().any(|v| v.decl == e.decl), "{e:?} has no row");
            let b = &before[&e.decl];
            assert!(!b.local, "{e:?} is a local of a function");
            order.push((b.symbol.clone(), e.phase, e.emission));
        }
    }
    Seen { answer, order }
}

/// The unit of command line `cl`, with the option as given.
fn ask(cl: &[String], option: bool) -> Seen {
    let mut o = FrontEndOptions::default();
    o.static_init_facts = option;
    o.call_on_cut_short = true;
    run_front_end_unit("kiln++", cl, o, seen).unwrap().value.unwrap()
}

/// Whether the call's answer `call` keeps the contract against the
/// option's (spec/ast.md §25.7): every field equal but the mark `late`,
/// whose set is a superset. The rows only the call marks, else what is
/// wrong.
fn agree(call: &Seen, option: &Seen) -> Result<Vec<DeclId>, String> {
    let (Ok(c), Ok(o)) = (&call.answer, &option.answer) else {
        return if call == option { Ok(Vec::new()) } else { Err("another refusal".to_owned()) };
    };
    let mut marked = o.clone();
    let mut more = Vec::new();
    for (row, by_call) in marked.variables.iter_mut().zip(&c.variables) {
        if row.late && !by_call.late {
            return Err(format!("{:?} is marked by the option alone", row.decl));
        }
        if by_call.late && by_call.init != StaticInit::Constant {
            return Err(format!("{:?} is marked and not constant", row.decl));
        }
        if by_call.late && !row.late {
            more.push(row.decl);
        }
        row.late = by_call.late;
    }
    if marked == *c && call.order == option.order {
        Ok(more)
    } else {
        Err("a field other than `late` differs".to_owned())
    }
}

/// The call's answer for `cl`, checked against the option's.
fn ask_both(cl: &[String]) -> Seen {
    let off = ask(cl, false);
    let on = ask(cl, true);
    if let Err(e) = agree(&off, &on) {
        panic!("{cl:?}: {e}\n call   {off:?}\n option {on:?}");
    }
    off
}

/// `src`'s answer, the call's checked against the option's, and its IR.
fn unit_and_ir(name: &str, src: &str, extra: &[&str]) -> (Seen, String) {
    let s = scratch::scratch(name);
    let main = write(&s, "main.cpp", src);
    file_and_ir(&s, &main, extra)
}

/// [`unit_and_ir`] of the file `main`, with `s` for its output.
fn file_and_ir(s: &Path, main: &str, extra: &[&str]) -> (Seen, String) {
    let off = ask_both(&cl(extra, main));
    let out = s.join("out.ll");
    // In a debug build the option also turns on code generation's own check
    // of the order.
    let o = Command::new(kiln())
        .args(["-w", "-S", "-emit-llvm", "-fkiln-static-init-facts"])
        .args(extra)
        .arg(main)
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    (off, std::fs::read_to_string(out).unwrap())
}

/// The variables the start-up functions of `ir` initialize, in the order
/// the program runs them: `llvm.global_ctors` by priority, each function
/// followed into the initialization functions it calls. Read from the text
/// alone. In the tests a variable's function ends with the store to it, or
/// with the call of its constructor.
fn emitted_order(ir: &str) -> Vec<String> {
    let mut bodies: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut lines = ir.lines();
    while let Some(l) = lines.next() {
        if let Some(rest) = l.strip_prefix("define ") {
            let name = rest.split_once('@').unwrap().1.split('(').next().unwrap();
            bodies.insert(name, lines.by_ref().take_while(|l| *l != "}").collect());
        }
    }
    let Some(ctors) = ir.lines().find(|l| l.starts_with("@llvm.global_ctors")) else {
        return Vec::new();
    };
    let mut entries: Vec<(u32, &str)> = ctors
        .split("{ i32 ")
        .skip(1)
        .map(|e| {
            let (p, rest) = e.split_once(", ptr @").unwrap();
            (p.parse().unwrap(), rest.split([',', ' ']).next().unwrap())
        })
        .collect();
    entries.sort_by_key(|e| e.0);
    let mut out = Vec::new();
    for (_, f) in entries {
        started_by(f, &bodies, &mut out);
    }
    out
}

fn started_by(f: &str, bodies: &BTreeMap<&str, Vec<&str>>, out: &mut Vec<String>) {
    let mut last = None;
    for l in &bodies[f] {
        let call = l.split_once("call void @").map(|(_, c)| c);
        let to = match call {
            Some(c) if c.starts_with("__cxx_global_var_init") => {
                started_by(c.split('(').next().unwrap(), bodies, out);
                continue;
            }
            Some(c) if c.contains("C1E") => c.split_once(" @"),
            Some(_) => None,
            None => l.split_once("store ").and_then(|(_, s)| s.split_once("ptr @")),
        };
        let var = to.map(|(_, to)| to.split([',', ' ', ')']).next().unwrap());
        last = var.filter(|v| !v.starts_with("_ZGV")).or(last);
    }
    out.extend(last.map(str::to_owned));
}

fn symbols(seen: &Seen) -> Vec<&str> {
    seen.order.iter().map(|(s, ..)| s.as_str()).collect()
}

/// Two programs that differ in the name of one namespace, which decides
/// whether a rejected candidate instantiates `K<int>` first. `z` is the
/// line that instantiates it otherwise.
fn pair(space: &str, z: bool) -> String {
    format!(
        "inline int n = 7;\n\
         template <class T> struct St {{ static int v; }};\n\
         template <class T> int St<T>::v = (n = sizeof(T) == 4 ? 7 : 50);\n\
         template <class T> struct K {{ char c[&St<T>::v ? 1 : 2]; }};\n\
         int touch(...);\n\
         namespace acme {{ int touch(const K<int>&); }}\n\
         namespace {space} {{ struct E {{ int v; }}; }}\n\
         static_assert(sizeof(touch({space}::E{{}})) == 4);\n\
         int *b = &St<long>::v;\n\
         int *a = &St<int>::v;\n\
         {}int main() {{ return n; }}\n",
        if z { "int z = sizeof(K<int>);\n" } else { "" }
    )
}

/// The order of the pair's instantiations differs with the namespace's
/// name alone, and each list is the order of the emitted code.
#[test]
fn a_renamed_namespace_reorders_the_start() {
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for z in [true, false] {
            let [before, after] = ["legacy", "acme"].map(|space| {
                let (seen, ir) = unit_and_ir("startup-pair", &pair(space, z), &[level]);
                assert_eq!(symbols(&seen), emitted_order(&ir), "{space} {z}");
                seen
            });
            assert_eq!(before.order.len(), 2);
            assert!(before.order.iter().all(|e| e.1 == StartPhase::Unordered));
            let mut turned = after.order.clone();
            turned.reverse();
            assert_eq!(before.order, turned, "z: {z}");
        }
    }
}

/// The file of a program that uses a header, `dep/d.h`, and names its own
/// type in `own/a.h`, in namespace `space`. With the header's `legacy` a
/// call finds the header's `touch` as a candidate, which is rejected, and
/// `K<int>` is instantiated before `St<long>::v`; `both`: the program also
/// uses `St<long>::v`.
fn image(dir: &Path, space: &str, candidate: &str, both: bool) -> String {
    for d in ["dep", "own"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    let header = "inline int n = 7;\n\
                  template <class T> struct St { static int v; };\n\
                  template <class T> int St<T>::v = (n = sizeof(T) == 4 ? 7 : 50);\n\
                  template <class T> struct K { char c[&St<T>::v ? 1 : 2]; };\n\
                  template <class T, class U> struct with { using type = U; };\n\
                  int touch(...);\n";
    write(dir, "dep/d.h", &format!("{header}namespace legacy {{ {candidate} }}\n"));
    write(dir, "own/a.h", &format!("namespace {space} {{ struct Info {{ int v; }}; }}\n"));
    let main = format!(
        "#include \"../dep/d.h\"\n#include \"a.h\"\n\
         static_assert(sizeof(touch({space}::Info{{}})) == 4, \"\");\n\
         {}int *a = &St<int>::v; int z = sizeof(K<int>);\n\
         int main() {{ return n; }}\n",
        if both { "int *b = &St<long>::v; " } else { "" }
    );
    write(dir, "own/a.cpp", &main)
}

/// The same program with its type in another namespace starts in another
/// order: the list says so, `llvm.global_ctors` follows it and the program
/// returns another value. The rejected candidate is a function whose
/// parameter needs the class complete, or a template whose default
/// argument does. With one variable to start there is nothing to pass, so
/// the lists are the same and do not show the moved instantiation.
#[test]
fn a_rejected_candidate_moves_the_start() {
    let plain = "int touch(const K<int> &);";
    let template = "template <class T, int = sizeof(K<typename with<T, int>::type>)> \
                    typename T::none touch(const T &);";
    let dir = scratch::scratch("startup-images");
    let entry = |t: &str| (format!("_ZN2StI{t}E1vE"), StartPhase::Unordered, StartEmission::Always);
    let (int, long) = (entry("i"), entry("l"));
    for (form, candidate) in [("plain", plain), ("template", template)] {
        for (space, both, want, returns) in [
            ("legacy", true, vec![int.clone(), long.clone()], 50),
            ("acme", true, vec![long.clone(), int.clone()], 7),
            ("legacy", false, vec![int.clone()], 7),
            ("acme", false, vec![int.clone()], 7),
        ] {
            let main = image(&dir, space, candidate, both);
            for std in ["-std=c++17", "-std=c++23"] {
                for level in ["-fclang-compat=22", "-fclang-compat=19"] {
                    let case = format!("{form} {space} both={both} {std} {level}");
                    let (seen, ir) = file_and_ir(&dir, &main, &[std, level]);
                    assert_eq!(seen.order, want, "{case}");
                    assert_eq!(symbols(&seen), emitted_order(&ir), "{case}");
                    let exe = dir.join("a.out");
                    let mut c = Command::new(kiln());
                    let o = c.args(["-w", std, level, &main, "-o"]).arg(&exe).output().unwrap();
                    assert!(o.status.success(), "{case}: {}", String::from_utf8_lossy(&o.stderr));
                    let status = Command::new(&exe).status().unwrap();
                    assert_eq!(status.code(), Some(returns), "{case}");
                }
            }
        }
    }
}

/// Every group that starts with the program, against the emitted order:
/// priorities before and after the unordered ones, equal priorities, a
/// variable of a namespace, of a class, of a template, an inline one.
#[test]
fn the_order_is_the_emitted_one() {
    let src = "int f(int); struct P { P(int); };\n\
               int u1 = f(1);\n\
               P p2 __attribute__((init_priority(200))) (2);\n\
               P last __attribute__((init_priority(65535))) (3);\n\
               P p1 __attribute__((init_priority(101))) (4);\n\
               P p2b __attribute__((init_priority(200))) (5);\n\
               inline int in = f(6);\n\
               namespace n { int u2 = f(7); namespace { int u3 = f(8); } }\n\
               template <class T> int vt = f(sizeof(T));\n\
               template <class T> struct C { static int m; };\n\
               template <class T> int C<T>::m = f(9);\n\
               struct D { static int s; }; int D::s = f(10);\n\
               template int C<long>::m;\n\
               int use() { return vt<char> + C<int>::m + n::u3; }\n\
               int u4 = f(11);\n";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let (seen, ir) = unit_and_ir("startup-order", src, &[level]);
        let emitted = emitted_order(&ir);
        assert_eq!(symbols(&seen), emitted);
        assert_eq!(emitted.len(), 13, "{emitted:?}");
        let phase = |s: &str| seen.order.iter().find(|e| e.0 == s).unwrap().1;
        assert_eq!(phase("p1"), StartPhase::Prioritized(101));
        assert_eq!(phase("last"), StartPhase::Prioritized(65535));
        // An inline variable, and beside it an implicit instantiation.
        assert_eq!(phase("in"), StartPhase::Unordered);
        assert_eq!(phase("_ZN1CIiE1mE"), StartPhase::Unordered);
        assert_eq!(phase("_ZN1n2u2E"), StartPhase::Ordered);
        assert_eq!(emitted[..3], ["p1", "p2", "p2b"]);
    }
}

/// `thread_local` variables are in a group of their own, after the rest.
#[test]
fn thread_locals_start_with_a_thread() {
    let src = "int f(int);\n\
               thread_local int t1 = f(1);\n\
               int u = f(2);\n\
               thread_local int t2 = f(3);\n\
               thread_local int constant = 4;\n\
               int use() { return t1 + t2 + constant; }\n";
    let (seen, _) = unit_and_ir("startup-tls", src, &[]);
    let always = |s: &str, p| (s.to_owned(), p, StartEmission::Always);
    let want = [
        always("u", StartPhase::Ordered),
        always("t1", StartPhase::PerThread),
        always("t2", StartPhase::PerThread),
    ];
    assert_eq!(seen.order, want);
}

/// An unused inline variable without side effects may be dropped: the
/// entry says so and does not guess, and the unit's code decides.
#[test]
fn a_discardable_variable_is_marked() {
    let src = |used: bool| {
        format!(
            "extern int e; inline int i = e; inline int j = (e = 1);\n{}",
            if used { "int use() { return i; }\n" } else { "" }
        )
    };
    let entry = |s: &str, e| (s.to_owned(), StartPhase::Unordered, e);
    let want = [entry("i", StartEmission::IfUsed), entry("j", StartEmission::Always)];
    let (unused, ir) = unit_and_ir("startup-unused", &src(false), &[]);
    assert_eq!(unused.order, want);
    assert_eq!(emitted_order(&ir), ["j"]);
    let (used, ir) = unit_and_ir("startup-used", &src(true), &[]);
    assert_eq!(used.order, want);
    assert_eq!(emitted_order(&ir), ["i", "j"]);
}

/// A `static` local has a row and never a place in the order; a variable
/// that needs no code has a row only; one with only a destructor to
/// register needs code, unless the command line registers none.
#[test]
fn rows_without_a_place() {
    let src = "int f(); struct S { ~S(); };\n\
               int c = 1; S s;\n\
               int g() { static int l = f(); static S d; static int k = 2; return l + k; }\n\
               inline int h() { static int m = f(); return m; }\n\
               int use() { return h(); }\n";
    let (seen, _) = unit_and_ir("startup-rows", src, &[]);
    let facts = seen.answer.as_ref().unwrap();
    let rows: Vec<_> = facts.variables.iter().map(|v| (v.init, v.destruction)).collect();
    let trivial = Some(StaticDestruction::Trivial);
    let registered = Some(StaticDestruction::Registered);
    let want = [
        (StaticInit::Constant, trivial),
        (StaticInit::Constant, registered),
        (StaticInit::Dynamic, trivial),
        (StaticInit::Constant, registered),
        (StaticInit::Constant, trivial),
        (StaticInit::Dynamic, trivial),
    ];
    assert_eq!(rows, want);
    // Initialized by a constant, listed for its destructor.
    let entry = ("s".to_owned(), StartPhase::Ordered, StartEmission::Always);
    assert_eq!(seen.order, [entry]);
    let (none, _) = unit_and_ir("startup-rows", src, &["-fno-c++-static-destructors"]);
    assert!(none.order.is_empty(), "{:?}", none.order);
}

/// The two marks. Each `m` is instantiated at the end of the unit and is
/// constant there. The initializer of `X<int>::m` calls a function defined
/// after its first use, where g++ decides it and starts it dynamically: the
/// option marks it and so does the call. That of `Y<int>::m` can reach
/// nothing later: the option, which saw the first use, does not mark it;
/// the call did not see it and does. A variable decided at its declaration
/// is marked by neither.
const LATE: &str = "constexpr int f();\n\
     template <class T> struct X { static int m; };\n\
     template <class T> int X<T>::m = f();\n\
     template <class T> struct Y { static int m; };\n\
     template <class T> int Y<T>::m = 5;\n\
     int x = X<int>::m + Y<int>::m;\n\
     constexpr int f() { return 7; }\n\
     int early = f();\n\
     int main() { return x; }\n";

#[test]
fn the_call_marks_what_the_option_marks_and_more() {
    let s = scratch::scratch("startup-late");
    let main = write(&s, "main.cpp", LATE);
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let line = cl(&["-std=c++20", level], &main);
        let rows = |option| {
            let mut o = FrontEndOptions::default();
            o.static_init_facts = option;
            let r = run_front_end_unit("kiln++", &line, o, |unit| {
                let names: BTreeMap<DeclId, String> = {
                    let ast = unit.front_end().ast;
                    let mut anon = AnonIds::default();
                    let vars = ast.decls.ids().filter(|&d| ast.decls.var(d).is_some());
                    vars.map(|d| (d, mangle_decl(ast, &mut anon, d))).collect()
                };
                let facts = unit.into_static_init_facts().unwrap();
                let row = |v: &VariableStartup| (names[&v.decl].clone(), (v.init, v.late));
                facts.variables.iter().map(row).collect::<BTreeMap<_, _>>()
            });
            r.unwrap().value.unwrap()
        };
        let want = |y| {
            [
                ("_ZN1XIiE1mE", (StaticInit::Constant, true)),
                ("_ZN1YIiE1mE", (StaticInit::Constant, y)),
                ("early", (StaticInit::Constant, false)),
                ("x", (StaticInit::Dynamic, false)),
            ]
            .map(|(n, r)| (n.to_owned(), r))
            .into()
        };
        assert_eq!(rows(true), want(false), "{level}: the option");
        assert_eq!(rows(false), want(true), "{level}: the call");
        let (call, option) = (ask(&line, false), ask(&line, true));
        assert_eq!(agree(&call, &option).unwrap().len(), 1, "{level}");
        // The other way round it is no superset.
        assert!(agree(&option, &call).unwrap_err().contains("the option alone"));
    }
}

/// The variables an ordinary parse notes as decided at the end of the unit
/// keep no query session from being made: it is a snapshot of the finished
/// unit, written and read back.
#[test]
fn late_variables_keep_the_queries() {
    let s = scratch::scratch("startup-late-queries");
    let main = write(&s, "main.cpp", LATE);
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let line = cl(&["-std=c++20", level], &main);
        for option in [false, true] {
            let mut o = FrontEndOptions::default();
            o.static_init_facts = option;
            let r = run_front_end_unit("kiln++", &line, o, |unit| {
                let found = {
                    let view = unit.front_end();
                    designator_lookup(&view, "::early", DesignatorOptions::default())
                        .map(|d| d.len())
                };
                let marks = unit.into_static_init_facts().unwrap();
                (found, marks.variables.iter().filter(|v| v.late).count())
            });
            let (found, marks) = r.unwrap().value.unwrap();
            assert_eq!(found, Ok(1), "{level}, option {option}");
            assert_eq!(marks, if option { 1 } else { 2 }, "{level}, option {option}");
        }
    }
}

/// Nor a precompiled header from carrying its snapshot, which the unit that
/// includes it restores.
#[test]
fn late_variables_keep_the_snapshot() {
    let s = scratch::scratch("startup-late-pch");
    let header = LATE.replace("int main() { return x; }\n", "");
    let header = write(&s, "h.h", &header);
    let main = write(&s, "main.cpp", "int main() { return x; }\n");
    let pch = s.join("h.pch").to_str().unwrap().to_owned();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for option in [&[][..], &["-fkiln-static-init-facts"][..]] {
            let run = |args: &[&str]| {
                let mut c = Command::new(kiln());
                let o = c.args(["-v", "-std=c++20", level]).args(option).args(args);
                let o = o.output().unwrap();
                let err = String::from_utf8_lossy(&o.stderr).into_owned();
                assert!(o.status.success(), "{level} {option:?}: {err}");
                err
            };
            let err = run(&["-x", "c++-header", "-emit-pch", &header, "-o", &pch]);
            assert!(err.contains("snapshot written"), "{level} {option:?}: {err}");
            let err = run(&["-fsyntax-only", "-include-pch", &pch, &main]);
            assert!(err.contains("restoring it"), "{level} {option:?}: {err}");
        }
    }
}

/// An importable module unit runs its unordered variables before its own
/// initializer, which holds every priority; its importer's list has the
/// importer's variables and the discardable ones of the module, not those
/// the module's object file defines. The importer replays the module file
/// or reads its declaration image.
#[test]
fn a_module_unit_and_its_importer() {
    let image = ["-fkiln-bmi-image", "-fkiln-bmi-kind=2"];
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        module_unit_and_importer(&["-std=c++20", level], false);
        module_unit_and_importer(&[&["-std=c++20", level], &image[..]].concat(), true);
    }
}

/// [`a_module_unit_and_its_importer`] with `flags` on both sides; `image`:
/// the importer has to build the module's declarations from its image, in
/// the executable and in the library.
fn module_unit_and_importer(flags: &[&str], image: bool) {
    let s = scratch::scratch("startup-module");
    let interface = "export module m;\n\
                     export struct P { P(int); };\n\
                     P ordered(1);\n\
                     P priority __attribute__((init_priority(200))) (2);\n\
                     export inline P in(3);\n";
    let interface = write(&s, "m.cppm", interface);
    let user = write(&s, "user.cpp", "import m;\nP own(4);\n");
    let pcm = s.join("m.pcm").to_str().unwrap().to_owned();
    let import = format!("-fmodule-file=m={pcm}");
    // Compiles to code, with the check of the order.
    let run = |args: &[&str]| {
        let mut c = Command::new(kiln());
        let o = c.args(["-w", "-v", "-fkiln-static-init-facts"]).args(flags).args(args);
        let o = o.output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{flags:?}: {err}");
        err
    };
    run(&["--precompile", &interface, "-o", &pcm]);
    let object = s.join("out.ll").to_str().unwrap().to_owned();
    run(&["-S", "-emit-llvm", &interface, "-o", &object]);
    let err = run(&["-S", "-emit-llvm", &import, &user, "-o", &object]);
    let from_image = err.contains("imported 'm' from its declaration image");
    assert_eq!(from_image, image, "{flags:?}: {err}");
    let line = cl(&[flags, &[&import]].concat(), &user);
    let from_image = run_front_end("kiln++", &line, FrontEndOptions::default(), |view| {
        view.pp.image_imports().iter().any(|i| i.key == "m" && i.replayed.is_none())
    });
    assert_eq!(from_image.unwrap().value, Some(image), "{flags:?}");
    let order = |extra: &[&str], main: &str| {
        let extra = [flags, extra].concat();
        let off = ask_both(&cl(&extra, main));
        let short = |(s, p, e): (String, _, _)| {
            let known = ["ordered", "priority", "in", "own"];
            (known.into_iter().find(|k| s.ends_with(k)).expect("a name"), p, e)
        };
        off.order.into_iter().map(short).collect::<Vec<_>>()
    };
    let always = |s, p| (s, p, StartEmission::Always);
    let interface = order(&[], &interface);
    let want = [
        always("in", StartPhase::Unordered),
        always("priority", StartPhase::Prioritized(200)),
        always("ordered", StartPhase::Ordered),
    ];
    assert_eq!(interface, want, "{flags:?}");
    let want = [always("in", StartPhase::Unordered), always("own", StartPhase::Ordered)];
    assert_eq!(order(&[&import], &user), want, "{flags:?}");
}

/// Every refusal the entry can reach, each with its reason and none with
/// an empty list; and a unit without variables, which is an empty list.
#[test]
fn a_unit_that_cannot_answer_says_why() {
    let s = scratch::scratch("startup-refusals");
    let refused = |name: &str, src: &str, extra: &[&str]| {
        let main = write(&s, name, src);
        let line = cl(extra, &main);
        let r = ask(&line, false).answer.unwrap_err();
        assert_eq!(ask(&line, true).answer, Err(r), "{name} with the option on");
        assert!(!r.to_string().is_empty());
        r
    };
    let dynamic = "int f(); int a = f();\n";
    assert_eq!(refused("c.c", "int a = 1;\n", &["-x", "c"]), StartupRefusal::NotCxx);
    let undeclared = "int f(); int a = f();\nint b = undeclared;\n";
    assert_eq!(refused("error.cpp", undeclared, &[]), StartupRefusal::Errors);
    let fatal = "#include \"no-such-file.h\"\nint a = 1;\n";
    assert_eq!(refused("fatal.cpp", fatal, &[]), StartupRefusal::CutShort);
    // A warning made an error is one: the unit does not compile.
    let warned = write(&s, "werror.cpp", "#warning here\nint f(); int a = f();\n");
    let line = |flag: &str| ["-fsyntax-only", flag, &warned].map(str::to_owned);
    assert_eq!(ask(&line("-Werror"), false).answer, Err(StartupRefusal::Errors));
    assert_eq!(ask(&line("-Wno-error"), false).order.len(), 1);
    let main = write(&s, "none.cpp", "int f();\n");
    let none = ask(&cl(&[], &main), false).answer.unwrap();
    assert!(none.variables.is_empty() && none.start_order.is_empty());
    let main = write(&s, "warning.cpp", dynamic);
    assert_eq!(ask(&cl(&[], &main), false).order.len(), 1);
}

/// Takes the call with too little native stack left for an evaluation.
fn call_near_the_stack_s_end(unit: ParsedUnit<'_, '_>) -> Result<StaticInitFacts, StartupRefusal> {
    let frame = std::hint::black_box([0u8; 16 << 10]);
    let left = StackGuard::current().remaining().expect("the thread has a guard");
    let r = if left < RED_ZONE {
        unit.into_static_init_facts()
    } else {
        call_near_the_stack_s_end(unit)
    };
    std::hint::black_box(&frame);
    r
}

/// The diagnostics are read after the call from the report, which owns
/// them: those of the parse, unchanged, and after them the one the call can
/// give. The unit was read to its end all the same.
#[test]
fn the_report_holds_the_diagnostics_after_the_call() {
    let s = scratch::scratch("startup-diagnostics");
    let main = write(&s, "main.cpp", "#warning parsed\nint a = 1;\n");
    let line = ["-fsyntax-only", "-fkiln-stack-size=8M", &main].map(str::to_owned);
    let ids = |r: &[DiagRecord]| r.iter().map(|d| (d.id, d.level)).collect::<Vec<_>>();
    let parse = run_front_end("kiln++", &line, FrontEndOptions::default(), |_| ()).unwrap();
    assert_eq!((parse.diagnostics.len(), parse.errors, parse.warnings), (1, 0, 1));

    let call = |unit: ParsedUnit<'_, '_>| unit.into_static_init_facts();
    let r = run_front_end_unit("kiln++", &line, FrontEndOptions::default(), call).unwrap();
    assert_eq!(r.diagnostics, parse.diagnostics);
    assert_eq!(r.value.unwrap().unwrap().variables.len(), 1);

    let deep = |option| {
        let mut o = FrontEndOptions::default();
        o.static_init_facts = option;
        run_front_end_unit("kiln++", &line, o, call_near_the_stack_s_end).unwrap()
    };
    let r = deep(false);
    assert_eq!(r.diagnostics[..1], parse.diagnostics);
    let exhausted = (Some(DiagId::sema_stack_exhausted), Level::Fatal);
    assert_eq!(ids(&r.diagnostics[1..]), [exhausted]);
    assert_eq!((r.errors, r.fatal), (1, true));
    assert!(r.unit_end.is_complete());
    assert_eq!(r.into_value().unwrap(), Err(StartupRefusal::Errors));
    // Recorded during the parse, the facts need no evaluation.
    let r = deep(true);
    assert_eq!(r.diagnostics, parse.diagnostics);
    assert_eq!(r.value.unwrap().unwrap().variables.len(), 1);
}

/// A planted difference in each part of an entry is found by the check
/// code generation runs on its own order (spec/ast.md §25.6).
#[test]
fn a_planted_difference_is_found() {
    let s = scratch::scratch("startup-planted");
    let src = "int f(int); int a = f(1); int b = f(2); inline int i = f(3);\n\
               thread_local int t = f(4), u = f(5);\n";
    let main = write(&s, "main.cpp", src);
    let mut o = FrontEndOptions::default();
    o.static_init_facts = true;
    let line = cl(&[], &main);
    // Read by the option during the parse, the tree can still be looked at
    // next to a list made of the same rows.
    let facts = ask(&line, true).answer.unwrap();
    run_front_end_unit("kiln++", &line, o, |unit| {
        let view = unit.front_end();
        let ast: &Ast = view.ast;
        let list = &facts.start_order;
        let good: Vec<_> = list.iter().map(|e| (e.phase, e.decl)).collect();
        let check = |emitted: &[(StartPhase, DeclId)]| {
            check_start_order(ast, list, emitted).map_err(|e| e.to_string())
        };
        assert_eq!(good.len(), 5);
        assert_eq!(check(&good), Ok(()));
        let fails = |emitted: &[(StartPhase, DeclId)], why: &str| {
            let e = check(emitted).unwrap_err();
            assert!(e.contains(why), "{e}");
        };
        let mut swapped = good.clone();
        swapped.swap(1, 2);
        fails(&swapped, "another place");
        let mut swapped = good.clone();
        swapped.swap(3, 4);
        fails(&swapped, "another place");
        fails(&good[1..], "not emitted");
        let mut moved = good.clone();
        moved[0].0 = StartPhase::Ordered;
        fails(&moved, "another group");
        let mut more = good.clone();
        more.push((StartPhase::Ordered, ast.tu));
        fails(&more, "not in the list");
    })
    .unwrap()
    .value
    .unwrap();
}

/// The `-std=` and `args:` flags of a corpus file's directives, or `None`
/// for a file this test cannot run alone (modules, other inputs).
fn flags(root: &Path, file: &Path, src: &str) -> Option<Vec<String>> {
    let test_dir = file.parent().unwrap().display().to_string();
    let mut std = "c++26".to_owned();
    let mut out = Vec::new();
    for l in src.lines() {
        if l.starts_with("//@ module:") || l.starts_with("//@ pch:") {
            return None;
        } else if let Some(s) = l.strip_prefix("//@ std:") {
            s.trim().clone_into(&mut std);
        } else if let Some(a) = l.strip_prefix("//@ args:") {
            for w in a.split_whitespace() {
                let w = w.replace("%{test_dir}", &test_dir);
                match w.strip_prefix("-I") {
                    Some(d) if !d.is_empty() && Path::new(d).is_relative() => {
                        out.push(format!("-I{}", root.join(d).display()));
                    }
                    _ => out.push(w),
                }
            }
        }
    }
    let unfit = |w: &String| {
        w.contains("%{")
            || w == "-c"
            || w == "-S"
            || w.starts_with("-emit")
            || w.starts_with("-fkiln-crash-for-testing")
    };
    if out.iter().any(unfit) {
        return None;
    }
    out.insert(0, format!("-std={std}"));
    Some(out)
}

fn cpp_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "Inputs") {
                cpp_files(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "cpp") {
            out.push(p);
        }
    }
}

/// The call and the option give the same answer but for marks that only
/// the call sets (`agree`), or the same refusal, on
/// the code generation corpus and the start-up chapters of the conformance
/// corpus; `KILN_STARTUP_CORPUS=all` takes the whole of the latter, and
/// `KILN_STARTUP_UNITS` names a file of more units, a command line each.
#[test]
fn the_call_answers_as_the_option_does() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let conformance = root.join("tests/conformance");
    let mut files = Vec::new();
    cpp_files(&root.join("tests/codegen"), &mut files);
    if std::env::var("KILN_STARTUP_CORPUS").as_deref() == Ok("all") {
        cpp_files(&conformance, &mut files);
    } else {
        for d in ["basic.start.dynamic", "basic.stc.thread", "dcl.struct.bind", "temp.explicit"] {
            cpp_files(&conformance.join(d), &mut files);
        }
    }
    files.sort();
    let mut lines: Vec<(String, Vec<String>)> = Vec::new();
    for f in &files {
        // A file that is no UTF-8 is a test of the lexer.
        let Ok(src) = std::fs::read_to_string(f) else { continue };
        let Some(fl) = flags(&root, f, &src) else { continue };
        let fl: Vec<&str> = fl.iter().map(String::as_str).collect();
        lines.push((f.display().to_string(), cl(&fl, f.to_str().unwrap())));
    }
    if let Some(units) = std::env::var_os("KILN_STARTUP_UNITS") {
        for l in std::fs::read_to_string(units).unwrap().lines() {
            lines.push((l.to_owned(), l.split_whitespace().map(str::to_owned).collect()));
        }
    }
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    let (answered, refused) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let marks = AtomicUsize::new(0);
    let work = || {
        while let Some((name, line)) = lines.get(next.fetch_add(1, Ordering::Relaxed)) {
            let run = |option| {
                let mut o = FrontEndOptions::default();
                o.static_init_facts = option;
                // A command line of the harness's that the entry refuses is
                // refused either way.
                run_front_end_unit("kiln++", line, o, seen)
                    .map(|r| r.value)
                    .map_err(|e| format!("{e:?}"))
            };
            let (off, on) = (run(false), run(true));
            match &off {
                Err(e) if e.contains("Panicked") => {
                    failures.lock().unwrap().push(format!("{name}: {e}"));
                }
                Ok(Some(s)) if s.answer.is_ok() => _ = answered.fetch_add(1, Ordering::Relaxed),
                _ => _ = refused.fetch_add(1, Ordering::Relaxed),
            }
            let same = match (&off, &on) {
                (Ok(Some(call)), Ok(Some(option))) => agree(call, option).map(|more| {
                    marks.fetch_add(more.len(), Ordering::Relaxed);
                }),
                _ if off == on => Ok(()),
                _ => Err("another outcome".to_owned()),
            };
            if let Err(e) = same {
                let text = format!("{name}: {e}\n call   {off:?}\n option {on:?}");
                failures.lock().unwrap().push(text);
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(work);
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{} differ:\n{}", failures.len(), failures.join("\n"));
    let (answered, refused) = (answered.into_inner(), refused.into_inner());
    let marks = marks.into_inner();
    println!("{answered} units answered, {refused} refused, {marks} rows only the call marks");
    assert!(answered >= 600, "only {answered} units answered");
}
