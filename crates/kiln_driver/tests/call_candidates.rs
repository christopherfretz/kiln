//! WP-5763: the candidates the lookups of a successful call or operator
//! found, those overload resolution did not select among them (spec/ast.md
//! §18.13.11): [basic.lookup.unqual], [basic.lookup.argdep],
//! [over.match.funcs]. The corpus files `call-candidates*.cpp` pin the dump
//! per kind of row; here the accessors, the language modes, and the ways a
//! row reaches a compile (text, precompiled header, module image, module
//! replay).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::written_refs::{
    CallCandidates, FOUND_INCOMPLETE_TEMPLATE_ID, FOUND_UNRESOLVED_USING, REF_DEPENDENT,
    TokenLessRole, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use scratch::scratch;

/// Reduced from real code. A move of `E` between the namespaces makes
/// `acme::touch` a candidate of the call; its deduction fails, and `K<int>`,
/// which it names, declares `probe`. Compilers differ on whether they
/// complete `K<int>` at the template's definition or when they try the
/// candidate, so nothing but the candidate's record tells the two apart.
const TOUCH: &str = "\
extern \"C\" [[gnu::weak]] int probe();
template <class T> struct K { friend int probe() { return 1; } };
int touch(...);
namespace acme { template <class U> auto touch(U) -> decltype(K<int>(), typename U::nope()); }
namespace NS { struct E { int v; }; }
";
const TOUCH_CALL: &str = "int f(NS::E e) { return sizeof(touch(e)); }\n";

struct Out {
    stdout: String,
    stderr: String,
}

fn kiln(dir: &Path, args: &[&str]) -> Out {
    let bin = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(bin)
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "kiln++ {args:?}:\n{stderr}");
    Out { stdout: String::from_utf8_lossy(&o.stdout).into_owned(), stderr }
}

/// The line of the call of `touch` in a dump.
fn touch_row(dump: &str) -> &str {
    let mut rows = dump.lines().filter(|l| l.contains("  'touch' -> ") && l.contains(" in=f@"));
    let row = rows.next().unwrap_or_else(|| panic!("no row of the call:\n{dump}"));
    assert_eq!(rows.next(), None, "one row");
    row
}

/// The ` cand=` field of a line, to the first space outside parentheses:
/// a name can hold one (`operator co_await`).
fn field(line: &str) -> Option<&str> {
    let f = line.split(" cand=").nth(1)?;
    let mut depth = 0;
    let end = f.find(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        c == ' ' && depth == 0
    });
    Some(&f[..end.unwrap_or(f.len())])
}

fn check_touch(dump: &str, ns: &str, how: &str) {
    let row = touch_row(dump);
    match ns {
        "acme" => {
            let c = field(row).unwrap_or_else(|| panic!("{how}: no candidates: {row}"));
            assert!(c.contains("adl(acme::touch@"), "{how}: {row}");
            assert!(!c.contains("incomplete"), "{how}: {row}");
        }
        // Only the selected function: the field is absent.
        _ => assert_eq!(field(row), None, "{how}: {row}"),
    }
}

/// The candidate whose deduction fails is on the call's row after the move
/// and not before it, at both compatibility levels and in every mode, with
/// and without substitution keys.
#[test]
fn a_candidate_whose_deduction_fails_is_listed() {
    let dir = scratch("wp5763-deduction-fails");
    for ns in ["legacy", "acme"] {
        let src = format!("{TOUCH}{TOUCH_CALL}").replace("NS", ns);
        std::fs::write(dir.join("t.cpp"), src).unwrap();
        for std in ["-std=c++17", "-std=c++20", "-std=c++23"] {
            for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
                for keys in ["-fkiln-written-refs", "-fkiln-written-ref-keys"] {
                    let out = kiln(
                        &dir,
                        &[std, compat, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"],
                    );
                    check_touch(&out.stdout, ns, &format!("{ns} {std} {compat} {keys}"));
                }
            }
        }
    }
}

/// The same for a call a compile takes from a precompiled header, from a
/// module's declaration image and from a module replayed from its source.
#[test]
fn a_carried_call_keeps_its_candidates() {
    let dir = scratch("wp5763-carried");
    let dump = ["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs"];
    for ns in ["legacy", "acme"] {
        let body = format!("{TOUCH}{TOUCH_CALL}").replace("NS", ns);
        std::fs::write(dir.join("t.h"), &body).unwrap();
        std::fs::write(dir.join("use.cpp"), "int g;\n").unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let made =
                ["-std=c++20", compat, "-fkiln-written-refs", "-x", "c++-header", "t.h", "-o"];
            kiln(&dir, &[&made[..], &["t.h.pch"]].concat());
            let text = kiln(&dir, &[&dump[..], &[compat, "-include", "t.h", "use.cpp"]].concat());
            check_touch(&text.stdout, ns, "text");
            let pch =
                kiln(&dir, &[&dump[..], &[compat, "-include-pch", "t.h.pch", "use.cpp"]].concat());
            assert!(pch.stderr.contains("matches; restoring it"), "{}", pch.stderr);
            assert_eq!(pch.stdout, text.stdout, "{ns} {compat}: through the PCH");
        }
        // An image does not take the operator of the signature (a module
        // with it is replayed), so the declaration is written without.
        let body = body.replace(
            "template <class U> auto touch(U) -> decltype(K<int>(), typename U::nope());",
            "template <class U, int = sizeof(K<int>)> typename U::nope touch(U);",
        );
        assert!(!body.contains("decltype"));
        let unit =
            body.replace("extern \"C\" [[gnu::weak]] ", "").replace("int f(", "export int f(");
        std::fs::write(dir.join("t.cppm"), format!("export module t;\n{unit}")).unwrap();
        std::fs::write(dir.join("imp.cpp"), "import t;\nint g;\n").unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            for (flag, from_image) in [("-fkiln-bmi-image", true), ("-fno-kiln-bmi-image", false)] {
                let made = ["-std=c++20", compat, flag, "-fkiln-written-refs", "--precompile"];
                kiln(&dir, &[&made[..], &["t.cppm", "-o", "t.pcm"]].concat());
                let read = ["-v", flag, "-fmodule-file=t=t.pcm", compat, "imp.cpp"];
                let used = kiln(&dir, &[&dump[..], &read[..]].concat());
                assert_eq!(
                    used.stderr.contains("imported 't' from its declaration image"),
                    from_image,
                    "{}",
                    used.stderr
                );
                check_touch(&used.stdout, ns, &format!("module, image {from_image}"));
            }
        }
    }
}

fn read<T: Send>(
    name: &str,
    src: &str,
    extra: &[&str],
    keys: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let dir = scratch(name);
    let path: PathBuf = dir.join("t.cpp");
    std::fs::write(&path, src).unwrap();
    let mut args = vec!["--target=x86_64-unknown-linux-gnu", "-fsyntax-only"];
    args.extend(extra);
    args.push(path.to_str().unwrap());
    let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = keys;
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

fn qualified(ast: &Ast, d: DeclId) -> String {
    let name = ast.decls.get(d).name().as_ident().map_or("?", |s| ast.symbols().as_str(s));
    let ns = ast.decls.get(d).ctx().filter(|&c| c != ast.tu);
    ns.map_or_else(|| name.to_owned(), |c| format!("{}::{name}", qualified(ast, c)))
}

/// The two parts of a candidate set, each by name.
type Names = (Option<Vec<String>>, Option<Vec<String>>);

fn names(ast: &Ast, c: Option<CallCandidates<'_>>) -> Option<Names> {
    let part = |s: Option<kiln_ast::written_refs::FoundSet<'_>>| {
        s.map(|s| s.decls.iter().map(|e| qualified(ast, e.decl)).collect::<Vec<_>>())
    };
    c.map(|c| {
        assert_eq!(c.incomplete(), 0);
        (part(c.ordinary), part(c.argument_dependent))
    })
}

fn main_rows(fe: &FrontEnd<'_, '_>, name: &str) -> Vec<Option<Names>> {
    let ast = fe.ast;
    let refs = &ast.written_refs;
    let called = |id: WrittenRefId| {
        let r = refs.get(id);
        r.flags & REF_DEPENDENT == 0
            && r.entity.is_some_and(|d| qualified(ast, d).rsplit("::").next() == Some(name))
            && ast
                .decls
                .get(r.enclosing.unwrap_or(ast.tu))
                .name()
                .as_ident()
                .is_some_and(|s| ast.symbols().as_str(s).starts_with("use"))
    };
    refs.iter()
        .filter(|&(id, _)| called(id))
        .map(|(id, _)| names(ast, refs.call_candidates(id)))
        .collect()
}

/// "Only the selected candidate" and "not recorded" are two answers: a call
/// of a class member function, a constructor call and a name that is not
/// called have no set at all.
#[test]
fn not_recorded_is_not_only_the_selected() {
    let src = "\
namespace n { struct E {}; int only(E); int two(E); int two(int); }
struct M { int mem(int); int mem(long); M(int); M(long); static int stat(int); int in() { return mem(1); } };
int use1() { return only(n::E{}); }
int use2() { return two(n::E{}); }
int use3(M m) { return m.mem(1); }
int use4() { return M::stat(1); }
int (*use5)(n::E) = &n::only;
int use6() { return n::two(1); }
int use7() { return (n::two)(1); }
";
    read("wp5763-not-recorded", src, &["-std=c++20"], false, |fe| {
        let list = |n: &[&str]| Some(n.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        // `n::only` of `use5` is not called.
        let only = main_rows(fe, "only");
        assert_eq!(only, [Some((list(&[]), list(&["n::only"]))), None]);
        let two = main_rows(fe, "two");
        // A qualified name and a parenthesized one: no argument-dependent
        // lookup, which `None` says.
        let qualified = Some((list(&["n::two", "n::two"]), None));
        assert_eq!(
            two,
            [Some((list(&[]), list(&["n::two", "n::two"]))), qualified.clone(), qualified]
        );
        assert_eq!(main_rows(fe, "mem"), [None]);
        assert_eq!(main_rows(fe, "stat"), [None]);
    });
}

/// Beside a member function template with the same parameters but another
/// return type, g++ finds and tries the one a using-declaration names, and
/// clang and kiln take it as hidden. A member call has no record, so its
/// row says that nothing is known, never that the set is complete.
#[test]
fn a_member_beside_a_using_declaration_is_not_recorded() {
    let src = "\
struct E {};
struct B { template <class U> int touch(U); template <class U> static int stat(U); };
struct D : B {
  using B::touch;
  using B::stat;
  template <class U> long touch(U);
  template <class U> static long stat(U);
  int use_in(E e) { return sizeof(touch(e)) + sizeof(stat(e)); }
};
int use_out(D d, E e) { return sizeof(d.touch(e)) + sizeof(D::stat(e)); }
";
    for std in ["-std=c++17", "-std=c++20", "-std=c++23"] {
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            read("wp5763-using", src, &[std, compat], false, |fe| {
                assert_eq!(main_rows(fe, "touch"), [None, None], "{std} {compat}");
                assert_eq!(main_rows(fe, "stat"), [None, None], "{std} {compat}");
            });
        }
    }
}

/// Three more programs that a move of `E` from `legacy` to `acme` changes
/// without a trace in any other field of the call's row: the candidate is
/// tried and not selected, and its trial completes a class that defines
/// `probe` ([temp.inst]). Each row of `touch` that resolved
/// lists `acme::touch` after the move and not before it.
#[test]
fn a_move_that_changes_the_program_changes_the_record() {
    /// The parameter's constructor template completes the class
    /// ([over.best.ics]): the constructor has no record, its cause has.
    const CONSTRUCTOR: &str = "\
template <class T> struct K { friend int probe() { return 1; } };
struct Dst { template <class T, int = sizeof(K<T>)> Dst(T); };
namespace NS { struct E { int v; }; }
int touch(...);
int touch(NS::E);
namespace acme { int touch(Dst); }
int x = sizeof(touch(NS::E{}));
";
    /// The call stands in the signature of candidates of `outer` that are
    /// not selected; the first one is viable.
    const LOSER: &str = "\
template <class T> struct K { friend int probe() { return 1; } };
int touch(...);
namespace acme { int touch(const K<int> &); }
namespace NS { struct E { int v; }; }
template <class T, int = sizeof(touch(T{}))> int outer(T, long);
template <class T, int = sizeof(touch(T{}))> typename T::none outer(T, int);
int outer(NS::E, int);
int x = sizeof(outer(NS::E{}, 'c'));
";
    /// The call fails inside a substitution: a row with keys on only.
    const FAILED: &str = "\
template <class T> struct K { friend int probe() { return 1; } K(T *, T *); };
int touch(int *);
namespace acme { int touch(const K<int> &); int touch(int *, int); }
namespace NS { struct E { int v; }; }
template <class T> auto can(T t, int) -> decltype(touch(t), 1);
template <class T> char can(T, long);
int x = sizeof(can(NS::E{}, 0));
";
    let dir = scratch("wp5763-moves");
    // The call resolves; the substitution around it fails afterwards.
    let viable = "template <class T, int = sizeof(touch(T{}))> int outer(T, long);\n";
    let failing = LOSER.replace(viable, "");
    assert_ne!(failing, LOSER);
    for (what, program, keys) in [
        ("failing candidate", failing.as_str(), "-fkiln-written-ref-keys"),
        ("constructor", CONSTRUCTOR, "-fkiln-written-refs"),
        ("losing candidate", LOSER, "-fkiln-written-refs"),
        ("failed call", FAILED, "-fkiln-written-ref-keys"),
    ] {
        for std in ["-std=c++17", "-std=c++20", "-std=c++23"] {
            for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
                let rows = |ns: &str| {
                    std::fs::write(dir.join("t.cpp"), program.replace("NS", ns)).unwrap();
                    let args =
                        [std, compat, keys, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"];
                    let dump = kiln(&dir, &args).stdout;
                    let rows = dump.lines().filter(|l| l.contains("  expr  'touch' "));
                    let rows = rows.filter(|l| l.contains(" adl-ns="));
                    rows.map(str::to_owned).collect::<Vec<_>>()
                };
                let (before, after) = (rows("legacy"), rows("acme"));
                assert!(!before.is_empty() && !after.is_empty(), "{what} {std} {compat}");
                let lists = |l: &String| l.contains("acme::touch@");
                assert!(!before.iter().any(lists), "{what} {std} {compat}: {before:#?}");
                assert!(after.iter().all(lists), "{what} {std} {compat}: {after:#?}");
            }
        }
    }
}

/// Every call outside the record (spec/ast.md §18.13.11, "`None` is not
/// recorded"): no row of these lines has an answer, whether its lookup
/// found one function or two.
#[test]
fn a_call_outside_the_record_has_no_answer() {
    let head = "\
namespace std { using size_t = decltype(sizeof(0)); }
namespace n { struct E {}; int fn(E); int fn(int); }
struct M {
  M(int); M(long); operator int() const; operator long() const;
  int mem(int); int mem(long); static int stat(int); static int stat(long);
  int operator()(int); int operator()(long); int operator[](int); int operator[](long);
  M *operator->(); M &operator=(int); M &operator=(long);
  void *operator new(std::size_t); void *operator new(std::size_t, int); void operator delete(void *);
  int in();
};
template <class T> struct G { G(T); G(T, int); };
G(int, int) -> G<long>;
int operator\"\"_x(unsigned long long);
int operator\"\"_x(long double);
";
    // The construct, and the spelling its row stands at.
    let lines = [
        ("int M::in() { return mem(1); }", "mem"),
        ("int c1(M m) { return m.mem(1); }", "mem"),
        ("int c2() { return M::stat(1); }", "stat"),
        ("int c3(M m) { return m(1); }", "(1"),
        ("int c4(M m) { return m[1]; }", "[1"),
        ("int c5(M m) { return m->mem(1); }", "->"),
        ("void c6(M m) { m = 1; }", "= 1"),
        ("M c7() { return M(1); }", "M(1"),
        ("void *c8() { return new (1) M(1); }", "new"),
        ("void c9(M *p) { delete p; }", "delete"),
        ("G c10(1, 1);", "G"),
        ("int c11() { return 1_x; }", "_x"),
        ("int c12(M m) { return m.operator int(); }", "operator"),
        ("int (*c13)(n::E) = &n::fn;", "fn"),
        ("template <class T> int c14(T t) { return fn(t); }", "fn"),
    ];
    let mut src = head.to_owned();
    let mut at = Vec::new();
    for (line, name) in lines {
        // The call, not a parameter or the declared name before it.
        at.push((line, src.len() + line.rfind(name).unwrap(), src.len()..src.len() + line.len()));
        src.push_str(line);
        src.push('\n');
    }
    read("wp5763-outside", &src, &["-std=c++20"], false, |fe| {
        let refs = &fe.ast.written_refs;
        let offset = |l| fe.sm.file_and_offset(l).map(|(_, o)| o as usize);
        for (line, name, range) in at {
            let here = |l| offset(l).is_some_and(|o| range.contains(&o));
            let rows: Vec<_> = refs.iter().filter(|(_, r)| here(r.range.lo)).collect();
            assert!(rows.iter().any(|(_, r)| offset(r.range.lo) == Some(name)), "no row: {line}");
            for (id, r) in rows {
                assert_eq!(refs.call_candidates(id), None, "{line}: {r:?}");
            }
        }
    });
}

/// A call in a template whose name is qualified or parenthesized makes no
/// argument-dependent lookup in the instantiation. Its rows have no answer:
/// the candidates are those of the entry's definition-context set, which
/// `found_at_definition` returns.
#[test]
fn a_dependent_call_without_argument_dependent_lookup() {
    let src = "\
namespace n { struct E {}; int fn(E); int fn(int); }
using n::fn;
template <class T> int use1(T t) { return fn(t); }
template <class T> int use2(T t) { return n::fn(t); }
template <class T> int use3(T t) { return (fn)(t); }
template <class T> struct Base { static int fn(T); };
template <class T> struct With : Base<T> {
  using Base<T>::fn;
  int use4(T t) { return fn(t); }
};
int x = use1(n::E{}) + use2(n::E{}) + use3(n::E{});
int y = With<n::E>{}.use4({});
";
    read("wp5763-dependent", src, &["-std=c++20"], true, |fe| {
        let (ast, refs) = (fe.ast, &fe.ast.written_refs);
        let both = Some(vec!["n::fn".to_owned(); 2]);
        let mut seen = Vec::new();
        for (_, r) in refs.specs() {
            let Some(function) = refs.get(r.entry).enclosing else { continue };
            let function = qualified(ast, function);
            let fn_named = r.entity.is_some_and(|d| qualified(ast, d).ends_with("::fn"));
            if !fn_named || !function.contains("use") {
                continue;
            }
            let at_definition = refs.found_at_definition(r.entry).unwrap();
            let using = function == "With::use4";
            assert_eq!(at_definition.decls.len(), if using { 1 } else { 2 });
            assert_eq!(at_definition.flags & FOUND_UNRESOLVED_USING != 0, using);
            assert_eq!(refs.call_candidates(r.entry), None, "a dependent entry");
            seen.push((function, names(ast, refs.spec_call_candidates(r))));
        }
        seen.sort();
        assert_eq!(
            seen,
            [
                // The using-declarator can name a class member, and does: no
                // argument-dependent lookup ([basic.lookup.argdep]/1).
                ("With::use4".to_owned(), None),
                ("use1".to_owned(), Some((both.clone(), both))),
                ("use2".to_owned(), None),
                ("use3".to_owned(), None),
            ]
        );
    });
}

/// The cause a program shows on the accessor's answer, on a main row and on
/// one instantiation of two: an explicit template argument whose namespace
/// is not searched. The answers with the other causes are made by hand in
/// `kiln_ast` (`every_cause_is_answered`): a lost declaration and a missing
/// record are not to be had from a program.
#[test]
fn an_incomplete_set_says_why() {
    let src = "\
namespace n { struct E {}; int fn(E); }
int take(void (*)(int));
template <class T> void tf(int);
int main_row = take(&tf<n::E>);
template <class T> int by_template_id(T) { return take(&tf<T>); }
int a = by_template_id(n::E{}) + by_template_id(0);
";
    read("wp5763-causes", src, &["-std=c++20"], false, |fe| {
        let (ast, refs) = (fe.ast, &fe.ast.written_refs);
        let named = |d: Option<DeclId>, n: &str| d.is_some_and(|d| qualified(ast, d) == n);
        let main = refs.iter().filter(|(_, r)| r.flags & REF_DEPENDENT == 0);
        let main: Vec<u8> = main
            .filter(|(_, r)| named(r.entity, "take"))
            .map(|(id, _)| refs.call_candidates(id).unwrap().incomplete())
            .collect();
        assert_eq!(main, [FOUND_INCOMPLETE_TEMPLATE_ID]);
        let rows = refs.specs().filter(|(_, r)| named(r.entity, "take"));
        let mut rows: Vec<u8> =
            rows.map(|(_, r)| refs.spec_call_candidates(r).unwrap().incomplete()).collect();
        rows.sort_unstable();
        assert_eq!(rows, [0, FOUND_INCOMPLETE_TEMPLATE_ID]);
        assert_eq!(refs.incomplete_candidate_rows(), [0, 0, 2]);
    });
}

/// No number of calls between a resolution and its row loses the record:
/// the body of a range-based `for` stands between its five calls and their
/// rows, the definition of a defaulted comparison between a use and its
/// row. A long operator chain, a macro's operators at one location and a
/// structured binding of many elements have nothing in between.
#[test]
fn no_number_of_calls_loses_a_record() {
    const CALLS: usize = 150;
    let chain = " << 1".repeat(CALLS);
    let body = "s << i; ".repeat(CALLS);
    let list = |f: &dyn Fn(usize) -> String| (0..CALLS).map(f).collect::<Vec<_>>().join(", ");
    let members = list(&|i| format!("m{i}"));
    let names = list(&|i| format!("v{i}"));
    let src = format!(
        "\
namespace std {{
using size_t = decltype(sizeof(0));
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
}}
namespace n {{
struct S {{}};
S &operator<<(S &, int);
S &operator<<(S &, long);
struct It {{ int *p; }};
int &operator*(It);
It &operator++(It &);
bool operator!=(It, It);
It begin(S &);
It end(S &);
struct E {{ int v; }};
bool operator==(E, E);
struct Many {{}};
template <int I> int get(Many);
struct Big {{
  E {members};
  friend bool operator==(const Big &, const Big &) = default;
}};
}}
template <> struct std::tuple_size<n::Many> {{ static constexpr int value = {CALLS}; }};
template <std::size_t I> struct std::tuple_element<I, n::Many> {{ using type = int; }};
void use1(n::S &s) {{ s{chain}; }}
template <class T> void use2(T &s) {{ s{chain}; }}
void use3(n::S &s) {{ for (int &i : s) {{ {body} }} }}
template <class T> void use4(T &s) {{ for (int &i : s) {{ {body} }} }}
#define FOUR(x) (x << 1), (x << 2L), (x << 1) << 2, (x << 3)
#define TWENTY(x) FOUR(x), FOUR(x), FOUR(x), FOUR(x), FOUR(x)
void use5(n::S &s) {{ TWENTY(s), TWENTY(s), TWENTY(s), TWENTY(s); }}
bool use6(n::Big a, n::Big b) {{ return a == b; }}
void use7() {{ auto [{names}] = n::Many{{}}; }}
template <class T> void use8() {{ auto [{names}] = T{{}}; }}
void all(n::S &s) {{ use2(s); use4(s); use8<n::Many>(); }}
"
    );
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for keys in [false, true] {
            read("wp5763-many", &src, &["-std=c++20", compat], keys, |fe| {
                let refs = &fe.ast.written_refs;
                assert_eq!(refs.incomplete_candidate_rows(), [0, 0, 0], "{compat} {keys}");
                let answered = |role: fn(TokenLessRole) -> bool| {
                    let rows = refs.token_less_entries().filter(|(_, r)| role(r.role));
                    rows.filter(|&(id, _)| refs.token_less_call_candidates(id).is_some()).count()
                };
                // Two loops of five calls, two bindings, the members.
                assert_eq!(
                    answered(|r| {
                        matches!(
                            r,
                            TokenLessRole::RangeBegin
                                | TokenLessRole::RangeEnd
                                | TokenLessRole::RangeNe
                                | TokenLessRole::RangeInc
                                | TokenLessRole::RangeDeref
                        )
                    }),
                    10
                );
                assert_eq!(answered(|r| matches!(r, TokenLessRole::DefaultedCmpMember)), CALLS);
                assert_eq!(answered(|r| matches!(r, TokenLessRole::Get)), 2 * CALLS);
            });
        }
    }
}

/// Two programs whose value a move of `Info` from `legacy` to `acme`
/// changes: before it the trial of `legacy::touch` completes `K<int>`, which
/// instantiates `St<int>::v` ahead of `St<long>::v`, and the two initialize
/// in that order ([temp.point], [basic.start.dynamic]/1 leaves it open;
/// kiln, clang and g++ all use the order of instantiation). The selected
/// function is `::touch` each time.
#[test]
fn a_move_that_changes_the_value_changes_the_record() {
    const HEAD: &str = "\
inline int n = 7;
template <class T> struct St { static int v; };
template <class T> int St<T>::v = (n = sizeof(T) == 4 ? 7 : 50);
template <class T> struct K { char c[&St<T>::v ? 1 : 2]; };
int touch(...);
";
    /// Not viable: no conversion to the parameter's type.
    const CONVERSION: &str = "\
namespace legacy { int touch(const K<int> &); }
namespace NS { struct Info { int v; }; }
static_assert(sizeof(touch(NS::Info{})) == 4, \"\");
int *b = &St<long>::v;
int *a = &St<int>::v;
int z = sizeof(K<int>);
int main() { return n; }
";
    /// Deduction fails after the default argument was instantiated.
    const DEDUCTION: &str = "\
template <class T, int> struct with { using type = T; };
namespace legacy {
template <class T, int = sizeof(K<typename with<T, int(sizeof(T))>::type>)>
typename T::none touch(const T &);
}
namespace NS { struct Info { int v; }; }
int n1 = sizeof(touch(NS::Info{}));
decltype(touch(NS::Info{})) n2 = 0;
bool n3 = noexcept(touch(NS::Info{}));
int *b = &St<long>::v;
int *a = &St<NS::Info>::v;
int z = sizeof(K<NS::Info>);
int main() { return n; }
";
    let dir = scratch("wp5763-value");
    for (what, program, calls) in [("conversion", CONVERSION, 1), ("deduction", DEDUCTION, 3)] {
        for std in ["-std=c++17", "-std=c++23"] {
            for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
                for (ns, value) in [("legacy", 50), ("acme", 7)] {
                    let how = format!("{what} {std} {compat} {ns}");
                    let src = format!("{HEAD}{}", program.replace("NS", ns));
                    std::fs::write(dir.join("t.cpp"), src).unwrap();
                    let base = [std, compat, "-w", "t.cpp"];
                    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
                    let dump = kiln(&dir, &[&base[..], &dump].concat()).stdout;
                    let rows: Vec<_> =
                        dump.lines().filter(|l| l.contains("  expr  'touch' -> touch@")).collect();
                    assert_eq!(rows.len(), calls, "{how}:\n{dump}");
                    for row in rows {
                        let listed = field(row).is_some_and(|c| {
                            assert!(!c.contains("incomplete"), "{how}: {row}");
                            c.contains("+adl(legacy::touch@")
                        });
                        assert_eq!(listed, ns == "legacy", "{how}: {row}");
                    }
                    kiln(&dir, &[&base[..], &["-o", "t.out"]].concat());
                    let ran = Command::new(dir.join("t.out")).status().unwrap();
                    assert_eq!(ran.code(), Some(value), "{how}");
                }
            }
        }
    }
}

/// What a row does not list although overload resolution considered it: an
/// operand class's member operators and the built-in candidates
/// ([over.match.oper]/3), and the constructors tried to convert an argument
/// to a candidate's parameter ([over.best.ics]).
#[test]
fn members_builtins_and_constructors_are_not_listed() {
    let src = "\
template <class T> struct K { K(const T &); };
struct OS { OS &operator<<(int); OS &operator<<(const void *); };
namespace n {
struct E { int v; operator int() const; bool operator==(int) const; };
bool operator==(const E &, const E &);
template <class T> bool operator==(const K<T> &, const E &);
OS &operator<<(OS &, const E &);
struct C { int v; };
}
OS &operator<<(OS &, const K<int> &);
struct Conv { Conv(const n::C &); template <class T> Conv(const K<T> &); };
int take(const Conv &);
int take(...);
bool use1(n::E a) { return a == a; }
OS &use2(OS &os, n::E a) { return os << a; }
int use3() { return take(n::C{}); }
";
    for std in ["-std=c++17", "-std=c++20"] {
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            read("wp5763-not-listed", src, &[std, compat], false, |fe| {
                let refs = &fe.ast.written_refs;
                let mut seen = Vec::new();
                for (id, _) in refs.iter() {
                    if let Some((ord, adl)) = names(fe.ast, refs.call_candidates(id)) {
                        seen.push((ord.unwrap_or_default(), adl.unwrap_or_default()));
                    }
                }
                let list = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
                assert_eq!(
                    seen,
                    [
                        (list(&[]), list(&["n::?", "n::?"])),
                        // The namespace of `OS`, the global one, is searched too.
                        (list(&["?"]), list(&["?", "n::?"])),
                        (list(&["take", "take"]), list(&[])),
                    ],
                    "{std} {compat}"
                );
            });
        }
    }
}

/// A `co_await` where none is allowed ends before its operator is resolved:
/// the row has no record of the lookups, and says so. It is never an empty
/// set without a mark, which would read as "no candidate".
#[test]
fn an_await_that_is_not_resolved_says_incomplete() {
    let head = "\
namespace std {
template <class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class = void> struct coroutine_handle {
  static coroutine_handle from_address(void *) noexcept;
  operator coroutine_handle<>() const noexcept;
};
}
namespace n {
struct A { bool await_ready() noexcept; void await_suspend(std::coroutine_handle<>) noexcept; void await_resume() noexcept; };
struct B {};
A operator co_await(B);
}
struct job { struct promise_type {
  job get_return_object();
  n::A initial_suspend() noexcept;
  n::A final_suspend() noexcept;
  void return_void();
  void unhandled_exception();
}; };
";
    let dir = scratch("wp5763-await");
    let bin = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    for (what, line) in [
        ("handler", "job f() { try {} catch (...) { co_await n::A{}; } }"),
        ("outside a function", "int x = co_await n::A{};"),
        ("unevaluated", "job f() { (void)sizeof(co_await n::A{}); co_return; }"),
    ] {
        std::fs::write(dir.join("t.cpp"), format!("{head}{line}\n")).unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let out = Command::new(&bin)
                .args(["-std=c++20", compat, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"])
                .current_dir(&dir)
                .output()
                .unwrap();
            assert!(!out.status.success(), "{what}: accepted");
            let dump = String::from_utf8_lossy(&out.stdout).into_owned();
            let row = dump.lines().find(|l| l.contains("'co_await' -> (unresolved)"));
            let row = row.unwrap_or_else(|| panic!("{what} {compat}: no row:\n{dump}"));
            let set = field(row).unwrap_or_else(|| panic!("{what} {compat}: no field: {row}"));
            assert!(set.ends_with("+incomplete:unrecorded"), "{what} {compat}: {row}");
        }
    }
}
