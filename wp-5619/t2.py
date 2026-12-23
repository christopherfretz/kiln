def sub(p,a,b,n=1):
    s=open(p).read(); assert s.count(a)==n,(p,a[:70],s.count(a)); open(p,'w').write(s.replace(a,b))
P='crates/kiln_driver/tests/retired_vars.rs'
sub(P,'''/// Runs kiln++ with its held-variable check (spec/ast.md §5.1), and gives
/// what it wrote to stderr.
fn run_cli(dir: &Path, args: &[&str]) -> String {
    let mut c = Command::new(kilnpp());
    c.env("KILN_VERIFY_HELD_VARS", "1").env("KILN_SNAP_TIMING", "1");
    c.args(args).current_dir(dir).stdin(Stdio::null());
    let out = c.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "kiln++ {args:?} failed:\\n{err}");
    err
}
''','''/// Runs kiln++ with `KILN_VERIFY_HELD_VARS=check`: whether it succeeded,
/// and what it wrote to stderr.
fn run_checked(dir: &Path, args: &[&str], check: &str) -> (bool, String) {
    let mut c = Command::new(kilnpp());
    c.env("KILN_VERIFY_HELD_VARS", check).env("KILN_SNAP_TIMING", "1");
    c.args(args).current_dir(dir).stdin(Stdio::null());
    let out = c.output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// Runs kiln++ with its held-variable check (spec/ast.md §5.1), and gives
/// what it wrote to stderr.
fn run_cli(dir: &Path, args: &[&str]) -> String {
    let (ok, err) = run_checked(dir, args, "1");
    assert!(ok, "kiln++ {args:?} failed:\\n{err}");
    err
}
''')
sub(P,'''fn front_end(dir: &Path, args: &[&str], f: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
    let mut o = FrontEndOptions::default();
    o.working''','''fn front_end(dir: &Path, args: &[&str], f: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
    front_end_with(FrontEndOptions::default(), dir, args, f);
}

fn front_end_with(
    mut o: FrontEndOptions,
    dir: &Path,
    args: &[&str],
    f: impl FnOnce(&FrontEnd<'_, '_>) + Send,
) {
    o.working''')
s=open(P).read()
s+='''
/// The variables sema retired in functions of the unit.
fn retired(ast: &Ast) -> Vec<DeclId> {
    let is = |&d: &DeclId| {
        ast.decls.var_is_synthesized(d)
            && ast.decls.var(d).is_some_and(|v| v.init.is_none())
            && ast.decls.get(d).ctx().is_some_and(|c| ast.decls.function(c).is_some())
    };
    ast.decls.ids().filter(is).collect()
}

fn var_name(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("[]", |s| ast.symbols().as_str(s))
}

/// Destructurings whose first attempt, with static storage, is abandoned:
/// of a tuple-like object and of an aggregate; and variables of static
/// storage that keep their facts without an initializer, the object of an
/// anonymous union, which sema makes, among them.
const FACTS: &str = r"
struct A { int x, y; };
int z;
extern int alias __attribute__((alias("z"))); // ledger: a redeclaration of nothing
static union { int nu; };
int f() {
  static int n;
  thread_local int tl;
  static union { int bu; };
  constexpr P t{3, 4};
  constexpr A a{3, 4};
  int r = n + z + tl + nu + bu;
  template for (constexpr auto v : t) { r += v; }
  template for (constexpr auto v : a) { r += v; }
  return r;
}
";

/// No static-initialization fact is recorded for a retired variable, and
/// every other variable of static storage has one.
#[test]
fn a_retired_variable_has_no_static_initialization_fact() {
    use kiln_ast::decl::VarStorage;
    use kiln_ast::static_init::{StaticDestruction, StaticInit, StaticInitFact};
    let zero = StaticInitFact {
        init: StaticInit::Constant,
        destruction: Some(StaticDestruction::Trivial),
    };
    let dir = scratch::scratch("retired-facts");
    let facts = FACTS.replace(
        "extern int alias __attribute__((alias(\\"z\\"))); // ledger: a redeclaration of nothing\\n",
        "",
    );
    std::fs::write(dir.join("a.cpp"), [LIB, RANGES, STATEMENTS, &facts].concat()).unwrap();
    let mut o = FrontEndOptions::default();
    o.static_init_facts = true;
    front_end_with(o, &dir, &["-fsyntax-only", "a.cpp"], |fe| {
        let ast = fe.ast;
        let gone = retired(ast);
        // The abandoned attempts are what has static storage.
        let of_static = |&&d: &&DeclId| {
            ast.decls.var(d).is_some_and(|v| v.spec.storage() == VarStorage::Static)
        };
        let mut names: Vec<_> = gone.iter().filter(of_static).map(|&d| var_name(ast, d)).collect();
        names.sort_unstable();
        // `sum`'s and `f`'s tuple-like objects, and `f`'s aggregate. The
        // object of `static union { int bu; }` has no initializer either.
        assert_eq!(names, ["", "[]", "[]", "[]", "__u", "__u", "__u", "__u"]);
        for d in gone {
            let object = ast.decls.get(d).ty().is_some_and(|t| ast.types.as_record(t).is_some());
            let want = object.then_some(zero);
            assert_eq!(ast.static_init_fact(d), want, "{}", var_name(ast, d));
        }
        for name in ["z", "n", "tl"] {
            let d = ast.decls.ids().find(|&d| var_name(ast, d) == name).expect(name);
            assert_eq!(ast.static_init_fact(d), Some(zero), "{name}");
        }
    });
}

/// No retired variable has an odr-use record: not where its expression is
/// visited again after it was retired (a second instantiation of the same
/// pattern, another call of the metafunction, the dumps), not in a unit
/// that reads a PCH, and not in a module importer.
#[test]
fn a_retired_variable_has_no_odr_use_record() {
    use kiln_ast::odr_uses::{OdrUseKinds, OdrUseState};
    // A difference type that is an integer, and a range counted by it at
    // run time: `__idx`.
    let more = r"
template <class T> int again() {
  int r = 0;
  template for (constexpr auto v : ui) { r += v; }
  template for (auto v : ui) { r += v; }
  constexpr T t{3, 4};
  template for (constexpr auto v : t) { r += v; }
  return r;
}
template <class... T> struct List {};
int twice = again<P>() + again<const P>() + sum<long>() + sum<int>();
constexpr auto twin = [](auto x) { int r = x; template for (constexpr auto v : ui) { r += v; } return r; };
int called = twin(1) + twin(2L);
";
    let again = "consteval int fourth() { user::Ints r{{1, 2, 3}};
      return std::meta::extract<const int *>(std::meta::__kiln_reflect_constant_array(r))[0]; }
    static_assert(fourth() == 1 && third() == 6);\\n";
    let check = |fe: &FrontEnd<'_, '_>, least: usize| {
        let ast = fe.ast;
        assert!(ast.odr_uses.is_on() && !ast.odr_uses.is_empty());
        let _ = kiln_ast::odr_uses::dump(ast, fe.sm, fe.main_file);
        let gone = retired(ast);
        assert!(gone.len() >= least, "{}", gone.len());
        for d in gone {
            let u = ast.odr_use(d).expect("a variable");
            let name = var_name(ast, d);
            assert_eq!((u.kinds, u.witness, u.pattern), (OdrUseKinds::EMPTY, None, None), "{name}");
            assert_ne!(u.state, OdrUseState::Used, "{name}");
        }
        // The variables that statements declare keep their records.
        for name in ["__begin", "__range", "__iter"] {
            let used = ast.decls.ids().any(|d| {
                var_name(ast, d) == name
                    && ast.odr_use(d).is_some_and(|u| u.state == OdrUseState::Used)
            });
            assert!(used || ast.modules.owner(ast.tu).unit != 0, "{name}");
        }
        assert_eq!(ast.held_var_faults(), []);
    };
    let on = || {
        let mut o = FrontEndOptions::default();
        o.odr_uses = true;
        o
    };
    let dir = scratch::scratch("retired-odr");
    let body = [STATEMENTS, USE, more, again].concat();
    let text = [LIB, RANGES, &body].concat();
    std::fs::write(dir.join("h.h"), &text).unwrap();
    std::fs::write(dir.join("a.cpp"), format!("{text}int more = again<const volatile P>();\\n"))
        .unwrap_or_default();
    std::fs::write(dir.join("a.cpp"), &text).unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        front_end_with(on(), &dir, &["-fsyntax-only", level, "a.cpp"], |fe| check(fe, 30));
    }
    // A restored prefix whose templates the unit instantiates again.
    let mut args = BASE.to_vec();
    args.extend(["-fkiln-odr-uses", "-x", "c++-header", "h.h", "-o", "h.pch"]);
    run_cli(&dir, &args);
    let user = "struct Q : P {};
      template <> struct std::tuple_size<const Q> { static constexpr std::size_t value = 2; };
      template <std::size_t I> struct std::tuple_element<I, const Q> { using type = const int; };
      int m = sum<char>() + twin('a') + again<P>();
      static_assert(fourth() == 1);\\n";
    std::fs::write(dir.join("m.cpp"), user).unwrap();
    front_end_with(on(), &dir, &["-fsyntax-only", "-include-pch", "h.pch", "m.cpp"], |fe| {
        check(fe, 35);
    });
    let mut args = BASE.to_vec();
    args.extend(["-fkiln-odr-uses", "-fsyntax-only", "-fkiln-pch-snapshot=check"]);
    args.extend(["-include-pch", "h.pch", "m.cpp"]);
    let err = run_cli(&dir, &args);
    assert!(err.contains("snapshot-timing: restore"), "{err}");
    // An importer instantiates and evaluates for itself.
    let module = ["export module m;\\nexport extern \\"C++\\" {\\n", &text, "}\\n"].concat();
    std::fs::write(dir.join("m.cppm"), module).unwrap();
    let mut args = BASE.to_vec();
    args.extend(["-fkiln-odr-uses", "--precompile", "m.cppm", "-o", "m.pcm"]);
    run_cli(&dir, &args);
    std::fs::write(
        dir.join("u.cpp"),
        "import m;\\nint m = sum<char>() + again<P>();\\nstatic_assert(fourth() == 1);\\n",
    )
    .unwrap();
    let args = ["-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"];
    front_end_with(on(), &dir, &args, |fe| check(fe, 10));
}

/// The held-variable check through both commands of the driver: the
/// variables of a function named `held_verify_kept` are not retired
/// (`kiln_sema`'s feature `held-verify-mutation`), which is an error with
/// `KILN_VERIFY_HELD_VARS=1` only.
#[test]
fn both_commands_report_an_unheld_variable() {
    let dir = scratch::scratch("retired-planted");
    let source = "struct R { int d[2]; constexpr const int *begin() const { return d; }
      constexpr const int *end() const { return d + 2; } }; constexpr R r{{1, 2}};
    int held_verify_kept() { int s = 0;
      template for (constexpr int v : r) { s += v; } return s; }\\n";
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    std::fs::write(dir.join("b.cpp"), source.replace("held_verify_kept", "f")).unwrap();
    for command in [&["-fsyntax-only"][..], &["-c", "-o", "a.o"]] {
        let run = |file, check| {
            let args: Vec<&str> = BASE.iter().chain(command).copied().chain([file]).collect();
            run_checked(&dir, &args, check)
        };
        let (ok, err) = run("a.cpp", "1");
        assert!(!ok, "{command:?}");
        let want = "kiln internal check failed (KILN_VERIFY_HELD_VARS): variable '__end' of \\
                    'held_verify_kept' has an initializer and is declared by no statement";
        assert!(err.contains(want), "{command:?}: {err}");
        for (file, check) in [("a.cpp", "0"), ("a.cpp", ""), ("b.cpp", "1")] {
            let (ok, err) = run(file, check);
            assert!(ok && !err.contains("error"), "{command:?} {file} {check:?}: {err}");
        }
    }
}

/// `Ast::reachable_exprs` reaches the expressions of `Ast::eval_loops`.
#[test]
fn the_kept_loops_are_reachable() {
    let dir = scratch::scratch("retired-reach");
    std::fs::write(dir.join("a.cpp"), [LIB, RANGES, USE].concat()).unwrap();
    front_end(&dir, &["-fsyntax-only", "a.cpp"], |fe| {
        let seen = fe.ast.reachable_exprs();
        let loops: Vec<_> =
            fe.ast.decls.ids().filter_map(|d| fe.ast.eval_loops(d)).flatten().collect();
        assert_eq!(loops.len(), 1);
        for l in loops {
            for e in [l.begin, l.end, l.cond, l.inc, l.elem] {
                assert!(seen[e.index() as usize], "{:?}", fe.ast.exprs.get(e).kind());
            }
        }
    });
}

/// An edit that removes the declaration which supplies the default argument
/// of an `end` is refused where only a `count` list, or only the
/// `eval_loops` table, holds the call that relies on it (spec/ast.md §5.1).
#[test]
fn removing_a_default_argument_of_a_counted_end_is_refused() {
    use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
    use kiln_ast::written_refs::RefRole;
    use kiln_driver::{RequalSession, respell_admissible};
    let dir = scratch::scratch("retired-default");
    let user = "namespace user { constexpr It<int> end(const Ints &r, int n = 3); void g(); }
      void user::g() {}\\n";
    let ranges = RANGES.replace(
        "constexpr It<int> end(const Ints &r) { return {r.d + 3}; }",
        "constexpr It<int> end(const Ints &r, int n) { return {r.d + n}; }",
    );
    assert_ne!(ranges, RANGES);
    let count = "namespace user { constexpr It<int> operator+(It<int> a, long n) { return {a.p + n}; }
      constexpr long operator-(It<int> a, It<int> b) { return a.p - b.p; } }
      constexpr user::Ints ui{{1, 2, 3}};
      int h() { int r = 0; template for (constexpr int v : ui) { r += v; } return r; }\\n";
    for (file, last) in [("a.cpp", count), ("b.cpp", USE), ("c.cpp", "")] {
        let text = [LIB, &ranges, user, last].concat();
        std::fs::write(dir.join(file), &text).unwrap();
        let mut o = FrontEndOptions::default();
        (o.written_refs, o.decl_extents, o.pp_record, o.record_lookups) = (true, true, true, true);
        front_end_with(o, &dir, &["-fsyntax-only", file], |fe| {
            let ast = fe.ast;
            // The second declaration of `end` for `Ints`.
            let ends: Vec<DeclId> = ast
                .decls
                .ids()
                .filter(|&d| {
                    ast.decls.get(d).kind() == DeclKind::Function
                        && ast.decls.get(d).name().as_ident().is_some_and(|s| {
                            ast.symbols().as_str(s) == "end"
                        })
                        && ast.decls.param_decls(d).len() == 2
                })
                .collect();
            assert_eq!(ends.len(), 2);
            let ns = NsRef::Real(ast.first(ast.decls.get(ends[0]).ctx().expect("a namespace")));
            let at = text.find("user::g()").expect("written") + "user::".len();
            let at = fe.sm.loc(fe.main_file.expect("a file"), u32::try_from(at).expect("small"));
            let (g, _) = ast
                .written_refs
                .iter()
                .find(|(_, r)| r.role == RefRole::Redecl && r.range.lo == at)
                .expect("a row");
            let remove = [(ns, ends[1])];
            let cf = NsCounterfactual { remove: &remove, ..NsCounterfactual::NONE };
            let record = fe.pp.record().expect("recorded");
            let session = RequalSession::new(ast, fe.sm, record, &cf);
            // Nothing needs the default in the last unit.
            let ok = respell_admissible(&session, g, 1, ns, false).is_ok();
            assert_eq!(ok, last.is_empty(), "{file}");
            let session = RequalSession::new(ast, fe.sm, record, &NsCounterfactual::NONE);
            assert!(respell_admissible(&session, g, 1, ns, false).is_ok(), "{file}");
        });
    }
}
'''
# drop leftovers
s=s.replace('''extern int alias __attribute__((alias("z"))); // ledger: a redeclaration of nothing
''','').replace('''    let facts = FACTS.replace(
        "extern int alias __attribute__((alias(\\"z\\"))); // ledger: a redeclaration of nothing\\n",
        "",
    );
''','').replace('STATEMENTS, &facts]','STATEMENTS, FACTS]')
s=s.replace('''    std::fs::write(dir.join("a.cpp"), format!("{text}int more = again<const volatile P>();\\n"))
        .unwrap_or_default();
''','').replace("template <class... T> struct List {};\n","")
open(P,'w').write(s)
