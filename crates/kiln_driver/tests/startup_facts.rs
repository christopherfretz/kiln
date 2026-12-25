//! The start-up facts of a parsed unit (spec/ast.md §25.7, WP-5687):
//! `ParsedUnit::static_init_facts` against the option that records the
//! same facts during the parse, its order against the one in the emitted
//! IR, and its refusals.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_abi::mangle::{AnonIds, mangle_decl};
use kiln_abi::startup::{Started, StaticDestructors, check_start_order};
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::ids::DeclId;
use kiln_ast::static_init::{StaticDestruction, StaticInit};
use kiln_diag::{DiagId, Level};
use kiln_driver::front_end::{
    DiagRecord, FrontEndOptions, ParsedUnit, STATIC_INIT_FACTS_VERSION, StartEmission, StartPhase,
    StartupRefusal, StaticInitFacts, VariableStartup, run_front_end, run_front_end_unit,
};
use kiln_driver::{DesignatorError, DesignatorOptions, designator_lookup};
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

/// Everything a closure can read of the unit after the call, against what
/// it read before: the tree with every declaration it had, the evaluator,
/// the diagnostics, a query session. The second call gives the same answer
/// and changes nothing. What the first adds is the facts, constants and
/// implicit members.
#[test]
fn the_unit_is_read_after_the_call() {
    let src = format!(
        "#warning parsed\n{LATE}struct M {{ ~M(); }}; struct H {{ M m; }}; inline H h;\n\
         constexpr int sq(int n) {{ return n * 7919; }} int late_value = sq(3);\n"
    );
    let s = scratch::scratch("startup-reads");
    let main = write(&s, "main.cpp", &src);
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for option in [false, true] {
            let mut o = FrontEndOptions::default();
            o.static_init_facts = option;
            let line = ["-fsyntax-only", "-std=c++20", level, &main].map(str::to_owned);
            let r = run_front_end_unit("kiln++", &line, o, |mut unit| {
                let read = |unit: &ParsedUnit<'_, '_>| {
                    let view = unit.front_end();
                    let found = designator_lookup(&view, "X<int>::m", DesignatorOptions::default());
                    let ids: Vec<_> =
                        view.ast.decls.ids().map(|d| (d, view.ast.decls.get(d).kind())).collect();
                    let counts = (view.diags.error_count(), view.diags.warning_count());
                    (ids, found.map(|d| d.len()), counts, view.ast.static_init_facts)
                };
                let consts = |unit: &ParsedUnit<'_, '_>| unit.front_end().ast.consts.len();
                let (before, had) = (read(&unit), consts(&unit));
                let facts = unit.static_init_facts().unwrap();
                let (after, has) = (read(&unit), consts(&unit));
                assert_eq!((&before.1, &after.1), (&Ok(1), &Ok(1)), "{level} {option}");
                assert_eq!((before.2, before.3), ((0, 1), option));
                assert_eq!((after.2, after.3), ((0, 1), true));
                assert_eq!(after.0[..before.0.len()], before.0);
                assert_eq!(option, has == had, "{level} {option}: {had} {has}");
                for v in &facts.variables {
                    let view = unit.front_end();
                    let row = view.ast.decls.var(v.decl).unwrap().spec.static_init_fact().unwrap();
                    assert_eq!((row.init, row.late), (v.init, v.late));
                }
                assert_eq!(unit.static_init_facts().as_ref(), Ok(&facts));
                assert_eq!((read(&unit), consts(&unit)), (after, has));
                facts
            });
            assert_eq!(r.unwrap().value.unwrap().version, STATIC_INIT_FACTS_VERSION);
        }
    }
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
fn seen(mut unit: ParsedUnit<'_, '_>) -> Seen {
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
    let answer = unit.static_init_facts();
    assert_eq!(unit.static_init_facts(), answer, "the second call");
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
    // The variable turns on the option and code generation's own check of
    // the order (spec/ast.md §25.6).
    let o = Command::new(kiln())
        .env("KILN_STATIC_INIT_FACTS", "1")
        .args(["-w", "-S", "-emit-llvm"])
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
/// the program runs them, without those that start with a thread
/// ([`emitted`]).
fn emitted_order(ir: &str) -> Vec<String> {
    let all = emitted(ir).into_iter();
    all.filter(|e| e.1 != StartPhase::PerThread).map(|e| e.0).collect()
}

/// Every variable with an initialization function in `ir`, and its group:
/// `llvm.global_ctors` by priority, each function followed into the
/// initialization functions it calls; then those no entry leads to, which
/// start with a thread. Read from the text alone. In the tests a variable's
/// function ends with the store to it, or with the call of its constructor.
fn emitted(ir: &str) -> Vec<(String, StartPhase)> {
    let mut bodies: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut functions = Vec::new();
    let mut lines = ir.lines();
    while let Some(l) = lines.next() {
        if let Some(rest) = l.strip_prefix("define ") {
            let name = rest.split_once('@').unwrap().1.split('(').next().unwrap();
            bodies.insert(name, lines.by_ref().take_while(|l| *l != "}").collect());
            functions.push(name);
        }
    }
    let ctors = ir.lines().find(|l| l.starts_with("@llvm.global_ctors")).unwrap_or_default();
    let mut entries: Vec<(u32, &str)> = ctors
        .split("{ i32 ")
        .skip(1)
        .map(|e| {
            let (p, rest) = e.split_once(", ptr @").unwrap();
            (p.parse().unwrap(), rest.split([',', ' ']).next().unwrap())
        })
        .collect();
    entries.sort_by_key(|e| e.0);
    let mut out: Vec<(String, StartPhase)> = Vec::new();
    for (priority, f) in entries {
        // An entry of its own for each unordered variable, one function for
        // each priority, one for the rest.
        let phase = if f.starts_with("__cxx_global_var_init") {
            StartPhase::Unordered
        } else if f.starts_with("_GLOBAL__I_") {
            StartPhase::Prioritized(priority)
        } else {
            StartPhase::Ordered
        };
        let mut started = Vec::new();
        started_by(f, &bodies, &mut started);
        out.extend(started.into_iter().map(|v| (v, phase)));
    }
    let mut rest = Vec::new();
    for f in functions.into_iter().filter(|f| f.starts_with("__cxx_global_var_init")) {
        started_by(f, &bodies, &mut rest);
    }
    for v in rest {
        if out.iter().all(|e| e.0 != v) {
            out.push((v, StartPhase::PerThread));
        }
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
            Some(c) if c.starts_with("llvm.memcpy") => c.split_once(" @"),
            Some(c) if c.contains("C1E") || c.contains("C2E") => c.split_once(" @"),
            Some(_) => None,
            None => l.split_once("store ").and_then(|(_, s)| s.rsplit_once(", ptr @")),
        };
        let var = to.map(|(_, to)| to.split([',', ' ', ')']).next().unwrap());
        // The guard of a variable, or the flag of a module's initializer.
        let flag = |v: &&str| v.starts_with("_ZGV") || v.starts_with("_ZGIW");
        last = var.filter(|v| !flag(v)).or(last);
    }
    out.extend(last.map(str::to_owned));
}

fn symbols(seen: &Seen) -> Vec<&str> {
    seen.order.iter().map(|(s, ..)| s.as_str()).collect()
}

/// What the list promises, judged by the emitted IR alone: each variable
/// with an initialization function is in the list, in its group; each entry
/// marked `Always` has one; and those stand in the order they start in.
fn keeps_the_promise(seen: &Seen, ir: &str) -> Result<(), String> {
    let emitted = emitted(ir);
    let list: BTreeMap<&str, _> = seen.order.iter().map(|e| (e.0.as_str(), (e.1, e.2))).collect();
    assert_eq!(list.len(), seen.order.len(), "a symbol twice");
    for (v, phase) in &emitted {
        match list.get(v.as_str()) {
            None => return Err(format!("{v} is emitted and not in the list")),
            Some(e) if e.0 != *phase => return Err(format!("{v} is in {phase:?}, not {e:?}")),
            _ => {}
        }
    }
    let always = |v: &str| list[v].1 == StartEmission::Always;
    let listed: Vec<&str> = symbols(seen).into_iter().filter(|&v| always(v)).collect();
    let started: Vec<&str> = emitted.iter().map(|e| e.0.as_str()).filter(|&v| always(v)).collect();
    if listed == started { Ok(()) } else { Err(format!("list {listed:?}, emitted {started:?}")) }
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
                    c.env("KILN_STATIC_INIT_FACTS", "1");
                    let o = c.args(["-w", std, level, &main, "-o"]).arg(&exe).output().unwrap();
                    assert!(o.status.success(), "{case}: {}", String::from_utf8_lossy(&o.stderr));
                    let status = Command::new(&exe).status().unwrap();
                    assert_eq!(status.code(), Some(returns), "{case}");
                }
            }
        }
    }
}

/// Programs of one rule each, and what the list says: the symbol, `U`
/// unordered, `O` ordered or `T` with a thread, and `?` for one that only
/// may be started. The first seven hold definitions instantiated inside
/// another instantiation, which no place in the unit hands over.
const FORMS: &[(&str, &str, &str)] = &[
    (
        "used in a member function",
        "template <class T> struct A { static inline const int m = f(sizeof(T));\n\
         int g() { return m; } };\n\
         int v = A<int>().g();",
        "_ZN1AIiE1mE:U? v:O",
    ),
    (
        "auto",
        "template <class T> struct L { static inline auto m = [] { return f(sizeof(T)); }(); };\n\
         int v = L<char>::m;",
        "_ZN1LIcE1mE:U? v:O",
    ),
    (
        "used in a base's constructor",
        "template <class T> struct R { static inline const bool ok = f(1) > 0;\n\
         R() { (void)ok; } };\n\
         struct P : R<P> {}; P p;",
        "_ZN1RI1PE2okE:U? p:O",
    ),
    (
        "used in a default member initializer, a virtual function and two initializers",
        "template <class T> struct A { static inline const int m = f(1); int d = m; }; A<int> a;\n\
         template <class T> struct B { static inline const int m = f(2);\n\
         virtual int g() { return m; } }; B<int> b;\n\
         template <class T> struct C { static inline const int m = f(3);\n\
         static inline int n = m; }; int c = C<int>::n;\n\
         template <class T> struct D { static inline const int m = f(4);\n\
         static constexpr const int *p = &m; }; const int *dp = D<int>::p;\n\
         namespace { template <class T> struct E { static inline const int m = f(5);\n\
         int g() { return m; } }; } int e = E<int>().g();",
        "_ZN1CIiE1nE:U? _ZN1AIiE1mE:U? _ZN1BIiE1mE:U? _ZN1CIiE1mE:U? _ZN1DIiE1mE:U? \
         _ZN12_GLOBAL__N_11EIiE1mE:U? a:O c:O e:O",
    ),
    (
        "thread_local",
        "template <class T> struct A { static inline thread_local const int m = f(1);\n\
         int g() { return m; } };\n\
         int v = A<int>().g();",
        "v:O _ZN1AIiE1mE:T?",
    ),
    (
        "a member variable template",
        "template <class T> struct A { template <class U> static inline const int m =\n\
         f(sizeof(U)); int g() { return m<char>; } };\n\
         int v = A<int>().g();",
        "_ZN1AIiE1mIcEE:U? v:O",
    ),
    (
        "among others, one of them never used",
        "template <class T> struct A { static inline const int m = f(1);\n\
         static inline const int k = f(9);\n\
         int g() { return m; } int h() { return k; } };\n\
         template <class T> struct B { static int s; }; template <class T> int B<T>::s = f(2);\n\
         inline int i1 = f(3); int w = B<int>::s; int v = A<int>().g(); inline int i2 = f(4);\n\
         inline int u1() { return A<long>().h(); }",
        "i1:U i2:U _ZN1BIiE1sE:U _ZN1AIiE1mE:U? _ZN1AIlE1kE:U? w:O v:O",
    ),
    (
        "S15: instantiated at a reference in a namespace",
        "namespace a { template <class T> struct A { static int m; };\n\
         template <class T> int A<T>::m = f(1);\n\
         int v1 = A<int>::m; inline int i1 = f(3); } inline int i2 = f(4);",
        "_ZN1a2i1E:U i2:U _ZN1a1AIiE1mE:U _ZN1a2v1E:O",
    ),
    (
        "S16: under an explicit instantiation declaration",
        "template <class T> struct A { static inline const int m = f(1); int g() { return m; } };\n\
         extern template struct A<long>; int v = A<long>().g();",
        "v:O",
    ),
    (
        "S18: an explicit instantiation before the definition",
        "template <class T> extern int Z; template int Z<int>;\n\
         template <class T> int Z = f(8); inline int i6 = f(9);",
        "i6:U _Z1ZIiE:U",
    ),
    (
        "S19: an explicit instantiation in a namespace",
        "namespace a { template <class T> struct A { static int m; };\n\
         template <class T> int A<T>::m = f(1);\n\
         int v = A<int>::m; inline int i1 = f(3); template struct A<short>; }\n\
         inline int i2 = f(4);",
        "_ZN1a1AIsE1mE:U _ZN1a2i1E:U i2:U _ZN1a1AIiE1mE:U _ZN1a1vE:O",
    ),
    (
        "S20: instantiated after the declaration that needs it",
        "template <class T> const int cv = f(7); static_assert(&cv<int> != nullptr);\n\
         inline int i1 = f(8);",
        "_Z2cvIiE:U i1:U",
    ),
    (
        "S21: instantiated before it",
        "template <class T> const int cv = f(7);\n\
         inline int i5 = f(8); int z = cv<int>; inline int i6 = f(9);",
        "i5:U _Z2cvIiE:U i6:U z:O",
    ),
    ("S25: selectany", "int o1 = f(2); __attribute__((selectany)) int sa1 = f(1);", "sa1:U o1:O"),
    (
        "S26: internal and inline",
        "inline int i1 = f(2); int o1 = f(3); static inline int si1 = f(6);",
        "i1:U o1:O _ZL3si1:O",
    ),
    (
        "S27: used",
        "extern int e; __attribute__((used)) inline int u2 = e; int o = f(1);",
        "u2:U o:O",
    ),
    (
        "S29: a decomposition by get",
        "namespace std { using size_t = decltype(sizeof(0));\n\
         template <class T> struct tuple_size;\n\
         template <size_t I, class T> struct tuple_element; }\n\
         struct TP { int a; template <std::size_t I> int get() const { return f(I); } } tp;\n\
         template <> struct std::tuple_size<TP> { static constexpr size_t value = 2; };\n\
         template <std::size_t I> struct std::tuple_element<I, TP> { using type = int; };\n\
         static auto [v3, v4] = tp;",
        "_ZDC2v32v4E:O _ZL2v3:O _ZL2v4:O",
    ),
    (
        "S10: thread_local, internal or destroyed",
        "extern int zz; static thread_local int t7 = zz;\n\
         struct S { S(int); ~S(); }; thread_local S t11(3); int use() { return t7; }",
        "t11:T _ZL2t7:T?",
    ),
    (
        "used in another order than defined: thread_local, and with a priority",
        "extern int g; static thread_local int a = g; static thread_local int b = g;\n\
         int f1() { return b; } int h() { return a; }\n\
         struct S { int v; };\n\
         __attribute__((init_priority(300))) static S p1 = {g};\n\
         __attribute__((init_priority(300))) static S p2 = {g};\n\
         int k() { return p2.v; } int l() { return p1.v; }",
        "_ZL2p1:P? _ZL2p2:P? _ZL1a:T? _ZL1b:T?",
    ),
    (
        "S09: not evaluated",
        "constexpr int deep(int n) { return n ? deep(n - 1) : 0; } int ne = deep(100000);",
        "ne:O??",
    ),
    (
        "K01: a thread_local constant decided at the end",
        "constexpr int g(int); template <class T> struct X { static thread_local int t; };\n\
         template <class T> thread_local int X<T>::t = g(2); int a = X<int>::t;\n\
         constexpr int g(int x) { return x + 1; }",
        "a:O",
    ),
];

/// The list as [`FORMS`] writes it.
fn written(seen: &Seen) -> String {
    let entry = |(symbol, phase, emission): &(String, StartPhase, StartEmission)| {
        let phase = match phase {
            StartPhase::Unordered => "U",
            StartPhase::Ordered => "O",
            StartPhase::PerThread => "T",
            _ => "P",
        };
        let mark = match emission {
            StartEmission::Always => "",
            StartEmission::IfUsed => "?",
            _ => "??",
        };
        format!("{symbol}:{phase}{mark}")
    };
    seen.order.iter().map(entry).collect::<Vec<_>>().join(" ")
}

/// No variable with an initializer in the code is absent from the list, and
/// none that only may have one is listed as certain: every form at both
/// levels, for both signs of plain `char` and for another target.
#[test]
fn no_emitted_initializer_is_absent() {
    let mut faults = Vec::new();
    for (name, src, want) in FORMS {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            for also in [&[][..], &["-funsigned-char"], &["--target=aarch64-linux-gnu"]] {
                let extra = [&["-std=c++20", level], also].concat();
                let src = format!("int f(int);\n{src}\n");
                let (seen, ir) = unit_and_ir("startup-forms", &src, &extra);
                let list = written(&seen);
                if let Err(e) = keeps_the_promise(&seen, &ir) {
                    faults.push(format!("{name} {extra:?}: {e}"));
                }
                if list != *want {
                    faults.push(format!("{name} {extra:?}: {list}"));
                }
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Every reason to leave a variable that has a row out of the order: each
/// `x` has a row and this unit's code has no initializer for it that runs
/// at start-up (a function's local has a guarded one). (The rest are in
/// [`rows_without_a_place`] and [`what_an_imported_unit_starts`].)
#[test]
fn what_is_left_out_is_not_emitted() {
    let forms = [
        ("constant", "int x = 4; int o = f(1);", "o:O"),
        (
            "no destructor to register",
            "struct S { ~S(); }; [[clang::no_destroy]] S x; int o = f(1);",
            "o:O",
        ),
        (
            "another unit instantiates it",
            "template <class T> struct A { static inline const int x = f(1);\n\
             int g() { return x; } };\n\
             extern template struct A<long>; int o = A<long>().g();",
            "o:O",
        ),
        (
            "a weak reference",
            "struct S { S(); }; static S x __attribute__((weakref(\"other\"))); int o = f(1);\n\
             S *use() { return &x; }",
            "o:O",
        ),
        ("no object at run time", "constexpr auto x = ^^int; int o = f(1);", "o:O"),
        (
            "a local of a function",
            "inline int g() { static int x = f(1); return x; } int o = g();",
            "o:O",
        ),
    ];
    for (name, src, want) in forms {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let src = format!("int f(int);\n{src}\n");
            let extra = ["-std=c++26", "-freflection", level];
            let (seen, ir) = unit_and_ir("startup-left-out", &src, &extra);
            let started: Vec<_> = emitted_order(&ir).into_iter().map(|v| v + ":O").collect();
            assert_eq!((written(&seen), started.join(" ")), (want.into(), want.into()), "{name}");
            keeps_the_promise(&seen, &ir).unwrap();
            let rows = seen.answer.unwrap().variables;
            assert_eq!(rows.len(), 2, "{name}: {rows:?}");
        }
    }
}

/// A module unit with what it starts itself: an internal variable, an
/// explicit instantiation and one that is only used; and a unit that
/// imports it, straight or through a module that imports a header unit.
/// The importer's list holds its own variables and the inline ones, and as
/// `IfUsed` what its code has to start itself if it uses it: the
/// internal variables behind the import, and `A<char>::m`, which the module
/// instantiates in an inline function and the importer emits too. It does
/// not hold the variable with one definition and the explicit
/// instantiation, which the module's object file starts.
#[test]
fn what_an_imported_unit_starts() {
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let s = scratch::scratch("startup-imported");
        let header = "#pragma once\nint hg(int); static int hs = hg(1);\n\
                      inline int hu() { return hs; }\n";
        write(&s, "h.h", header);
        let m = "module;\nint f(int);\nexport module m;\nimport \"h.h\";\n\
                 static int own = f(1); export inline int in = f(2); export int out = f(5);\n\
                 export int uses() { return own + hu(); }\n\
                 export template <class T> struct A { static inline const int m = f(3);\n\
                 int g() { return m; } };\n\
                 template struct A<int>;\n\
                 export inline int u() { return A<char>().g(); }\n";
        let m = write(&s, "m.cppm", m);
        let user = "import m; int f(int);\n\
                    int a = A<int>().g(); int b = A<long>().g(); int c = f(4);\n\
                    int d = u();\n";
        let user = write(&s, "user.cpp", user);
        let include = format!("-I{}", s.display());
        let at = |n: &str| s.join(n).to_str().unwrap().to_owned();
        let (hbmi, pcm) = (at("h.pcm"), at("m.pcm"));
        let hu = format!("-fmodule-file={hbmi}");
        let import = format!("-fmodule-file=m={pcm}");
        let base = ["-std=c++20", level, include.as_str()];
        let run = |args: &[&str]| {
            let o = Command::new(kiln()).arg("-w").args(base).args(args).output().unwrap();
            assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        };
        run(&["-fmodule-header=user", &at("h.h"), "-o", &hbmi]);
        run(&[&hu, "--precompile", &m, "-o", &pcm]);
        let of = |extra: &[&str], main: &str| {
            let (seen, ir) = file_and_ir(&s, main, &[&base, extra].concat());
            keeps_the_promise(&seen, &ir).unwrap_or_else(|e| panic!("{level} {main}: {e}"));
            written(&seen)
        };
        let unit = "_ZW1m2in:U _ZNW1m1AIiE1mE:U _ZNW1m1AIcE1mE:U? _ZL2hs:O _ZL3own:O \
                    _ZW1m3out:O";
        let importer = "_ZW1m2in:U _ZNW1m1AIcE1mE:U? _ZNW1m1AIlE1mE:U? _ZL2hs:O? \
                        _ZL3own:O? a:O b:O c:O d:O";
        let lists = (of(&[&hu], &m), of(&[&hu, &import], &user));
        assert_eq!(lists, (unit.into(), importer.into()), "{level}");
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
/// the call did not see it and does. `Z<int>::m` is as `X<int>::m`, in each
/// thread. A variable decided at its declaration
/// is marked by neither.
const LATE: &str = "constexpr int f();\n\
     template <class T> struct X { static int m; };\n\
     template <class T> int X<T>::m = f();\n\
     template <class T> struct Y { static int m; };\n\
     template <class T> int Y<T>::m = 5;\n\
     template <class T> struct Z { static thread_local int m; };\n\
     template <class T> thread_local int Z<T>::m = f();\n\
     int x = X<int>::m + Y<int>::m + Z<int>::m;\n\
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
            let r = run_front_end_unit("kiln++", &line, o, |mut unit| {
                let names: BTreeMap<DeclId, String> = {
                    let ast = unit.front_end().ast;
                    let mut anon = AnonIds::default();
                    let vars = ast.decls.ids().filter(|&d| ast.decls.var(d).is_some());
                    vars.map(|d| (d, mangle_decl(ast, &mut anon, d))).collect()
                };
                let facts = unit.static_init_facts().unwrap();
                let row = |v: &VariableStartup| (names[&v.decl].clone(), (v.init, v.late));
                facts.variables.iter().map(row).collect::<BTreeMap<_, _>>()
            });
            r.unwrap().value.unwrap()
        };
        let want = |y| {
            [
                ("_ZN1XIiE1mE", (StaticInit::Constant, true)),
                ("_ZN1YIiE1mE", (StaticInit::Constant, y)),
                ("_ZN1ZIiE1mE", (StaticInit::Constant, true)),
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
            let r = run_front_end_unit("kiln++", &line, o, |mut unit| {
                let found = {
                    let view = unit.front_end();
                    designator_lookup(&view, "::early", DesignatorOptions::default())
                        .map(|d| d.len())
                };
                let marks = unit.static_init_facts().unwrap();
                (found, marks.variables.iter().filter(|v| v.late).count())
            });
            let (found, marks) = r.unwrap().value.unwrap();
            assert_eq!(found, Ok(1), "{level}, option {option}");
            assert_eq!(marks, if option { 2 } else { 3 }, "{level}, option {option}");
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
    // A compile to code runs with the option on and the order checked
    // (spec/ast.md §25.6).
    let run = |args: &[&str]| {
        let mut c = Command::new(kiln());
        c.env("KILN_STATIC_INIT_FACTS", "1");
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
fn call_near_the_stack_s_end(
    unit: &mut ParsedUnit<'_, '_>,
) -> Result<StaticInitFacts, StartupRefusal> {
    let frame = std::hint::black_box([0u8; 16 << 10]);
    let left = StackGuard::current().remaining().expect("the thread has a guard");
    let r =
        if left < RED_ZONE { unit.static_init_facts() } else { call_near_the_stack_s_end(unit) };
    std::hint::black_box(&frame);
    r
}

/// The answer of [`call_near_the_stack_s_end`], and with the whole stack
/// back what a query for `::a` finds and what a second call answers.
fn call_cut_short_then_again(
    mut unit: ParsedUnit<'_, '_>,
) -> (Result<StaticInitFacts, StartupRefusal>, Result<usize, DesignatorError>) {
    let first = call_near_the_stack_s_end(&mut unit);
    let options = DesignatorOptions::default();
    let query = designator_lookup(&unit.front_end(), "::a", options).map(|found| found.len());
    assert_eq!(unit.static_init_facts(), first);
    (first, query)
}

/// The diagnostics are read after the call from the report, which owns
/// them: those of the parse, unchanged, and after them the one the call can
/// give. The unit was read to its end all the same, but its state stopped
/// half way, so no query session opens on it and a second call refuses too.
#[test]
fn the_report_holds_the_diagnostics_after_the_call() {
    let s = scratch::scratch("startup-diagnostics");
    let main = write(&s, "main.cpp", "#warning parsed\nint a = 1;\n");
    let line = ["-fsyntax-only", "-fkiln-stack-size=8M", &main].map(str::to_owned);
    let ids = |r: &[DiagRecord]| r.iter().map(|d| (d.id, d.level)).collect::<Vec<_>>();
    let parse = run_front_end("kiln++", &line, FrontEndOptions::default(), |_| ()).unwrap();
    assert_eq!((parse.diagnostics.len(), parse.errors, parse.warnings), (1, 0, 1));

    let call = |mut unit: ParsedUnit<'_, '_>| unit.static_init_facts();
    let r = run_front_end_unit("kiln++", &line, FrontEndOptions::default(), call).unwrap();
    assert_eq!(r.diagnostics, parse.diagnostics);
    assert_eq!(r.value.unwrap().unwrap().variables.len(), 1);

    let deep = |option| {
        let mut o = FrontEndOptions::default();
        o.static_init_facts = option;
        run_front_end_unit("kiln++", &line, o, call_cut_short_then_again).unwrap()
    };
    let r = deep(false);
    assert_eq!(r.diagnostics[..1], parse.diagnostics);
    let exhausted = (Some(DiagId::sema_stack_exhausted), Level::Fatal);
    assert_eq!(ids(&r.diagnostics[1..]), [exhausted]);
    assert_eq!((r.errors, r.fatal), (1, true));
    assert!(r.unit_end.is_complete());
    let refused = (Err(StartupRefusal::Errors), Err(DesignatorError::ScratchSetup));
    assert_eq!(r.into_value().unwrap(), refused);
    // Recorded during the parse, the facts need no evaluation.
    let r = deep(true);
    assert_eq!(r.diagnostics, parse.diagnostics);
    let (facts, query) = r.value.unwrap();
    assert_eq!((facts.unwrap().variables.len(), query), (1, Ok(1)));
}

/// A planted difference in each part of an entry is found by the check
/// code generation runs on its own order (spec/ast.md §25.6).
#[test]
fn a_planted_difference_is_found() {
    let s = scratch::scratch("startup-planted");
    let src = "int f(int); int a = f(1); int b = f(2); inline int i = f(3);\n\
               thread_local int t = f(4), u = f(5);\n\
               template <class T> struct A { static inline const int m = f(6);\n\
               int g() { return m; } }; int use() { return A<int>().g(); }\n";
    let main = write(&s, "main.cpp", src);
    let mut o = FrontEndOptions::default();
    o.static_init_facts = true;
    let line = cl(&[], &main);
    run_front_end_unit("kiln++", &line, o, |mut unit| {
        let facts = unit.static_init_facts().unwrap();
        let view = unit.front_end();
        let em = Emit::new(view.ast, EmissionOpts::default());
        let good: Vec<Started> = facts
            .start_order
            .iter()
            .map(|e| Started { decl: e.decl, phase: e.phase, handed_over: true })
            .collect();
        // The last one of the unordered group is only used.
        let used = good.iter().rposition(|e| e.phase == StartPhase::Unordered).unwrap();
        let good: Vec<Started> = good
            .iter()
            .enumerate()
            .map(|(i, e)| Started { handed_over: i != used, ..*e })
            .collect();
        let check = |emitted: &[Started]| {
            check_start_order(em, StaticDestructors::All, emitted).map_err(|e| e.to_string())
        };
        assert_eq!((good.len(), used), (6, 1));
        assert_eq!(check(&good), Ok(()));
        let fails = |emitted: &[Started], why: &str| {
            let e = check(emitted).unwrap_err();
            assert!(e.contains(why), "{e}");
        };
        let changed = |f: &dyn Fn(&mut Vec<Started>)| {
            let mut c = good.clone();
            f(&mut c);
            c
        };
        fails(&changed(&|c| c.swap(2, 3)), "another place");
        fails(&changed(&|c| c.swap(4, 5)), "another place");
        fails(&good[1..], "not emitted");
        fails(&changed(&|c| c[0].phase = StartPhase::Ordered), "another group");
        fails(&changed(&|c| c[used].phase = StartPhase::Ordered), "another group");
        fails(&changed(&|c| c[used].handed_over = true), "against the list");
        fails(&changed(&|c| c[0].handed_over = false), "against the list");
        let tu = Started { decl: view.ast.tu, phase: StartPhase::Ordered, handed_over: true };
        fails(&changed(&|c| c.push(tu)), "not in the list");
        // One that only may be emitted can be missing, or stand anywhere.
        assert_eq!(check(&changed(&|c| _ = c.remove(used))), Ok(()));
        assert_eq!(check(&changed(&|c| c.swap(0, used))), Ok(()));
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
/// Each unit of the code generation corpus with an answer is also compiled
/// to code with the check of the order on (§25.6), one with an empty list
/// too: a variable missing from it is found there.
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
    let (checked, only_used) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let started = AtomicUsize::new(0);
    let out = scratch::scratch("startup-corpus");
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
                Ok(Some(s)) if s.answer.is_ok() => {
                    let n = answered.fetch_add(1, Ordering::Relaxed);
                    let used = s.order.iter().filter(|e| e.2 == StartEmission::IfUsed).count();
                    only_used.fetch_add(used, Ordering::Relaxed);
                    if name.contains("tests/codegen/") {
                        let ll = out.join(format!("{n}.ll"));
                        let mut c = Command::new(kiln());
                        c.env("KILN_STATIC_INIT_FACTS", "1").args(["-S", "-emit-llvm", "-o"]);
                        let o = c.arg(&ll).args(&line[1..]).output().unwrap();
                        let err = String::from_utf8_lossy(&o.stderr);
                        if err.contains("start order check") {
                            failures.lock().unwrap().push(format!("{name}: {err}"));
                        } else if o.status.success() {
                            checked.fetch_add(1, Ordering::Relaxed);
                            let any = usize::from(!s.order.is_empty());
                            started.fetch_add(any, Ordering::Relaxed);
                        } else {
                            println!("no code: {name}: {err}");
                        }
                    }
                }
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
    let (checked, only_used) = (checked.into_inner(), only_used.into_inner());
    let started = started.into_inner();
    println!(
        "{checked} compiled with the check of the order, {started} of them with something to \
         start, {only_used} entries `IfUsed`"
    );
    assert!(answered >= 600, "only {answered} units answered");
    assert!(checked >= 500, "only {checked} units checked");
    assert!(started >= 75, "only {started} units with something to start");
}
