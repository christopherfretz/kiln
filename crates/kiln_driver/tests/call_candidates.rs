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
    CallCandidates, FOUND_INCOMPLETE_DEPTH, FOUND_INCOMPLETE_TEMPLATE_ID,
    FOUND_INCOMPLETE_UNSEARCHED, FOUND_UNRESOLVED_USING, REF_DEPENDENT, TokenLessRole,
    WrittenRefId,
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
        assert_eq!(refs.incomplete_candidate_rows(), [0, 0, 2, 0, 0]);
    });
}

/// The causes on the one main row of `touch` or of `operator+` in `src`, at
/// both levels.
fn causes(what: &str, src: &str) -> u8 {
    gaps(what, src).0
}

/// [`causes`] with the places left unsearched, in their order.
fn gaps(what: &str, src: &str) -> (u8, String) {
    let at = |compat| {
        read("wp5763-gaps", src, &["-std=c++20", compat], false, |fe| {
            let (ast, refs) = (fe.ast, &fe.ast.written_refs);
            let plus = |d| {
                let n = ast.decls.get(d).name();
                n == kiln_ast::names::DeclName::operator(kiln_ast::names::OverloadedOperator::Plus)
            };
            let here = |d: Option<DeclId>| {
                d.is_some_and(|d| plus(d) || qualified(ast, d).rsplit("::").next() == Some("touch"))
            };
            let rows = refs.iter().filter(|(_, r)| here(r.entity));
            let sets: Vec<(u8, String)> = rows
                .filter_map(|(id, _)| refs.call_candidates(id))
                .map(|c| {
                    let place = |&d| if d == ast.tu { "::".to_owned() } else { qualified(ast, d) };
                    let places: Vec<String> = c.unsearched.iter().map(place).collect();
                    (c.incomplete(), places.join(" "))
                })
                .collect();
            assert_eq!(sets.len(), 1, "{what}: one call");
            sets.into_iter().next().unwrap()
        })
    };
    let set = at("-fclang-compat=22");
    assert_eq!(at("-fclang-compat=19"), set, "{what}: level 19");
    let marked = set.0 & FOUND_INCOMPLETE_UNSEARCHED != 0;
    assert!(marked || set.1.is_empty(), "{what}: places without the mark");
    set
}

/// The walk over an argument's type stops at 64 steps, two per nested
/// template argument: 32 are whole. Deeper, the namespace of the innermost
/// one is not searched, which the set says, for a call and an operator. The
/// type of a function template in an overload set has the same limit.
#[test]
fn a_type_nested_past_the_limit_is_marked() {
    let head = "\
struct Any { template <class T> Any(const T &); };
int touch(...);
int operator+(Any, Any);
namespace acme { struct E {}; template <class T> struct Box {}; int touch(E, int); int operator+(E, int); }
template <class T> struct W {};
template <int N> struct Nest { using type = W<typename Nest<N - 1>::type>; };
template <> struct Nest<0> { using type = acme::E; };
";
    let set = |n: usize| {
        let (open, close) = ("W<".repeat(n), ">".repeat(n));
        // The namespaces of the parameter types themselves are associated.
        format!(
            "namespace acme {{ template <class T> void od({open}Box<T>{close}, ::W<E>); void od(int); }}\n\
             int touch(void (*)(int));\nint a = touch(acme::od);\n"
        )
    };
    for (depth, cause) in [(31, 0), (32, 0), (33, FOUND_INCOMPLETE_DEPTH)] {
        let call = format!("{head}int a = touch(Nest<{depth}>::type{{}});\n");
        assert_eq!(causes("call", &call), cause, "a call at depth {depth}");
        let oper = format!("{head}int a = Nest<{depth}>::type{{}} + 1;\n");
        assert_eq!(causes("operator", &oper), cause, "an operator at depth {depth}");
        // The function type is a step, and `Box<T>` is nested in the rest.
        let inner = format!("{head}{}", set(depth - 2));
        assert_eq!(causes("overload set", &inner), cause, "an overload set at depth {depth}");
    }
}

/// [basic.lookup.argdep]/3, overload-set arguments: g++ 13, 14 and 16 search
/// the namespace of a class template that the type of a function template in
/// the set names, and the class whose non-static member functions the set
/// is; clang 19 and 22 and kiln do not. The set of a call that this leaves
/// short says so; one that g++ searches no further is whole.
#[test]
fn an_overload_set_that_names_more_is_marked() {
    const HEAD: &str = "\
int touch(...);
int touch(void (*)(int), int);
namespace acme { struct E {}; template <class T> struct Box { enum e {}; }; int touch(E); }
int touch(void (*)(acme::Box<int>), long);
struct Any {};
int operator+(Any, void (*)(acme::Box<int>));
template <class T> struct W {};
template <class T, class U> struct Two {};
template <class T, template <class> class U> struct Temp {};
struct O { template <class T> struct V {}; };
struct G {};
void od(int);
namespace n {
struct S { void m(int); void m(long); template <class T> void one(T); template <class T> auto deduced(T) { return 1; } static void s(int); static void s(long); static void mix(int); void mix(long); };
struct D : S {};
}
int touch(void (n::S::*)(int), int);
";
    let marked = [
        ("template <class T> void od(acme::Box<T>);", "touch(od, 1)", "acme"),
        ("template <class T> void od(acme::Box<T>);", "touch(&od, 1)", "acme"),
        ("template <class T> void od(acme::Box<T>);", "touch((&(od)), 1)", "acme"),
        ("template <class T> void od(const acme::Box<T> *);", "touch(od, 1)", "acme"),
        ("template <class T> acme::Box<T> &od(T);", "touch(od, 1)", "acme"),
        ("template <class T> void od(W<acme::Box<T>>);", "touch(od, 1)", ":: acme"),
        ("template <class... T> void od(acme::Box<T>...);", "touch(od, 1)", "acme"),
        ("template <class T, int N> void od(acme::Box<T> (&)[N]);", "touch(od, 1)", "acme"),
        ("template <int N> void od(acme::E (&)[N]);", "touch(od, 1)", "acme acme::E"),
        ("template <class T> void od(Two<T, acme::E>);", "touch(od, 1)", ":: acme acme::E"),
        ("template <class T> void od(Temp<T, acme::Box>);", "touch(od, 1)", ":: acme"),
        (
            "template <class T> using A = acme::Box<T>; template <class T> void od(A<T>);",
            "touch(od, 1)",
            "acme",
        ),
        (
            "namespace n { void od(int); template <class T> void od(O::V<T>); }",
            "touch(n::od, 1)",
            ":: O",
        ),
        ("template <class T> void one(acme::Box<T>);", "touch(one, 1)", "acme"),
        ("template <class T> void one(acme::Box<T>);", "Any{} + one", "acme"),
        ("", "touch(&n::S::m, 1)", "n n::S"),
        ("", "touch(&n::D::m, 1)", "n n::S"),
        ("", "touch(&n::S::one, 1)", "n n::S"),
        ("", "touch(&n::S::deduced<int>, 1)", "n n::S"),
        // The static one is meant; g++ takes the class of the other all the same.
        ("", "touch(n::S::mix, 1)", "n n::S"),
        ("", "touch(&n::S::mix, 1)", "n n::S"),
    ];
    let whole = [
        ("template <class T> void od(T, T *);", "touch(od, 1)"),
        ("template <class T> void od(typename acme::Box<T>::e);", "touch(od, 1)"),
        ("template <template <class> class U> void od(U<acme::E>);", "touch(od, 1)"),
        ("template <class T> void od(T) noexcept(sizeof(acme::Box<T>) > 0);", "touch(od, 1)"),
        ("template <class T = acme::E> void od(T *);", "touch(od, 1)"),
        ("", "touch(n::S::s, 1)"),
        ("", "touch(&n::S::s, 1)"),
        // Its type is known before the lookup, and names the class.
        ("", "touch(&n::S::one<int>, 1)"),
        // Another operand has the namespace searched already.
        ("void od(acme::E); template <class T> void od(acme::Box<T>);", "touch(od, 1)"),
    ];
    let set = |decls: &str, call: &str| gaps(call, &format!("{HEAD}{decls}\nint a = {call};\n"));
    for (decls, call, places) in marked {
        let want = (FOUND_INCOMPLETE_UNSEARCHED, places.to_owned());
        assert_eq!(set(decls, call), want, "{decls} {call}");
    }
    for (decls, call) in whole {
        assert_eq!(set(decls, call), (0, String::new()), "{decls} {call}");
    }
}

/// A function type names a class of `std`: `std` is the one place left
/// unsearched, whatever inline namespaces the library has in it (WP-6865).
#[test]
fn the_places_left_unsearched_are_named() {
    let program = "\
#include <ostream>
namespace legacy { struct Log { Log& operator<<(std::ostream& (*)(std::ostream&)); }; }
void f(legacy::Log& l) { l << std::endl; }
";
    let dir = scratch("wp6865-program");
    std::fs::write(dir.join("t.cpp"), program).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for lib in ["-stdlib=libstdc++", "-stdlib=libc++"] {
            let args = ["-std=c++17", compat, lib, "-fsyntax-only", "-fkiln-dump-written-refs"];
            let out = kiln(&dir, &[&args[..], &["t.cpp"]].concat());
            let line = out.stdout.lines().find(|l| l.starts_with("3:28-3:30 ")).unwrap();
            let (_, set) = line.split_once(" cand=").unwrap();
            let (cand, places) = set.split_once(" unsearched=").unwrap();
            assert_eq!(cand, "ord()+incomplete:unsearched", "{compat} {lib}");
            assert!(places.starts_with("std@") && !places.contains(','), "{lib}: {places}");
        }
    }
}

/// The call can be rejected because the overload set has no target.
/// Its lookup still has a row, including the places ADL did not search.
fn check_unsearched_overload(src: &str, expected: &[&str]) {
    let dir = scratch("wp6865-overload");
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    let bin = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let out = Command::new(&bin)
            .args(["-std=c++20", compat, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"])
            .current_dir(&dir)
            .output()
            .unwrap();
        let dump = String::from_utf8_lossy(&out.stdout);
        let row = dump.lines().find(|l| l.contains("expr  'g' -> ")).expect("row of g");
        assert!(row.contains("+incomplete:unsearched"), "{compat}: {row}");
        let places = row.split_once(" unsearched=").map_or_else(Vec::new, |(_, list)| {
            list.split(',').map(|s| s.split_once('@').unwrap().0).collect()
        });
        assert_eq!(places, expected, "{compat}: {row}\n{src}");
    }
}

/// [basic.lookup.argdep]/3: a closure reached only in the named walk
/// also brings its lambda-expression's namespace (WP-6865).
#[test]
fn an_alias_closure_named_by_an_overload_brings_its_text_namespace() {
    const HEAD: &str = "\
namespace al { template<class T> using L = decltype([]{}); }
namespace user { using C = al::L<int>; }
namespace lib { template<class T, class U> struct W {}; }
";
    for (base, ty, places) in [
        ("", "C", &["lib", "user", "al", "(anonymous)"][..]),
        (
            "namespace user { struct E : C {}; }",
            "E",
            &["lib", "user", "al", "user::E", "(anonymous)"],
        ),
    ] {
        let src = format!(
            "{HEAD}{base}
namespace lib {{ template<class T> void f2(W<T, user::{ty}>*) {{}} }}
namespace al {{ void g(void(*)(lib::W<int, user::{ty}>*)) {{}} }}
void g(...);
void h() {{ g(lib::f2); }}
"
        );
        check_unsearched_overload(&src, places);
    }
    let member = format!(
        "{HEAD}namespace lib {{ struct S {{ template<class T> void m(W<T, user::C>*) {{}} }}; }}
void g(...);
void h() {{ g(&lib::S::m); }}
"
    );
    check_unsearched_overload(&member, &["lib", "user", "al", "(anonymous)", "lib::S"]);
}

/// A lambda in an alias template is declared at the use of the alias.
/// Its body can return a closure whose immediate owner leads back to
/// that use, even through a local class (WP-6876).
#[test]
fn a_nested_closure_named_by_an_overload_brings_the_alias_namespace() {
    for (expr, classes) in [
        ("[]{ return []{}; }()", "(anonymous)@1:64,(anonymous)@1:53"),
        ("[]{ auto x = []{}; return x; }()", "(anonymous)@1:66,(anonymous)@1:53"),
        ("[]{ return []{ return []{}; }(); }()", "(anonymous)@1:75,(anonymous)@1:64"),
        (
            "[]{ struct S { static auto f() { return []{}; } }; return S::f(); }()",
            "(anonymous)@1:93,S@1:64",
        ),
        ("[x = []{}]{ return x; }()", "(anonymous)@1:58"),
    ] {
        let src = format!("\
namespace al {{ template<class T> using L = decltype({expr}); }}
namespace user {{ using C = al::L<int>; }}
namespace lib {{ template<class, class> struct W {{}}; template<class T> void f2(W<T, user::C>*) {{}} }}
namespace al {{ void g(void(*)(lib::W<int, user::C>*)) {{}} }}
void g(void(*)(lib::W<char, user::C>*)) {{}}
void h() {{ g(lib::f2); }}
");
        let dir = scratch("wp6876-overload");
        std::fs::write(dir.join("t.cpp"), src).unwrap();
        let expected =
            format!("+incomplete:unsearched unsearched=lib@3:11,user@2:11,al@1:11,{classes}");
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let out = kiln(
                &dir,
                &["-std=c++20", compat, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"],
            );
            let row =
                out.stdout.lines().find(|l| l.contains("expr  'g' -> g@5:6 ")).expect("call of g");
            assert!(row.ends_with(&expected), "{compat} {expr}: {row}");
        }
    }
}

/// Read the call of the global g at both compatibility levels (WP-6876).
fn check_closure_call(src: &str, check: impl Fn(&str) -> bool) {
    let dir = scratch("wp6876-closure");
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let out = kiln(
            &dir,
            &["-std=c++20", compat, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"],
        );
        let row = out.stdout.lines().find(|l| l.contains("expr  'g' -> g@")).expect("call of g");
        assert!(check(row), "{compat}: {row}\n{src}");
    }
}

#[test]
fn a_closure_in_a_lambda_type_parameter_default_uses_the_alias_site() {
    let direct = "\
namespace al { template<class T> using L = decltype([]<class U = decltype([]{})>() { return U{}; }()); }
namespace user { using C = al::L<int>; }
namespace al { char g(user::C) { return 0; } }
int g(...) { return 1; }
int main() { return g(user::C{}); }
";
    check_closure_call(direct, |row| {
        row.contains(" adl-ns=user@2:11 ")
            && !row.contains("incomplete:")
            && !row.contains(" unsearched=")
    });
    let named = parameter_overload("", "[]<class U = decltype([]{})>() { return U{}; }()");
    check_closure_call(&named, |row| {
        row.ends_with("+incomplete:unsearched unsearched=lib@3:11,user@2:11,(anonymous)@1:75")
    });
}

#[test]
fn closures_nested_in_a_lambda_type_parameter_default() {
    for (expr, places) in [
        ("[]{ return []{}; }()", "(anonymous)@1:86,(anonymous)@1:75"),
        ("[x = []{}]{ return x; }()", "(anonymous)@1:80"),
        ("[](decltype([]{}) x) { return x; }({})", "al@1:11"),
    ] {
        let outer = format!("[]<class U = decltype({expr})>() {{ return U{{}}; }}()");
        let named = parameter_overload("", &outer);
        let suffix = format!("+incomplete:unsearched unsearched=lib@3:11,user@2:11,{places}");
        check_closure_call(&named, |row| row.ends_with(&suffix));
    }
}

/// A closure in a parameter type can be left out as a template's by
/// the concrete walk. The named walk brings both namespaces, without
/// adding the outer closure to the list (WP-6876).
#[test]
fn a_parameter_closure_in_an_overload_brings_the_alias_namespace() {
    let places = "lib@3:11,user@2:11,al@1:11";
    for (expr, expected) in [
        (
            "[]{ struct S { static auto f(decltype([]{}) x) { return x; } }; return S::f({}); }()",
            "lib@3:11,user@2:11,al@1:11,(anonymous)@1:91,S@1:64",
        ),
        (
            "[]{ using C = decltype([]{}); using F = void(*)(C); return F{}; }()",
            "lib@3:11,user@2:11,al@1:11,(anonymous)@1:76,(anonymous)@1:53",
        ),
        ("[](decltype([]{}) x) { return x; }({})", places),
        ("[](auto, decltype([]{}) x) { return x; }(1, {})", places),
        ("[]<class U>(U, decltype([]{}) x) { return x; }(1, {})", places),
        ("[]{ return +[](decltype([]{})){}; }()", places),
        ("[]{ using F = void(*)(decltype([]{})); return F{}; }()", places),
    ] {
        let suffix = format!("+incomplete:unsearched unsearched={expected}");
        check_closure_call(&parameter_overload("", expr), |row| row.ends_with(&suffix));
    }
    let src = parameter_overload(
        "namespace lib { template<class> struct B {}; }\n",
        "[](lib::B<decltype([]{})> x) { return x; }({})",
    );
    check_closure_call(&src, |row| {
        row.ends_with("+incomplete:unsearched unsearched=lib@1:11,user@3:11,al@2:11,lib::B@1:40")
    });
}

fn parameter_overload(prelude: &str, expr: &str) -> String {
    format!("\
{prelude}namespace al {{ template<class T> using L = decltype({expr}); }}
namespace user {{ using C = al::L<int>; }}
namespace lib {{ template<class, class> struct W {{}}; template<class T> void f2(W<T, user::C>*) {{}} }}
namespace al {{ void g(void(*)(lib::W<int, user::C>*)) {{}} }}
void g(void(*)(lib::W<char, user::C>*)) {{}}
void h() {{ g(lib::f2); }}
")
}

/// The named walk already has lib and user when the text walk runs out
/// of enclosing contexts. Neither can be reported alone (WP-6876).
#[test]
fn a_parameter_closure_at_the_limit_gives_all_places_or_none() {
    for wrappers in [29, 30] {
        let expr = format!(
            "{}[](decltype([]{{}}) x) {{ return x; }}({{}}){}",
            "[]{ return ".repeat(wrappers),
            "; }()".repeat(wrappers),
        );
        let suffix = if wrappers == 29 {
            "+incomplete:unsearched unsearched=lib@3:11,user@2:11,al@1:11"
        } else {
            "+incomplete:unsearched"
        };
        check_closure_call(&parameter_overload("", &expr), |row| row.ends_with(suffix));
    }
}

#[test]
fn a_parameter_closure_as_a_direct_argument_brings_the_alias_namespace() {
    let src = "\
namespace al { template<class T> using L = decltype([](decltype([]{}) x) { return x; }({})); }
namespace user { using C = al::L<int>; }
namespace al { char g(user::C) { return 0; } }
int g(...) { return 1; }
int main() { return g(user::C{}); }
";
    check_closure_call(src, |row| {
        row.ends_with("cand=ord(g@4:5)+adl()+incomplete:unsearched unsearched=user@2:11,al@1:11")
    });
}

/// Running out of enclosing contexts withholds every place but preserves
/// the depth mark already recorded for the argument (WP-6876).
#[test]
fn an_unfinished_closure_walk_keeps_the_depth_mark() {
    for levels in [32, 33] {
        let outer = levels - 1;
        let src = format!(
            "namespace al {{ inline auto o = {}[]{{}}{}; }}\n\
             int g(...) {{ return 1; }}\n\
             int main() {{ return g(al::o{}); }}\n",
            "[]{ return ".repeat(outer),
            "; }".repeat(outer),
            "()".repeat(outer),
        );
        check_closure_call(&src, |row| {
            !row.contains(" unsearched=")
                && if levels == 32 {
                    !row.contains("+incomplete:")
                } else {
                    row.ends_with("+incomplete:depth+incomplete:unsearched")
                }
        });
    }
}

/// A direct argument brings the inner class to the lookup. The outer
/// class, like the alias's namespace, was left out (WP-6876).
#[test]
fn a_nested_closure_argument_leaves_the_outer_class_unsearched() {
    let src = "\
namespace al { template<class T> using L = decltype([]{ return []{}; }()); }
namespace user { using C = al::L<int>; }
namespace al { int g(user::C) { return 0; } }
int g(...) { return 1; }
int main() { return g(user::C{}); }
";
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        // -include also looks for an adjacent PCH. Start each level with text alone.
        let dir = scratch("wp6876-direct");
        std::fs::write(dir.join("t.h"), src).unwrap();
        std::fs::write(dir.join("use.cpp"), "").unwrap();
        let args = ["-std=c++20", compat, "-fsyntax-only", "-fkiln-dump-written-refs"];
        let text = kiln(&dir, &[&args[..], &["-include", "t.h", "use.cpp"]].concat());
        let row =
            text.stdout.lines().find(|l| l.contains("expr  'g' -> g@t.h:4:5 ")).expect("call of g");
        assert!(
            row.contains(" adl-ns=user@t.h:2:11 adl-cls=(anonymous)@t.h:1:64 "),
            "{compat}: {row}"
        );
        assert!(
            row.ends_with("+incomplete:unsearched unsearched=al@t.h:1:11,(anonymous)@t.h:1:53"),
            "{compat}: {row}"
        );

        kiln(
            &dir,
            &[
                "-std=c++20",
                compat,
                "-fkiln-written-refs",
                "-x",
                "c++-header",
                "t.h",
                "-o",
                "t.h.pch",
            ],
        );
        let pch = kiln(&dir, &[&args[..], &["-include-pch", "t.h.pch", "use.cpp"]].concat());
        assert!(pch.stderr.contains("matches; restoring it"), "{}", pch.stderr);
        assert_eq!(pch.stdout, text.stdout, "{compat}: through the PCH");
    }
}

/// [basic.lookup.argdep]/4.2: a class reached only through the named walk
/// can itself befriend a function in another namespace.
#[test]
fn a_named_class_brings_its_foreign_friend() {
    let src = "\
namespace lib { template<class T, class U> struct W {}; }
namespace user { struct C; }
namespace other { int g(void (*)(lib::W<int, user::C>*)) { return 0; } }
namespace user { struct C { friend int other::g(void (*)(lib::W<int, C>*)); }; }
namespace lib { template<class T> void f2(W<T, user::C>*) {} }
int g(...) { return 1; }
int main() { return g(lib::f2); }
";
    check_unsearched_overload(src, &["lib", "user", "other", "user::C"]);
}

/// A forward declaration alone does not leave a walk incomplete.
/// The bases of an uninstantiated implicit specialization are unknown.
#[test]
fn an_uninstantiated_specialization_withholds_the_whole_place_list() {
    for (decl, ty, places) in [
        ("struct Fwd;", "Fwd", &["lib", "ns", "ns::Fwd"][..]),
        ("template<class> struct V;", "V<int>*", &[]),
        ("template<class> struct V {};", "V<int>*", &[]),
        (
            "template<class> struct V {}; template struct V<int>;",
            "V<int>*",
            &["lib", "ns", "ns::V"],
        ),
        (
            "template<class> struct V {}; template<> struct V<int>;",
            "V<int>*",
            &["lib", "ns", "ns::V"],
        ),
    ] {
        let src = format!(
            "namespace ns {{ {decl} }}
namespace lib {{ template<class, class> struct W {{}}; template<class T> void f(W<T, ns::{ty}>*) {{}} }}
void g(...);
void h() {{ g(lib::f); }}
"
        );
        check_unsearched_overload(&src, places);
    }
}

/// The order of the places, one entry for a namespace with its inline ones,
/// and the mark alone when a place is not known.
#[test]
fn the_list_of_unsearched_places_is_whole_or_empty() {
    const HEAD: &str = "\
int touch(...);
int touch(void (*)(int), ...);
namespace o { int touch(const int &, ...); int touch(const long &, ...); }
namespace p { inline namespace v2 { int touch(const long &, ...); } }
namespace acme {
inline namespace v1 { struct E {}; template <class T> using Alias = decltype([] {}); }
template <class T> struct Box {};
template <class T> struct Und;
enum En {};
struct F { friend int o::touch(const int &, ...); friend int p::touch(const long &, ...); friend int o::touch(const long &, ...); };
struct S { static auto before(decltype([] {}) f, auto) { return f; } };
}
namespace q { template <class T, class U> struct Two {}; struct X {}; }
template <class T> void od(acme::Box<T>, q::Two<T, q::X>); void od(int);
template <class T> void en(q::Two<T, acme::En>); void en(q::X, acme::E);
int touch(void (*)(q::X, acme::E));
template <class T> void und(q::Two<T, acme::Und<int>>); void und(int);
";
    for (args, cause, places) in [
        ("od", FOUND_INCOMPLETE_UNSEARCHED, "acme q q::X"),
        ("acme::Alias<int>{}", FOUND_INCOMPLETE_UNSEARCHED, "acme"),
        ("acme::F{}", FOUND_INCOMPLETE_UNSEARCHED, "o p"),
        // The three causes in one call: namespaces first, then classes.
        ("&od, acme::Alias<int>{}, acme::F{}", FOUND_INCOMPLETE_UNSEARCHED, "q o p q::X"),
        // The namespace is searched for another argument, the class is not.
        ("acme::S::before({}, 1), acme::E{}", FOUND_INCOMPLETE_UNSEARCHED, "acme::S"),
        // An enumeration is no place.
        ("en", 0, ""),
        // What a class without a definition brings is not known.
        ("und", FOUND_INCOMPLETE_UNSEARCHED, ""),
        ("und, acme::F{}", FOUND_INCOMPLETE_UNSEARCHED, ""),
    ] {
        let src = format!("{HEAD}int a = touch({args});\n");
        assert_eq!(gaps(args, &src), (cause, places.to_owned()), "{args}");
    }
}

/// The places stay through a precompiled header, a module's declaration
/// image and its replay.
#[test]
fn a_carried_call_keeps_its_unsearched_places() {
    const BODY: &str = "\
int touch(...);
int touch(void (*)(int), int);
namespace o { int touch(const int &, ...); }
namespace acme { template <class T> struct Box {}; struct F { friend int o::touch(const int &, ...); }; }
namespace q { template <class T, class U> struct Two {}; struct X {}; }
void od(int);
template <class T> void od(acme::Box<T> *, q::Two<T, q::X>);
EXPORT int f() { return touch(od, 1) + touch(acme::F{}); }
";
    let dir = scratch("wp6865-carried");
    let dump = ["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs"];
    let places = |out: &str, how: &str| {
        let bare = |p: &str| p.split('@').next().unwrap().to_owned();
        let calls = out.lines().filter(|l| l.contains("expr  'touch' -> "));
        let sets = calls.filter_map(|l| l.split_once("+incomplete:unsearched unsearched="));
        let sets: Vec<Vec<String>> = sets
            .map(|(_, p)| p.split(' ').next().unwrap().split(',').map(bare).collect())
            .collect();
        assert_eq!(sets, [vec!["acme", "q", "q::X"], vec!["o"]], "{how}: {out}");
    };
    std::fs::write(dir.join("t.h"), BODY.replace("EXPORT int", "inline int")).unwrap();
    std::fs::write(dir.join("use.cpp"), "int g;\n").unwrap();
    let unit = format!("export module t;\n{}", BODY.replace("EXPORT int", "export inline int"));
    std::fs::write(dir.join("t.cppm"), unit).unwrap();
    std::fs::write(dir.join("imp.cpp"), "import t;\nint g;\n").unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let made = ["-std=c++20", compat, "-fkiln-written-refs", "-x", "c++-header", "t.h", "-o"];
        kiln(&dir, &[&made[..], &["t.h.pch"]].concat());
        let text = kiln(&dir, &[&dump[..], &[compat, "-include", "t.h", "use.cpp"]].concat());
        places(&text.stdout, "text");
        let pch =
            kiln(&dir, &[&dump[..], &[compat, "-include-pch", "t.h.pch", "use.cpp"]].concat());
        assert!(pch.stderr.contains("matches; restoring it"), "{}", pch.stderr);
        assert_eq!(pch.stdout, text.stdout, "{compat}: through the PCH");
        for (flag, from_image) in [("-fkiln-bmi-image", true), ("-fno-kiln-bmi-image", false)] {
            let made = ["-std=c++20", compat, flag, "-fkiln-written-refs", "--precompile"];
            kiln(&dir, &[&made[..], &["t.cppm", "-o", "t.pcm"]].concat());
            let read = ["-v", flag, "-fmodule-file=t=t.pcm", compat, "imp.cpp"];
            let used = kiln(&dir, &[&dump[..], &read[..]].concat());
            let imported = used.stderr.contains("imported 't' from its declaration image");
            assert_eq!(imported, from_image, "{}", used.stderr);
            places(&used.stdout, &format!("module, image {from_image}"));
        }
    }
}

/// [basic.lookup.argdep]/4.2 finds a function an associated class befriends
/// in any namespace: g++ 16 does, g++ 13 and 14, clang 19 and 22 and kiln
/// search the associated namespaces only. A friend in one of those that a
/// module does not export is `call-candidates-limit-module-friend.cpp`.
#[test]
fn a_friend_of_another_namespace_is_marked() {
    const HEAD: &str = "\
int touch(...);
namespace o {
int touch(const int &, ...); template <class T> int touch(T, T *); int other(int);
struct M { static int touch(int); };
template <class T> int spec(T);
}
";
    let friend = |decl: &str| format!("namespace acme {{ struct E {{ {decl} }}; }}");
    let marked = [
        friend("friend int o::touch(const int &, ...);"),
        friend("template <class T> friend int o::touch(T, T *);"),
        "namespace acme { struct B { friend int o::touch(const int &, ...); }; struct E : B {}; }"
            .to_owned(),
        "namespace acme { template <class T> struct F { friend int o::touch(const int &, ...); }; \
         using E = F<int>; }"
            .to_owned(),
        "namespace acme { int touch(...); namespace in { struct E { friend int acme::touch(...); }; } \
         using in::E; }"
            .to_owned(),
    ];
    let whole = [
        friend("friend int touch(E);"),
        friend("friend int o::other(int);"),
        friend("friend int o::M::touch(int);"),
        // Names a specialization, which no lookup finds.
        friend("friend int o::touch<int>(int, int *);"),
        friend("friend o::M;"),
        // Ordinary lookup finds it.
        friend("friend int ::touch(...);"),
        friend("friend int o::touch(const int &, ...);")
            .replace("struct E", "using o::touch; struct E"),
    ];
    for (cases, cause) in [(&marked[..], FOUND_INCOMPLETE_UNSEARCHED), (&whole[..], 0)] {
        for decls in cases {
            let src = format!("{HEAD}{decls}\nint a = touch(acme::E{{}});\n");
            // The last friend is one of `acme` itself.
            let place = if decls.contains("friend int acme::touch") { "acme" } else { "o" };
            let want = if cause == 0 { "" } else { place };
            assert_eq!(gaps("friend", &src), (cause, want.to_owned()), "{decls}");
        }
    }
    let oper = "\
struct Any { template <class T> Any(const T &); };
int operator+(Any, Any);
namespace acme { struct E; }
namespace o { int operator+(acme::E, int); }
namespace acme { struct E { friend int o::operator+(E, int); }; }
int a = acme::E{} + 1;
";
    assert_eq!(gaps("operator", oper), (FOUND_INCOMPLETE_UNSEARCHED, "o".to_owned()));
}

/// Two closure types whose namespace the lookup does not search. The lambda
/// of an alias template: g++ 13, 14 and 16 declare its type in the
/// template's namespace, clang 19 and 22 and kiln where the alias is used.
/// The lambda in the type of a parameter before an `auto` parameter: g++ and
/// clang search its namespace, kiln takes the type for a template's and
/// selects the wrong function (WP-6086).
#[test]
fn a_closure_type_declared_elsewhere_is_marked() {
    const HEAD: &str = "\
int touch(...);
namespace acme {
int touch(void *, int);
template <class T> using Alias = decltype([] {});
using Plain = decltype([] {});
template <class T> struct W {};
auto before(decltype([] {}) f, auto) { return f; }
auto after(auto, decltype([] {}) f) { return f; }
struct S { static auto before(decltype([] {}) f, auto) { return f; } };
}
";
    for (arg, cause, places) in [
        ("acme::Alias<int>{}", FOUND_INCOMPLETE_UNSEARCHED, "acme"),
        ("(acme::Alias<int> *)nullptr", FOUND_INCOMPLETE_UNSEARCHED, "acme"),
        ("acme::before({}, 1)", FOUND_INCOMPLETE_UNSEARCHED, "acme"),
        ("acme::S::before({}, 1)", FOUND_INCOMPLETE_UNSEARCHED, "acme acme::S"),
        ("acme::Plain{}", 0, ""),
        ("acme::W<acme::Alias<int>>{}", 0, ""),
        ("acme::after(1, {})", 0, ""),
    ] {
        let src = format!("{HEAD}int a = touch({arg});\n");
        assert_eq!(gaps("closure", &src), (cause, places.to_owned()), "{arg}");
    }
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
                assert_eq!(refs.incomplete_candidate_rows(), [0; 5], "{compat} {keys}");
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

/// ` cand=` without the positions, of each line of `dump` that has `at`.
fn sets(dump: &str, at: &str) -> Vec<String> {
    let bare = |f: &str| {
        let mut parts = f.split('@');
        let mut out = parts.next().unwrap().to_owned();
        for p in parts {
            // `<file>:<line>:<column>`, then what follows it.
            out.push_str(&p[p.find([',', ')', '~']).unwrap()..]);
        }
        out
    };
    let rows = dump.lines().filter(|l| l.contains(at));
    rows.map(|l| field(l).map_or_else(|| "none".to_owned(), bare)).collect()
}

/// Constructs whose record is kept or read by a path of its own: each row
/// has its whole set, or the mark that it can lack a candidate.
#[test]
fn a_construct_with_its_own_path_keeps_its_set() {
    /// The return type of a member defined outside its class stands before
    /// the class is known: the call is resolved in the declaration and again
    /// at the definition.
    const LEADING_RETURN: &str = "\
constexpr int cf(int a) { return a; }
constexpr int cf(long) { return 2; }
template <class T> struct C { static constexpr int N = 1; decltype(cf(N)) a(); };
template <class T> decltype(cf(C<T>::N)) C<T>::a() { return 1; }
";
    /// The built-in operators win after the conversion to `int *`.
    const RANGE_FOR: &str = "\
namespace n {
struct X {};
struct It { int *p; operator int *&() { return p; } It(int *q) : p(q) {} };
bool operator!=(It, X);
int operator*(It, X);
int operator++(X &);
struct R { It begin(); It end(); };
}
bool operator!=(n::X, n::X);
int operator*(n::X, int);
int f() { int s = 0; for (int v : n::R{}) s += v; return s; }
";
    /// [basic.lookup.argdep]/3: the namespace of a template template
    /// argument of a template-id is associated.
    const TEMPLATE_ARGUMENT: &str = "\
namespace c { template <class> struct T {}; char two(int (*)(long)); }
int two(...);
template <template <class> class U> int ht(long);
int x = sizeof(two(ht<c::T>));
";
    /// `c` is searched for `c::E`, the hidden friends of `c::K` are not.
    const HIDDEN_FRIEND: &str = "\
namespace c { struct E {}; struct K { friend char only(E, int (*)(long)); }; }
int only(...);
template <class T> int h(long);
int x = sizeof(only(c::E{}, h<c::K>));
";
    const MEMBER_TEMPLATE_ID: &str = "\
namespace c { struct K {}; char two(int (*)(long)); }
int two(...);
struct S { template <class T> static int m(long); } s;
int x = sizeof(two(&s.m<c::K>));
";
    const OPERATOR_OPERAND: &str = "\
struct B {};
namespace c { struct K {}; char operator<<(B, int (*)(long)); }
template <class T> int operator<<(B, T);
template <class T> int h(long);
int x = sizeof(B{} << h<c::K>);
";
    /// Neither `operator co_await` takes the awaiter.
    const AWAIT: &str = "\
namespace std {
template <class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class = void> struct coroutine_handle {
  static coroutine_handle from_address(void *) noexcept;
  operator coroutine_handle<>() const noexcept;
};
}
namespace n {
struct Ready {
  bool await_ready() noexcept; void await_suspend(std::coroutine_handle<>) noexcept; void await_resume() noexcept;
};
struct X {};
Ready operator co_await(X);
}
n::Ready operator co_await(n::X &);
struct task {
  struct promise_type {
    task get_return_object(); void return_void(); void unhandled_exception();
    n::Ready initial_suspend() noexcept; n::Ready final_suspend() noexcept;
  };
};
task one() { co_await n::Ready{}; }
";
    // The default argument is instantiated between the resolution of
    // `S - S` and its row, and resolves more operators than are kept.
    let many = format!(
        "namespace n {{ struct S {{}}; S operator<<(S, int);\n\
         template <class T, int = sizeof(T{{}}{})> int operator-(T, S); }}\n\
         int operator-(n::S, int);\nint a = n::S{{}} - n::S{{}};\n",
        " << 1".repeat(130)
    );
    let both = "ord(cf,cf)+adl()";
    let await_both = "ord(operator co_await)+adl(n::operator co_await)";
    let cases: [(&str, &str, &[&str]); 10] = [
        (LEADING_RETURN, "  'cf' -> ", &[both, both]),
        (RANGE_FOR, "  range-ne -> ", &["ord(operator!=)+adl(n::operator!=)"]),
        (RANGE_FOR, "  range-inc -> ", &["ord()+adl(n::operator++)"]),
        (RANGE_FOR, "  range-deref -> ", &["ord(operator*)+adl(n::operator*)"]),
        (TEMPLATE_ARGUMENT, "  'two' -> ", &["ord(two)+adl()+incomplete:template-id"]),
        (HIDDEN_FRIEND, "  'only' -> ", &["ord(only)+adl()+incomplete:template-id"]),
        (MEMBER_TEMPLATE_ID, "  'two' -> ", &["ord(two)+adl()+incomplete:template-id"]),
        (OPERATOR_OPERAND, "  '<<' -> ", &["ord(operator<<)+incomplete:template-id"]),
        (&many, "  '-' -> ", &["ord(operator-)"]),
        (AWAIT, "  operator-co-await -> ", &[await_both, await_both]),
    ];
    let dir = scratch("wp5763-own-path");
    for (src, at, expect) in cases {
        std::fs::write(dir.join("t.cpp"), src).unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let dump = ["-std=c++20", compat, "-w", "-fsyntax-only", "-fkiln-dump-written-refs"];
            for keys in ["-fkiln-written-refs", "-fkiln-written-ref-keys"] {
                let out = kiln(&dir, &[&dump[..], &[keys, "t.cpp"]].concat());
                assert_eq!(sets(&out.stdout, at), expect, "{at} {compat} {keys}:\n{src}");
            }
        }
    }
}

/// The unqualified candidates of the operators of a range-based `for` reach
/// an importer that takes the function from the module's declaration image.
#[test]
fn a_module_image_keeps_the_sets_of_a_range_for() {
    const UNIT: &str = "\
export module d;
struct Other {};
bool operator!=(Other, Other);
int operator*(Other);
int operator++(Other &);
namespace n {
export struct It { int *p; };
bool operator!=(It, It);
int &operator*(It);
It &operator++(It &);
export struct R { It begin(); It end(); };
}
export inline int f() { int s = 0; for (int v : n::R{}) s += v; return s; }
";
    let dir = scratch("wp5763-image-range-for");
    std::fs::write(dir.join("d.cppm"), UNIT).unwrap();
    std::fs::write(dir.join("imp.cpp"), "import d;\nint g;\n").unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let made = ["-std=c++20", compat, "-fkiln-bmi-image", "-fkiln-written-refs"];
        kiln(&dir, &[&made[..], &["--precompile", "d.cppm", "-o", "d.pcm"]].concat());
        let read = ["-v", "-fmodule-file=d=d.pcm", "-fsyntax-only", "-fkiln-dump-written-refs"];
        let used = kiln(&dir, &[&made[..], &read[..], &["imp.cpp"]].concat());
        assert!(used.stderr.contains("imported 'd' from its declaration image"));
        for (role, op) in [("range-ne", "!="), ("range-inc", "++"), ("range-deref", "*")] {
            let expect = format!("ord(operator{op})+adl(n::operator{op})");
            assert_eq!(sets(&used.stdout, &format!("  {role} -> ")), [expect], "{compat}");
        }
    }
}

/// Two candidates found through a using-declaration in a function body, of
/// which one is called. The image carries the shadow of each (WP-6501), so
/// both show how they were found, as in the module read from its text.
#[test]
fn a_module_image_keeps_the_shadow_of_each_candidate() {
    let dir = scratch("wp5763-image-shadow");
    let unit = "export module s;\nnamespace n { struct X {}; int size(X); int size(int); }\n\
                export inline int f() { using n::size; return size(1); }\n";
    std::fs::write(dir.join("s.cppm"), unit).unwrap();
    std::fs::write(dir.join("imp.cpp"), "import s;\nint g;\n").unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let made = ["-std=c++20", compat, "-fkiln-written-refs"];
        let write = ["-fkiln-bmi-image", "--precompile", "s.cppm", "-o", "s.pcm"];
        kiln(&dir, &[&made[..], &write].concat());
        for (route, image) in [("-fkiln-bmi-image", true), ("-fno-kiln-bmi-image", false)] {
            let read = [route, "-v", "-fmodule-file=s=s.pcm", "-fsyntax-only"];
            let dump = ["-fkiln-dump-written-refs", "imp.cpp"];
            let used = kiln(&dir, &[&made[..], &read, &dump].concat());
            let note = "imported 's' from its declaration image";
            assert_eq!(used.stderr.contains(note), image, "{compat} {route}");
            assert_eq!(
                sets(&used.stdout, "expr  'size' -> "),
                ["ord(n::size~size,n::size~size)+adl()"],
                "{compat} {route}"
            );
        }
    }
}

/// A repeat of a substitution whose key is made already keeps no rows; what
/// its lookups found beside is added to the key's (spec/ast.md §18.14.12).
/// In a precompiled header, which no verifier has changed, and in a dump
/// of the source, which has one.
#[test]
fn a_repeated_substitution_adds_what_it_found() {
    /// The specialization of `h` is made and rejected twice: `Wrap<U> &&`
    /// does not take a `const` rvalue.
    const REJECTED: &str = "\
struct X {};
int g(X);
template <class T> struct Wrap {};
template <class W, class U, bool V = requires { g(U{}); }> int h(W, Wrap<U> &&);
template <class W, class U> int h(W, const Wrap<U> &);
int use1(const Wrap<X> &a) { return h<int>(0, static_cast<const Wrap<X> &&>(a)); }
int g(X, int, int);
int use2(const Wrap<X> &b) { return h<int>(0, static_cast<const Wrap<X> &&>(b)); }
";
    let alias = |expr: &str, later: &str| {
        format!(
            "namespace acme {{ struct E {{}}; int touch(E); int operator+(E, E); }}\n\
             template <bool> struct on {{}};\n\
             template <class T> using Big = typename on<(sizeof({expr}) > 100)>::type;\n\
             template <class T, class = Big<T>> int al(T);\nint al(...);\n\
             int a = al(acme::E{{}});\nnamespace acme {{ {later} }}\nint b = al(acme::E{{}});\n"
        )
    };
    let call = alias("touch(T{})", "int touch(E, long);");
    let operator = alias("T{} + T{}", "template <class T> int operator+(E, T *);");
    let dir = scratch("wp5763-repeats");
    std::fs::write(dir.join("use.cpp"), "int used;\n").unwrap();
    for (src, name, expect) in [
        (REJECTED, "  'g' -> ", "adl(g,g)"),
        (&call, "  'touch' -> ", "adl(acme::touch,acme::touch)"),
        (&operator, "  '+' -> ", "adl(acme::operator+,acme::operator+)"),
    ] {
        std::fs::write(dir.join("t.h"), src).unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let made = ["-std=c++20", compat, "-w", "-fkiln-written-ref-keys"];
            kiln(&dir, &[&made[..], &["-x", "c++-header", "t.h", "-o", "t.h.pch"]].concat());
            let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
            for from in [&["-include-pch", "t.h.pch"][..], &["-include", "t.h"]] {
                let out = kiln(&dir, &[&made[..], &dump[..], from, &["use.cpp"]].concat());
                let keyed =
                    out.stdout.lines().filter(|l| l.contains(" key=") && !l.starts_with("keys"));
                let keyed = keyed.collect::<Vec<_>>().join("\n");
                assert_eq!(sets(&keyed, name), [expect], "{compat} {from:?}:\n{src}");
            }
        }
    }
}

/// The losing candidate's trial completes `K<int>`, whose friend definition
/// makes `flag` a constant expression to a builtin another template reads:
/// the program returns 7 before the class moves into the namespace of
/// `touch` and 50 after it, and only the candidate set of the call tells
/// the two compiles apart.
#[test]
fn a_move_that_makes_a_function_constant_changes_the_record() {
    const PROGRAM: &str = "\
struct Tag {};
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
int touch(...);
namespace acme { int touch(const K<int> &); }
namespace NS { struct E { int v; }; }
int size = sizeof(touch(NS::E{}));
template <class T> int read() { return __builtin_constant_p(flag(T{})) ? 50 : 7; }
int main() { return read<Tag>(); }
";
    let dir = scratch("wp5763-constant-p");
    for std in ["-std=c++17", "-std=c++20", "-std=c++23"] {
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            for (ns, value, set) in
                [("legacy", 7, "none"), ("acme", 50, "ord(touch)+adl(acme::touch)")]
            {
                let how = format!("{std} {compat} {ns}");
                std::fs::write(dir.join("t.cpp"), PROGRAM.replace("NS", ns)).unwrap();
                let base = [std, compat, "-w", "t.cpp"];
                let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
                let dump = kiln(&dir, &[&base[..], &dump].concat()).stdout;
                assert_eq!(sets(&dump, "  'touch' -> touch@"), [set], "{how}:\n{dump}");
                kiln(&dir, &[&base[..], &["-o", "t.out"]].concat());
                let ran = Command::new(dir.join("t.out")).status().unwrap();
                assert_eq!(ran.code(), Some(value), "{how}");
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
    // `o::operator co_await` is the friend of a class in a namespace that is
    // not searched ([basic.lookup.argdep]/4.2): a second mark.
    let friend = "namespace q { struct E; } namespace o { int operator co_await(q::E); }\n\
                  namespace q { struct E { friend int o::operator co_await(E); }; }\n";
    let handler = format!("{friend}job f() {{ try {{}} catch (...) {{ co_await q::E{{}}; }} }}");
    let outside = format!("{friend}int x = co_await q::E{{}};");
    let one = "+incomplete:unrecorded";
    let two = "+incomplete:unrecorded+incomplete:unsearched";
    for (what, line, marks) in [
        ("handler", "job f() { try {} catch (...) { co_await n::A{}; } }", one),
        ("outside a function", "int x = co_await n::A{};", one),
        ("unevaluated", "job f() { (void)sizeof(co_await n::A{}); co_return; }", one),
        ("friend, handler", &handler, two),
        ("friend, outside a function", &outside, two),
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
            assert!(set.ends_with(marks), "{what} {compat}: {row}");
        }
    }
}

/// `PROBE` is the start of the programs below: the return value of `main`
/// is 50 when an overload resolution instantiated `K<int>`, 7 otherwise.
const PROBE: &str = "\
extern \"C\" [[gnu::weak]] int probe();
template <class T> struct K { friend int probe() { return 1; } };
int touch(...);
";

/// ` cand=` without positions of the one row of `src` that has `at`, and
/// whether the program is accepted. The same at both levels, for a target
/// whose plain `char` is unsigned, and with `-funsigned-char`.
fn marked_set(src: &str, std: &str, at: &str) -> (String, bool) {
    let dir = scratch("wp5763-clauses");
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    let bin = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let mut all = Vec::new();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for target in [&[][..], &["--target=aarch64-linux-gnu"], &["-funsigned-char"]] {
            let out = Command::new(&bin)
                .args([std, compat, "-w", "-fsyntax-only", "-fkiln-dump-written-refs"])
                .args(target)
                .arg("t.cpp")
                .current_dir(&dir)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let set = sets(&String::from_utf8_lossy(&out.stdout), at);
            assert_eq!(set.len(), 1, "{compat} {target:?}: one row of {at}:\n{src}");
            all.push((set.into_iter().next().unwrap(), out.status.success()));
        }
    }
    let first = all.swap_remove(0);
    assert!(all.iter().all(|x| *x == first), "{first:?} {all:?}:\n{src}");
    first
}

/// The closure type of a parameter before an `auto` one, reached through an
/// enumeration its body declares: the enumeration is a template's to the
/// lookup, which leaves it out, and is followed for the mark.
#[test]
fn an_enumeration_of_a_closure_declared_elsewhere_is_marked() {
    let src = format!(
        "{PROBE}\
namespace acme {{ int touch(int, const K<int> &); auto bf(decltype([] {{ enum Z {{ z }}; return z; }}) f, auto) {{ return f(); }} }}
constexpr int x = sizeof(touch(acme::bf({{}}, 1)));
"
    );
    let (set, ok) = marked_set(&src, "-std=c++20", "expr  'touch' -> ");
    assert!(ok && set.ends_with("+incomplete:unsearched"), "{ok} {set}");
}

/// A function template of an overload set whose type names a class only
/// through a pack of the enclosing specialization: a pack-index-specifier
/// ([dcl.type.pack.index]), and the pack expanded beside another. No
/// function fits in either call, so the program is rejected and its row
/// read all the same.
#[test]
fn an_overload_set_that_names_a_class_through_a_pack_is_marked() {
    let index = format!(
        "{PROBE}\
namespace acme {{ struct Q {{}}; int touch(void (*)(int), const K<int> &, ...); }}
template <class... A> struct W {{ template <int N> static void od(A...[N]); static void od(int); }};
constexpr int x = sizeof(touch(W<acme::Q, acme::Q>::od, 1));
"
    );
    let beside = format!(
        "{PROBE}\
namespace acme {{ struct Q {{}}; int touch(void (*)(int), const K<int> &, ...); }}
struct G {{ operator K<int>() const; }};
template <class A, class B> struct Pair {{}};
template <class... A> struct W {{ template <class... T> static void od(Pair<A, T> *...); static void od(int); }};
constexpr int x = sizeof(touch(W<acme::Q, acme::Q>::od, G{{}}));
"
    );
    for (src, std) in [(index, "-std=c++26"), (beside, "-std=c++20")] {
        let (set, ok) = marked_set(&src, std, "expr  'touch' -> ");
        assert!(!ok && set.ends_with("+incomplete:unsearched"), "{ok} {set}:\n{src}");
    }
}

/// A function template of an overload set whose type names a member template
/// of a class: the class is associated too, and its hidden friend is what
/// g++ 13, 14 and 16.1 find and try (`main` returns 50, with clang 19 and 22
/// and kiln 7).
#[test]
fn an_overload_set_that_names_a_member_template_is_marked() {
    let src = format!(
        "{PROBE}\
namespace n {{ struct E {{}}; struct Q {{ template <class T> struct B {{}}; template <class F> friend int touch(void (*)(int), F, const K<int> &); }}; }}
int touch(void (*)(int), n::E, long);
void od(int);
template <class T> void od(n::Q::B<T>);
constexpr int x = sizeof(touch(od, n::E{{}}, 1));
int main() {{ int (*volatile p)() = probe; return p ? 50 : 7; }}
"
    );
    let (set, ok) = marked_set(&src, "-std=c++20", "expr  'touch' -> ");
    assert_eq!((&*set, ok), ("ord(touch,touch)+adl()+incomplete:unsearched", true));
}

/// A set of member functions of a class that another argument associates
/// without its bases: g++ 13, 14 and 16.1 search the namespace of the base
/// (`main` returns 50, with clang 19 and 22 and kiln 7).
#[test]
fn a_set_of_member_functions_with_a_base_is_marked() {
    let src = format!(
        "{PROBE}\
struct D;
namespace acme {{ struct B {{}}; int touch(void (D::*)(int), const K<int> &, ...); }}
struct D : acme::B {{ void m(int); void m(long); struct I {{}}; }};
int touch(void (D::*)(int), int, D::I);
constexpr int x = sizeof(touch(&D::m, 1, D::I{{}}));
int main() {{ int (*volatile p)() = probe; return p ? 50 : 7; }}
"
    );
    let (set, ok) = marked_set(&src, "-std=c++20", "expr  'touch' -> ");
    assert_eq!((&*set, ok), ("ord(touch,touch)+adl(touch,touch)+incomplete:unsearched", true));
}

/// A set of member functions named through an object, `s.m`. Of the
/// compilers only g++ (13, 14, 16.1) accepts the call, and searches the
/// class's namespace; clang 19 and 22 and kiln reject it, and the row of the
/// rejected call has the mark.
#[test]
fn a_set_of_member_functions_of_an_object_is_marked() {
    let src = format!(
        "{PROBE}\
namespace acme {{ struct S {{ static void m(int); void m(long); static void m(char, int); }}; int touch(void (*)(int), const K<int> &); }}
extern acme::S s;
int touch(void (*)(int), int);
constexpr int x = sizeof(touch(s.m, 1));
"
    );
    let (set, ok) = marked_set(&src, "-std=c++20", "expr  'touch' -> ");
    assert_eq!((&*set, ok), ("ord(touch,touch)+adl()+incomplete:unsearched", false));
}

/// A friend declared into another namespace under a name that only a
/// rewritten form of the operator looks up (`!=` through `==`), and a friend
/// of a class whose definition is not finished at the call.
#[test]
fn a_friend_is_marked_for_a_rewritten_operator_and_an_open_class() {
    let rewritten = format!(
        "{PROBE}\
namespace q {{ struct E; }}
namespace o {{ int operator==(q::E, const K<int> &); }}
namespace q {{ struct E {{ friend int o::operator==(q::E, const K<int> &); }}; }}
bool operator!=(q::E, int);
constexpr int x = sizeof(q::E{{}} != 1);
"
    );
    let open = format!(
        "{PROBE}\
namespace q {{ struct E; }}
namespace o {{ int touch(q::E *, const K<int> &); }}
namespace q {{ struct E {{ friend int o::touch(q::E *, const K<int> &); decltype(touch((E *)0, 1)) b; }}; }}
"
    );
    for (src, at, want) in [
        (rewritten, "operator  '!=' -> ", "ord(operator!=)+incomplete:unsearched"),
        (open, "expr  'touch' -> ", "ord(touch)+adl()+incomplete:unsearched"),
    ] {
        let (set, ok) = marked_set(&src, "-std=c++20", at);
        assert_eq!((&*set, ok), (want, true), "{src}");
    }
}

/// Two calls of one pack expansion in a substitution that is made, and
/// fails, twice: what a repeat finds is added to the key's row of the same
/// call, never to the other's, which looked in another associated set.
#[test]
fn a_repeated_substitution_adds_to_the_row_of_the_same_lookup() {
    const SRC: &str = "\
namespace a { struct E {}; int touch(E); } namespace b { struct E {}; int touch(E); int touch(E, int); }
template <bool> struct on {};
template <class... T> using Big = typename on<((sizeof(touch(T{})) + ...) > 100)>::type;
template <class... T, class = Big<T...>> int al(T...);
int al(...);
int x = al(a::E{}, b::E{});
namespace a { int touch(E, long); }
int y = al(a::E{}, b::E{});
";
    let dir = scratch("wp5763-repeat-pack");
    std::fs::write(dir.join("t.cpp"), SRC).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for target in [&[][..], &["--target=aarch64-linux-gnu"], &["-funsigned-char"]] {
            let args = ["-std=c++20", compat, "-w", "-fsyntax-only", "-fkiln-written-ref-keys"];
            let dump = ["-fkiln-dump-written-refs", "t.cpp"];
            let out = kiln(&dir, &[&args[..], target, &dump[..]].concat());
            let keyed = out.stdout.lines().filter(|l| !l.starts_with("keys"));
            let keyed: Vec<_> = keyed.filter(|l| l.contains(" key=alias:Big@")).collect();
            assert_eq!(
                sets(&keyed.join("\n"), "  'touch' -> "),
                ["adl(a::touch,a::touch)", "adl(b::touch,b::touch)"],
                "{compat} {target:?}:\n{}",
                out.stdout
            );
        }
    }
}
