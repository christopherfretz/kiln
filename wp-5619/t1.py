def sub(p,a,b,n=1):
    s=open(p).read(); assert s.count(a)==n,(p,a[:70],s.count(a)); open(p,'w').write(s.replace(a,b))
P='crates/kiln_parse/tests/expansion_held.rs'
sub(P,'''fn parse(src: &str, level: u32) -> (Ast, Vec<String>) {
''','''fn parse(src: &str, level: u32) -> (Ast, Vec<String>) {
    parse_with(src, ParseOptions { clang_compat: level, ..ParseOptions::default() })
}

/// [`parse`] with `opts`, in C++26.
fn parse_with(src: &str, opts: ParseOptions) -> (Ast, Vec<String>) {
''')
sub(P,'''    let dopts = DiagOptions { clang_compat: level, ..DiagOptions::default() };
''','''    let dopts = DiagOptions { clang_compat: opts.clang_compat, ..DiagOptions::default() };
''')
sub(P,'''    let opts = ParseOptions { std: Std::Cxx26, clang_compat: level, ..ParseOptions::default() };
''','''    let opts = ParseOptions { std: Std::Cxx26, ..opts };
''')
# F7.4 failed non-constexpr destructuring, F5
sub(P,'''            "[] 0+2",
        ),
    ] {
''','''            "[] 0+2",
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
''')
sub(P,'''/// `KILN_VERIFY_HELD_VARS` (spec/ast.md §5.1): no fault in any shape, and
''','''/// The for-range-declaration of a statement that failed, which the source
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
                && ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        });
        vars.map(|d| ast.decls.var(d).is_some_and(|v| v.init.is_some())).collect::<Vec<_>>()
    };
    // The pattern's and one for each of `M<int>` and `M<long>`.
    assert_eq!((init("r"), init("k")), (vec![true; 3], vec![true; 3]));
    assert_eq!(ast.held_var_faults(), []);
}

/// `KILN_VERIFY_HELD_VARS` (spec/ast.md §5.1): no fault in any shape, and
''')
sub(P,'''    let named = |ast: &Ast, name: &str| {
        let is = |&d: &DeclId| {
            ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        };
        ast.decls.ids().find(is).expect(name)
    };
    let (g, end)''','''    let (g, end)''')
sub(P,'''    assert_eq!(ast.held_var_faults(), [HeldVarFault::Unheld(end)]);
}
''','''    assert_eq!(ast.held_var_faults(), [HeldVarFault::Unheld(end)]);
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
                && ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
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
            unions: UnionPath::EMPTY,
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

/// The odr-use record names an entity in five places, and the order of the
/// faults is that of the declarations.
#[test]
fn the_check_reports_an_odr_use_of_a_retired_variable() {
    let kind = OdrUseKind::Named;
    let at = Loc::INVALID;
    for plant in [
        (|r, d, _| r.note(d, at, None, None, kind)) as fn(&mut OdrUses, DeclId, DeclId),
        |r, d, f| r.note(f, at, Some(d), None, OdrUseKind::Pattern),
        |r, d, f| r.note_dmi(f, d, at, kind),
        |r, d, f| r.note_decl_edge(d, f, false),
        |r, d, f| r.note_decl_edge(f, d, false),
    ] {
        let (mut ast, end, iter) = unit_with_records();
        let g = named(&ast, "g");
        plant(&mut ast.odr_uses, iter, g);
        assert_eq!(ast.held_var_faults(), [HeldVarFault::Recorded(iter)]);
        plant(&mut ast.odr_uses, end, g);
        let faults = ast.held_var_faults();
        assert_eq!(faults.first(), Some(&HeldVarFault::Recorded(end)), "{faults:?}");
        assert!(faults.is_sorted_by_key(|f| f.var()), "{faults:?}");
    }
    let (mut ast, end, iter) = unit_with_records();
    for d in [iter, end] {
        ast.odr_uses.note(d, at, None, None, kind);
    }
    let both = [HeldVarFault::Recorded(end), HeldVarFault::Recorded(iter)];
    assert_eq!(ast.held_var_faults(), both);
}
''')
# F7 1-3
sub(P,'''#[test]
fn a_pointer_range_is_counted_by_one_difference() {
''','''/// Whether each variable that an entry of a `count` list names has an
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
                 constexpr int of(signed char d) {{ return d; }}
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
    let (ast, errors) = count("Diff", 2);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(counts(&ast), five);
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
''')
sub(P,'''use kiln_ast::expr::{ExprFlags, NonOdrUse};
''','''use kiln_ast::consts::{PtrBase, Scalar, UnionPath};
use kiln_ast::expr::{ExprFlags, ExprKind, NonOdrUse};
use kiln_ast::expr_extent::WrittenExtents;
''')
sub(P,'''use kiln_ast::stmt::{ExpansionCount, StmtKind};
''','''use kiln_ast::odr_uses::{OdrUseKind, OdrUses};
use kiln_ast::stmt::{ExpansionCount, StmtKind};
use kiln_ast::written_refs::WrittenRef;
''')
