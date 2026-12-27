//! WP-5819: where the written-reference table puts the choice of a partial
//! specialization made by a construct that completes a class without
//! naming it (spec/ast.md §18.14.12 "Completions no type names").
//!
//! `completion_places/forms.txt` lists the forms, one per line. Each is
//! compiled alone, once as written and once in a function template that is
//! instantiated with `int`, at `-fclang-compat=22` and `=19`, with the
//! self-check on. The class is `uf<int *>`, whose partial specialization
//! `uf<A *>` nothing else in the program selects first; in a second class
//! the partial specialization is tried and its substitution fails.
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use scratch::scratch;

const FORMS: &str = include_str!("completion_places/forms.txt");
const COROUTINES: &str = include_str!("completion_places/coroutine.h");
const LEVELS: [&str; 2] = ["22", "19"];

/// One line of `forms.txt`.
struct Form {
    members: &'static str,
    before: &'static str,
    params: &'static str,
    body: &'static str,
    /// The expected places, as written and in the function template.
    places: [&'static str; 2],
}

fn forms() -> Vec<Form> {
    FORMS
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let [members, before, params, body, plain, templated] = f[..] else {
                panic!("a form has six fields: {l}");
            };
            Form { members, before, params, body, places: [plain, templated] }
        })
        .collect()
}

/// Whether `c` can be part of an identifier.
fn word(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

/// `text` with the name `C` replaced by `uf<Q *>`.
fn dependent(text: &str) -> String {
    let mut out = String::new();
    let mut prev = ' ';
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if c == 'C' && !word(prev) && !it.peek().copied().is_some_and(word) {
            out.push_str("uf<Q *>");
        } else {
            out.push(c);
        }
        prev = c;
    }
    out
}

/// The class of a program: whether its partial specialization is selected,
/// or is tried and its substitution fails.
#[derive(Clone, Copy, PartialEq)]
enum Class {
    Selected,
    Failed,
}

/// The program of form `f`; `templated` puts it in a function template.
fn program(f: &Form, class: Class, templated: bool) -> String {
    let coroutine = f.body.contains("co_");
    let text = format!("{} {} {}", f.before, f.params, f.body);
    let bases = text.contains("Bs");
    let mut p = String::new();
    if coroutine {
        p.push_str(COROUTINES);
    }
    if bases {
        p.push_str("struct Bs { }; struct Bs2 { int y; };\n");
    }
    let base = if bases { " : Bs, Bs2" } else { "" };
    let members = f.members;
    match class {
        Class::Selected => writeln!(
            p,
            "template <class F> struct uf; template <class A> struct uf<A *>{base} {{ {members} }};"
        ),
        Class::Failed => writeln!(
            p,
            "template <bool> struct En {{ }};\n\
             template <class F, class = void> struct uf{base} {{ {members} }}; \
             template <class A> struct uf<A *, typename En<sizeof(A) == 999>::type> {{ }};"
        ),
    }
    .unwrap();
    p.push_str("using C = uf<int *>;\n");
    p.push_str(f.before);
    let ret = if coroutine { "Co" } else { "void" };
    let (params, body) = (f.params, f.body);
    if body.is_empty() {
        p.push('\n');
    } else if templated {
        let (dp, db) = (dependent(params), dependent(body));
        writeln!(p, "\ntemplate <class Q> {ret} f({dp}) {{ {db} }}").unwrap();
        writeln!(p, "template {ret} f<int>({params});").unwrap();
    } else {
        writeln!(p, "\n{ret} f({params}) {{ {body} }}").unwrap();
    }
    p
}

struct Out {
    ok: bool,
    stdout: String,
    stderr: String,
}

fn kiln(args: &[&str]) -> Out {
    let exe: PathBuf = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(exe)
        .args(["-std=c++20", "-w", "--target=x86_64-unknown-linux-gnu", "-fno-crash-diagnostics"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    Out {
        ok: o.status.success(),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

const DUMP: [&str; 3] = ["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"];

/// The token of `text` at `line:col`; none for another position.
fn token_at<'a>(text: &'a str, at: &str) -> Option<&'a str> {
    let (line, col) = at.split_once(':')?;
    let line = text.lines().nth(line.parse::<usize>().ok()?.checked_sub(1)?)?;
    let t = line.get(col.parse::<usize>().ok()?.checked_sub(1)?..)?;
    let n = t.find(|c| !word(c)).unwrap_or(t.len());
    if n > 0 {
        return Some(&t[..n]);
    }
    let two = ["++", "--", "->", "==", "!="].into_iter().find(|p| t.starts_with(p));
    two.or_else(|| t.get(..1))
}

/// The places of the `uf<A *>` choices of a dump, with the token at each
/// instead of its position: `tokenless:type-query[++]`.
fn places(text: &str, dump: &str) -> Vec<String> {
    places_of("partial:uf@", text, dump)
}

/// The same for the keys that begin with `key`.
fn places_of(key: &str, text: &str, dump: &str) -> Vec<String> {
    let mut out = Vec::new();
    let of_key = |l: &&str| l.strip_prefix("keys  key=").is_some_and(|k| k.starts_with(key));
    for l in dump.lines().filter(of_key) {
        let Some((_, place)) = l.split_once(" place=") else { continue };
        let place = match place.split_once('@') {
            // A key inside another one's substitution.
            _ if place.starts_with("subst:") => "subst".to_owned(),
            Some((row, at)) => {
                // `2:12(exp=4:30)`: a token of a macro's body.
                let at = at.split([' ', '(']).next().unwrap();
                format!("{row}[{}]", token_at(text, at).unwrap_or("?"))
            }
            None => place.to_owned(),
        };
        out.push(place);
    }
    out.sort();
    out.dedup();
    out
}

/// No key of `dump` has a place that is missing without a reason.
fn bare(dump: &str) -> Option<&str> {
    dump.lines().find(|l| l.starts_with("keys  ") && l.ends_with(" place=unplaced"))
}

/// Every form compiles with the self-check on, no key has a bare missing
/// place, and the choice is at the token that needs the complete class.
/// `KILN_COMPLETION_PLACES_BLESS=1` rewrites the places of `forms.txt`.
#[test]
fn a_completion_no_type_names_is_placed_at_its_token() {
    let dir = scratch("completion_places");
    let forms = forms();
    let next = AtomicUsize::new(0);
    // (form and context, the places found, what is wrong)
    let mut found: Vec<(usize, String, Vec<String>)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(f) = forms.get(i / 2) else { return out };
                        let (got, wrong) = check(&dir, i, f, i % 2 == 1);
                        out.push((i, got, wrong));
                    }
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    found.sort_by_key(|f| f.0);
    if std::env::var_os("KILN_COMPLETION_PLACES_BLESS").is_some() {
        bless(&found);
    }
    let failed: Vec<String> = found.into_iter().flat_map(|f| f.2).collect();
    assert!(failed.is_empty(), "{} failed:\n{}", failed.len(), failed.join("\n"));
}

/// Checks form `f` (`templated`: in a function template); the places of its
/// choice, and what is wrong.
fn check(dir: &Path, i: usize, f: &Form, templated: bool) -> (String, Vec<String>) {
    let want = f.places[usize::from(templated)];
    if want == "-" {
        return (want.to_owned(), Vec::new());
    }
    let (mut wrong, mut seen) = (Vec::new(), String::new());
    for class in [Class::Selected, Class::Failed] {
        let text = program(f, class, templated);
        let file = dir.join(format!("f{i}-{}.cpp", class as u8));
        std::fs::write(&file, &text).unwrap();
        for level in LEVELS {
            let compat = format!("-fclang-compat={level}");
            let o = kiln(&[&compat, DUMP[0], DUMP[1], DUMP[2], file.to_str().unwrap()]);
            // The key of a partial specialization whose substitution fails
            // is not named after the class: only its place is checked.
            let got = match class {
                Class::Selected => places(&text, &o.stdout).join(", "),
                Class::Failed => want.to_owned(),
            };
            if !o.ok || bare(&o.stdout).is_some() || got != want {
                let e = o.stderr.lines().find(|l| l.contains("error")).unwrap_or("");
                wrong.push(format!("{level}: {text}  want {want}\n  got  {got}\n  {e}"));
            }
            if class == Class::Selected {
                seen = got;
            }
        }
    }
    (seen, wrong)
}

fn bless(found: &[(usize, String, Vec<String>)]) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/completion_places/forms.txt");
    let mut out = String::new();
    let mut n = 0;
    for l in FORMS.lines() {
        if l.is_empty() || l.starts_with('#') {
            out.push_str(l);
        } else {
            let head = l.split('\t').take(4).collect::<Vec<_>>().join("\t");
            write!(out, "{head}\t{}\t{}", found[n].1, found[n + 1].1).unwrap();
            n += 2;
        }
        out.push('\n');
    }
    std::fs::write(file, out).unwrap();
}

/// The completions of a unit whose functions a reader carries; the call in
/// `i` makes rows in a specialization.
const CARRIED: &str = "\
template <int N> struct tag {};
struct base {};
template <class F> struct uf;
template <class A> struct uf<A *> : base { int x; };
template <int N> using box = uf<tag<N> *>;
struct view { box<4> *begin(); box<4> *end(); };
inline void a(box<1> *p) { ++p; }
inline void b(box<2> *p) { (void)p[1]; }
inline void c(box<3> *p, base *q, bool t) { (void)(t ? p : q); }
inline void d(view &v) { for (auto &e : v) {} }
inline void e(box<5> *p) { (void)__builtin_launder(p); }
";

/// `__builtin_offsetof` is in no declaration image: a module with it is
/// replayed. `g` is here because an image gives a specialization's place a
/// second time, in the wrong function (any dependent member access does it).
const NO_IMAGE: &str = "\
template <class P> void g(P p) { ++p; }
inline void i(box<6> *p) { g(p); }
inline unsigned long j() { return __builtin_offsetof(box<7>, x); }
template <class T> unsigned long k() { return __builtin_offsetof(uf<T *>, x); }
inline void l() { (void)k<tag<8>>(); }
";

/// The places of the `uf<A *>` choices of `dump` by key, with positions.
fn positions(dump: &str) -> Vec<&str> {
    let mut out: Vec<&str> = dump
        .lines()
        .filter(|l| l.starts_with("keys  key=partial:uf@") && l.contains(" place="))
        .collect();
    out.sort_unstable();
    out
}

/// The places are the same in the text, through a PCH, and through a module
/// that is read from its declaration image or replayed.
#[test]
fn the_places_are_the_same_through_a_pch_and_a_module() {
    let dir = scratch("completion_places_modes");
    for level in LEVELS {
        check_modes(&dir, level, CARRIED, 5, true);
        check_modes(&dir, level, &[CARRIED, NO_IMAGE].concat(), 9, false);
    }
}

/// The choices of `header` have `placed` places, the same ones in every mode;
/// `image`: its module has a declaration image.
fn check_modes(dir: &Path, level: &str, header: &str, placed: usize, image: bool) {
    let path = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    let write = |n: &str, text: &str| {
        std::fs::write(path(n), text).unwrap();
        path(n)
    };
    let text = write("text.cpp", "#include \"p.h\"\n");
    let empty = write("empty.cpp", "");
    let user = write("use.cpp", "import m;\n");
    let unit = write("m.cppm", "module;\nexport module m;\nexport {\n#include \"p.h\"\n}\n");
    let (header, pch, pcm) = (write("p.h", header), path("p.pch"), path("m.pcm"));
    let compat = format!("-fclang-compat={level}");
    let run = |args: &[&str]| {
        let o = kiln(&[&[&compat, DUMP[1]], args].concat());
        assert!(o.ok, "{level} {args:?}:\n{}", o.stderr);
        o
    };
    let text = run(&[DUMP[0], DUMP[2], &text]);
    let want = positions(&text.stdout);
    let n = want.iter().filter(|l| !l.contains("place=unplaced")).count();
    assert_eq!(n, placed, "{level}: {want:#?}");

    run(&["-x", "c++-header", &header, "-o", &pch]);
    let o = run(&[DUMP[0], DUMP[2], "-include-pch", &pch, &empty]);
    assert_eq!(positions(&o.stdout), want, "{level}: PCH");

    let import = format!("-fmodule-file=m={pcm}");
    for flag in [&["-fkiln-bmi-image"][..], &[]] {
        run(&[flag, &["--precompile", &unit, "-o", &pcm]].concat());
        let o = run(&[flag, &["-v", DUMP[0], DUMP[2], &import, &user]].concat());
        assert_eq!(
            o.stderr.contains("imported 'm' from its declaration image"),
            image && !flag.is_empty(),
            "{level} {flag:?}: {}",
            o.stderr
        );
        assert_eq!(positions(&o.stdout), want, "{level}: module {flag:?}");
    }
}

const OMIT: &str = "-fkiln-omit-completion-places-for-testing";

/// `unaccounted` and `cert` of each key of `dump`, in the order of the dump.
fn accounts(dump: &str) -> Vec<(&str, u64, u64)> {
    let number = |l: &str, name: &str| {
        let (_, v) = l.split_once(name).unwrap();
        v.split(' ').next().unwrap().parse().unwrap()
    };
    dump.lines()
        .filter(|l| l.starts_with("keys  key=") && l.contains(" rows=") && l.contains(" cert="))
        .map(|l| {
            let key = l.split_once(" rows=").unwrap().0;
            (key, number(l, " unaccounted="), number(l, " cert="))
        })
        .collect()
}

/// `-fkiln-omit-completion-places-for-testing` (spec/driver.md "Omitted
/// completion places") takes the place of `++p`: the key loses its
/// certificate, its `unaccounted` count rises by one, and nothing else in
/// the dump changes but the row that held the place.
#[test]
fn the_testing_option_takes_one_place_away() {
    let dir = scratch("completion_places_omitted");
    let file = dir.join("t.cpp");
    let text = "template <class T> struct F;\n\
         template <class R> struct F<R()> { int x; };\n\
         using G = F<int()>;\n\
         int f(F<int()> &r) { return r.x; }\n\
         void g(F<void()> *p) { ++p; }\n";
    std::fs::write(&file, text).unwrap();
    for level in LEVELS {
        let compat = format!("-fclang-compat={level}");
        let run = |extra: &[&str]| {
            kiln(
                &[&[&compat, DUMP[0], DUMP[1], DUMP[2]], extra, &[file.to_str().unwrap()]].concat(),
            )
        };
        let (on, off) = (run(&[]), run(&[OMIT]));
        assert!(on.ok, "{level}: {}", on.stderr);
        assert!(!off.ok && off.stderr.contains("is marked PLACE_INCOMPLETE (unplaced)"));
        let (mut placed, mut omitted) = (Vec::new(), Vec::new());
        for (o, lines) in [(&on, &mut placed), (&off, &mut omitted)] {
            lines.extend(o.stdout.lines().filter(|l| !l.contains("<void ()>")));
        }
        placed.retain(|l| !l.starts_with("token-less  5:24  type-query"));
        assert_eq!(placed, omitted, "{level}");
        let key = |o: &Out| -> Vec<String> {
            let lines = o.stdout.lines().filter_map(|l| l.split_once("<void ()> "));
            lines.map(|(_, l)| l.to_owned()).filter(|l| !l.starts_with("root[")).collect()
        };
        assert_eq!(
            key(&on),
            [
                "rows=0 unaccounted=0 cert=1",
                "place=tokenless:type-query@5:24",
                "place=unplaced reason=unrecorded-selection"
            ]
        );
        assert_eq!(
            key(&off),
            ["rows=0 unaccounted=1 cert=0", "place=unplaced", "unaccounted-place=1"]
        );
    }
}

/// Over every form: the option raises no certificate and lowers no count.
#[test]
fn the_testing_option_only_takes_places_away() {
    let dir = scratch("completion_places_monotone");
    let forms = forms();
    let next = AtomicUsize::new(0);
    let taken: usize = std::thread::scope(|s| {
        let work = || {
            let mut taken = 0;
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(f) = forms.get(i / 2) else { return taken };
                if f.places[i % 2] == "-" {
                    continue;
                }
                let text = program(f, Class::Selected, i % 2 == 1);
                let file = dir.join(format!("f{i}.cpp"));
                std::fs::write(&file, &text).unwrap();
                for level in LEVELS {
                    let compat = format!("-fclang-compat={level}");
                    let args = [&compat, DUMP[0], DUMP[1], DUMP[2], file.to_str().unwrap()];
                    let (on, off) = (kiln(&args), kiln(&[&args[..], &[OMIT]].concat()));
                    let (a, b) = (accounts(&on.stdout), accounts(&off.stdout));
                    assert_eq!(a.len(), b.len(), "{level}: {text}");
                    for (x, y) in a.iter().zip(&b) {
                        assert_eq!(x.0, y.0, "{level}: {text}");
                        assert!(y.1 >= x.1 && y.2 <= x.2, "{level}: {x:?} {y:?}\n{text}");
                    }
                    taken += usize::from(a != b);
                }
            }
        };
        let workers: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        workers.into_iter().map(|w| w.join().unwrap()).sum()
    });
    assert!(taken > 0);
}

/// The operations of [`constraints`]: `p` is a `T *` and `T` is `uf<int *>`.
const OPERATIONS: [&str; 13] = [
    "++p",
    "p++",
    "--p",
    "p--",
    "(++p)",
    "p[0]",
    "0[p]",
    "true ? p : b",
    "noexcept(++p)",
    "sizeof(++p)",
    "sizeof(*p)",
    "sizeof(p[0])",
    "requires requires { ++p; }",
];

/// What a constraint `@` is written on.
const CONSTRAINED: [(&str, &str); 14] = [
    ("function", "template <class T> void k(T *) requires (@); void f(C *p) { k(p); }"),
    ("function head", "template <class T> requires (@) void k(T *); void f(C *p) { k(p); }"),
    (
        "member",
        "struct S { template <class T> void k(T *) requires (@); }; void f(S s, C *p) { s.k(p); }",
    ),
    (
        "member of a class template",
        "template <class T> struct M { void m() requires (@); }; void f(M<C> &m) { m.m(); }",
    ),
    (
        "constructor",
        "struct S { template <class T> S(T *) requires (@); }; void f(C *p) { S s(p); }",
    ),
    (
        "conversion",
        "struct S { template <class T> requires (@) operator T *(); }; void f(S s) { C *p = s; }",
    ),
    (
        "friend",
        "struct S { template <class T> requires (@) friend void k(S, T *) {} };\n\
         void f(S s, C *p) { k(s, p); }",
    ),
    (
        "operator",
        "struct S {}; template <class T> requires (@) void operator+(S, T *);\n\
         void f(S s, C *p) { s + p; }",
    ),
    ("class", "template <class T> requires (@) struct K {}; K<C> k;"),
    ("variable", "template <class T> requires (@) int K = 0; int f() { return K<C>; }"),
    ("alias", "template <class T> requires (@) using K = int; K<C> k;"),
    (
        "partial specialization",
        "template <class T> struct K; template <class T> requires (@) struct K<T *> {}; K<C *> k;",
    ),
    ("concept", "template <class T> concept K = @; static_assert(K<C>);"),
    (
        "concept over a function",
        "template <class T> concept K = @; template <K T> void k(T *); void f(C *p) { k(p); }",
    ),
];

/// Such an operation gives the constraint a key of its own (WP-5645), also when
/// it is the only requirement, so the choice stands at the token there too
/// (spec/ast.md §18.14.12) and keeps its certificate. The testing option gives
/// the same account.
#[test]
fn a_completion_in_a_constraint_is_placed_at_its_token() {
    let dir = scratch("completion_places_constraints");
    let next = AtomicUsize::new(0);
    let work = || {
        let mut wrong = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some((what, on)) = CONSTRAINED.get(i / OPERATIONS.len()) else { return wrong };
            let operation = OPERATIONS[i % OPERATIONS.len()];
            let token = ["++", "--", "[", "?", "sizeof"].iter().find(|t| operation.contains(**t));
            let token = format!("tokenless:type-query[{}]", token.unwrap());
            let constraint = format!("requires(T *p, Bs *b) {{ {operation}; }}");
            let text = format!(
                "struct Bs {{}}; template <class F> struct uf;\n\
                 template <class A> struct uf<A *> : Bs {{ int x; }};\n\
                 using C = uf<int *>;\n{}\n",
                on.replace('@', &constraint)
            );
            let file = dir.join(format!("c{i}.cpp"));
            std::fs::write(&file, &text).unwrap();
            for level in LEVELS {
                let compat = format!("-fclang-compat={level}");
                let args = [&compat, DUMP[0], DUMP[1], DUMP[2], file.to_str().unwrap()];
                for omit in [false, true] {
                    let omit_arg: &[&str] = if omit { &[OMIT] } else { &[] };
                    let o = kiln(&[&args[..], omit_arg].concat());
                    let account: Vec<(u64, u64)> = accounts(&o.stdout)
                        .into_iter()
                        .filter(|a| a.0.contains("partial:uf@"))
                        .map(|a| (a.1, a.2))
                        .collect();
                    // Some shapes also have the place of the construct that
                    // needed the constraint, such as the call.
                    let got = places(&text, &o.stdout);
                    let placed = got.contains(&token);
                    if !o.ok || account != [(0, 1)] || !(placed || omit) {
                        let e = o.stderr.lines().find(|l| l.contains("error")).unwrap_or("");
                        wrong.push(format!(
                            "{level} {what}, {operation}, omit={omit}: {account:?} {got:?}\n  {e}"
                        ));
                    }
                }
            }
        }
    };
    let wrong: Vec<String> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    assert!(wrong.is_empty(), "{} failed:\n{}", wrong.len(), wrong.join("\n"));
}

/// Rejected programs: the members of `uf<A *>`, the rest of the program, the
/// one error, and the places of the choice; after `sat`, those of the
/// constraint of an `operator co_await`.
const REJECTED: [(&str, &str, &str, &[&str]); 10] = [
    (
        "bool await_ready(); void await_suspend(std::coroutine_handle<>);",
        "Co f(C &r) { co_await r; }",
        "no member named 'await_resume'",
        &["tokenless:type-query[co_await]", "tokenless:type-query[r]"],
    ),
    (
        "bool await_ready(); void await_suspend(std::coroutine_handle<>);",
        "template <class Q> Co f(uf<Q *> &r) { co_await r; }\ntemplate Co f<int>(C &);",
        "no member named 'await_resume'",
        &["tokenless:type-query[co_await]", "tokenless:type-query[r]"],
    ),
    (
        "int x;",
        "Co f(C &r) { co_await r; }",
        "no member named 'await_ready'",
        &["tokenless:type-query[co_await]", "tokenless:type-query[r]"],
    ),
    (
        "bool await_ready(); void await_suspend(std::coroutine_handle<>); int await_resume(int);",
        "Co f(C &r) { co_await r; }",
        "too few arguments to function call, expected 1, have 0",
        &["tokenless:type-query[co_await]", "tokenless:type-query[r]"],
    ),
    (
        "bool await_ready(); void await_suspend(std::coroutine_handle<>);",
        "struct W { C &operator co_await(); };\nCo f(W &r) { co_await r; }",
        "no member named 'await_resume'",
        &["tokenless:type-query[co_await]"],
    ),
    // `await_transform` chose `ug<A *>`, whose `operator co_await` gives the
    // awaiter: the choice that the awaitable holds.
    (
        "bool await_ready(); void await_suspend(std::coroutine_handle<>);",
        "template <class F> struct ug;\n\
         template <class A> struct ug<A *> { C &operator co_await(); };\n\
         struct T { struct promise_type : Co::promise_type {\n\
         T get_return_object(); ug<int *> &await_transform(C); }; };\n\
         T f(C *p) { co_await *p; }",
        "no member named 'await_resume'",
        &["tokenless:type-query[co_await]"],
    ),
    // The key of a constraint that the awaiter's call holds.
    (
        "bool await_ready(); void await_suspend(std::coroutine_handle<>);",
        "struct G { };\n\
         template <class T> constexpr int vt = 0;\n\
         template <class T> constexpr int vt<T *> = 1;\n\
         template <class U> C &operator co_await(U &) requires (vt<U *> == 1);\n\
         Co f(G g) { co_await g; }",
        "no member named 'await_resume'",
        &[
            "tokenless:type-query[co_await]",
            "sat tokenless:promise-final-suspend[f]",
            "sat tokenless:promise-initial-suspend[f]",
            "sat unplaced reason=unswept:hook",
        ],
    ),
    (
        "int x;",
        "void f(C &r) { asm(\"\" : \"=m\"(r)); }",
        "invalid lvalue in asm output",
        &["tokenless:type-query[asm]"],
    ),
    (
        "int x;",
        "void f(C &r) { asm(\"\" : \"=r\"(r)); }",
        "invalid lvalue in asm output",
        &["tokenless:type-query[asm]"],
    ),
    (
        "int x;",
        "template <class Q> void f(uf<Q *> &r) { asm(\"\" : \"=m\"(r)); }\n\
         template void f<int>(C &);",
        "invalid lvalue in asm output",
        &["tokenless:type-query[asm]"],
    ),
];

/// A program that is rejected after such a completion has the user's error
/// and no internal check beside it, and the choice has its places.
#[test]
fn a_rejected_program_has_one_error_and_its_places() {
    let dir = scratch("completion_places_rejected");
    for (i, (members, rest, error, want)) in REJECTED.into_iter().enumerate() {
        let coroutines = if rest.contains("co_await") { COROUTINES } else { "" };
        let text = format!(
            "{coroutines}template <class F> struct uf;\n\
             template <class A> struct uf<A *> {{ {members} }};\nusing C = uf<int *>;\n{rest}\n"
        );
        let file = dir.join(format!("r{i}.cpp"));
        std::fs::write(&file, &text).unwrap();
        for level in LEVELS {
            let compat = format!("-fclang-compat={level}");
            let o = kiln(&[&compat, DUMP[0], DUMP[1], DUMP[2], file.to_str().unwrap()]);
            let errors: Vec<&str> = o.stderr.lines().filter(|l| l.contains(" error: ")).collect();
            assert!(!o.ok && errors.len() == 1, "{level}: {text}{}", o.stderr);
            assert!(errors[0].contains(error), "{level}: {text}{}", o.stderr);
            assert!(bare(&o.stdout).is_none(), "{level}: {text}{}", o.stdout);
            let mut got = places(&text, &o.stdout);
            got.retain(|p| p != "unplaced reason=unrecorded-selection");
            let sat = places_of("sat:operator co_await@", &text, &o.stdout);
            got.extend(sat.into_iter().map(|p| format!("sat {p}")));
            assert_eq!(got, want, "{level}: {text}");
        }
    }
}

/// A program without such a completion has the same dump with the option.
#[test]
fn the_testing_option_changes_nothing_without_a_completion() {
    let dir = scratch("completion_places_unchanged");
    let file = dir.join("t.cpp");
    let text = "template <class F> struct uf;\n\
         template <class A> struct uf<A *> { int x; };\n\
         template <class Q> struct D : uf<Q *> { uf<Q *> m; };\n\
         int a(uf<int *> &r) { return r.x; }\n\
         unsigned long b(uf<long *> *p) { return sizeof(*p); }\n\
         template <class Q> int c(uf<Q *> *p) { return p->x; }\n\
         int d(uf<char *> *p, D<short> &d) { return c(p) + d.x + d.m.x; }\n";
    std::fs::write(&file, text).unwrap();
    for level in LEVELS {
        let compat = format!("-fclang-compat={level}");
        let args = [&compat, DUMP[0], DUMP[1], DUMP[2], file.to_str().unwrap()];
        let (on, off) = (kiln(&args), kiln(&[&args[..], &[OMIT]].concat()));
        assert!(on.ok && off.ok, "{level}: {}{}", on.stderr, off.stderr);
        assert!(positions(&on.stdout).iter().filter(|l| !l.contains("unplaced")).count() > 3);
        assert_eq!(on.stdout, off.stdout, "{level}");
    }
}

/// A PCH and a module file made with the option are not read without it, nor
/// the reverse: the PCH's header is replayed, also with
/// `-fno-validate-pch`, and the module file is refused. The answer is the
/// reader's own.
#[test]
fn the_testing_option_is_part_of_the_stored_identity() {
    let dir = scratch("completion_places_identity");
    let path = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    let write = |n: &str, text: &str| {
        std::fs::write(path(n), text).unwrap();
        path(n)
    };
    let class = "template <class F> struct uf;\ntemplate <class A> struct uf<A *> { int x; };\n";
    let fun = "inline void f(uf<int *> *p) { ++p; }\n";
    let header = write("p.h", &format!("{class}{fun}"));
    let empty = write("empty.cpp", "");
    let user = write("use.cpp", "import m;\n");
    let unit = write("m.cppm", &format!("export module m;\nexport {{\n{class}{fun}}}\n"));
    let (pch, pcm) = (path("p.pch"), path("m.pcm"));
    let import = format!("-fmodule-file=m={pcm}");
    let refused = "written-reference completion places differ";
    for level in LEVELS {
        let compat = format!("-fclang-compat={level}");
        let with = |omit: bool, args: &[&str]| {
            let omit: &[&str] = if omit { &[OMIT] } else { &[] };
            kiln(&[&[&compat, DUMP[1], "-v"], omit, args].concat())
        };
        for (writer, reader) in [(false, false), (false, true), (true, false), (true, true)] {
            let what = format!("{level} writer={writer} reader={reader}");
            let made = with(writer, &["-x", "c++-header", &header, "-o", &pch]);
            assert!(made.ok, "{what}: {}", made.stderr);
            for validate in [&[][..], &["-Xclang", "-fno-validate-pch"]] {
                let args = [validate, &[DUMP[0], DUMP[2], "-include-pch", &pch, &empty]].concat();
                let o = with(reader, &args);
                assert_eq!(o.stderr.contains(refused), writer != reader, "{what}: {}", o.stderr);
                let restored = o.stderr.contains("matches; restoring it");
                assert_eq!(restored, writer == reader, "{what}: {}", o.stderr);
                assert_eq!(bare(&o.stdout).is_some(), reader, "{what}: {}", o.stdout);
                assert_eq!(o.ok, !reader, "{what}: {}", o.stderr);
            }
            for image in [&["-fkiln-bmi-image"][..], &[]] {
                let made = with(writer, &[image, &["--precompile", &unit, "-o", &pcm]].concat());
                assert!(made.ok, "{what}: {}", made.stderr);
                let o = with(reader, &[image, &[DUMP[0], DUMP[2], &import, &user]].concat());
                let mismatch = o.stderr.contains("due to a configuration mismatch");
                assert_eq!(mismatch, writer != reader, "{what}: {}", o.stderr);
                assert_eq!(o.stderr.contains(OMIT), writer != reader, "{what}: {}", o.stderr);
                let read = o.stderr.contains("imported 'm' from its declaration image");
                assert_eq!(read, writer == reader && !image.is_empty(), "{what}: {}", o.stderr);
                if writer == reader {
                    assert_eq!(bare(&o.stdout).is_some(), reader, "{what}: {}", o.stdout);
                }
            }
        }
    }
}

/// An image of version 249 (WP-5838's) holds the keys of these completions
/// without a place, on which the self-check of a dump stops. It is refused by
/// its number, and the module is replayed from its source with every place.
/// The testing option writes such an image: without its fingerprint field and
/// with the current number, the old keys are what is read.
#[test]
fn an_image_without_completion_places_is_replayed() {
    use kiln_pp::bmi;
    let dir = scratch("completion_places_older_image");
    let path = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    let (unit, user, pcm) = (path("m.cppm"), path("use.cpp"), path("m.pcm"));
    std::fs::write(
        &unit,
        "export module m;\n\
         export template <class F> struct uf;\n\
         template <class A> struct uf<A *> { int x; };\n\
         export inline int f(uf<int *> *p) { ++p; return p[1].x; }\n",
    )
    .unwrap();
    std::fs::write(&user, "import m;\nint g(uf<int *> *p) { return f(p); }\n").unwrap();
    let import = format!("-fmodule-file=m={pcm}");
    let current = kiln_sema::MODULE_IMAGE_VERSION;
    let replayed =
        format!("replayed 'm': its declaration image version is 249, expected {current}");
    for level in LEVELS {
        let compat = format!("-fclang-compat={level}");
        let run =
            |args: &[&str]| kiln(&[&[&compat, DUMP[1], "-fkiln-bmi-image", "-v"], args].concat());
        let read = || run(&[DUMP[0], DUMP[2], &import, &user]);
        let made = run(&["--precompile", &unit, "-o", &pcm]);
        assert!(made.ok, "{level}: {}", made.stderr);
        let want = read();
        assert!(want.ok && bare(&want.stdout).is_none(), "{level}: {}", want.stderr);

        let made = run(&[OMIT, "--precompile", &unit, "-o", &pcm]);
        assert!(made.ok, "{level}: {}", made.stderr);
        let mut older = bmi::read_file(pcm.as_ref()).unwrap();
        older.fingerprint.retain(|(name, _)| name != "completion-places");
        for version in [current, 249] {
            let image = older.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
            image.bytes[..4].copy_from_slice(&version.to_le_bytes());
            std::fs::write(&pcm, bmi::write(&older)).unwrap();
            let (o, plain) = (read(), run(&[DUMP[0], &import, &user]));
            assert!(plain.ok, "{level} {version}: {}", plain.stderr);
            if version == current {
                assert!(bare(&o.stdout).is_some(), "{level}: {}", o.stdout);
                assert!(o.stderr.contains("is marked PLACE_INCOMPLETE (unplaced)"));
                continue;
            }
            for o in [&o, &plain] {
                assert!(o.ok && o.stderr.contains(&replayed), "{level}: {}", o.stderr);
            }
            assert!(positions(&o.stdout).iter().any(|l| l.contains("place=tokenless:type-query")));
            assert_eq!(positions(&o.stdout), positions(&want.stdout), "{level}");
            assert_eq!(accounts(&o.stdout), accounts(&want.stdout), "{level}");
        }
    }
}
