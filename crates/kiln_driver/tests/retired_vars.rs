//! Variables that sema made for a computation of its own and that no
//! statement declares have no initializer (spec/ast.md §2.4, §5.1;
//! WP-5619): those of an expansion statement and those of the body made
//! for the evaluator when a metafunction iterates a range argument
//! (spec/reflection.md §3.5), in the unit that made them, read back from a
//! PCH, and in a module importer.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::Ast;
use kiln_ast::decl::{DeclKind, VarEvalState};
use kiln_ast::ids::{DeclId, ExprId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// Runs kiln++ with `KILN_VERIFY_HELD_VARS=check`: whether it succeeded,
/// and what it wrote to stderr.
fn run_checked(dir: &Path, args: &[&str], check: &str) -> (bool, String) {
    let mut c = Command::new(kilnpp());
    c.env("KILN_VERIFY_HELD_VARS", check).env("KILN_SNAP_TIMING", "1");
    c.env("KILN_VERIFY_ODR_USES", "1");
    c.args(args).current_dir(dir).stdin(Stdio::null());
    let out = c.output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// Runs kiln++ with its held-variable check (spec/ast.md §5.1), and gives
/// what it wrote to stderr.
fn run_cli(dir: &Path, args: &[&str]) -> String {
    let (ok, err) = run_checked(dir, args, "1");
    assert!(ok, "kiln++ {args:?} failed:\n{err}");
    err
}

/// Runs the front end on `args` and gives `f` the unit; no errors.
fn front_end(dir: &Path, args: &[&str], f: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
    front_end_with(FrontEndOptions::default(), dir, args, f);
}

fn front_end_with(
    mut o: FrontEndOptions,
    dir: &Path,
    args: &[&str],
    f: impl FnOnce(&FrontEnd<'_, '_>) + Send,
) {
    o.working_directory = Some(dir.to_owned());
    o.pch_probe = false;
    let args: Vec<String> = BASE.iter().chain(args).map(|s| (*s).to_owned()).collect();
    let mut f = Some(f);
    let r = run_front_end("kiln++", &args, o, |fe| {
        assert_eq!(fe.diags.error_count(), 0, "{args:?}");
        f.take().expect("one unit")(fe);
    })
    .expect("the front end runs");
    assert_eq!(r.errors, 0, "{args:?}: {:?}", r.first_error);
}

const BASE: &[&str] = &["-std=c++26", "-freflection", "--target=x86_64-unknown-linux-gnu"];

/// `NAME I+N` for every implicit variable of a function whose name is in
/// `names`: `I` with an initializer, `N` without one through any accessor.
fn count(ast: &Ast, names: &[&str]) -> String {
    let mut n: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        if node.kind() != DeclKind::Var || !ast.decls.var_is_synthesized(d) {
            continue;
        }
        let name = node.name().as_ident().map_or("[]", |s| ast.symbols().as_str(s)).to_owned();
        if !names.contains(&name.as_str()) {
            continue;
        }
        let v = ast.decls.var(d).expect("a variable");
        let c = n.entry(name.clone()).or_default();
        if v.init.is_some() {
            c.0 += 1;
            continue;
        }
        c.1 += 1;
        assert_eq!(v.eval.state(), VarEvalState::NotEvaluated, "{name}");
        assert!(!v.spec.is_constexpr(), "{name}");
        assert_eq!(ast.static_init_fact(d), None, "{name}");
    }
    n.iter().map(|(k, (i, u))| format!("{k} {i}+{u}")).collect::<Vec<_>>().join(", ")
}

/// A `std::vector` the evaluator can fill and the intrinsics read, and the
/// intrinsic declared directly.
const LIB: &str = r"
void *operator new(decltype(sizeof 0), void *p) noexcept;
namespace std {
using size_t = decltype(sizeof 0);
template <class T> struct allocator {
  constexpr T *allocate(size_t n) { return static_cast<T *>(::operator new(n * sizeof(T))); }
  constexpr void deallocate(T *p, size_t) { ::operator delete(p); }
};
template <class T> constexpr T *construct_at(T *p, const T &v) { return ::new (static_cast<void *>(p)) T(v); }
template <class T> class vector {
  T *begin_ = nullptr, *end_ = nullptr, *cap_ = nullptr;
public:
  using value_type = T;
  constexpr vector() = default;
  vector(const vector &) = delete;
  constexpr ~vector() { if (begin_) allocator<T>().deallocate(begin_, cap_ - begin_); }
  constexpr void emplace_back(const T &v) {
    if (end_ == cap_) {
      size_t n = end_ - begin_, c = n ? 2 * n : 4;
      T *p = allocator<T>().allocate(c);
      for (size_t i = 0; i != n; ++i) std::construct_at(p + i, begin_[i]);
      if (begin_) allocator<T>().deallocate(begin_, n);
      begin_ = p; end_ = p + n; cap_ = p + c;
    }
    std::construct_at(end_, v); ++end_;
  }
  constexpr const T *data() const { return begin_; }
  constexpr size_t size() const { return end_ - begin_; }
  constexpr const T *begin() const { return begin_; }
  constexpr const T *end() const { return end_; }
};
template <class T> struct remove_ref { using type = T; };
template <class T> struct remove_ref<T &> { using type = T; };
template <class T> struct remove_ref<T &&> { using type = T; };
namespace ranges {
template <class R> using range_value_t = typename remove_ref<R>::type::value_type;
}
namespace meta {
using info = decltype(^^int);
template <class T> consteval T extract(info r);
template <class R> consteval info __kiln_reflect_constant_array(R &&r);
}
}
";

/// A user's containers, whose iterators are found by ADL and are neither
/// pointers nor the library's: `Rows` holds `int[2][3]`, walked by two
/// nested loops more.
const RANGES: &str = r"
namespace user {
template <class T> struct It {
  const T *p;
  constexpr const T &operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
};
template <class T> constexpr bool operator!=(It<T> a, It<T> b) { return a.p != b.p; }
struct Ints { using value_type = int; int d[3]; };
struct Rows { using value_type = int[2][3]; int d[1][2][3]; };
constexpr It<int> begin(const Ints &r) { return {r.d}; }
constexpr It<int> end(const Ints &r) { return {r.d + 3}; }
constexpr It<int[2][3]> begin(const Rows &r) { return {r.d}; }
constexpr It<int[2][3]> end(const Rows &r) { return {r.d + 1}; }
}
";

const THUNK: &[&str] = &[
    "__range1",
    "__begin1",
    "__end1",
    "__kiln_elems0",
    "__kiln_elem0_0",
    "__kiln_elem0_1",
    "__kiln_elem0_2",
];

const EXPANSION: &[&str] = &["__range", "__begin", "__end", "__iter", "__u", "[]"];

/// A metafunction over `Ints` in a consteval function, and one over `Rows`.
const USE: &str = r"
consteval int third() {
  user::Ints r{{0, 3, 6}};
  return std::meta::extract<const int *>(std::meta::__kiln_reflect_constant_array(r))[2];
}
inline constexpr int t = third();
static_assert(t == 6);
";
const USE_ROWS: &str = r"
constexpr user::Rows rows{{{{1, 2, 3}, {4, 5, 6}}}};
static_assert(std::meta::__kiln_reflect_constant_array(rows) !=
              std::meta::__kiln_reflect_constant_array(user::Ints{{1, 2, 3}}));
";

/// Expansion statements over a range counted by `!=`, over one counted by
/// `end - begin`, and over a local `constexpr` tuple-like object, whose
/// first binding attempt is abandoned.
const STATEMENTS: &str = r"
namespace std {
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
}
struct P { int x, y; template <std::size_t I> constexpr const int &get() const { return I ? y : x; } };
template <> struct std::tuple_size<const P> { static constexpr std::size_t value = 2; };
template <std::size_t I> struct std::tuple_element<I, const P> { using type = const int; };
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } };
namespace user {
constexpr It<int> operator+(It<int> a, long n) { return {a.p + n}; }
constexpr long operator-(It<int> a, It<int> b) { return a.p - b.p; }
}
inline constexpr user::Ints ui{{1, 2, 3}};
inline constexpr R gr{{3, 4}};
template <class T> constexpr int sum() {
  int r = 0;
  template for (constexpr int v : ui) { r += v; }
  template for (constexpr int v : gr) { r += v; }
  constexpr P t{3, 4};
  template for (constexpr auto v : t) { r += v; }
  return r;
}
inline constexpr int s = sum<int>();
static_assert(s == 20);
";

const THUNK_VARS: &str =
    "__begin1 0+1, __end1 0+1, __kiln_elem0_0 0+1, __kiln_elems0 0+1, __range1 0+1";
const ROWS_VARS: &str = "__begin1 0+4, __end1 0+4, __kiln_elem0_0 0+2, __kiln_elem0_1 0+1, \
     __kiln_elem0_2 0+1, __kiln_elems0 0+2, __range1 0+4";
const STATEMENT_VARS: &str = "[] 1+1, __begin 2+0, __end 0+2, __iter 5+1, __range 2+0, __u 2+2";

#[test]
fn an_iterated_range_argument_leaves_no_initialized_variable() {
    let dir = scratch::scratch("retired-thunk");
    std::fs::write(dir.join("a.cpp"), [LIB, RANGES, USE].concat()).unwrap();
    std::fs::write(dir.join("b.cpp"), [LIB, RANGES, USE_ROWS].concat()).unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        front_end(&dir, &["-fsyntax-only", level, "a.cpp"], |fe| {
            assert_eq!(count(fe.ast, THUNK), THUNK_VARS);
        });
        front_end(&dir, &["-fsyntax-only", level, "b.cpp"], |fe| {
            assert_eq!(count(fe.ast, THUNK), ROWS_VARS);
        });
    }
}

#[test]
fn a_body_that_is_not_compiled_is_retired_too() {
    // [expr.const]: whether a `constexpr` specialization whose address a
    // constant holds escalates is asked of its definition, so the evaluator
    // asks for the body of the metafunction and compiles nothing.
    let dir = scratch::scratch("retired-thunk-address");
    let lib = LIB.replace(
        "template <class R> consteval info __kiln_reflect",
        "template <class R> constexpr info __kiln_reflect",
    );
    assert_ne!(lib, LIB);
    let user = "constexpr auto *p = &std::meta::__kiln_reflect_constant_array<user::Ints &>;\n";
    std::fs::write(dir.join("a.cpp"), [&lib, RANGES, user].concat()).unwrap();
    front_end(&dir, &["-fsyntax-only", "a.cpp"], |fe| {
        assert_eq!(count(fe.ast, THUNK), THUNK_VARS);
    });
}

#[test]
fn a_body_that_cannot_be_built_is_retired_too() {
    // The range's iterator has no `++`: the thunk fails after its buffer
    // and the loop's variables were made.
    let dir = scratch::scratch("retired-thunk-fails");
    let ranges = RANGES.replace("constexpr It &operator++() { ++p; return *this; }", "");
    assert_ne!(ranges, RANGES);
    std::fs::write(dir.join("a.cpp"), [LIB, &ranges, USE].concat()).unwrap();
    let mut o = FrontEndOptions::default();
    o.working_directory = Some(dir.to_path_buf());
    let args: Vec<String> =
        BASE.iter().chain(&["-fsyntax-only", "a.cpp"]).map(|s| (*s).to_owned()).collect();
    let r = run_front_end("kiln++", &args, o, |fe| {
        assert!(!count(fe.ast, THUNK).is_empty());
        for v in count(fe.ast, THUNK).split(", ") {
            assert!(v.contains(" 0+"), "{v}");
        }
    })
    .expect("the front end runs");
    assert_ne!(r.errors, 0);
}

#[test]
fn retired_in_a_unit_that_reads_a_pch() {
    let dir = scratch::scratch("retired-pch");
    std::fs::write(dir.join("h.h"), [LIB, RANGES, STATEMENTS, USE].concat()).unwrap();
    std::fs::write(dir.join("m.cpp"), "static_assert(s == 20 && t == 6);\n").unwrap();
    let header = dir.join("h.h");
    let text = ["-fsyntax-only", "-include", header.to_str().unwrap(), "m.cpp"];
    front_end(&dir, &text, |fe| {
        let read = kiln_snap::from_bytes::<Ast>(&kiln_snap::to_bytes(fe.ast)).expect("decodes");
        for ast in [fe.ast, &read] {
            assert_eq!(count(ast, THUNK), THUNK_VARS);
            assert_eq!(count(ast, EXPANSION), STATEMENT_VARS);
            assert!(!retired(ast).is_empty());
            assert_eq!(retired(ast), retired(fe.ast));
            assert_eq!(loops(ast), [Some(vec![user_loop()]), None]);
        }
    });
    // The driver: a difference between the restored state and the text's
    // is an error, and so is a variable that breaks the held-variable
    // contract in the restored unit.
    let mut args = BASE.to_vec();
    args.extend(["-x", "c++-header", "h.h", "-o", "h.pch"]);
    run_cli(&dir, &args);
    let mut args = BASE.to_vec();
    args.extend(["-fsyntax-only", "-fkiln-pch-snapshot=check", "-include-pch", "h.pch", "m.cpp"]);
    let err = run_cli(&dir, &args);
    assert!(err.contains("snapshot-timing: restore"), "{err}");
}

#[test]
fn retired_in_a_module_importer() {
    let dir = scratch::scratch("retired-module");
    let module = |exported: &str| {
        ["export module m;\nexport extern \"C++\" {\n", LIB, RANGES, exported, "}\n"].concat()
    };
    std::fs::write(dir.join("m.cppm"), module(&[STATEMENTS, USE].concat())).unwrap();
    let mut args = BASE.to_vec();
    args.extend(["--precompile", "m.cppm", "-o", "m.pcm"]);
    run_cli(&dir, &args);
    // One importer evaluates again, one reads the exported constants only.
    // The evaluation that made the thunk changed the AST, so the module
    // file does not carry its result (spec/modules.md §11.11 "Fallback"):
    // the import evaluates it, and both importers have a thunk of their
    // own and its loops.
    let twice = "[] 2+2, __begin 4+0, __end 0+4, __iter 10+2, __range 4+0, __u 4+4";
    for (body, statements) in [
        ("static_assert(third() == 6 && sum<int>() == 20 && sum<long>() == 20);\n", twice),
        ("", STATEMENT_VARS),
    ] {
        std::fs::write(
            dir.join("u.cpp"),
            format!("import m;\n{body}int f() {{ return s + t; }}\n"),
        )
        .unwrap();
        front_end(&dir, &["-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"], |fe| {
            assert_eq!(count(fe.ast, THUNK), THUNK_VARS);
            assert_eq!(count(fe.ast, EXPANSION), statements);
            assert_eq!(loops(fe.ast), [Some(vec![user_loop()]), None]);
        });
    }
}

/// A comparison category and defaulted comparisons whose exception
/// specification is asked for before their definition: `cmp` is the
/// synthesized body's local, `i0` the index of its loop over an array.
const COMPARE: &str = r"
namespace std {
class strong_ordering {
  signed char v;
  constexpr explicit strong_ordering(signed char x) : v(x) {}
public:
  static const strong_ordering less, equal, equivalent, greater;
  friend constexpr bool operator!=(strong_ordering a, int) noexcept { return a.v != 0; }
  friend constexpr bool operator<(strong_ordering a, int) noexcept { return a.v < 0; }
};
inline constexpr strong_ordering strong_ordering::less(-1), strong_ordering::equal(0),
    strong_ordering::equivalent(0), strong_ordering::greater(1);
}
struct T { int v; std::strong_ordering operator<=>(const T &) const noexcept(false); };
struct A { int x; constexpr auto operator<=>(const A &) const = default; };
struct B { int x[2]; bool operator==(const B &) const = default; };
struct C { T t[2]; auto operator<=>(const C &) const = default; };
static_assert(noexcept(A{1} <=> A{2}));
static_assert(noexcept(B{} == B{}));
static_assert(!noexcept(C{} <=> C{}));
static_assert((A{1} <=> A{2}) < 0);
";

/// The body of a defaulted comparison that is built only to compute the
/// exception specification ([except.spec]) keeps no initialized variable;
/// `A`'s definition, built later, has the one `cmp` a statement declares.
#[test]
fn a_comparison_body_built_for_its_exception_specification_is_retired() {
    let dir = scratch::scratch("retired-compare");
    std::fs::write(dir.join("a.cpp"), COMPARE).unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        front_end(&dir, &["-fsyntax-only", level, "a.cpp"], |fe| {
            assert_eq!(count(fe.ast, &["cmp", "i0"]), "cmp 1+2, i0 0+2");
        });
    }
}

/// `eval_loops` of each specialization of the intrinsic: the scope of the
/// function each of the five expressions calls, `-` for a built-in one.
fn loops(ast: &Ast) -> Vec<Option<Vec<[String; 5]>>> {
    let scope = |e| called(ast, e).map_or_else(|| "-".to_owned(), |f| scope_name(ast, f));
    ast.decls
        .ids()
        .filter(|&d| {
            let n = ast.decls.get(d);
            n.kind() == DeclKind::Function
                && ast.spec_info(d).is_some()
                && n.name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == "__kiln_reflect_constant_array")
        })
        .map(|d| {
            Some(
                ast.eval_loops(d)?
                    .iter()
                    .map(|l| [l.begin, l.end, l.cond, l.inc, l.elem].map(scope))
                    .collect(),
            )
        })
        .collect()
}

/// The function that `e` calls, under conversions.
fn called(ast: &Ast, mut e: ExprId) -> Option<DeclId> {
    use kiln_ast::expr::ExprKind as K;
    loop {
        let ex = &ast.exprs;
        e = match ex.get(e).kind() {
            K::CallExpr | K::CXXMemberCallExpr | K::CXXOperatorCallExpr => ex.callee(e),
            K::DeclRefExpr | K::MemberExpr => {
                return Some(ex.decl(e)).filter(|&d| ast.decls.get(d).kind().is_function());
            }
            K::BinaryOperator | K::UnaryOperator => return None,
            _ => {
                let mut kids = Vec::new();
                ex.children_into(e, &ast.lists, &mut kids);
                *kids.first()?
            }
        };
    }
}

fn scope_name(ast: &Ast, f: DeclId) -> String {
    let c = ast.decls.get(f).ctx().expect("a scope");
    let n = ast.decls.get(c).name().as_ident();
    n.map_or(String::new(), |s| ast.symbols().as_str(s).to_owned())
}

fn user_loop() -> [String; 5] {
    ["user", "user", "user", "It", "It"].map(str::to_owned)
}

#[test]
fn the_loops_of_an_iterated_range_argument_are_kept() {
    let dir = scratch::scratch("retired-loops");
    let write = |name: &str, last: &str| {
        std::fs::write(dir.join(name), [LIB, RANGES, last].concat()).unwrap();
    };
    write("a.cpp", USE);
    write("b.cpp", USE_ROWS);
    // A range read by layout, called through a pointer: a body, no loop.
    // Called directly: no body.
    let v = "consteval int f(auto g) { std::vector<int> v; v.emplace_back(1);
               return std::meta::extract<const int *>(g(v))[0]; }\n";
    write(
        "c.cpp",
        &format!(
            "{v}static_assert(f(&std::meta::__kiln_reflect_constant_array<std::vector<int> &>) == 1);\n"
        ),
    );
    write(
        "d.cpp",
        &format!(
            "{v}static_assert(f([](auto &v) {{ return std::meta::__kiln_reflect_constant_array(v); }}) == 1);\n"
        ),
    );
    let of = |file: &str| {
        let mut out = Vec::new();
        front_end(&dir, &["-fsyntax-only", file], |fe| {
            out = loops(fe.ast);
            out.sort();
        });
        out
    };
    // The thunk itself calls the intrinsic on its `std::vector`.
    assert_eq!(of("a.cpp"), [None, Some(vec![user_loop()])]);
    // `int[2][3]`: the two inner loops walk arrays.
    let inner = ["-", "-", "-", "-", "-"].map(str::to_owned);
    assert_eq!(
        of("b.cpp"),
        [None, Some(vec![user_loop()]), Some(vec![user_loop(), inner.clone(), inner])]
    );
    assert_eq!(of("c.cpp"), [Some(vec![])]);
    assert_eq!(of("d.cpp"), [None]);
}

/// The variables sema retired in the unit, none of which has an
/// initializer.
fn retired(ast: &Ast) -> Vec<DeclId> {
    let all: Vec<_> = ast.decls.ids().filter(|&d| ast.decls.var_is_retired(d)).collect();
    for &d in &all {
        assert!(ast.decls.var_is_synthesized(d), "{}", var_name(ast, d));
        assert!(ast.decls.var(d).is_some_and(|v| v.init.is_none()), "{}", var_name(ast, d));
    }
    all
}

fn var_name(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("[]", |s| ast.symbols().as_str(s))
}

/// Destructurings whose first attempt, with static storage, is abandoned:
/// of a tuple-like object and of an aggregate; and variables of static
/// storage that keep their facts, those without a written initializer and
/// the objects of anonymous unions, which sema makes too.
const FACTS: &str = r"
struct A { int x, y; };
int sz;
static union { int nu; };
int f() {
  static int sn;
  thread_local int stl;
  static union { int bu; };
  constexpr P t{3, 4};
  constexpr A a{3, 4};
  int r = sn + sz + stl + nu + bu;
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
    std::fs::write(dir.join("a.cpp"), [LIB, RANGES, STATEMENTS, FACTS].concat()).unwrap();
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
        // `sum`'s and `f`'s tuple-like objects, and `f`'s aggregate.
        assert_eq!(names, ["[]", "[]", "[]", "__u", "__u", "__u", "__u"]);
        for d in gone {
            assert_eq!(ast.static_init_fact(d), None, "{}", var_name(ast, d));
        }
        for name in ["sz", "sn", "stl"] {
            let d = ast.decls.ids().find(|&d| var_name(ast, d) == name).expect(name);
            assert_eq!(ast.static_init_fact(d), Some(zero), "{name}");
        }
        // The objects of `static union { ... };`, which sema makes too.
        let unions = ast.decls.ids().filter(|&d| {
            ast.decls.var(d).is_some_and(|v| v.spec.storage() == VarStorage::Static)
                && ast.decls.var_is_synthesized(d)
                && ast.decls.get(d).ty().is_some_and(|t| ast.types.as_record(t).is_some())
        });
        assert_eq!(unions.map(|d| ast.static_init_fact(d)).collect::<Vec<_>>(), [Some(zero); 2]);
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
int twice = again<P>() + again<const P>() + sum<long>() + sum<int>();
constexpr auto twin = [](auto x) { int r = x; template for (constexpr auto v : ui) { r += v; } return r; };
int called = twin(1) + twin(2L);
";
    let again = "consteval int fourth() { user::Ints r{{1, 2, 3}};
      return std::meta::extract<const int *>(std::meta::__kiln_reflect_constant_array(r))[0]; }
    static_assert(fourth() == 1 && third() == 6);\n";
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
        for name in ["__begin", "__iter"] {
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
      static_assert(fourth() == 1);\n";
    std::fs::write(dir.join("m.cpp"), user).unwrap();
    // No record names a retired variable (the held-variable check), and
    // none is missing (`KILN_VERIFY_ODR_USES`).
    let mut args = BASE.to_vec();
    args.extend(["-fkiln-odr-uses", "-fsyntax-only", "-fkiln-pch-snapshot=check"]);
    args.extend(["-include-pch", "h.pch", "m.cpp"]);
    let err = run_cli(&dir, &args);
    assert!(err.contains("snapshot-timing: restore"), "{err}");
    // An importer instantiates and evaluates for itself.
    let module = ["export module m;\nexport extern \"C++\" {\n", &text, "}\n"].concat();
    std::fs::write(dir.join("m.cppm"), module).unwrap();
    let mut args = BASE.to_vec();
    args.extend(["-fkiln-odr-uses", "--precompile", "m.cppm", "-o", "m.pcm"]);
    run_cli(&dir, &args);
    std::fs::write(
        dir.join("u.cpp"),
        "import m;\nint m = sum<char>() + again<P>();\nstatic_assert(fourth() == 1);\n",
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
      template for (constexpr int v : r) { s += v; } return s; }\n";
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    std::fs::write(dir.join("b.cpp"), source.replace("held_verify_kept", "f")).unwrap();
    for command in [&["-fsyntax-only"][..], &["-c", "-o", "a.o"]] {
        let run = |file, check| {
            let args: Vec<&str> = BASE.iter().chain(command).copied().chain([file]).collect();
            run_checked(&dir, &args, check)
        };
        let (ok, err) = run("a.cpp", "1");
        assert!(!ok, "{command:?}");
        let want = "kiln internal check failed (KILN_VERIFY_HELD_VARS): variable '__end' of \
                    'held_verify_kept' has an initializer and is declared by no statement";
        assert!(err.contains(want), "{command:?}: {err}");
        for (file, check) in [("a.cpp", "0"), ("a.cpp", ""), ("b.cpp", "1")] {
            let (ok, err) = run(file, check);
            assert!(ok && !err.contains("error"), "{command:?} {file} {check:?}: {err}");
        }
    }
}

/// The check reports what is not retired in every context: a variable of a
/// statement expression in a local class or enumeration (its context is
/// the class or enumeration), and those of a comparison's body that was
/// built for its exception specification, which statements declare that
/// nothing reaches.
#[test]
fn the_check_reports_a_variable_of_every_context() {
    let dir = scratch::scratch("retired-planted-contexts");
    let range = "struct R { int d[2]; constexpr const int *begin() const { return d; }
      constexpr const int *end() const { return d + 2; } }; constexpr R r{{1, 2}};\n";
    let n = "({ template for (constexpr int v : r) (void)v; 4; })";
    for (name, body, variable) in [
        ("dmi", "struct S { int x = N; }; return S().x;", "'__end' of 'S'"),
        ("da", "struct S { int h(int k = N) { return k; } }; return S().h();", "'__end' of 'S'"),
        ("bound", "struct S { int a[N]; }; return sizeof(S);", "'__end' of 'S'"),
        ("enum", "enum E { e = N }; return e;", "'__end' of 'E'"),
    ] {
        let source = format!("{range}int held_verify_kept() {{ {} }}\n", body.replace('N', n));
        let file = format!("{name}.cpp");
        std::fs::write(dir.join(&file), source).unwrap();
        let args: Vec<&str> = BASE.iter().copied().chain(["-fsyntax-only", &file]).collect();
        let (ok, err) = run_checked(&dir, &args, "1");
        let want =
            format!("variable {variable} has an initializer and is declared by no statement");
        assert!(!ok && err.contains(&want), "{name}: {err}");
    }
    let source = "struct held_verify_kept { int a[2];
      bool operator==(const held_verify_kept &) const = default; };
    static_assert(noexcept(held_verify_kept{} == held_verify_kept{}));\n";
    std::fs::write(dir.join("cmp.cpp"), source).unwrap();
    let args: Vec<&str> = BASE.iter().copied().chain(["-fsyntax-only", "cmp.cpp"]).collect();
    let (ok, err) = run_checked(&dir, &args, "1");
    let want = "of 'operator==' has an initializer and is declared by no statement";
    assert!(!ok && err.contains(want), "{err}");
}

/// In an importer the check leaves out the variables of a function that is
/// merged into the module's definition and so has no body (spec/modules.md
/// §6), and still reports those of a function with a body of its own.
#[test]
fn the_check_reports_a_variable_of_an_importer() {
    let dir = scratch::scratch("retired-planted-importer");
    let header = "struct R { int d[2]; constexpr const int *begin() const { return d; }
      constexpr const int *end() const { return d + 2; } }; inline constexpr R r{{1, 2}};
    inline int merged() { static int kept = ONE; return kept; }\n";
    std::fs::write(dir.join("h.h"), header).unwrap();
    let module = "module;\n#define ONE 1\n#include \"h.h\"\nexport module m;\n";
    std::fs::write(dir.join("m.cppm"), module).unwrap();
    let own = "import m;\n#define ONE 1 + 0\n#include \"h.h\"\n
      int NAME() { int s = 0; template for (constexpr int v : r) { s += v; }
        return s + merged(); }\n";
    std::fs::write(dir.join("a.cpp"), own.replace("NAME", "held_verify_kept")).unwrap();
    std::fs::write(dir.join("b.cpp"), own.replace("NAME", "f")).unwrap();
    let run = |args: &[&str]| {
        run_checked(&dir, &BASE.iter().chain(args).copied().collect::<Vec<_>>(), "1")
    };
    let (ok, err) = run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
    assert!(ok, "{err}");
    let (ok, err) = run(&["-fsyntax-only", "-fmodule-file=m=m.pcm", "a.cpp"]);
    let want = "variable '__end' of 'held_verify_kept' has an initializer and is declared by no \
                statement";
    assert!(!ok && err.contains(want) && !err.contains("'kept'"), "{err}");
    let (ok, err) = run(&["-fsyntax-only", "-fmodule-file=m=m.pcm", "b.cpp"]);
    assert!(ok && !err.contains("error"), "{err}");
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
      void user::g() {}\n";
    let ranges = RANGES.replace(
        "constexpr It<int> end(const Ints &r) { return {r.d + 3}; }",
        "constexpr It<int> end(const Ints &r, int n) { return {r.d + n}; }",
    );
    assert_ne!(ranges, RANGES);
    let count =
        "namespace user { constexpr It<int> operator+(It<int> a, long n) { return {a.p + n}; }
      constexpr long operator-(It<int> a, It<int> b) { return a.p - b.p; } }
      constexpr user::Ints ui{{1, 2, 3}};
      int h() { int r = 0; template for (constexpr int v : ui) { r += v; } return r; }\n";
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
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == "end")
                        && ast
                            .decls
                            .function(d)
                            .is_some_and(|f| ast.lists.iter::<DeclId>(f.params).count() == 2)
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

/// Retired variables whose context is a local class or enumeration
/// (spec/ast.md §5.1), in a default member initializer, a member default
/// argument used by two calls, an array bound and an enumerator: the
/// inventory of used entities without a definition does not list them, no
/// command warns, and a PCH and a module importer have them as they are.
#[test]
fn a_retired_variable_of_a_local_class_is_not_used() {
    const LOCAL: &str = r"
struct In { int d[2]; constexpr user::It<int> begin() const { return {d}; }
  constexpr user::It<int> end() const { return {d + 2}; } };
inline constexpr In in{{3, 4}};
template <class T> int local() {
#define N ({ template for (constexpr int v : in) (void)v; 4; })
  struct S { int x = N; int a[N]; int h(int k = N) { return k; } };
  enum { e = N };
  S s;
  return s.x + s.h() + s.h() + e + (int)sizeof(s.a);
}
";
    let dir = scratch::scratch("retired-local-class");
    let text = [LIB, RANGES, STATEMENTS, LOCAL].concat();
    std::fs::write(dir.join("h.h"), &text).unwrap();
    std::fs::write(dir.join("m.cpp"), "int n = local<int>();\n").unwrap();
    let module = ["export module m;\nexport extern \"C++\" {\n", &text, "}\n"].concat();
    std::fs::write(dir.join("m.cppm"), module).unwrap();
    std::fs::write(dir.join("u.cpp"), "import m;\nint n = local<int>();\n").unwrap();
    let with = |more: &[&str]| {
        let args: Vec<&str> = BASE.iter().chain(more).copied().collect();
        run_cli(&dir, &args)
    };
    let quiet = |more: &[&str]| {
        let err = with(more);
        assert!(!err.contains("warning:") && !err.contains("'__end'"), "{more:?}: {err}");
    };
    quiet(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
    quiet(&["--precompile", "m.cppm", "-o", "m.pcm"]);
    let read = ["-include-pch", "h.pch", "m.cpp"];
    let import = ["-fmodule-file=m=m.pcm", "u.cpp"];
    let header = dir.join("h.h");
    let text = ["-include", header.to_str().unwrap(), "m.cpp"];
    for unit in [&text[..], &read, &import] {
        quiet(&[&["-fsyntax-only"], unit].concat());
        quiet(&[&["-c", "-o", "a.o"], unit].concat());
    }
    for unit in [&text[..], &import] {
        let mut o = FrontEndOptions::default();
        o.odr_uses = true;
        o.static_init_facts = true;
        front_end_with(o, &dir, &[&["-fsyntax-only"], unit].concat(), |fe| {
            let ast = fe.ast;
            let local = |&d: &DeclId| {
                ast.decls.get(d).ctx().is_some_and(|c| ast.decls.function(c).is_none())
            };
            let gone: Vec<DeclId> = retired(ast).into_iter().filter(local).collect();
            assert!(gone.iter().filter(|&&d| var_name(ast, d) == "__end").count() >= 4);
            let undefined: Vec<DeclId> = kiln_driver::used_but_undefined(ast).collect();
            for d in gone {
                let name = var_name(ast, d);
                assert!(!undefined.contains(&d), "{name}");
                assert_eq!(ast.static_init_fact(d), None, "{name}");
                assert_ne!(
                    ast.odr_use(d).expect("a variable").state,
                    kiln_ast::odr_uses::OdrUseState::Used,
                    "{name}"
                );
            }
            assert_eq!(ast.held_var_faults(), []);
        });
    }
}
