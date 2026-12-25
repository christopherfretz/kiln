//! The written references of the operand of `^^` ([expr.reflect];
//! spec/ast.md §18.4.1): the operand's last name has the entry the same
//! name has without `^^` in the same scope. Every case compiles the two
//! at one place and compares the lines of the dump.

use std::fmt::Write as _;
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, SourceManager};

/// The dump of `src` and its errors. The target is fixed: nothing in the
/// dump depends on it, and one target says so.
fn dump(src: &str) -> (String, Vec<String>) {
    parse(src, |ast, sm, file| ast.written_refs.dump(ast, sm, Some(file)))
}

/// What `read` reads of `src`, and the errors of `src`.
fn parse<R>(src: &str, read: impl FnOnce(&Ast, &SourceManager, FileId) -> R) -> (R, Vec<String>) {
    parse_with(src, false, read)
}

/// [`parse`], with substitution keys when `keys`.
fn parse_with<R>(
    src: &str,
    keys: bool,
    read: impl FnOnce(&Ast, &SourceManager, FileId) -> R,
) -> (R, Vec<String>) {
    parse_at(22, src, keys, read)
}

/// [`parse_with`] at clang compatibility level `level`.
fn parse_at<R>(
    level: u32,
    src: &str,
    keys: bool,
    read: impl FnOnce(&Ast, &SourceManager, FileId) -> R,
) -> (R, Vec<String>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions { clang_compat: level, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let opts = ParseOptions {
        std: Std::Cxx26,
        reflection: true,
        written_refs: true,
        written_ref_keys: keys,
        clang_compat: level,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let out = read(&tu.ast, &sm, file);
    drop(engine);
    let errors =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    (out, errors)
}

/// The rows of line `line`, without what says where the row is: its
/// range, its qualifier's position and the enclosing declaration; without
/// the mark ([`marks`] counts it), and without the operator `&` that a
/// control takes an address with.
fn rows(dump: &str, line: usize) -> Vec<String> {
    let at = format!("{line}:");
    let place = |w: &str| {
        w.starts_with("in=")
            || w.starts_with("spec=")
            || w == "op=^^"
            || (w.starts_with("q=") && !w.starts_with("q=specifier"))
    };
    dump.lines()
        .filter(|l| l.starts_with(&at))
        .map(|l| {
            let words = l.split_whitespace().skip(1).filter(|w| !place(w));
            let mut row = words.collect::<Vec<_>>().join(" ");
            if let Some(i) = row.find("q=specifier:") {
                let end = row[i..].find(' ').map_or(row.len(), |n| i + n);
                row.replace_range(i..end, "q=specifier");
            }
            row
        })
        .filter(|r| !r.starts_with("operator '&'"))
        .collect()
}

/// How many entries of line `line` are marked as the operand of a `^^`.
fn marks(dump: &str, line: usize) -> usize {
    let at = format!("{line}:");
    dump.lines().filter(|l| l.starts_with(&at) && l.contains(" op=^^ ")).count()
}

const PRE: &str = "using info = decltype(^^int); struct S { int a; static int s; int g(); int b : 3; \
    struct M { }; enum { me }; template<class U> int mt(); template<class U> struct MC { }; \
    template<class U> static int vt; int operator()(int); operator int() const; ~S(); union { int u; }; }; \
    int f(); extern int v; enum class E { e1 }; enum { e }; typedef S A; \
    template<class T> struct CT { int a; static int s; }; template<class T> using AT = CT<T>; \
    template<class T> int ft(); template<class T> constexpr int vt = 1; \
    template<class T> concept C = true; int operator+(S, S); template<class T> int operator-(S, T); \
    int operator\"\"_x(unsigned long long); \
    namespace q { namespace n { int x(); } namespace na = n; int f(); extern int v; struct S { }; \
    template<class T> struct CT { }; template<class T> int ft(); template<class T> concept C = true; \
    template<class T> constexpr int vt = 1; int operator-(S); } namespace qa = q; struct D : S { }; \
    namespace d { int df(); inline namespace i { int di(); } namespace dn { int x(); } } \
    using namespace d; static union { int au; };";

/// An operand, the control beside it, and what both have.
struct Case {
    name: &'static str,
    operand: &'static str,
    control: &'static str,
    want: Want,
}

enum Want {
    /// The rows of the two lines are equal, and one of them holds this.
    Same(&'static str),
    /// The control's rows hold the operand's, one of which holds this.
    In(&'static str),
}

fn check(pre: &str, cases: &[Case]) {
    let mut wrong = String::new();
    for c in cases {
        let (d, mut errors) = dump(&format!("{pre}\n{}\n", c.operand));
        let (control, more) = dump(&format!("{pre}\n{}\n", c.control));
        errors.extend(more);
        if !errors.is_empty() {
            writeln!(wrong, "{}: {errors:?}", c.name).unwrap();
            continue;
        }
        // One mark for each `^^`, on the operand's side only.
        let marked = (marks(&d, 2), marks(&control, 2));
        if marked != (c.operand.matches("^^").count(), c.control.matches("^^").count()) {
            writeln!(wrong, "{}: marks {marked:?}", c.name).unwrap();
        }
        let (got, control) = (rows(&d, 2), rows(&control, 2));
        let ok = match c.want {
            Want::Same(s) => got == control && got.iter().any(|r| r.contains(s)),
            Want::In(s) => {
                got.iter().all(|r| control.contains(r)) && got.iter().any(|r| r.contains(s))
            }
        };
        if !ok {
            writeln!(wrong, "{}:\n  operand {got:#?}\n  control {control:#?}", c.name).unwrap();
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

macro_rules! case {
    ($name:literal, $operand:literal, $control:literal, $want:literal) => {
        Case { name: $name, operand: $operand, control: $control, want: Want::Same($want) }
    };
    ($name:literal, $operand:literal, $control:literal, in $want:literal) => {
        Case { name: $name, operand: $operand, control: $control, want: Want::In($want) }
    };
}

/// Every kind of entity, unqualified, qualified and global.
#[test]
#[allow(clippy::too_many_lines, reason = "one table of cases")]
fn an_operand_has_the_row_of_its_name() {
    check(
        PRE,
        &[
            case!(
                "function",
                "constexpr auto r = ^^f;",
                "constexpr auto c = &f;",
                "expr 'f' -> f@"
            ),
            case!(
                "function-qualified",
                "constexpr auto r = ^^q::f;",
                "constexpr auto c = &q::f;",
                "routes=qual(q@"
            ),
            case!(
                "function-global",
                "constexpr auto r = ^^::f;",
                "constexpr auto c = &::f;",
                "routes=qual(::->f@"
            ),
            case!(
                "variable",
                "constexpr auto r = ^^v;",
                "constexpr auto c = &v;",
                "expr 'v' -> v@"
            ),
            case!(
                "variable-qualified",
                "constexpr auto r = ^^qa::v;",
                "constexpr auto c = &qa::v;",
                "expr 'v' -> q::v@"
            ),
            case!(
                "enumerator",
                "constexpr auto r = ^^e;",
                "constexpr auto c = e;",
                "expr 'e' -> e@"
            ),
            case!(
                "scoped-enumerator",
                "constexpr auto r = ^^E::e1;",
                "constexpr auto c = E::e1;",
                "expr 'e1' -> E::e1@"
            ),
            case!(
                "data-member",
                "constexpr auto r = ^^S::a;",
                "constexpr auto c = &S::a;",
                "expr 'a' -> S::a@"
            ),
            case!(
                "static-data-member",
                "constexpr auto r = ^^S::s;",
                "constexpr auto c = &S::s;",
                "expr 's' -> S::s@"
            ),
            case!(
                "member-function",
                "constexpr auto r = ^^S::g;",
                "constexpr auto c = &S::g;",
                "expr 'g' -> S::g@"
            ),
            case!(
                "member-enumerator",
                "constexpr auto r = ^^S::me;",
                "constexpr auto c = S::me;",
                "expr 'me' -> S::me@"
            ),
            case!(
                "inherited",
                "constexpr auto r = ^^D::a;",
                "constexpr auto c = &D::a;",
                "expr 'a' -> S::a@"
            ),
            case!("type", "constexpr auto r = ^^S;", "S *c;", "type 'S' -> S@"),
            case!("alias", "constexpr auto r = ^^A;", "A *c;", "type 'A' -> A@"),
            case!("member-type", "constexpr auto r = ^^S::M;", "S::M *c;", "type 'M' -> S::M@"),
            case!(
                "class-specialisation",
                "constexpr auto r = ^^CT<int>;",
                "CT<int> *c;",
                "template 'CT' -> CT@"
            ),
            case!(
                "operator",
                "constexpr auto r = ^^S::operator();",
                "constexpr auto c = &S::operator();",
                "expr 'operator()' -> S::operator()@"
            ),
            case!(
                "operator-function",
                "constexpr auto r = ^^operator+;",
                "constexpr auto c = &operator+;",
                "expr 'operator+' -> operator+@"
            ),
            case!(
                "operator-qualified",
                "constexpr auto r = ^^q::operator-;",
                "constexpr auto c = &q::operator-;",
                "expr 'operator-' -> q::operator-@"
            ),
            case!(
                "literal-operator",
                "constexpr auto r = ^^operator\"\"_x;",
                "constexpr auto c = &operator\"\"_x;",
                "expr 'operator\"\"_x' ->"
            ),
            case!(
                "conversion",
                "constexpr auto r = ^^S::operator int;",
                "constexpr auto c = &S::operator int;",
                "expr 'operator int' -> S::operator int@"
            ),
            case!(
                "function-template-id",
                "constexpr auto r = ^^ft<int>;",
                "constexpr auto c = &ft<int>;",
                "expr 'ft' -> ft<int>@"
            ),
            case!(
                "function-template-id-qualified",
                "constexpr auto r = ^^q::ft<int>;",
                "constexpr auto c = &q::ft<int>;",
                "expr 'ft' -> q::ft<int>@"
            ),
            case!(
                "member-template-id",
                "constexpr auto r = ^^S::mt<int>;",
                "constexpr auto c = &S::mt<int>;",
                "expr 'mt' -> S::mt<int>@"
            ),
            case!(
                "operator-template-id",
                "constexpr auto r = ^^operator-<int>;",
                "constexpr auto c = &operator-<int>;",
                "expr 'operator-' -> operator-<int>@"
            ),
            case!(
                "variable-template-id",
                "constexpr auto r = ^^vt<int>;",
                "constexpr auto c = vt<int>;",
                "expr 'vt' -> vt"
            ),
            case!(
                "computed-scope",
                "constexpr auto r = ^^decltype(S())::s;",
                "constexpr auto c = &decltype(S())::s;",
                "expr 's' -> S::s@"
            ),
            case!(
                "anonymous-union-member",
                "constexpr auto r = ^^S::u;",
                "constexpr auto c = &S::u;",
                "expr 'u' -> S::u@"
            ),
            case!(
                "namespace-anonymous-union-member",
                "constexpr auto r = ^^au;",
                "constexpr auto c = &au;",
                "steps=anon:union@"
            ),
            case!(
                "using-directive",
                "constexpr auto r = ^^df;",
                "constexpr auto c = &df;",
                "udir=d@"
            ),
            case!(
                "inline-namespace",
                "constexpr auto r = ^^di;",
                "constexpr auto c = &di;",
                "steps=udir:d@"
            ),
            case!(
                "parameter",
                "int r(int p) { constexpr auto r = ^^p; return 1; }",
                "int r(int p) { auto r = &p; return 1; }",
                "expr 'p' -> p@"
            ),
            case!(
                "local-variable",
                "int r() { static int l; constexpr auto r = ^^l; return 1; }",
                "int r() { static int l; constexpr auto r = &l; return 1; }",
                "expr 'l' ->"
            ),
            case!(
                "block-extern",
                "int r() { extern int be; constexpr auto r = ^^be; return 1; }",
                "int r() { extern int be; constexpr auto r = &be; return 1; }",
                "expr 'be' -> be@"
            ),
            case!(
                "block-function",
                "int r() { int lf(); constexpr auto r = ^^lf; return 1; }",
                "int r() { int lf(); constexpr auto r = &lf; return 1; }",
                "expr 'lf' ->"
            ),
            case!(
                "local-anonymous-union-member",
                "int r() { static union { int lu; }; constexpr auto r = ^^lu; return 1; }",
                "int r() { static union { int lu; }; constexpr auto r = &lu; return 1; }",
                "expr 'lu' ->"
            ),
            case!(
                "structured-binding",
                "int r() { int a[1]{}; auto [x] = a; constexpr auto r = ^^x; return 1; }",
                "int r() { int a[1]{}; auto [x] = a; auto r = &x; return 1; }",
                "expr 'x' -> x@"
            ),
            case!(
                "in-its-class",
                "struct R { int m; static consteval auto r() { return ^^m; } };",
                "struct R { int m; static consteval auto r() { return sizeof(m); } };",
                "expr 'm' -> R::m@"
            ),
            case!(
                "function-hides-namespace",
                "namespace h { int q(); constexpr auto r = ^^q; }",
                "namespace h { int q(); constexpr auto r = &q; }",
                "expr 'q' -> h::q@"
            ),
            case!(
                "splice-scope",
                "constexpr auto r = ^^[: ^^q::n :]::x;",
                "constexpr auto c = &[: ^^q::n :]::x;",
                "expr 'x' -> q::n::x@"
            ),
        ],
    );
}

/// A member of an anonymous union: lookup finds the `IndirectField`, and
/// the entries of `&O::ua` and `^^O::ua` both name it, not the field it
/// leads to. A reader that has the reflected field unwraps the entry's
/// entity.
#[test]
fn a_member_of_an_anonymous_union_is_its_indirect_field() {
    let src = "struct O { union { int ua; }; };\nauto p = &O::ua; constexpr auto r = ^^O::ua;\n";
    let (found, errors) = parse(src, |ast, sm, _| {
        let named = ast.written_refs.iter().filter(|(_, r)| sm.span_text(r.range) == Some("ua"));
        named.map(|(_, r)| r.entity.map(|d| (d, ast.decls.get(d).kind()))).collect::<Vec<_>>()
    });
    assert!(errors.is_empty(), "{errors:?}");
    let [Some(control), Some(operand)] = found[..] else { panic!("{found:?}") };
    assert_eq!(operand, control);
    assert_eq!(operand.1, DeclKind::IndirectField);
}

/// Templates and variable templates: the reflection holds the template,
/// the control needs arguments and names the specialization.
#[test]
fn an_operand_without_arguments_names_the_template() {
    for (operand, want) in [
        ("^^ft", "expr 'ft' -> ft@1 routes=ord(::->ft@1)"),
        ("^^q::ft", "expr 'ft' -> q::ft@1 routes=qual(q@1->q::ft@1)"),
        ("^^S::mt", "expr 'mt' -> S::mt@1"),
        ("^^vt", "expr 'vt' -> vt@1 routes=ord(::->vt@1)"),
        ("^^q::vt", "expr 'vt' -> q::vt@1 routes=qual(q@1->q::vt@1)"),
        ("^^S::vt", "expr 'vt' -> S::vt@1"),
        ("^^S::~S", "expr 'S' -> S::~S@1"),
    ] {
        let (d, errors) = dump(&format!("{PRE}\nconstexpr auto r = {operand};\n"));
        assert!(errors.is_empty(), "{operand}: {errors:?}");
        let got: Vec<String> = rows(&d, 2).iter().map(|r| no_columns(r)).collect();
        assert!(
            got.iter().any(|r| r == want || r.starts_with(&format!("{want} tilde="))),
            "{got:#?}"
        );
    }
}

/// `row` without the columns of its positions.
fn no_columns(row: &str) -> String {
    let mut out = String::new();
    let mut rest = row;
    while let Some(i) = rest.find("@1:") {
        out.push_str(&rest[..i + 2]);
        rest = rest[i + 3..].trim_start_matches(|c: char| c.is_ascii_digit());
    }
    out + rest
}

/// `^^T::a`: a dependent entry in the pattern and one per specialization,
/// as the control's.
#[test]
fn a_dependent_operand_has_an_entry_per_specialization() {
    let cases: &[(&str, &str, &str, usize)] = &[
        ("member", "^^T::a", "&T::a", 2),
        ("static-member", "^^T::s", "&T::s", 2),
        ("member-function", "^^T::g", "&T::g", 2),
        ("enumerator", "^^T::me", "T::me", 2),
        ("anonymous-union-member", "^^T::u", "&T::u", 2),
        ("function-template-id", "^^ft<T>", "&ft<T>", 2),
        ("function-template-id-qualified", "^^q::ft<T>", "&q::ft<T>", 2),
        ("member-of-specialization", "^^CT<T>::a", "&CT<T>::a", 2),
        ("variable-template-id", "^^vt<T>", "vt<T>", 0),
        ("type-member", "^^typename T::M", "(typename T::M *)nullptr", 2),
        ("non-dependent", "^^f", "&f", 0),
        ("non-dependent-member", "^^S::a", "&S::a", 0),
    ];
    let mut wrong = String::new();
    for &(name, operand, control, specs) in cases {
        let program = |x| {
            format!(
                "{PRE}\ntemplate<class T> constexpr auto r = {x};\n\
                 constexpr auto r1 = r<S>; constexpr auto r2 = r<D>;\n"
            )
        };
        let (d, mut errors) = dump(&program(operand));
        let (control, more) = dump(&program(control));
        errors.extend(more);
        if !errors.is_empty() {
            writeln!(wrong, "{name}: {errors:?}").unwrap();
            continue;
        }
        // The mark is the pattern entry's.
        let marked = (marks(&d, 2), marks(&control, 2));
        let (got, control) = (rows(&d, 2), rows(&control, 2));
        let n = d.lines().filter(|l| l.starts_with("2:") && l.contains(" spec=r<")).count();
        // `T` in the operand's qualifier and in arguments has no entry per
        // specialization: they are all the operand's.
        if got != control || n != specs || marked != (1, 0) {
            writeln!(wrong, "{name}: {n} specs\n  operand {got:#?}\n  control {control:#?}")
                .unwrap();
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// `^^d` reads the declaration of `d`, as any other use of its name does
/// (spec/ast.md §18.14.11): a key over the one is certified as a key over
/// the other. A declaration that reads the closure `lam` is unaccounted.
#[test]
fn an_operand_charges_a_key_as_its_name_does() {
    let pre = "constexpr auto lam = [](int v) { return v + 1; };\n\
        constexpr int one = 1; int g(long); int f(decltype(lam(1), 1L));\n\
        template <class T> constexpr int vt = lam(1);\n\
        template <class T> constexpr int wt = 1;\n\
        template <class T> int ft(decltype(lam(1), 1L)); template <class T> int gt(long);\n\
        template <class T> concept K = lam(1) == 2; template <class T> concept L = true;\n\
        enum E { x = lam(1) }; enum F { x1 = 1 };\n\
        struct S { static int f(long); static int g(long); };\n\
        struct M { template <class U> static int mt(decltype(lam(1), 1L)); };\n\
        struct N { template <class U> static int nt(long); };\n\
        int S::f(decltype(lam(1), 1L)) { return 0; }\n\
        template <class T, int N = lam(1)> struct cd {}; template <class T, int N = 1> struct ce {};\n\
        template <class T, decltype(lam(1)) N = 1> struct ct {};\n\
        template <class T> requires (lam(1) > 0) struct cr {};\n\
        struct O { template <class T, int N = lam(1)> struct mc {}; };\n\
        template <class Z> struct OT { template <class T, int N = lam(1)> struct mc {}; };\n\
        template <unsigned long R> struct P {};\n";
    // The operand, its control and the argument for `T`; certified or not.
    let cases = [
        ("^^lam", "lam", "int", false),
        ("^^one", "one", "int", true),
        ("^^f", "&f", "int", false),
        ("^^g", "&g", "int", true),
        ("^^vt<int>", "vt<int>", "int", false),
        ("^^wt<int>", "wt<int>", "int", true),
        ("^^vt", "vt<int>", "int", false),
        ("^^wt", "wt<int>", "int", true),
        ("^^ft", "&ft<int>", "int", false),
        ("^^gt", "&gt<int>", "int", true),
        ("^^ft<int>", "&ft<int>", "int", false),
        ("^^gt<int>", "&gt<int>", "int", true),
        ("^^ft<T>", "&ft<T>", "int", false),
        ("^^gt<T>", "&gt<T>", "int", true),
        ("^^M::mt<T>", "&M::mt<T>", "int", false),
        ("^^N::nt<T>", "&N::nt<T>", "int", true),
        ("^^K", "K<int>", "int", false),
        ("^^L", "L<int>", "int", true),
        ("^^x", "x", "int", false),
        ("^^x1", "x1", "int", true),
        // A class template's head: nothing else reads it, because `^^cd`
        // forms no specialization.
        ("^^cd", "cd<int> *", "int", false),
        ("^^ce", "ce<int> *", "int", true),
        ("^^ct", "ct<int> *", "int", false),
        ("^^cr", "cr<int> *", "int", false),
        ("^^cd<int>", "cd<int> *", "int", false),
        ("^^O::mc", "O::mc<int> *", "int", false),
        ("^^OT<int>::mc", "OT<int>::mc<int> *", "int", false),
        ("^^T::template mc", "typename T::template mc<int> *", "O", false),
        ("^^T::x", "T::x", "E", false),
        ("^^T::x1", "T::x1", "F", true),
        ("^^T::f", "&T::f", "S", false),
        ("^^T::g", "&T::g", "S", true),
    ];
    let mut src = pre.to_owned();
    for (i, (op, control, arg, _)) in cases.iter().enumerate() {
        let _ = writeln!(
            src,
            "template <class T> using O{i}_ = P<sizeof({op})>; O{i}_<{arg}> o{i};\n\
             template <class T> using C{i}_ = P<sizeof({control})>; C{i}_<{arg}> c{i};"
        );
    }
    let ((dump, misses), errors) = parse_with(&src, true, |ast, sm, file| {
        (ast.written_refs.dump(ast, sm, Some(file)), ast.written_refs.naming_audit_misses())
    });
    assert_eq!(errors, Vec::<String>::new());
    assert_eq!(misses, 0);
    let certified = |alias: String| {
        let key = format!("keys  key=alias:{alias}@");
        let line = dump.lines().find(|l| l.starts_with(&key) && l.contains(" cert="));
        line.unwrap_or_else(|| panic!("{alias}:\n{dump}")).ends_with(" cert=1")
    };
    let mut wrong = String::new();
    for (i, (op, control, _, want)) in cases.iter().enumerate() {
        let got = (certified(format!("O{i}_")), certified(format!("C{i}_")));
        if got != (*want, *want) {
            let _ = writeln!(wrong, "{op} / {control}: {got:?}, expected {want}");
        }
    }
    assert_eq!(wrong, "");
}

/// `^^TT` reads the head of the template that `TT` stands for, wherever
/// the key writes it: as `^^cd` does, and as the specialization that
/// `TT<int, 2>` forms.
#[test]
fn an_operand_reads_the_argument_of_a_template_template_parameter() {
    let pre = "constexpr auto lam = [](int v) { return v + 1; };\n\
        template <unsigned long R> struct P {};\n\
        struct O { template <class T, int N = lam(1)> struct mc {}; };\n\
        template <class Z> struct OT { template <class T, int N = lam(1)> struct mc {}; };\n\
        template <class T, int N = lam(1)> struct cd {}; template <class T, int N = 1> struct ce {};\n\
        template <class T, decltype(lam(1)) N = 1> struct ct {};\n";
    let head = "template <template <class, int> class TT";
    // Where the key writes `E`, its kind and name, and its use with `A`.
    let positions = [
        ("> using X = P<sizeof(E)>;", "alias:X", "X<A> x;"),
        (", class U = P<sizeof(E)>> struct X {};", "default:X", "X<A> x;"),
        (", unsigned long N = sizeof(E)> struct X {};", "default:X", "X<A> x;"),
        ("> struct X<TT, P<sizeof(E)>> {};", "partial:X", "X<A, P<8>> x;"),
        ("> concept X = sizeof(E) > 0;", "sat:X", "constexpr bool x = X<A>;"),
        (
            "> concept X = requires { requires sizeof(E) > 0; };",
            "sat:X",
            "constexpr bool x = X<A>;",
        ),
        ("> requires (sizeof(E) > 0) int X();", "sat:X", "int x = X<A>();"),
        ("> int X() requires (sizeof(E) > 0);", "sat:X", "int x = X<A>();"),
        ("> using X = P<sizeof(E)>; };", "alias:M::X", "M::X<A> x;"),
        ("> concept X = noexcept(E) || true;", "sat:X", "constexpr bool x = X<A>;"),
    ];
    let mut wrong = String::new();
    for (rest, key, usage) in positions {
        for (arg, certified) in
            [("cd", false), ("ct", false), ("O::mc", false), ("OT<int>::mc", false), ("ce", true)]
        {
            let mut cert = |operand: &str| {
                let before = match key {
                    "partial:X" => {
                        "template <template <class, int> class TT, class U> struct X {};\n"
                    }
                    "alias:M::X" => "struct M { ",
                    _ => "",
                };
                let src = format!("{pre}{before}{head}{rest}\n{usage}\n")
                    .replace("(E)", &format!("({operand})"))
                    .replace("<A", &format!("<{arg}"));
                let (d, errors) = parse_with(&src, true, |ast, sm, file| {
                    ast.written_refs.dump(ast, sm, Some(file))
                });
                assert_eq!(errors, Vec::<String>::new(), "{src}");
                let keys: Vec<_> = d
                    .lines()
                    .filter(|l| l.starts_with(&format!("keys  key={key}@")))
                    .filter_map(|l| l.split_once(" cert="))
                    .map(|(_, c)| c == "1")
                    .collect();
                if keys.len() != 1 {
                    writeln!(wrong, "{key} {operand}: {keys:?}\n{src}{d}").unwrap();
                }
                keys.first().copied()
            };
            let control = if rest.contains("noexcept") { "TT<int, 2>()" } else { "TT<int, 2> *" };
            let got = (cert("^^TT"), cert(control));
            // The operand of a `noexcept` is a skipped place (§18.14.15).
            let certified = certified && !rest.contains("noexcept");
            if got != (Some(certified), Some(certified)) {
                writeln!(wrong, "{rest} with {arg}: {got:?}, expected {certified}").unwrap();
            }
        }
    }
    assert_eq!(wrong, "");
}

/// KNOWN LIMIT (WP-6251; spec/ast.md §18.14.11): the `cert=1` of the first
/// program of each pair is FALSE. The arguments of a partial specialization
/// of a member template are substituted when the enclosing class is
/// instantiated, and no key is open then, so what they read through a
/// parameter of the enclosing template (`lam` here) charges nothing. The
/// second program writes the entity itself and is charged. WP-6251 turns
/// the first of each pair to `unaccounted=1 cert=0`.
#[test]
fn known_limit_a_member_partial_specialization_is_falsely_certified() {
    let lam = "constexpr auto lam = [](int v) { return v + 1; };\n\
        template <unsigned long> struct P {};\n";
    let head = "template <class T, int N = lam(1)> struct hd {};\n\
        template <template <class, int> class TT> struct S {\n\
          template <class U, class V> struct X {};\n\
          template <class U> struct X<U, P<sizeof(E)>> { int q; };\n\
        };\n\
        int y = S<hd>::X<int, P<8>>{}.q;\n";
    let value = "template <class T> struct hv { static constexpr int v = lam(1); };\n\
        template <class T> struct S {\n\
          template <class U, class V> struct X { static constexpr int k = 0; };\n\
          template <class U> struct X<U, P<[:E:]::v>> { static constexpr int k = 1; };\n\
        };\n\
        static_assert(S<hv<int>>::X<int, P<2>>::k == 1);\n";
    let accounts = |level: u32, src: &str| {
        let (d, errors) =
            parse_at(level, src, true, |ast, sm, file| ast.written_refs.dump(ast, sm, Some(file)));
        assert_eq!(errors, Vec::<String>::new(), "{src}");
        let keys = d.lines().filter(|l| l.starts_with("keys  key=partial:S<"));
        keys.filter_map(|l| Some(l[l.find(" rows=")? + 1..].to_owned())).collect::<Vec<_>>()
    };
    for level in [22, 19] {
        for (rest, through, direct) in [(head, "^^TT", "^^hd"), (value, "^^T", "^^hv<int>")] {
            let src = |operand: &str| format!("{lam}{rest}").replace('E', operand);
            assert_eq!(accounts(level, &src(through)), ["rows=0 unaccounted=0 cert=1"], "{level}");
            assert_eq!(accounts(level, &src(direct)), ["rows=0 unaccounted=1 cert=0"], "{level}");
        }
        // Why it is false: another body of `lam` selects the primary template.
        let other = format!("{lam}{value}").replace('E', "^^T").replace("v + 1", "v + 5");
        assert_eq!(accounts(level, &other.replace("k == 1)", "k == 0)")), Vec::<String>::new());
    }
}

/// A variable template-id through a using-declaration: `found=` and the
/// routes go through the declaration, as for the name without `^^` in the
/// same scope; in a pattern, and in the entry of each specialization.
#[test]
fn a_variable_template_id_is_found_as_its_name_is() {
    const VT: &str = "namespace q { template<class T> constexpr int vt = 1; \
        template<class T> constexpr int vp = 1; template<class T> constexpr int vp<T *> = 2; } \
        namespace u { using q::vt; using q::vp; } using u::vt; \
        struct Bs { template<class T> static constexpr int mv = 1; \
        template<class T> static constexpr int mp = 1; \
        template<class T> static constexpr int mp<T *> = 2; }; \
        struct T1 : Bs { using Bs::mv; using Bs::mp; }; struct T2 : Bs { };";
    // The operand (its control is the same without `^^`), what its rows
    // hold, and in how many of them.
    let cases = [
        ("u::vt<int>", "found=u::vt@", 1),
        ("vt<int>", "found=vt@", 1),
        ("::vt<int>", "found=vt@", 1),
        ("u::template vt<int>", "found=u::vt@", 1),
        ("u::vp<int *>", "found=u::vp@", 1),
        ("T1::mv<int>", "found=T1::mv@", 1),
        ("T1::template mv<int>", "found=T1::mv@", 1),
        ("T1::mp<int *>", "found=T1::mp@", 1),
        ("T2::mv<int>", "naming=T2@", 0),
        ("u::vt<T>", "found=u::vt@", 1),
        ("vt<T>", "found=vt@", 1),
        ("u::vp<T *>", "found=u::vp@", 1),
        ("T1::mv<T>", "found=T1::mv@", 1),
        // The pattern's entry is dependent; the specialization's has it.
        ("A::template mv<int>", "found=T1::mv@", 1),
        ("A::template mv<T>", "found=T1::mv@", 1),
        ("A::template mp<int *>", "found=T1::mp@", 1),
    ];
    let mut wrong = String::new();
    for (name, want, n) in cases {
        let program = |op: &str| {
            format!(
                "{VT}\ntemplate<class T, class A> constexpr auto r = {op}{name};\n\
                 constexpr auto s = r<int, T1>;\n"
            )
        };
        let (d, mut errors) = dump(&program("^^"));
        let (control, more) = dump(&program(""));
        errors.extend(more);
        let (got, control) = (rows(&d, 2), rows(&control, 2));
        let found = got.iter().filter(|r| r.contains(want)).count();
        if !errors.is_empty() || got != control || found != n {
            writeln!(wrong, "{name}: {errors:?}\n  operand {got:#?}\n  control {control:#?}")
                .unwrap();
        }
    }
    assert_eq!(wrong, "");
}

/// The declarations that [`FAILING_OPERANDS`] fail over.
const FAILING_CLASSES: &str = "struct N { }; struct Ov { static int zz(int); static int zz(long); }; \
    struct Ty { using zz = int; }; class Pr { static int zz; }; struct Bz { static int zz; }; \
    struct Zu : Bz { using Bz::zz; }; template<auto> struct I; template<class...> struct Q { }; \
    template<class T> concept Big = sizeof(T) > 99; template<Big T> int bf(); \
    template<Big T> constexpr int bv = 1; namespace q { using ::bf; using ::bv; } \
    struct M { template<Big T> static int bf(); template<Big T> static constexpr int bv = 1; \
        struct In { template<int> static int ti; template<class> static int tt; }; }; \
    template<Big T> struct Bc { static int z; }; \
    template<class T> int two(int); template<class T> int two(long); \
    struct Tw { template<class T> static int two(int); template<class T> static int two(long); }; \
    struct Mx { static int zz(int); template<class T> static int zz(T); };";

/// The class, the operand and its control, and whether the failed key and
/// the key of the constraint are certified. A set of overloads is listed
/// in no row, and the arguments behind a failed template name are skipped
/// places (§18.14.15).
const FAILING_OPERANDS: [(&str, &str, &str, bool, bool); 21] = [
    ("N", "^^T::zz", "&T::zz", true, true),
    ("N", "^^T::template zz<int>", "&T::template zz<int>", true, false),
    ("Ty", "^^T::zz", "&T::zz", true, true),
    ("Pr", "^^T::zz", "&T::zz", true, true),
    ("int", "^^T::zz", "&T::zz", true, false),
    ("Zu", "^^T::zz", "", true, true),
    ("Ov", "^^T::zz", "", false, false),
    ("Mx", "^^T::zz", "", false, false),
    ("int", "^^two<T>", "", false, false),
    ("Tw", "^^T::template two<int>", "", false, false),
    ("N", "^^typename T::zz", "(typename T::zz *)nullptr", true, true),
    ("N", "[: ^^T::zz :]", "", true, true),
    // A template-id found in the pattern, whose constraint fails.
    ("N", "^^bf<T>", "&bf<T>", false, false),
    ("N", "^^q::bf<T>", "&q::bf<T>", false, false),
    ("N", "^^M::bf<T>", "&M::bf<T>", false, false),
    ("N", "^^bv<T>", "bv<T>", false, false),
    ("N", "^^q::bv<T>", "q::bv<T>", false, false),
    ("N", "^^M::bv<T>", "M::bv<T>", false, false),
    ("N", "^^Bc<T>", "(Bc<T> *)nullptr", false, false),
    // The member template takes other arguments; the arguments fail.
    ("M", "^^T::In::template ti<int>", "&T::In::template ti<int>", true, false),
    (
        "M",
        "^^T::In::template tt<typename T::zz>",
        "&T::In::template tt<typename T::zz>",
        false,
        false,
    ),
];

/// A partial specialization that fails on its `^^` operand commits its key as
/// failed, as over the same name without `^^`: no attempt is lost, and the
/// certificate is the control's. So is that of a constraint that is
/// unsatisfied for its operand. A deduction whose signature holds the operand
/// commits none, because the header of its key prints `...` there (§18.14.12).
#[test]
fn an_attempt_that_fails_on_an_operand_commits_its_key() {
    // The positions whose attempt commits no key.
    const WITHHELD: [&str; 3] = ["signature", "template argument", "noexcept operand"];
    // Where `E` fails, and the last line, which makes it fail for `A`.
    let deduction = "template<class T> int s(long);\nauto r = s<A>(0);";
    let positions = [
        ("signature", "template<class T> auto s(int) -> decltype(E);", deduction),
        ("default argument", "template<class T, class = decltype(E)> int s(int);", deduction),
        ("template argument", "template<class T> int s(I<(E)> *);", deduction),
        ("noexcept operand", "template<class T> Q<decltype(noexcept(E))> s(int);", deduction),
        (
            "partial specialization",
            "template<class T, class = void> struct s { }; \
             template<class T> struct s<T, decltype(void(E))> { };",
            "\ns<A> r;",
        ),
        // Constraints: the key is there and unsatisfied.
        ("concept", "template<class T> concept s = sizeof(E) > 0;", "\nconstexpr bool r = s<A>;"),
        ("concept, noexcept", "template<class T> concept s = noexcept(E);", "\nbool r = s<A>;"),
        ("requires-clause", "template<class T> requires (sizeof(E) > 0) int s(int);", deduction),
        (
            "trailing requires-clause",
            "template<class T> int s(int) requires (sizeof(decltype(E) *) > 0);",
            deduction,
        ),
    ];
    let mut wrong = String::new();
    for (position, pattern, rest) in positions {
        // The row of an unsatisfied constraint names no entity, so the control
        // has more rows; its `&` would be accounted for itself.
        let constraint = rest.contains("bool r") || pattern.contains("requires");
        let mark = if constraint { " unsatisfied" } else { " failed" };
        let withheld = WITHHELD.contains(&position);
        for (class, operand, control, attempt, unsatisfied) in FAILING_OPERANDS {
            let certified = if constraint { unsatisfied } else { attempt };
            // WP-5645's walk over the members of a class certifies none in a
            // unit with a reflection (WP-6098), and no class with a
            // using-declaration in any unit (WP-6450).
            let walked = constraint && matches!(class, "Ty" | "Zu");
            let control = if constraint { control.trim_start_matches('&') } else { control };
            let failed = |e: &str| {
                let src = format!("{FAILING_CLASSES}\n{pattern}\n{rest}\n")
                    .replace("(E)", &format!("({e})"))
                    .replace("<A>", &format!("<{class}>"));
                let (d, errors) = parse_with(&src, true, |ast, sm, file| {
                    ast.written_refs.dump(ast, sm, Some(file))
                });
                // The certificate, and how many rows account for the failure
                // (the operator `&` of a control has one of its own).
                let failed = || d.lines().filter(|l| l.contains(mark));
                let rows = failed().filter(|l| !l.starts_with("keys ") && !l.contains(" '&' "));
                let rows = rows.count();
                let keys: Vec<(bool, usize)> = failed()
                    .filter(|l| {
                        l.starts_with(if constraint { "keys  key=sat:s@" } else { "keys " })
                    })
                    .filter_map(|l| l.split_once(" cert="))
                    .map(|(_, c)| (c == "1", rows))
                    .collect();
                let lost = d.lines().any(|l| l.contains(" frame=discarded-no-key"));
                (keys, errors, lost)
            };
            let (got, errors, lost) = failed(operand);
            let as_control = control.is_empty() || {
                let (want, errors, _) = failed(control);
                let same_rows = !certified || constraint || withheld || {
                    want.len() == 1 && got.len() == 1 && want[0].1 == got[0].1
                };
                // The `&` of a control is a skipped place.
                errors.is_empty()
                    && same_rows
                    && want.len() == 1
                    && (want[0].0 == certified || (certified && control.starts_with('&')))
            };
            let as_wanted = if withheld {
                // A template-id that fails before a lookup has no miss.
                got.is_empty() && (lost || operand.contains("<T>"))
            } else {
                got.len() == 1 && got[0].0 == (certified && !walked) && !lost
            };
            if !as_wanted || !errors.is_empty() || !as_control {
                writeln!(wrong, "{position}, {class}, {operand}: {got:?} {lost} {errors:?}")
                    .unwrap();
            }
        }
    }
    assert_eq!(wrong, "");
    // A qualifier that fails with no row of its own charges a miss, and the
    // name behind it was not reached.
    let partial = "template<class T, class = void> struct s { }; \
        template<class T> struct s<T, decltype(void(^^Bc<T>::z))> { };\ns<A> r;";
    let (d, errors) = parse_with(
        &format!("{FAILING_CLASSES}\n{partial}\n").replace("<A>", "<N>"),
        true,
        |ast, sm, file| ast.written_refs.dump(ast, sm, Some(file)),
    );
    assert_eq!(errors, Vec::<String>::new());
    assert!(d.lines().any(|l| l.contains(" rows=0 unaccounted=2 failed cert=0")), "{d}");
}

/// A requirement that fails on its operand charges its key one miss, for an
/// overload set as for any other failure: the set is not charged again.
#[test]
fn a_requirement_charges_one_miss_for_its_operand() {
    let mut wrong = String::new();
    for (class, operand, _, _, _) in FAILING_OPERANDS {
        // The template argument behind the failed name is charged as well, as
        // without the `^^`.
        let argument = ["<T>", "<typename T::zz>"].iter().any(|a| operand.contains(a));
        let misses = if argument { 2 } else { 1 };
        let src = format!(
            "{FAILING_CLASSES}\ntemplate<class T> concept K = requires {{ {operand}; }};\n\
             constexpr bool r = K<{class}>;\n"
        );
        let (d, errors) =
            parse_with(&src, true, |ast, sm, file| ast.written_refs.dump(ast, sm, Some(file)));
        let want = format!(" unaccounted={misses} unsatisfied cert=0");
        let keys: Vec<_> = d
            .lines()
            .filter(|l| l.starts_with("keys  key=sat:K@") && l.contains(" cert="))
            .collect();
        if keys.len() != 1 || !keys[0].ends_with(&want) || !errors.is_empty() {
            writeln!(wrong, "{class}, {operand}: {keys:?} {errors:?}").unwrap();
        }
    }
    assert_eq!(wrong, "");
}

/// The entry of a failed attempt names nothing and says what lookup found
/// (§18.14.12); that of an unsatisfied requirement names nothing at all.
#[test]
fn a_failed_operand_names_nothing() {
    let pre = "struct Bz { static int w; }; struct Zu : Bz { using Bz::w; };\n";
    for (rest, want) in [
        (
            "template<class T> concept W = requires { ^^T::w; };\nconstexpr bool b = W<Zu>;\n",
            "expr 'w' -> (unresolved) key=sat:W@2:27<Zu> unsatisfied",
        ),
        (
            "template<class T, class = void> struct s { }; \
             template<class T> struct s<T, decltype(void(^^T::w))> { };\ns<Zu> r;\n",
            "expr 'w' -> (unresolved) found=Zu::w@1:",
        ),
    ] {
        let (d, errors) = parse_with(&format!("{pre}{rest}"), true, |ast, sm, file| {
            ast.written_refs.dump(ast, sm, Some(file))
        });
        assert_eq!(errors, Vec::<String>::new());
        let rows: Vec<_> = rows(&d, 2).into_iter().filter(|r| r.starts_with("expr 'w'")).collect();
        assert!(rows.iter().any(|r| r.starts_with(want)), "{want}: {rows:#?}");
        assert!(rows.iter().all(|r| !r.contains("-> Bz::w")), "{rows:#?}");
    }
}

/// The row of a function template-id that names no specialization has the
/// routes of its name's lookup, as the row of a failed call has them: in a
/// failed attempt, an unsatisfied requirement and an ill-formed
/// instantiation.
#[test]
fn a_failed_function_template_id_has_its_routes() {
    let pre = "template<class T> concept Big = sizeof(T) > 99; template<Big T> int bf();\n";
    for (rest, errors) in [
        (
            "template<class T, class = void> struct s { }; \
             template<class T> struct s<T, decltype(void(E))> { };\ns<int> r;\n",
            0,
        ),
        ("template<class T> concept W = requires { E; };\nconstexpr bool b = W<int>;\n", 0),
        ("template<class T> void g() { (void)(E); }\ntemplate void g<int>();\n", 1),
    ] {
        for operand in ["^^bf<T>", "bf<T>()"] {
            let src = format!("{pre}{rest}").replace('E', operand);
            let (d, got) =
                parse_with(&src, true, |ast, sm, file| ast.written_refs.dump(ast, sm, Some(file)));
            assert_eq!(got.len(), errors, "{src}: {got:?}");
            let rows = rows(&d, 2);
            let failed: Vec<_> =
                rows.iter().filter(|r| r.starts_with("expr 'bf' -> (unresolved)")).collect();
            assert!(!failed.is_empty(), "{src}: {rows:#?}");
            assert!(failed.iter().all(|r| r.contains(" routes=ord(::->bf@1:")), "{src}: {rows:#?}");
        }
    }
}

/// `^^u::S` of a class and `^^u::C` of a class template through a
/// using-declaration keep it as `found=`, although the operand is
/// ill-formed ([expr.reflect]/5).
#[test]
fn a_type_and_a_class_template_are_found_through_a_using_declaration() {
    let pre = "namespace q { struct S { }; template<class T> struct C { }; } \
        namespace u { using q::S; using q::C; } using u::S; using u::C;";
    for (operand, want) in [
        ("^^u::S", "found=u::S@"),
        ("^^S", "found=S@"),
        ("^^u::C", "found=u::C@"),
        ("^^C", "found=C@"),
    ] {
        let (d, errors) = dump(&format!("{pre}\nconstexpr auto r = {operand};\n"));
        let rows = rows(&d, 2);
        assert_eq!(errors.len(), 1, "{operand}: {errors:?}");
        assert!(rows.iter().any(|r| r.contains(want)), "{operand}: {rows:#?}");
    }
}

/// The kinds whose control is written in another construct, beside other
/// names.
#[test]
fn an_operand_names_templates_namespaces_and_concepts() {
    const TTP: &str = "template<template<class> class> struct X;";
    check(
        &format!("{PRE} {TTP}"),
        &[
            case!("namespace", "constexpr auto r = ^^q;", "using c = decltype(q::f);", in "nns 'q' -> q@"),
            case!("namespace-qualified", "constexpr auto r = ^^q::n;", "using c = decltype(q::n::x);", in "nns 'n' -> q::n@"),
            case!("namespace-global", "constexpr auto r = ^^::q;", "using c = decltype(::q::f);", in "nns 'q' -> q@"),
            case!("namespace-alias", "constexpr auto r = ^^qa;", "using c = decltype(qa::f);", in "nns 'qa' -> qa@"),
            case!("namespace-alias-qualified", "constexpr auto r = ^^q::na;", "using c = decltype(q::na::x);", in "nns 'na' -> q::na@"),
            case!("class-template", "constexpr auto r = ^^CT;", "using c = X<CT>;", in "template 'CT' -> CT@"),
            case!("class-template-qualified", "constexpr auto r = ^^q::CT;", "using c = X<q::CT>;", in "template 'CT' -> q::CT@"),
            case!("alias-template", "constexpr auto r = ^^AT;", "using c = X<AT>;", in "template 'AT' -> AT@"),
            case!("member-template", "constexpr auto r = ^^S::MC;", "using c = X<S::MC>;", in "template 'MC' -> S::MC@"),
            case!("member-template-keyword", "constexpr auto r = ^^S::template MC;", "using c = X<S::template MC>;", in "template 'MC' -> S::MC@"),
            case!("concept", "constexpr auto r = ^^C;", "constexpr auto c = C<int>;", in "concept 'C' -> C@"),
            case!("concept-qualified", "constexpr auto r = ^^q::C;", "constexpr auto c = q::C<int>;", in "concept 'C' -> q::C@"),
        ],
    );
}

/// Operands that make the program ill-formed: the entity when lookup
/// found one, else an unresolved entry; never no entry.
#[test]
fn an_ill_formed_operand_has_an_entry() {
    let mut wrong = String::new();
    for (operand, want) in [
        // What lookup finds alone is recorded.
        ("class P { int a; public: void g(); }; constexpr auto r = ^^P::a;", "expr 'a' -> P::a@"),
        ("template<int N> constexpr auto r = ^^N;", "expr 'N' -> N@"),
        ("template<class T> concept K = requires(T t) { ^^t; };", "expr 't' -> t@"),
        (
            "using q::f; namespace u { using q::n::x; constexpr auto r = ^^x; }",
            "expr 'x' -> q::n::x@",
        ),
        ("namespace u { using q::CT; constexpr auto r = ^^CT<int>; }", "template 'CT' -> q::CT@"),
        ("constexpr auto r = ^^C<S>;", "concept 'C' -> C@"),
        ("constexpr auto r = ^^S::template a;", "expr 'a' -> S::a@"),
        // Several, or none: unresolved.
        ("int ov(int); int ov(long); constexpr auto r = ^^ov;", "expr 'ov' -> (unresolved)"),
        ("constexpr auto r = ^^nope;", "expr 'nope' -> (unresolved)"),
        ("constexpr auto r = ^^q::nope;", "expr 'nope' -> (unresolved) routes=none"),
        ("constexpr auto r = ^^S::nope;", "expr 'nope' -> (unresolved)"),
        ("constexpr auto r = ^^S::S;", "expr 'S' -> (unresolved)"),
        (
            "template<class T> int two(); template<int> int two(); constexpr auto r = ^^two;",
            "expr 'two' -> (unresolved)",
        ),
        (
            "template<class T> int two(T); template<class T> int two(T *); constexpr auto r = ^^two<int>;",
            "expr 'two' -> (unresolved)",
        ),
        (
            "struct Y : CT<int> { }; template<class T> struct Z : CT<T> { static constexpr auto r = ^^Z::a; };",
            "expr 'a' -> (unresolved)",
        ),
    ] {
        let (d, errors) = dump(&format!("{PRE}\n{operand}\n"));
        let got = rows(&d, 2);
        let alone = want.starts_with("template");
        let one = got.iter().filter(|r| r.starts_with(want)).count() == 1;
        if errors.is_empty() != alone || !one || marks(&d, 2) != 1 {
            writeln!(wrong, "{operand}\n  {errors:?}\n  {got:#?}").unwrap();
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A rename of the function `q::old` to `new` that edits its declaration and
/// the entries that name it, and nothing else, in a program of the pair.
fn rename_by_rows(program: &str, old: &str, new: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reflect_operand_refs");
    let src = std::fs::read_to_string(dir.join(program)).expect("a program");
    let (mut sites, errors) = parse(&src, |ast, sm, _| {
        let offset = |lo| sm.offset_of(lo).expect("a file location").1 as usize;
        let named = |d| ast.symbols().as_str(ast.decls.get(d).name().as_ident().unwrap()) == old;
        let q = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function
                    && ast.decls.get(d).ctx() != Some(ast.tu)
                    && named(d)
            })
            .expect("q's function");
        let refs = ast.written_refs.iter().filter(|(_, r)| r.entity == Some(q));
        let mut sites: Vec<usize> = refs.map(|(_, r)| offset(r.range.lo)).collect();
        sites.push(offset(ast.decls.get(q).loc()));
        sites
    });
    assert!(errors.is_empty(), "{program}: {errors:?}");
    sites.sort_unstable();
    assert_eq!(sites.len(), 3, "{program}: the declaration, `^^{old}` and the call");
    let mut out = src;
    for at in sites.into_iter().rev() {
        assert_eq!(&out[at..at + old.len()], old);
        out.replace_range(at..at + old.len(), new);
    }
    out
}

/// The two rename pairs: a rename edited at the entries alone compiles and
/// keeps the reflected function. Without an entry for `^^old` the first
/// left an undeclared name behind and the second reflected `::f`.
#[test]
fn a_rename_at_the_entries_keeps_the_reflection() {
    for (program, old, new) in
        [("rename-before.cpp", "old", "f"), ("rename-before-hidden.cpp", "f", "fresh")]
    {
        let edited = rename_by_rows(program, old, new);
        // The programs assert that `q::r` is not `^^::f`.
        assert!(edited.contains("static_assert(q::r != ^^::f);"), "{edited}");
        let same = format!("{edited}\nstatic_assert(q::r == ^^q::{new});\n");
        let (_, errors) = dump(&same);
        assert!(errors.is_empty(), "{program}: {errors:?}\n{same}");
    }
}

/// Whole programs (`reflect_operand_refs/*.cpp`), each an operand beside
/// its control: every entry is in `rows.txt` (`KILN_BLESS=1` writes it),
/// and the last names of the two have one entity and equal routes.
#[test]
fn an_operand_and_its_control_in_whole_programs() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reflect_operand_refs");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("the programs")
        .map(|e| e.expect("a directory entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "cpp"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 32);
    let (mut all, mut compared) = (String::new(), 0);
    for f in &files {
        let name = f.file_stem().expect("a file name").to_string_lossy();
        let src = std::fs::read_to_string(f).expect("a program");
        let (d, errors) = dump(&src);
        writeln!(all, "== {name}").unwrap();
        for e in &errors {
            writeln!(all, "error: {e}").unwrap();
        }
        for l in d.lines().filter(|l| !l.contains("'info' ->")) {
            writeln!(all, "{l}").unwrap();
        }
        assert_eq!(errors.is_empty(), name != "rename-after-by-rows", "{name}: {errors:?}");
        // The entity of the last written name of a line and its routes.
        let last = |line: usize| {
            let at = format!("{line}:");
            let row = d.lines().filter(|l| l.starts_with(&at)).max_by_key(|l| {
                let hi =
                    l.split_whitespace().next().and_then(|w| w.split_once('-')).expect("a range").1;
                hi.split_once(':').expect("a column").1.parse::<u32>().expect("a number")
            });
            let row = row.expect("an entry");
            let word = |p: &str| row.split_whitespace().find_map(|w| w.strip_prefix(p));
            let entity = row.split_once("-> ").expect("an entity").1.split(' ').next();
            (entity.map(str::to_owned), word("routes=").map(str::to_owned))
        };
        let tag = |t: &str| {
            src.lines()
                .position(|l| l.rsplit_once("// ").is_some_and(|(_, c)| c == t))
                .map(|i| i + 1)
        };
        for (operand, control) in
            [("operand", "control"), ("operand-qualified", "control-qualified")]
        {
            let (Some(o), Some(c)) = (tag(operand), tag(control)) else { continue };
            // A specialization's control, a member's own name in a splice
            // and a qualifier are not the last name of their line.
            if name.ends_with("-template")
                || name.ends_with("-specialisation")
                || name.contains("namespace")
            {
                continue;
            }
            assert_eq!(last(o), last(c), "{name}: {operand}");
            compared += 1;
        }
    }
    let golden = dir.join("rows.txt");
    if std::env::var_os("KILN_BLESS").is_some() {
        std::fs::write(&golden, &all).expect("rows.txt");
    }
    let want = std::fs::read_to_string(&golden).expect("rows.txt");
    assert!(want == all, "rows.txt is stale (KILN_BLESS=1 writes it):\n{all}");
    assert_eq!(compared, 27);
}
