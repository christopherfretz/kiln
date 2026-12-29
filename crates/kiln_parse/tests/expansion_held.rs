//! What an expansion statement leaves in the arena (WP-5619; spec/sema.md
//! §7.6a, spec/ast.md §5.1): every variable sema made for it either is
//! declared by the statement's code or has no initializer, through every
//! accessor.

use std::collections::BTreeMap;
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::builder::AstBuilder;
use kiln_ast::consts::{PtrBase, Scalar, UnionPath};
use kiln_ast::decl::{DeclFlags, DeclKind, VarEvalState};
use kiln_ast::expr::{ExprFlags, ExprKind, NonOdrUse};
use kiln_ast::expr_extent::WrittenExtents;
use kiln_ast::held::HeldVarFault;
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::odr_uses::{OdrUseKind, OdrUseKinds, OdrUseState, OdrUses};
use kiln_ast::static_init::{StaticDestruction, StaticInit, StaticInitFact, StaticInitRecord};
use kiln_ast::stmt::{ExpansionCount, StmtKind};
use kiln_ast::written_refs::WrittenRef;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{Loc, SourceManager};

struct Shape {
    name: &'static str,
    src: &'static str,
    vars: &'static str,
}

const SHAPES: &[Shape] = include!("expansion_held/shapes.rs");

/// The AST of `src` in C++26 at `-fclang-compat=level`, and its errors.
fn parse(src: &str, level: u32) -> (Ast, Vec<String>) {
    parse_with(src, ParseOptions { clang_compat: level, ..ParseOptions::default() })
}

/// [`parse`] with `opts`, in C++26.
fn parse_with(src: &str, opts: ParseOptions) -> (Ast, Vec<String>) {
    let (ast, diags) = parse_all(src, opts);
    let error = |&(l, _): &(Level, String)| matches!(l, Level::Error | Level::Fatal);
    (ast, diags.into_iter().filter(error).map(|(_, m)| m).collect())
}

/// [`parse_with`], and every diagnostic.
fn parse_all(src: &str, opts: ParseOptions) -> (Ast, Vec<(Level, String)>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions { clang_compat: opts.clang_compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let opts = ParseOptions { std: Std::Cxx26, ..opts };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    drop(engine);
    let diags = sink.take().into_iter().map(|d| (d.level, d.message)).collect();
    (tu.ast, diags)
}

/// `NAME I+N` for every variable sema made in a function, and a check that
/// one without an initializer is retired and has none through any accessor.
fn made(ast: &Ast) -> String {
    let mut n: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        if node.kind() != DeclKind::Var
            || !ast.decls.var_is_synthesized(d)
            || node.ctx().is_none_or(|c| ast.decls.function(c).is_none())
        {
            continue;
        }
        let name = node.name().as_ident().map_or("[]", |s| ast.symbols().as_str(s)).to_owned();
        let v = ast.decls.var(d).expect("a variable");
        let c = n.entry(name.clone()).or_default();
        if v.init.is_some() {
            c.0 += 1;
            continue;
        }
        c.1 += 1;
        assert!(ast.decls.var_is_retired(d), "{name}");
        assert_eq!(v.eval.state(), VarEvalState::NotEvaluated, "{name}");
        assert!(!v.spec.is_constexpr(), "{name}");
        assert_eq!(ast.static_init_fact(d), None, "{name}");
    }
    n.iter().map(|(k, (i, u))| format!("{k} {i}+{u}")).collect::<Vec<_>>().join(", ")
}

#[test]
fn every_shape_retires_what_no_statement_declares() {
    let mut wrong = Vec::new();
    for level in [22, 19] {
        for s in SHAPES {
            let (ast, errors) = parse(s.src, level);
            assert!(errors.is_empty(), "{} at {level}: {errors:?}", s.name);
            let got = made(&ast);
            if got != s.vars {
                wrong.push(format!("{} at {level}: {got:?}, expected {:?}", s.name, s.vars));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn an_erroneous_statement_retires_everything_it_built() {
    // A count that fails; a range whose `end` is not constant; structured
    // bindings that are not constant or cannot be formed.
    let mut wrong = Vec::new();
    for (src, vars) in [
        (
            "struct It { const int *p; constexpr int operator*() const { return *p; }
               constexpr It &operator++() { ++p; return *this; }
               constexpr It operator+(long n) const { return n > 1 ? throw 1 : It{p + n}; }
               constexpr long operator-(It o) const { return p - o.p; }
               constexpr bool operator!=(It o) const { return p != o.p; } };
             struct R { int d[3]; constexpr It begin() const { return {d}; }
               constexpr It end() const { return {d + 3}; } }; constexpr R gr{{3, 4, 5}};
             void f() { template for (constexpr int v : gr) {} }",
            "__b 0+1, __begin 0+1, __end 0+1, __idx 0+1, __iter 0+3, __range 0+1",
        ),
        (
            "struct R { int d[2]; constexpr const int *begin() const { return d; }
               const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
             void f() { template for (constexpr int v : gr) {} }",
            "__begin 0+1, __end 0+1, __range 0+1",
        ),
        // The statement stands (its elements are erroneous) and declares the
        // second attempt.
        ("struct P { int a, b; }; void f(P p) { template for (constexpr int v : p) {} }", "[] 1+1"),
        (
            "struct P { int a, b; };
             void f() { static P *q; template for (constexpr int v : *q) {} }",
            "[] 0+2",
        ),
        (
            "class E { int a, b; }; extern E e;
             void f() { template for (constexpr int v : e) {} }",
            "[] 0+2",
        ),
        // Not `constexpr`: the second binding has no `get`.
        (
            "namespace std { template <class T> struct tuple_size;
               template <decltype(sizeof 0) I, class T> struct tuple_element; }
             struct P { int x; template <decltype(sizeof 0) I> const int &get() const
               { static_assert(I == 0); return x; } };
             template <> struct std::tuple_size<P> { static constexpr decltype(sizeof 0) value = 2; };
             template <decltype(sizeof 0) I> struct std::tuple_element<I, P> { using type = const int; };
             template <> struct std::tuple_element<1, P> {};
             void f(P p) { template for (auto v : p) {} }",
            "[] 0+1, __u 0+1",
        ),
    ] {
        let (ast, errors) = parse(src, 22);
        assert!(!errors.is_empty(), "{src}");
        let got = made(&ast);
        if got != vars {
            wrong.push(format!("{got:?}, expected {vars:?}: {src}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The for-range-declaration of a statement that failed, which the source
/// wrote, keeps its initializer, and no statement declares it.
#[test]
fn the_declaration_of_a_failed_statement_keeps_its_initializer() {
    let (ast, errors) = parse(
        "struct R { int d[2]; constexpr const int *begin() const { return d; }
           const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
         void f() { template for (constexpr int v : gr) {} }",
        22,
    );
    assert!(!errors.is_empty());
    let v = named(&ast, "v");
    assert!(!ast.decls.var_is_synthesized(v));
    assert_eq!(ast.held_var_faults(), [HeldVarFault::Unheld(v)]);
}

/// The variable named `name` declared first.
fn named(ast: &Ast, name: &str) -> DeclId {
    let is = |&d: &DeclId| {
        ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
    };
    ast.decls.ids().find(is).expect(name)
}

/// Retiring a comparison's body that was built for its exception
/// specification leaves the locals of a function instantiated meanwhile.
#[test]
fn a_body_instantiated_while_another_is_built_keeps_its_variables() {
    let (ast, errors) = parse(
        "template <class T> struct M { T v;
           auto operator==(const M &o) const { bool r = v == o.v; int k = 3; return r && k; } };
         struct S { M<int> a; M<long> b; bool operator==(const S &) const = default; };
         static_assert(!noexcept(S{} == S{}));",
        22,
    );
    assert_eq!(errors, [""; 0]);
    let init = |name: &str| {
        let vars = ast.decls.ids().filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::Var
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        });
        vars.map(|d| ast.decls.var(d).is_some_and(|v| v.init.is_some())).collect::<Vec<_>>()
    };
    // The pattern's and one for each of `M<int>` and `M<long>`.
    assert_eq!((init("r"), init("k")), (vec![true; 3], vec![true; 3]));
    assert_eq!(ast.held_var_faults(), []);
}

/// `KILN_VERIFY_HELD_VARS` (spec/ast.md §5.1): no fault in any shape, and
/// one for each way to break the contract.
#[test]
fn the_held_variable_check_reports_both_sides() {
    for s in SHAPES {
        let (ast, _) = parse(s.src, 22);
        assert_eq!(ast.held_var_faults(), [], "{}", s.name);
    }
    let (mut ast, _) = parse(
        "struct R { int d[2]; constexpr const int *begin() const { return d; }
           constexpr const int *end() const { return d + 2; } };
         extern const int *g; constexpr R r{{1, 2}};
         void f() { template for (constexpr int v : r) {} }",
        22,
    );
    assert_eq!(ast.held_var_faults(), []);
    let (g, end) = (named(&ast, "g"), named(&ast, "__end"));
    let ty = ast.decls.get(end).ty().expect("a type");
    let mut b = AstBuilder::new(&mut ast);
    let r = b.decl_ref(end, ty, Loc::INVALID, None, NonOdrUse::None, ExprFlags::NONE);
    ast.decls.set_init(g, r).expect("no initializer yet");
    assert_eq!(ast.held_var_faults(), [HeldVarFault::NamedBy(end, r)]);
    let begin = ast.decls.var(named(&ast, "__begin")).and_then(|v| v.init).expect("declared");
    ast.decls.set_init(end, begin).expect("retired");
    assert_eq!(ast.held_var_faults(), [HeldVarFault::Unheld(end)]);
}

/// A binding of a retired structured binding declaration is as loose as
/// the declaration.
#[test]
fn the_check_reports_a_binding_of_a_retired_declaration() {
    let shape = SHAPES.iter().find(|s| s.name == "local constexpr tuple").expect("the shape");
    let (mut ast, errors) =
        parse(&format!("{}extern const int an_int;\nextern const int &to_int;", shape.src), 22);
    assert_eq!(errors, [""; 0]);
    let of_retired =
        |&d: &DeclId| ast.decls.binding_decomp(d).is_some_and(|v| ast.decls.var_is_retired(v));
    let binding = ast.decls.ids().find(of_retired).expect("an abandoned attempt");
    let g = named(&ast, "to_int");
    let ty = ast.decls.get(named(&ast, "an_int")).ty().expect("a type");
    let mut b = AstBuilder::new(&mut ast);
    let r = b.decl_ref(binding, ty, Loc::INVALID, None, NonOdrUse::None, ExprFlags::NONE);
    ast.decls.set_init(g, r).expect("no initializer yet");
    assert_eq!(ast.held_var_faults(), [HeldVarFault::NamedBy(binding, r)]);
}

/// A unit with two retired variables, `__end` before `__iter`, a lambda
/// that captures, and every record that can name a variable.
fn unit_with_records() -> (Ast, DeclId, DeclId) {
    let (ast, errors) = parse_with(
        "struct It { const int *p; constexpr int operator*() const { return *p; }
           constexpr It &operator++() { ++p; return *this; }
           constexpr It operator+(long n) const { return {p + n}; }
           constexpr long operator-(It o) const { return p - o.p; }
           constexpr bool operator!=(It o) const { return p != o.p; } };
         struct R { int d[1]; constexpr It begin() const { return {d}; }
           constexpr It end() const { return {d + 1}; } }; constexpr R gr{{3}};
         extern const int *g;
         int f(int a) { template for (constexpr int v : gr) { a += v; }
           return [a] { return a; }(); }",
        ParseOptions { written_refs: true, odr_uses: true, ..ParseOptions::default() },
    );
    assert_eq!(errors, [""; 0]);
    assert_eq!(ast.held_var_faults(), []);
    let loose = |name: &str| {
        let is = |&d: &DeclId| ast.decls.var(d).is_some_and(|v| v.init.is_none());
        let mut all = ast.decls.ids().filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::Var
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        });
        all.find(is).expect(name)
    };
    let (end, iter) = (loose("__end"), loose("__iter"));
    assert!(end < iter);
    (ast, end, iter)
}

#[test]
fn the_check_reports_a_capture_of_a_retired_variable() {
    let (mut ast, end, _) = unit_with_records();
    let lambda = (1..=ast.exprs.len())
        .map(|i| ExprId::new(u32::try_from(i).expect("few expressions")))
        .find(|&e| ast.exprs.get(e).kind() == ExprKind::LambdaExpr)
        .expect("a lambda");
    let id = ast.exprs.lambda_id(lambda);
    ast.exprs.lambdas.get_mut(id).captures[0].var = Some(end);
    assert_eq!(ast.held_var_faults(), [HeldVarFault::NamedBy(end, lambda)]);
}

#[test]
fn the_check_reports_a_constant_that_points_at_a_retired_variable() {
    let (mut ast, end, _) = unit_with_records();
    let g = named(&ast, "g");
    let c = ast
        .consts
        .push_scalar(Scalar::Pointer {
            ty: ast.decls.get(g).ty().expect("a type"),
            base: PtrBase::Decl(end),
            offset: 0,
            designated: None,
            past: false,
            unions: UnionPath::NONE,
        })
        .expect("a pointer constant");
    ast.decls.begin_eval(g).expect("not evaluated yet");
    ast.decls.finish_eval(g, Some(c));
    assert_eq!(ast.held_var_faults(), [HeldVarFault::Recorded(end)]);
}

#[test]
fn the_check_reports_a_written_reference_to_a_retired_variable() {
    let (mut ast, end, _) = unit_with_records();
    let (_, row) = ast.written_refs.iter().next().expect("a row");
    let row = WrittenRef { entity: Some(end), ..*row };
    ast.written_refs.push(row).expect("recorded");
    assert_eq!(ast.held_var_faults(), [HeldVarFault::Recorded(end)]);
}

/// The odr-use record names an entity in five places.
#[test]
fn the_check_reports_an_odr_use_of_a_retired_variable() {
    const KIND: OdrUseKind = OdrUseKind::Named;
    const AT: Loc = Loc::INVALID;
    for plant in [
        (|r, d, _| r.note(d, AT, None, None, KIND)) as fn(&mut OdrUses, DeclId, DeclId),
        |r, d, f| r.note(f, AT, Some(d), None, OdrUseKind::Pattern),
        |r, d, f| r.note_dmi(f, d, AT, KIND),
        |r, d, f| r.note_decl_edge(d, f, false),
        |r, d, f| r.note_decl_edge(f, d, false),
    ] {
        let (mut ast, _, iter) = unit_with_records();
        let g = named(&ast, "g");
        plant(&mut ast.odr_uses, iter, g);
        assert_eq!(ast.held_var_faults(), [HeldVarFault::Recorded(iter)]);
    }
}

/// A variable retired while its statement still declares it is a fault.
#[test]
fn a_declared_variable_that_is_retired_is_reported() {
    for name in ["__range", "__begin"] {
        let (mut ast, _, _) = unit_with_records();
        let d = named(&ast, name);
        ast.decls.retire_init(d);
        assert!(!ast.held_var_faults().is_empty(), "{name}");
    }
}

/// Retiring clears everything the variable holds from its initializer.
#[test]
fn a_retired_variable_keeps_nothing_of_its_initializer() {
    let (mut ast, _, _) = unit_with_records();
    let begin = named(&ast, "__begin");
    let state = |ast: &Ast| {
        let v = ast.decls.var(begin).expect("a variable");
        let evaluated = v.eval.state() != VarEvalState::NotEvaluated;
        (v.init.is_some(), v.spec.is_constexpr(), evaluated)
    };
    assert_eq!(state(&ast), (true, true, true));
    ast.decls.retire_init(begin);
    assert_eq!(state(&ast), (false, false, false));
}

/// A static-initialization fact is recorded at the end of the unit, after
/// bodies retired their variables, and never for a retired one.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "is retired")]
fn a_retired_variable_gets_no_static_initialization_fact() {
    let (mut ast, _, _) = unit_with_records();
    let begin = named(&ast, "__begin");
    ast.decls.retire_init(begin);
    let fact = StaticInitFact {
        init: StaticInit::Constant,
        late: false,
        plain: kiln_ast::static_init::StaticPlain::No(kiln_ast::static_init::NotPlain::Other),
        destruction: Some(StaticDestruction::Trivial),
    };
    ast.set_static_init_record(begin, StaticInitRecord { fact, value: None, rejected: 0 });
}

/// The faults are in declaration order, whichever source found them.
#[test]
fn the_check_reports_in_declaration_order() {
    let (mut ast, end, iter) = unit_with_records();
    let begin = ast.decls.var(named(&ast, "__begin")).and_then(|v| v.init).expect("declared");
    ast.decls.set_init(iter, begin).expect("retired");
    ast.odr_uses.note(end, Loc::INVALID, None, None, OdrUseKind::Named);
    let want = [HeldVarFault::Recorded(end), HeldVarFault::Unheld(iter)];
    assert_eq!(ast.held_var_faults(), want);
}

/// The function `e` calls as `SCOPE::NAME`, or the kind of a built-in
/// operator.
fn selected(ast: &Ast, mut e: ExprId) -> String {
    use kiln_ast::expr::ExprKind as K;
    loop {
        let ex = &ast.exprs;
        e = match ex.get(e).kind() {
            K::CallExpr | K::CXXMemberCallExpr | K::CXXOperatorCallExpr => ex.callee(e),
            K::DeclRefExpr | K::MemberExpr => {
                let d = ast.decls.get(ex.decl(e));
                let of = |d: &kiln_ast::decl::DeclNode| match d.name().as_operator() {
                    Some(o) => format!("{o:?}"),
                    None => d
                        .name()
                        .as_ident()
                        .map_or(String::new(), |s| ast.symbols().as_str(s).to_owned()),
                };
                return format!("{}::{}", of(ast.decls.get(d.ctx().expect("a scope"))), of(d));
            }
            k @ (K::BinaryOperator | K::UnaryOperator) => return format!("{k:?}"),
            _ => {
                let mut kids = Vec::new();
                ex.children_into(e, &ast.lists, &mut kids);
                let k = ex.get(e).kind();
                *kids.first().unwrap_or_else(|| panic!("an operand of {k:?}"))
            }
        };
    }
}

/// `FORM[entry, ...]` for each expanded expansion statement, and a check
/// that the entries are reachable and that a pattern has none.
fn counts(ast: &Ast) -> Vec<String> {
    let mut out = Vec::new();
    let dead = ast.unreachable_exprs();
    for i in 1..=ast.stmts.len() {
        let s = StmtId::new(u32::try_from(i).expect("few statements"));
        if ast.stmts.get(s).kind() != StmtKind::CXXExpansionStmt {
            continue;
        }
        let x = ast.stmts.expansion_data(s);
        let es: Vec<ExprId> = ast.lists.iter(x.count).collect();
        assert!(es.iter().all(|e| !dead.contains(e)));
        assert_eq!(x.count_form == ExpansionCount::None, es.is_empty());
        if ast.stmts.expansion_expanded(s) {
            let es: Vec<String> = es.iter().map(|&e| selected(ast, e)).collect();
            out.push(format!("{:?}[{}]", x.count_form, es.join(", ")));
        } else {
            assert_eq!(es, []);
        }
    }
    out
}

/// Two user ranges, each with functions of its own; the iterator of
/// `NS::R` is a class, so `end - begin` does not count it.
fn user_ranges() -> String {
    ["a", "b"]
        .map(|ns| {
            "namespace NS {
               struct It { const int *p; };
               template <int N> struct R { int d[2] = {3, 4}; };
               template <int N> constexpr It begin(const R<N> &r) { return {r.d}; }
               template <int N> constexpr It end(const R<N> &r) { return {r.d + N}; }
               constexpr int operator*(It i) { return *i.p; }
               constexpr It &operator++(It &i) { ++i.p; return i; }
               constexpr It operator+(It i, long n) { return {i.p + n}; }
               constexpr long operator-(It i, It j) { return i.p - j.p; }
               constexpr bool operator!=(It i, It j) { return i.p != j.p; }
             }\n"
            .replace("NS", ns)
        })
        .concat()
}

/// The order of the `count` list in each form (spec/ast.md §5.1 "Counting
/// probes"), and that each instantiation has its own functions.
#[test]
fn the_count_list_names_what_the_count_selected() {
    let f = |decl: &str, args: &str| {
        let src = format!(
            "{}template <class T> int f() {{ static constexpr T t{{}}; int r = 0;
               template for ({decl} v : t) {{ r += v; }} return r; }}
             int u = {args};",
            user_ranges()
        );
        [22, 19].map(|level| {
            let (ast, errors) = parse(&src, level);
            assert!(errors.is_empty(), "{errors:?}");
            assert_eq!(ast.held_var_faults(), []);
            counts(&ast)
        })
    };
    let row = |form: &str, ns: &str, last: &[&str]| {
        let names = ["end", "Minus", "PlusPlus", "ExclaimEqual"];
        let es: Vec<String> = names.iter().chain(last).map(|n| format!("{ns}::{n}")).collect();
        format!("{form}[{}]", es.join(", "))
    };
    // `i == 1`, then `begin + N`.
    let last = ["ExclaimEqual", "Plus"];
    let two = [row("ComparedIter", "a", &last), row("ComparedIter", "b", &last)];
    assert_eq!(f("constexpr int", "f<a::R<2>>() + f<b::R<2>>()"), [two.clone(), two]);
    let none = [row("Compared", "a", &[]), row("Compared", "b", &[])];
    assert_eq!(f("constexpr int", "f<a::R<0>>() + f<b::R<0>>()"), [none.clone(), none.clone()]);
    assert_eq!(f("auto", "f<a::R<0>>() + f<b::R<0>>()"), [none.clone(), none]);
    let two = [row("Compared", "a", &last[..1]), row("Compared", "b", &last[..1])];
    assert_eq!(f("auto", "f<a::R<2>>() + f<b::R<2>>()"), [two.clone(), two]);
}

/// Where a statement expression `X` of a function can stand outside its
/// body: the context of its variables is then the local class or
/// enumeration (spec/ast.md §5.1).
const POSITIONS: &[(&str, &str)] = &[
    ("default member initializer", "struct S { int x = X; }; S s; return s.x;"),
    ("unused default member initializer", "struct S { int x = X; }; return sizeof(S);"),
    ("of a union", "union U { int a = X; char c; }; U u; return u.a;"),
    ("of a nested class", "struct S { struct N { int x = X; } n; }; S s; return s.n.x;"),
    (
        "member default argument",
        "struct S { int h(int k = X) { return k; } }; S s; return s.h() + s.h();",
    ),
    ("unused member default argument", "struct S { int h(int k = X); }; return sizeof(S);"),
    ("array bound", "struct S { int a[X]; }; return sizeof(S);"),
    ("bit-field width", "struct S { int b : X; }; S s{1}; return s.b;"),
    ("alignas", "struct S { alignas(X) int a; }; return alignof(S);"),
    ("aligned attribute", "struct S { int a __attribute__((aligned(X))); }; return alignof(S);"),
    ("noexcept", "struct S { int h() noexcept(X == 4) { return 1; } }; S s; return s.h();"),
    ("explicit", "struct S { int a; explicit(X == 4) S(int k) : a(k) {} }; S s(1); return s.a;"),
    ("static_assert", "struct S { static_assert(X == 4); int a = 1; }; S s; return s.a;"),
    ("template argument", "struct S { B<X> b; }; return sizeof(S);"),
    ("base clause", "struct S : B<X> {}; return sizeof(S);"),
    ("member alias", "struct S { using A = int[X]; }; return sizeof(S);"),
    ("member enumerator", "struct S { enum { e = X }; }; return S::e;"),
    ("enumerator", "enum { e = X }; return e;"),
    ("scoped enumerator", "enum class E { a, e = X }; return int(E::e);"),
    ("class in a lambda", "return [] { struct S { int x = X; }; S s; return s.x; }();"),
];

/// Wherever the statement expression stands, a variable that is retired in
/// it is one: it has no initializer, fact, use or record, nothing warns
/// about it, and the check reports it if it is given one of them
/// (WP-5619).
#[test]
fn a_retired_variable_is_one_in_every_context() {
    const HEAD: &str = "template <int N> struct B {};
        struct It { const int *p; constexpr int operator*() const { return *p; }
          constexpr It &operator++() { ++p; return *this; }
          constexpr It operator+(long n) const { return {p + n}; }
          constexpr long operator-(It o) const { return p - o.p; }
          constexpr bool operator!=(It o) const { return p != o.p; } };
        struct R { int d[2]; constexpr It begin() const { return {d}; }
          constexpr It end() const { return {d + 2}; } };
        constexpr R r{{3, 4}}; template <class T> constexpr T tv{{3, 4}};\n";
    let expr =
        |range: &str| format!("({{ template for (constexpr int v : {range}) (void)v; 4; }})");
    let mut wrong = Vec::new();
    for &(name, body) in POSITIONS {
        for (kind, head, range, tail) in [
            ("plain", "", "r", ""),
            ("in a template", "template <class T> ", "r", "template int f<int>();"),
            ("dependent", "template <class T> ", "tv<T>", "template int f<R>();"),
        ] {
            let src =
                format!("{HEAD}{head}int f() {{ {} }} {tail}", body.replace('X', &expr(range)));
            for level in [22, 19] {
                let at = format!("{name}, {kind}, {level}");
                let (mut ast, diags) = parse_all(
                    &src,
                    ParseOptions {
                        clang_compat: level,
                        gnu: true,
                        odr_uses: true,
                        static_init_facts: true,
                        ..ParseOptions::default()
                    },
                );
                if !diags.is_empty() {
                    wrong.push(format!("{at}: {diags:?}"));
                }
                let faults = ast.held_var_faults();
                if !faults.is_empty() {
                    wrong.push(format!("{at}: {faults:?}"));
                }
                let gone: Vec<DeclId> =
                    ast.decls.ids().filter(|&d| ast.decls.var_is_retired(d)).collect();
                let names: Vec<&str> = gone
                    .iter()
                    .filter_map(|&d| ast.decls.get(d).name().as_ident())
                    .map(|s| ast.symbols().as_str(s))
                    .collect();
                if !names.contains(&"__end") {
                    wrong.push(format!("{at}: retired {names:?}"));
                }
                for &d in &gone {
                    let n = ast.decls.get(d);
                    let u = ast.odr_use(d).expect("a variable");
                    let got = (
                        n.has(DeclFlags::USED) || n.has(DeclFlags::REFERENCED),
                        ast.static_init_fact(d),
                        u.state == OdrUseState::Used,
                        u.kinds,
                    );
                    if got != (false, None, false, OdrUseKinds::EMPTY) {
                        wrong.push(format!("{at}: {got:?}"));
                    }
                }
                let Some(&end) = gone.first() else { continue };
                let begin = ast.decls.var(named(&ast, "__begin")).and_then(|v| v.init);
                ast.odr_uses.note(end, Loc::INVALID, None, None, OdrUseKind::Named);
                if ast.held_var_faults() != [HeldVarFault::Recorded(end)] {
                    wrong.push(format!("{at}: a planted record is not reported"));
                }
                ast.decls.set_init(end, begin.expect("declared")).expect("retired");
                if ast.held_var_faults() != [HeldVarFault::Unheld(end)] {
                    wrong.push(format!("{at}: a planted initializer is not reported"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Where sema substitutes into an expression with a statement expression
/// `X` and keeps nothing of the result, or fails in one after its
/// statements `Y`.
const DROPPED: &[(&str, &str)] = &[
    (
        "member requires-clause",
        "template <class T> int f() { struct S { int h() requires (X == 4) { return 1; } };
           return S().h(); } template int f<int>();",
    ),
    (
        "defaulted member requires-clause",
        "template <class T> int f() { struct S { int a = 1;
           bool operator==(const S &) const requires (X == 4) = default; };
           return S() == S(); } template int f<int>();",
    ),
    (
        "lambda requires-clause",
        "int f() { return []<class T>(T x) requires (X == 4) { return x; }(1); }",
    ),
    ("lambda head", "int f() { return []<class T> requires (X == 4) (T x) { return x; }(1); }"),
    (
        "requires-expression",
        "template <class T> int f() { return requires (T t) { t; requires X == 4; }; }
         template int f<int>();",
    ),
    (
        "failed requires-expression",
        "template <class T> int f() { return requires { ({ Y T::none; 4; }); }; }
         template int f<int>();",
    ),
    (
        "failed declaration in a requires-expression",
        "template <class T> int f() { return requires { ({ Y { Y typename T::none z; { Y } } 4; }); }; }
         template int f<int>();",
    ),
    (
        "failed member requires-clause",
        "template <class T> int f() { struct S {
             int h() requires (({ Y T::none; 4; }) == 4) { return 1; } int h() { return 2; } };
           return S().h(); } template int f<int>();",
    ),
    (
        "failed defaulted member requires-clause",
        "template <class T> int f() { struct S { int a = 1;
             bool operator==(const S &) const requires (({ Y T::none; 4; }) == 4) = default;
             bool operator==(const S &o) const { return a == o.a; } };
           return S() == S(); } template int f<int>();",
    ),
    (
        "pack element",
        "template <class... T> int f() { int a[] = {(X + (int)sizeof(T))...}; return a[0]; }
         template int f<int, long>();",
    ),
];

/// A variable of an expression that sema dropped is declared by a
/// statement of it, or is an init-capture of a lambda in it: no fault, for
/// one the source wrote or one of an expansion statement.
#[test]
fn a_variable_of_a_dropped_expression_is_no_fault() {
    let mut wrong = Vec::new();
    for &(name, body) in DROPPED {
        const LAMBDA: &str = "[k = 4] { return k; }()";
        for (x, y) in [
            ("({ Y 4; })", "int y = 4;"),
            ("({ Y 4; })", "template for (constexpr int v : r) (void)v;"),
            (LAMBDA, "int y = [k = 4] { return k; }();"),
        ] {
            let src = format!(
                "struct R {{ int d[2]; constexpr const int *begin() const {{ return d; }}
                   constexpr const int *end() const {{ return d + 2; }} }}; constexpr R r{{{{3, 4}}}};
                 {}",
                body.replace('X', x).replace('Y', y)
            );
            let (ast, errors) =
                parse_with(&src, ParseOptions { gnu: true, ..ParseOptions::default() });
            if !errors.is_empty() || !ast.held_var_faults().is_empty() {
                wrong.push(format!("{name}: {errors:?} {:?}", ast.held_var_faults()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The variables a user writes in a statement expression of a local class
/// are declared by it: no fault.
#[test]
fn a_written_variable_is_held_in_every_context() {
    let mut wrong = Vec::new();
    for &(name, body) in POSITIONS {
        for (head, tail) in [("", ""), ("template <class T> ", "template int f<int>();")] {
            let body = body.replace('X', "({ const int y = 4; int z; y; })");
            let src = format!("template <int N> struct B {{}}; {head}int f() {{ {body} }} {tail}");
            let (ast, errors) =
                parse_with(&src, ParseOptions { gnu: true, ..ParseOptions::default() });
            if !errors.is_empty() || !ast.held_var_faults().is_empty() {
                wrong.push(format!("{name}: {errors:?} {:?}", ast.held_var_faults()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Whether each variable that an entry of a `count` list names has an
/// initializer: `NAME+` or `NAME-`, by entry.
fn count_vars(ast: &Ast) -> Vec<Vec<String>> {
    let s = (1..=ast.stmts.len())
        .map(|i| StmtId::new(u32::try_from(i).expect("few statements")))
        .find(|&s| {
            ast.stmts.get(s).kind() == StmtKind::CXXExpansionStmt && ast.stmts.expansion_expanded(s)
        })
        .expect("an expanded statement");
    let entry = |e: ExprId| {
        let (mut vars, mut stack) = (Vec::new(), vec![e]);
        while let Some(e) = stack.pop() {
            if ast.exprs.get(e).kind() == ExprKind::DeclRefExpr
                && let d = ast.exprs.decl(e)
                && let Some(v) = ast.decls.var(d)
            {
                let sign = if v.init.is_some() { '+' } else { '-' };
                let name = ast.decls.get(d).name().as_ident().expect("a name");
                vars.push(format!("{}{sign}", ast.symbols().as_str(name)));
            }
            ast.exprs.children_into(e, &ast.lists, &mut stack);
        }
        vars.sort();
        vars
    };
    ast.lists.iter(ast.stmts.expansion_data(s).count).map(entry).collect()
}

/// The integer literals in each entry of the `count` list of the first
/// expanded statement.
fn count_literals(ast: &Ast) -> Vec<Vec<u64>> {
    let s = (1..=ast.stmts.len())
        .map(|i| StmtId::new(u32::try_from(i).expect("few statements")))
        .find(|&s| {
            ast.stmts.get(s).kind() == StmtKind::CXXExpansionStmt && ast.stmts.expansion_expanded(s)
        })
        .expect("an expanded statement");
    let entry = |e: ExprId| {
        let (mut ints, mut stack) = (Vec::new(), vec![e]);
        while let Some(e) = stack.pop() {
            if ast.exprs.get(e).kind() == ExprKind::IntegerLiteral {
                ints.extend(ast.exprs.int_value(e));
            }
            ast.exprs.children_into(e, &ast.lists, &mut stack);
        }
        ints
    };
    ast.lists.iter(ast.stmts.expansion_data(s).count).map(entry).collect()
}

/// Entry 4 of `ComparedIter` tests element 1 (spec/ast.md §5.1), whose
/// `__iter` the element declares when there are two; with one element it is
/// the retired one of `begin + N`.
#[test]
fn the_second_test_names_the_iterator_of_element_one() {
    for (n, iter) in [(1, "__iter-"), (2, "__iter+"), (3, "__iter+")] {
        let src = format!(
            "{}constexpr a::R<{n}> r{{{{3, 4}}}}; void f() {{ template for (constexpr int v : r) {{}} }}",
            user_ranges().replace("int d[2] = {3, 4}", "int d[4]")
        );
        let (ast, errors) = parse(&src, 22);
        assert!(errors.is_empty(), "{errors:?}");
        let v = count_vars(&ast);
        assert_eq!(v[3], ["__begin+", "__end-"], "{n}");
        assert_eq!(v[4], ["__end-", iter], "{n}");
        assert_eq!(v[5], ["__begin+"], "{n}");
    }
}

/// `begin + i != end` for `i` = 1 is kept also where each test is built for
/// itself: a difference type that is a class, and one that cannot hold N
/// (whose narrowing is an error).
#[test]
fn the_second_test_is_kept_when_the_index_is_a_literal() {
    let count = |diff: &str, n: u32| {
        parse(
            &format!(
                "struct Diff {{ int n; }};
                 struct It {{ const int *p; constexpr int operator*() const {{ return *p; }}
                   constexpr It &operator++() {{ ++p; return *this; }}
                   constexpr bool operator!=(It o) const {{ return p != o.p; }} }};
                 constexpr int of(Diff d) {{ return d.n; }}
                 constexpr int of(signed char d) {{ return static_cast<unsigned char>(d); }}
                 constexpr It operator+(It i, {diff} d) {{ return {{i.p + of(d)}}; }}
                 constexpr {diff} operator-(It i, It j) {{ return {{static_cast<signed char>(i.p - j.p)}}; }}
                 struct R {{ int d[{n}]; constexpr It begin() const {{ return {{d}}; }}
                   constexpr It end() const {{ return {{d + {n}}}; }} }};
                 constexpr R r{{}}; void f() {{ template for (auto v : r) {{}} }}"
            ),
            22,
        )
    };
    let five = ["Compared[R::end, It::Minus, It::PlusPlus, It::ExclaimEqual, It::ExclaimEqual]"];
    let five = five.map(|s| s.replace("It::Minus", "::Minus"));
    // One element too: the index of the second test is 1, not N.
    for n in [1, 2] {
        let (ast, errors) = count("Diff", n);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(counts(&ast), five, "{n}");
        assert_eq!(count_literals(&ast)[3..], [vec![], vec![1]], "{n}");
    }
    let (ast, errors) = count("signed char", 128);
    assert!(!errors.is_empty());
    assert_eq!(counts(&ast), five);
}

/// No entry of a `count` list, and nothing in one, has a written extent
/// (spec/ast.md §21).
#[test]
fn the_count_list_is_unwritten() {
    for s in SHAPES {
        let (ast, _) = parse(s.src, 22);
        let extents = WrittenExtents::new(&ast);
        for i in 1..=ast.stmts.len() {
            let s = StmtId::new(u32::try_from(i).expect("few statements"));
            if ast.stmts.get(s).kind() != StmtKind::CXXExpansionStmt {
                continue;
            }
            // The initializer an entry shares with a variable is that
            // variable's; what only the list holds is in no other walk.
            let mut stack: Vec<ExprId> =
                ast.lists.iter(ast.stmts.expansion_data(s).count).collect();
            while let Some(e) = stack.pop() {
                assert_eq!(extents.get(e), None, "{:?}", ast.exprs.get(e).kind());
                ast.exprs.children_into(e, &ast.lists, &mut stack);
            }
        }
    }
}

#[test]
fn a_pointer_range_is_counted_by_one_difference() {
    let (ast, errors) = parse(
        "struct R { int d[2]; constexpr const int *begin() const { return d; }
           constexpr const int *end() const { return d + 2; } };
         constexpr R gr{{3, 4}};
         struct P { int x, y; };
         void f() {
           template for (constexpr int v : gr) {}
           template for (auto v : gr) {}
           template for (auto v : {1, 2}) {}
           template for (auto v : P{1, 2}) {}
         }",
        22,
    );
    assert!(errors.is_empty(), "{errors:?}");
    let by = "Difference[R::end, BinaryOperator, UnaryOperator, BinaryOperator]";
    assert_eq!(counts(&ast), [by, by, "None[]", "None[]"]);
}
