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

use kiln_ast::written_refs::{CallCandidates, REF_DEPENDENT, WrittenRefId};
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

/// The ` cand=` field of a line.
fn field(line: &str) -> Option<&str> {
    line.split(" cand=").nth(1).map(|f| f.split(' ').next().unwrap_or(f))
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
    let path: PathBuf = scratch(name).join("t.cpp");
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
