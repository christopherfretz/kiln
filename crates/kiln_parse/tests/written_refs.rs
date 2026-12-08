//! The written-reference table (spec/ast.md §18): off by default, it
//! records nothing and reports no memory; on, it records each written
//! name once and dumps it, and `enclosed_by` finds a declaration's type,
//! template, base and mem-init names (stage 2); the lookup provenance
//! reads through the API (§18.7); the per-specialization entries find a
//! member's every instantiated use, in any order (§18.9).

use std::sync::Arc;

use kiln_ast::written_refs::RefRole;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

#[path = "written_refs/namespace_routes.rs"]
mod namespace_routes;
#[path = "written_refs/udir_paths.rs"]
mod udir_paths;

const SRC: &str = "namespace n { int f(int); int f(long); int v; }\n\
                   struct S { int m; };\n\
                   int g(S s) { return n::f(n::v) + s.m; }\n";

/// The dump of `SRC` with recording `on`, and whether the table
/// reported a memory row.
fn run(on: bool) -> (usize, String, bool) {
    run_src(SRC, on, |_| {})
}

/// Parses `src` with recording `on`, hands the table to `check`, and
/// returns the entry count, the dump and whether a memory row exists.
fn run_src(
    src: &str,
    on: bool,
    check: impl FnOnce(&kiln_ast::written_refs::WrittenRefs),
) -> (usize, String, bool) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { written_refs: on, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let t = &tu.ast.written_refs;
    assert_eq!(t.is_on(), on);
    check(t);
    let row = tu.ast.memory().rows.iter().any(|r| r.name == "written_refs");
    (t.len(), t.dump(&tu.ast, &sm, Some(file)), row)
}

#[test]
fn off_records_nothing() {
    let (n, dump, row) = run(false);
    assert_eq!(n, 0);
    assert!(dump.is_empty());
    assert!(!row, "no memory row when off");
}

#[test]
fn on_records_each_name_once() {
    let (n, dump, row) = run(true);
    assert!(row);
    let want = "3:7-3:8  type  'S' -> S@2:8 in=s@3:9\n\
                3:21-3:22  nns  'n' -> n@1:11 in=g@3:5 routes=ord(::->n@1:11)\n\
                3:24-3:25  expr  'f' -> n::f@1:19 q=3:21 in=g@3:5 routes=qual(n@1:11->n::f@1:19),qual(n@1:11->n::f@1:31)\n\
                3:26-3:27  nns  'n' -> n@1:11 in=g@3:5 routes=ord(::->n@1:11)\n\
                3:29-3:30  expr  'v' -> n::v@1:44 q=3:26 in=g@3:5 routes=qual(n@1:11->n::v@1:44)\n\
                3:34-3:35  expr  's' -> s@3:9 in=g@3:5\n\
                3:36-3:37  member  'm' -> S::m@2:16 in=g@3:5\n";
    assert_eq!(dump, want);
    assert_eq!(n, 7);
}

const STAGE2: &str = "struct B { B(int); };\n\
                      template <class T> struct Box { T v; };\n\
                      struct D : B {\n\
                        int m;\n\
                        D() : B(1), m(2) {}\n\
                        Box<B> f(B* p);\n\
                      };\n";

/// `enclosed_by` on stage-2 entries: a class's base-specifier, a
/// constructor's mem-initializer-ids, a member function's return type and
/// template name, and a parameter's type are each enclosed by their own
/// declaration.
#[test]
fn enclosed_by_finds_stage2_names() {
    run_src(STAGE2, true, |t| {
        let first = |role| t.iter().find(|(_, r)| r.role == role).map(|(_, r)| *r).expect("entry");
        let roles = |d| t.enclosed_by(d).map(|(_, r)| r.role).collect::<Vec<_>>();
        let base = first(RefRole::Base);
        let b = base.entity.expect("the base is resolved");
        let class = base.enclosing.expect("the base is enclosed");
        assert_eq!(roles(class), [RefRole::Base]);

        let init = first(RefRole::MemInit);
        let ctor = init.enclosing.expect("a mem-initializer is enclosed");
        assert_ne!(ctor, class);
        let inits: Vec<_> = t.enclosed_by(ctor).map(|(_, r)| (r.role, r.entity)).collect();
        assert_eq!(inits.len(), 2, "{inits:?}");
        assert_eq!(inits[0], (RefRole::MemInit, Some(b)), "the base initializer names `B`");
        assert_eq!(inits[1].0, RefRole::MemInit);
        assert!(inits[1].1.is_some_and(|m| m != b), "the member initializer names `m`");

        let tmpl = first(RefRole::Template);
        let f = tmpl.enclosing.expect("the return type is enclosed");
        assert!(tmpl.entity.is_some_and(|e| e != b), "`Box` names the class template");
        let ret: Vec<_> = t.enclosed_by(f).map(|(_, r)| (r.role, r.entity)).collect();
        assert_eq!(ret, [(RefRole::Type, Some(b)), (RefRole::Template, tmpl.entity)]);

        // The parameter's type is the parameter's, not `f`'s.
        let param = t
            .iter()
            .filter(|(_, r)| r.role == RefRole::Type && r.entity == Some(b))
            .map(|(_, r)| r.enclosing.expect("enclosed"))
            .find(|&d| d != f && d != class)
            .expect("the parameter's type");
        assert_eq!(roles(param), [RefRole::Type]);
        // Each entry is in the list of its own `enclosing`, once.
        for (id, r) in t.iter() {
            let d = r.enclosing.expect("enclosed");
            assert_eq!(t.enclosed_by(d).filter(|&(i, _)| i == id).count(), 1);
        }
    });
}

const PROVENANCE: &str = "namespace a { struct S {}; void f(S); int v; }\n\
                          using namespace a;\n\
                          void g(int);\n\
                          struct M { int m; template <class T> int t(); };\n\
                          int h(S s, M x) { f(s); g(1); return v + x.m + x.template t<int>(); }\n";

/// Lookup provenance through the API (spec/ast.md §18.7): `how`, the
/// using-directive and the interned argument-dependent sets; off, none of
/// it exists.
#[test]
fn provenance_through_the_api() {
    use kiln_ast::written_refs::RefLookup;
    run_src(PROVENANCE, true, |t| {
        // The expression names of `h`'s body, in order: f, s, g, v, x, x.
        let exprs: Vec<_> = t.iter().filter(|(_, r)| r.role == RefRole::Expr).collect();
        assert_eq!(exprs.len(), 6);
        let (f, fr) = exprs[0];
        let (g, gr) = exprs[2];
        let (v, vr) = exprs[3];
        // `f(s)`: ordinary lookup finds a::f through the directive and
        // argument-dependent lookup again: `Both`; its set is namespace a
        // and class a::S.
        assert_eq!(fr.how, RefLookup::Both);
        let set = t.adl_set(f).expect("an ADL set");
        assert_eq!((set.namespaces().len(), set.classes().len(), set.enums().len()), (1, 1, 0));
        // `g(1)`: ordinary lookup, an empty set (a fundamental argument).
        assert_eq!(gr.how, RefLookup::Unqualified);
        assert!(t.adl_set(g).expect("ADL ran").is_empty());
        assert_ne!(t.adl_set_id(f), t.adl_set_id(g));
        assert_eq!(t.adl_set_count(), 2);
        // `v`, and the parameter type `S`: through the file-scope directive;
        // `S` in `void f(S)` inside `a` is the namespace's own.
        assert_eq!(vr.how, RefLookup::Unqualified);
        let dir = t.using_directive(v).expect("found through the directive");
        let types: Vec<_> = t.iter().filter(|(_, r)| r.role == RefRole::Type).collect();
        assert_eq!(t.using_directive(types[0].0), None);
        assert_eq!(t.using_directive(types[1].0), Some(dir));
        assert_eq!(t.using_directive(f), Some(dir), "`Both` keeps ordinary lookup's directive");
        // `x.m`: a member.
        let (_, mr) = t.iter().find(|(_, r)| r.role == RefRole::Member).expect("x.m");
        assert_eq!(mr.how, RefLookup::Member);
        // `x.template t<int>()`: a member template, role `template`.
        let (_, tr) = t.iter().find(|(_, r)| r.role == RefRole::Template).expect("t<int>");
        assert_eq!(tr.how, RefLookup::Member);
        assert!(t.provenance_mem().0 > 0);
    });
    run_src(PROVENANCE, false, |t| {
        assert_eq!(t.adl_set_count(), 0);
        assert_eq!(t.provenance_mem(), (0, 0));
    });
}

const STAGE3: &str = "namespace n { void f(int); struct S { int a; }; }\n\
                      namespace m = n;\n\
                      using n::f;\n\
                      using namespace m;\n\
                      void n::f(int) {}\n\
                      S s = {.a = 1};\n";

/// Stage-3 entries through the API (spec/ast.md §18.4): every declarative
/// name of `f` has the same entity (its first declaration), a
/// using-declarator's names are enclosed by the using-declaration, a
/// using-directive naming an alias has the alias as its entity, and each
/// gets its `how` (§18.7.2).
#[test]
fn stage3_names_through_the_api() {
    use kiln_ast::written_refs::{REF_MEMBER, RefLookup};
    run_src(STAGE3, true, |t| {
        let only = |role| {
            let v: Vec<_> = t.iter().filter(|(_, r)| r.role == role).map(|(_, r)| *r).collect();
            assert_eq!(v.len(), 1, "one {role:?} entry");
            v[0]
        };
        let alias = only(RefRole::NamespaceAlias);
        let ns = alias.entity.expect("the alias target is namespace n");
        let alias_decl = alias.enclosing.expect("the alias claims its target");
        assert_ne!(alias_decl, ns);
        let udir = only(RefRole::UsingDirective);
        assert_eq!(udir.entity, Some(alias_decl), "a directive naming an alias names the alias");
        assert_eq!(udir.how, RefLookup::Unqualified);

        let using = only(RefRole::UsingDecl);
        let redecl = only(RefRole::Redecl);
        assert!(using.entity.is_some());
        assert_eq!(using.entity, redecl.entity, "both name f's first declaration");
        assert_eq!((using.how, redecl.how), (RefLookup::Qualified, RefLookup::Qualified));
        let decl = using.enclosing.expect("enclosed");
        let roles: Vec<_> = t.enclosed_by(decl).map(|(_, r)| r.role).collect();
        assert_eq!(roles, [RefRole::Nns, RefRole::UsingDecl]);

        let des = only(RefRole::Designator);
        assert!(des.entity.is_some(), "the designator names S::a");
        assert_eq!(des.flags & REF_MEMBER, REF_MEMBER);
        assert_eq!(des.how, RefLookup::Member);
    });
}

/// Parses `src` with recording on and hands the AST and the source
/// manager to `check`.
fn with_ast(src: &str, check: impl FnOnce(&kiln_ast::Ast, &SourceManager)) {
    with_ast_errors(src, 0, check);
}

/// Parses a translation unit and checks how many errors it produced.
fn with_ast_errors(src: &str, errors: u32, check: impl FnOnce(&kiln_ast::Ast, &SourceManager)) {
    let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
    with_ast_options(src, &opts, errors, check);
}

fn with_ast_options(
    src: &str,
    opts: &ParseOptions,
    errors: u32,
    check: impl FnOnce(&kiln_ast::Ast, &SourceManager),
) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), errors, "number of errors in the source");
    check(&tu.ast, &sm);
}

/// `line:col` of `loc`.
fn line_col(sm: &SourceManager, loc: kiln_source::Loc) -> (u32, u32) {
    let lc = sm.line_col(sm.spelling_loc(loc)).expect("a file location");
    (lc.line, lc.col)
}

const FOUND: &str = "namespace n { void f(long); }\n\
                     void f(int);\n\
                     void f(double);\n\
                     using n::f;\n\
                     void g(int);\n\
                     void unused(int);\n\
                     template <class T> void all(T t) { g(t); }\n\
                     template <class T> void mixed(T t) { f(t); }\n\
                     void use() { unused(1); }\n";

/// Rename by found set (spec/ast.md §18.12.1), in templates no
/// specialization of which is instantiated: `g` is every element of the
/// set of `g(t)` (the name always names it); `unused` is in no set;
/// `f(int)` is one of three elements of the set of `f(t)` (a rename
/// renames a name `f(double)` and `n::f` share), and `n::f` is reached
/// through the using-declaration's shadow.
#[test]
fn rename_by_found_set() {
    with_ast(FOUND, |ast, sm| {
        let t = &ast.written_refs;
        assert_eq!(t.spec_len(), 0, "nothing is instantiated");
        let pos = |d: kiln_ast::DeclId| line_col(sm, ast.decls.get(d).loc());
        // All subjects: `g(t)`.
        let all = entry_at(t, sm, (7, 36));
        let set = t.found_at_definition(all).expect("a set");
        assert!(set.adl() && !set.dependent_base() && !set.unresolved_using());
        let [g] = set.decls else { panic!("one element") };
        assert_eq!((g.decl, pos(g.decl)), (g.found, (5, 6)));
        assert_eq!(t.entries_finding(g.decl).collect::<Vec<_>>(), [all]);
        assert!(set.decls.iter().all(|e| e.decl == g.decl));
        // None: `unused` is named only by its non-dependent call.
        let (_, call) = t.iter().find(|(_, r)| line_col(sm, r.range.lo) == (9, 14)).expect("call");
        let unused = call.entity.expect("resolved");
        assert!(t.found_at_definition(entry_at(t, sm, (9, 14))).is_none(), "not dependent");
        assert_eq!(t.entries_finding(unused).count(), 0);
        // Mixed: `f(t)`.
        let mixed = entry_at(t, sm, (8, 38));
        let set = t.found_at_definition(mixed).expect("a set");
        assert_eq!(set.decls.len(), 3);
        let mut at: Vec<_> = set.decls.iter().map(|e| pos(e.decl)).collect();
        at.sort_unstable();
        assert_eq!(at, [(1, 20), (2, 6), (3, 6)]);
        let fi = set.decls.iter().find(|e| pos(e.decl) == (2, 6)).expect("f(int)");
        assert!(set.contains(fi.decl));
        assert!(set.decls.iter().any(|e| e.decl != fi.decl), "a name others share");
        assert_eq!(t.entries_finding(fi.decl).collect::<Vec<_>>(), [mixed]);
        let nf = set.decls.iter().find(|e| pos(e.decl) == (1, 20)).expect("n::f");
        assert_ne!(nf.found, nf.decl, "through the shadow");
        assert_eq!(pos(nf.found), (4, 10));
        assert_eq!(t.entries_finding(nf.found).collect::<Vec<_>>(), [mixed]);
        assert_eq!(t.entries_finding(nf.decl).collect::<Vec<_>>(), [mixed]);
        // Equal sets are one interned set.
        assert_ne!(t.found_set_id(all), t.found_set_id(mixed));
    });
}

const SPECS: &str = "struct Vec { int size() const { return 1; } };\n\
                     struct List { int size() const { return 2; } };\n\
                     template <class T> int measure(const T &t) { return t.size(); }\n\
                     template <class T> struct Wrap { T t; int n() const { return t.size(); } };\n\
                     int direct(const Vec &v) { return v.size(); }\n\
                     int run() {\n\
                     \x20 int a = measure(Vec{}) + Wrap<Vec>{}.n();\n\
                     \x20 int b = measure(List{}) + Wrap<List>{}.n();\n\
                     \x20 return a + b + direct(Vec{});\n\
                     }\n";

/// Rename by table (spec/ast.md §18.9.1): the written occurrences of
/// `Vec::size` are the main table's entries naming it (the
/// non-dependent call in `direct`) and the pattern entries of the
/// per-specialization entries naming it (the dependent calls, as
/// `measure<Vec>` and `Wrap<Vec>::n` resolve them); `List::size`'s
/// specializations are not among them.
#[test]
fn rename_by_table_finds_every_specialization() {
    with_ast(SPECS, |ast, sm| {
        let t = &ast.written_refs;
        // `Vec::size` from the non-dependent call `v.size()` in `direct`.
        let (_, direct) = t
            .iter()
            .find(|(_, r)| r.role == RefRole::Member && line_col(sm, r.range.lo).0 == 5)
            .expect("v.size()");
        let size = direct.entity.expect("Vec::size");
        let mut at: Vec<(u32, u32)> = t
            .iter()
            .filter(|(_, r)| r.entity == Some(size))
            .map(|(_, r)| line_col(sm, r.range.lo))
            .collect();
        let specs: Vec<_> = t.specs_naming(size).collect();
        assert_eq!(specs.len(), 2, "measure<Vec> and Wrap<Vec>::n");
        for (_, r) in &specs {
            assert_eq!(r.entity, Some(size));
            let p = t.get(r.entry);
            assert!(p.entity.is_none(), "the pattern entry is dependent");
            at.push(line_col(sm, p.range.lo));
        }
        at.sort_unstable();
        assert_eq!(at, [(3, 55), (4, 64), (5, 37)]);
        // The two specializations of `measure` resolve its one entry to
        // two entities.
        let (entry, _) = t
            .iter()
            .find(|(_, r)| r.role == RefRole::Member && line_col(sm, r.range.lo) == (3, 55))
            .expect("t.size() in measure");
        let mut named: Vec<_> = t.specs_of(entry).map(|(_, r)| r.entity).collect();
        named.dedup();
        assert_eq!(named.len(), 2);
        assert!(named.contains(&Some(size)));
        assert_eq!(t.spec_len(), 4);
        assert!(t.spec_mem().0 > 0);
    });
}

/// The per-specialization table does not depend on the order of
/// instantiation (spec/ast.md §18.9.1): with the two uses swapped, the
/// rows, compared as sorted (pattern position, entity position,
/// specialization position) triples, are the same.
#[test]
fn specs_are_order_independent() {
    let swapped = SPECS.replace(
        "  int a = measure(Vec{}) + Wrap<Vec>{}.n();\n  int b = measure(List{}) + Wrap<List>{}.n();\n",
        "  int b = measure(List{}) + Wrap<List>{}.n();\n  int a = measure(Vec{}) + Wrap<Vec>{}.n();\n",
    );
    assert_ne!(swapped, SPECS);
    let rows = |src: &str| {
        let mut v = Vec::new();
        with_ast(src, |ast, sm| {
            let t = &ast.written_refs;
            let pos = |d: kiln_ast::DeclId| line_col(sm, ast.decls.get(d).loc());
            v = t
                .specs()
                .map(|(_, r)| {
                    (line_col(sm, t.get(r.entry).range.lo), r.entity.map(pos), pos(r.spec))
                })
                .collect();
        });
        v.sort_unstable();
        v
    };
    let a = rows(SPECS);
    assert_eq!(a.len(), 4);
    assert_eq!(a, rows(&swapped));
}

/// The pattern entry of the dependent name at `line:col` (its id).
fn entry_at(
    t: &kiln_ast::written_refs::WrittenRefs,
    sm: &SourceManager,
    at: (u32, u32),
) -> kiln_ast::written_refs::WrittenRefId {
    t.iter().find(|(_, r)| line_col(sm, r.range.lo) == at).map(|(id, _)| id).expect("an entry")
}

const SAT: &str = "struct V { int size() const { return 1; } };\n\
                   struct W { int size() const { return 2; } };\n\
                   template <class T> concept Sized = requires(const T &t) { t.size(); };\n\
                   template <class T> requires Sized<T> int f(const T &) { return 1; }\n\
                   template <class T> requires Sized<T> int g(const T &) { return 2; }\n\
                   int run() { return f(V{}) + g(V{}) + g(W{}); }\n";

/// Names in constraints (spec/ast.md §18.9.2, WP-2223): the rows of
/// `t.size()` in the concept are keyed by the concept, one per distinct
/// resolution. `g<V>` satisfies the atom `f<V>` already satisfied (a
/// cache hit that skips the substitution): the rows are the same as
/// when `g<V>` checks it first, and none is there twice.
#[test]
fn constraint_rows_survive_cache_hits() {
    let rows = |src: &str| {
        let mut v = Vec::new();
        with_ast(src, |ast, sm| {
            let t = &ast.written_refs;
            let entry = entry_at(t, sm, (3, 61));
            let pos = |d: kiln_ast::DeclId| line_col(sm, ast.decls.get(d).loc());
            v = t.specs_of(entry).map(|(_, r)| (r.entity.map(pos), pos(r.spec))).collect();
            let n = v.len();
            v.sort_unstable();
            v.dedup();
            assert_eq!(v.len(), n, "no row twice");
        });
        v
    };
    let both = rows(SAT);
    // V::size and W::size, keyed by the concept `Sized` (3:28).
    assert_eq!(both, [(Some((1, 16)), (3, 28)), (Some((2, 16)), (3, 28))]);
    let first_g = SAT.replace("f(V{}) + g(V{})", "g(V{}) + f(V{})");
    assert_ne!(first_g, SAT);
    assert_eq!(rows(&first_g), both);
    let no_f = SAT.replace("f(V{}) + g(V{})", "g(V{})");
    assert_eq!(rows(&no_f), both);
}

/// Using-declarations with a dependent qualifier (spec/ast.md §18.9.4,
/// WP-2222): a rename of `V::size` by the table also edits the
/// `using T::size;` of the class template instantiated with `V`, and the
/// name a `using typename T::t;` introduced, used as a type, has a row
/// naming `V::t` with `found` the shadow.
#[test]
fn rename_by_table_finds_dependent_using_declarations() {
    let src = "struct V { int size() const { return 1; } using t = int; };\n\
               template <class T> struct D : T {\n\
               \x20 using T::size;\n\
               \x20 using typename T::t;\n\
               \x20 t get() const { return size(); }\n\
               };\n\
               int run() { return D<V>{}.get(); }\n";
    with_ast(src, |ast, sm| {
        let t = &ast.written_refs;
        let using = entry_at(t, sm, (3, 12));
        let (_, row) = t.specs_of(using).next().expect("the using-declarator's row");
        let size = row.entity.expect("V::size");
        assert_eq!(line_col(sm, ast.decls.get(size).loc()), (1, 16));
        assert_eq!(row.found, None, "the using-declaration is the declaration");
        let mut at: Vec<(u32, u32)> =
            t.specs_naming(size).map(|(_, r)| line_col(sm, t.get(r.entry).range.lo)).collect();
        at.sort_unstable();
        at.dedup();
        assert_eq!(at, [(3, 12), (5, 26)], "the using-declarator and the call");
        let ty = entry_at(t, sm, (5, 3));
        let (_, row) = t.specs_of(ty).next().expect("the type's row");
        let target = row.entity.expect("V::t");
        assert_eq!(line_col(sm, ast.decls.get(target).loc()), (1, 49));
        let shadow = row.found.expect("the shadow");
        assert_eq!(line_col(sm, ast.decls.get(shadow).loc()), (4, 21));
    });
}

/// The using-directive of a per-specialization row (spec/ast.md §18.9.1,
/// WP-2220): ordinary lookup at the template's definition found `f`
/// through `using namespace a;`, and the row says so.
#[test]
fn spec_rows_name_their_using_directive() {
    let src = "namespace a { void f(int); void f(long); }\n\
               using namespace a;\n\
               template <class T> void run(T t) { f(t); }\n\
               void use() { run(1); }\n";
    with_ast(src, |ast, sm| {
        let t = &ast.written_refs;
        let call = entry_at(t, sm, (3, 36));
        let (_, row) = t.specs_of(call).next().expect("the call's row");
        let udir = row.udir.expect("found through the directive");
        assert_eq!(line_col(sm, ast.decls.get(udir).loc()), (2, 1));
    });
}

/// Thread-safety attribute arguments (spec/ast.md §18.8, WP-2170): a name
/// that lookup does not find is an entry with no entity, as an undeclared
/// name is anywhere else, and is not diagnosed (kiln skips the attribute,
/// WP-606); a member named before its declaration is found once the
/// class is complete.
#[test]
fn thread_safety_arguments_are_entries() {
    let src = "struct M {};\n\
               void f() __attribute__((requires_capability(no_such_mutex)));\n\
               struct S { int x __attribute__((guarded_by(mu))); M mu; };\n";
    with_ast(src, |ast, sm| {
        let t = &ast.written_refs;
        let missing = t.get(entry_at(t, sm, (2, 45)));
        assert!(missing.entity.is_none(), "no entity for a name not found");
        let later = t.get(entry_at(t, sm, (3, 44)));
        let mu = later.entity.expect("the member declared after the attribute");
        assert_eq!(line_col(sm, ast.decls.get(mu).loc()), (3, 53));
    });
}

/// Stage 5 (spec/ast.md §18.10.1): a prefix parsed with the table on,
/// written to a snapshot with its source manager and interner, restored
/// into a fresh `Sema` that records and continued with a main file. A
/// rename of `Vec::size` by the table then finds its uses in both
/// files: the prefix's own call, the prefix's dependent call through
/// the row of the main file's instantiation, and the main file's call;
/// not `List::size`'s.
#[test]
fn rename_by_table_across_a_restored_prefix() {
    use kiln_lex::Std;
    use kiln_parse::{continue_preprocessed, new_sema, parse_prefix};
    use kiln_pp::{PpOptions, Preprocessor};
    use kiln_snap::{Reader, Writer};

    const PREFIX: &str = "namespace lib {\n\
                          struct Vec { int size() const { return 0; } };\n\
                          struct List { int size() const { return 1; } };\n\
                          template <class T> int count(const T &t) { return t.size(); }\n\
                          inline int direct(const Vec &v) { return v.size(); }\n\
                          }\n";
    const MAIN: &str = "int use(const lib::Vec &v, const lib::List &l) {\n\
                        \x20 return lib::count(v) + lib::count(l) + v.size();\n\
                        }\n";
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
    let pp_opts = |header: bool| {
        let mut o = PpOptions::new(Std::Cxx26);
        o.parser_pragmas = true;
        o.main_is_header = header;
        o
    };
    // The producer: the prefix to its end, then the snapshot.
    let bytes = {
        let sm = SourceManager::new();
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let file = sm.add_virtual("prefix.h", PREFIX.to_owned()).expect("location space");
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts(true));
        pp.enter_main_file(file);
        let p = parse_prefix(
            pp,
            Arc::clone(&interner),
            &engine,
            target.clone(),
            &opts,
            ConstexprLimits::default(),
        );
        p.ready.expect("the prefix is at rest");
        assert_eq!(engine.error_count(), 0);
        assert!(p.sema.ast.written_refs.len() >= 3, "the prefix's names are recorded");
        let mut w = Writer::new();
        w.put(&sm);
        w.put(&interner);
        p.sema.snap_put(&mut w).expect("the prefix is at rest");
        w.into_bytes()
    };
    // The consumer: restore, then the main file.
    let mut r = Reader::new(&bytes);
    let sm: SourceManager = r.get().expect("source manager");
    let interner: Arc<Interner> = r.get().expect("interner");
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut s =
        new_sema(Arc::clone(&interner), &engine, target.clone(), &opts, ConstexprLimits::default());
    s.snap_restore(&mut r).expect("restored");
    r.finish().expect("the whole snapshot is read");
    let prefix_entries = s.ast.written_refs.len();
    assert!(prefix_entries >= 3 && s.ast.written_refs.unrecorded().is_empty());
    let file = sm.add_virtual("main.cpp", MAIN.to_owned()).expect("location space");
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts(false));
    pp.enter_main_file(file);
    let (tu, _pp) = continue_preprocessed(s, pp, &target, &opts);
    assert_eq!(engine.error_count(), 0, "the main file compiles");
    let t = &tu.ast.written_refs;
    assert!(t.len() > prefix_entries, "the main file's entries follow the prefix's");
    let at = |l: kiln_source::Loc| {
        let lc = sm.line_col(sm.spelling_loc(l)).expect("a file location");
        (sm.file_name(lc.file).to_owned(), lc.line, lc.col)
    };
    // `Vec::size` from `v.size()` in `direct` (a prefix entry).
    let (_, direct) = t
        .iter()
        .find(|(_, r)| r.role == RefRole::Member && at(r.range.lo).1 == 5)
        .expect("v.size() in direct");
    let size = direct.entity.expect("Vec::size");
    let mut found: Vec<_> = t
        .iter()
        .filter(|(_, r)| r.entity == Some(size))
        .map(|(_, r)| at(r.range.lo))
        .chain(t.specs_naming(size).map(|(_, r)| at(t.get(r.entry).range.lo)))
        .collect();
    found.sort();
    let want = [
        ("main.cpp".to_owned(), 2, 44),
        ("prefix.h".to_owned(), 4, 53),
        ("prefix.h".to_owned(), 5, 44),
    ];
    assert_eq!(found, want);
}

const LEADS: &str = "namespace a { struct S { ~S(); static int n; }; int f(); }\n\
                     #define G ::\n\
                     int use(a::S *p) {\n\
                     \x20 p->::a::S::~S();\n\
                     \x20 return G a::f() + :: /* c */ a::S::n;\n\
                     }\n";

/// The leading `::` and the destructor's `~` through the API
/// (spec/ast.md §18.11.2, WP-2326): a globally qualified name's first
/// component knows its `::` (a macro's at the macro's token), every
/// component of the name begins its qualified name there, and a
/// destructor name joins its `MemberExpr` at its `~`.
#[test]
fn leading_colons_and_tildes_through_the_api() {
    use kiln_ast::written_refs::{QualLink, RefQualifier};
    with_ast(LEADS, |ast, sm| {
        let t = &ast.written_refs;
        let globals: Vec<_> =
            t.iter().filter(|(_, r)| r.qualifier == RefQualifier::GLOBAL).collect();
        assert_eq!(globals.len(), 3, "a in p->::a, G a and :: a");
        for &(id, _) in &globals {
            assert!(t.global_colon(id).is_some(), "every leading `::` is kept");
        }
        // `p->::a::S::~S()`.
        let first = entry_at(t, sm, (4, 8));
        assert_eq!(line_col(sm, t.global_colon(first).unwrap()), (4, 6));
        let dtor = entry_at(t, sm, (4, 15));
        assert_eq!(t.get(dtor).role, RefRole::Member);
        assert_eq!(line_col(sm, t.tilde(dtor).unwrap()), (4, 14));
        assert_eq!(line_col(sm, t.name_lo(dtor)), (4, 14));
        assert_eq!(line_col(sm, t.qualified_lo(dtor)), (4, 6));
        // `G a::f()`: the `::` is the macro's token, spelled in its body.
        let call = entry_at(t, sm, (5, 15));
        let QualLink::Entry(qual) = t.get(call).qualifier.link() else { panic!("a::f") };
        let colon = t.global_colon(qual).unwrap();
        assert!(sm.is_macro_loc(colon), "the macro's `::`");
        assert_eq!(line_col(sm, colon), (2, 11));
        assert_eq!(t.qualified_lo(call), colon);
        // `:: /* c */ a::S::n`.
        let member = entry_at(t, sm, (5, 38));
        assert_eq!(line_col(sm, t.qualified_lo(member)), (5, 21));
        assert_eq!(t.name_lo(member), t.get(member).range.lo);
        // The `MemberExpr` of the destructor is at its `~`.
        let mut joined = false;
        for i in 1..=ast.exprs.len() {
            let expr = kiln_ast::ExprId::new(i as u32);
            if ast.exprs.get(expr).kind() == kiln_ast::expr::ExprKind::MemberExpr
                && ast.exprs.get(expr).loc() == t.name_lo(dtor)
            {
                assert_eq!(ast.exprs.decl(expr), t.get(dtor).entity.unwrap());
                joined = true;
            }
        }
        assert!(joined, "the destructor's MemberExpr joins its entry");
    });
    run_src(LEADS, false, |t| {
        assert!(t.is_empty() && t.leads().is_empty());
    });
}

const OFFSETOF: &str = "struct In { int c; int d[3]; };\n\
                        struct M { int x; In b[2]; };\n\
                        struct S { int q; M a; union { int u; float f; }; };\n\
                        unsigned long o1 = __builtin_offsetof(S, a.b[1].c);\n\
                        unsigned long o2 = __builtin_offsetof(S, u);\n\
                        template <int N> unsigned long o3 = __builtin_offsetof(S, a.b[N].nope.c);\n\
                        template <class T> unsigned long o4 = __builtin_offsetof(T, a.b);\n";

/// The member names of an offsetof designator ([support.types.layout]/1;
/// spec/ast.md §18.4, WP-2471): each component is an entry naming the
/// member the expression's resolved designator holds at that name
/// (`ExprArena::offsetof_designator`, the last `Field` node ending
/// there: a union's member, not the anonymous union); with a
/// value-dependent index the names into a non-dependent type bind at
/// the definition, the one lookup does not find and every name after it
/// are `UNRESOLVED` (not `DEPENDENT`), and the names into a dependent
/// type are `DEPENDENT`.
#[test]
fn offsetof_designators_are_entries_support_types_layout_1() {
    use kiln_ast::ExprId;
    use kiln_ast::expr::{ExprKind, OffsetofNode};
    use kiln_ast::written_refs::{REF_DEPENDENT, REF_MEMBER, REF_UNRESOLVED, WrittenRef};
    with_ast(OFFSETOF, |ast, sm| {
        let des: Vec<WrittenRef> = ast
            .written_refs
            .iter()
            .map(|(_, r)| *r)
            .filter(|r| r.role == RefRole::Designator)
            .collect();
        assert!(des.iter().all(|r| r.flags & REF_MEMBER != 0));
        let line = |r: &WrittenRef| line_col(sm, r.range.lo).0;
        let on = |l: u32| -> Vec<(String, bool, u8)> {
            des.iter()
                .filter(|r| line(r) == l)
                .map(|r| {
                    let text = sm.span_text(r.range).unwrap_or("?").to_owned();
                    (text, r.entity.is_some(), r.flags & (REF_DEPENDENT | REF_UNRESOLVED))
                })
                .collect()
        };
        let named = |v: &[(&str, bool, u8)]| -> Vec<(String, bool, u8)> {
            v.iter().map(|&(n, e, f)| (n.to_owned(), e, f)).collect()
        };
        assert_eq!(on(4), named(&[("a", true, 0), ("b", true, 0), ("c", true, 0)]));
        assert_eq!(on(5), named(&[("u", true, 0)]));
        assert_eq!(
            on(6),
            named(&[
                ("a", true, 0),
                ("b", true, 0),
                ("nope", false, REF_UNRESOLVED),
                ("c", false, REF_UNRESOLVED),
            ])
        );
        assert_eq!(on(7), named(&[("a", false, REF_DEPENDENT), ("b", false, REF_DEPENDENT)]));
        // Each entry of a non-dependent designator names the member its
        // resolved designator holds at that name.
        let mut checked = 0;
        for e in (1..=ast.exprs.len()).map(|i| ExprId::new(u32::try_from(i).expect("index"))) {
            if ast.exprs.get(e).kind() != ExprKind::OffsetOfExpr {
                continue;
            }
            let Some((_, nodes)) = ast.exprs.offsetof_designator(e) else { continue };
            let field = |r: &WrittenRef| {
                nodes.iter().rev().find_map(|n| match *n {
                    OffsetofNode::Field { field, end, .. } if end == r.range.lo => Some(field),
                    _ => None,
                })
            };
            for r in &des {
                if let Some(f) = field(r) {
                    assert_eq!(r.entity, Some(f), "{:?}", sm.span_text(r.range));
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 4, "a, b, c and u");
    });
}

const PACK_AND_MEMBER: &str = "template <class... Ts> int first(Ts... ts) { return ts...[0]; }\n\
                               struct V { template <int N> static constexpr int twice = 2 * N; };\n\
                               int use(V d) { return first(1, 2) + d.twice<7>; }\n";

/// The pack's name in `ts...[0]` names the pack, not a dependent name
/// (WP-2721, spec/ast.md §18.5); a member variable template's
/// specialization `d.twice<7>` has the template as its found set and
/// keeps its template arguments outside a template (WP-2724).
#[test]
fn pack_index_and_member_variable_template_names() {
    use kiln_ast::written_refs::REF_DEPENDENT;
    with_ast(PACK_AND_MEMBER, |ast, sm| {
        let t = &ast.written_refs;
        let at = |lc| t.iter().find(|(_, r)| line_col(sm, r.range.lo) == lc).map(|(_, r)| *r);
        let ts = at((1, 53)).expect("an entry for `ts` in `ts...[0]`");
        assert_eq!(ts.role, RefRole::Expr);
        assert_eq!(ts.flags & REF_DEPENDENT, 0, "only the indexing is dependent");
        let pack = ts.entity.expect("the pack");
        let name = ast.decls.get(pack).name().as_ident().map(|s| ast.symbols().as_str(s));
        assert_eq!(name, Some("ts"));
        let twice = at((3, 39)).expect("an entry for `twice`");
        assert_eq!(twice.role, RefRole::Member);
        assert!(twice.found.is_some(), "the member template is the found set");
        let targs = kiln_ast::dump::written_exprs(ast)
            .into_iter()
            .filter(|&e| ast.exprs.get(e).kind() == kiln_ast::expr::ExprKind::MemberExpr)
            .filter_map(|e| ast.exprs.decl_ref_extra(e).and_then(|x| x.template_args))
            .count();
        assert_eq!(targs, 1, "`d.twice<7>` keeps its template arguments");
    });
}

/// `line:col` of the last `needle` on 1-based `line` of `src`.
fn pos_in(src: &str, line: u32, needle: &str) -> (u32, u32) {
    let text = src.lines().nth(line as usize - 1).expect("the line");
    let col = text.rfind(needle).expect("the needle") + 1;
    (line, u32::try_from(col).expect("a short line"))
}

const FRIEND_SPEC: &str = "namespace n {\n\
                           template <class T> void f(T) {}\n\
                           template <class T> void f(T, int) {}\n\
                           template <class T> class A { friend void f<>(T, int); };\n\
                           template <class T> class N { friend void f<int>(int); };\n\
                           }\n\
                           void run() { n::A<int> a; n::A<char> c; }\n";

/// A friend function template specialization in a template (spec/ast.md
/// §18.4, WP-3008): dependent, the entry's found set is the candidate
/// templates, its written `<>` is the lead's argument list, and each
/// instantiation's row names the specialization of the template the
/// declarator matches (the second overload, not lookup's first). A non-dependent one
/// in a template never instantiated names its matched template.
#[test]
fn friend_specializations_name_their_template() {
    use kiln_ast::written_refs::REF_DEPENDENT;
    with_ast(FRIEND_SPEC, |ast, sm| {
        let t = &ast.written_refs;
        let pos = |d: kiln_ast::DeclId| line_col(sm, ast.decls.get(d).loc());
        let first = pos_in(FRIEND_SPEC, 2, "f(");
        let second = pos_in(FRIEND_SPEC, 3, "f(");
        let entry = entry_at(t, sm, pos_in(FRIEND_SPEC, 4, "f<"));
        let pat = t.get(entry);
        assert!(pat.entity.is_none() && pat.flags & REF_DEPENDENT != 0, "dependent");
        let set = t.found_at_definition(entry).expect("a found set");
        let mut at: Vec<_> = set.decls.iter().map(|e| pos(e.decl)).collect();
        at.sort_unstable();
        assert_eq!(at, [first, second], "the candidate templates");
        let (langle, rangle) = t.template_args(entry).expect("the written arguments");
        assert_eq!(line_col(sm, langle), pos_in(FRIEND_SPEC, 4, "<>"));
        assert_eq!(line_col(sm, rangle), pos_in(FRIEND_SPEC, 4, ">("));
        let rows: Vec<_> = t.specs_of(entry).map(|(_, s)| *s).collect();
        assert_eq!(rows.len(), 2, "A<int> and A<char>");
        for row in &rows {
            assert_eq!(row.found.map(pos), Some(second));
            assert_eq!(row.entity.map(pos), Some(second), "a specialization of it");
            assert_ne!(row.entity, row.found);
        }
        assert_ne!(rows[0].entity, rows[1].entity);
        let plain = t.get(entry_at(t, sm, pos_in(FRIEND_SPEC, 5, "f<")));
        assert_eq!(plain.flags & REF_DEPENDENT, 0);
        assert_eq!(plain.entity.map(pos), Some(first));
    });
}

const FRIEND_MEMBER: &str = "namespace n {\n\
                             template <class T> struct S { void f(); };\n\
                             template <class T> struct S<T *> { void f(); };\n\
                             }\n\
                             class X {\n\
                             \x20 template <class T> friend void n::S<T>::f();\n\
                             \x20 template <class T> friend void n::S<T *>::f();\n\
                             };\n";

/// A friend member of a dependent specialization ([temp.friend]/5,
/// spec/ast.md §18.4, WP-3008): `n::S<T>::f` names the primary's
/// member, `n::S<T *>::f` the partial specialization's.
#[test]
fn friend_members_name_the_pattern_member() {
    with_ast(FRIEND_MEMBER, |ast, sm| {
        let t = &ast.written_refs;
        let pos = |d: kiln_ast::DeclId| line_col(sm, ast.decls.get(d).loc());
        for (line, member) in [(6, 2), (7, 3)] {
            let r = t.get(entry_at(t, sm, pos_in(FRIEND_MEMBER, line, "f(")));
            assert_eq!(r.role, RefRole::Elaborated);
            assert_eq!(r.entity.map(pos), Some(pos_in(FRIEND_MEMBER, member, "f(")));
        }
    });
}

const VAR_TEMPLATE_ID: &str = "namespace n { template <class T> constexpr bool v = true; }\n\
                               template <class T> bool k() { return n::v<T>; }\n\
                               bool z = k<int>();\n";

/// A variable template-id (spec/ast.md §18.5, WP-3009): `n::v<T>` names
/// the variable template, as a class template-id names its template.
#[test]
fn variable_template_ids_name_the_template() {
    use kiln_ast::written_refs::REF_DEPENDENT;
    with_ast(VAR_TEMPLATE_ID, |ast, sm| {
        let t = &ast.written_refs;
        let r = t.get(entry_at(t, sm, pos_in(VAR_TEMPLATE_ID, 2, "v<")));
        assert_eq!(r.flags & REF_DEPENDENT, 0);
        let v = r.entity.expect("the variable template");
        assert_eq!(ast.decls.get(v).kind(), kiln_ast::decl::DeclKind::VarTemplate);
    });
}

const UDL: &str = "using Z = decltype(sizeof 0);\n\
                   int operator\"\"_n(unsigned long long v) { return int(v); }\n\
                   Z operator\"\"_s(const char *, Z n) { return n; }\n\
                   Z operator\"\"_s(const char8_t *, Z n) { return n; }\n\
                   Z operator\"\"_s(const char16_t *, Z n) { return n; }\n\
                   Z operator\"\"_s(const char32_t *, Z n) { return n; }\n\
                   Z operator\"\"_s(const wchar_t *, Z n) { return n; }\n\
                   int operator\"\"_\u{e9}(unsigned long long v) { return int(v); }\n\
                   #define BODY 3_n\n\
                   #define ARG(x) x\n\
                   #define PASTE(n) n##_n\n\
                   int a = 1_n + ARG(2_n) + BODY + PASTE(4);\n\
                   int b = 5_\\\n\
                   n;\n\
                   Z c = R\"x(r)x\"_s + u8\"p\"_s + L\"q\"_s + u\"r\"_s + U\"s\"_s;\n\
                   int d = 6_\\u00e9;\n";

/// The range of a ud-suffix entry (spec/ast.md §18.13.4): the suffix's
/// own bytes, so its editable file range is the suffix in a file and in
/// a macro argument, none in a macro body or from `##` (no file bytes
/// spell it alone); a line splice in the suffix is inside the range, a
/// universal-character-name is spelled verbatim; raw and prefixed
/// strings end in their suffix the same way. Never the token's last
/// `len` cleaned bytes.
#[test]
fn ud_suffix_ranges_are_the_suffix_bytes() {
    with_ast(UDL, |ast, sm| {
        let t = &ast.written_refs;
        let suffixes: Vec<_> =
            t.iter().filter(|(_, r)| r.role == RefRole::UdSuffix).map(|(_, r)| *r).collect();
        assert_eq!(suffixes.len(), 11, "every suffixed literal");
        let text = |r: &kiln_ast::written_refs::WrittenRef| {
            sm.editable_file_range(r.range).map(|(_, lo, hi)| &UDL[lo as usize..hi as usize])
        };
        let got: Vec<Option<&str>> = suffixes.iter().map(text).collect();
        assert_eq!(
            got,
            [
                Some("_n"),
                Some("_n"),
                None,
                None,
                Some("_\\\nn"),
                Some("_s"),
                Some("_s"),
                Some("_s"),
                Some("_s"),
                Some("_s"),
                Some("_\\u00e9"),
            ]
        );
        for r in &suffixes {
            assert!(r.entity.is_some(), "every suffix names its literal operator");
            let f = r.entity.unwrap();
            assert_eq!(
                ast.decls.get(f).name().kind(),
                kiln_ast::names::DeclNameKind::LiteralOperator,
                "a literal operator"
            );
        }
        // The literal operator call joins its entry: its callee is at the
        // suffix.
        let at_suffix = (1..=ast.exprs.len())
            .map(|i| kiln_ast::ExprId::new(i as u32))
            .filter(|&e| ast.is_udl_call(e))
            .all(|e| {
                let mut c = ast.exprs.callee(e);
                while ast.exprs.get(c).kind() == kiln_ast::expr::ExprKind::ImplicitCastExpr {
                    c = ast.exprs.operand(c);
                }
                let lo = ast.exprs.get(c).loc();
                suffixes.iter().any(|r| r.range.lo == lo)
            });
        assert!(at_suffix, "every literal operator callee is at a suffix entry");
    });
}

const OPS: &str = "struct V { int &operator[](int); int operator()(int) const; };\n\
                   struct O { int operator<=>(const O &) const; bool operator==(const O &) const; };\n\
                   int use(V v, O a, O b) {\n\
                   \x20 bool r = a < b, s = a != b;\n\
                   \x20 return v[1] + v(2) + r + s;\n\
                   }\n";

/// Operator entries through the API (spec/ast.md §18.13): a `[]` or
/// `()` entry spans its opening token and keeps its closing one
/// (`WrittenRefs::close`), how is `member` for a member operator, and a
/// rewritten comparison's entry is flagged.
#[test]
fn operator_entries_through_the_api() {
    use kiln_ast::written_refs::{REF_REVERSED, REF_REWRITTEN, RefLookup};
    with_ast(OPS, |ast, sm| {
        let t = &ast.written_refs;
        let sub = entry_at(t, sm, (5, 11));
        assert_eq!(t.get(sub).role, RefRole::Operator);
        assert_eq!(t.get(sub).how, RefLookup::Member);
        assert_eq!(line_col(sm, t.close(sub).expect("a `]`")), (5, 13));
        let call = entry_at(t, sm, (5, 18));
        assert_eq!(line_col(sm, t.close(call).expect("a `)`")), (5, 20));
        let less = entry_at(t, sm, (4, 14));
        assert_eq!(t.get(less).flags & (REF_REWRITTEN | REF_REVERSED), REF_REWRITTEN);
        assert!(t.close(less).is_none());
        let ne = entry_at(t, sm, (4, 25));
        assert_eq!(t.get(ne).flags & REF_REWRITTEN, REF_REWRITTEN);
        let name = |id| {
            let mut s = String::new();
            kiln_ast::types::TypeNames::write_decl_name(
                ast,
                t.get(id).entity.unwrap(),
                true,
                &mut s,
            );
            s
        };
        assert_eq!(name(less), "O::operator<=>");
        assert_eq!(name(ne), "O::operator==");
    });
}

/// spec/ast.md §18.13 (WP-2920, WP-3701, WP-3791) through the API: non-member
/// operators carry `how=adl` / `how=both` and their associated sets, member
/// operators (other than `=`, `[]`, `()`, `->`) carry `how=member` with the
/// non-member ADL set, built-in candidates selected on class/enum operands
/// carry `REF_BUILTIN`, `how=builtin` and their associated set, and
/// fundamental-only operators carry no entry.
#[test]
fn operator_provenance_and_builtin_entries_through_the_api() {
    use kiln_ast::written_refs::{REF_BUILTIN, REF_REWRITTEN, REF_UNRESOLVED, RefLookup};
    let src = "namespace n {\n\
               struct S {};\n\
               enum E { e0 };\n\
               bool operator==(S, S);\n\
               }\n\
               struct M { bool operator==(const M &) const; };\n\
               void f(n::S a, n::S b, n::E e, M m) {\n\
                 bool r1 = a == b;\n\
                 bool r2 = e == e;\n\
                 bool r3 = b != a;\n\
                 using n::operator==;\n\
                 bool r4 = a == b;\n\
                 bool r5 = m == m;\n\
                 int r6 = 1 + 2;\n\
                 (void)(r1 + r2 + r3 + r4 + r5 + r6);\n\
               }\n";
    with_ast(src, |ast, sm| {
        let t = &ast.written_refs;
        let eq_adl = entry_at(t, sm, (8, 13));
        assert_eq!(t.get(eq_adl).how, RefLookup::Adl);
        assert_eq!(
            t.adl_set(eq_adl).map(|s| (s.namespaces().len(), s.classes().len())),
            Some((1, 1))
        );

        let eq_bi = entry_at(t, sm, (9, 13));
        assert!(t.get(eq_bi).entity.is_none());
        assert_eq!(t.get(eq_bi).flags & REF_BUILTIN, REF_BUILTIN);
        assert_eq!(t.get(eq_bi).flags & REF_UNRESOLVED, 0);
        assert_eq!(t.get(eq_bi).how, RefLookup::Builtin);
        assert_eq!(t.adl_set(eq_bi).map(|s| (s.namespaces().len(), s.enums().len())), Some((1, 1)));

        let ne_rew = entry_at(t, sm, (10, 13));
        assert_eq!(t.get(ne_rew).flags & REF_REWRITTEN, REF_REWRITTEN);
        assert_eq!(t.get(ne_rew).how, RefLookup::Adl);
        assert_eq!(
            t.adl_set(ne_rew).map(|s| (s.namespaces().len(), s.classes().len())),
            Some((1, 1))
        );

        let eq_both = entry_at(t, sm, (12, 13));
        assert_eq!(t.get(eq_both).how, RefLookup::Both);
        assert!(t.get(eq_both).found.is_some());
        assert_eq!(
            t.adl_set(eq_both).map(|s| (s.namespaces().len(), s.classes().len())),
            Some((1, 1))
        );

        let eq_mem = entry_at(t, sm, (13, 13));
        assert_eq!(t.get(eq_mem).how, RefLookup::Member);
        assert_eq!(
            t.adl_set(eq_mem).map(|s| (s.namespaces().len(), s.classes().len())),
            Some((1, 1))
        );

        // `1 + 2` has no class or enum operand: no entry at `(14, 12)`.
        assert!(
            t.iter().all(|(_, r)| line_col(sm, r.range.lo) != (14, 12)),
            "fundamental 1 + 2 must not record an operator entry"
        );
    });
}

const DEP_OPS: &str = "struct S { int v; };\n\
                       S operator+(S, S);\n\
                       struct P { S *operator->(); };\n\
                       struct Q { P operator->(); };\n\
                       template <class T> T add(T a, T b) { return a + b; }\n\
                       template <class T> int get(T t) { return t->v; }\n\
                       template <class... T> S sum(T... t) { return (S{} + ... + t); }\n\
                       int run() { S s{}; add(s, s); add(1, 2); sum(s, s); return get(Q{}); }\n";

/// spec/ast.md §18.13.6 through the API: a dependent operator is a
/// DEPENDENT entry whose found set holds the non-member candidates of the
/// definition with the ADL flag ([over.match.oper]/3.2,
/// [temp.dep.candidate]/1); its rows name the operator function each
/// specialization selected, from that set, or are built-in rows naming
/// nothing ([over.built]); a `->` chain's rows are in application order
/// ([over.ref]/1); a binary fold has an entry per token ([expr.prim.fold]/1).
#[test]
fn dependent_operator_entries_through_the_api() {
    use kiln_ast::written_refs::{REF_DEPENDENT, RefLookup, SPEC_BUILTIN};
    with_ast(DEP_OPS, |ast, sm| {
        let t = &ast.written_refs;
        let pos = |d: kiln_ast::DeclId| line_col(sm, ast.decls.get(d).loc());
        let plus = entry_at(t, sm, (5, 47));
        assert_eq!(t.get(plus).role, RefRole::Operator);
        assert_ne!(t.get(plus).flags & REF_DEPENDENT, 0);
        assert!(t.get(plus).entity.is_none());
        let set = t.found_at_definition(plus).expect("a set");
        assert!(set.adl());
        let [op] = set.decls else { panic!("one candidate") };
        assert_eq!(pos(op.decl), (2, 3));
        let rows: Vec<_> = t.specs_of(plus).map(|(_, r)| *r).collect();
        assert_eq!(rows.len(), 2, "add<S> and add<int>");
        let user = rows.iter().find(|r| r.entity.is_some()).expect("add<S>");
        assert_eq!(ast.spec_origin(user), Some(op.decl));
        assert_eq!(user.flags & SPEC_BUILTIN, 0);
        let builtin = rows.iter().find(|r| r.entity.is_none()).expect("add<int>");
        assert_ne!(builtin.flags & SPEC_BUILTIN, 0);
        assert_eq!(builtin.how, RefLookup::Builtin);
        assert_ne!(user.spec, builtin.spec);
        // `t->v` with `T = Q`: `Q::operator->`, then `P::operator->`.
        let arrow = entry_at(t, sm, (6, 43));
        assert_eq!(t.get(arrow).role, RefRole::Operator);
        assert!(t.found_at_definition(arrow).is_none(), "a member only");
        let chain: Vec<_> = t
            .specs_of(arrow)
            .map(|(_, r)| {
                assert_eq!(r.how, RefLookup::Member);
                pos(r.entity.expect("an operator->"))
            })
            .collect();
        assert_eq!(chain, [(4, 14), (3, 15)]);
        // `(S{} + ... + t)`: two tokens, two entries, each with its row.
        for at in [(7, 51), (7, 57)] {
            let e = entry_at(t, sm, at);
            assert_eq!(t.found_at_definition(e).map(|s| s.decls.len()), Some(1));
            let named: Vec<_> = t.specs_of(e).filter_map(|(_, r)| r.entity).collect();
            assert_eq!(named.len(), 1, "one distinct resolution at {at:?}");
        }
    });
}

/// The kinds of the declarations that hold the entries naming `S` (the
/// first record), in recording order.
fn s_holders(ast: &kiln_ast::Ast) -> Vec<kiln_ast::decl::DeclKind> {
    let t = &ast.written_refs;
    let s = t.iter().find(|(_, r)| r.role == RefRole::Type).and_then(|(_, r)| r.entity);
    t.iter()
        .filter(|(_, r)| r.role == RefRole::Type && r.entity == s)
        .map(|(_, r)| ast.decls.get(r.enclosing.expect("enclosed")).kind())
        .collect()
}

/// spec/ast.md §18.3 (WP-3143): an alias, an enumerator, a template's head
/// and a `static_assert` hold the names written in them, as a typedef
/// does; `enclosed_by` finds them there.
#[test]
fn declarations_without_a_declarator_hold_their_names() {
    use kiln_ast::decl::DeclKind as K;
    const SRC: &str = "struct S {};\n\
                       using A = S;\n\
                       typedef S T;\n\
                       enum E { e = sizeof(S) };\n\
                       template <class U = S> void t() {}\n\
                       struct C { using I = S; };\n\
                       static_assert(sizeof(S) == 1);\n";
    with_ast(SRC, |ast, _| {
        assert_eq!(
            s_holders(ast),
            [K::TypeAlias, K::Typedef, K::EnumConstant, K::Function, K::TypeAlias, K::StaticAssert]
        );
        let t = &ast.written_refs;
        let sa = t.iter().last().and_then(|(_, r)| r.enclosing).expect("the static_assert");
        assert_eq!(t.enclosed_by(sa).count(), 1);
        // The template's head and its body share one holder: the function.
        let f = t.iter().find(|(_, r)| ast.decls.get(r.enclosing.unwrap()).kind() == K::Function);
        assert!(f.is_some());
    });
}

/// spec/ast.md §18.3.1 (WP-3144): a shared decl-specifier-seq is held by
/// its declarator group: `REF_GROUP` and `holders` give every declaration,
/// `enclosing` the first; a group of one and a structured binding have
/// one holder.
#[test]
fn a_declarator_group_holds_its_specifier() {
    use kiln_ast::written_refs::REF_GROUP;
    const SRC: &str = "struct S { int w; };\n\
                       S a, b;\n\
                       struct C { S m, n, o; };\n\
                       typedef S T1, T2;\n\
                       S f(), v;\n\
                       S one;\n\
                       S arr[2];\n\
                       auto [x] = S{1};\n";
    with_ast(SRC, |ast, _| {
        let t = &ast.written_refs;
        let s = t.iter().find(|(_, r)| r.role == RefRole::Type).and_then(|(_, r)| r.entity);
        let sizes: Vec<usize> = t
            .iter()
            .filter(|(_, r)| r.role == RefRole::Type && r.entity == s)
            .map(|(id, r)| {
                let h = t.holders(id);
                assert_eq!(h.first().copied(), r.enclosing, "the first holder is `enclosing`");
                assert_eq!(r.flags & REF_GROUP != 0, h.len() > 1);
                if h.len() > 1 {
                    assert_eq!(t.group(h[0]), Some(h));
                }
                h.len()
            })
            .collect();
        // `S a, b`, `S m, n, o`, `typedef S T1, T2`, `S f(), v`, `S one`,
        // `S arr[2]`, then the binding's `S{1}`.
        assert_eq!(sizes[..6], [2, 3, 2, 2, 1, 1]);
        assert!(sizes[6..].iter().all(|&n| n == 1), "{sizes:?}");
        assert_eq!(t.groups().count(), 4);
    });
}

const ALLOC_OPS: &str = "using size_t = decltype(sizeof 0);\n\
                         struct C { static void *operator new(size_t); static void operator delete(void *); };\n\
                         template <class T> T *make() { return ::new T; }\n\
                         void use() { C *c = new C; delete c; delete[] new int[2]; delete make<C>(); }\n";

/// spec/ast.md §18.13.6 (stage 6c) through the API: the `new` and
/// `delete` keywords are `operator` entries naming the allocation and
/// deallocation functions selected ([expr.new]/12, [expr.delete]/9), the
/// class's own or the global one, `how=qualified`; `delete[]` one range
/// over its three tokens; `::new` qualifier GLOBAL with the `::` as its
/// lead; a dependent `::new T` a DEPENDENT entry with no found set whose
/// row names what the specialization selected (the global function,
/// since `::new` skips the class).
#[test]
fn alloc_entries_through_the_api() {
    use kiln_ast::written_refs::{QualLink, REF_DEPENDENT, RefLookup};
    with_ast(ALLOC_OPS, |ast, sm| {
        let t = &ast.written_refs;
        let pos = |d: kiln_ast::DeclId| line_col(sm, ast.decls.get(d).loc());
        let class_fn = |d: kiln_ast::DeclId| {
            ast.decls.get(d).ctx().and_then(|c| ast.decls.record(c)).is_some()
        };
        let new_c = entry_at(t, sm, (4, 21));
        let r = t.get(new_c);
        assert_eq!(r.role, RefRole::Operator);
        assert_eq!(r.how, RefLookup::Qualified);
        assert_eq!(pos(r.entity.expect("C::operator new")), (2, 25));
        let del_c = entry_at(t, sm, (4, 28));
        assert_eq!(pos(t.get(del_c).entity.expect("C::operator delete")), (2, 59));
        // `delete[]` over its three tokens, the global `operator delete[]`.
        let del_arr = entry_at(t, sm, (4, 38));
        assert_eq!(line_col(sm, t.get(del_arr).range.hi), (4, 46));
        assert!(!class_fn(t.get(del_arr).entity.expect("the global operator delete[]")));
        // `::new T`: GLOBAL, `::` the lead, DEPENDENT, no set; its row for
        // `make<C>` names the global `operator new`, not `C`'s.
        let gnew = entry_at(t, sm, (3, 41));
        let g = t.get(gnew);
        assert_eq!(g.qualifier.link(), QualLink::Global);
        assert_eq!(t.global_colon(gnew).map(|c| line_col(sm, c)), Some((3, 39)));
        assert_ne!(g.flags & REF_DEPENDENT, 0);
        assert!(t.found_at_definition(gnew).is_none());
        let rows: Vec<_> = t.specs_of(gnew).map(|(_, r)| *r).collect();
        let [row] = rows.as_slice() else { panic!("one row, make<C>: {rows:?}") };
        assert!(!class_fn(row.entity.expect("the global operator new")));
        assert_eq!(row.how, RefLookup::Qualified);
    });
}

const TEMPLATE_IDS: &str = "namespace n {\n\
                            template <class T> constexpr int v = 0;\n\
                            template <int N> struct I {};\n\
                            template <class T> int one(T) { return 0; }\n\
                            }\n\
                            template <class T> struct S {\n\
                            \x20 template <class U> static constexpr int mw = 1;\n\
                            \x20 int a() { return this->mw<T> + this->template mw<T> + mw<int>; }\n\
                            };\n\
                            template <class T> int g(T t) {\n\
                            \x20 n::I<n::v<T>> i;\n\
                            \x20 return n::v<T> + n::v<int> + n::v<n::I<n::v<T>>> + n::one<T>(t);\n\
                            }\n\
                            int h() { return n::v<long> + g(1) + S<int>().a(); }\n";

/// Every column of `needle` in line `line` of `src`, 1-based, plus
/// `skip` (the offset of the name within the needle).
fn cols_in(src: &str, line: u32, needle: &str, skip: usize) -> Vec<(u32, u32)> {
    let text = src.lines().nth(line as usize - 1).expect("the line");
    text.match_indices(needle)
        .map(|(i, _)| (line, u32::try_from(i + skip + 1).expect("a short line")))
        .collect()
}

/// A rename of a template claims every written token of its name
/// (spec/ast.md §18.5, [temp.names]/2, [temp.res.general]/1; WP-3405):
/// `n::v` written with dependent arguments (`n::v<T>`, nested in another
/// template-id's arguments and in a declaration) names the variable
/// template, as the non-dependent `n::v<int>` names its specialization
/// found as the template; a member variable template of the current
/// instantiation after `this->`, with or without `template`, names it
/// too. A function template-id with dependent arguments is an overload
/// set: the rename claims it through its found set (§18.12.1).
#[test]
fn rename_claims_dependent_template_ids() {
    use kiln_ast::written_refs::REF_DEPENDENT;
    with_ast(TEMPLATE_IDS, |ast, sm| {
        let t = &ast.written_refs;
        let pos = |d: kiln_ast::DeclId| line_col(sm, ast.decls.get(d).loc());
        let claims = |d: kiln_ast::DeclId| {
            let mut at: Vec<(u32, u32)> = t
                .iter()
                .filter(|(_, r)| r.entity == Some(d) || r.found == Some(d))
                .map(|(_, r)| line_col(sm, r.range.lo))
                .chain(t.entries_finding(d).map(|id| line_col(sm, t.get(id).range.lo)))
                .collect();
            at.sort_unstable();
            at
        };
        // `n::v`, from its non-dependent use in `h`.
        let r = t.get(entry_at(t, sm, pos_in(TEMPLATE_IDS, 14, "v<")));
        let v = r.found.expect("found as the template");
        assert_ne!(r.entity, Some(v), "the specialization");
        assert_eq!(pos(v), pos_in(TEMPLATE_IDS, 2, "v ="));
        let mut want = cols_in(TEMPLATE_IDS, 11, "n::v<", 3);
        want.extend(cols_in(TEMPLATE_IDS, 12, "n::v<", 3));
        want.extend(cols_in(TEMPLATE_IDS, 14, "n::v<", 3));
        want.sort_unstable();
        assert_eq!(want.len(), 6);
        assert_eq!(claims(v), want);
        for &at in &want[..5] {
            let r = t.get(entry_at(t, sm, at));
            assert_eq!(r.flags & REF_DEPENDENT, 0, "{at:?} is resolved at the definition");
        }
        // `S::mw`, from `mw<int>`: in the class pattern a member of the
        // current instantiation names the member template itself.
        let r = t.get(entry_at(t, sm, pos_in(TEMPLATE_IDS, 8, "mw<int")));
        let mw = r.entity.expect("the member template");
        assert_eq!(ast.decls.get(mw).kind(), kiln_ast::decl::DeclKind::VarTemplate);
        let want = cols_in(TEMPLATE_IDS, 8, "mw<", 0);
        assert_eq!(want.len(), 3);
        assert_eq!(claims(mw), want);
        // `n::one<T>(t)`: dependent, claimed through its found set.
        let call = entry_at(t, sm, pos_in(TEMPLATE_IDS, 12, "one<"));
        assert_ne!(t.get(call).flags & REF_DEPENDENT, 0);
        let set = t.found_at_definition(call).expect("a found set");
        let [one] = set.decls else { panic!("one template") };
        assert!(set.is_closed());
        assert_eq!(pos(one.decl), pos_in(TEMPLATE_IDS, 4, "one("));
        assert_eq!(claims(one.decl), [pos_in(TEMPLATE_IDS, 12, "one<")]);
    });
}

/// A function template's default template argument (spec/ast.md §18.9.2,
/// WP-3520): the deduction that uses it forms `call<n::S, 4>`, and the
/// default's `s` has one row, for that specialization, naming
/// `n::S::s`. A dependent call with one candidate (§18.9.4) gets a row
/// only where the candidate is viable: `Sw<n::S>` records `n::swap` with
/// `n::S`'s associated set, the unsatisfied `Sw<n::U>` records nothing.
#[test]
fn default_template_arguments_and_one_candidate_calls() {
    let src = "namespace n { struct S { static int s() { return 1; } }; struct U {}; void swap(S &, S &); }\n\
               template <class T, int = sizeof(T::s())> int call() { return 0; }\n\
               template <class T> concept Sw = requires(T &a) { swap(a, a); };\n\
               int u() { return call<n::S>() + call<n::S, 4>(); }\n\
               static_assert(Sw<n::S> && !Sw<n::U>);\n";
    with_ast(src, |ast, sm| {
        let t = &ast.written_refs;
        let spec = t.get(entry_at(t, sm, (4, 18))).entity.expect("call<n::S, 4>");
        let s = entry_at(t, sm, (2, 36));
        let rows: Vec<_> = t.specs_of(s).map(|(_, r)| *r).collect();
        assert_eq!(rows.len(), 1, "one row for the default: {rows:?}");
        assert_eq!(rows[0].spec, spec, "keyed by the formed specialization");
        let e = rows[0].entity.expect("n::S::s");
        assert_eq!(line_col(sm, ast.decls.get(e).loc()), (1, 37));
        let swap = entry_at(t, sm, (3, 50));
        let rows: Vec<_> = t.specs_of(swap).map(|(_, r)| *r).collect();
        assert_eq!(rows.len(), 1, "no row for the unsatisfied check: {rows:?}");
        let f = rows[0].entity.expect("n::swap");
        assert_eq!(line_col(sm, ast.decls.get(f).loc()), (1, 76));
        let set = t.adl_set_of(rows[0].adl.expect("the associated set"));
        let classes: Vec<_> =
            set.classes().iter().map(|&c| line_col(sm, ast.decls.get(c).loc())).collect();
        assert_eq!(classes, [(1, 22)], "n::S's set");
    });
}

/// [temp.alias]/2, WP-4658: each dependent alias expansion keeps
/// its settled key or marks the ordinary rows that already bound.
#[test]
fn dependent_aliases_commit_only_when_their_lookups_settle() {
    use kiln_ast::written_refs::{SpecUnkeyedKind, SubstKind};

    const SOURCE: &str =
        include_str!("../../../tests/conformance/written_refs/alias-dependent-unkeyed.cpp");
    let proof = format!("#define PROOF 1\n{SOURCE}");
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        for (source, errors) in [(SOURCE, 0), (&proof, 2)] {
            with_ast_options(source, &opts, errors, |ast, sm| {
                let refs = &ast.written_refs;
                let name = |decl: kiln_ast::DeclId| {
                    ast.decls.get(decl).name().as_ident().unwrap().as_str(ast.symbols())
                };
                let mut keys = Vec::new();
                for (id, key) in refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Alias) {
                    assert_eq!(key.unaccounted(), Some(0));
                    let [row] = refs.subst_rows(id) else { panic!("one bound row per key") };
                    assert!(row.entity.is_some());
                    keys.push((name(key.template), sm.span_text(refs.get(row.entry).range)));
                }
                keys.sort_unstable();
                assert_eq!(keys, [("A", Some("type")), ("Select", Some("Select"))]);

                let mut marked = Vec::new();
                for (_, row) in
                    refs.specs().filter(|(_, row)| row.was_unkeyed(SpecUnkeyedKind::Alias))
                {
                    assert!(row.entity.is_some());
                    marked.push((name(row.spec), sm.span_text(refs.get(row.entry).range)));
                }
                assert_eq!(marked, [("Waiting", Some("type"))]);
            });
        }
    }
}

#[test]
fn dependent_alias_exclusions_keep_their_bound_rows_marked() {
    use kiln_ast::written_refs::{SpecUnkeyedKind, SubstKind};

    const TTP: &str =
        include_str!("../../../tests/conformance/written_refs/alias-dependent-ttp-excluded.cpp");
    const SILENT: &str =
        include_str!("../../../tests/conformance/written_refs/alias-dependent-silent-child.cpp");
    let proof = format!("#define PROOF 1\n{SILENT}");
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        for (source, expected) in
            [(TTP, &["A", "B"][..]), (SILENT, &["Parent2"]), (&proof, &["Parent2"])]
        {
            with_ast_options(source, &opts, 0, |ast, sm| {
                let refs = &ast.written_refs;
                let name = |d| ast.decls.get(d).name().as_ident().unwrap().as_str(ast.symbols());
                for wanted in expected {
                    assert!(
                        !refs.subst_keys().any(|(_, key)| {
                            key.kind == SubstKind::Alias && name(key.template) == *wanted
                        }),
                        "an excluded alias {wanted} must not commit a key"
                    );
                    assert!(
                        refs.specs().any(|(_, row)| {
                            name(row.spec) == *wanted
                                && row.entity.is_some()
                                && row.was_unkeyed(SpecUnkeyedKind::Alias)
                                && sm.span_text(refs.get(row.entry).range) == Some("type")
                        }),
                        "the bound row for {wanted} must retain its mark"
                    );
                }
            });
        }
    }
}

#[test]
fn dependent_alias_root_is_stable_after_renaming_a_prior_argument() {
    use kiln_ast::written_refs::SubstKind;

    const SOURCE: &str =
        include_str!("../../../tests/conformance/written_refs/alias-dependent-canonical-root.cpp");
    let renamed = SOURCE.replace("int M", "int N").replace("A<M,", "A<N,");
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        let result = |source: &str| {
            let mut lines = Vec::new();
            with_ast_options(source, &opts, 0, |ast, sm| {
                let refs = &ast.written_refs;
                let mut keys = refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Alias);
                let (_, key) = keys.next().expect("one dependent Alias key");
                assert!(keys.next().is_none());
                assert_eq!(key.unaccounted(), Some(0));
                lines = refs
                    .dump(ast, sm, None)
                    .lines()
                    .filter(|line| line.starts_with("keys  key=alias:A@"))
                    .map(str::to_owned)
                    .collect();
            });
            assert_eq!(lines.len(), 2);
            lines
        };
        assert_eq!(result(SOURCE), result(&renamed));
    }
}

/// The declaration does not identify a use through a dependent
/// qualifier. A dependent expression profile may also lack a canonical
/// root that can reproduce the converted class-type argument.
#[test]
fn aliases_without_a_settled_identity_or_root_keep_their_marks() {
    use kiln_ast::written_refs::{SpecUnkeyedKind, SubstKind};

    let source = "
        struct Fixed { using type = long; };
        struct Number { constexpr Number(int x) : value(x) {} int value; };
        template<class, class> struct Pair {};
        template<Number N, class R> using ClassNttp = Pair<decltype(N.value), typename R::type>;
        template<int N> using Test = ClassNttp<N, Fixed>;
        template<class O> struct Owner {
          template<class T, class R> using Member = typename R::type;
          template<class T> using Use = Owner<O>::template Member<T, Fixed>;
        };
    ";
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        with_ast_options(source, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            assert!(!refs.subst_keys().any(|(_, key)| key.kind == SubstKind::Alias));
            let mut marked = Vec::new();
            for (_, row) in refs.specs().filter(|(_, row)| row.was_unkeyed(SpecUnkeyedKind::Alias))
            {
                assert!(row.entity.is_some());
                let name = ast.decls.get(row.spec).name().as_ident().unwrap().as_str(ast.symbols());
                marked.push((name, sm.span_text(refs.get(row.entry).range)));
            }
            marked.sort_unstable();
            assert_eq!(marked, [("ClassNttp", Some("type")), ("Member", Some("type"))]);
        });
    }
}

/// [temp.alias]/2. Later declarations use the first alias type-id and
/// leave the region of a previously committed key intact.
#[test]
fn alias_redeclarations_preserve_the_first_substitution_region() {
    use kiln_ast::written_refs::SubstKind;

    let source = "\
        template<class T> using A = typename T::type;\n\
        struct X { using type = int; };\n\
        using Before = A<X>;\n\
        template<class T> using A = typename T::type;\n\
        struct Y { using type = long; };\n\
        using After = A<Y>;\n";
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        with_ast_options(source, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let keys: Vec<_> =
                refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Alias).collect();
            assert_eq!(keys.len(), 2);
            for (id, key) in keys {
                assert_eq!(key.unaccounted(), Some(0));
                assert_eq!(refs.subst_foreign(id), 0);
                let [row] = refs.subst_rows(id) else { panic!("one bound row per key") };
                let [(entry, _, _)] = refs.subst_region(ast, id).collect::<Vec<_>>()[..] else {
                    panic!("one dependent entry in the first type-id");
                };
                assert_eq!(row.entry, entry);
                assert_eq!(line_col(sm, refs.get(entry).range.lo).0, 1);
            }
        });
    }
}

/// An ordinary binding is shared by dependent and concrete expansions.
/// Any completed unkeyed expansion marks that shared binding.
#[test]
fn alias_marks_survive_merging_partly_keyed_expansions() {
    use kiln_ast::types::TypeFlags;
    use kiln_ast::written_refs::{SpecUnkeyedKind, SubstKind};

    let definition = "
        template<class, class> struct Pair {};
        struct Fixed { using type = int; };
        struct Ready { using item = long; };
        template<class R, class Q, class U>
        using Mixed = Pair<typename R::type, typename Q::item>;
    ";
    let settled = "
        template<class T> using Settled = Mixed<Fixed, Ready, T>;
        template<class T> using SettledAgain = Mixed<Fixed, Ready, T>;
        using Concrete = Mixed<Fixed, Ready, unsigned>;
    ";
    let waiting = "template<class T> using Waiting = Mixed<Fixed, T, T>;";
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        for (before, after) in [("", ""), (waiting, ""), ("", waiting)] {
            let source = format!("{definition}{before}{settled}{after}");
            with_ast_options(&source, &opts, 0, |ast, sm| {
                let refs = &ast.written_refs;
                let mut dependent = Vec::new();
                for (id, key) in refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Alias) {
                    assert_eq!(key.unaccounted(), Some(0));
                    assert_eq!(refs.subst_rows(id).len(), 2);
                    dependent.push(
                        ast.types
                            .arg_list_flags(key.args)
                            .intersects(TypeFlags::DEPENDENT_INSTANTIATION),
                    );
                }
                dependent.sort_unstable();
                assert_eq!(dependent, [false, true]);
                let mut ordinary: Vec<_> = refs
                    .specs()
                    .map(|(_, row)| {
                        (
                            sm.span_text(refs.get(row.entry).range),
                            row.was_unkeyed(SpecUnkeyedKind::Alias),
                        )
                    })
                    .collect();
                ordinary.sort_unstable();
                assert_eq!(
                    ordinary,
                    [
                        (Some("item"), false),
                        (Some("type"), !before.is_empty() || !after.is_empty())
                    ],
                );
            });
        }
    }
}

/// §18.14.3: dependent default runs own settled lookups. A run with
/// waiting lookups leaves its ordinary rows marked when it withholds.
#[test]
fn dependent_defaults_commit_only_when_their_lookups_settle() {
    use kiln_ast::types::TypeFlags;
    use kiln_ast::written_refs::{SpecUnkeyedKind, SubstKind};

    const SOURCE: &str =
        include_str!("../../../tests/conformance/written_refs/default-argument-dependent.cpp");
    let proof = format!("#define PROOF 1\n{SOURCE}");
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        for (source, errors) in [(SOURCE, 0), (&proof, 3)] {
            with_ast_options(source, &opts, errors, |ast, sm| {
                let refs = &ast.written_refs;
                let name =
                    |decl| ast.decls.get(decl).name().as_ident().unwrap().as_str(ast.symbols());
                let mut names: Vec<_> = refs
                    .subst_keys()
                    .filter(|(_, k)| {
                        k.kind == SubstKind::DefaultArg
                            && ast
                                .types
                                .arg_list_flags(k.args)
                                .intersects(TypeFlags::DEPENDENT_INSTANTIATION)
                    })
                    .map(|(id, k)| {
                        assert_eq!(k.unaccounted(), Some(0));
                        assert_eq!(refs.subst_rows(id).len(), 1);
                        name(k.template)
                    })
                    .collect();
                names.sort_unstable();
                assert_eq!(names, ["Divide", "Impl", "Select", "Select", "WithPack"]);
                let mut marked: Vec<_> = refs
                    .specs()
                    .filter(|(_, r)| r.was_unkeyed(SpecUnkeyedKind::DefaultArg))
                    .map(|(_, r)| name(r.spec))
                    .collect();
                marked.sort_unstable();
                assert_eq!(marked, ["DivideBoth", "Ttp"]);
                assert_eq!(refs.subst_withheld_defaults(), 1);
                assert_eq!(refs.subst_not_completed(SubstKind::DefaultArg), 0);
                let dump = refs.dump(ast, sm, None);
                assert!(dump.contains("(long)value-parameter-0-0, List>"));
                assert!(dump.contains("(unsigned int)value-parameter-0-0, List>"));
                assert!(dump.contains("Types<type-parameter-0-0[pack]...>"));
                assert!(dump.contains("Types<pack<>...>"));
            });
        }
    }
}

#[test]
fn substitution_headers_distinguish_parameter_positions_inside_expressions() {
    let source = "struct List { using type = int; };\n\
        template<int N, class L, class R = typename L::type> struct S {};\n\
        template<int N> using Shallow = S<N+1,List>;\n\
        template<class T> struct Outer {\n\
          template<int N> using Deep = S<N+1,List>;\n\
        };\n";
    for compat in [19, 22] {
        with_keys_in_compat(source, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            let headers: Vec<_> = dump
                .lines()
                .filter(|line| line.starts_with("keys  key=default:S@") && line.contains(" rows="))
                .collect();
            assert_eq!(headers.len(), 2);
            for depth in [0, 1] {
                assert!(
                    headers.iter().any(|s| s.contains(&format!("value-parameter-{depth}-0 + 1")))
                );
            }
            assert!(headers.iter().all(|s| !s.contains('~')));
            assert!(refs.duplicate_subst_headers(ast, sm, None).is_empty());
        });
    }
}

#[test]
fn substitution_headers_distinguish_resolved_names_inside_expressions() {
    let source = "struct List { using type = int; };\n\
        template<int N, class L, class R = typename L::type> struct S {};\n\
        namespace a {\n\
          constexpr int i = 1; template<int N> concept C = N == i;\n\
          template<int N> using X = S<N+i,List>;\n\
          template<int N> using Y = S<C<N>,List>;\n\
        }\n\
        namespace b {\n\
          constexpr int i = 2; template<int N> concept C = N == i;\n\
          template<int N> using X = S<N+i,List>;\n\
          template<int N> using Y = S<C<N>,List>;\n\
        }\n";
    for compat in [19, 22] {
        with_keys_in_compat(source, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            for name in ["a::i, List>", "b::i, List>", "a::C<", "b::C<"] {
                assert!(dump.lines().any(|s| s.starts_with("keys  key=default:S@")
                    && s.contains(name)
                    && s.contains(" rows=")));
            }
            assert!(refs.duplicate_subst_headers(ast, sm, None).is_empty());
        });
    }
}

#[test]
fn substitution_headers_distinguish_head_and_trailing_constraints() {
    let source = "struct Fixed { using type = int; };\n\
        template<class T, class F, class D = typename F::type> struct Key {};\n\
        template<class T> requires (sizeof(T) > 1)\n\
        int f(T) { struct L {}; using X = Key<L, Fixed>; return 0; }\n\
        template<class T>\n\
        int f(T) requires (sizeof(T) > 1) { struct L {}; using X = Key<L, Fixed>; return 0; }\n";
    for compat in [19, 22] {
        with_keys_in_compat(source, compat, |ast, sm| {
            let refs = &ast.written_refs;
            assert_eq!(refs.subst_keys().count(), 2);
            assert!(refs.duplicate_subst_headers(ast, sm, None).is_empty());
        });
    }
}

#[test]
fn substitution_headers_keep_instantiated_friend_context() {
    let source = "struct A {}; struct B {};\n\
        namespace n {\n\
          template<class L, class Tag> struct Iter {\n\
            L value;\n\
            template<class R> friend bool compare(const Iter& l, const Iter<R, Tag>& r)\n\
              requires requires { l.value == r.value; } { return l.value == r.value; }\n\
          };\n\
        }\n\
        bool use(n::Iter<int,A> a, n::Iter<int,B> b) { return compare(a, a) && compare(b, b); }\n";
    for compat in [19, 22] {
        with_keys_in_compat(source, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            for prefix in ["keys  key=sat:n::Iter<int, A>::", "keys  key=sat:n::Iter<int, B>::"] {
                assert!(
                    dump.lines().any(|s| s.starts_with(prefix)
                        && s.contains("::compare@")
                        && s.contains("<int> rows=")),
                    "{dump}"
                );
            }
            assert!(refs.duplicate_subst_headers(ast, sm, None).is_empty());
        });
    }
}

#[test]
fn substitution_headers_keep_local_type_specialization_context() {
    let source = "template<class T> struct LValue;\n\
        template<class T> struct LValue<T&> {};\n\
        template<class T> void use() {\n\
          auto closure = [] {};\n\
          LValue<decltype((closure))> lambda;\n\
          struct Local {};\n\
          LValue<Local&> local;\n\
        }\n";
    let int = "template void use<int>();\n";
    let long = "template void use<long>();\n";
    for compat in [19, 22] {
        let headers = |first, second| {
            let mut headers = Vec::new();
            with_keys_in_compat(&format!("{source}{first}{second}"), compat, |ast, sm| {
                let refs = &ast.written_refs;
                let dump = refs.dump(ast, sm, None);
                headers = dump
                    .lines()
                    .filter(|line| line.starts_with("keys  key=partial:LValue@"))
                    .filter_map(|line| line.split_once(" rows=").map(|(head, _)| head.to_owned()))
                    .collect();
                assert!(refs.duplicate_subst_headers(ast, sm, None).is_empty());
            });
            headers.sort_unstable();
            assert_eq!(headers.len(), 4);
            for ty in ["int", "long"] {
                let scope = format!("use<{ty}>() -> void template<type-parameter-0-0>::");
                assert!(headers.iter().any(|s| s.contains(&format!("{scope}(lambda"))));
                assert!(headers.iter().any(|s| s.contains(&format!("{scope}Local"))));
            }
            assert!(headers.iter().all(|s| !s.contains('~')));
            headers
        };
        assert_eq!(headers(int, long), headers(long, int));
    }
}

#[test]
fn substitution_headers_distinguish_unnamed_tags_in_sibling_blocks() {
    let source = "struct Fixed { using type = int; };\n\
        template<class T, class F = Fixed, class D = typename F::type> struct Key {};\n\
        void local() {\n\
          { struct {} x; using K = Key<decltype(x)>; }\n\
          { struct {} x; using K = Key<decltype(x)>; }\n\
          { enum { e }; using K = Key<decltype(e)>; }\n\
          { enum { e }; using K = Key<decltype(e)>; }\n\
          { typedef struct {} A; using K = Key<A>; }\n\
          { typedef struct {} A; using K = Key<A>; }\n\
        }\n";
    for compat in [19, 22] {
        with_keys_in_compat(source, compat, |ast, sm| {
            let refs = &ast.written_refs;
            assert_eq!(refs.subst_keys().count(), 6);
            assert!(refs.duplicate_subst_headers(ast, sm, None).is_empty());
        });
    }
}

#[test]
fn a_default_omits_edges_for_accounted_dependent_children() {
    use kiln_ast::written_refs::{SpecUnkeyedKind, SubstKind};

    const SOURCE: &str =
        include_str!("../../../tests/conformance/written_refs/default-dependent-delegation.cpp");
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        with_ast_options(SOURCE, &opts, 0, |ast, _| {
            let refs = &ast.written_refs;
            let name = |d| ast.decls.get(d).name().as_ident().unwrap().as_str(ast.symbols());
            let mut expected = Vec::new();
            for (id, key) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::DefaultArg) {
                assert_eq!(key.unaccounted(), Some(0));
                let edges = refs.subst_delegations(id);
                let template = name(key.template);
                expected.push(template);
                if template == "SettledParent" {
                    let [edge] = edges else { panic!("expected one committed child: {edges:?}") };
                    assert_eq!(name(edge.template), "Settled");
                    assert!(refs.subst_delegation_key(*edge).is_some());
                } else {
                    assert!(edges.is_empty(), "{template}: {edges:?}");
                }
            }
            expected.sort_unstable();
            assert_eq!(
                expected,
                ["Callable", "Callable", "MixedParent", "Settled", "SettledParent"]
            );
            let marked: Vec<_> = refs
                .specs()
                .filter(|(_, r)| r.was_unkeyed(SpecUnkeyedKind::DefaultArg))
                .map(|(_, r)| name(r.spec))
                .collect();
            assert_eq!(marked, ["Mixed"]);
        });
    }
}

/// WP-4672: a parked overload-set call that stays dependent inside a dependent
/// alias records `SUBST_DEPENDENT` and registers its rebuilt node, so withheld
/// alias children omit spurious `DefaultArg -> Alias` edges while concrete
/// bindings and later instantiations still detect rebinding across worlds.
#[test]
fn withheld_dependent_alias_with_parked_call_omits_spurious_default_edge() {
    use kiln_ast::written_refs::{RefLookup, SpecUnkeyedKind, SubstKind};

    const SOURCE: &str =
        include_str!("../../../tests/conformance/written_refs/alias-dependent-parked-call.cpp");
    let rebound = format!("#define REBIND 1\n{SOURCE}");
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        for (source, rebind) in [(SOURCE, false), (&rebound, true)] {
            with_ast_options(source, &opts, 0, |ast, sm| {
                let refs = &ast.written_refs;
                let dump = refs.dump(ast, sm, None);
                let name = |d| ast.decls.get(d).name().as_ident().unwrap().as_str(ast.symbols());

                assert!(refs.spec_misses().is_empty(), "unexpected spec misses:\n{dump}");

                let mut defaults = Vec::new();
                for (id, key) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::DefaultArg)
                {
                    assert_eq!(
                        key.unaccounted(),
                        Some(0),
                        "default key should be accounted:\n{dump}"
                    );
                    let tmpl = name(key.template);
                    let edges = refs.subst_delegations(id);
                    defaults.push((tmpl, edges.len()));
                    if edges.is_empty() {
                        assert!(
                            matches!(tmpl, "IfSeedSeq" | "IfMixed" | "Wrapper" | "Holder"),
                            "unexpected default key {tmpl} with no edges:\n{dump}"
                        );
                    } else {
                        assert_eq!(tmpl, "IfSeedSeq", "only concrete IfSeedSeq delegates:\n{dump}");
                        let [edge] = edges else { panic!("one edge expected: {edges:?}\n{dump}") };
                        assert_eq!(edge.kind, SubstKind::Alias);
                        assert_eq!(name(edge.template), "GenerateCheck");
                        assert!(refs.subst_delegation_key(*edge).is_some(), "{dump}");
                    }
                }
                defaults.sort_unstable();
                assert_eq!(
                    defaults,
                    [
                        ("Holder", 0),
                        ("IfMixed", 0),
                        ("IfSeedSeq", 0),
                        ("IfSeedSeq", 1),
                        ("Wrapper", 0),
                    ],
                    "{dump}"
                );

                // Only concrete alias runs commit; withheld dependent aliases stay unkeyed.
                let mut aliases: Vec<_> = refs
                    .subst_keys()
                    .filter(|(_, k)| k.kind == SubstKind::Alias)
                    .map(|(id, k)| {
                        assert_eq!(k.unaccounted(), Some(0), "{dump}");
                        (name(k.template), id)
                    })
                    .collect();
                aliases.sort_unstable_by_key(|&(n, _)| n);
                assert_eq!(
                    aliases.iter().map(|&(n, _)| n).collect::<Vec<_>>(),
                    ["AdlCheck", "GenerateCheck"],
                    "{dump}"
                );

                // Concrete lookups inside withheld `MixedCheck` stay marked unkeyed=Alias
                // and reflect the rebind between worlds.
                let mut mixed_marked: Vec<_> = refs
                    .specs()
                    .filter(|(_, r)| {
                        r.was_unkeyed(SpecUnkeyedKind::Alias) && name(r.spec) == "MixedCheck"
                    })
                    .map(|(_, r)| (sm.span_text(refs.get(r.entry).range), r.entity, r.found))
                    .collect();
                mixed_marked.sort_unstable_by_key(|&(tok, _, _)| tok);
                assert_eq!(
                    mixed_marked.iter().map(|&(tok, _, _)| tok).collect::<Vec<_>>(),
                    [Some("declval"), Some("tag_of"), Some("type")],
                    "{dump}"
                );
                let tag_row = mixed_marked
                    .iter()
                    .find(|&&(tok, _, _)| tok == Some("tag_of"))
                    .expect("tag_of row");
                assert!(tag_row.1.is_some(), "{dump}");
                // World 0 resolves `tag_of` to the function template (`found` = template);
                // World 1 rebinds to the non-template `long tag_of(long*)` (`found` = None).
                assert_eq!(tag_row.2.is_some(), !rebind, "{dump}");

                // Dependent parked call `probe(declval<S&>())` instantiated via
                // `UseAdl<ns::Item>::R` tracks rebinding from ordinary to ADL.
                let adl_id = aliases.iter().find(|&&(n, _)| n == "AdlCheck").unwrap().1;
                let probe_row = refs
                    .subst_rows(adl_id)
                    .iter()
                    .find(|r| sm.span_text(refs.get(r.entry).range) == Some("probe"))
                    .expect("probe row in AdlCheck<ns::Item>");
                let expected_how = if rebind { RefLookup::Adl } else { RefLookup::Unqualified };
                assert_eq!(probe_row.how, expected_how, "{dump}");
                assert_eq!(probe_row.found.is_some(), !rebind, "{dump}");
            });
        }
    }
}

/// §18.14.3: repeated dependent defaults can bind different ADL candidates
/// with the same key identity.
#[test]
fn repeated_dependent_defaults_mark_only_uncovered_adl_bindings() {
    use kiln_ast::written_refs::{RefLookup, SpecUnkeyedKind, SubstKind};

    const SOURCE: &str =
        include_str!("../../../tests/conformance/written_refs/default-dependent-adl.cpp");
    let proof = format!("#define PROOF 1\n{SOURCE}");
    for clang_compat in [19, 22] {
        for verify_written_refs in [false, true] {
            let opts = ParseOptions {
                written_refs: true,
                written_ref_keys: true,
                verify_written_refs,
                clang_compat,
                ..ParseOptions::default()
            };
            for (source, errors, expected_marked) in [(SOURCE, 0, 1), (&proof, 1, 0)] {
                with_ast_options(source, &opts, errors, |ast, sm| {
                    let refs = &ast.written_refs;
                    let mut keys =
                        refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::DefaultArg);
                    let (id, key) = keys.next().expect("the first dependent default commits");
                    assert!(keys.next().is_none());
                    let expected_diverged = expected_marked != 0;
                    assert_eq!(refs.subst_diverged(id), expected_diverged);
                    assert_eq!(key.unaccounted(), Some(u16::from(expected_diverged)));
                    let rows = refs.subst_rows(id);
                    assert_eq!(rows.len(), 2);
                    assert!(rows.iter().all(|row| row.how == RefLookup::Adl));
                    let mut marked = 0;
                    assert_eq!(refs.specs().count(), rows.len() + expected_marked);
                    for (_, row) in refs.specs() {
                        let covered = rows
                            .iter()
                            .any(|keyed| keyed.entry == row.entry && keyed.entity == row.entity);
                        assert_eq!(row.was_unkeyed(SpecUnkeyedKind::DefaultArg), !covered);
                        if !covered {
                            assert_eq!(sm.span_text(refs.get(row.entry).range), Some("f"));
                            marked += 1;
                        }
                    }
                    assert_eq!(marked, expected_marked);
                });
            }
        }
    }
}

/// Parses `src` with the table on and the substitution keys `keys`, and
/// returns the dump, the keyed table's bytes and its memory row.
fn run_keys(src: &str, keys: bool) -> (String, (u64, u64), Option<kiln_ast::mem::MemRow>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let t = &tu.ast.written_refs;
    assert_eq!(t.subst_keys_on(), keys);
    let row = tu.ast.memory().rows.into_iter().find(|r| r.name == "written_refs.subst");
    (t.dump(&tu.ast, &sm, Some(file)), t.subst_mem(), row)
}

/// [dcl.align], [temp.inst]/4: alignment operands on the out-of-line
/// definition are separate from the type and belong to the member instance.
#[test]
fn out_of_line_static_member_alignas() {
    let src = "template<class T> struct C {
  using Type = int;
  static constexpr int Boundary = 32;
  static Type size;
  static int type, expr, macro_attr, double_attr;
};
template<class T>
alignas(sizeof(typename C<T>::Type)) typename C<T>::Type C<T>::size;
template<class T>
alignas(typename C<T>::Type) alignas(typename C<T>::Type) int C<T>::type;
template<class T>
alignas(C<T>::Boundary) int C<T>::expr;
int read() { return C<int>::size + C<int>::type + C<int>::expr; }
#define TYPE_OPERAND(T) typename C<T>::Type
template<class T>
alignas(TYPE_OPERAND(T)) alignas(typename C<T>::Type) int C<T>::macro_attr;
int read_macro() { return C<int>::macro_attr; }
#define TYPE_PAIR(Operand) alignas(Operand) alignas(Operand)
template<class T>
TYPE_PAIR(typename C<T>::Type) int C<T>::double_attr;
int read_double() { return C<int>::double_attr; }
";
    let (off, _, _) = run_keys(src, false);
    let (on, _, _) = run_keys(src, true);
    assert_eq!(off, on);
    assert!(!off.contains("spec-miss"), "{off}");
    let rows: Vec<_> = off.lines().filter(|row| row.contains(" spec=")).collect();
    assert_eq!(
        rows,
        [
            "8:31-8:35  type  'Type' -> C<int>::Type@2:9 spec=C<int>::size@4:15",
            "10:24-10:28  type  'Type' -> C<int>::Type@2:9 spec=C<int>::type@5:14",
            "10:53-10:57  type  'Type' -> C<int>::Type@2:9 spec=C<int>::type@5:14",
            "12:15-12:23  expr  'Boundary' -> C<int>::Boundary@3:24 spec=C<int>::expr@5:20",
            "14:40-14:44  type  'Type' -> C<int>::Type@2:9 spec=C<int>::macro_attr@5:26",
            "16:49-16:53  type  'Type' -> C<int>::Type@2:9 spec=C<int>::macro_attr@5:26",
            "20:26-20:30  type  'Type' -> C<int>::Type@2:9 spec=C<int>::double_attr@5:38",
            "20:26-20:30  type  'Type' -> C<int>::Type@2:9 spec=C<int>::double_attr@5:38",
        ],
        "{off}"
    );
}

/// Substitution keys, stage 0 (spec/ast.md §18.14.7): with the table on
/// and keys off, a parse that instantiates templates, satisfies
/// constraints and expands an alias template allocates nothing for keys
/// and reports no memory row. With keys on, alias and satisfaction keys
/// contribute rows while preserving the main entries and specialization rows.
#[test]
fn keys_off_allocate_nothing_and_keys_on_preserve_unkeyed_dump() {
    let sat = SAT.replace("int run()", "int run_sat()");
    let src = format!(
        "{SPECS}{sat}template <class T> using Size = decltype(T{{}}.size());\n\
                       Size<V> s = 0;\n"
    );
    let (off, mem, row) = run_keys(&src, false);
    assert_eq!(mem, (0, 0));
    assert!(row.is_none(), "no row with keys off");
    assert!(off.contains("spec="), "{off}");
    let (on, _, row) = run_keys(&src, true);
    let unkeyed: Vec<_> =
        on.lines().filter(|line| !line.starts_with("keys ") && !line.contains(" key=")).collect();
    assert_eq!(unkeyed, off.lines().collect::<Vec<_>>());
    let row = row.expect("a row with keys on");
    assert_eq!(row.count, 3);
}

/// [temp.alias]/2, [temp.param]/10 and [temp.constr.atomic]/3.
/// WP-4479 and WP-4480 preserve the old rows while recording each concrete
/// alias substitution and marking non-type parameter types without keys.
#[test]
fn alias_keys_record_adl_bindings_and_template_rows_report_unkeyed_origins() {
    use kiln_ast::written_refs::{RootTag, SpecUnkeyedKind, SubstKind};

    let src = r"
struct Base {};
template<class T> T mk();
namespace n1 { struct A : Base {}; struct D : Base {}; int f(Base); }
namespace n2 { struct C : Base {}; struct E : Base {}; struct F : Base {}; int f(Base); }
template<class T> using R = decltype(f(mk<T>()));
R<n1::A> a;
R<n1::D> d;
R<n2::C> c;
template<class T> using Wrapped = R<T>;
template<class T> struct Box {
  template<class U> using Member = decltype(f(mk<U>()));
  using Instantiated = Wrapped<T>;
};
Box<n1::A>::Member<n2::C> m;
Box<n2::F>::Instantiated i;
template<class T> struct Trial {};
template<class T> requires (sizeof(R<T>) > 0) struct Trial<T> { static constexpr int value = 1; };
// R<E>'s first lookup runs under the suspension around partial satisfaction.
static_assert(Trial<n2::E>::value == 1);
R<n2::E> cached;
template<class T, class U = decltype(f(mk<T>()))> struct Default {};
Default<n1::A> def;
template<class T> concept Test = requires { f(mk<T>()); };
static_assert(Test<n1::A>);
template<class T, decltype(f(mk<T>())) V> struct Nttp {};
Nttp<n1::A, 0> argument;
";
    let (ast, _, dump) = parse_written_refs_keys_parity("alias-keys.cpp", src);
    let refs = &ast.written_refs;
    let keys: Vec<_> = refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Alias).collect();
    assert_eq!(keys.len(), 8, "{dump}");
    for (id, key) in keys {
        assert_eq!(key.unaccounted(), Some(0), "{dump}");
        assert_eq!(refs.subst_root(id).len(), 1, "{dump}");
        assert_eq!(refs.subst_root(id)[0].tag, RootTag::Type, "{dump}");
    }
    for (arg, ns) in
        [("n1::A", "n1"), ("n1::D", "n1"), ("n2::C", "n2"), ("n2::E", "n2"), ("n2::F", "n2")]
    {
        assert!(
            dump.lines().any(|line| {
                line.contains(&format!("'f' -> {ns}::f"))
                    && line.contains(" key=alias:R@")
                    && line.contains(&format!("<{arg}>"))
            }),
            "{arg}: {dump}"
        );
    }
    assert!(refs.specs().all(|(_, row)| !row.was_unkeyed(SpecUnkeyedKind::Alias)), "{dump}");
    assert!(refs.specs().all(|(_, row)| !row.was_unkeyed(SpecUnkeyedKind::DefaultArg)), "{dump}");
    assert!(refs.specs().all(|(_, row)| !row.was_unkeyed(SpecUnkeyedKind::Satisfaction)), "{dump}");
    assert!(refs.specs().all(|(_, row)| !row.was_unkeyed(SpecUnkeyedKind::NttpType)), "{dump}");
    let nttp_keys: Vec<_> =
        refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::NttpType).collect();
    assert_eq!(nttp_keys.len(), 1, "{dump}");
    assert_eq!(nttp_keys[0].1.unaccounted(), Some(0), "{dump}");
    assert_eq!(refs.subst_root(nttp_keys[0].0).len(), 1, "{dump}");
    assert_eq!(refs.subst_root(nttp_keys[0].0)[0].tag, RootTag::Type, "{dump}");
    assert!(
        dump.lines()
            .any(|line| line.contains("'f' -> n1::f") && line.contains(" key=nttp-type:Nttp@")),
        "{dump}"
    );
}

/// WP-4481 ([temp.arg.general]/9): ordinary class, variable and alias
/// templates key each concrete default. A repeat reuses its key, and an
/// explicit argument, a trivial dependent default and a function template's
/// default add no keys.
#[test]
fn concrete_default_args_keep_distinct_adl_keys() {
    use kiln_ast::written_refs::{RootTag, SpecUnkeyedKind, SubstKind, SubstOutcome};

    let src = include_str!("../../../tests/conformance/written_refs/subst-concrete-defaults.cpp");
    let (ast, _, dump) = parse_written_refs_keys_parity_with_distinct_misses(
        "subst-concrete-defaults.cpp",
        src,
        &["spec-miss  31:30 spec=HasValue@34:34 frame=discarded-no-key"],
        &[],
    );
    let refs = &ast.written_refs;
    let keys: Vec<_> = refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::DefaultArg).collect();
    assert_eq!(keys.len(), 7, "{dump}");
    for (id, key) in keys {
        assert_eq!(key.unaccounted(), Some(0), "{dump}");
        if key.outcome == SubstOutcome::Failed {
            assert!(refs.subst_root(id).is_empty(), "{dump}");
        } else {
            assert_eq!(refs.subst_root(id).len(), 1, "{dump}");
            assert_eq!(refs.subst_root(id)[0].tag, RootTag::Args, "{dump}");
        }
    }
    for (tmpl, arg, ns) in [
        ("DD", "n1::A", "n1"),
        ("DD", "n1::D", "n1"),
        ("DD", "n2::C", "n2"),
        ("Variable", "n2::C", "n2"),
        ("Alias", "n1::A", "n1"),
    ] {
        assert!(
            dump.lines().any(|line| {
                line.contains(&format!("'f' -> {ns}::f"))
                    && line.contains(&format!(" key=default:{tmpl}@"))
                    && line.contains(&format!("<{arg}>"))
            }),
            "{tmpl}<{arg}>: {dump}"
        );
    }
    assert!(
        dump.lines().any(|line| line.starts_with("keys  key=default:Value@")
            && line.contains("<Constant>#1 root[0]=2")),
        "converted default: {dump}"
    );
    assert!(
        dump.lines().any(|line| line.starts_with("keys  key=default:Value@")
            && line.contains("<NonConstant>#1 rows=1 unaccounted=0 failed")),
        "conversion failure commits failed key: {dump}"
    );
    assert!(
        dump.lines().any(|line| line.starts_with("keys  key=default:Value@")
            && line.contains("<NonConstant>#1 fail=sema_expr_not_cce")),
        "conversion failure records fail reason: {dump}"
    );
    assert!(refs.specs().all(|(_, row)| !row.was_unkeyed(SpecUnkeyedKind::DefaultArg)), "{dump}");
}

/// WP-4483: associated constraints delegate to the same concrete keys
/// that a direct concept-id uses. Each key preserves its own ADL result.
#[test]
fn satisfaction_keys_hold_concrete_bindings_and_outcomes() {
    use kiln_ast::written_refs::{RootTag, SpecUnkeyedKind, SubstKind, SubstOutcome};

    let src =
        include_str!("../../../tests/conformance/written_refs/subst-concrete-satisfaction.cpp");
    let (ast, _, dump) = parse_written_refs_keys_parity("subst-concrete-satisfaction.cpp", src);
    let refs = &ast.written_refs;
    for (arg, namespace) in [("n1::A", "n1"), ("n1::D", "n1"), ("n2::C", "n2")] {
        assert!(
            dump.lines().any(|line| line.contains(&format!("'f' -> {namespace}::f"))
                && line.contains(" key=sat:CF@")
                && line.contains(&format!("<{arg}>"))),
            "{dump}"
        );
        assert!(
            dump.lines().any(|line| line.starts_with("keys  key=sat:CF@")
                && line.contains(&format!("<{arg}> rows=2 unaccounted=0"))),
            "{dump}"
        );
    }
    let mut wrappers = 0;
    let mut negative = 0;
    for (id, key) in refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Satisfaction) {
        let name = ast.decls.get(key.template).name().as_ident().unwrap();
        match ast.symbols().as_str(name) {
            "W" => {
                wrappers += 1;
                assert_eq!(key.unaccounted(), Some(0), "{dump}");
                let &[deleg] = refs.subst_delegations(id) else { panic!("{dump}") };
                assert_eq!(deleg.kind, SubstKind::Satisfaction);
                assert!(refs.is_delegation_linked(&ast, deleg));
            }
            "Short" => {
                negative += 1;
                assert_eq!(key.outcome, SubstOutcome::Unsatisfied);
                let roots = refs.subst_root(id);
                assert_eq!(roots.len(), 2, "{dump}");
                assert_eq!(roots[0].tag, RootTag::Expr);
                assert_eq!(roots[1].tag, RootTag::NotReached);
            }
            "CF" if key.outcome == SubstOutcome::Unsatisfied => {
                negative += 1;
                assert_eq!(refs.subst_root(id)[0].tag, RootTag::Expr);
            }
            _ => assert_eq!(refs.subst_root(id)[0].tag, RootTag::Expr),
        }
    }
    assert_eq!(wrappers, 3, "{dump}");
    assert_eq!(negative, 2, "{dump}");
    assert!(refs.specs().all(|(_, row)| !row.was_unkeyed(SpecUnkeyedKind::Satisfaction)), "{dump}");
}

#[test]
fn non_template_constraints_have_satisfaction_regions() {
    use kiln_ast::written_refs::{RegionPart, SubstKind, SubstOutcome};

    let src =
        include_str!("../../../tests/conformance/written_refs/non-template-constraint-regions.cpp");
    let (ast, sm, dump) = parse_written_refs_keys_parity("non-template-constraints.cpp", src);
    let refs = &ast.written_refs;
    let mut outcomes = [0; 3];
    let mut callers = 0;
    for (id, key) in refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Satisfaction) {
        if ast.decls.function(key.template).is_some() {
            let written = refs.subst_region_decl(&ast, id);
            let clause_line = line_col(&sm, ast.decls.get(written).loc()).0;
            assert!((7..=9).contains(&clause_line), "{dump}");
            let [(entry, part, _)] = refs.subst_region(&ast, id).collect::<Vec<_>>()[..] else {
                panic!("missing or non-local function constraint region: {dump}");
            };
            assert_eq!(part, RegionPart::Constraint);
            assert_eq!(sm.span_text(refs.get(entry).range), Some("Q"));
            assert_eq!(line_col(&sm, refs.get(entry).range.lo).0, clause_line);
            assert_eq!(refs.subst_rows(id)[0].entry, entry);
            match (key.outcome, key.unaccounted()) {
                (SubstOutcome::Substituted, Some(0)) => outcomes[0] += 1,
                (SubstOutcome::Unsatisfied, Some(0)) => outcomes[1] += 1,
                (SubstOutcome::Unsatisfied, Some(1)) => outcomes[2] += 1,
                other => panic!("unexpected function constraint account {other:?}: {dump}"),
            }
        } else if let [edge] = refs.subst_delegations(id) {
            let target = refs.subst_delegation_key(*edge).expect("function constraint key");
            assert!(ast.decls.function(refs.subst_key(target).template).is_some(), "{dump}");
            assert!(refs.is_delegation_linked(&ast, *edge), "{dump}");
            assert_eq!(key.unaccounted(), Some(0), "{dump}");
            callers += 1;
        }
    }
    assert_eq!(outcomes, [3, 3, 3], "{dump}");
    assert_eq!(callers, 6, "{dump}");
}

#[test]
fn indirect_member_constraints_keep_their_missing_lookup_on_linked_keys() {
    use kiln_ast::written_refs::{RegionPart, SubstKind, SubstOutcome};

    let pattern = include_str!(
        "../../../tests/conformance/written_refs/Inputs/non-template-constraint-indirect.h"
    );
    for (prefix, outcome) in
        [("", SubstOutcome::Unsatisfied), ("#define PROOF\n", SubstOutcome::Substituted)]
    {
        let src = format!("{prefix}{pattern}");
        let (ast, sm, dump) =
            parse_written_refs_keys_parity("indirect-member-constraints.cpp", &src);
        let refs = &ast.written_refs;
        let mut checked = 0;
        for (id, key) in refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Satisfaction) {
            for &edge in refs.subst_delegations(id) {
                let Some(target) = refs.subst_delegation_key(edge) else { continue };
                for (entry, part, _) in refs.subst_region(&ast, target) {
                    let written = refs.get(entry);
                    if !written.would_be_dependent() {
                        continue;
                    }
                    assert_eq!(part, RegionPart::Constraint, "{dump}");
                    assert_eq!(sm.span_text(written.range), Some("ok"), "{dump}");
                    assert!(refs.is_delegation_linked(&ast, edge), "{dump}");
                    assert!(!refs.is_delegation_trivial(&ast, edge), "{dump}");
                    assert_eq!(key.unaccounted(), Some(0), "{dump}");
                    assert_eq!(refs.subst_key(target).unaccounted(), Some(1), "{dump}");
                    assert_eq!(refs.subst_key(target).outcome, outcome, "{dump}");
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 4, "{dump}");
    }
}

#[test]
fn rejected_substitutions_preserve_lookup_misses() {
    use kiln_source::Span;

    let src =
        include_str!("../../../tests/conformance/written_refs/failed-substitution-lookups.cpp");
    let unkeyed = ["call::K", "qualifier::Q", "qualifier::M", "indirect::K"];
    let uncovered = ["call::pick", "qualifier::pick", "qualifier::member"];
    for clang_compat in [19, 22] {
        for proof in [false, true] {
            for keys in [false, true] {
                let source = if proof { format!("#define PROOF 1\n{src}") } else { src.to_owned() };
                let sm = SourceManager::new();
                let file = sm.add_virtual("failed-substitution-lookups.cpp", source).unwrap();
                let interner = Arc::new(Interner::new());
                let sink = MemorySink::new();
                let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
                let opts = ParseOptions {
                    clang_compat,
                    std: kiln_lex::Std::Cxx20,
                    written_refs: true,
                    written_ref_keys: keys,
                    ..ParseOptions::default()
                };
                let tu = parse_tu(
                    &sm,
                    &interner,
                    file,
                    &engine,
                    Target::for_arch(Arch::X86_64),
                    &opts,
                    ConstexprLimits::default(),
                );
                assert_eq!(engine.error_count(), 0, "{:?}", sink.diagnostics());
                let refs = &tu.ast.written_refs;
                let dump = refs.dump(&tu.ast, &sm, Some(file));
                let misses = refs.spec_misses();
                let expected = uncovered.iter().chain(unkeyed.iter()).filter(|_| !keys);
                assert_eq!(
                    misses.len(),
                    if proof { 0 } else { expected.clone().count() },
                    "{dump}"
                );
                if !proof {
                    for owner in expected {
                        assert!(
                            dump.lines().any(|line| line.starts_with("spec-miss  ")
                                && line.contains(&format!(" spec={owner}@"))),
                            "{dump}"
                        );
                    }
                    for miss in misses {
                        let word = sm.span_text(Span::new(miss.at, miss.at.with_offset(1)));
                        assert!(matches!(word, Some("f" | "X")), "{dump}");
                    }
                }
                if keys {
                    for owner in uncovered {
                        let prefix = format!("keys  key=deduce:{owner}(");
                        let failed = dump
                            .lines()
                            .find(|line| line.starts_with(&prefix) && line.contains(" rows="));
                        if proof {
                            assert!(failed.is_none(), "{dump}");
                        } else {
                            assert!(
                                failed.is_some_and(|line| {
                                    line.ends_with(" unaccounted=0 failed")
                                }),
                                "{dump}"
                            );
                        }
                    }
                    for owner in ["call::K", "qualifier::M", "qualifier::Q", "indirect::K"] {
                        let prefix = format!("keys  key=partial:{owner}@");
                        let accounts: Vec<_> = dump
                            .lines()
                            .filter(|line| line.starts_with(&prefix) && line.contains(" rows="))
                            .collect();
                        assert_eq!(accounts.len(), 2, "{dump}");
                        let failed = accounts.iter().find(|line| line.ends_with(" failed"));
                        if proof {
                            assert!(failed.is_none(), "{dump}");
                        } else {
                            assert!(
                                failed.is_some_and(|line| {
                                    line.ends_with(" unaccounted=0 failed")
                                }),
                                "{dump}"
                            );
                        }
                        assert!(
                            accounts
                                .iter()
                                .filter(|line| !line.ends_with(" failed"))
                                .all(|line| line.ends_with(" unaccounted=0")),
                            "{dump}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn failed_alias_and_default_arg_keys_through_the_api() {
    use kiln_ast::written_refs::{FailReason, REF_UNRESOLVED, SubstFail, SubstKind, SubstOutcome};

    let src = r"
template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using En = typename enable_if<B, T>::type;
struct Empty { static constexpr bool ok = false; using first = int; };
template<class T, class = void> struct ByAlias { static constexpr int v = 0; };
template<class T> struct ByAlias<T, En<T::ok>> { static constexpr int v = 1; };
template<class T, class U = typename T::missing> struct W { using type = U; };
template<class T, class = void> struct ByDefault { static constexpr int v = 0; };
template<class T> struct ByDefault<T, decltype((W<T>*)nullptr)> { static constexpr int v = 1; };
template<class T> using AfterFail = decltype(sizeof(typename T::first) + sizeof(typename T::missing) + sizeof(typename T::after));
template<class T> concept HasAfter = requires { typename AfterFail<T>; };
static_assert(ByAlias<Empty>::v == 0);
static_assert(ByDefault<Empty>::v == 0);
static_assert(!HasAfter<Empty>);
";
    for compat in [19, 22] {
        with_keys_in_compat(src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            assert!(refs.spec_misses().is_empty());

            // Failed alias `En<false, void>` is linked as child of `ByAlias<Empty, void>`.
            let mut saw_en = false;
            let mut saw_by_alias = false;
            let mut saw_w = false;
            let mut saw_by_default = false;
            let mut saw_after_fail = false;
            for (id, key) in refs.subst_keys() {
                assert_eq!(key.unaccounted(), Some(0), "key {id:?} ({:?})", key.kind);
                let line = line_col(sm, ast.decls.get(key.template).loc()).0;
                match (key.kind, key.outcome, line) {
                    (SubstKind::Alias, SubstOutcome::Failed, 4) => {
                        saw_en = true;
                        let [row] = refs.subst_rows(id) else { panic!("one unresolved row") };
                        assert_ne!(row.flags & REF_UNRESOLVED, 0);
                        let fail = refs.subst_fail(id).unwrap();
                        assert_eq!(fail.entry, Some(row.entry));
                        assert_eq!(fail.child, SubstFail::NO_CHILD);
                    }
                    (SubstKind::PartialMatch, SubstOutcome::Failed, 7) => {
                        saw_by_alias = true;
                        let fail = refs.subst_fail(id).unwrap();
                        assert_eq!(fail.reason, FailReason::CHILD);
                        assert_eq!(fail.entry, None);
                        assert_ne!(fail.child, SubstFail::NO_CHILD);
                        let child = refs.subst_delegations(id)[usize::from(fail.child)];
                        assert_eq!(child.kind, SubstKind::Alias);
                        assert!(refs.is_delegation_linked(ast, child));
                    }
                    (SubstKind::DefaultArg, SubstOutcome::Failed, 8) => {
                        saw_w = true;
                        let [row] = refs.subst_rows(id) else { panic!("one unresolved row") };
                        assert_ne!(row.flags & REF_UNRESOLVED, 0);
                        assert_eq!(row.naming_class, Some(decl_at(ast, sm, (5, 8))));
                        let fail = refs.subst_fail(id).unwrap();
                        assert_eq!(fail.entry, Some(row.entry));
                        assert_eq!(fail.child, SubstFail::NO_CHILD);
                    }
                    (SubstKind::PartialMatch, SubstOutcome::Failed, 10) => {
                        saw_by_default = true;
                        let fail = refs.subst_fail(id).unwrap();
                        assert_eq!(fail.reason, FailReason::CHILD);
                        assert_ne!(fail.child, SubstFail::NO_CHILD);
                        let child = refs.subst_delegations(id)[usize::from(fail.child)];
                        assert_eq!(child.kind, SubstKind::DefaultArg);
                        assert!(refs.is_delegation_linked(ast, child));
                    }
                    (SubstKind::Alias, SubstOutcome::Failed, 11) => {
                        saw_after_fail = true;
                        assert_eq!(refs.subst_rows(id).len(), 2);
                        assert_eq!(refs.subst_after_failure(id).len(), 1);
                    }
                    _ => {}
                }
            }
            assert!(
                saw_en && saw_by_alias && saw_w && saw_by_default && saw_after_fail,
                "missing expected failed keys: en={saw_en} by_alias={saw_by_alias} w={saw_w} by_default={saw_by_default} after={saw_after_fail}"
            );
        });
    }
}

#[test]
fn failed_partial_member_rows_keep_the_search_class() {
    use kiln_ast::written_refs::{REF_UNRESOLVED, SubstKind, SubstOutcome};

    let src = r"
template<class...> using Void = void;
struct X { void f(int); void f(char*); };
template<class T, class = void> constexpr bool has_member = false;
template<class T> constexpr bool has_member<T, Void<decltype(T{}.member)>> = true;
template<class T, class = void> constexpr bool call_matches = false;
template<class T> constexpr bool call_matches<T, Void<decltype(T{}.f(1, 2))>> = true;
static_assert(!has_member<X>);
static_assert(!call_matches<X>);
";
    for compat in [19, 22] {
        with_keys_in_compat(src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let keys: Vec<_> =
                refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::PartialMatch).collect();
            assert_eq!(keys.len(), 2);
            for (id, key) in keys {
                assert_eq!(key.outcome, SubstOutcome::Failed);
                assert_eq!(key.unaccounted(), Some(0));
                let [row] = refs.subst_rows(id) else { panic!("one negative lookup per match") };
                assert_ne!(row.flags & REF_UNRESOLVED, 0);
                assert_eq!(row.naming_class, Some(decl_at(ast, sm, (3, 8))));
                assert_eq!(refs.subst_fail(id).unwrap().entry, Some(row.entry));
            }
            assert!(refs.spec_misses().is_empty());
        });
    }
}

#[test]
fn dependent_initializer_misses_are_reachable_from_callers() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let pattern = include_str!(
        "../../../tests/conformance/written_refs/Inputs/constraint-dependent-initializer.h"
    );
    for compat in [19, 22] {
        for (prefix, outcome) in
            [("", SubstOutcome::Unsatisfied), ("#define PROOF\n", SubstOutcome::Substituted)]
        {
            with_keys_in_compat(&format!("{prefix}{pattern}"), compat, |ast, _| {
                let refs = &ast.written_refs;
                let mut checked = 0;
                for (id, key) in
                    refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Satisfaction)
                {
                    let Some(name) = ast.decls.get(key.template).name().as_ident() else {
                        continue;
                    };
                    if !matches!(ast.symbols().as_str(name), "D" | "DT" | "T1" | "FT") {
                        continue;
                    }
                    let [edge] = refs.subst_delegations(id) else {
                        panic!("expected one constraint delegation for {name:?}");
                    };
                    let target = refs.subst_delegation_key(*edge).expect("constraint key");
                    assert!(refs.is_delegation_linked(ast, *edge));
                    assert_eq!(key.unaccounted(), Some(0));
                    assert_eq!(refs.subst_key(target).outcome, outcome);
                    assert_eq!(refs.subst_key(target).unaccounted(), Some(1));
                    assert_eq!(refs.subst_rows(target).len(), 1);
                    assert_eq!(refs.subst_misses(target), 1);
                    checked += 1;
                }
                assert_eq!(checked, 4);
            });
        }
    }
}

#[test]
fn dependent_trait_misses_are_reachable_from_callers() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let source =
        include_str!("../../../tests/conformance/written_refs/Inputs/constraint-dependent-trait.h");
    for compat in [19, 22] {
        for (proof, outcome) in
            [("", SubstOutcome::Unsatisfied), ("#define PROOF\n", SubstOutcome::Substituted)]
        {
            for warm in ["", "#define WARM\n"] {
                with_keys_in_compat(&format!("{proof}{warm}{source}"), compat, |ast, _| {
                    let refs = &ast.written_refs;
                    let mut checked = 0;
                    let mut stable = 0;
                    let mut evaluated = 0;
                    for (id, key) in
                        refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Satisfaction)
                    {
                        let Some(name) = ast.decls.get(key.template).name().as_ident() else {
                            continue;
                        };
                        match ast.symbols().as_str(name) {
                            "Stable" | "Unevaluated" => {
                                assert_eq!(key.unaccounted(), Some(0));
                                assert_eq!(refs.subst_misses(id), 0);
                                stable += 1;
                            }
                            "Nested" | "TypeArg" => {
                                assert_eq!(key.outcome, outcome, "{name:?}");
                                assert_eq!(key.unaccounted(), Some(1), "{name:?}");
                                assert_eq!(refs.subst_misses(id), 1, "{name:?}");
                                evaluated += 1;
                            }
                            "E" | "I" | "F" | "B" => {
                                let [edge] = refs.subst_delegations(id) else {
                                    panic!("expected one constraint delegation for {name:?}");
                                };
                                let target =
                                    refs.subst_delegation_key(*edge).expect("constraint key");
                                assert!(refs.is_delegation_linked(ast, *edge));
                                assert_eq!(key.unaccounted(), Some(0));
                                assert_eq!(refs.subst_key(target).outcome, outcome, "{name:?}");
                                assert_eq!(
                                    refs.subst_key(target).unaccounted(),
                                    Some(1),
                                    "{name:?}"
                                );
                                let bindings = refs
                                    .subst_rows(target)
                                    .iter()
                                    .filter(|row| row.entity.is_some())
                                    .count();
                                assert_eq!(bindings, 1, "{name:?}");
                                assert_eq!(refs.subst_misses(target), 1, "{name:?}");
                                checked += 1;
                            }
                            _ => {}
                        }
                    }
                    assert_eq!(checked, 4);
                    assert_eq!(stable, 2);
                    assert_eq!(evaluated, 2);
                });
            }
        }
    }
}

#[test]
fn accepted_dependent_values_keep_partial_and_default_misses() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let source = include_str!(
        "../../../tests/conformance/written_refs/Inputs/constraint-accepted-dependent-values.h"
    );
    for compat in [19, 22] {
        for proof in ["", "#define PROOF\n"] {
            for warm in ["", "#define WARM\n"] {
                with_keys_in_compat(&format!("{proof}{warm}{source}"), compat, |ast, _| {
                    let refs = &ast.written_refs;
                    let accepted = !proof.is_empty();
                    let outcome = if accepted {
                        SubstOutcome::Substituted
                    } else {
                        SubstOutcome::Unsatisfied
                    };
                    let mut accepted_matches = 0;
                    let mut dependent_defaults = 0;
                    let mut caller_checks = 0;
                    for (id, key) in refs.subst_keys() {
                        let Some(name) = ast.decls.get(key.template).name().as_ident() else {
                            continue;
                        };
                        match (key.kind, ast.symbols().as_str(name)) {
                            (
                                SubstKind::PartialMatch,
                                "P" | "Member" | "TypeSource" | "ValueSource",
                            ) if key.outcome == SubstOutcome::Substituted => {
                                assert!(accepted);
                                assert_eq!(key.unaccounted(), Some(1));
                                assert_eq!(refs.subst_misses(id), 1);
                                assert_eq!(refs.subst_rows(id).len(), 1);
                                accepted_matches += 1;
                            }
                            (SubstKind::DefaultArg, "Direct") => {
                                assert_eq!(key.unaccounted(), Some(1));
                                assert_eq!(refs.subst_misses(id), 1);
                                dependent_defaults += 1;
                            }
                            (
                                SubstKind::Satisfaction,
                                "Partial" | "DeducedDefault" | "EvaluatedDefault" | "MemberPartial"
                                | "TypeFromPartial" | "ValueFromPartial",
                            ) => {
                                assert_eq!(key.outcome, outcome, "{name:?}");
                                if accepted {
                                    assert_eq!(key.unaccounted(), Some(1), "{name:?}");
                                    assert_eq!(refs.subst_misses(id), 1, "{name:?}");
                                }
                                caller_checks += 1;
                            }
                            (SubstKind::Satisfaction, "ClassDefault") => {
                                assert_eq!(key.outcome, outcome);
                                assert_eq!(key.unaccounted(), Some(0));
                                let [edge] = refs.subst_delegations(id) else {
                                    panic!("the class default needs a delegation");
                                };
                                assert!(refs.is_delegation_linked(ast, *edge));
                                let default =
                                    refs.subst_delegation_key(*edge).expect("default key");
                                assert_eq!(refs.subst_misses(default), 1);
                                caller_checks += 1;
                            }
                            (SubstKind::Satisfaction, "Explicit" | "Stable" | "StableMember") => {
                                assert_eq!(key.outcome, SubstOutcome::Substituted);
                                assert_eq!(key.unaccounted(), Some(0), "{name:?}");
                                assert_eq!(refs.subst_misses(id), 0, "{name:?}");
                                caller_checks += 1;
                            }
                            _ => {}
                        }
                    }
                    assert_eq!(accepted_matches, 4 * usize::from(accepted));
                    assert_eq!(dependent_defaults, 1);
                    assert_eq!(caller_checks, 10);
                });
            }
        }
    }
}

#[test]
fn dependent_construction_misses_are_reachable_from_callers() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let source = include_str!(
        "../../../tests/conformance/written_refs/Inputs/constraint-dependent-construction.h"
    );
    for compat in [19, 22] {
        for (proof, outcome) in
            [("", SubstOutcome::Unsatisfied), ("#define PROOF\n", SubstOutcome::Substituted)]
        {
            for warm in ["", "#define WARM\n"] {
                with_keys_in_compat(&format!("{proof}{warm}{source}"), compat, |ast, _| {
                    let refs = &ast.written_refs;
                    let mut checked = 0;
                    let mut stable = 0;
                    for (id, key) in
                        refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Satisfaction)
                    {
                        let Some(name) = ast.decls.get(key.template).name().as_ident() else {
                            continue;
                        };
                        let name = ast.symbols().as_str(name);
                        let misses = match name {
                            "StableInit" | "UnevaluatedInit" => {
                                assert_eq!(key.unaccounted(), Some(0), "{name}");
                                assert_eq!(refs.subst_misses(id), 0, "{name}");
                                stable += 1;
                                continue;
                            }
                            "Nest" => 2,
                            "Init" | "Body" | "Aggr" | "Dmi" | "Closure" => 1,
                            _ => continue,
                        };
                        let [edge] = refs.subst_delegations(id) else {
                            panic!("expected one constraint delegation for {name}");
                        };
                        let target = refs.subst_delegation_key(*edge).expect("constraint key");
                        assert!(refs.is_delegation_linked(ast, *edge));
                        assert_eq!(key.unaccounted(), Some(0), "{name}");
                        assert_eq!(refs.subst_key(target).outcome, outcome, "{name}");
                        assert_eq!(refs.subst_key(target).unaccounted(), Some(misses), "{name}");
                        assert_eq!(refs.subst_misses(target), misses, "{name}");
                        checked += 1;
                    }
                    assert_eq!(checked, 6);
                    assert_eq!(stable, 2);
                });
            }
        }
    }
}

#[test]
fn implicit_subobject_initializers_count_once_on_the_constructing_constraint() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let source = include_str!(
        "../../../tests/conformance/written_refs/Inputs/constraint-implicit-subobject.h"
    );
    for compat in [19, 22] {
        for (proof, outcome) in
            [("", SubstOutcome::Unsatisfied), ("#define PROOF\n", SubstOutcome::Substituted)]
        {
            for warm in ["", "#define WARM\n"] {
                with_keys_in_compat(&format!("{proof}{warm}{source}"), compat, |ast, _| {
                    let refs = &ast.written_refs;
                    let mut checked = 0;
                    let mut stable = 0;
                    for (id, key) in
                        refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Satisfaction)
                    {
                        let Some(name) = ast.decls.get(key.template).name().as_ident() else {
                            continue;
                        };
                        let name = ast.symbols().as_str(name);
                        match name {
                            "Stable" | "Unevaluated" => {
                                assert_eq!(key.unaccounted(), Some(0), "{name}");
                                assert_eq!(refs.subst_misses(id), 0, "{name}");
                                stable += 1;
                            }
                            "F" | "G" | "H" | "J" => {
                                let [edge] = refs.subst_delegations(id) else {
                                    panic!("expected one constraint delegation for {name}");
                                };
                                let target =
                                    refs.subst_delegation_key(*edge).expect("constraint key");
                                assert!(refs.is_delegation_linked(ast, *edge));
                                assert_eq!(key.unaccounted(), Some(0), "{name}");
                                assert_eq!(refs.subst_key(target).outcome, outcome, "{name}");
                                assert_eq!(refs.subst_key(target).unaccounted(), Some(1), "{name}");
                                assert_eq!(refs.subst_misses(target), 1, "{name}");
                                checked += 1;
                            }
                            _ => {}
                        }
                    }
                    assert_eq!(checked, 4);
                    assert_eq!(stable, 2);
                });
            }
        }
    }
}

#[test]
fn subobject_construction_paths_count_one_miss_each() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    // [class.base.init], [temp.constr.atomic]. Each PROOF world changes
    // ADL and therefore the value of the constructed subobject.
    let source =
        include_str!("../../../tests/conformance/written_refs/Inputs/constraint-subobject-paths.h");
    let affected = [
        "UserProvided",
        "UserChain",
        "DirectBase",
        "NestedBase",
        "Parens",
        "Braces",
        "AnonymousMember",
        "ChildInitializer",
        "ChildBody",
        "TwoSources",
    ];
    for compat in [19, 22] {
        for (proof, outcome) in
            [("", SubstOutcome::Unsatisfied), ("#define PROOF\n", SubstOutcome::Substituted)]
        {
            with_keys_in_compat(&format!("{proof}{source}"), compat, |ast, _| {
                let refs = &ast.written_refs;
                let mut seen = std::collections::BTreeSet::new();
                for (id, key) in
                    refs.subst_keys().filter(|(_, key)| key.kind == SubstKind::Satisfaction)
                {
                    let Some(name) = ast.decls.get(key.template).name().as_ident() else {
                        continue;
                    };
                    let name = ast.symbols().as_str(name);
                    let (misses, outcome) = if affected.contains(&name) {
                        (1, outcome)
                    } else if matches!(name, "Stable" | "Unevaluated") {
                        (0, SubstOutcome::Substituted)
                    } else {
                        continue;
                    };
                    assert_eq!(refs.subst_misses(id), misses, "{name} at compat {compat}");
                    assert_eq!(key.unaccounted(), Some(misses), "{name} at compat {compat}");
                    assert_eq!(key.outcome, outcome, "{name} at compat {compat}");
                    assert!(seen.insert(name), "duplicate key for {name} at compat {compat}");
                }
                assert_eq!(seen.len(), affected.len() + 2, "keys at compat {compat}");
            });
        }
    }
}

#[test]
fn variable_template_initializers_link_their_concept_accounts() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let source = include_str!(
        "../../../tests/conformance/written_refs/Inputs/constraint-variable-template-initializer.h"
    );
    for compat in [19, 22] {
        for (proof, outcome) in
            [("", SubstOutcome::Unsatisfied), ("#define PROOF\n", SubstOutcome::Substituted)]
        {
            for warm in ["", "#define WARM\n"] {
                with_keys_in_compat(&format!("{proof}{warm}{source}"), compat, |ast, _| {
                    let refs = &ast.written_refs;
                    let mut linked = 0;
                    let mut fallback = 0;
                    let mut unaffected = 0;
                    for (id, key) in
                        refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Satisfaction)
                    {
                        let Some(name) = ast.decls.get(key.template).name().as_ident() else {
                            continue;
                        };
                        match ast.symbols().as_str(name) {
                            "K" | "Warm" => {
                                let [edge] = refs.subst_delegations(id) else {
                                    panic!("expected one initializer delegation for {name:?}");
                                };
                                let target =
                                    refs.subst_delegation_key(*edge).expect("initializer key");
                                let concept = ast
                                    .decls
                                    .get(refs.subst_key(target).template)
                                    .name()
                                    .as_ident()
                                    .unwrap();
                                assert_eq!(ast.symbols().as_str(concept), "HasBar");
                                assert_eq!(key.outcome, outcome);
                                assert_eq!(refs.subst_key(target).outcome, outcome);
                                assert_eq!(key.unaccounted(), Some(0));
                                assert!(refs.subst_rows(id).is_empty());
                                assert_eq!(refs.subst_rows(target).len(), 1);
                                assert!(refs.is_delegation_linked(ast, *edge));
                                linked += 1;
                            }
                            "Projected" => {
                                assert_eq!(key.outcome, outcome);
                                assert_eq!(key.unaccounted(), Some(1));
                                assert_eq!(refs.subst_misses(id), 1);
                                assert!(refs.subst_delegations(id).is_empty());
                                fallback += 1;
                            }
                            "ExplicitValue" | "Fixed" | "Unevaluated" => {
                                assert_eq!(key.unaccounted(), Some(0));
                                assert!(refs.subst_delegations(id).is_empty());
                                unaffected += 1;
                            }
                            _ => {}
                        }
                    }
                    assert_eq!((linked, fallback, unaffected), (3, 1, 3));
                });
            }
        }
    }
}

#[test]
fn variable_template_initializer_accounts_cover_forwarding_and_misses() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let source = include_str!(
        "../../../tests/conformance/written_refs/Inputs/constraint-variable-template-initializer-forms.h"
    );
    for compat in [19, 22] {
        for (proof, outcome) in
            [("", SubstOutcome::Unsatisfied), ("#define PROOF\n", SubstOutcome::Substituted)]
        {
            for warm in ["", "#define WARM\n"] {
                with_keys_in_compat(&format!("{proof}{warm}{source}"), compat, |ast, _| {
                    let refs = &ast.written_refs;
                    let mut linked = 0;
                    let mut missed = 0;
                    let mut pure = 0;
                    for (id, key) in
                        refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Satisfaction)
                    {
                        let Some(name) = ast.decls.get(key.template).name().as_ident() else {
                            continue;
                        };
                        let name = ast.symbols().as_str(name);
                        match name {
                            "Linked" | "FromTrait" => {
                                let [edge] = refs.subst_delegations(id) else {
                                    panic!("expected one initializer delegation for {name}");
                                };
                                let target =
                                    refs.subst_delegation_key(*edge).expect("initializer key");
                                let target = refs.subst_key(target);
                                let concept =
                                    ast.decls.get(target.template).name().as_ident().unwrap();
                                assert_eq!(ast.symbols().as_str(concept), "HasBar");
                                assert_eq!(target.outcome, outcome, "{name}");
                                assert_eq!(key.outcome, outcome, "{name}");
                                assert_eq!(key.unaccounted(), Some(0), "{name}");
                                assert!(refs.is_delegation_linked(ast, *edge));
                                linked += 1;
                            }
                            "Call" | "AnotherCall" | "Combine" | "ProjectedClass"
                            | "ProjectedVar" | "ProjectedDefault" | "ReadIsB" | "ReqIsB"
                            | "ProjectedPure" | "Impure" | "Unrelated" | "LocalDestructible" => {
                                assert_eq!(key.unaccounted(), Some(1), "{name}");
                                assert_eq!(refs.subst_misses(id), 1, "{name}");
                                if name == "LocalDestructible"
                                    && key.outcome == SubstOutcome::Unsatisfied
                                {
                                    let [edge] = refs.subst_delegations(id) else {
                                        panic!("failed partial edge")
                                    };
                                    let child = refs.subst_delegation_key(*edge).unwrap();
                                    assert_eq!(refs.subst_key(child).kind, SubstKind::PartialMatch);
                                    assert_eq!(refs.subst_key(child).outcome, SubstOutcome::Failed);
                                } else {
                                    assert!(refs.subst_delegations(id).is_empty(), "{name}");
                                }
                                missed += 1;
                            }
                            "Pure" => {
                                assert_eq!(key.unaccounted(), Some(0));
                                assert!(refs.subst_delegations(id).is_empty());
                                pure += 1;
                            }
                            _ => {}
                        }
                    }
                    assert_eq!((linked, missed, pure), (2, 13, 1));
                });
            }
        }
    }
}

#[test]
fn primary_trait_initializer_with_a_partial_specialization_counts_a_miss() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    // [temp.constr.atomic], [temp.spec.partial.match]. An ADL candidate
    // changes which initializer supplies the result (vt30b).
    let source = r"
namespace N { struct X {}; }
template<class T> concept HasBar = requires(T t) { bar(t); };
template<class T> constexpr bool flag = __is_union(T);
template<class T> requires HasBar<T> constexpr bool flag<T> = true;
template<class T> requires (flag<T>) int f(T);
long f(...);
#ifdef PROOF
namespace N { void bar(X); }
static_assert(__is_same(decltype(f(N::X{})), int));
#else
static_assert(__is_same(decltype(f(N::X{})), long));
#endif
";
    for compat in [19, 22] {
        for (proof, outcome) in
            [("", SubstOutcome::Unsatisfied), ("#define PROOF\n", SubstOutcome::Substituted)]
        {
            with_keys_in_compat(&format!("{proof}{source}"), compat, |ast, _| {
                let refs = &ast.written_refs;
                let (id, key) = refs
                    .subst_keys()
                    .find(|(_, k)| {
                        k.kind == SubstKind::Satisfaction
                            && ast
                                .decls
                                .get(k.template)
                                .name()
                                .as_ident()
                                .is_some_and(|name| ast.symbols().as_str(name) == "f")
                    })
                    .expect("f has a Satisfaction key");
                assert_eq!(key.outcome, outcome);
                if outcome == SubstOutcome::Unsatisfied {
                    assert_eq!(refs.subst_misses(id), 1);
                    assert_eq!(key.unaccounted(), Some(1));
                    let [edge] = refs.subst_delegations(id) else { panic!("flag partial edge") };
                    let child = refs.subst_delegation_key(*edge).unwrap();
                    assert_eq!(refs.subst_key(child).kind, SubstKind::PartialMatch);
                    assert_eq!(refs.subst_key(child).outcome, SubstOutcome::Failed);
                }
            });
        }
    }
}

#[test]
fn rejected_deductions_charge_the_key_that_used_the_result() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let src =
        include_str!("../../../tests/conformance/written_refs/rejected-deduction-account.cpp");
    for compat in [19, 22] {
        for (proof, warm) in [(false, false), (false, true), (true, false), (true, true)] {
            let proof_flag = if proof { "#define PROOF 1\n" } else { "" };
            let warm_flag = if warm { "#define WARM 1\n" } else { "" };
            let source = format!("{proof_flag}{warm_flag}{src}");
            with_keys_in_compat(&source, compat, |ast, _sm| {
                let refs = &ast.written_refs;
                let name = |d| ast.symbols().as_str(ast.decls.get(d).name().as_ident().unwrap());
                assert!(refs.spec_misses().is_empty());
                for (owner, child_kind, child_name) in [
                    ("ViaOverload", Some(SubstKind::Deduction), Some("pick")),
                    ("ViaNames", Some(SubstKind::PartialMatch), Some("Names")),
                    ("ViaMismatch", Some(SubstKind::PartialMatch), Some("Pointers")),
                    ("ViaCachedMismatch", Some(SubstKind::PartialMatch), Some("Pointers")),
                    ("ViaValue", Some(SubstKind::PartialMatch), Some("matched_value")),
                    ("ViaCachedValue", Some(SubstKind::PartialMatch), Some("matched_value")),
                    ("ViaConstraint", Some(SubstKind::PartialMatch), Some("Constraints")),
                    ("Constraints", None, None),
                ] {
                    let (id, key) = refs
                        .subst_keys()
                        .find(|(_, k)| {
                            k.kind == SubstKind::Satisfaction && name(k.template) == owner
                        })
                        .unwrap_or_else(|| panic!("no Satisfaction key for {owner}"));
                    assert_eq!(key.unaccounted(), Some(0), "{owner}");
                    assert_eq!(refs.subst_misses(id), 0, "{owner}");
                    if !proof {
                        assert_eq!(key.outcome, SubstOutcome::Unsatisfied, "{owner}");
                        if owner == "Constraints" {
                            assert!(refs.subst_rows(id).iter().any(|row| row.entity.is_none()));
                        }
                        if let (Some(kind), Some(child_name)) = (child_kind, child_name) {
                            let edge = refs
                                .subst_delegations(id)
                                .iter()
                                .find(|edge| edge.kind == kind && name(edge.template) == child_name)
                                .expect("caller delegates to the rejected attempt");
                            let failed = refs.subst_delegation_key(*edge).expect("linked attempt");
                            assert_eq!(refs.subst_key(failed).outcome, SubstOutcome::Failed);
                            assert_eq!(refs.subst_key(failed).unaccounted(), Some(0));
                        }
                    }
                }
            });
        }
    }
}

#[test]
fn cached_partial_selection_reuses_failed_key_from_an_earlier_declaration() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};
    with_keys(
        "\
struct X {};
template<class...> using Empty = void;
template<class T, class = void> struct P { static constexpr bool value = false; };
template<class T> struct P<T, Empty<typename T::missing>>;
inline constexpr bool warm = P<X>::value;
template<class T> struct P<T, Empty<typename T::missing>> { static constexpr bool value = true; };
template<class T> concept After = P<T>::value;
static_assert(!After<X>);
",
        |ast, _| {
            let refs = &ast.written_refs;
            let (id, key) =
                refs.subst_keys().find(|(_, k)| k.kind == SubstKind::Satisfaction).unwrap();
            assert!(refs.spec_misses().is_empty());
            assert_eq!(refs.subst_misses(id), 0);
            assert_eq!(key.unaccounted(), Some(0));
            let [edge] = refs.subst_delegations(id) else { panic!("one failed match edge") };
            let failed = refs.subst_delegation_key(*edge).expect("linked attempt");
            assert_eq!(refs.subst_key(failed).outcome, SubstOutcome::Failed);
            assert_eq!(refs.subst_key(failed).unaccounted(), Some(0));
        },
    );
}

/// [temp.alias]/2, WP-4482. The keyed root keeps the alias's own
/// decltype expression and resolves it with canonical arguments.
#[test]
fn alias_key_root_uses_canonical_arguments_and_keeps_pattern_sugar() {
    use kiln_ast::types::{PrintOptions, TypeView, print_type};
    use kiln_ast::written_refs::SubstKind;

    for compat in [19, 22] {
        for arguments in ["R<Sugar> spelled; R<int> plain;", "R<int> plain; R<Sugar> spelled;"] {
            let src = format!(
                "typedef int Sugar; int f(int*); \
                 template<class T> using R = T (*)(decltype(f(static_cast<T*>(nullptr)))); {arguments}"
            );
            with_keys_in_compat(&src, compat, |ast, _sm| {
                let refs = &ast.written_refs;
                let mut aliases = refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Alias);
                let (id, key) = aliases.next().expect("one Alias key");
                assert!(aliases.next().is_none());
                assert_eq!(key.unaccounted(), Some(0));
                let ty_string = |ty| print_type(&ast.types, ast, ty, PrintOptions::default());
                let replacement = |ty: kiln_ast::QualType| {
                    let TypeView::Pointer(inner) = ast.types.view(ty.ty()) else {
                        panic!("a function pointer: {}", ty_string(ty));
                    };
                    let raw_function = ast.types.desugar_top(inner);
                    let proto = ast.types.proto_of(raw_function.ty()).expect("the prototype");
                    let TypeView::SubstTemplateTypeParm { replacement, .. } =
                        ast.types.view(proto.ret().ty())
                    else {
                        panic!("a substituted return type: {}", ty_string(ty));
                    };
                    replacement
                };
                let [slot] = refs.subst_root(id) else { panic!("one Alias root slot") };
                let root = slot.as_type().expect("a Type root");
                let spelling = ty_string(root);
                assert!(spelling.contains("decltype"), "the pattern's decltype: {spelling}");
                assert!(spelling.contains("int"), "compat={compat} {arguments}: {spelling}");
                assert_eq!(
                    replacement(root),
                    kiln_ast::QualType::unqual(kiln_ast::TypeId::INT),
                    "canonical root argument: compat={compat} {arguments}"
                );

                let spelled = ast
                    .decls
                    .ids()
                    .find(|&d| {
                        ast.decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|name| ast.symbols().as_str(name) == "spelled")
                    })
                    .expect("declared variable");
                let use_ty = ast.decls.get(spelled).ty().unwrap();
                let TypeView::TemplateSpecialization { underlying: Some(underlying), .. } =
                    ast.types.view(use_ty.ty())
                else {
                    panic!("ordinary alias type: {}", ty_string(use_ty));
                };
                assert!(ty_string(use_ty).contains("Sugar"), "the written template argument");
                assert_eq!(
                    matches!(
                        ast.types.view(replacement(underlying).ty()),
                        TypeView::Typedef { .. }
                    ),
                    compat >= 22,
                    "ordinary alias argument: compat={compat} {arguments}"
                );
            });
        }
    }
}

/// [temp.mem], [temp.alias]/2. The alias uses the lookup from its exact
/// enclosing specialization, with the typedef's resolved naming class.
#[test]
fn member_alias_key_keeps_outer_lookup_routes() {
    use kiln_ast::written_refs::{QualLink, Route, RouteKind, SubstKind};

    let src =
        include_str!("../../../tests/conformance/written_refs/member-alias-dependent-typedef.cpp");
    for compat in [19, 22] {
        for (proof, target) in [("", "Fallback"), ("#define PROOF\n", "Traits")] {
            with_keys_in_compat(&format!("{proof}{src}"), compat, |ast, sm| {
                let refs = &ast.written_refs;
                let name = |d| ast.decls.get(d).name().as_ident().map(|n| ast.symbols().as_str(n));
                let keys = refs.subst_keys().filter(|&(_, k)| k.kind == SubstKind::Alias);
                let mut count = 0;
                for (id, key) in keys {
                    let [row] = refs.subst_rows(id) else { panic!("one member lookup per key") };
                    assert_eq!(key.unaccounted(), Some(0));
                    assert_eq!(refs.subst_misses(id), 0);
                    let occurrence = refs.get(row.entry);
                    assert_eq!(sm.span_text(occurrence.range), Some("pointer"));
                    let alias_class = name(ast.decls.get(key.template).ctx().unwrap()).unwrap();
                    match (alias_class, occurrence.qualifier.link()) {
                        ("FromDecltype", QualLink::Specifier) => {}
                        (_, QualLink::Entry(qualifier)) => {
                            let written = match alias_class {
                                "Direct" => "A",
                                "FromTemplate" => "Base",
                                "Node" | "Chained" | "FromBase" => "AT",
                                class => panic!("unexpected alias class {class}"),
                            };
                            assert_eq!(name(refs.get(qualifier).entity.unwrap()), Some(written));
                        }
                        (_, link) => panic!("unexpected qualifier {link:?} for {alias_class}"),
                    }
                    let class = row.naming_class.unwrap();
                    let entity = row.entity.unwrap();
                    let owner = name(ast.decls.get(entity).ctx().unwrap());
                    match name(class) {
                        Some("Other") => assert_eq!(owner, Some("Other")),
                        Some("Base" | "Traits") => assert_eq!(owner, Some(target)),
                        class => panic!("unexpected naming class {class:?}"),
                    }
                    assert!(refs.subst_routes_complete(row));
                    assert_eq!(
                        refs.subst_routes(row),
                        &[Route { kind: RouteKind::Member { class }, found: entity }]
                    );
                    count += 1;
                }
                assert_eq!(count, 10);
            });
        }
    }
}

/// [temp.mem], [temp.alias]/2, [enum.udecl] (WP-4765). Member alias keys
/// reading direct enumerators (`E::V`) through an enclosing template parameter
/// complete with `unaccounted=0` and no member route, while class-member,
/// inherited, virtual-diamond, dependent-base, `using enum`, and `using`-decl
/// enumerators require and record complete `RouteKind::Member` routes.
#[test]
fn member_alias_key_enclosing_enumerators_and_using_routes() {
    use kiln_ast::written_refs::{Route, RouteKind, SubstKind};

    const SRC: &str = "\
template<class, int> struct P {};
enum class ScopedE { V = 2 };
enum UnscopedE { V = 3 };
struct ClsUnscoped { enum { V = 4 }; };
struct ClsScoped { enum class EC { V = 5 }; };
struct AliasHolder { using E = ScopedE; };
struct Base { enum { V = 6 }; };
struct Derived : Base {};
struct VBase { enum { V = 7 }; };
struct L : virtual VBase {};
struct R : virtual VBase {};
struct Diamond : L, R {};
struct UseEnum { using enum ScopedE; };
struct UseDecl { using ScopedE::V; };
struct SelfUsingEnum { enum class EC { V = 8 }; using enum EC; };
struct BaseUE { using enum ScopedE; };
struct DerUE : BaseUE {};
struct DerUsingBase : Base { using Base::V; };
template<class B> struct DepDer : B {};
template<class B> struct DepUsingDecl : B { using B::V; };

template<class T> struct O { template<class U> using AliasV = P<U, (int)T::V>; };
template<class T> struct OScoped { template<class U> using AliasECV = P<U, (int)T::EC::V>; };
template<class T> struct OAlias { template<class U> using AliasEV = P<U, (int)T::E::V>; };

O<ScopedE>::AliasV<int> a1;
O<UnscopedE>::AliasV<int> a2;
O<ClsUnscoped>::AliasV<int> a3;
OScoped<ClsScoped>::AliasECV<int> a4;
OAlias<AliasHolder>::AliasEV<int> a5;
O<Derived>::AliasV<int> a6;
O<Diamond>::AliasV<int> a7;
O<UseEnum>::AliasV<int> a8;
O<UseDecl>::AliasV<int> a9;
O<SelfUsingEnum>::AliasV<int> a10;
O<DerUE>::AliasV<int> a11;
O<DerUsingBase>::AliasV<int> a12;
O<DepDer<Base>>::AliasV<int> a13;
O<DepDer<UseEnum>>::AliasV<int> a14;
O<DepUsingDecl<Base>>::AliasV<int> a15;
O<DepUsingDecl<UseEnum>>::AliasV<int> a16;
";
    for compat in [19, 22] {
        with_keys_in_compat(SRC, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let name = |d| ast.decls.get(d).name().as_ident().map(|n| ast.symbols().as_str(n));
            let tok = |r: &kiln_ast::written_refs::SubstRef| sm.span_text(refs.get(r.entry).range);
            let (mut nested, mut member, mut shadow, mut direct) = (0, 0, 0, 0);
            for (id, key) in refs.subst_keys().filter(|&(_, k)| k.kind == SubstKind::Alias) {
                assert_eq!((key.unaccounted(), refs.subst_misses(id)), (Some(0), 0));
                let alias = name(key.template).unwrap();
                let rows = refs.subst_rows(id);
                if matches!(alias, "AliasECV" | "AliasEV") {
                    assert_eq!(rows.len(), 2, "{alias}");
                    let want = if alias == "AliasECV" { "EC" } else { "E" };
                    let outer = rows.iter().find(|r| tok(r) == Some(want)).unwrap();
                    let inner = rows.iter().find(|r| tok(r) == Some("V")).unwrap();
                    assert!(refs.subst_routes_complete(outer), "{alias}");
                    assert!(matches!(
                        refs.subst_routes(outer),
                        [Route { kind: RouteKind::Member { .. }, .. }]
                    ));
                    assert_eq!((inner.naming_class, inner.found), (None, None));
                    nested += 1;
                } else {
                    let [row] = rows else { panic!("expected 1 row for {alias}") };
                    assert_eq!(tok(row), Some("V"));
                    if let Some(class) = row.naming_class {
                        let found = row.found.unwrap_or_else(|| row.entity.unwrap());
                        assert!(refs.subst_routes_complete(row), "class={:?}", name(class));
                        assert_eq!(
                            refs.subst_routes(row),
                            &[Route { kind: RouteKind::Member { class }, found }]
                        );
                        member += 1;
                        shadow += usize::from(row.found.is_some());
                    } else {
                        assert_eq!(row.found, None);
                        assert_eq!(refs.subst_routes(row), &[]);
                        direct += 1;
                    }
                }
            }
            assert_eq!((nested, member, shadow, direct), (2, 12, 8, 2));
        });
    }
}

/// [temp.mem], [temp.alias]/2, [over.built] (WP-4765). Member alias keys
/// reading enclosing built-in operators, ADL operators, member operators, and
/// SFINAE failures after an enclosing scoped-enum lookup complete with
/// `unaccounted=0` and preserve ADL sets and routes.
#[test]
fn member_alias_key_enclosing_builtins_adl_and_sfinae() {
    use kiln_ast::written_refs::{Route, RouteKind, SPEC_BUILTIN, SubstKind};

    let src = "\
template<class, int> struct P {};
template<class...> using void_t = void;
enum class ScopedE { V = 2 };
namespace N {
  enum E { V = 3 };
  constexpr int operator+(E, E) { return 42; }
  enum Plain { W = 4 };
}
struct MemOp { constexpr int operator+(MemOp) const { return 11; } };
namespace AdlCls {
  struct S {};
  constexpr int operator+(S, S) { return 13; }
}
template<class T> struct OBuiltin {
  template<class U> using AliasOp = P<U, (int)(T(1) + T(2)) + (int)sizeof(U)>;
};
template<class T> struct OAdl {
  template<class U> using AliasAddV = P<U, (int)(T::V + T::V) + (int)sizeof(U)>;
};
template<class T> struct OPlain {
  template<class U> using AliasAddW = P<U, (int)(T::W + T::W) + (int)sizeof(U)>;
};
template<class T> struct OObj {
  template<class U> using AliasAddObj = P<U, (int)(T{} + T{}) + (int)sizeof(U)>;
};
template<class T> struct OFail {
  template<class U> using FailAfterEnum = P<typename U::missing, (int)T::V>;
};
template<class T, class U, class = void> struct Probe { static constexpr int ok = 0; };
template<class T, class U>
struct Probe<T, U, void_t<typename OFail<T>::template FailAfterEnum<U>>> {
  static constexpr int ok = 1;
};
struct Empty {};

OBuiltin<int>::AliasOp<char> b1;
OAdl<N::E>::AliasAddV<char> b2;
OPlain<N::Plain>::AliasAddW<char> b3;
OObj<MemOp>::AliasAddObj<char> b4;
OObj<AdlCls::S>::AliasAddObj<char> b5;
static_assert(Probe<ScopedE, Empty>::ok == 0);
";
    for compat in [19, 22] {
        with_keys_in_compat(src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let name = |d| ast.decls.get(d).name().as_ident().map(|n| ast.symbols().as_str(n));
            let mut seen = 0;
            for (id, key) in refs.subst_keys().filter(|&(_, k)| k.kind == SubstKind::Alias) {
                assert_eq!(key.unaccounted(), Some(0), "compat={compat}");
                assert_eq!(refs.subst_misses(id), 0, "compat={compat}");
                let rows = refs.subst_rows(id);
                match name(key.template).unwrap() {
                    "AliasOp" => {
                        assert_eq!(rows.len(), 1);
                        assert_ne!(rows[0].flags & SPEC_BUILTIN, 0);
                    }
                    "AliasAddV" => {
                        assert_eq!(rows.len(), 3);
                        let op = rows
                            .iter()
                            .find(|r| sm.span_text(refs.get(r.entry).range) == Some("+"))
                            .unwrap();
                        assert!(refs.subst_routes_complete(op));
                        assert!(matches!(
                            refs.subst_routes(op),
                            [Route { kind: RouteKind::AdlNamespace { .. }, .. }]
                        ));
                    }
                    "AliasAddW" => {
                        assert_eq!(rows.len(), 3);
                        let op = rows
                            .iter()
                            .find(|r| sm.span_text(refs.get(r.entry).range) == Some("+"))
                            .unwrap();
                        assert_ne!(op.flags & SPEC_BUILTIN, 0);
                        assert!(op.adl.is_some());
                    }
                    "AliasAddObj" => {
                        assert_eq!(rows.len(), 1);
                        assert!(refs.subst_routes_complete(&rows[0]));
                    }
                    "FailAfterEnum" => {
                        assert!(refs.subst_fail(id).is_some());
                        assert_eq!(rows.len(), 2);
                    }
                    other => panic!("unexpected alias key {other}"),
                }
                seen += 1;
            }
            assert_eq!(seen, 6);
        });
    }
}

/// [temp.mem], [namespace.udecl] (WP-4765, WP-4767). Unqualified lookups
/// resolved through a dependent `using`-declaration of an enclosing class
/// (`using T::V;`, `using T::x;`, `using typename T::T_mem;`, single and
/// overloaded `using T::fn;`, nested member classes, pack-expanded
/// `using Ts::V...;`, two-level re-exports, in-body instantiation, trial-before-
/// concrete cache order, out-of-line member definitions, and SFINAE failures
/// after resolving them) carry `naming_class == None` and `found == Some(shadow)`
/// (`DeclKind::UsingShadow`). Replaying them onto member `Alias` and
/// `DefaultArg` keys records a complete `RouteKind::Member { class }` route set
/// from the enclosing class specialization owning `shadow` to the visible
/// `UsingShadow`(s) found there, closing every key cleanly (`unaccounted=0`,
/// `subst_misses=0`).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers enumerator, var, type, single/overloaded fn, nested, pack, re-export, in-body, trial, out-of-line, and SFINAE using-decls"
)]
fn member_alias_and_default_unqualified_using_decl_records_member_routes() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{Route, RouteKind, SUBST_DEPENDENT, SubstKind, SubstOutcome};

    const SRC: &str = "\
struct Base {
  enum { V = 6 };
  static constexpr int x = 7;
  using T_mem = int;
  static constexpr int fn(int a) { return a + 1; }
};
struct BaseOver {
  static constexpr int fn2(int a) { return a + 1; }
  static constexpr int fn2(double) { return 9; }
};
enum class SE { V = 2 };
struct UseEnum { using enum SE; };
struct MidBase : Base {};
struct VirtBase : virtual Base {};
template<class, int> struct P {};
template<class, int> struct NoType {};
template<class...> using void_t = void;

template<class T> struct O : T {
  using T::V;
  template<class U> using I = P<U, (int)V>;
  template<class U, int N = (int)V + (int)sizeof(U)> struct D {};
  template<class U> using BadI = typename NoType<U, (int)V>::missing;
  template<class U, class W = typename NoType<U, (int)V>::missing> struct BadD {};
};
template<class T> struct O2 : T {
  using T::x;
  using typename T::T_mem;
  using T::fn;
  using T::V;
  template<class U> using Ix = P<U, x>;
  template<class U, int N = x + (int)sizeof(U)> struct Dx {};
  template<class U> using It = P<T_mem, (int)sizeof(U)>;
  template<class U, class W = P<T_mem, (int)sizeof(U)>> struct Dt {};
  template<class U> using Ifn = P<U, fn(1)>;
  template<class U, int N = fn(1) + (int)sizeof(U)> struct Dfn {};
  struct Inner {
    template<class U> using I2 = P<U, (int)V>;
    template<class U, int N = x + (int)sizeof(U)> struct D2 {};
    template<class U> using It2 = P<T_mem, (int)sizeof(U)>;
    template<class U, class W = P<T_mem, (int)sizeof(U)>> struct Dt2 {};
  };
};
template<class T> struct O3 : T {
  using T::fn2;
  template<class U> using Ifn2 = P<U, fn2(1)>;
  template<class U, int N = fn2(1) + (int)sizeof(U)> struct Dfn2 {};
};
template<class... Ts> struct PackO : Ts... {
  using Ts::V...;
  template<class U> using Ip = P<U, (int)V>;
  template<class U, int N = (int)V + (int)sizeof(U)> struct Dp {};
};
// Two-level re-export: L2 re-exports L1<T>::V.
template<class T> struct L1 : T { using T::V; };
template<class T> struct L2 : L1<T> {
  using L1<T>::V;
  template<class U> using Il2 = P<U, (int)V>;
  template<class U, int N = (int)V + (int)sizeof(U)> struct Dl2 {};
};
// Member alias and default used inside the class body during instantiation.
template<class T> struct OInBody : T {
  using T::V;
  template<class U> using IBody = P<U, (int)V>;
  template<class U, int N = (int)V + (int)sizeof(U)> struct DBody {};
  IBody<int> m_alias;
  DBody<int> m_def;
};
// SFINAE / concept trial before concrete use (cache-order check).
template<class T> struct OTrial : T {
  using T::V;
  template<class U> using ITrial = P<U, (int)V>;
  template<class U, int N = (int)V + (int)sizeof(U)> struct DTrial {};
};
// Out-of-line member class template definition.
template<class T> struct OOutOfLine : T {
  using T::V;
  template<class U, int N = (int)V + (int)sizeof(U)> struct DOut;
};
template<class T>
template<class U, int N>
struct OOutOfLine<T>::DOut {
  static constexpr int value = N;
};

O<Base>::I<int> a;
O<UseEnum>::I<int> b;
O<Base>::D<int> c;
O<UseEnum>::D<int> d;
O2<MidBase>::Ix<int> e;
O2<MidBase>::Dx<int> f;
O2<MidBase>::It<int> g;
O2<MidBase>::Dt<int> h;
O2<VirtBase>::Ifn<int> i;
O2<VirtBase>::Dfn<int> j;
O2<MidBase>::Inner::I2<int> k;
O2<MidBase>::Inner::D2<int> l;
O2<MidBase>::Inner::It2<int> m;
O2<MidBase>::Inner::Dt2<int> n;
O3<BaseOver>::Ifn2<int> o3_a;
O3<BaseOver>::Dfn2<int> o3_b;
PackO<Base>::Ip<int> o;
PackO<Base>::Dp<int> p;
L2<Base>::Il2<int> l2_a;
L2<Base>::Dl2<int> l2_b;
OInBody<Base> in_body;
template<class T> concept HasTrial = requires {
  typename OTrial<T>::template ITrial<int>;
  typename OTrial<T>::template DTrial<int>;
};
static_assert(HasTrial<Base>);
OTrial<Base>::ITrial<int> after_trial_a;
OTrial<Base>::DTrial<int> after_trial_d;
static_assert(OOutOfLine<Base>::DOut<int>::value == 10);

template<class T> concept BadAliasProbe = requires { typename O<T>::template BadI<int>; };
template<class T> concept BadDefaultProbe = requires { typename O<T>::template BadD<int>; };
static_assert(!BadAliasProbe<Base>);
static_assert(!BadDefaultProbe<Base>);
";
    // Verify KILN_VERIFY_WRITTEN_REFS=1 parity on the entire fixture.
    let _ = parse_written_refs_keys_parity("wp4767-member-using-routes.cpp", SRC);

    for compat in [19, 22] {
        with_keys_in_compat(SRC, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let name = |d| ast.decls.get(d).name().as_ident().map(|n| ast.symbols().as_str(n));
            let mut completed_aliases = 0;
            let mut completed_defaults = 0;
            let mut def_time_defaults = 0;
            let mut failed_aliases = 0;
            let mut failed_defaults = 0;
            for (id, key) in refs.subst_keys() {
                if !matches!(key.kind, SubstKind::Alias | SubstKind::DefaultArg) {
                    continue;
                }
                let tmpl_name = name(key.template).unwrap_or("");
                assert_eq!(key.unaccounted(), Some(0), "{tmpl_name} compat={compat}");
                assert_eq!(refs.subst_misses(id), 0, "{tmpl_name} compat={compat}");
                let using_row = refs
                    .subst_rows(id)
                    .iter()
                    .find(|r| {
                        matches!(
                            sm.span_text(refs.get(r.entry).range),
                            Some("V" | "x" | "T_mem" | "fn" | "fn2")
                        )
                    })
                    .unwrap_or_else(|| {
                        panic!("expected using-decl row on {tmpl_name} compat={compat}")
                    });
                // Definition-time key for `DBody<int> m_def;` inside uninstantiated `OInBody<T>`.
                if using_row.flags & SUBST_DEPENDENT != 0 {
                    assert_eq!(key.kind, SubstKind::DefaultArg, "{tmpl_name} compat={compat}");
                    assert_eq!(tmpl_name, "DBody", "compat={compat}");
                    def_time_defaults += 1;
                    continue;
                }
                match (key.kind, key.outcome) {
                    (SubstKind::Alias, SubstOutcome::Substituted) => completed_aliases += 1,
                    (SubstKind::DefaultArg, SubstOutcome::Substituted) => completed_defaults += 1,
                    (SubstKind::Alias, SubstOutcome::Failed) => failed_aliases += 1,
                    (SubstKind::DefaultArg, SubstOutcome::Failed) => failed_defaults += 1,
                    other => panic!("unexpected key outcome {other:?} for {tmpl_name}"),
                }
                assert_eq!(using_row.naming_class, None, "{tmpl_name} compat={compat}");
                let shadow = using_row
                    .found
                    .unwrap_or_else(|| panic!("expected using-shadow found on {tmpl_name}"));
                assert_eq!(ast.decls.get(shadow).kind(), DeclKind::UsingShadow, "{tmpl_name}");
                let owner_class = ast.first(ast.decls.get(shadow).ctx().expect("shadow ctx"));
                // For nested Inner members, the member route must start at O2<MidBase>, not Inner.
                if matches!(tmpl_name, "I2" | "D2" | "It2" | "Dt2") {
                    assert_eq!(name(owner_class), Some("O2"), "{tmpl_name} compat={compat}");
                }
                // For two-level re-export L2, the member route must start at L2<Base>.
                if matches!(tmpl_name, "Il2" | "Dl2") {
                    assert_eq!(name(owner_class), Some("L2"), "{tmpl_name} compat={compat}");
                }
                assert!(
                    refs.subst_routes_complete(using_row),
                    "expected complete member route on {tmpl_name} compat={compat}"
                );
                let routes = refs.subst_routes(using_row);
                let expected_route =
                    Route { kind: RouteKind::Member { class: owner_class }, found: shadow };
                if matches!(tmpl_name, "Ifn2" | "Dfn2") {
                    // Overloaded `using T::fn2;` lists both overloaded UsingShadows in O3<BaseOver>.
                    assert_eq!(routes.len(), 2, "{tmpl_name} compat={compat}");
                    assert!(
                        routes.iter().all(|r| {
                            r.kind == RouteKind::Member { class: owner_class }
                                && ast.decls.get(r.found).kind() == DeclKind::UsingShadow
                        }),
                        "{tmpl_name} routes={routes:?} compat={compat}"
                    );
                    assert!(
                        routes.contains(&expected_route),
                        "{tmpl_name} missing selected shadow route compat={compat}"
                    );
                } else {
                    assert_eq!(routes, &[expected_route], "{tmpl_name} compat={compat}");
                }
            }
            assert_eq!(
                (
                    completed_aliases,
                    completed_defaults,
                    def_time_defaults,
                    failed_aliases,
                    failed_defaults,
                ),
                (12, 13, 1, 1, 1),
                "compat={compat}"
            );
        });
    }
}

/// [basic.lookup.qual], [temp.mem] (WP-4767 F2). The direct-enumerator
/// no-route exemption in `replay_member_enclosing_rows` applies ONLY to
/// qualified enumeration-member lookups (`how == Qualified`, non-`None`
/// qualifier); an unqualified enumerator binding with `naming_class == None`
/// and `found == None` must NOT be exempted and fails closed with a
/// key-scoped miss. [temp.dep.general]/4 (WP-4773): the unqualified `V`
/// inside nested `O<Base>::N<OtherE>` now binds the enclosing class's
/// `using T::V;` (the `UsingShadow` in `O<Base>`), not `OtherE::V`, so both
/// keys complete through the enclosing member route (`unaccounted=0`, no
/// miss) instead of failing closed.
#[test]
fn member_alias_and_default_unqualified_enclosing_using_enumerator_completes() {
    use kiln_ast::written_refs::{RefLookup, SubstKind};

    const SRC: &str = "\
template<class, int> struct P {};
struct Base { enum { V = 6 }; };
struct OtherE { enum { V = 9 }; };
template<class T> struct O : T {
  using T::V;
  template<class X> struct N : X {
    template<class U> using I = P<U, (int)V>;
    template<class U, int M = (int)V + (int)sizeof(U)> struct D {};
  };
};
O<Base>::N<OtherE>::I<int> x;
O<Base>::N<OtherE>::D<int> y;
";
    let _ = parse_written_refs_keys_parity("wp4767-unqual-enum-fail-closed.cpp", SRC);

    for compat in [19, 22] {
        with_keys_in_compat(SRC, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let (mut aliases, mut defaults) = (0, 0);
            for (id, key) in refs.subst_keys() {
                match key.kind {
                    SubstKind::Alias => aliases += 1,
                    SubstKind::DefaultArg => defaults += 1,
                    other => panic!("unexpected key kind {other:?}"),
                }
                let [row] = refs.subst_rows(id) else {
                    panic!("expected 1 row on {:?} compat={compat}", key.kind)
                };
                assert_eq!(sm.span_text(refs.get(row.entry).range), Some("V"));
                assert_eq!(row.how, RefLookup::Unqualified, "compat={compat}");
                assert_eq!(row.naming_class, None, "compat={compat}");
                let found = row.found.expect("binds the enclosing using-declaration");
                assert_eq!(
                    ast.decls.get(found).kind(),
                    kiln_ast::decl::DeclKind::UsingShadow,
                    "compat={compat}"
                );
                assert_eq!(key.unaccounted(), Some(0), "compat={compat}");
                assert_eq!(refs.subst_misses(id), 0, "compat={compat}");
            }
            assert_eq!((aliases, defaults), (1, 1), "compat={compat}");
        });
    }
}

/// [temp.mem], [temp.alias]/2. Looking up one binding on each distinct
/// enclosing specialization takes linear work in the number of aliases.
#[test]
fn member_alias_outer_lookup_scales_with_specializations() {
    use std::fmt::Write as _;

    let cost = |n| {
        let mut src = String::from(
            "template<int> struct Arg { using pointer = char *; };\n\
             template<class A> struct Node {\n\
                 template<class T> using Pointer = typename A::pointer;\n\
                 Pointer<int> value;\n\
             };\n",
        );
        for i in 0..n {
            writeln!(src, "Node<Arg<{i}>> node{i};").unwrap();
        }
        let before = kiln_ast::expr::search_steps();
        with_keys_in_compat(&src, 22, |ast, _| {
            let refs = &ast.written_refs;
            let mut count = 0;
            for (id, key) in refs.subst_keys() {
                if key.kind == kiln_ast::written_refs::SubstKind::Alias {
                    assert_eq!(key.unaccounted(), Some(0));
                    assert_eq!(refs.subst_rows(id).len(), 1);
                    count += 1;
                }
            }
            assert_eq!(count, n);
        });
        before.zip(kiln_ast::expr::search_steps()).map(|(before, after)| after - before)
    };
    if let (Some(small), Some(large)) = (cost(64), cost(256)) {
        assert!(small > 0);
        assert!(large <= 5 * small, "4× the specializations grew from {small} to {large} steps");
    }
}

/// Concrete aliases first reached during function constraint substitution
/// record their own lookups, including in a dependent function context.
#[test]
fn aliases_first_reached_in_function_constraints_account_for_calls() {
    use kiln_ast::written_refs::{RootTag, SpecUnkeyedKind, SubstKind};

    let src = r"
struct Base {};
template<class T> T mk();
namespace a {
  struct Head : Base {}; struct Suffix : Base {};
  struct Explicit : Base {}; struct Lambda : Base {};
  int f(Base);
}
namespace b { struct Head : Base {}; long long f(Base); }
template<class T> using R = decltype(f(mk<T>()));
template<class T> requires (sizeof(R<T>) == 4) constexpr int head(T) { return 1; }
template<class T> constexpr int suffix(T) requires (sizeof(R<T>) == 4) { return 1; }
template<class T> requires (sizeof(R<T>) == 4) constexpr int explicit_args() { return 1; }
constexpr auto lambda = []<class T>(T) requires (sizeof(R<T>) == 4) { return 1; };
static_assert(head(a::Head{}) == 1);
static_assert(suffix(a::Suffix{}) == 1);
static_assert(explicit_args<a::Explicit>() == 1);
static_assert(lambda(a::Lambda{}) == 1);
";
    let (ast, _, dump) = parse_written_refs_keys_parity("alias-in-function-constraints.cpp", src);
    let refs = &ast.written_refs;
    let keys: Vec<_> = refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Alias).collect();
    assert_eq!(keys.len(), 4, "{dump}");
    for (id, key) in keys {
        assert_eq!(key.unaccounted(), Some(0), "{dump}");
        assert_eq!(refs.subst_rows(id).len(), 2, "{dump}");
        assert_eq!(refs.subst_root(id)[0].tag, RootTag::Type, "{dump}");
    }
    assert!(refs.specs().all(|(_, row)| !row.was_unkeyed(SpecUnkeyedKind::Alias)), "{dump}");
}

/// WP-4245 D1a, D7 & WP-4432: end-to-end API check for `subst_region`,
/// `subst_delegations` (explicit alias delegation linked to a committed
/// `SubstKind::Alias` key + `linked-trivial` `void_t`), `subst_outer_bound`
/// (explicit `(entry, enclosing_spec)` record for member partials), and
/// `SubstKey::unaccounted()`.
#[test]
fn subst_account_regions_delegations_and_outer_bound_api() {
    use kiln_ast::written_refs::{RegionPart, RootTag, SubstKind};
    let src = "\
template <class...> using void_t = void;\n\
template <class T> using A1 = typename T::X;\n\
struct S1 { using X = int; using Y = long; };\n\
struct S2 { using X = short; using Y = char; };\n\
template <class U> struct Outer {\n\
  template <class T, class = void> struct PP { static constexpr int v = 0; };\n\
  template <class T> struct PP<T, void_t<typename U::X, typename T::Y>> {\n\
    static constexpr int v = 1;\n\
  };\n\
};\n\
template <class T, class = int> struct PA { static constexpr int v = 0; };\n\
template <class T> struct PA<T, A1<T>> { static constexpr int v = 1; };\n\
static_assert(Outer<S1>::PP<S2>::v == 1);\n\
static_assert(PA<S1>::v == 1);\n";
    with_keys(src, |ast, _sm| {
        let wr = &ast.written_refs;
        assert_eq!(wr.subst_key_len(), 3);
        let mut saw_member = false;
        let mut saw_partial_alias = false;
        let mut saw_alias_key = false;
        for (id, k) in wr.subst_keys() {
            let ob = wr.subst_outer_bound(id);
            let delegs = wr.subst_delegations(id);
            let region: Vec<_> = wr.subst_region(ast, id).collect();
            if k.kind == SubstKind::Alias {
                saw_alias_key = true;
                assert_eq!(k.unaccounted(), Some(0));
                assert_eq!(region.len(), 1);
                assert_eq!(region[0].1, RegionPart::AliasType);
                assert_eq!(wr.subst_rows(id).len(), 1);
                let root = wr.subst_root(id);
                assert_eq!(root.len(), 1);
                assert_eq!(root[0].tag, RootTag::Type);
                continue;
            }
            assert_eq!(k.kind, SubstKind::PartialMatch);
            if ob.is_empty() {
                saw_partial_alias = true;
                assert_eq!(k.unaccounted(), Some(0));
                assert!(region.is_empty());
                // D1a + WP-4432: explicit delegation record naming `A1<S1>`,
                // non-trivial and linked to its committed `SubstKind::Alias` key.
                assert_eq!(delegs.len(), 1);
                assert_eq!(delegs[0].kind, SubstKind::Alias);
                assert!(!wr.is_delegation_trivial(ast, delegs[0]));
                assert!(wr.is_delegation_linked(ast, delegs[0]));
                assert!(
                    wr.subst_key_of(SubstKind::Alias, delegs[0].template, delegs[0].args, 0)
                        .is_some()
                );
            } else {
                saw_member = true;
                assert_eq!(k.unaccounted(), Some(0));
                assert_eq!(region.len(), 2);
                assert!(region.iter().all(|&(_, p, _)| p == RegionPart::Args));
                assert_eq!(ob.len(), 1);
                // D7: `ob[0].spec` names the enclosing `Outer<S1>` specialization
                // and has a live `specs()` row for `ob[0].entry`.
                assert!(
                    wr.specs().any(|(_, r)| r.entry == ob[0].entry && r.spec == ob[0].spec),
                    "outer_bound spec must join to specs() by DeclId"
                );
                // `void_t` delegation is persisted and linked-trivial.
                assert_eq!(delegs.len(), 1);
                assert_eq!(delegs[0].kind, SubstKind::Alias);
                assert!(wr.is_delegation_trivial(ast, delegs[0]));
            }
        }
        assert!(saw_member && saw_partial_alias && saw_alias_key);
    });
}

/// [temp.param]/12 and [temp.arg.general]/9: an inherited default
/// has the same key as its written default, including function delegations.
#[test]
fn inherited_default_keys_name_the_parameter_that_wrote_the_default() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{SpecUnkeyedKind, SubstKind};

    let source =
        include_str!("../../../tests/conformance/written_refs/default-argument-redeclarations.cpp");
    for compat in [19, 22] {
        with_keys_in_compat(source, compat, |ast, _| {
            let refs = &ast.written_refs;
            let mut counts = std::collections::BTreeMap::new();
            for (_, key) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::DefaultArg) {
                let param = key.parameter().expect("default parameter");
                assert!(ast.templates.defaults.get(param).is_some(), "{key:?}");
                assert_eq!(key.unaccounted(), Some(0), "{key:?}");
                let name = ast.decls.get(key.template).name().as_ident().expect("template name");
                *counts.entry(name.as_str(ast.symbols())).or_insert(0) += 1;
            }
            assert_eq!(
                counts,
                [
                    ("Box", 6),
                    ("Impl", 1),
                    ("Late", 1),
                    ("Member", 1),
                    ("Select", 1),
                    ("variable", 1),
                ]
                .into()
            );

            for (_, row) in
                refs.specs().filter(|(_, row)| row.was_unkeyed(SpecUnkeyedKind::DefaultArg))
            {
                let kind = ast.decls.get(row.spec).kind();
                assert!(
                    !matches!(
                        kind,
                        DeclKind::ClassTemplate
                            | DeclKind::VarTemplate
                            | DeclKind::TypeAliasTemplate
                    ),
                    "{row:?}"
                );
            }

            // Function deduction can keep the default under the ordinary
            // specialization. Both callers still bind that same entity.
            let calls: Vec<_> = refs
                .subst_keys()
                .filter(|(_, key)| key.kind == SubstKind::Satisfaction)
                .filter_map(|(id, key)| {
                    let name = ast.decls.get(key.template).name().as_ident()?;
                    if !matches!(name.as_str(ast.symbols()), "FunctionBefore" | "FunctionAfter") {
                        return None;
                    }
                    assert_eq!(key.unaccounted(), Some(0));
                    let [row] = refs.subst_rows(id) else { panic!("expected one call binding") };
                    Some(ast.first(row.entity.expect("function specialization")))
                })
                .collect();
            let [before, after] = calls.as_slice() else { panic!("expected both calls") };
            assert_eq!(before, after);
        });
    }
}

/// Parses `src` with the table and the substitution keys on (the source
/// compiles) and hands the AST and the source manager to `check`.
fn with_keys(src: &str, check: impl FnOnce(&kiln_ast::Ast, &SourceManager)) {
    with_keys_in_compat(src, ParseOptions::default().clang_compat, check);
}

fn with_keys_in_compat(
    src: &str,
    clang_compat: u32,
    check: impl FnOnce(&kiln_ast::Ast, &SourceManager),
) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let diag = DiagOptions { clang_compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &diag, MemorySink::new());
    let opts = ParseOptions {
        written_refs: true,
        written_ref_keys: true,
        clang_compat,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source compiles");
    check(&tu.ast, &sm);
}

/// The declaration whose location is `at` (`line:col`) and that is no
/// class's injected name.
fn decl_at(ast: &kiln_ast::Ast, sm: &SourceManager, at: (u32, u32)) -> kiln_ast::DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            let lc = sm.line_col(sm.spelling_loc(ast.decls.get(d).loc()));
            lc.is_some_and(|lc| (lc.line, lc.col) == at)
        })
        .unwrap_or_else(|| panic!("no declaration at {at:?}"))
}

/// What a root slot's arguments or type reach (spec/ast.md §18.14.10):
/// expressions through alias template-ids, `decltype` and type sugar.
fn root_exprs(
    ast: &kiln_ast::Ast,
    slot: kiln_ast::written_refs::RootSlot,
) -> Vec<kiln_ast::ExprId> {
    use kiln_ast::types::{ArgView, TypeView};
    let mut types: Vec<_> = slot.as_type().into_iter().collect();
    let mut exprs = Vec::new();
    let mut lists: Vec<_> = slot.as_args().into_iter().collect();
    assert!(!types.is_empty() || !lists.is_empty(), "an argument list or type");
    let mut out = Vec::new();
    while !(lists.is_empty() && types.is_empty() && exprs.is_empty()) {
        if let Some(l) = lists.pop() {
            for a in ast.types.args(l) {
                match a.view() {
                    ArgView::Type(q) => types.push(q),
                    ArgView::Expr { expr, .. } => exprs.push(expr),
                    ArgView::Pack(l) => lists.push(l),
                    _ => {}
                }
            }
        } else if let Some(q) = types.pop() {
            match ast.types.view(q.ty()) {
                TypeView::TemplateSpecialization { args, .. } => lists.push(args),
                TypeView::Decltype { expr, .. } => exprs.push(expr),
                TypeView::Typedef { underlying, .. } | TypeView::Using { underlying, .. } => {
                    types.push(underlying);
                }
                TypeView::Elaborated { named, .. } => types.push(named),
                TypeView::Paren(t)
                | TypeView::Pointer(t)
                | TypeView::LValueRef(t)
                | TypeView::RValueRef(t) => types.push(t),
                _ => {}
            }
        } else if let Some(e) = exprs.pop() {
            out.push(e);
            exprs.extend(ast.exprs.children(e, &ast.lists));
        }
    }
    out
}

/// The declarations the root slot reaches: referenced (a callee, an
/// operator function) and constructed (a constructor).
fn root_decls(
    ast: &kiln_ast::Ast,
    slot: kiln_ast::written_refs::RootSlot,
) -> Vec<kiln_ast::DeclId> {
    use kiln_ast::expr::ExprKind as K;
    root_exprs(ast, slot)
        .into_iter()
        .filter_map(|e| match ast.exprs.get(e).kind() {
            K::DeclRefExpr | K::MemberExpr => Some(ast.exprs.decl(e)),
            K::CXXConstructExpr | K::CXXTemporaryObjectExpr => Some(ast.exprs.constructor(e)),
            _ => None,
        })
        .collect()
}

/// No unresolved lookup and no dependent node among what `slot` reaches
/// (§18.14.10: names and calls in a root are resolved).
fn assert_root_resolved(ast: &kiln_ast::Ast, slot: kiln_ast::written_refs::RootSlot) {
    use kiln_ast::expr::ExprKind as K;
    for e in root_exprs(ast, slot) {
        let k = ast.exprs.get(e).kind();
        assert!(
            !matches!(
                k,
                K::UnresolvedLookupExpr
                    | K::UnresolvedMemberExpr
                    | K::DependentScopeDeclRefExpr
                    | K::CXXDependentScopeMemberExpr
                    | K::CXXUnresolvedConstructExpr
            ),
            "an unresolved node in a root: {k:?}"
        );
    }
}

/// WP-4246 ([temp.spec.partial.match]/2): the type slots preserve the bound
/// declarations in a substituted NTTP type, in order after written arguments.
#[test]
fn partial_match_roots_reach_substituted_nttp_types() {
    use kiln_ast::written_refs::{
        RootTag::{Args, Failed, NotReached, Type},
        SubstKind,
    };

    let src = include_str!("../../../tests/conformance/written_refs/subst-partial-root-nttp.cpp");
    with_keys(src, |ast, sm| {
        let refs = &ast.written_refs;
        let a = decl_at(ast, sm, (7, 33));
        let b = decl_at(ast, sm, (8, 35));
        let expected = [
            (vec![Args, Args, Type], vec![a]),
            (vec![Args, Args, Type], vec![b]),
            (vec![NotReached, NotReached, Failed], vec![]),
            (vec![Args, Args, Args, Args, NotReached, Type, NotReached], vec![a]),
            (vec![Args, Args, Type, Type], vec![a, b]),
            (vec![Args, Args, NotReached], vec![]),
        ];
        let roots: Vec<_> = refs
            .subst_keys()
            .filter(|(_, key)| key.kind == SubstKind::PartialMatch)
            .map(|(id, _)| refs.subst_root(id))
            .collect();
        assert_eq!(roots.len(), expected.len());
        for (root, (tags, targets)) in roots.into_iter().zip(expected) {
            assert_eq!(root.iter().map(|s| s.tag).collect::<Vec<_>>(), tags);
            let types = root.iter().copied().filter(|s| s.tag == Type);
            let reached: Vec<_> = types
                .flat_map(|s| {
                    assert_root_resolved(ast, s);
                    root_decls(ast, s)
                })
                .collect();
            assert_eq!(reached, targets);
        }
    });
}

const PARTIAL_ADL: &str = "namespace n { struct S {}; void swap(S &, S &); struct U {}; }\n\
                           template <class...> using void_t = void;\n\
                           template <class T> T &ref();\n\
                           template <class T, class = void> struct can_swap { static const bool value = false; };\n\
                           template <class T> struct can_swap<T, void_t<decltype(swap(ref<T>(), ref<T>()))>> { static const bool value = true; };\n\
                           bool s = can_swap<n::S>::value;\n\
                           bool u = can_swap<n::U>::value;\n";

/// Substitution keys, stage 1 (spec/ast.md §18.14.1, §18.14.10): a
/// partial specialization match through the API. `n::swap` is named by
/// one keyed row, the `swap` of the partial's arguments; its key is the
/// partial specialization of `can_swap` matched by `<n::S, void>`, with
/// the deduced `<n::S>`; the rows are in source order of the names; the
/// root has one slot per written argument, and walking slot 1 (the alias
/// template-id, its written argument, the `decltype`, its operand)
/// reaches the call of `n::swap`, every name resolved. `can_swap<n::U>`
/// has a failed key with the incompatible lookup and a failed root slot.
/// The uses in the other order give the same.
#[test]
fn partial_match_keys_through_the_api() {
    use kiln_ast::written_refs::{RootTag, SubstOutcome};

    let swapped = PARTIAL_ADL.replace(
        "bool s = can_swap<n::S>::value;\nbool u = can_swap<n::U>::value;\n",
        "bool u = can_swap<n::U>::value;\nbool s = can_swap<n::S>::value;\n",
    );
    assert_ne!(swapped, PARTIAL_ADL);
    for src in [PARTIAL_ADL, &swapped] {
        with_keys(src, |ast, sm| {
            let t = &ast.written_refs;
            let swap = decl_at(ast, sm, (1, 33));
            let named: Vec<_> = t
                .subst_rows_naming(swap)
                .filter(|(k, _)| t.subst_key(*k).outcome == SubstOutcome::Substituted)
                .collect();
            let [(key, row)] = named[..] else { panic!("one row naming n::swap: {named:?}") };
            assert_eq!(line_col(sm, t.get(row.entry).range.lo), (5, 55));
            let k = t.subst_key(key);
            assert_eq!(k.kind, kiln_ast::written_refs::SubstKind::PartialMatch);
            let (_, info) = ast.partial_spec_info(k.template).expect("a partial specialization");
            assert_eq!(line_col(sm, ast.decls.get(info.template).loc()), (4, 41));
            let name = |q: kiln_ast::QualType| {
                use kiln_ast::types::{PrintOptions, print_type};
                print_type(&ast.types, ast, q, PrintOptions::SUGARED)
            };
            let args: Vec<String> = ast
                .types
                .args(k.args)
                .iter()
                .map(|a| match a.view() {
                    kiln_ast::types::ArgView::Type(q) => name(q),
                    v => format!("{v:?}"),
                })
                .collect();
            assert_eq!(args, ["S", "void"]);
            let first = match ast.types.args(k.args)[0].view() {
                kiln_ast::types::ArgView::Type(q) => ast.types.view(q.ty()),
                v => panic!("a type: {v:?}"),
            };
            let s = decl_at(ast, sm, (1, 22));
            assert!(matches!(first, kiln_ast::types::TypeView::Record(d) if d == s), "{first:?}");
            let deduced = k.deduced().expect("the deduced arguments");
            assert_eq!(ast.types.args(deduced).len(), 1);
            // Rows in the order the substitution reached the names
            // (§18.14.4): the two `ref`s, then `swap`, resolved once its
            // arguments are.
            let cols: Vec<(u32, u32)> =
                t.subst_rows(key).iter().map(|r| line_col(sm, t.get(r.entry).range.lo)).collect();
            assert_eq!(cols, [(5, 60), (5, 70), (5, 55)]);
            // The root: one slot per written argument.
            let root = t.subst_root(key);
            assert_eq!(root.len(), 2);
            assert!(root_decls(ast, root[1]).contains(&swap), "slot 1 reaches n::swap");
            for &slot in root {
                assert_root_resolved(ast, slot);
            }
            assert_eq!(t.subst_key_len(), 2);
            let (failed, attempt) = t
                .subst_keys()
                .find(|(_, k)| k.outcome == SubstOutcome::Failed)
                .expect("failed can_swap<n::U>");
            assert_eq!(attempt.unaccounted(), Some(0));
            assert_eq!(t.subst_root(failed)[1].tag, RootTag::Failed);
            assert!(t.subst_fail(failed).is_some());
        });
    }
}

/// §18.13, §18.14.10: an operator and a constructor no written name
/// selects are reached from the root: `a::operator<<` from the operator
/// call, `K::K(int)` from the construction.
#[test]
fn partial_match_roots_reach_operators_and_constructors() {
    let oper = "namespace a { struct X {}; int operator<<(X, X); }\n\
                template <class...> using void_t = void;\n\
                template <class T> T val();\n\
                template <class T, class = void> struct shl { static const int v = 0; };\n\
                template <class T> struct shl<T, void_t<decltype(val<T>() << val<T>())>> { static const int v = 1; };\n\
                int u = shl<a::X>::v;\n";
    with_keys(oper, |ast, sm| {
        let t = &ast.written_refs;
        let op = decl_at(ast, sm, (1, 32));
        let (key, _) = t.subst_keys().next().expect("a key");
        assert!(t.subst_rows_naming(op).any(|(k, _)| k == key), "the `<<` token's row");
        assert!(root_decls(ast, t.subst_root(key)[1]).contains(&op));
        assert_root_resolved(ast, t.subst_root(key)[1]);
    });
    let ctor = "struct K { K(int); };\n\
                template <class T, class = void> struct C {};\n\
                template <class T> struct C<T, decltype(void(T(1)))> {};\n\
                C<K> c;\n";
    with_keys(ctor, |ast, sm| {
        let t = &ast.written_refs;
        let k = decl_at(ast, sm, (1, 12));
        let (key, _) = t.subst_keys().next().expect("a key");
        assert!(t.subst_rows(key).is_empty());
        assert!(root_decls(ast, t.subst_root(key)[1]).contains(&k), "the constructor");
    });
}

/// §18.14.10: a match triggered inside a template definition with
/// concrete arguments (the body never instantiated) has a resolved root;
/// a generic lambda's closure type is a valid declaration reachable from
/// the root.
#[test]
fn partial_match_roots_in_templates_and_lambdas() {
    let in_template = "namespace n { struct S {}; void swap(S &, S &); }\n\
                       template <class T> T &ref();\n\
                       template <class T, class = void> struct can_swap { static const bool value = false; };\n\
                       template <class T> struct can_swap<T, decltype(swap(ref<T>(), ref<T>()))> { static const bool value = true; };\n\
                       template <class T> bool body(T) { return can_swap<n::S>::value; }\n";
    with_keys(in_template, |ast, sm| {
        let t = &ast.written_refs;
        let swap = decl_at(ast, sm, (1, 33));
        let (key, _) = t.subst_keys().next().expect("a key");
        assert!(t.subst_rows_naming(swap).any(|(k, r)| k == key && r.adl.is_some()));
        assert!(root_decls(ast, t.subst_root(key)[1]).contains(&swap));
        for &slot in t.subst_root(key) {
            assert_root_resolved(ast, slot);
        }
    });
    let lambda = "template <class T, class = void> struct G { static const int v = 0; };\n\
                  template <class T> struct G<T, decltype(void(T()), void([](auto x) { return x.f(T()); }))> { static const int v = 1; };\n\
                  struct H {};\n\
                  int g = G<H>::v;\n";
    with_keys(lambda, |ast, _| {
        use kiln_ast::expr::ExprKind as K;
        let t = &ast.written_refs;
        let (key, _) = t.subst_keys().next().expect("a key");
        let row = t.subst_rows(key)[0];
        assert!(row.flags & kiln_ast::written_refs::SUBST_DEPENDENT != 0);
        let lambdas: Vec<_> = root_exprs(ast, t.subst_root(key)[1])
            .into_iter()
            .filter(|&e| ast.exprs.get(e).kind() == K::LambdaExpr)
            .collect();
        let [l] = lambdas[..] else { panic!("one lambda: {lambdas:?}") };
        let closure = match ast.types.view(ast.exprs.get(l).ty().ty()) {
            kiln_ast::types::TypeView::Record(d) => d,
            v => panic!("a closure type: {v:?}"),
        };
        assert!(ast.closure_lambda(closure).is_some(), "a valid closure");
    });
}

const NAMING_CLASS_SRC: &str = concat!(
    "namespace n {\n",
    "template <class T> struct S { static int s(); using type = T; };\n",
    "}\n",
    "template <class B> struct Der : B {};\n",
    "struct FwdDer;\n",
    "struct FwdDer : n::S<int> {};\n",
    "template <class T> using A = decltype(T::s());\n",
    "template <class T> auto call() -> decltype(T::s());\n",
    "template <class T> using Ty = typename T::type;\n",
    "struct LeafBase { int g() const; int v; };\n",
    "struct LeafDer : LeafBase {};\n",
    "struct MidBase {\n",
    "  int f() const;\n",
    "  int f(int) const;\n",
    "  int x;\n",
    "  int operator+(int) const;\n",
    "  LeafDer a;\n",
    "  LeafDer b;\n",
    "};\n",
    "struct MidDer : MidBase {};\n",
    "struct SmartBase { MidBase *operator->() const; };\n",
    "struct SmartDer : SmartBase {};\n",
    "struct AllocBase { static void *operator new(decltype(sizeof(0))); };\n",
    "struct AllocDer : AllocBase {};\n",
    "namespace adl_ns { struct Tag {}; int operator-(Tag, int); void ping(Tag); }\n",
    "template <class T> int member_use(const T &t) {\n",
    "  return t.f() + t.f(1) + t.x + (t + 1) + t.a.g() + t.a.v;\n",
    "}\n",
    "template <class T> struct Host : T {\n",
    "  int run() const { return this->f() + this->x + this->b.g(); }\n",
    "};\n",
    "template <class T> int arrow_use(const T &p) { return p->x; }\n",
    "template <class T> T *alloc_use() { return new T; }\n",
    "template <class T> int non_member_use(T v) { ping(v); return v - 1; }\n",
    "template <class T> concept HasS = requires(const T &t) { T::s(); t.f(); };\n",
    "struct Both : n::S<int>, MidBase {};\n",
    "static_assert(HasS<Both>);\n",
    "template <class T, class = void> struct P { static const int v = 0; };\n",
    "template <class T> struct P<T, decltype(void(T::s()))> { static const int v = 1; };\n",
    "A<Der<n::S<int>>> a1 = 0;\n",
    "A<FwdDer> a2 = 0;\n",
    "A<n::S<int>> a3 = 0;\n",
    "Ty<Der<n::S<int>>> t1 = 0;\n",
    "int c1 = call<Der<n::S<int>>>();\n",
    "int c2 = call<n::S<int>>();\n",
    "int m1 = member_use(MidDer{});\n",
    "int m2 = member_use(MidBase{});\n",
    "int h1 = Host<MidDer>{}.run();\n",
    "int ar1 = arrow_use(SmartDer{});\n",
    "AllocDer *al1 = alloc_use<AllocDer>();\n",
    "int nm1 = non_member_use(adl_ns::Tag{});\n",
    "int p1 = P<Der<n::S<int>>>::v + P<n::S<int>>::v;\n",
);

/// spec/ast.md §18.9.1, §18.14.2 (WP-3695): `SpecRef::naming_class` and
/// `SubstRef::naming_class` carry the canonical lookup-context class for
/// resolved `Member` and `Qualified` class lookups (including when it equals
/// the entity's semantic parent class, where the dump omits `naming=`), keep
/// distinct lookup classes as distinct rows on alias templates, preserve
/// distinct naming classes across nested member chains, cover member/class
/// operators, and stay `None` for non-class, ADL, built-in and unresolved rows.
#[test]
fn spec_and_subst_rows_carry_naming_class() {
    with_keys(NAMING_CLASS_SRC, |ast, sm| {
        let t = &ast.written_refs;
        let cls_name = |d: kiln_ast::DeclId| -> String {
            use kiln_ast::types::TypeNames as _;
            let names = kiln_ast::diag_names::DiagNames::new(ast, Some(sm), 0).canonical_args();
            let mut s = String::new();
            names.write_decl_name(d, true, &mut s);
            if let Some((_, info)) = ast.spec_info(d) {
                names.write_spec_args(&names, d, info.print_args, &mut s);
            }
            s
        };
        let naming_of = |at: (u32, u32)| -> Vec<Option<String>> {
            let w = entry_at(t, sm, at);
            let mut v: Vec<Option<String>> =
                t.specs_of(w).map(|(_, r)| r.naming_class.map(cls_name)).collect();
            v.sort();
            v
        };
        // Forward-declared FwdDer: naming_class must be the canonical first decl (line 5).
        let fwd_first = ast.first(decl_at(ast, sm, (5, 8)));
        let a_entry = entry_at(t, sm, (7, 42));
        let a_rows: Vec<_> = t.specs_of(a_entry).map(|(_, r)| r.naming_class).collect();
        assert_eq!(a_rows.len(), 3, "distinct naming classes stay distinct rows on alias A");
        assert!(a_rows.contains(&Some(fwd_first)), "canonical first decl for FwdDer");
        assert_eq!(
            naming_of((7, 42)),
            vec![Some("Der<n::S<int>>".into()), Some("FwdDer".into()), Some("n::S<int>".into()),]
        );
        // Trailing decltype(T::s()) signature: both derived and direct carry naming_class.
        assert_eq!(
            naming_of((8, 47)),
            vec![Some("Der<n::S<int>>".into()), Some("n::S<int>".into())]
        );
        // Dependent typename T::type.
        assert_eq!(naming_of((9, 43)), vec![Some("Der<n::S<int>>".into())]);
        // Member calls, fields, operator+, and nested chains in member_use.
        let base_and_der = vec![Some("MidBase".into()), Some("MidDer".into())];
        assert_eq!(naming_of((27, 12)), base_and_der); // t.f()
        assert_eq!(naming_of((27, 20)), base_and_der); // t.f(1)
        assert_eq!(naming_of((27, 29)), base_and_der); // t.x
        assert_eq!(naming_of((27, 36)), base_and_der); // t + 1 (member operator+)
        assert_eq!(naming_of((27, 45)), base_and_der); // t.a (in t.a.g())
        assert_eq!(naming_of((27, 47)), vec![Some("LeafDer".into()), Some("LeafDer".into())]); // .g()
        assert_eq!(naming_of((27, 55)), base_and_der); // t.a (in t.a.v)
        assert_eq!(naming_of((27, 57)), vec![Some("LeafDer".into()), Some("LeafDer".into())]); // .v
        // Built-in `+` rows get None.
        assert_eq!(naming_of((27, 16)), vec![None, None]);
        // Implicit/explicit `this->` and nested chain `this->b.g()`.
        assert_eq!(naming_of((30, 34)), vec![Some("Host<MidDer>".into())]); // this->f()
        assert_eq!(naming_of((30, 46)), vec![Some("Host<MidDer>".into())]); // this->x
        assert_eq!(naming_of((30, 56)), vec![Some("Host<MidDer>".into())]); // this->b
        assert_eq!(naming_of((30, 58)), vec![Some("LeafDer".into())]); // .g()
        // Member operator-> and class-scope operator new.
        assert_eq!(naming_of((32, 56)), vec![Some("SmartDer".into())]); // ->
        assert_eq!(naming_of((32, 58)), vec![Some("MidBase".into())]); // x
        assert_eq!(naming_of((33, 44)), vec![Some("AllocDer".into())]); // new
        // Non-member ADL call and non-member ADL operator- get None.
        assert_eq!(naming_of((34, 46)), vec![None]); // ping(v)
        assert_eq!(naming_of((34, 64)), vec![None]); // v - 1
        // Concept requires-clause.
        assert_eq!(naming_of((35, 61)), vec![Some("Both".into())]); // T::s()
        assert_eq!(naming_of((35, 68)), vec![Some("Both".into())]); // t.f()
        // Keyed rows (`SubstRef::naming_class`) for partial specialization matches.
        let p_entry = entry_at(t, sm, (39, 49));
        let mut p_naming: Vec<Option<String>> =
            t.subst_rows_of(p_entry).map(|(_, r)| r.naming_class.map(cls_name)).collect();
        p_naming.sort();
        assert_eq!(p_naming, vec![Some("Der<n::S<int>>".into()), Some("n::S<int>".into())]);
    });
}

/// WP-3688: label uses (`goto`, `&&`, `asm goto`) record `RefRole::Label`
/// entries pointing to their `LabelDecl`, with no per-specialization/keyed
/// rows in templates, and `AstNames::decl_key` gives every label (including
/// multiple `__label__` declarations of the same name in one function) a
/// distinct, stable key.
#[test]
fn label_uses_and_decl_keys() {
    let src = "\
void g() { f: ; goto f; void *p = &&f; (void)p; }
void h(int x) { asm goto (\"\" : : \"r\"(x) : : out); out: ; }
void k() {
  { __label__ m; goto m; m: ; }
  { __label__ m; goto m; m: ; }
}
template <class T> void ft(T x) { l: ; void *p = &&l; (void)p; (void)x; }
void use_ft() { ft(1); ft(2.0); }
";
    with_keys(src, |ast, sm| {
        let t = &ast.written_refs;
        let names = kiln_ast::dump::AstNames::with_sources(ast, sm);
        let label_at =
            |at: (u32, u32)| -> (kiln_ast::written_refs::WrittenRefId, kiln_ast::DeclId) {
                let id = entry_at(t, sm, at);
                let r = t.get(id);
                assert_eq!(r.role, RefRole::Label, "at {at:?}");
                assert_eq!(r.how, kiln_ast::written_refs::RefLookup::Unqualified, "at {at:?}");
                (id, r.entity.expect("label entity"))
            };
        let (_, f1) = label_at((1, 22));
        let (_, f2) = label_at((1, 37));
        assert_eq!(f1, f2);
        assert_eq!(names.decl_key(f1), "g()::f");

        let (_, out) = label_at((2, 45));
        assert_eq!(names.decl_key(out), "h(int)::out");

        let (_, m1) = label_at((4, 23));
        let (_, m2) = label_at((5, 23));
        assert_ne!(m1, m2, "distinct __label__ decls");
        assert_eq!(names.decl_key(m1), "k()::m");
        assert_eq!(names.decl_key(m2), "k()::m#2");

        let (l_id, l_decl) = label_at((7, 52));
        assert_eq!(names.decl_key(l_decl), "ft(type-parameter-0-0)::l");
        assert_eq!(t.specs_of(l_id).count(), 0, "no SpecRef rows for pattern-local label");
        assert_eq!(t.subst_rows_of(l_id).count(), 0, "no SubstRef rows for pattern-local label");
    });
}

/// WP-3731: a member found through a member using-declaration records its
/// `UsingShadow` in `found` across every member-access form (non-template,
/// template `SpecRef`, and keyed `SubstRef`), while a direct base member
/// without a using-declaration records no `found`.
#[test]
fn member_using_shadow_records_found() {
    let src = "\
struct B { int m; int g(); int h(); union { int u; }; };
struct DD : B {
  using B::m;
  using B::g;
  using B::h;
  using B::u;
  int h(int);
  int f() {
    auto pm = &DD::m;
    int (DD::*ph0)() = &DD::h;
    int (DD::*ph1)(int) = &DD::h;
    return m + this->m + DD::m + g() + h() + h(1) + u + (this->*pm) + (this->*ph0)() + (this->*ph1)(1);
  }
};
struct Direct : B { int f() { return m + this->m + g(); } };
int out(DD d, DD *p, Direct c) { return d.m + p->m + d.DD::m + d.u + c.m; }
template <class T> struct TB { T m; int h(); };
template <class T> struct TD : TB<T> {
  using TB<T>::m;
  using TB<T>::h;
  int h(int);
  int f() { int (TD::*p0)() = &TD::h; return m + this->m + TD::m + (this->*p0)(); }
};
template <class X> X make();
template <class X, class = void> struct HasM { static constexpr int v = 0; };
template <class X> struct HasM<X, decltype(void(make<X>().m))> { static constexpr int v = 1; };
static_assert(HasM<TD<int>>::v == 1);
static_assert(HasM<Direct>::v == 1);
int run() { return TD<int>{}.f(); }
";
    with_keys(src, |ast, sm| {
        let t = &ast.written_refs;
        let is_shadow =
            |d: kiln_ast::DeclId| ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::UsingShadow;
        // Inside DD::f: &DD::m, &DD::h (base), &DD::h (derived), m, this->m, DD::m, g(), h(), h(1), u.
        for at in [(9, 20), (10, 29), (12, 12), (12, 22), (12, 30), (12, 34), (12, 40), (12, 53)] {
            let r = t.get(entry_at(t, sm, at));
            assert!(r.entity.is_some(), "resolved at {at:?}");
            let f = r.found.unwrap_or_else(|| panic!("expected using-shadow at {at:?}"));
            assert!(is_shadow(f), "expected UsingShadow at {at:?}");
        }
        // Derived overloads (&DD::h -> ph1, h(1)) have no shadow.
        for at in [(11, 32), (12, 46)] {
            let r = t.get(entry_at(t, sm, at));
            assert!(r.entity.is_some(), "resolved at {at:?}");
            assert_eq!(r.found, None, "derived overload must not have found= at {at:?}");
        }
        // Direct control has no shadow.
        for at in [(15, 38), (15, 48), (15, 52), (16, 72)] {
            let r = t.get(entry_at(t, sm, at));
            assert!(r.entity.is_some(), "resolved at {at:?}");
            assert_eq!(r.found, None, "control must not have found= at {at:?}");
        }
        // Outside: d.m, p->m, d.DD::m, d.u.
        for at in [(16, 43), (16, 50), (16, 60), (16, 66)] {
            let r = t.get(entry_at(t, sm, at));
            let f = r.found.unwrap_or_else(|| panic!("expected using-shadow at {at:?}"));
            assert!(is_shadow(f), "expected UsingShadow at {at:?}");
        }
        // Template SpecRef rows in TD<int>::f: &TD::h, m, this->m, TD::m.
        for at in [(22, 36), (22, 46), (22, 56), (22, 64)] {
            let id = entry_at(t, sm, at);
            let rows: Vec<_> = t.specs_of(id).collect();
            assert_eq!(rows.len(), 1, "one SpecRef at {at:?}");
            let f = rows[0].1.found.unwrap_or_else(|| panic!("expected SpecRef found= at {at:?}"));
            assert!(is_shadow(f), "expected UsingShadow SpecRef at {at:?}");
        }
        // Keyed SubstRef rows in HasM: TD<int> has shadow, Direct has none.
        let hm = entry_at(t, sm, (26, 59));
        let krows: Vec<_> = t.subst_rows_of(hm).collect();
        assert_eq!(krows.len(), 2, "two SubstRef rows");
        assert_eq!(krows.iter().filter(|(_, r)| r.found.is_some_and(is_shadow)).count(), 1);
        assert_eq!(krows.iter().filter(|(_, r)| r.found.is_none()).count(), 1);
    });
}

/// WP-3731: member templates (function, static variable, class/alias) and
/// nested types/enumerators found through a member using-declaration also
/// record their `UsingShadow` in `found` (non-template and template `SpecRef`).
#[test]
fn member_using_shadow_templates_and_types_record_found() {
    let src = "\
struct B {
  using Ty = int;
  enum E { EV = 1 };
  template <class U> int mt(U) { return 1; }
  template <class U> static constexpr int vt = 2;
  template <class U> struct NT { U v; };
};
struct DD : B {
  using B::Ty;
  using B::EV;
  using B::mt;
  using B::vt;
  using B::NT;
  int f() {
    Ty a = EV;
    NT<int> n{1};
    return a + n.v + mt(1) + mt<int>(1) + vt<int> + DD::vt<int>;
  }
};
int out(DD d) {
  DD::Ty a = DD::EV;
  return a + (&d)->mt<int>(1) + d.vt<int> + DD::vt<int>;
}
template <class T> struct TB {
  using Ty = T;
  template <class U> int mt(U) { return 1; }
  template <class U> static constexpr int vt = 2;
  template <class U> struct NT { U v; };
};
template <class T> struct TD : TB<T> {
  using typename TB<T>::Ty;
  using TB<T>::mt;
  using TB<T>::vt;
  using TB<T>::NT;
  int f() {
    Ty a = 1;
    typename TD::Ty b = 2;
    return a + b + mt(1) + this->template mt<int>(1) + TD::template vt<int>;
  }
};
template <class X> int use_t(X x) {
  typename X::Ty a = 1;
  typename X::template NT<int> n{1};
  return a + n.v + (&x)->template mt<int>(1) + X::template vt<int>;
}
int run() { TD<int> t{}; return t.f() + use_t(t); }
";
    with_keys(src, |ast, sm| {
        let t = &ast.written_refs;
        let is_shadow =
            |d: kiln_ast::DeclId| ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::UsingShadow;
        // Inside DD::f: Ty, EV, NT, mt(1), mt<int>(1), vt<int>, DD::vt<int>.
        for at in [(15, 5), (15, 12), (16, 5), (17, 22), (17, 30), (17, 43), (17, 57)] {
            let r = t.get(entry_at(t, sm, at));
            assert!(r.entity.is_some(), "resolved at {at:?}");
            let f = r.found.unwrap_or_else(|| panic!("expected using-shadow at {at:?}"));
            assert!(is_shadow(f), "expected UsingShadow at {at:?}");
        }
        // Outside out: DD::Ty, DD::EV, (&d)->mt<int>(1), d.vt<int>, DD::vt<int>.
        for at in [(21, 7), (21, 18), (22, 20), (22, 35), (22, 49)] {
            let r = t.get(entry_at(t, sm, at));
            assert!(r.entity.is_some(), "resolved at {at:?}");
            let f = r.found.unwrap_or_else(|| panic!("expected using-shadow at {at:?}"));
            assert!(is_shadow(f), "expected UsingShadow at {at:?}");
        }
        // Template SpecRef rows in TD<int>::f: Ty, typename TD::Ty, mt(1), this->template mt<int>(1), TD::template vt<int>.
        for at in [(36, 5), (37, 18), (38, 20), (38, 43), (38, 69)] {
            let id = entry_at(t, sm, at);
            let rows: Vec<_> = t.specs_of(id).collect();
            assert_eq!(rows.len(), 1, "one SpecRef at {at:?}");
            let f = rows[0].1.found.unwrap_or_else(|| panic!("expected SpecRef found= at {at:?}"));
            assert!(is_shadow(f), "expected UsingShadow SpecRef at {at:?}");
        }
        // Dependent SpecRef rows in use_t<TD<int>>: X::Ty, X::template NT<int>, (&x)->template mt<int>(1), X::template vt<int>.
        for at in [(42, 15), (43, 24), (44, 35), (44, 60)] {
            let id = entry_at(t, sm, at);
            let rows: Vec<_> = t.specs_of(id).collect();
            assert_eq!(rows.len(), 1, "one SpecRef at {at:?}");
            let f = rows[0].1.found.unwrap_or_else(|| panic!("expected SpecRef found= at {at:?}"));
            assert!(is_shadow(f), "expected UsingShadow SpecRef at {at:?}");
        }
    });
}

const TEMPLATE_HEAD_SRC: &str = "\
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class T, class U> concept C = sizeof(U) > 0;
template <class T, C<typename T::X> U = int> int ctf() { return 0; }
int ctf_ = ctf<n::S>();
template <class T, C<typename T::X> auto V = 1> int ntf() { return V; }
int ntf_ = ntf<n::S>();
template <class T> struct DE { T t; };
template <class T> explicit(sizeof(typename T::X) > 0) DE(T) -> DE<T>;
DE de{n::S{}};
enum E { e0 };
int *mk(E);
template <class T, decltype(mk(T{})) *P = nullptr> int np() { return 0; }
int np_ = np<E>();
template <class T, typename T::X *P> int np_exp() { return 0; }
int np_exp_ = np_exp<n::S, nullptr>();
template <auto V> struct Tag {};
template <class T, C<typename T::X> auto V> int ntf_ded(T, Tag<V>) { return V; }
int ntf_ded_ = ntf_ded(n::S{}, Tag<1>{});
template <class T, C<typename T::X> auto V> struct K { static constexpr auto v = V; };
int k_ = K<n::S, 1>::v;
template <class T, typename T::X *P> struct KN { static constexpr auto p = P; };
auto kn_ = KN<n::S, nullptr>::p;
template <class T, C<typename T::X> U> struct KC { using type = U; };
KC<n::S, int>::type kc_ = 0;
template <class T, C<typename T::X> auto V> int vk = V;
int vk_ = vk<n::S, 1>;
template <class T, typename T::X *P> int vn = 0;
int vn_ = vn<n::S, nullptr>;
template <class T, C<typename T::X> U> int vc = 0;
int vc_ = vc<n::S, int>;
template <class T> struct CE { template <class U> explicit(sizeof(typename U::X) > 0) CE(U) {} };
CE<int> ce{n::S{}};
template <n::S::X *P> struct TtpArg {};
template <class T, template <typename T::X *P> class TT> struct TtpHost {};
TtpHost<n::S, TtpArg> th_;
template <class T, template <typename T::X *P> class TT> int ttp_fn() { return 0; }
int ttp_fn_ = ttp_fn<n::S, TtpArg>();
template <class T, C<n::S::X> auto V = 1> int nd_ntf() { return V; }
int nd_ntf_ = nd_ntf<int>();
template <class T, n::S::X *P = nullptr> int nd_np() { return 0; }
int nd_np_ = nd_np<int>();
template <class T> struct ND { T t; };
template <class T> explicit(sizeof(n::S::X) > 0) ND(T) -> ND<T>;
ND nd_de{1};
template <class T, typename T::missing *P = nullptr> int sf_np(int) { return 1; }
template <class T> int sf_np(long) { return 2; }
int sf_np_ = sf_np<n::S>(0);
template <class T> struct SF { T t; SF(T, long) {} };
template <class T> explicit(sizeof(typename T::missing) > 0) SF(T, int) -> SF<T>;
template <class T> SF(T, long) -> SF<T>;
SF sf_de{n::S{}, 0};
";

/// WP-3743: §18.9 per-specialization `SpecRef` rows for template-head entries
/// (NTTP type, NTTP placeholder type-constraint, TTP head NTTP type) and
/// deferred `explicit(expr)` specifiers (deduction guide and constructor
/// templates), plus class/variable template forms, SFINAE negative cases and
/// non-dependent controls.
#[test]
fn template_head_and_guide_explicit_spec_refs() {
    with_ast(TEMPLATE_HEAD_SRC, |ast, sm| {
        use kiln_ast::decl::DeclKind as K;
        use kiln_ast::types::TypeNames;
        let t = &ast.written_refs;
        let names = kiln_ast::diag_names::DiagNames::of_ast(ast).canonical_args();
        let sx = (2, 40); // n::S::X (not Base::X at (1, 22))
        let mk = (12, 6); // int *mk(E)
        let check_one = |at: (u32, u32), want_entity: (u32, u32), want_spec: &str, want_kind: K| {
            let id = entry_at(t, sm, at);
            let rows: Vec<_> = t.specs_of(id).map(|(_, r)| *r).collect();
            assert_eq!(rows.len(), 1, "{want_spec} at {at:?}: expected 1 row, got {rows:?}");
            let e = rows[0].entity.unwrap_or_else(|| panic!("{want_spec}: missing entity"));
            assert_eq!(line_col(sm, ast.decls.get(e).loc()), want_entity, "{want_spec}: entity");
            assert_eq!(ast.decls.get(rows[0].spec).kind(), want_kind, "{want_spec}: kind");
            let mut spec_s = String::new();
            names.write_decl_name(rows[0].spec, true, &mut spec_s);
            if !ast.decls.get(rows[0].spec).kind().is_function()
                && let Some((_, info)) = ast.spec_info(rows[0].spec)
            {
                names.write_spec_args(&names, rows[0].spec, info.print_args, &mut spec_s);
            }
            assert_eq!(spec_s, want_spec, "{want_spec}: spec key");
            rows[0]
        };
        for &(at, entity, spec, kind) in &[
            // Controls: type-parameter type-constraint (`ctf`, `KC`, `vc`).
            ((4, 34), sx, "ctf", K::Function),
            ((24, 34), sx, "KC", K::CXXRecord),
            ((30, 34), sx, "vc", K::Var),
            // NTTP placeholder type-constraint (matches ctf/KC/vc key kind, single row).
            ((6, 34), sx, "ntf", K::Function),
            ((18, 34), sx, "ntf_ded", K::Function),
            ((20, 34), sx, "K", K::CXXRecord),
            ((26, 34), sx, "vk", K::Var),
            // Deduction guide and constructor template explicit-specifiers.
            ((9, 48), sx, "<deduction guide for DE><n::S>", K::CXXDeductionGuide),
            ((32, 79), sx, "CE<int>::CE<n::S>", K::CXXConstructor),
            // NTTP types: function (explicit), class, variable, TTP head.
            ((15, 32), sx, "np_exp<n::S, nullptr>", K::Function),
            ((22, 32), sx, "KN", K::ClassTemplate),
            ((28, 32), sx, "vn", K::VarTemplate),
            ((35, 42), sx, "TtpHost", K::ClassTemplate),
            ((37, 42), sx, "ttp_fn<n::S, TtpArg>", K::Function),
        ] {
            let _ = check_one(at, entity, spec, kind);
        }
        // NTTP type with ADL call (`np<E>()`).
        let np_row = check_one((13, 29), mk, "np<E, nullptr>", K::Function);
        let adl = t.adl_set_of(np_row.adl.expect("np mk ADL set"));
        let enums: Vec<_> =
            adl.enums().iter().map(|&d| line_col(sm, ast.decls.get(d).loc())).collect();
        assert_eq!(enums, [(11, 6)], "E in ADL set");

        // Non-dependent controls and SFINAE failures record no SpecRef rows.
        for &(at, label) in &[
            ((39, 28), "nd_ntf non-dependent"),
            ((41, 26), "nd_np non-dependent"),
            ((44, 42), "nd_de non-dependent"),
            ((46, 32), "sf_np SFINAE"),
            ((50, 48), "sf_de SFINAE"),
        ] {
            assert_eq!(t.specs_of(entry_at(t, sm, at)).count(), 0, "{label}: no SpecRef rows");
        }
    });
}

/// WP-3743 follow-up: sugared constrained NTTP placeholders
/// (`__attribute__((unused))` / `__attribute__((annotate_type(...)))`, both
/// accepted by clang 19 and 22) peel outer type sugar via `desugar_top`
/// without canonicalizing `Auto::args`, so the constraint is both enforced
/// (unsatisfied calls rejected) and recorded as a §18.9 `SpecRef` row.
#[test]
fn sugared_nttp_placeholder_constraint_enforced_and_recorded() {
    let sugared_ok = "\
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class T, class U> concept SameSz = sizeof(T) == sizeof(U);
template <class T, SameSz<typename T::X> auto __attribute__((unused)) V = 1>
int ntf_unused() { return V; }
template <class T, SameSz<typename T::X> auto __attribute__((annotate_type(\"x\"))) V = 1>
int ntf_annot() { return V; }
int ok1 = ntf_unused<n::S>();
int ok2 = ntf_annot<n::S>();
";
    with_ast(sugared_ok, |ast, sm| {
        use kiln_ast::decl::DeclKind as K;
        let t = &ast.written_refs;
        for &(at, name) in &[((4, 39), "ntf_unused"), ((6, 39), "ntf_annot")] {
            let id = entry_at(t, sm, at);
            let rows: Vec<_> = t.specs_of(id).map(|(_, r)| *r).collect();
            assert_eq!(rows.len(), 1, "{name}: expected 1 SpecRef row, got {rows:?}");
            let e = rows[0].entity.expect("entity");
            assert_eq!(line_col(sm, ast.decls.get(e).loc()), (2, 40), "{name}: n::S::X");
            assert_eq!(ast.decls.get(rows[0].spec).kind(), K::Function, "{name}: kind");
        }
    });
    let sugared_fail = "\
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class T, class U> concept SameSz = sizeof(T) == sizeof(U);
template <class T, SameSz<typename T::X> auto __attribute__((unused)) V = 1>
int ntf_unused() { return V; }
template <class T, SameSz<typename T::X> auto __attribute__((annotate_type(\"x\"))) V = 1>
int ntf_annot() { return V; }
int bad1 = ntf_unused<n::S, 'a'>();
int bad2 = ntf_annot<n::S, 'a'>();
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", sugared_fail.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let _tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert!(
        engine.error_count() >= 2,
        "expected both unsatisfied sugared NTTP constraints to be rejected, got {} error(s)",
        engine.error_count()
    );
    let msgs: Vec<String> = sink.diagnostics().iter().map(|d| d.message.clone()).collect();
    assert!(
        msgs.iter().filter(|m| m.contains("no matching function for call")).count() >= 2,
        "expected constraint rejection for both sugared NTTPs, got: {msgs:?}"
    );
}

type LineCol = (u32, u32);
type FoundPair = (LineCol, Option<LineCol>);

fn check_qualified_resolved(
    ast: &kiln_ast::Ast,
    sm: &SourceManager,
    callees: &std::collections::BTreeMap<LineCol, kiln_ast::ExprId>,
    at: LineCol,
    want_decl: LineCol,
    want_shadow: Option<LineCol>,
    global: bool,
) {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::types::NnsKind;
    use kiln_ast::written_refs::{QualLink, REF_DEPENDENT, RefLookup};

    let t = &ast.written_refs;
    let pos = |d: kiln_ast::DeclId| line_col(sm, ast.decls.get(d).loc());
    let expr = *callees.get(&at).unwrap_or_else(|| panic!("no callee at {at:?}"));
    assert_eq!(ast.exprs.get(expr).kind(), ExprKind::DeclRefExpr, "at {at:?}");
    let extra =
        ast.exprs.decl_ref_extra(expr).unwrap_or_else(|| panic!("DeclRefExtra missing at {at:?}"));
    let nns = extra.qualifier.unwrap_or_else(|| panic!("qualifier missing at {at:?}"));
    let want_nns = if global { NnsKind::Global } else { NnsKind::Namespace };
    assert_eq!(ast.types.nns_kind(nns), want_nns, "NNS kind at {at:?}");
    assert_eq!(extra.found_decl.map(pos), want_shadow, "DeclRefExtra::found_decl at {at:?}");
    let id = entry_at(t, sm, at);
    let r = t.get(id);
    assert_eq!(r.flags & REF_DEPENDENT, 0, "resolved entry not DEPENDENT at {at:?}");
    assert_eq!(r.entity.map(pos), Some(want_decl), "entity at {at:?}");
    assert_eq!(r.found.map(pos), want_shadow, "entry.found at {at:?}");
    assert_eq!(r.how, RefLookup::Qualified, "entry.how at {at:?}");
    if global {
        assert_eq!(r.qualifier.link(), QualLink::Global, "global qualifier at {at:?}");
    } else {
        assert!(matches!(r.qualifier.link(), QualLink::Entry(_)), "entry qualifier at {at:?}");
    }
    assert!(
        t.found_at_definition(id).is_none(),
        "resolved call has no found_at_definition at {at:?}"
    );
    assert_eq!(t.specs_of(id).count(), 0, "resolved call has no SpecRef at {at:?}");
}

fn check_qualified_ule(
    ast: &kiln_ast::Ast,
    sm: &SourceManager,
    callees: &std::collections::BTreeMap<LineCol, kiln_ast::ExprId>,
    at: LineCol,
    want_elems: &[FoundPair],
    global: bool,
) {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;
    use kiln_ast::types::NnsKind;
    use kiln_ast::written_refs::{QualLink, REF_DEPENDENT, RefLookup};

    let t = &ast.written_refs;
    let pos = |d: kiln_ast::DeclId| line_col(sm, ast.decls.get(d).loc());
    let expr = *callees.get(&at).unwrap_or_else(|| panic!("no callee at {at:?}"));
    let node = ast.exprs.get(expr);
    assert_eq!(node.kind(), ExprKind::UnresolvedLookupExpr, "at {at:?}");
    assert_eq!(node.aux(), 0, "qualified ULE must have adl=false at {at:?}");
    let nns = *ast
        .templates
        .expr_nns
        .get(expr)
        .unwrap_or_else(|| panic!("expr_nns missing on ULE at {at:?}"));
    let want_nns = if global { NnsKind::Global } else { NnsKind::Namespace };
    assert_eq!(ast.types.nns_kind(nns), want_nns, "NNS kind on ULE at {at:?}");
    let id = entry_at(t, sm, at);
    let r = t.get(id);
    assert_ne!(r.flags & REF_DEPENDENT, 0, "ULE entry must be DEPENDENT at {at:?}");
    assert_eq!(r.entity, None, "DEPENDENT entry has no entity at {at:?}");
    assert_eq!(r.how, RefLookup::None, "DEPENDENT entry how is None at {at:?}");
    if global {
        assert_eq!(r.qualifier.link(), QualLink::Global, "global qualifier at {at:?}");
    } else {
        assert!(matches!(r.qualifier.link(), QualLink::Entry(_)), "entry qualifier at {at:?}");
    }
    let set = t
        .found_at_definition(id)
        .unwrap_or_else(|| panic!("expected found_at_definition at {at:?}"));
    assert!(set.is_closed(), "expected closed set at {at:?}, flags={}", set.flags);
    assert!(!set.adl(), "qualified call must not set ADL flag at {at:?}");
    assert_eq!(set.flags, 0, "expected flags==0 at {at:?}");
    assert_eq!(set.how, RefLookup::Qualified, "expected how==Qualified at {at:?}");
    let mut got: Vec<FoundPair> = set
        .decls
        .iter()
        .map(|el| {
            let sh = if el.found == el.decl {
                None
            } else {
                assert_eq!(
                    ast.decls.get(el.found).kind(),
                    DeclKind::UsingShadow,
                    "expected UsingShadow in FoundDecl at {at:?}"
                );
                Some(pos(el.found))
            };
            (pos(el.decl), sh)
        })
        .collect();
    got.sort_unstable();
    let mut want = want_elems.to_vec();
    want.sort_unstable();
    assert_eq!(got, want, "found_at_definition elements at {at:?}");

    let specs: Vec<_> = t.specs_of(id).collect();
    assert_eq!(specs.len(), 1, "one SpecRef at {at:?}");
    let (_, sr) = specs[0];
    let origin = ast.spec_origin(sr).expect("spec_origin");
    assert!(set.contains(origin), "spec_origin in closed set at {at:?}");
    if let Some((_, Some(sh_pos))) = want.iter().find(|(d, _)| *d == pos(origin)) {
        assert_eq!(
            sr.found.map(pos),
            Some(*sh_pos),
            "SpecRef.found should be UsingShadow at {at:?}"
        );
    }
}

fn check_qualified_dep(
    ast: &kiln_ast::Ast,
    sm: &SourceManager,
    callees: &std::collections::BTreeMap<LineCol, kiln_ast::ExprId>,
    at: LineCol,
    want_kind: kiln_ast::expr::ExprKind,
) {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::ids::RawId;
    use kiln_ast::written_refs::REF_DEPENDENT;

    let t = &ast.written_refs;
    let expr = *callees.get(&at).unwrap_or_else(|| panic!("no callee at {at:?}"));
    let node = ast.exprs.get(expr);
    assert_eq!(node.kind(), want_kind, "at {at:?}");
    match want_kind {
        ExprKind::DependentScopeDeclRefExpr => {
            assert!(
                kiln_ast::ids::NnsId::from_raw(node.a()).is_some(),
                "DependentScopeDeclRefExpr NNS at {at:?}"
            );
        }
        ExprKind::CXXDependentScopeMemberExpr => {
            assert!(
                ast.templates.expr_nns.get(expr).is_some(),
                "CXXDependentScopeMemberExpr expr_nns at {at:?}"
            );
        }
        _ => unreachable!(),
    }
    let id = entry_at(t, sm, at);
    let r = t.get(id);
    assert_ne!(r.flags & REF_DEPENDENT, 0, "dep-qual entry DEPENDENT at {at:?}");
    assert_eq!(r.entity, None, "dep-qual entry entity None at {at:?}");
    assert!(t.found_at_definition(id).is_none(), "dep-qual call has no found_at_definition");
    assert_eq!(t.specs_of(id).count(), 1, "one SpecRef for dep-qual at {at:?}");
}

const QUALIFIED_CALL_SHAPES: &str = "\
namespace M {
void u_f(int);
void u_g(int);
void u_g(long);
template <class T> void u_ft(T);
void u_ov(int);
template <class T> void u_ov(T);
template <class T> void u_ho(T);
template <class T, class U> void u_ho(T, U);
template <class T> void u_mix(T);
}
namespace N {
void f(int);
void g(int);
void g(long);
template <class T> void ft(T);
void ov(int);
template <class T> void ov(T);
template <class T> void h(T);
template <class T> void ho(T);
template <class T, class U> void ho(T, U);
using M::u_f;
using M::u_g;
using M::u_ft;
using M::u_ov;
using M::u_ho;
using M::u_mix;
void u_mix(int);
}
void gf(int);
void gg(int);
void gg(long);
template <class T> void gft(T);
template <class T> void gh(T);
template <class T> void gho(T);
template <class T, class U> void gho(T, U);
template <class T> struct B {
  static void f(T);
  void mf(T);
};
template <class T> void calls(T t, int v) {
  N::f(t);
  N::g(t);
  N::ft(t);
  N::ov(t);
  N::h<T>(v);
  N::ho<T>(v);
  N::h<int>(t);
  N::ho<int>(t);
  N::template h<T>(v);
  N::template ho<T>(v);
  N::template h<int>(t);
  ::gf(t);
  ::gg(t);
  ::gft(t);
  ::gh<T>(t);
  ::gh<T>(v);
  ::gh<int>(t);
  ::gho<T>(t);
  ::gho<int>(t);
  T::f(t);
  B<T>::f(t);
  N::u_f(t);
  N::u_g(t);
  N::u_ft(t);
  N::u_ov(t);
  N::u_mix(t);
  N::u_ft<T>(v);
  N::u_ft<int>(t);
  N::u_ho<T>(v);
  N::u_ho<int>(t);
}
template <class T> struct D : B<T> {
  void m(T t) {
    B<T>::f(t);
    T::f(t);
    this->B<T>::mf(t);
  }
};
struct Arg {
  Arg(int);
  operator int() const;
  static void f(Arg);
};
void use() {
  calls(Arg{0}, 1);
  D<Arg>{}.m(Arg{0});
}
";

/// WP-3719: qualified dependent call forms (`spec/ast.md` §18.12.2):
/// verifies per shape the pattern AST expression kind (`DeclRefExpr` vs
/// `UnresolvedLookupExpr` vs `DependentScopeDeclRefExpr` /
/// `CXXDependentScopeMemberExpr`), `adl` flag, qualifier (`expr_nns` /
/// `DeclRefExtra::qualifier` / NNS), written-reference entry state,
/// `found_at_definition` (`None` vs closed set with `how == Qualified`
/// and exact `(decl, found)` elements including using-shadows), and
/// instantiated `SpecRef` rows.
#[test]
fn qualified_dependent_call_forms() {
    use kiln_ast::expr::ExprKind;

    with_ast(QUALIFIED_CALL_SHAPES, |ast, sm| {
        let mut callees: std::collections::BTreeMap<LineCol, kiln_ast::ExprId> =
            std::collections::BTreeMap::new();
        for raw in 1..ast.exprs.len() {
            let e = kiln_ast::ExprId::new(raw as u32);
            if ast.exprs.get(e).kind() != ExprKind::CallExpr {
                continue;
            }
            let callee = ast.exprs.callee(e);
            let lc = line_col(sm, ast.exprs.get(callee).loc());
            if (42..=71).contains(&lc.0) || (75..=77).contains(&lc.0) {
                callees.entry(lc).or_insert(callee);
            }
        }

        // Resolved single non-template calls (`DeclRefExpr`, no found set).
        for &(at, decl, sh, global) in &[
            ((42, 6), (13, 6), None, false),
            ((53, 5), (30, 6), None, true),
            ((63, 6), (2, 6), Some((22, 10)), false),
        ] {
            check_qualified_resolved(ast, sm, &callees, at, decl, sh, global);
        }

        // Closed-set `UnresolvedLookupExpr` calls (`adl == false`, `expr_nns`, `how == Qualified`).
        let ules: &[(LineCol, &[FoundPair], bool)] = &[
            ((43, 6), &[((14, 6), None), ((15, 6), None)], false),
            ((44, 6), &[((16, 25), None)], false),
            ((45, 6), &[((17, 6), None), ((18, 25), None)], false),
            ((46, 6), &[((19, 25), None)], false),
            ((47, 6), &[((20, 25), None), ((21, 34), None)], false),
            ((48, 6), &[((19, 25), None)], false),
            ((49, 6), &[((20, 25), None), ((21, 34), None)], false),
            ((50, 15), &[((19, 25), None)], false),
            ((51, 15), &[((20, 25), None), ((21, 34), None)], false),
            ((52, 15), &[((19, 25), None)], false),
            ((54, 5), &[((31, 6), None), ((32, 6), None)], true),
            ((55, 5), &[((33, 25), None)], true),
            ((56, 5), &[((34, 25), None)], true),
            ((57, 5), &[((34, 25), None)], true),
            ((58, 5), &[((34, 25), None)], true),
            ((59, 5), &[((35, 25), None), ((36, 34), None)], true),
            ((60, 5), &[((35, 25), None), ((36, 34), None)], true),
            ((64, 6), &[((3, 6), Some((23, 10))), ((4, 6), Some((23, 10)))], false),
            ((65, 6), &[((5, 25), Some((24, 10)))], false),
            ((66, 6), &[((6, 6), Some((25, 10))), ((7, 25), Some((25, 10)))], false),
            ((67, 6), &[((10, 25), Some((27, 10))), ((28, 6), None)], false),
            ((68, 6), &[((5, 25), Some((24, 10)))], false),
            ((69, 6), &[((5, 25), Some((24, 10)))], false),
            ((70, 6), &[((8, 25), Some((26, 10))), ((9, 34), Some((26, 10)))], false),
            ((71, 6), &[((8, 25), Some((26, 10))), ((9, 34), Some((26, 10)))], false),
        ];
        for &(at, elems, global) in ules {
            check_qualified_ule(ast, sm, &callees, at, elems, global);
        }

        // Dependent-qualifier calls (`DependentScopeDeclRefExpr` / `CXXDependentScopeMemberExpr`).
        for &(at, kind) in &[
            ((61, 6), ExprKind::DependentScopeDeclRefExpr),
            ((62, 9), ExprKind::DependentScopeDeclRefExpr),
            ((75, 11), ExprKind::DependentScopeDeclRefExpr),
            ((76, 8), ExprKind::DependentScopeDeclRefExpr),
            ((77, 17), ExprKind::CXXDependentScopeMemberExpr),
        ] {
            check_qualified_dep(ast, sm, &callees, at, kind);
        }
    });
}

/// WP-3706: client read API (`Ast::token_less_selections`, `Ast::token_less_for`,
const TOKEN_LESS_API_SRC: &str = r"
using size_t = decltype(sizeof 0);
namespace std {
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept { return {}; } };
template <class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void *) noexcept { return {}; } };
}
namespace n {
struct S { S(int); operator bool() const; };
struct V { int a[2]; int *begin(); int *end(); };
struct W { int a[2]; };
int *begin(W &);
int *end(W &);
struct P { int x, y; };
template <size_t I> int get(const P &);
struct T { static void *operator new(size_t); static void operator delete(void *); ~T(); };
struct M { bool operator==(const M &) const; };
}
namespace std {
template <> struct tuple_size<n::P> { static constexpr size_t value = 2; };
template <> struct tuple_element<0, n::P> { using type = int; };
template <> struct tuple_element<1, n::P> { using type = int; };
}
struct Ready {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
struct R { n::M m; bool operator==(const R &) const = default; };
Task coro() { co_await Ready{}; }
void f(n::V &v, n::W &w, n::P &p, int i) {
  for (auto x : v) (void)x;
  for (auto x : w) (void)x;
  int arr[2] = {1, 2};
  for (auto x : arr) (void)x;
  auto [a, b] = p; (void)a; (void)b;
  n::S s = 1;
  if (s) {}
  double d = i; (void)d;
  n::T *tp = new n::T;
  delete tp;
}
";

/// `Ast::token_less_naming`, `Ast::token_less_adl_set`) across every role.
#[test]
fn token_less_selections_through_the_api() {
    use kiln_ast::written_refs::{RefLookup, TokenLessCause, TokenLessRole};
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", TOKEN_LESS_API_SRC.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, written_refs: true, ..ParseOptions::default() };
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine.error_count(), 0);
    let ast = &tu.ast;
    let all: Vec<_> = ast.token_less_selections().copied().collect();
    assert!(!all.is_empty());

    // Every recorded row is reachable via Ast::token_less_for(row.cause).
    for row in &all {
        assert!(
            ast.token_less_for(row.cause).any(|r| r == row),
            "row not found via token_less_for: {row:?}"
        );
    }

    // Range-for: member, ADL with associated set, and built-in array.
    let range_begins: Vec<_> = all.iter().filter(|r| r.role == TokenLessRole::RangeBegin).collect();
    assert_eq!(range_begins.len(), 3);
    assert!(
        range_begins
            .iter()
            .any(|r| r.how == RefLookup::Member && matches!(r.cause, TokenLessCause::Stmt(_)))
    );
    let adl_begin = range_begins.iter().find(|r| r.how == RefLookup::Adl).expect("ADL begin");
    let adl_set = ast.token_less_adl_set(adl_begin).expect("ADL set on begin(w)");
    assert!(!adl_set.namespaces().is_empty() && !adl_set.classes().is_empty());
    assert!(range_begins.iter().any(|r| r.how == RefLookup::Builtin && r.entity.is_none()));

    // Structured bindings: tuple_size, tuple_element[0..1], ADL get[0..1].
    assert!(all.iter().any(|r| r.role == TokenLessRole::TupleSize && r.found.is_some()));
    assert_eq!(all.iter().filter(|r| r.role == TokenLessRole::TupleElement).count(), 2);
    let gets: Vec<_> = all.iter().filter(|r| r.role == TokenLessRole::Get).collect();
    assert_eq!(gets.len(), 2);
    assert!(gets.iter().all(|r| r.how == RefLookup::Adl && ast.token_less_adl_set(r).is_some()));

    // Conversions: converting ctor, conversion function, built-in conversion.
    let ctor_row =
        all.iter().find(|r| r.role == TokenLessRole::ConvertingCtor).expect("converting ctor");
    assert!(matches!(ctor_row.cause, TokenLessCause::Expr(_)));
    let ctor_decl = ctor_row.entity.expect("ctor entity");
    assert!(ast.token_less_naming(ctor_decl).any(|r| r == ctor_row));
    assert!(
        all.iter()
            .any(|r| r.role == TokenLessRole::ConversionFunction && r.how == RefLookup::Member)
    );
    assert!(
        all.iter()
            .any(|r| r.role == TokenLessRole::BuiltinConversion && r.how == RefLookup::Builtin)
    );

    // new / delete + destructor.
    assert!(all.iter().any(|r| r.role == TokenLessRole::OperatorNew && r.how == RefLookup::Member));
    assert!(
        all.iter().any(|r| r.role == TokenLessRole::OperatorDelete && r.how == RefLookup::Member)
    );
    assert!(all.iter().any(|r| r.role == TokenLessRole::Destructor && r.how == RefLookup::Member));

    // Coroutine hooks.
    for role in [
        TokenLessRole::OperatorCoAwait,
        TokenLessRole::AwaitReady,
        TokenLessRole::AwaitSuspend,
        TokenLessRole::AwaitResume,
        TokenLessRole::PromiseGetReturnObject,
        TokenLessRole::PromiseInitialSuspend,
        TokenLessRole::PromiseFinalSuspend,
        TokenLessRole::PromiseReturnVoid,
        TokenLessRole::PromiseUnhandledException,
    ] {
        assert!(all.iter().any(|r| r.role == role), "missing coroutine role {role:?}");
    }

    // Defaulted comparison member.
    let cmp_row = all
        .iter()
        .find(|r| r.role == TokenLessRole::DefaultedCmpMember)
        .expect("defaulted cmp member");
    assert!(matches!(cmp_row.cause, TokenLessCause::Decl(_)));
    assert_eq!(cmp_row.how, RefLookup::Member);
    assert_eq!(cmp_row.index, 0);
    let _ = sm;
}

/// WP-3706: with `written_refs` off, no token-less selections are recorded
/// and nothing is allocated.
#[test]
fn token_less_off_records_nothing() {
    let src = r"
struct S { S(int); operator bool() const; };
struct V { int a[2]; int *begin(); int *end(); };
struct R { int x; bool operator==(const R &) const = default; };
void f(V &v) {
  for (auto x : v) (void)x;
  S s = 1;
  if (s) {}
  int *p = new int;
  delete p;
}
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, written_refs: false, ..ParseOptions::default() };
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine.error_count(), 0);
    let ast = &tu.ast;
    assert_eq!(ast.token_less_selections().count(), 0);
    assert_eq!(ast.written_refs.token_less_mem(), (0, 0));
}

fn parse_tl(src: &str, std: kiln_lex::Std, allow_errors: bool) -> (kiln_ast::Ast, String) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { std, written_refs: true, ..ParseOptions::default() };
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    if !allow_errors {
        assert_eq!(engine.error_count(), 0, "unexpected errors");
    }
    let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
    (tu.ast, dump)
}

const CORO_TRIAL_SRC: &str = r"
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept { return {}; } };
template <class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void *) noexcept { return {}; } };
}
struct Ready {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
struct S { operator int() const { return 1; } };
struct NeedTwo { NeedTwo(int, int); };
struct TaskFallback {
  struct promise_type {
    promise_type() = default;
    promise_type(NeedTwo);
    TaskFallback get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
struct TaskMatch {
  struct promise_type {
    promise_type() = default;
    promise_type(int);
    TaskMatch get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
TaskFallback coro_fallback(S s) { (void)s; co_return; }
TaskMatch coro_match(S s) { (void)s; co_return; }
";

const BAD_SUSPEND_SRC: &str = r"
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept { return {}; } };
template <class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void *) noexcept { return {}; } };
}
struct BadAw {
  int await_ready() const noexcept { return 1; }
  double await_suspend(std::coroutine_handle<>) const noexcept { return 0.0; }
  void await_resume() const noexcept {}
};
struct BadTask {
  struct promise_type {
    BadTask get_return_object() { return {}; }
    BadAw initial_suspend() noexcept { return {}; }
    BadAw final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
BadTask bad_coro() { co_return; }
";

/// WP-3706: discarded speculative Sema captures (`static_cast` to
/// array `perform_init`, coroutine promise-ctor trial, failed `build_suspend`,
/// `enable_if` probe) roll back their token-less rows instead of leaving rows
/// pointing at orphaned nodes.
#[test]
fn token_less_discarded_captures_roll_back() {
    use kiln_ast::written_refs::TokenLessRole;
    // 1. Failing `static_cast<Bad[2]>(s)` runs `perform_init` inside a capture
    //    which converts `s` via `S::operator int()` before failing.
    let cast_src = r"
struct S { operator int() const; };
struct Bad { int a; int b; };
void f(S s) { (void)static_cast<Bad[2]>(s); }
";
    let (ast, _) = parse_tl(cast_src, kiln_lex::Std::Cxx20, true);
    assert_eq!(
        ast.token_less_selections().filter(|r| r.role == TokenLessRole::ConversionFunction).count(),
        0,
        "discarded static_cast-to-array perform_init must not leak ConversionFunction rows"
    );

    // 2. Coroutine promise constructor trial (`build_promise`).
    let (ast, _) = parse_tl(CORO_TRIAL_SRC, kiln_lex::Std::Cxx20, false);
    let convs: Vec<_> = ast
        .token_less_selections()
        .filter(|r| r.role == TokenLessRole::ConversionFunction)
        .collect();
    assert_eq!(
        convs.len(),
        1,
        "only coro_match's real act_on_init should record ConversionFunction: {convs:?}"
    );

    // 3. `enable_if` conversion probe.
    let enable_if_src = r#"
struct From { operator int() const; };
void pick(int x) __attribute__((enable_if(false, "no")));
void pick(From);
void g(From f) { pick(f); }
"#;
    let (ast, _) = parse_tl(enable_if_src, kiln_lex::Std::Cxx20, false);
    assert_eq!(
        ast.token_less_selections().filter(|r| r.role == TokenLessRole::ConversionFunction).count(),
        0,
        "enable_if conversion probe must not leak ConversionFunction rows"
    );

    // 4. Failed `build_suspend` (bad `await_suspend` return type).
    let (ast, _) = parse_tl(BAD_SUSPEND_SRC, kiln_lex::Std::Cxx20, true);
    assert_eq!(
        ast.token_less_selections().filter(|r| r.role == TokenLessRole::AwaitReady).count(),
        0,
        "failed build_suspend must roll back its token-less rows"
    );
}

/// WP-3706: skipped rows (type-trait checks and repeated
/// instantiations of a non-dependent template body) decide to skip before
/// computing or interning ADL sets.
#[test]
fn token_less_skipped_rows_do_not_intern_adl_sets() {
    let base = r"
namespace n {
  struct It { int *p; };
  bool operator!=(It a, It b) { return a.p != b.p; }
  It &operator++(It &a) { ++a.p; return a; }
  int &operator*(It a) { return *a.p; }
  struct R { int a[2]; };
  It begin(R &r) { return {r.a}; }
  It end(R &r) { return {r.a + 2}; }
}
template <class T> void f(n::R &r) {
  for (auto x : r) (void)x;
  (void)sizeof(T);
}
void g(n::R &r) { f<int>(r); }
";
    let extra = r"
namespace n {
  struct It { int *p; };
  bool operator!=(It a, It b) { return a.p != b.p; }
  It &operator++(It &a) { ++a.p; return a; }
  int &operator*(It a) { return *a.p; }
  struct R { int a[2]; };
  It begin(R &r) { return {r.a}; }
  It end(R &r) { return {r.a + 2}; }
}
namespace m {
  struct S {};
  struct T { T(S); };
}
template <class T> void f(n::R &r) {
  for (auto x : r) (void)x;
  (void)sizeof(T);
}
static_assert(__is_constructible(m::T, m::S));
void g(n::R &r) {
  f<int>(r);
  f<long>(r);
  f<short>(r);
}
";
    let (ast1, _) = parse_tl(base, kiln_lex::Std::Cxx20, false);
    let (ast2, _) = parse_tl(extra, kiln_lex::Std::Cxx20, false);
    assert_eq!(
        ast1.written_refs.adl_set_count(),
        ast2.written_refs.adl_set_count(),
        "repeated instantiations of non-dependent body and type-trait checks must not intern extra ADL sets"
    );
    assert_eq!(ast1.token_less_selections().count(), ast2.token_less_selections().count());
}

/// WP-3706: dependent range-for iterator operators and
/// `operator co_await` use template-definition ordinary lookup candidates
/// (`ord_override`), not a `using namespace` added after the template.
#[test]
fn token_less_template_oper_uses_def_context_lookup() {
    use kiln_ast::written_refs::{RefLookup, TokenLessRole};
    let src = r"
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept { return {}; } };
template <class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void *) noexcept { return {}; } };
}
struct Ready {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
namespace n {
  struct It { int *p; };
  bool operator!=(It a, It b) { return a.p != b.p; }
  It &operator++(It &a) { ++a.p; return a; }
  int &operator*(It a) { return *a.p; }
  struct R { int a[2]; };
  It begin(R &r) { return {r.a}; }
  It end(R &r) { return {r.a + 2}; }
  struct Aw {};
  Ready operator co_await(Aw) { return {}; }
}
namespace before {
  struct It { int *p; };
  bool operator!=(It a, It b) { return a.p != b.p; }
  It &operator++(It &a) { ++a.p; return a; }
  int &operator*(It a) { return *a.p; }
  struct R { int a[2]; };
  It begin(R &r) { return {r.a}; }
  It end(R &r) { return {r.a + 2}; }
}
using namespace before;
template <class T> void rf(T &r) {
  for (auto x : r) (void)x;
}
template <class T> Task cf(T x) {
  co_await x;
}
using namespace n;
void g(n::R &r, before::R &br) {
  rf(r);
  rf(br);
  cf(n::Aw{});
}
";
    let (ast, _) = parse_tl(src, kiln_lex::Std::Cxx20, false);
    for role in [TokenLessRole::RangeNe, TokenLessRole::RangeInc, TokenLessRole::RangeDeref] {
        let rows: Vec<_> = ast.token_less_selections().filter(|r| r.role == role).collect();
        let dep_rows: Vec<_> = rows.iter().copied().filter(|r| r.is_dependent()).collect();
        let spec_rows: Vec<_> = rows.iter().copied().filter(|r| !r.is_dependent()).collect();
        assert_eq!(dep_rows.len(), 1, "one dependent pattern row for {role:?}");
        assert!(
            ast.token_less_routes_complete(dep_rows[0]),
            "dependent pattern row for {role:?} must have complete routes"
        );
        assert_eq!(spec_rows.len(), 2, "two instantiations for {role:?}");
        assert!(
            spec_rows.iter().all(|r| ast.token_less_routes_complete(r)),
            "all specialization rows for {role:?} must have complete routes: {spec_rows:?}"
        );
        assert!(
            spec_rows.iter().any(|r| r.how == RefLookup::Adl && r.udir.is_none()),
            "namespace n (using-directive after template) must be pure ADL for {role:?}: {spec_rows:?}"
        );
        assert!(
            spec_rows.iter().any(|r| r.how == RefLookup::Both && r.udir.is_some()),
            "namespace before (using-directive before template) must be Both + udir for {role:?}: {spec_rows:?}"
        );
    }
    let coawait_rows: Vec<_> = ast
        .token_less_selections()
        .filter(|r| r.role == TokenLessRole::OperatorCoAwait && r.entity.is_some())
        .collect();
    assert_eq!(coawait_rows.len(), 1);
    assert_eq!(coawait_rows[0].how, RefLookup::Adl);
    assert_eq!(coawait_rows[0].udir, None);
}

/// WP-3706: in a coroutine function template with a
/// non-dependent return type, promise lifecycle hooks and implicit
/// `initial_suspend`/`final_suspend` awaits are both resolved consistently per
/// specialization, and distinct `InitAw`/`FinAw` awaiters at the same `floc`
/// never collide.
#[test]
fn token_less_coroutine_template_consistency() {
    use kiln_ast::written_refs::TokenLessRole;
    let src = r"
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept { return {}; } };
template <class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void *) noexcept { return {}; } };
}
struct InitAw {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
struct FinAw {
  bool await_ready() const noexcept { return false; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    InitAw initial_suspend() noexcept { return {}; }
    FinAw final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
template <class T> Task f0() { co_return; }
template <class T> Task f1(T) { co_return; }
void g() {
  f0<int>();
  f0<long>();
  f1(1);
  f1(2L);
}
";
    let (ast, _) = parse_tl(src, kiln_lex::Std::Cxx20, false);
    // 4 specializations (f0<int>, f0<long>, f1<int>, f1<long>):
    // - 4 PromiseGetReturnObject rows (all spec.is_some())
    // - 8 AwaitReady rows (2 per spec: InitAw + FinAw at the same floc, all spec.is_some())
    let gro: Vec<_> = ast
        .token_less_selections()
        .filter(|r| r.role == TokenLessRole::PromiseGetReturnObject)
        .collect();
    assert_eq!(gro.len(), 4);
    assert!(gro.iter().all(|r| r.spec.is_some()));
    let ready: Vec<_> =
        ast.token_less_selections().filter(|r| r.role == TokenLessRole::AwaitReady).collect();
    assert_eq!(ready.len(), 8);
    assert!(ready.iter().all(|r| r.spec.is_some()));
}

/// WP-3706: compiler-synthesized implicit special members
/// (`UncheckedDerivedToBase`, `BitCast` for `__builtin_memcpy`) do not leak
/// `BuiltinConversion` rows attributed to an unrelated caller specialization,
/// while default member initializers instantiated from them still record under
/// the owning class specialization.
#[test]
fn token_less_implicit_special_members_not_attributed_to_caller() {
    use kiln_ast::written_refs::TokenLessRole;
    let src = r"
struct B { int b; };
struct D : B { int x; };
struct U { int a[4]; };
struct S { S(int); };
template <class T> struct WithDmi { T m = 1; };
template <class T> void copy_it(T a) {
  T b = a;
  b = a;
}
template <class T> void make_dmi() {
  WithDmi<T> w;
  (void)w;
}
void g(D d, U u) {
  copy_it(d);
  copy_it(u);
  make_dmi<S>();
}
";
    let (ast, dump) = parse_tl(src, kiln_lex::Std::Cxx20, false);
    assert_eq!(
        ast.token_less_selections().filter(|r| r.role == TokenLessRole::BuiltinConversion).count(),
        0,
        "implicit special member bodies must not leak BuiltinConversion rows:\n{dump}"
    );
    let ctors: Vec<_> =
        ast.token_less_selections().filter(|r| r.role == TokenLessRole::ConvertingCtor).collect();
    assert_eq!(ctors.len(), 1, "WithDmi<S> DMI ConvertingCtor must still be recorded:\n{dump}");
    assert!(
        dump.contains("spec=WithDmi<S>::m@"),
        "DMI ConvertingCtor must be keyed to WithDmi<S>::m, not make_dmi<S>:\n{dump}"
    );
}

/// WP-3706: selections inside a generic lambda nested in a
/// function template that depend only on the outer template parameter `T` are
/// recorded once per outer specialization (`f_lam<int>`, `f_lam<long>`) and are
/// not duplicated per `operator()<X>` instantiation.
#[test]
fn token_less_generic_lambda_enclosing_spec_dedup() {
    use kiln_ast::written_refs::TokenLessRole;
    let src = r"
struct S { S(int); };
template <class T> struct Box { Box(int); };
template <class T> struct R { int a[2]; int *begin(); int *end(); };
template <class T> void f_lam() {
  auto lam = [](auto x) {
    S s = 1;
    Box<T> b = 2;
    R<T> r{};
    for (auto e : r) (void)e;
    T *p = new T;
    delete p;
    Box<decltype(x)> c = 3;
    (void)x; (void)s; (void)b; (void)c;
  };
  lam(1);
  lam(2L);
}
void g() {
  f_lam<int>();
  f_lam<long>();
}
";
    let (ast, dump) = parse_tl(src, kiln_lex::Std::Cxx20, false);
    let begins: Vec<_> = ast
        .token_less_selections()
        .filter(|r| r.role == TokenLessRole::RangeBegin && !r.is_dependent())
        .collect();
    assert_eq!(
        begins.len(),
        2,
        "range-begin depends only on T (f_lam<int> / f_lam<long>), not operator()<X>:\n{dump}"
    );
    let dep_begins: Vec<_> = ast
        .token_less_selections()
        .filter(|r| r.role == TokenLessRole::RangeBegin && r.is_dependent())
        .collect();
    assert_eq!(dep_begins.len(), 1, "one dependent pattern row for range-begin:\n{dump}");
    let dtors: Vec<_> =
        ast.token_less_selections().filter(|r| r.role == TokenLessRole::Destructor).collect();
    assert_eq!(
        dtors.len(),
        2,
        "delete p depends only on T (f_lam<int> / f_lam<long>), not operator()<X>:\n{dump}"
    );
    let nondep_ctors: Vec<_> = ast
        .token_less_selections()
        .filter(|r| r.role == TokenLessRole::ConvertingCtor && r.spec.is_none())
        .collect();
    assert_eq!(nondep_ctors.len(), 1, "S s = 1 recorded once with spec: None:\n{dump}");
}

/// WP-3706: empty aggregate structured binding emits no
/// spurious `TupleSize` row, and `found` is normalized to the first
/// declaration so `Ast::token_less_naming` matches both first and later
/// redeclarations.
#[test]
fn token_less_empty_struct_bind_and_found_normalization() {
    use kiln_ast::written_refs::TokenLessRole;
    // Empty C++26 structured binding pack on an empty aggregate: no TupleSize row.
    let empty_src = r"
struct Empty {};
template <class T> void f(T e) {
  auto [...xs] = e;
}
void g() { f(Empty{}); }
";
    let (ast, _) = parse_tl(empty_src, kiln_lex::Std::Cxx26, false);
    assert_eq!(
        ast.token_less_selections()
            .filter(|r| matches!(r.role, TokenLessRole::TupleSize | TokenLessRole::Get))
            .count(),
        0,
        "empty aggregate structured binding must not emit a fake TupleSize row"
    );

    // Redeclared function template `n::get`: `found` must be normalized to the
    // first declaration, and `token_less_naming` must match both declarations.
    let redecl_src = r"
using size_t = decltype(sizeof 0);
namespace std {
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
}
namespace n {
struct P { int x; };
template <size_t I> int get(const P &);
template <size_t I> int get(const P &p) { return p.x; }
}
namespace std {
template <> struct tuple_size<n::P> { static constexpr size_t value = 1; };
template <> struct tuple_element<0, n::P> { using type = int; };
}
void f(n::P p) {
  auto [a] = p;
  (void)a;
}
";
    let (ast, _) = parse_tl(redecl_src, kiln_lex::Std::Cxx20, false);
    let get_row =
        ast.token_less_selections().find(|r| r.role == TokenLessRole::Get).expect("Get row");
    let found = get_row.found.expect("get template in found");
    assert_eq!(found, ast.first(found), "found must be normalized to first declaration");
    let latest = ast.latest(found);
    assert_ne!(found, latest, "test requires a redeclared function template");
    assert_eq!(ast.token_less_naming(found).count(), 1);
    assert_eq!(ast.token_less_naming(latest).count(), 1);
}

/// WP-3706: instantiating a template member (`W<int>::operator==`) from inside
/// a defaulted comparison (`S::operator==`) must NOT suppress token-less rows
/// of the nested template instantiation (instantiation depth > synth depth).
#[test]
fn token_less_nested_instantiation_inside_defaulted_comparison() {
    use kiln_ast::written_refs::TokenLessRole;
    let src = r"
template<class T> struct W {
    T v;
    constexpr bool operator==(const W& o) const { long x = v; return x == o.v; }
};
struct S {
    W<int> w;
    bool operator==(const S&) const = default;
};
bool f(const S& a, const S& b) { return a == b; }
";
    let (ast, dump) = parse_tl(src, kiln_lex::Std::Cxx20, false);
    let convs: Vec<_> = ast
        .token_less_selections()
        .filter(|r| r.role == TokenLessRole::BuiltinConversion)
        .collect();
    assert!(
        !convs.is_empty(),
        "W<int>::operator=='s int -> long builtin-conversion row must not be suppressed by S's defaulted ==:\n{dump}"
    );
    assert!(
        dump.contains("spec=W<int>::operator==@"),
        "expected W<int>::operator== specialization on builtin-conversion row:\n{dump}"
    );
    let cmps: Vec<_> = ast
        .token_less_selections()
        .filter(|r| r.role == TokenLessRole::DefaultedCmpMember)
        .collect();
    assert_eq!(
        cmps.len(),
        1,
        "S::operator== must still record its defaulted-cmp-member row:\n{dump}"
    );
}

const LAMBDA_REQUIRES_AND_ENCLOSING: &str = "\
namespace n {
  template<class T> concept C = true;
  struct A {
    using ty = int;
    static constexpr int k = 1;
    constexpr int m() const { return 1; }
    constexpr int operator+(const A&) const { return 1; }
  };
  constexpr int g(int) { return 1; }
  constexpr int g(A) { return 2; }
  constexpr int ov(int) { return 1; }
  constexpr int ov(A) { return 2; }
  constexpr int adl_f(A) { return 3; }
  template<class X> constexpr int ft(X) { return 4; }
}
constexpr int adl_f(int) { return 0; }

template<class T> void f(T t) {
  auto l1 = []<class U>(U u) requires (n::C<U> && n::ov(U{}) > 0 && requires { u.m(); }) { return u; };
  auto l1h = []<class U> requires (n::C<U> && adl_f(U{}) > 0) (U u) { return u; };
  auto l2 = [&](auto x) { return n::g(1) + n::ov(T{}) + adl_f(t) + n::ft(T{}) + t.m() + T::k + (t + t) + x.m(); };
  auto l2_shape2 = [](auto x) { return n::g(T{}) + x; };
  auto l2_shape2_uncalled = [](auto x) { return n::g(T{}) + x; };
  auto l2_uncalled = [&](auto x) {
    typename T::ty v = n::ov(T{}) + adl_f(t) + n::ft(T{}) + t.m() + T::k + (t + t);
    return v + x;
  };
  auto l3 = [&](auto x) requires (n::C<T> && n::ov(T{}) > 0 && requires { t.m(); }) { return x; };
  auto l3_uncalled = [&](auto x) requires (n::C<T> && n::ov(T{}) > 0) { return x; };
  auto l3h = []<class U> requires (n::C<T> && n::ov(T{}) > 0 && n::ov(U{}) > 0) (U u) { return u; };
  auto l_conv = []<class U>(U u) requires (n::ov(U{}) > 0) { return u; };
  n::A (*fp)(n::A) = l_conv;
  auto l_ret = []<class U = typename T::ty>(U u) -> typename T::ty { return u; };
  (void)l2_shape2_uncalled; (void)l2_uncalled; (void)l3_uncalled; (void)fp;
  l1(t); l1h(t); l2(t); l2_shape2(1); l3(1); l3h(t); l_ret(1);
}
template void f<n::A>(n::A);

void non_templ() {
  auto nl1 = []<class U>(U u) requires (n::C<U> && n::ov(U{}) > 0) { return u; };
  auto nl2 = []<class U> requires (n::C<U> && adl_f(U{}) > 0) (U u) { return u; };
  auto nl3 = []<class U>(U u) requires n::C<int> { return u; };
  nl1(n::A{}); nl2(n::A{}); nl3(1);
}

template<class T> void nested(T t) {
  auto outer = [&](auto x) requires (n::C<T> && n::ov(T{}) > 0) {
    auto inner = [&](auto y) requires (n::C<T> && requires { x.m(); y.m(); }) {
      return n::ov(T{}) + x.m() + y.m();
    };
    return inner(t);
  };
  auto outer_uncalled = [&](auto x) {
    auto inner_uncalled = [&](auto y) {
      typename T::ty v = n::ov(T{}) + t.m();
      return v + x + y;
    };
    (void)inner_uncalled;
    return x;
  };
  (void)outer_uncalled;
  outer(t);
}
template void nested<n::A>(n::A);

template<class T> struct Box {
  int mem_f(int) { return 1; }
  int mem_f(n::A) { return 2; }
  void run(T t) {
    auto bm1 = []<class U> requires (n::C<typename T::ty> && n::ov(U{}) > 0) (U u) { return u; };
    auto bm2 = [this](auto x) { return this->mem_f(T{}) + n::ov(T{}) + x; };
    auto bm3 = [&](auto x) requires (n::C<typename T::ty> && n::ov(T{}) > 0) { return x; };
    (void)bm2;
    bm1(t); bm3(1);
  }
  void run_def(int a = [](auto x) { return n::ov(T{}) + x; }(1)) { (void)a; }
  int dmi = [](auto x) { return n::ov(T{}) + x; }(1);
};
void use_box() {
  Box<n::A> b;
  b.run(n::A{});
  b.run_def();
}
";

fn pat_lambda_call_op(ast: &kiln_ast::Ast, sm: &SourceManager, line: u32) -> kiln_ast::DeclId {
    (1..=ast.exprs.lambdas.len())
        .map(|i| ast.exprs.lambdas.get(kiln_ast::ids::LambdaId::new(i as u32)))
        .find(|l| line_col(sm, l.lbracket).0 == line)
        .and_then(|l| l.call_op)
        .unwrap_or_else(|| panic!("no lambda call_op on line {line}"))
}

fn check_lambda_requires_shapes(
    ast: &kiln_ast::Ast,
    sm: &SourceManager,
    c_decl: kiln_ast::DeclId,
    ov_a: kiln_ast::DeclId,
    adl_a: kiln_ast::DeclId,
    a_m: kiln_ast::DeclId,
    a_ty: kiln_ast::DeclId,
) {
    use kiln_ast::written_refs::{REF_DEPENDENT, RefLookup};

    let t = &ast.written_refs;
    let src = LAMBDA_REQUIRES_AND_ENCLOSING;

    // Trailing requires-clause (`l1`, line 19).
    let call_op = pat_lambda_call_op(ast, sm, 19);
    let concept_ref = entry_at(t, sm, pos_in(src, 19, "C<U>"));
    assert_eq!(t.get(concept_ref).role, RefRole::Concept);
    assert_eq!(t.get(concept_ref).entity, Some(c_decl));
    assert_eq!(t.get(concept_ref).enclosing, Some(call_op));
    assert!(t.enclosed_by(call_op).any(|(id, _)| id == concept_ref));

    let ov_ref = entry_at(t, sm, pos_in(src, 19, "ov("));
    assert_ne!(t.get(ov_ref).flags & REF_DEPENDENT, 0);
    assert_eq!(t.get(ov_ref).enclosing, Some(call_op));
    let fs = t.found_at_definition(ov_ref).expect("closed found set for n::ov");
    assert!(fs.is_closed() && fs.how == RefLookup::Qualified && fs.decls.len() == 2);
    assert_eq!(t.specs_of(ov_ref).map(|(_, r)| r.entity).collect::<Vec<_>>(), vec![Some(ov_a)]);

    let mem_ref = entry_at(t, sm, pos_in(src, 19, "m()"));
    assert_eq!(t.get(mem_ref).enclosing, Some(call_op));
    assert_eq!(t.specs_of(mem_ref).map(|(_, r)| r.entity).collect::<Vec<_>>(), vec![Some(a_m)]);

    // Template-head requires-clause (`l1h`, line 20).
    let head_op = pat_lambda_call_op(ast, sm, 20);
    assert_eq!(t.get(entry_at(t, sm, pos_in(src, 20, "C<U>"))).enclosing, Some(head_op));
    let adl_ref = entry_at(t, sm, pos_in(src, 20, "adl_f("));
    assert_eq!(t.get(adl_ref).enclosing, Some(head_op));
    let fs = t.found_at_definition(adl_ref).expect("ADL found set");
    assert!(fs.adl() && fs.decls.len() == 1);
    assert_eq!(
        t.specs_of(adl_ref).map(|(_, r)| (r.entity, r.how)).collect::<Vec<_>>(),
        vec![(Some(adl_a), RefLookup::Adl)]
    );

    // Enclosing-T trailing & template-head requires-clauses (`l3`, `l3_uncalled`, `l3h`).
    let req_t_op = pat_lambda_call_op(ast, sm, 28);
    assert_eq!(t.get(entry_at(t, sm, pos_in(src, 28, "C<T>"))).enclosing, Some(req_t_op));
    let req_t_call = entry_at(t, sm, pos_in(src, 28, "ov(T"));
    assert_eq!(t.get(req_t_call).enclosing, Some(req_t_op));
    assert_eq!(t.specs_of(req_t_call).map(|(_, r)| r.entity).collect::<Vec<_>>(), vec![Some(ov_a)]);
    let req_t_m = entry_at(t, sm, pos_in(src, 28, "m()"));
    assert_eq!(t.get(req_t_m).enclosing, Some(req_t_op));
    assert_eq!(t.specs_of(req_t_m).map(|(_, r)| r.entity).collect::<Vec<_>>(), vec![Some(a_m)]);

    let uncalled_req_op = pat_lambda_call_op(ast, sm, 29);
    let uncalled_req_call = entry_at(t, sm, pos_in(src, 29, "ov(T"));
    assert_eq!(t.get(uncalled_req_call).enclosing, Some(uncalled_req_op));
    assert_ne!(t.get(uncalled_req_call).flags & REF_DEPENDENT, 0);
    assert!(t.found_at_definition(uncalled_req_call).is_some());
    assert_eq!(t.specs_of(uncalled_req_call).count(), 0, "uncalled requires-clause is deferred");

    let mixed_head_op = pat_lambda_call_op(ast, sm, 30);
    for needle in ["ov(T", "ov(U"] {
        let id = entry_at(t, sm, pos_in(src, 30, needle));
        assert_eq!(t.get(id).enclosing, Some(mixed_head_op));
        assert_eq!(t.specs_of(id).map(|(_, r)| r.entity).collect::<Vec<_>>(), vec![Some(ov_a)]);
    }

    // Conversion-to-function-pointer checks generic lambda's trailing requires-clause.
    let conv_op = pat_lambda_call_op(ast, sm, 31);
    let conv_call = entry_at(t, sm, pos_in(src, 31, "ov(U"));
    assert_eq!(t.get(conv_call).enclosing, Some(conv_op));
    assert_eq!(
        t.specs_of(conv_call).map(|(_, r)| r.entity).collect::<Vec<_>>(),
        vec![Some(ov_a)],
        "generic lambda conversion-to-fn-ptr records SpecRef for trailing requires-clause"
    );

    // Repeated dependent type in template-head default AND trailing return type.
    let ret_op = pat_lambda_call_op(ast, sm, 33);
    let ret_tys: Vec<_> =
        cols_in(src, 33, "::ty", 0).into_iter().map(|(l, c)| (l, c + 2)).collect();
    assert_eq!(ret_tys.len(), 2);
    for at in ret_tys {
        let id = entry_at(t, sm, at);
        assert_eq!(t.get(id).enclosing, Some(ret_op));
        assert_eq!(
            t.specs_of(id).map(|(_, r)| r.entity).collect::<Vec<_>>(),
            vec![Some(a_ty)],
            "both head-default and trailing-return `typename T::ty` at {at:?} get SpecRef"
        );
    }
}

fn check_lambda_context_shapes(
    ast: &kiln_ast::Ast,
    sm: &SourceManager,
    c_decl: kiln_ast::DeclId,
    ov_a: kiln_ast::DeclId,
    adl_a: kiln_ast::DeclId,
    a_m: kiln_ast::DeclId,
    a_ty: kiln_ast::DeclId,
) {
    let t = &ast.written_refs;
    let src = LAMBDA_REQUIRES_AND_ENCLOSING;
    let nested_pat = ast.first(decl_at(ast, sm, pos_in(src, 46, "nested")));
    let box_mem_a = ast.first(decl_at(ast, sm, pos_in(src, 68, "mem_f")));

    // Non-template enclosing function (`nl1`, `nl2`, `nl3`, lines 40-42).
    for (line, needle, want_spec) in
        [(40, "ov(U", Some(ov_a)), (41, "adl_f(U", Some(adl_a)), (42, "C<int>", None)]
    {
        let op = pat_lambda_call_op(ast, sm, line);
        let id = entry_at(t, sm, pos_in(src, line, needle));
        assert_eq!(t.get(id).enclosing, Some(op), "non-template lambda line {line}");
        if let Some(e) = want_spec {
            assert_eq!(t.specs_of(id).map(|(_, r)| r.entity).collect::<Vec<_>>(), vec![Some(e)]);
        } else {
            assert_eq!(t.get(id).role, RefRole::Concept);
            assert_eq!(t.get(id).entity, Some(c_decl));
        }
    }

    // Nested lambdas: called (lines 47-50) and uncalled (lines 53-56).
    assert_eq!(
        t.get(entry_at(t, sm, pos_in(src, 47, "ov(T"))).enclosing,
        Some(pat_lambda_call_op(ast, sm, 47))
    );
    let inner_xm = entry_at(t, sm, pos_in(src, 48, "m(); y"));
    assert_eq!(t.get(inner_xm).enclosing, Some(pat_lambda_call_op(ast, sm, 48)));
    assert_eq!(t.specs_of(inner_xm).map(|(_, r)| r.entity).collect::<Vec<_>>(), vec![Some(a_m)]);

    for (needle, want) in [("ty v", a_ty), ("ov(T", ov_a), ("m();", a_m)] {
        let id = entry_at(t, sm, pos_in(src, 55, needle));
        let specs: Vec<_> = t.specs_of(id).map(|(_, r)| (r.entity, r.spec)).collect();
        assert_eq!(
            specs.len(),
            1,
            "uncalled nested generic lambda `{needle}` gets nested<n::A> row"
        );
        assert_eq!(specs[0].0, Some(want));
        assert_eq!(
            ast.spec_info(specs[0].1).map(|(_, i)| ast.first(i.template)),
            Some(ast.described_template(nested_pat).unwrap_or(nested_pat))
        );
    }

    // Class template member lambdas (lines 70-77): requires-clauses, uncalled body, default arg, DMI.
    let bm1_ty = entry_at(t, sm, pos_in(src, 70, "ty>"));
    assert_eq!(t.get(bm1_ty).enclosing, Some(pat_lambda_call_op(ast, sm, 70)));
    assert_eq!(t.specs_of(bm1_ty).map(|(_, r)| r.entity).collect::<Vec<_>>(), vec![Some(a_ty)]);

    let bm2_mem = entry_at(t, sm, pos_in(src, 71, "mem_f(T"));
    assert_eq!(
        t.specs_of(bm2_mem)
            .map(|(_, r)| r.entity.map(|e| ast.instantiated_from(e).map_or(e, |p| ast.first(p))))
            .collect::<Vec<_>>(),
        vec![Some(box_mem_a)],
        "uncalled generic lambda in Box<T>::run resolves this->mem_f(T{{}})"
    );
    let bm3_call = entry_at(t, sm, pos_in(src, 72, "ov(T"));
    assert_eq!(t.get(bm3_call).enclosing, Some(pat_lambda_call_op(ast, sm, 72)));
    assert_eq!(t.specs_of(bm3_call).map(|(_, r)| r.entity).collect::<Vec<_>>(), vec![Some(ov_a)]);

    // Lambda in a default argument of a class template member function (`run_def`, line 76).
    let def_call = entry_at(t, sm, pos_in(src, 76, "ov(T"));
    assert_eq!(t.get(def_call).enclosing, Some(pat_lambda_call_op(ast, sm, 76)));
    assert_eq!(
        t.specs_of(def_call).map(|(_, r)| r.entity).collect::<Vec<_>>(),
        vec![Some(ov_a)],
        "lambda in Box<T>::run_def default argument resolves n::ov(T{{}})"
    );

    let dmi_call = entry_at(t, sm, pos_in(src, 77, "ov(T"));
    assert_eq!(t.specs_of(dmi_call).map(|(_, r)| r.entity).collect::<Vec<_>>(), vec![Some(ov_a)]);
}

/// WP-3718: written-reference rows for lambda template-head and trailing
/// requires-clauses, enclosing-dependent names in generic lambda bodies
/// (including uncalled lambdas), conversion-function-template constraints,
/// repeated dependent types in trailing return types, non-template functions,
/// nested lambdas, and class template members (`spec/ast.md` §18.3, §18.9,
/// §18.12).
#[test]
fn lambda_requires_and_enclosing_dependent_names() {
    use kiln_ast::written_refs::{REF_DEPENDENT, RefLookup};

    with_ast(LAMBDA_REQUIRES_AND_ENCLOSING, |ast, sm| {
        let t = &ast.written_refs;
        let src = LAMBDA_REQUIRES_AND_ENCLOSING;
        let c_decl = ast.first(decl_at(ast, sm, pos_in(src, 2, "C")));
        let g_a = ast.first(decl_at(ast, sm, pos_in(src, 10, "g")));
        let ov_a = ast.first(decl_at(ast, sm, pos_in(src, 12, "ov")));
        let adl_a = ast.first(decl_at(ast, sm, pos_in(src, 13, "adl_f")));
        let a_m = ast.first(decl_at(ast, sm, pos_in(src, 6, "m")));
        let a_ty = ast.first(decl_at(ast, sm, pos_in(src, 4, "ty")));
        let a_k = ast.first(decl_at(ast, sm, pos_in(src, 5, "k")));
        let a_plus = ast.first(decl_at(ast, sm, pos_in(src, 7, "operator+")));
        let f_pat = ast.first(decl_at(ast, sm, pos_in(src, 18, "f(")));

        check_lambda_requires_shapes(ast, sm, c_decl, ov_a, adl_a, a_m, a_ty);

        // Brief shape-2 input `n::g(T{}) + x` (called line 22, uncalled line 23):
        // `n::g` gets a closed 2-element found set and a SpecRef keyed by `f<n::A>`.
        for (line, expect_plus_spec) in [(22, true), (23, false)] {
            let g_ref = entry_at(t, sm, pos_in(src, line, "g(T"));
            assert_ne!(t.get(g_ref).flags & REF_DEPENDENT, 0);
            let fs = t.found_at_definition(g_ref).expect("closed found set for n::g");
            assert!(fs.is_closed() && fs.how == RefLookup::Qualified && fs.decls.len() == 2);
            let specs: Vec<_> = t.specs_of(g_ref).map(|(_, r)| (r.entity, r.spec)).collect();
            assert_eq!(specs.len(), 1, "shape-2 `n::g(T{{}})` on line {line} gets f<n::A> row");
            assert_eq!(specs[0].0, Some(g_a));
            assert_eq!(
                ast.spec_info(specs[0].1).map(|(_, i)| ast.first(i.template)),
                Some(ast.described_template(f_pat).unwrap_or(f_pat))
            );
            let plus = entry_at(t, sm, pos_in(src, line, "+ x"));
            assert_eq!(t.specs_of(plus).count(), usize::from(expect_plus_spec));
        }

        // Generic lambda body: enclosing-dependent names in UNCALLED `l2_uncalled`
        // get DEPENDENT entries and SpecRef rows keyed by `f<n::A>`, while
        // own-param-dependent names get rows keyed by `operator()<Arg>` only when called.
        let called_x = entry_at(t, sm, pos_in(src, 21, "x.m()"));
        let called_xm = entry_at(t, sm, (21, line_col(sm, t.get(called_x).range.lo).1 + 2));
        let called_specs: Vec<_> = t.specs_of(called_xm).map(|(_, r)| (r.entity, r.spec)).collect();
        assert_eq!(called_specs.len(), 1);
        assert_eq!(called_specs[0].0, Some(a_m));
        assert!(ast.call_op_lambda(called_specs[0].1).is_some(), "own-param keyed by call op spec");

        for (needle, want_entity) in
            [("ty v", a_ty), ("ov(T", ov_a), ("adl_f(t", adl_a), ("m() + T", a_m), ("k + (", a_k)]
        {
            let id = entry_at(t, sm, pos_in(src, 25, needle));
            assert_ne!(t.get(id).flags & REF_DEPENDENT, 0, "uncalled l2 `{needle}` is DEPENDENT");
            let specs: Vec<_> = t.specs_of(id).map(|(_, r)| (r.entity, r.spec)).collect();
            assert_eq!(specs.len(), 1, "uncalled l2 `{needle}` gets f<n::A> row");
            assert_eq!(specs[0].0, Some(want_entity), "uncalled l2 `{needle}` entity");
            assert_eq!(
                ast.spec_info(specs[0].1).map(|(_, i)| ast.first(i.template)),
                Some(ast.described_template(f_pat).unwrap_or(f_pat)),
                "uncalled l2 `{needle}` keyed by enclosing specialization f<n::A>"
            );
        }
        let plus_t = entry_at(t, sm, pos_in(src, 25, "+ t)"));
        assert_eq!(
            t.specs_of(plus_t).map(|(_, r)| r.entity).collect::<Vec<_>>(),
            vec![Some(a_plus)]
        );
        let plus_x = entry_at(t, sm, pos_in(src, 26, "+ x"));
        assert_eq!(t.specs_of(plus_x).count(), 0, "uncalled l2 own-param `+ x` has no spec row");

        check_lambda_context_shapes(ast, sm, c_decl, ov_a, adl_a, a_m, a_ty);
    });
}

/// WP-3718: converting a captureless generic lambda with an unsatisfied
/// trailing requires-clause to a function pointer must be rejected
/// ([expr.prim.lambda.closure]/9).
#[test]
fn generic_lambda_conversion_checks_trailing_requires() {
    let src = "\
namespace n {
  struct A {};
  constexpr int ov(int) { return 1; }
  constexpr int ov(A) { return 2; }
}
template<class T> void f() {
  auto l = []<class U>(U u) requires (n::ov(U{}) == 999) { return u; };
  n::A (*fp)(n::A) = l;
  (void)fp;
}
template void f<n::A>();
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let _ = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert!(
        engine.error_count() > 0,
        "unsatisfied trailing requires-clause on generic lambda conversion must be diagnosed"
    );
}

const TEMPLATE_ID_ADL_SHAPES: &str = "\
namespace n {
struct A {};
template <class T> void h(A);
template <class T> void hb(A);
template <class T> void hu(A);
template <class T> void ff(A);
template <class T> void bu(A);
template <class T> void p0846(A);
template <class T> void operator+(A, A);
template <class T> void operator-(A, A);
}
struct Tag {};
struct Functor { void operator()(n::A) const; };
template <class T> void ff(int);
namespace m { template <class T> void bu(int); }
template <class T> void operator+(Tag, Tag);
struct Base {
  template <class T> static void hb(n::A);
  template <class T> static void hu(n::A);
  template <class T> static void operator()(n::A);
};
template <class U> struct DepBase {};
struct B : Base {
  using Base::hu;
  template <class T> static void h(n::A);
  Functor mv;
  static Functor smv;
  template <class T> static Functor mvt;
  template <class T> void run(T t) {
    h<int>(t);
    h(t);
    hb<int>(t);
    hb(t);
    hu<int>(t);
    hu(t);
    mv(t);
    smv(t);
    mvt<T>(t);
    operator()<int>(t);
    operator()(t);
  }
};
template <class U> struct D : Base, DepBase<U> {
  template <class T> void run(T t) {
    hb<int>(t);
    operator()<int>(t);
  }
};
template <class T> void free_and_block(T t) {
  ff<int>(t);
  ff(t);
  (ff<int>)(t);
  p0846<int>(t);
  p0846(t);
  operator+<int>(t, t);
  (operator+<int>)(t, t);
  operator+(t, t);
  operator-<int>(t, t);
  void bf(int);
  void bf(double);
  bf(t);
  void bg(int);
  bg(t);
  using m::bu;
  bu<int>(t);
  bu(t);
}
";

/// (`line`, `col`, `want_adl`, `want_empty`, `want_dep_base`, `label`).
const TEMPLATE_ID_ADL_CASES: &[(u32, u32, bool, bool, bool, &str)] = &[
    (30, 5, false, false, false, "B::h<int>(t)"),
    (31, 5, false, false, false, "B::h(t)"),
    (32, 5, false, false, false, "Base::hb<int>(t)"),
    (33, 5, false, false, false, "Base::hb(t)"),
    (34, 5, false, false, false, "using Base::hu<int>(t)"),
    (35, 5, false, false, false, "using Base::hu(t)"),
    (39, 5, false, false, false, "Base::operator()<int>(t)"),
    (40, 5, false, false, false, "Base::operator()(t)"),
    (45, 5, false, false, true, "D::hb<int>(t) beside DepBase<U>"),
    (46, 5, false, false, true, "D::operator()<int>(t) beside DepBase<U>"),
    (50, 3, true, false, false, "free ff<int>(t)"),
    (51, 3, true, false, false, "free ff(t)"),
    (52, 4, false, false, false, "parenthesized (ff<int>)(t)"),
    (53, 3, true, true, false, "P0846 empty p0846<int>(t)"),
    (54, 3, true, true, false, "empty p0846(t)"),
    (55, 3, true, false, false, "free operator+<int>(t, t)"),
    (56, 4, false, false, false, "parenthesized (operator+<int>)(t, t)"),
    (57, 3, true, false, false, "free operator+(t, t)"),
    (58, 3, true, true, false, "P0846 empty operator-<int>(t, t)"),
    (61, 3, false, false, false, "block-scope overloaded bf(t)"),
    (65, 3, true, false, false, "block-scope using bu<int>(t)"),
    (66, 3, true, false, false, "block-scope using bu(t)"),
];

/// WP-3785: unqualified calls with explicit template arguments compute both
/// the AST `UnresolvedLookupExpr` ADL bit and the written-reference
/// `found_at_definition` ADL / `+base` flags identically to plain names
/// ([basic.lookup.argdep]/1–3, [temp.names]/3).
#[test]
fn unqualified_template_id_adl_flags() {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::written_refs::{FOUND_DEPENDENT_BASE, REF_DEPENDENT, RefLookup};

    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", TEMPLATE_ID_ADL_SHAPES.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx23, written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source compiles");
    let ast = &tu.ast;
    let t = &ast.written_refs;

    // Collect every UnresolvedLookupExpr by source line:col.
    let mut ules: std::collections::BTreeMap<LineCol, kiln_ast::ExprId> =
        std::collections::BTreeMap::new();
    for raw in 1..ast.exprs.len() {
        let e = kiln_ast::ExprId::new(raw as u32);
        if ast.exprs.get(e).kind() == ExprKind::UnresolvedLookupExpr {
            let lc = line_col(&sm, ast.exprs.get(e).loc());
            ules.insert(lc, e);
        }
    }

    for &(line, col, want_adl, want_empty, want_dep_base, label) in TEMPLATE_ID_ADL_CASES {
        let at = (line, col);
        let e = *ules.get(&at).unwrap_or_else(|| panic!("missing ULE for {label} at {at:?}"));
        let got_adl = ast.exprs.get(e).aux() != 0;
        assert_eq!(got_adl, want_adl, "AST ULE adl bit mismatch for {label} at {at:?}");
        assert_eq!(
            ast.unresolved_decls(e).is_empty(),
            want_empty,
            "AST ULE empty mismatch for {label} at {at:?}"
        );
        let id = entry_at(t, &sm, at);
        let r = t.get(id);
        assert_ne!(r.flags & REF_DEPENDENT, 0, "expected DEPENDENT entry for {label} at {at:?}");
        let set = t
            .found_at_definition(id)
            .unwrap_or_else(|| panic!("missing found_at_definition for {label} at {at:?}"));
        assert_eq!(set.adl(), want_adl, "written_refs ADL flag mismatch for {label} at {at:?}");
        assert_eq!(
            set.decls.is_empty(),
            want_empty,
            "written_refs decls empty mismatch for {label} at {at:?}"
        );
        assert_eq!(
            set.flags & FOUND_DEPENDENT_BASE != 0,
            want_dep_base,
            "written_refs +base flag mismatch for {label} at {at:?}"
        );
        assert_eq!(
            set.how,
            RefLookup::Unqualified,
            "expected Unqualified how for {label} at {at:?}"
        );
    }

    // Member variable template `mvt<T>(t)`: ULE with `adl == false`, while its
    // written-ref entry resolves directly to the unique `VarTemplate`.
    {
        let at = (38, 5);
        let e = *ules.get(&at).expect("missing ULE for B::mvt<T>(t)");
        assert_eq!(ast.exprs.get(e).aux(), 0, "member var template ULE must have adl=false");
        let id = entry_at(t, &sm, at);
        let r = t.get(id);
        assert_eq!(r.flags & REF_DEPENDENT, 0, "var template resolves to its VarTemplate");
        assert!(t.found_at_definition(id).is_none());
    }

    // Member variables (`mv(t)`, `smv(t)`) and single block-scope function
    // declaration (`bg(t)`) resolve directly without ADL or ULE.
    for &(line, col, label) in &[
        (36, 5, "member var mv(t)"),
        (37, 5, "static member var smv(t)"),
        (63, 3, "single block-scope fn bg(t)"),
    ] {
        let at = (line, col);
        assert!(!ules.contains_key(&at), "unexpected ULE for {label} at {at:?}");
        let id = entry_at(t, &sm, at);
        let r = t.get(id);
        assert_eq!(r.flags & REF_DEPENDENT, 0, "expected resolved entry for {label} at {at:?}");
        assert!(
            t.found_at_definition(id).is_none(),
            "resolved entry must have no found_at_definition for {label} at {at:?}"
        );
    }
}

const SPEC_OPER_ADL_UNCONVERTED_SRC: &str = "\
struct B { int v; };
namespace n1 { struct D1 : B {}; }
bool operator==(B, B) { return true; }
int operator+(B, B) { return 1; }
int operator-(B) { return 1; }
bool operator!(B) { return true; }
int operator++(B) { return 1; }
int operator++(B, int) { return 1; }
B &operator+=(B &a, B) { return a; }
int operator-=(B, B) { return 1; }

namespace n2 { struct X {}; }
struct W { W(n2::X) {} };
bool operator==(W, W) { return true; }

namespace n3 {
struct Sub {
  int operator[](int) const { return 0; }
  int operator()(int) const { return 0; }
  B *operator->() { return &b; }
  B b;
};
}

struct BaseOrd {};
bool operator<(BaseOrd, int) { return true; }
namespace n4 {
struct DerivedOrd : BaseOrd {};
struct C : B {};
DerivedOrd operator<=>(B, B) { return {}; }
bool operator==(B, int) { return true; }
}

struct BiBase { operator int() const { return 1; } };
namespace n5 { struct BiDer : BiBase {}; }

namespace n6 {
struct D6 : B {};
int operator*(B, B) { return 7; }
}

namespace std {
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> {
  static coroutine_handle from_address(void *) noexcept { return {}; }
};
template <class P> struct coroutine_handle {
  static coroutine_handle from_address(void *) noexcept { return {}; }
  operator coroutine_handle<void>() const noexcept { return {}; }
};
template <class R, class...> struct coroutine_traits {
  using promise_type = typename R::promise_type;
};
}
struct Suspend {
  bool await_ready() noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) noexcept {}
  void await_resume() noexcept {}
};
struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    Suspend initial_suspend() noexcept { return {}; }
    Suspend final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
Suspend operator co_await(B) { return {}; }

template <class T> auto dep_eq(T x) { return x == x; }          // L71
template <class T> auto dep_add(T x) { return x + x; }          // L72
template <class T> auto dep_eq_w(T x) { return x == x; }        // L73
template <class T> auto dep_neg(T x) { return -x; }             // L74
template <class T> auto dep_not(T x) { return !x; }             // L75
template <class T> auto dep_preinc(T x) { return ++x; }         // L76
template <class T> auto dep_postinc(T x) { return x++; }        // L77
template <class T> auto dep_addassign(B &a, T y) { a += y; return a; } // L78
template <class T> auto dep_subassign_list(T a) { return a -= {1}; } // L79
template <class T> auto dep_sub(T x) { return x[0]; }           // L80
template <class T> auto dep_call(T x) { return x(0); }          // L81
template <class T> auto dep_arrow(T x) { return x->v; }         // L82
template <class T> auto dep_ne(T x) { return x != x; }          // L83
template <class T> auto dep_rev(T x) { return 1 == x; }         // L84
template <class T> auto dep_lt(T x) { return x < x; }           // L85
template <class... Ts> auto dep_fold(Ts... xs) { return (xs + ...); } // L86
template <class T> auto dep_bi(T x) { return x + 1; }           // L87
template <class U, class T> auto dep_cast(T x) { return U(x) == U(x); } // L88
template <class T> auto dep_mul(T x) { return x * x; }          // L89
template <class T> Task dep_coawait(T x) { co_await x; }        // L90

Task main_coawait(n1::D1 d) { co_await d; }                     // L92

void use(B b, n1::D1 d, n2::X x, n3::Sub s, n4::C c, n5::BiDer bd, n6::D6 d6) {
  (void)dep_eq(d);              (void)(d == d);                 // L95
  (void)dep_add(d);             (void)(d + d);                  // L96
  (void)dep_eq_w(x);            (void)(x == x);                 // L97
  (void)dep_neg(d);             (void)(-d);                     // L98
  (void)dep_not(d);             (void)(!d);                     // L99
  (void)dep_preinc(d);          (void)(++d);                    // L100
  (void)dep_postinc(d);         (void)(d++);                    // L101
  (void)dep_addassign(b, d);    (void)(b += d);                 // L102
  (void)dep_subassign_list(d);  (void)(d -= {1});               // L103
  (void)dep_sub(s);             (void)(s[0]);                   // L104
  (void)dep_call(s);            (void)(s(0));                   // L105
  (void)dep_arrow(s);           (void)(s->v);                   // L106
  (void)dep_ne(d);              (void)(d != d);                 // L107
  (void)dep_rev(c);             (void)(1 == c);                 // L108
  (void)dep_lt(c);              (void)(c < c);                  // L109
  (void)dep_fold(d, d);                                         // L110
  (void)dep_bi(bd);             (void)(bd + 1);                 // L111
  (void)dep_cast<B>(d);         (void)(B(d) == B(d));           // L112
  (void)dep_mul(d6);            (void)(d6 * d6);                // L113
  (void)dep_coawait(d);                                         // L114
}
";

/// WP-3789 (spec/ast.md §18.13.7): a specialization's operator row must compute
/// its ADL associated set (`adl_ns`, `adl_cls`, `adl_enum`) on the unconverted
/// substituted operands, matching the main-table entry for a non-dependent
/// operator with the same operand types across every operator form.
#[test]
fn spec_operator_adl_set_matches_main_on_unconverted_operands() {
    use kiln_ast::written_refs::{AdlSet, RefLookup, WrittenRefId};

    let sm = SourceManager::new();
    let file =
        sm.add_virtual("t.cpp", SPEC_OPER_ADL_UNCONVERTED_SRC.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source compiles cleanly");

    let ast = &tu.ast;
    let t = &ast.written_refs;

    let opers_on = |line: u32| -> Vec<WrittenRefId> {
        t.iter()
            .filter(|&(_, r)| r.role == RefRole::Operator && line_col(&sm, r.range.lo).0 == line)
            .map(|(id, _)| id)
            .collect()
    };

    let adl_parts = |s: Option<&AdlSet>| {
        s.map(|a| (a.namespaces().to_vec(), a.classes().to_vec(), a.enums().to_vec()))
    };

    let pairs: &[(&str, u32, u32, usize, bool)] = &[
        ("binary ==", 71, 95, 1, true),
        ("binary +", 72, 96, 1, true),
        ("converting-ctor ==", 73, 97, 1, true),
        ("unary -", 74, 98, 1, true),
        ("unary !", 75, 99, 1, true),
        ("prefix ++", 76, 100, 1, true),
        ("postfix ++", 77, 101, 1, true),
        ("compound += (rhs derived-to-base)", 78, 102, 1, true),
        // `act_on_assign_list` does not yet attach a definition-context found set
        // (separate from ADL unconverted operands), so compare ADL sets directly.
        ("compound -= (braced rhs)", 79, 103, 1, false),
        ("member []", 80, 104, 1, true),
        ("member ()", 81, 105, 1, true),
        ("member ->", 82, 106, 1, true),
        ("rewritten !=", 83, 107, 1, true),
        ("reversed ==", 84, 108, 1, true),
        ("rewritten < (spaceship + by-value <)", 85, 109, 2, true),
        ("fold +", 86, 96, 1, true),
        ("builtin + (udc)", 87, 111, 1, true),
        ("explicit cast U(x) == U(x)", 88, 112, 1, true),
        ("adl-only *", 89, 113, 1, true),
        ("co_await", 90, 92, 1, true),
    ];
    for &(label, spec_line, main_line, expect_rows, check_how) in pairs {
        let spec_entries = opers_on(spec_line);
        assert_eq!(spec_entries.len(), 1, "{label}: one dependent operator entry on L{spec_line}");
        let spec_rows: Vec<_> = t.specs_of(spec_entries[0]).map(|(_, r)| *r).collect();
        let main_entries = opers_on(main_line);
        assert_eq!(spec_rows.len(), expect_rows, "{label}: spec row count");
        assert_eq!(main_entries.len(), expect_rows, "{label}: main entry count");
        for i in 0..expect_rows {
            let sr = &spec_rows[i];
            let mr = t.get(main_entries[i]);
            if check_how {
                assert_eq!(sr.how, mr.how, "{label}[{i}]: how mismatch (spec vs main)");
            }
            assert_eq!(
                adl_parts(t.spec_adl_set(sr)),
                adl_parts(t.adl_set(main_entries[i])),
                "{label}[{i}]: ADL set mismatch (spec vs main)"
            );
        }
    }

    // Extra spot checks: converting-ctor `==` must stay Unqualified (not Both)
    // with only `n2`/`n2::X`, member-only ops have `None` ADL, `U(x) == U(x)`
    // with `U = B` keeps only `::`/`B`, and `co_await` includes `n1`/`n1::D1`
    // (not only `B`).
    let eq_w_spec = t.specs_of(opers_on(73)[0]).next().expect("dep_eq_w spec").1;
    assert_eq!(eq_w_spec.how, RefLookup::Unqualified);
    assert_eq!(
        t.spec_adl_set(eq_w_spec).map(|a| (a.namespaces().len(), a.classes().len())),
        Some((1, 1)),
        "converting-ctor == must have only [n2] and [n2::X]"
    );

    for (label, line) in [("[]", 80), ("()", 81), ("->", 82)] {
        let r = t.specs_of(opers_on(line)[0]).next().expect(label).1;
        assert_eq!(r.how, RefLookup::Member, "{label}");
        assert!(t.spec_adl_set(r).is_none(), "{label} must have no ADL set");
    }

    let cast_spec = t.specs_of(opers_on(88)[0]).next().expect("dep_cast spec").1;
    assert_eq!(
        t.spec_adl_set(cast_spec).map(|a| (a.namespaces().len(), a.classes().len())),
        Some((1, 1)),
        "explicit U(x) == U(x) with U=B must have only [::] and [B]"
    );

    let coawait_spec = t.specs_of(opers_on(90)[0]).next().expect("dep_coawait spec").1;
    assert_eq!(
        t.spec_adl_set(coawait_spec).map(|a| (a.namespaces().len(), a.classes().len())),
        Some((2, 2)),
        "co_await on n1::D1 must have [n1, ::] and [n1::D1, B]"
    );
}

const COAWAIT_ADL_SRC: &str = "\
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept { return {}; } void *address() const noexcept { return nullptr; } };
template <class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void *) noexcept { return {}; } };
}
struct Ready {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
namespace d {
struct Aw {};
struct PlainAw {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 1; }
};
}
namespace x {
struct X {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 2; }
};
}
namespace y {
struct Y {};
Ready operator co_await(Y);
}
namespace m {
struct M { Ready operator co_await() const { return {}; } };
}
struct task {
  struct promise_type {
    task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    x::X await_transform(d::Aw) { return {}; }
    y::Y await_transform(int) { return {}; }
    m::M await_transform(long) { return {}; }
    x::X yield_value(d::Aw) { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
struct plain_task {
  struct promise_type {
    plain_task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
task direct_transformed() {
  co_await d::Aw{};
  co_await 1;
  co_await 1L;
  co_yield d::Aw{};
}
plain_task direct_plain() {
  co_await d::PlainAw{};
}
template <class T> task cot(T t) { co_await t; }
task x2 = cot(d::Aw{});
task x3 = cot(1);
task x4 = cot(1L);
";

/// WP-3790 + WP-3791: `co_await` rows carry their operator ADL set (computed after
/// `await_transform`, matching the token-less `OperatorCoAwait` row), including
/// `how=member` rows (WP-3791), and a plain non-dependent `co_await` with no
/// `operator co_await` applied gets a `REF_BUILTIN` entry carrying that ADL set.
/// `co_yield` has no main-table or spec-table token entry (its `yield_value` and
/// implicit `operator co_await` live in the token-less table).
#[test]
fn coawait_builtin_and_spec_adl_through_the_api() {
    use kiln_ast::written_refs::{
        REF_BUILTIN, REF_DEPENDENT, REF_UNRESOLVED, RefLookup, SPEC_BUILTIN, TokenLessRole,
    };
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", COAWAIT_ADL_SRC.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "unexpected errors");
    let ast = &tu.ast;
    let t = &ast.written_refs;
    let dump = t.dump(ast, &sm, Some(file));
    let adl_names = |set: &kiln_ast::written_refs::AdlSet| -> (Vec<String>, Vec<String>) {
        let q = |d| {
            let mut s = String::new();
            kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut s);
            s
        };
        (
            set.namespaces().iter().map(|&d| q(d)).collect(),
            set.classes().iter().map(|&d| q(d)).collect(),
        )
    };
    let check_builtin = |pos: (u32, u32), ns: &str, cls: &str| {
        let (id, r) = t
            .iter()
            .find(|(_, r)| r.role == RefRole::Operator && line_col(&sm, r.range.lo) == pos)
            .unwrap_or_else(|| panic!("missing REF_BUILTIN co_await entry at {pos:?}:\n{dump}"));
        assert!(r.entity.is_none());
        assert_eq!((r.flags & REF_BUILTIN, r.flags & REF_UNRESOLVED), (REF_BUILTIN, 0));
        assert_eq!(r.how, RefLookup::Builtin);
        assert_eq!(
            adl_names(t.adl_set(id).expect("ADL set on REF_BUILTIN co_await")),
            (vec![ns.to_owned()], vec![cls.to_owned()])
        );
    };

    // 1. Non-dependent plain `co_await d::Aw{}` (transformed to `x::X`) and `co_await d::PlainAw{}`.
    check_builtin((57, 3), "x", "x::X");
    check_builtin((63, 3), "d", "d::PlainAw");

    // 2. Non-dependent `co_await 1` (ADL `y::operator co_await`) and `co_await 1L` (member `m::M`).
    let co_tr_adl = entry_at(t, &sm, (58, 3));
    assert_eq!(t.get(co_tr_adl).how, RefLookup::Adl);
    assert_eq!(
        adl_names(t.adl_set(co_tr_adl).expect("ADL set on co_await 1")),
        (vec!["y".to_owned()], vec!["y::Y".to_owned()])
    );
    let co_tr_mem = entry_at(t, &sm, (59, 3));
    assert_eq!(t.get(co_tr_mem).how, RefLookup::Member);
    assert_eq!(
        adl_names(t.adl_set(co_tr_mem).expect("ADL set on member co_await 1L (WP-3791)")),
        (vec!["m".to_owned()], vec!["m::M".to_owned()])
    );

    // 3. `co_yield d::Aw{}`: no main-table operator entry; token-less `OperatorCoAwait` carries `{x, x::X}`.
    assert!(
        t.iter().all(|(_, r)| line_col(&sm, r.range.lo) != (60, 3)),
        "co_yield must not record a main-table operator entry:\n{dump}"
    );
    let yield_tl = ast
        .token_less_selections()
        .find(|r| r.role == TokenLessRole::OperatorCoAwait && line_col(&sm, r.loc) == (60, 3))
        .expect("token-less OperatorCoAwait for co_yield");
    assert_eq!(yield_tl.how, RefLookup::Builtin);
    assert_eq!(
        adl_names(ast.token_less_adl_set(yield_tl).expect("ADL set on co_yield token-less row")),
        (vec!["x".to_owned()], vec!["x::X".to_owned()])
    );

    // 4. Dependent `co_await t` in `cot`: `SPEC_BUILTIN` (`cot<d::Aw>`), ADL (`cot<int>`), Member (`cot<long>`).
    let dep = entry_at(t, &sm, (65, 36));
    assert_eq!(t.get(dep).flags & REF_DEPENDENT, REF_DEPENDENT);
    let specs: Vec<_> = t.specs_of(dep).map(|(_, s)| *s).collect();
    assert_eq!(specs.len(), 3, "expected 3 spec rows for cot:\n{dump}");

    let bi_spec = specs.iter().find(|s| s.flags & SPEC_BUILTIN != 0).expect("SPEC_BUILTIN row");
    assert!(bi_spec.entity.is_none());
    assert_eq!(bi_spec.how, RefLookup::Builtin);
    let bi_adl = bi_spec.adl.map_or_else(
        || panic!("missing ADL set on SPEC_BUILTIN co_await row:\n{dump}"),
        |id| t.adl_set_of(id),
    );
    assert_eq!(adl_names(bi_adl), (vec!["x".to_owned()], vec!["x::X".to_owned()]));
    let tl_bi = ast
        .token_less_selections()
        .find(|r| {
            r.role == TokenLessRole::OperatorCoAwait
                && r.spec == Some(bi_spec.spec)
                && line_col(&sm, r.loc) == (65, 36)
        })
        .expect("matching token-less OperatorCoAwait for cot<d::Aw>");
    assert_eq!(ast.token_less_adl_set(tl_bi), Some(bi_adl));

    let adl_spec = specs.iter().find(|s| s.how == RefLookup::Adl).expect("ADL spec row");
    assert_eq!(
        adl_names(t.adl_set_of(adl_spec.adl.expect("ADL set on cot<int>"))),
        (vec!["y".to_owned()], vec!["y::Y".to_owned()])
    );
    let mem_spec = specs.iter().find(|s| s.how == RefLookup::Member).expect("Member spec row");
    assert_eq!(
        adl_names(t.adl_set_of(mem_spec.adl.expect("ADL set on member cot<long> (WP-3791)"))),
        (vec!["m".to_owned()], vec!["m::M".to_owned()])
    );
}

/// spec/ast.md §18.13.1 & §18.13.7 (WP-3791) through the API:
/// - Member operator rows in both the main table and the spec table carry the
///   non-member ADL associated set for every operator except `=`, `[]`, `()`
///   and `->` (which run no non-member lookup and carry `None`).
/// - No-entry forms (fundamental operands, non-overloadable operators, `=` on
///   an enum, `int = class`, `int = enum`, `p[enum]`, `enum[p]`, `&C::m`,
///   normal/pointer calls, built-in `p->m`, constraint spine `&&`/`||`) record
///   no `operator` entry.
/// - Built-in forms where overload resolution DOES run (enum `,`, `&&`, `||`,
///   unary `&`, `i += c`, `i += e`, `++r`, `mp ->* pm`, `p[c]`, `sp[0]`, and
///   plain `co_await` on a class awaitable per WP-3790) DO record a
///   `REF_BUILTIN` entry (with ADL set except for member-only `[]`).
const MEMBER_OPER_ADL_SRC: &str = "\
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept { return {}; } void *address() const noexcept { return nullptr; } };
template <class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void *) noexcept { return {}; } };
}
struct Ready { bool await_ready() const noexcept { return true; } void await_suspend(std::coroutine_handle<>) const noexcept {} int await_resume() const noexcept { return 1; } };
struct Tag {};
namespace n2 {
struct Ord { bool operator<(int) const { return true; } };
struct DTag : Tag {};
}
struct B {
  int v;
  bool operator==(B) const { return true; }
  bool operator==(Tag) const { return true; }
  n2::Ord operator<=>(B) const { return {}; }
  int operator+(B) const { return 1; }
  int operator-() const { return 1; }
  int operator++(int) { return 1; }
  B &operator+=(B) { return *this; }
  int operator->*(Tag) const { return 1; }
  Ready operator co_await() const { return {}; }
  B &operator=(B) { return *this; }
  int operator[](int) const { return 1; }
  int operator()(int) const { return 1; }
  B *operator->() { return this; }
};
namespace n1 {
struct D1 : B {};
enum E { A = 0, B_E = 1 };
struct C { int x; operator int() const { return 1; } };
struct Ref { int x = 0; operator int&() { return x; } };
struct Ptr { int a[2] = {1, 2}; operator int*() { return a; } };
struct MPtr { C c; operator C*() { return &c; } };
struct M { C c; };
}
struct Task { struct promise_type { Task get_return_object() { return {}; } Ready initial_suspend() noexcept { return {}; } Ready final_suspend() noexcept { return {}; } void return_void() {} void unhandled_exception() {} }; };
template <class T> concept Tru = true;
template <class T> requires (Tru<T> && Tru<T>) int constrained(T) { return 0; }
template <class T, class U> auto dep_eq(T x, U y) { return x == y; }
template <class T, class U> auto dep_ne(T x, U y) { return x != y; }
template <class T, class U> auto dep_rev(T x, U y) { return x == y; }
template <class T, class U> auto dep_lt(T x, U y) { return x < y; }
template <class T, class U> auto dep_add(T x, U y) { return x + y; }
template <class T> auto dep_neg(T x) { return -x; }
template <class T> auto dep_postinc(T x) { return x++; }
template <class T, class U> auto dep_addassign(T &x, U y) { return x += y; }
template <class T, class U> auto dep_pm(T x, U y) { return x ->* y; }
template <class T> Task dep_coawait(T x) { co_await x; }
template <class T, class U> auto dep_assign(T &x, U y) { return x = y; }
template <class T> auto dep_sub(T x) { return x[0]; }
template <class T> auto dep_call(T x) { return x(0); }
template <class T> auto dep_arrow(T x) { return x->v; }
void fn(n1::C) {}
void (*fp)(n1::C) = fn;
Task direct_coro(n1::D1 d, Ready r) {
  co_await d;
  co_await r;
}
void f(B b, n1::D1 d, n2::DTag dt) {
  (void)(b == d);
  (void)(b != d);
  (void)(dt == b);
  (void)(b < d);
  (void)(b + d);
  (void)(-d);
  (void)(d++);
  (void)(b += d);
  (void)(d ->* dt);
  (void)(b = d);
  (void)(d[0]);
  (void)(d(0));
  (void)(d->v);
  (void)dep_eq(b, d);
  (void)dep_ne(b, d);
  (void)dep_rev(dt, b);
  (void)dep_lt(b, d);
  (void)dep_add(b, d);
  (void)dep_neg(d);
  (void)dep_postinc(d);
  (void)dep_addassign(b, d);
  (void)dep_pm(d, dt);
  (void)dep_coawait(d);
  (void)dep_assign(b, d);
  (void)dep_sub(d);
  (void)dep_call(d);
  (void)dep_arrow(d);
  (void)constrained(b);
  n1::E e1 = n1::A, e2 = n1::B_E;
  n1::C c{};
  n1::Ref rf{};
  n1::Ptr sp{};
  n1::MPtr mp{};
  int i = 0;
  int arr[2] = {1, 2};
  int *p = arr;
  n1::C *cp = &c;
  int n1::C::*pm = &n1::C::x;
  (void)(1 + 2);
  (void)(c ? 1 : 2);
  (void)(c.*pm);
  e1 = e2;
  i = c;
  i = e1;
  (void)p[e1];
  (void)e1[p];
  (void)&n1::M::c;
  fn(c);
  fp(c);
  (void)cp->x;
  (void)(e1, e2);
  (void)(e1 && e2);
  (void)(e1 || e2);
  (void)&e1;
  (void)p[c];
  (void)sp[0];
  i += c;
  i += e1;
  ++rf;
  (void)(mp ->* pm);
}
";

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers main, spec, member-only, no-entry, and builtin operator cases"
)]
fn member_operator_adl_sets_and_no_entry_forms() {
    use kiln_ast::written_refs::{REF_BUILTIN, REF_DEPENDENT, RefLookup};

    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", MEMBER_OPER_ADL_SRC.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source compiles");
    let ast = &tu.ast;
    let t = &ast.written_refs;

    let name_of = |d: kiln_ast::DeclId| -> String {
        if d == ast.tu {
            return "::".to_owned();
        }
        let n = ast.decls.get(d).name();
        n.as_ident().map(|s| interner.as_str(s).to_owned()).unwrap_or_default()
    };
    let set_names =
        |s: &kiln_ast::written_refs::AdlSet| -> (Vec<String>, Vec<String>, Vec<String>) {
            (
                s.namespaces().iter().map(|&d| name_of(d)).collect(),
                s.classes().iter().map(|&d| name_of(d)).collect(),
                s.enums().iter().map(|&d| name_of(d)).collect(),
            )
        };
    let op_entries_on_line = |line: u32| -> Vec<kiln_ast::written_refs::WrittenRefId> {
        t.iter()
            .filter(|&(_, r)| r.role == RefRole::Operator && line_col(&sm, r.range.lo).0 == line)
            .map(|(id, _)| id)
            .collect()
    };

    // Main-table member operators that MUST carry the non-member ADL set.
    let main_with_adl: &[(u32, &[&str], &[&str], &str)] = &[
        (58, &["n1", "::"], &["D1", "B"], "co_await d"),
        (62, &["::", "n1"], &["B", "D1"], "b == d"),
        (63, &["::", "n1"], &["B", "D1"], "b != d (rewritten)"),
        (64, &["n2", "::"], &["DTag", "Tag", "B"], "dt == b (reversed)"),
        (66, &["::", "n1"], &["B", "D1"], "b + d"),
        (67, &["n1", "::"], &["D1", "B"], "-d"),
        (68, &["n1", "::"], &["D1", "B"], "d++"),
        (69, &["::", "n1"], &["B", "D1"], "b += d"),
        (70, &["n1", "::", "n2"], &["D1", "B", "DTag", "Tag"], "d ->* dt"),
    ];
    for &(line, want_ns, want_cls, label) in main_with_adl {
        let ids = op_entries_on_line(line);
        assert_eq!(ids.len(), 1, "expected 1 operator entry on line {line} ({label})");
        let id = ids[0];
        assert_eq!(t.get(id).how, RefLookup::Member, "{label}: expected how=member");
        let adl = t.adl_set(id).unwrap_or_else(|| panic!("{label}: expected non-None ADL set"));
        let (ns, cls, en) = set_names(adl);
        assert_eq!(ns, want_ns, "{label}: namespaces mismatch");
        assert_eq!(cls, want_cls, "{label}: classes mismatch");
        assert!(en.is_empty(), "{label}: unexpected enums {en:?}");
    }

    // Rewritten `b < d` (line 65): two member entries (`B::operator<=>` and `n2::Ord::operator<`).
    {
        let ids = op_entries_on_line(65);
        assert_eq!(ids.len(), 2, "b < d should have two rewritten member entries");
        assert_eq!(t.get(ids[0]).how, RefLookup::Member);
        assert_eq!(t.get(ids[1]).how, RefLookup::Member);
        let (ns0, cls0, _) = set_names(t.adl_set(ids[0]).expect("b < d first ADL set"));
        assert_eq!(ns0, &["::", "n1"]);
        assert_eq!(cls0, &["B", "D1"]);
        let (ns1, cls1, _) = set_names(t.adl_set(ids[1]).expect("b < d second ADL set"));
        assert_eq!(ns1, &["n2"]);
        assert_eq!(cls1, &["Ord"]);
    }

    // Main-table member-only operators (`=`, `[]`, `()`, `->`): NO ADL set.
    for &(line, label) in &[(71, "b = d"), (72, "d[0]"), (73, "d(0)"), (74, "d->v")] {
        let ids = op_entries_on_line(line);
        assert_eq!(ids.len(), 1, "expected 1 operator entry on line {line} ({label})");
        assert_eq!(t.get(ids[0]).how, RefLookup::Member, "{label}");
        assert!(t.adl_set(ids[0]).is_none(), "{label}: member-only operator must have no ADL set");
    }

    // Spec-table member operators that MUST carry the non-member ADL set.
    let spec_with_adl: &[(u32, &[&str], &[&str], &str)] = &[
        (41, &["::", "n1"], &["B", "D1"], "dep_eq"),
        (42, &["::", "n1"], &["B", "D1"], "dep_ne"),
        (43, &["n2", "::"], &["DTag", "Tag", "B"], "dep_rev"),
        (45, &["::", "n1"], &["B", "D1"], "dep_add"),
        (46, &["n1", "::"], &["D1", "B"], "dep_neg"),
        (47, &["n1", "::"], &["D1", "B"], "dep_postinc"),
        (48, &["::", "n1"], &["B", "D1"], "dep_addassign"),
        (49, &["n1", "::", "n2"], &["D1", "B", "DTag", "Tag"], "dep_pm"),
        (50, &["n1", "::"], &["D1", "B"], "dep_coawait"),
    ];
    for &(line, want_ns, want_cls, label) in spec_with_adl {
        let ids = op_entries_on_line(line);
        assert_eq!(ids.len(), 1, "expected 1 dependent entry on line {line} ({label})");
        assert_ne!(t.get(ids[0]).flags & REF_DEPENDENT, 0, "{label}");
        let rows: Vec<_> = t.specs_of(ids[0]).map(|(_, r)| r).collect();
        assert_eq!(rows.len(), 1, "{label}: expected 1 spec row");
        assert_eq!(rows[0].how, RefLookup::Member, "{label}");
        let adl = t.spec_adl_set(rows[0]).unwrap_or_else(|| panic!("{label}: expected spec ADL"));
        let (ns, cls, en) = set_names(adl);
        assert_eq!(ns, want_ns, "{label}: spec namespaces mismatch");
        assert_eq!(cls, want_cls, "{label}: spec classes mismatch");
        assert!(en.is_empty(), "{label}: unexpected enums {en:?}");
    }

    // Spec-table `dep_lt` (line 44): two member rows.
    {
        let ids = op_entries_on_line(44);
        assert_eq!(ids.len(), 1);
        let rows: Vec<_> = t.specs_of(ids[0]).map(|(_, r)| r).collect();
        assert_eq!(rows.len(), 2, "dep_lt should have two rewritten member rows");
        let (ns0, cls0, _) = set_names(t.spec_adl_set(rows[0]).expect("dep_lt row 0 ADL"));
        assert_eq!(ns0, &["::", "n1"]);
        assert_eq!(cls0, &["B", "D1"]);
        let (ns1, cls1, _) = set_names(t.spec_adl_set(rows[1]).expect("dep_lt row 1 ADL"));
        assert_eq!(ns1, &["n2"]);
        assert_eq!(cls1, &["Ord"]);
    }

    // Spec-table member-only operators (`=`, `[]`, `()`, `->`): NO ADL set.
    for &(line, label) in
        &[(51, "dep_assign"), (52, "dep_sub"), (53, "dep_call"), (54, "dep_arrow")]
    {
        let ids = op_entries_on_line(line);
        assert_eq!(ids.len(), 1, "{label}");
        let rows: Vec<_> = t.specs_of(ids[0]).map(|(_, r)| r).collect();
        assert_eq!(rows.len(), 1, "{label}");
        assert_eq!(rows[0].how, RefLookup::Member, "{label}");
        assert!(t.spec_adl_set(rows[0]).is_none(), "{label}: must have no spec ADL set");
    }

    // No-entry forms (spec/ast.md §18.13.1): zero `operator` entries on these lines.
    for &(line, label) in &[
        (40, "constraint spine &&"),
        (100, "1 + 2"),
        (101, "c ? 1 : 2"),
        (102, "c.*pm"),
        (103, "enum = enum"),
        (104, "int = class"),
        (105, "int = enum"),
        (106, "p[enum]"),
        (107, "enum[p]"),
        (108, "&n1::M::c"),
        (109, "fn(c)"),
        (110, "fp(c)"),
        (111, "cp->x"),
    ] {
        let ids = op_entries_on_line(line);
        assert!(ids.is_empty(), "{label} (line {line}) must record no operator entry, got {ids:?}");
    }

    // Built-in forms where overload resolution DOES run (must record REF_BUILTIN).
    for &(line, has_adl, label) in &[
        (59, true, "plain co_await without operator co_await (WP-3790)"),
        (112, true, "(e1, e2)"),
        (113, true, "e1 && e2"),
        (114, true, "e1 || e2"),
        (115, true, "&e1"),
        (116, false, "p[c]"),
        (117, false, "sp[0]"),
        (118, true, "i += c"),
        (119, true, "i += e1"),
        (120, true, "++rf"),
        (121, true, "mp ->* pm"),
    ] {
        let ids = op_entries_on_line(line);
        assert_eq!(ids.len(), 1, "{label} (line {line}) must record 1 builtin operator entry");
        let r = t.get(ids[0]);
        assert_eq!(r.flags & REF_BUILTIN, REF_BUILTIN, "{label}");
        assert_eq!(r.how, RefLookup::Builtin, "{label}");
        assert_eq!(t.adl_set(ids[0]).is_some(), has_adl, "{label}: ADL set presence mismatch");
    }
}

const DEPENDENT_COAWAIT_NONOV_SRC: &str = r"
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept { return {}; } };
template <class P> struct coroutine_handle : coroutine_handle<> { static coroutine_handle from_address(void *) noexcept { return {}; } };
}
struct Ready {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};
namespace m { struct Aw {}; }
namespace u_before {
  struct UAw {};
  Ready operator co_await(m::Aw) { return {}; }
  Ready operator co_await(UAw) { return {}; }
}
namespace u_after {
  struct AdlAw {};
  Ready operator co_await(AdlAw) { return {}; }
}
template <class A> struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
    A await_transform(int) { return {}; }
    A await_transform(int *) { return {}; }
    A yield_value(int) { return {}; }
  };
};
using namespace u_before;
template <class A, class T> Task<A> dep_coawait_nonov(T *p) {
  co_await 1;
  co_await p;
  co_yield 1;
}
using namespace u_after;
void use(int *p) {
  dep_coawait_nonov<m::Aw>(p);
  dep_coawait_nonov<u_before::UAw>(p);
  dep_coawait_nonov<u_after::AdlAw>(p);
}
";

/// WP-3805: dependent `co_await` / `co_yield` with non-overloadable operands
/// (`int`, `T*`) record definition-context lookup sets for `operator co_await`
/// and definition-context `using namespace` directives (`SpecRef::udir`),
/// ignoring `using namespace` directives added after the template.
#[test]
fn dependent_coawait_nonoverloadable_def_set_and_udir() {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::written_refs::{RefLookup, RefRole, TokenLessRole};
    let src = DEPENDENT_COAWAIT_NONOV_SRC;
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source compiles cleanly");
    let ast = &tu.ast;

    // Every DependentCoawaitExpr and dependent CoyieldExpr records a
    // definition-context `dependent_oper_candidates` set even for `int`/`T*`.
    let mut dep_coawaits = 0usize;
    let mut dep_coyields = 0usize;
    for raw in 1..=ast.exprs.len() as u32 {
        let e = kiln_ast::ExprId::new(raw);
        let n = ast.exprs.get(e);
        if n.kind() == ExprKind::DependentCoawaitExpr {
            dep_coawaits += 1;
            let cands = ast
                .dependent_oper_candidates(e)
                .expect("DependentCoawaitExpr must record dependent_oper_candidates");
            assert_eq!(cands.len(), 2, "definition context has 2 operator co_await in u_before");
        } else if n.kind() == ExprKind::CoyieldExpr && n.is_type_dependent() {
            dep_coyields += 1;
            let cands = ast
                .dependent_oper_candidates(e)
                .expect("dependent CoyieldExpr must record dependent_oper_candidates");
            assert_eq!(cands.len(), 2, "definition context has 2 operator co_await in u_before");
        }
    }
    assert_eq!(dep_coawaits, 2);
    assert_eq!(dep_coyields, 1);

    let line_of = |pat: &str| {
        src.lines().position(|l| l.contains(pat)).unwrap_or_else(|| panic!("missing {pat}")) as u32
            + 1
    };
    let l_coawait_int = line_of("co_await 1;");
    let l_coawait_ptr = line_of("co_await p;");
    let l_coyield_int = line_of("co_yield 1;");

    // Check `SpecRef` rows on both `co_await 1` and `co_await p`.
    let t = &ast.written_refs;
    let coawait_entries: Vec<_> = t
        .iter()
        .filter(|&(_, r)| {
            r.role == RefRole::Operator
                && matches!(line_col(&sm, r.range.lo).0, l if l == l_coawait_int || l == l_coawait_ptr)
        })
        .map(|(id, _)| id)
        .collect();
    assert_eq!(coawait_entries.len(), 2, "two dependent co_await entries");
    for id in coawait_entries {
        let rows: Vec<_> = t.specs_of(id).map(|(_, r)| *r).collect();
        assert_eq!(rows.len(), 3, "three specializations per co_await");
        let unqual =
            rows.iter().find(|r| r.how == RefLookup::Unqualified).expect("Unqualified row");
        assert!(unqual.udir.is_some(), "Unqualified row via using namespace u_before needs udir");
        let both = rows.iter().find(|r| r.how == RefLookup::Both).expect("Both row");
        assert!(both.udir.is_some(), "Both row via using namespace u_before needs udir");
        let adl = rows.iter().find(|r| r.how == RefLookup::Adl).expect("Adl row");
        assert!(adl.udir.is_none(), "Adl row via u_after (after template) must not get udir");
    }

    // Token-less `OperatorCoAwait` for `co_yield 1` with `u_after::AdlAw` must
    // also be pure ADL (no `udir` from `using namespace u_after` after template).
    let coyield_tl: Vec<_> = ast
        .token_less_selections()
        .filter(|r| {
            r.role == TokenLessRole::OperatorCoAwait
                && r.entity.is_some()
                && line_col(&sm, r.loc).0 == l_coyield_int
        })
        .collect();
    assert_eq!(coyield_tl.len(), 3, "three token-less OperatorCoAwait rows for co_yield 1");
    assert!(
        coyield_tl.iter().any(|r| r.how == RefLookup::Adl && r.udir.is_none()),
        "co_yield 1 with u_after::AdlAw must be pure Adl without udir: {coyield_tl:?}"
    );
    assert!(
        coyield_tl.iter().any(|r| r.how == RefLookup::Unqualified && r.udir.is_some()),
        "co_yield 1 with m::Aw must be Unqualified with udir: {coyield_tl:?}"
    );
    assert!(
        coyield_tl.iter().any(|r| r.how == RefLookup::Both && r.udir.is_some()),
        "co_yield 1 with u_before::UAw must be Both with udir: {coyield_tl:?}"
    );
}

/// WP-3794: `explicit(bool)` per-specialization rows across constructor
/// templates, conversion function templates, user/implicit/alias deduction
/// guides, two-level member templates, explicit specializations, and
/// deduced-but-unselected candidates, plus the AST link from a synthesized
/// alias guide specialization back to the user deduction guide.
#[test]
#[allow(clippy::too_many_lines, reason = "covers all WP-3794 explicit(bool) shapes in one TU")]
fn explicit_bool_spec_refs_and_alias_guide_link() {
    let src = "\
namespace lib {
  struct A { static constexpr bool flag = false; };
  struct B { static constexpr bool flag = true; };
  constexpr bool operator==(A, A) { return false; }
  constexpr bool operator==(B, B) { return true; }
  constexpr bool pred(A) { return false; }
}
template <class T> struct K { template <class U> explicit(U{} == U{}) K(U); };
K<int> k(lib::A{});
template <class U> struct G { G(U); };
template <class U> explicit(U{} == U{} || pred(U{}) || U::flag) G(U) -> G<U>;
G g(lib::A{});
template <class T> using GA = G<T>;
GA ga = lib::A{};
template <class T> struct H { explicit(T{} == T{}) H(T); };
H h = lib::A{};
template <class T> struct HT { template <class U> explicit(U{} == U{}) HT(T, U); };
HT ht = {1, lib::A{}};
struct Conv { template <class U> explicit(U{} == U{}) operator U() const; };
lib::A a = Conv{};
template <class T> struct MT { template <class U> explicit(T{} == T{} || U{} == U{}) MT(U); };
MT<lib::A> mt(lib::B{});
struct SpecCtor { template <class U> constexpr explicit(U{} == U{}) SpecCtor(U) {} };
template <> constexpr SpecCtor::SpecCtor(lib::A) {}
template <class T> struct SpecMem { template <class U> constexpr explicit(U{} == U{}) SpecMem(U) {} };
template <> template <> constexpr SpecMem<int>::SpecMem(lib::A) {}
struct SpecConv { template <class U> constexpr explicit(U{} == U{}) operator U() const { return {}; } };
template <> constexpr SpecConv::operator lib::A() const { return {}; }
template <class T> struct OnlyT { explicit(T{} == T{}) OnlyT(int); };
OnlyT<lib::A> ot = 1;
struct Multi { Multi(lib::B); template <class U> explicit(U{} == U{}) Multi(U, int = 0); };
Multi m = lib::B{};
";
    with_ast(src, |ast, sm| {
        use kiln_ast::decl::DeclKind as K;
        use kiln_ast::types::TypeNames;
        use kiln_ast::written_refs::RefRole;
        let t = &ast.written_refs;
        let names = kiln_ast::diag_names::DiagNames::of_ast(ast).canonical_args();
        let spec_name = |d: kiln_ast::DeclId| {
            let mut s = String::new();
            names.write_decl_name(d, true, &mut s);
            if !ast.decls.get(d).kind().is_function()
                && let Some((_, info)) = ast.spec_info(d)
            {
                names.write_spec_args(&names, d, info.print_args, &mut s);
            }
            s
        };
        let eq_a = (4, 18); // lib::operator==(A, A)
        let eq_b = (5, 18); // lib::operator==(B, B)
        let pred_a = (6, 18); // lib::pred(A)
        let flag_a = (2, 36); // lib::A::flag

        let opers_on = |line: u32| -> Vec<kiln_ast::written_refs::WrittenRefId> {
            t.iter()
                .filter(|(_, r)| r.role == RefRole::Operator && line_col(sm, r.range.lo).0 == line)
                .map(|(id, _)| id)
                .collect()
        };
        let check_rows = |id: kiln_ast::written_refs::WrittenRefId,
                          want: &[((u32, u32), &str, K)]| {
            let rows: Vec<_> = t.specs_of(id).map(|(_, r)| *r).collect();
            let got: Vec<_> = rows
                .iter()
                .map(|r| {
                    let e = r.entity.expect("entity");
                    (
                        line_col(sm, ast.decls.get(e).loc()),
                        spec_name(r.spec),
                        ast.decls.get(r.spec).kind(),
                    )
                })
                .collect();
            let expect: Vec<_> = want.iter().map(|&(e, s, k)| (e, s.to_string(), k)).collect();
            assert_eq!(got, expect, "rows mismatch for entry {id:?}");
            rows
        };

        // 1. Ctor template in class template (line 8)
        check_rows(opers_on(8)[0], &[(eq_a, "K<int>::K<lib::A>", K::CXXConstructor)]);

        // 2 & 3. User guide + synthesized alias guide (line 11): ==, pred, flag
        let guide_eq_rows = check_rows(
            opers_on(11)[0],
            &[
                (eq_a, "<deduction guide for G><lib::A>", K::CXXDeductionGuide),
                (eq_a, "<deduction guide for GA><lib::A>", K::CXXDeductionGuide),
            ],
        );
        // Check `pred` (line 11, col 43) and `flag` (line 11, col 59) on user + alias guides.
        let pred_id = entry_at(t, sm, (11, 43));
        check_rows(
            pred_id,
            &[
                (pred_a, "<deduction guide for G><lib::A>", K::CXXDeductionGuide),
                (pred_a, "<deduction guide for GA><lib::A>", K::CXXDeductionGuide),
            ],
        );
        let flag_id = entry_at(t, sm, (11, 59));
        check_rows(
            flag_id,
            &[
                (flag_a, "<deduction guide for G><lib::A>", K::CXXDeductionGuide),
                (flag_a, "<deduction guide for GA><lib::A>", K::CXXDeductionGuide),
            ],
        );

        // Verify the alias guide specialization's link back to the user guide!
        let user_guide_spec = guide_eq_rows[0].spec;
        let alias_guide_spec = guide_eq_rows[1].spec;
        let (_, user_spec) = ast.spec_info(user_guide_spec).expect("user guide spec_info");
        let (_, alias_spec) = ast.spec_info(alias_guide_spec).expect("alias guide spec_info");
        let alias_tmpl = ast.template_info(alias_spec.template).expect("alias guide template_info");
        assert_eq!(alias_tmpl.pattern, Some(alias_spec.from));
        assert_eq!(ast.instantiated_from(alias_guide_spec), Some(alias_spec.from));
        let user_pattern = ast
            .instantiated_from(alias_spec.from)
            .expect("alias guide pattern links back to user guide pattern");
        assert_eq!(user_pattern, user_spec.from);
        assert_eq!(ast.described_template(user_pattern), Some(user_spec.template));

        // 4. Implicit guide from ctor with explicit(T{} == T{}) (line 15)
        let h_rows = check_rows(
            opers_on(15)[0],
            &[
                (eq_a, "<deduction guide for H><lib::A>", K::CXXDeductionGuide),
                (eq_a, "H<lib::A>", K::CXXRecord),
            ],
        );
        let (_, h_sinfo) = ast.spec_info(h_rows[0].spec).expect("implicit guide spec_info");
        assert!(
            ast.instantiated_from(h_sinfo.from)
                .is_some_and(|c| ast.decls.get(c).kind() == K::CXXConstructor),
            "implicit guide pattern should link back to its constructor"
        );

        // 5. Implicit guide from ctor template with explicit(U{} == U{}) (line 17)
        check_rows(
            opers_on(17)[0],
            &[
                (eq_a, "<deduction guide for HT><int, lib::A>", K::CXXDeductionGuide),
                (eq_a, "HT<int>::HT<lib::A>", K::CXXConstructor),
            ],
        );

        // 6. Conversion function template (line 19)
        check_rows(opers_on(19)[0], &[(eq_a, "Conv::operator A<lib::A>", K::CXXConversion)]);

        // 7. Two-level member template (line 21): T{} == T{}, U{} == U{}, and ||
        let mt_ops = opers_on(21);
        assert_eq!(mt_ops.len(), 3, "MT should have 3 operator entries (==, ==, ||)");
        check_rows(
            mt_ops[0],
            &[
                (eq_a, "MT<lib::A>", K::CXXRecord),
                (eq_a, "MT<lib::A>::MT<lib::B>", K::CXXConstructor),
            ],
        );
        check_rows(mt_ops[1], &[(eq_b, "MT<lib::A>::MT<lib::B>", K::CXXConstructor)]);

        // 8. Explicit specializations (lines 23, 25, 27)
        check_rows(opers_on(23)[0], &[(eq_a, "SpecCtor::SpecCtor<lib::A>", K::CXXConstructor)]);
        check_rows(opers_on(25)[0], &[(eq_a, "SpecMem<int>::SpecMem<lib::A>", K::CXXConstructor)]);
        check_rows(opers_on(27)[0], &[(eq_a, "SpecConv::operator A<lib::A>", K::CXXConversion)]);

        // 9. Enclosing T-only control (line 29)
        check_rows(opers_on(29)[0], &[(eq_a, "OnlyT<lib::A>", K::CXXRecord)]);

        // 10. Deduced-but-unselected candidate (line 31)
        check_rows(opers_on(31)[0], &[(eq_b, "Multi::Multi<lib::B>", K::CXXConstructor)]);
    });
}

/// WP-3794 (MED-2): when alias CTAD first runs inside a function template
/// instantiation, alias-guide synthesis must run under a
/// `BuildingDeductionGuides` frame so the enclosing function specialization
/// does not steal `SpecRef` rows from `explicit(bool)` (either when a
/// parameter stays dependent or when the alias fixes it to a concrete type).
#[test]
fn alias_guide_explicit_bool_inside_fn_template_spec() {
    let src = "\
namespace lib {
  struct A { static constexpr bool flag = false; };
  constexpr bool operator==(A, A) { return false; }
  constexpr bool pred(A) { return false; }
}
template <class U> struct G { G(U); };
template <class U> explicit(pred(U{}) || U{} == U{} || U::flag) G(U) -> G<U>;
template <class T> using GA = G<T>;
template <class X> void f() { GA ga = X{}; (void)ga; }
template void f<lib::A>();

template <class U, class V> struct G2 { G2(U, V); };
template <class U, class V> explicit(pred(V{}) || V{} == V{} || V::flag) G2(U, V) -> G2<U, V>;
template <class T> using GA2 = G2<T, lib::A>;
template <class X> void f2() { GA2 ga = {X{}, lib::A{}}; (void)ga; }
template void f2<int>();
";
    with_ast(src, |ast, sm| {
        use kiln_ast::decl::DeclKind as K;
        use kiln_ast::types::TypeNames;
        use kiln_ast::written_refs::RefRole;
        let t = &ast.written_refs;
        let names = kiln_ast::diag_names::DiagNames::of_ast(ast).canonical_args();
        let spec_name = |d: kiln_ast::DeclId| {
            let mut s = String::new();
            names.write_decl_name(d, true, &mut s);
            if !ast.decls.get(d).kind().is_function()
                && let Some((_, info)) = ast.spec_info(d)
            {
                names.write_spec_args(&names, d, info.print_args, &mut s);
            }
            s
        };
        let pred_a = (4, 18);
        let eq_a = (3, 18);
        let flag_a = (2, 36);

        let check = |id: kiln_ast::written_refs::WrittenRefId, entity_lc: (u32, u32)| {
            let got: Vec<_> = t
                .specs_of(id)
                .map(|(_, r)| {
                    let e = r.entity.expect("entity");
                    (
                        line_col(sm, ast.decls.get(e).loc()),
                        spec_name(r.spec),
                        ast.decls.get(r.spec).kind(),
                    )
                })
                .collect();
            assert_eq!(
                got,
                vec![(
                    entity_lc,
                    "<deduction guide for GA><lib::A>".to_owned(),
                    K::CXXDeductionGuide
                )],
                "expected exact <deduction guide for GA><lib::A> owner without f<lib::A> stealing it"
            );
        };

        // Line 7: `template <class U> explicit(pred(U{}) || U{} == U{} || U::flag) G(U) -> G<U>;`
        check(entry_at(t, sm, (7, 29)), pred_a);
        let eq_id = t
            .iter()
            .find(|(_, r)| r.role == RefRole::Operator && line_col(sm, r.range.lo).0 == 7)
            .map(|(id, _)| id)
            .expect("operator== on line 7");
        check(eq_id, eq_a);
        check(entry_at(t, sm, (7, 59)), flag_a);

        // Line 13: `template <class U, class V> explicit(pred(V{}) || V{} == V{} || V::flag) G2(U, V) -> G2<U, V>;`
        // `V` becomes non-dependent (`lib::A`) during alias-guide synthesis for
        // `GA2`; `f2<int>` must NOT steal these rows just because `GA2` was
        // first used inside `f2<int>`.
        let ga2_pred = entry_at(t, sm, (13, 38));
        let ga2_eq = t
            .iter()
            .find(|(_, r)| r.role == RefRole::Operator && line_col(sm, r.range.lo).0 == 13)
            .map(|(id, _)| id)
            .expect("operator== on line 13");
        let ga2_flag = entry_at(t, sm, (13, 68));
        for (id, entity_lc) in [(ga2_pred, pred_a), (ga2_eq, eq_a), (ga2_flag, flag_a)] {
            let rows: Vec<_> = t
                .specs_of(id)
                .map(|(_, r)| {
                    let e = r.entity.expect("entity");
                    (
                        line_col(sm, ast.decls.get(e).loc()),
                        spec_name(r.spec),
                        ast.decls.get(r.spec).kind(),
                    )
                })
                .collect();
            assert_eq!(rows, [(entity_lc, "GA2".to_owned(), K::TypeAliasTemplate)]);
        }
    });
}

/// WP-3885: end-to-end API verification of R1–R7, R9, member operator control,
/// `UdSuffix`, and existing token-less lookups (range-for & structured binding
/// `get`), checking bringers (A1–A2), looked-up names (B), and routes (C1–C6).
#[test]
#[allow(clippy::too_many_lines, reason = "covers R1–R9, member control, UDL, and token-less")]
fn wp3885_lookup_routes_and_bringers_through_the_api() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::names::{DeclName, OverloadedOperator as OO};
    use kiln_ast::written_refs::{REF_REWRITTEN, RefLookup, RefRole, RouteKind, TokenLessRole};

    let src = "\
namespace legacy {
  namespace detail {
    template <class E> constexpr E operator|(E a, E b) { return E(unsigned(a) | unsigned(b)); }
    template <class T> constexpr bool operator==(T a, T b) { return a.v == b.v; }
  }
  using detail::operator|;
  using detail::operator==;
  enum F : unsigned { fx = 1, fy = 2 };
  struct K { int v; };
}
int pick(legacy::F) { return 0; }
int pick(unsigned) { return 1; }
int test_r1() { return pick(legacy::fx | legacy::fy); }

namespace r2_legacy {
  inline namespace v1 {
    struct A {};
    int fv1(A) { return 2; }
  }
  int rf(A) { return 1; }
}
int test_r2() { return rf(r2_legacy::A{}) + fv1(r2_legacy::A{}); }

namespace r3_m { template <template <class> class X> struct W {}; }
namespace r3_n {
  template <class> struct TT {};
  template <template <class> class X> int g(r3_m::W<X>) { return 3; }
}
int test_r3() { return g(r3_m::W<r3_n::TT>{}); }

namespace r4_d { struct T {}; int f(T) { return 1; } }
namespace r4_e { using r4_d::f; struct U {}; }
using namespace r4_d;
struct R4V : r4_e::U, r4_d::T {};
int test_r4() { int r = f(r4_d::T{}); int s = f(R4V{}); return r + s; }

namespace r5_n { struct Q { friend int operator|(Q, Q) { return 0; } }; }
int test_r5() { return r5_n::Q{} | r5_n::Q{}; }

bool test_r6() { return legacy::K{1} != legacy::K{2}; }

template <class T> T merge(T a, T b) { return a | b; }
legacy::F test_r7() { return merge(legacy::fx, legacy::fy); }

namespace r9_n { enum E { a }; }
int test_r9() { return r9_n::a | r9_n::a; }

namespace mem_ctrl { struct M { int operator+(M) const { return 0; } }; }
int test_mem() { return mem_ctrl::M{} + mem_ctrl::M{}; }

namespace udl_ns1 { constexpr int operator\"\"_k(unsigned long long v) { return int(v); } }
namespace udl_ns2 { constexpr int operator\"\"_w(unsigned long long v) { return int(v); } }
using udl_ns1::operator\"\"_k;
using namespace udl_ns2;
int test_udl() { return 1_k + 2_w; }

namespace rng {
  namespace detail {
    struct Iter { int *p; int operator*() const { return *p; } Iter &operator++() { ++p; return *this; } };
    bool operator==(Iter a, Iter b) { return a.p == b.p; }
    struct Seq { int a[2]; };
    Iter begin(Seq &s) { return {s.a}; }
    Iter end(Seq &s) { return {s.a + 2}; }
  }
  using detail::begin;
  using detail::end;
  struct Wrap : detail::Seq {};
}
int test_rng() { int sum = 0; for (int x : rng::Wrap{{1, 2}}) sum += x; return sum; }
";

    with_ast(src, |ast, sm| {
        let t = &ast.written_refs;
        let qname = |d: kiln_ast::DeclId| {
            let mut s = String::new();
            kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut s);
            s
        };
        let find_op_on_line = |line: u32| {
            t.iter()
                .find(|(_, r)| r.role == RefRole::Operator && line_col(sm, r.range.lo).0 == line)
                .map_or_else(|| panic!("no operator entry on line {line}"), |(id, _)| id)
        };
        let find_expr_on_line = |line: u32, want: &str| {
            t.iter()
                .find(|(_, r)| {
                    r.role == RefRole::Expr
                        && line_col(sm, r.range.lo).0 == line
                        && r.entity.is_some_and(|e| qname(e).ends_with(want))
                })
                .map_or_else(|| panic!("no expr entry {want} on line {line}"), |(id, _)| id)
        };

        // R1: line 13 `legacy::fx | legacy::fy`
        let r1 = find_op_on_line(13);
        assert_eq!(t.get(r1).how, RefLookup::Adl);
        assert!(t.routes_complete(r1));
        assert_eq!(t.lookup_names(r1), &[DeclName::operator(OO::Pipe)]);
        let r1_adl = t.adl_set(r1).expect("R1 adl");
        assert_eq!(r1_adl.namespaces().len(), 1);
        assert_eq!(qname(r1_adl.namespaces()[0]), "legacy");
        assert_eq!(
            r1_adl.namespace_bringers(0).iter().map(|&d| qname(d)).collect::<Vec<_>>(),
            vec!["legacy::F"]
        );
        let r1_rts = t.routes(r1);
        assert_eq!(r1_rts.len(), 1);
        assert_eq!(ast.decls.get(r1_rts[0].found).kind(), DeclKind::UsingShadow);
        assert_eq!(r1_rts[0].kind, RouteKind::AdlNamespace { ns: r1_adl.namespaces()[0] });

        // R2: line 22 `rf(r2_legacy::A{}) + fv1(r2_legacy::A{})`
        let r2_rf = find_expr_on_line(22, "rf");
        let r2_adl = t.adl_set(r2_rf).expect("R2 adl");
        assert_eq!(r2_adl.namespaces().len(), 2);
        for (ns, bringers) in r2_adl.namespaces_with_bringers() {
            assert!(matches!(qname(ns).as_str(), "r2_legacy" | "r2_legacy::v1"));
            assert_eq!(
                bringers.iter().map(|&d| qname(d)).collect::<Vec<_>>(),
                vec!["r2_legacy::A"]
            );
        }
        assert!(t.routes_complete(r2_rf));
        assert_eq!(t.routes(r2_rf).len(), 1);
        match t.routes(r2_rf)[0].kind {
            RouteKind::AdlNamespace { ns } => assert_eq!(qname(ns), "r2_legacy"),
            other => panic!("expected AdlNamespace{{r2_legacy}}, got {other:?}"),
        }
        let r2_fv1 = find_expr_on_line(22, "fv1");
        assert!(t.routes_complete(r2_fv1));
        assert_eq!(t.routes(r2_fv1).len(), 1, "C4: no second route through enclosing namespace");
        match t.routes(r2_fv1)[0].kind {
            RouteKind::AdlNamespace { ns } => assert_eq!(qname(ns), "r2_legacy::v1"),
            other => panic!("expected AdlNamespace{{r2_legacy::v1}}, got {other:?}"),
        }

        // R3: line 29 `g(r3_m::W<r3_n::TT>{})`
        let r3 = find_expr_on_line(29, "g");
        let r3_adl = t.adl_set(r3).expect("R3 adl");
        let r3_n_bringers = r3_adl
            .namespaces_with_bringers()
            .find(|&(ns, _)| qname(ns) == "r3_n")
            .expect("r3_n in adl_set")
            .1;
        assert_eq!(r3_n_bringers.iter().map(|&d| qname(d)).collect::<Vec<_>>(), vec!["r3_n::TT"]);
        assert!(t.routes_complete(r3));
        assert_eq!(t.routes(r3).len(), 1);
        assert!(
            matches!(t.routes(r3)[0].kind, RouteKind::AdlNamespace { ns } if qname(ns) == "r3_n")
        );

        // R4: line 35 `f(r4_d::T{})` and `f(R4V{})`
        let r4_calls: Vec<_> = t
            .iter()
            .filter(|(_, r)| {
                r.role == RefRole::Expr
                    && line_col(sm, r.range.lo).0 == 35
                    && r.entity.is_some_and(|e| qname(e) == "r4_d::f")
            })
            .map(|(id, _)| id)
            .collect();
        assert_eq!(r4_calls.len(), 2);
        // Call 1: Ordinary{udir} + AdlNamespace{r4_d}, how == Both
        assert_eq!(t.get(r4_calls[0]).how, RefLookup::Both);
        assert!(t.routes_complete(r4_calls[0]));
        let r4_1 = t.routes(r4_calls[0]);
        assert_eq!(r4_1.len(), 2);
        assert!(matches!(r4_1[0].kind, RouteKind::Ordinary { udir: Some(_), .. }));
        assert!(matches!(r4_1[1].kind, RouteKind::AdlNamespace { ns } if qname(ns) == "r4_d"));
        // Call 2: Ordinary{udir} + AdlNamespace{r4_e} (shadow!) + AdlNamespace{r4_d}
        assert_eq!(t.get(r4_calls[1]).how, RefLookup::Both);
        assert!(t.routes_complete(r4_calls[1]));
        let r4_2 = t.routes(r4_calls[1]);
        assert_eq!(r4_2.len(), 3);
        let e_route = r4_2
            .iter()
            .find(|rt| matches!(rt.kind, RouteKind::AdlNamespace { ns } if qname(ns) == "r4_e"))
            .expect("AdlNamespace{r4_e}");
        assert_eq!(ast.decls.get(e_route.found).kind(), DeclKind::UsingShadow);

        // R5: line 38 `r5_n::Q{} | r5_n::Q{}`
        let r5 = find_op_on_line(38);
        assert!(t.routes_complete(r5));
        assert_eq!(t.routes(r5).len(), 1);
        match t.routes(r5)[0].kind {
            RouteKind::AdlFriend { class } => assert_eq!(qname(class), "r5_n::Q"),
            other => panic!("expected AdlFriend{{r5_n::Q}}, got {other:?}"),
        }

        // R6: line 40 `legacy::K{1} != legacy::K{2}`
        let r6 = find_op_on_line(40);
        assert_ne!(t.get(r6).flags & REF_REWRITTEN, 0);
        assert!(t.routes_complete(r6));
        assert_eq!(
            t.lookup_names(r6),
            &[DeclName::operator(OO::ExclaimEqual), DeclName::operator(OO::EqualEqual)]
        );
        assert_eq!(t.routes(r6).len(), 1);
        assert_eq!(ast.decls.get(t.routes(r6)[0].found).kind(), DeclKind::UsingShadow);
        assert!(
            matches!(t.routes(r6)[0].kind, RouteKind::AdlNamespace { ns } if qname(ns) == "legacy")
        );

        // R7: line 42 `a | b` in `merge<T>` -> SpecRef carries R1's route
        let r7_pat = find_op_on_line(42);
        let r7_specs: Vec<_> = t.specs_of(r7_pat).map(|(_, r)| *r).collect();
        assert_eq!(r7_specs.len(), 1);
        assert!(t.spec_routes_complete(&r7_specs[0]));
        let r7_rts = t.spec_routes(&r7_specs[0]);
        assert_eq!(r7_rts.len(), 1);
        assert_eq!(ast.decls.get(r7_rts[0].found).kind(), DeclKind::UsingShadow);
        assert!(matches!(r7_rts[0].kind, RouteKind::AdlNamespace { ns } if qname(ns) == "legacy"));

        // R9: line 46 `r9_n::a | r9_n::a` -> built-in selected: empty routes + ROUTES_COMPLETE
        let r9 = find_op_on_line(46);
        assert_eq!(t.get(r9).how, RefLookup::Builtin);
        assert!(t.routes_complete(r9));
        assert!(t.routes(r9).is_empty());

        // Member operator control: line 49 `mem_ctrl::M{} + mem_ctrl::M{}` -> empty routes + ROUTES_COMPLETE
        let mem = find_op_on_line(49);
        assert_eq!(t.get(mem).how, RefLookup::Member);
        assert!(t.routes_complete(mem));
        assert!(t.routes(mem).is_empty());

        // UdSuffix: line 55 `1_k + 2_w`
        let udls: Vec<_> =
            t.iter().filter(|(_, r)| r.role == RefRole::UdSuffix).map(|(id, _)| id).collect();
        assert_eq!(udls.len(), 2);
        assert!(t.routes_complete(udls[0]));
        assert_eq!(t.routes(udls[0]).len(), 1);
        assert_eq!(ast.decls.get(t.routes(udls[0])[0].found).kind(), DeclKind::UsingShadow);
        assert!(matches!(t.routes(udls[0])[0].kind, RouteKind::Ordinary { udir: None, .. }));
        assert!(t.routes_complete(udls[1]));
        assert_eq!(t.routes(udls[1]).len(), 1);
        assert!(matches!(t.routes(udls[1])[0].kind, RouteKind::Ordinary { udir: Some(_), .. }));

        // Token-less range-for: `begin` has 2 ADL routes (shadow in `rng` + direct in `rng::detail`),
        // `range-ne` has rewritten `lookup_names = [!=, ==]`.
        let r_begin = ast
            .token_less_selections()
            .find(|r| r.role == TokenLessRole::RangeBegin)
            .expect("range-begin");
        assert!(t.token_less_routes_complete(r_begin));
        assert_eq!(t.token_less_routes(r_begin).len(), 2);
        assert_eq!(
            ast.decls.get(t.token_less_routes(r_begin)[0].found).kind(),
            DeclKind::UsingShadow
        );
        let r_ne = ast
            .token_less_selections()
            .find(|r| r.role == TokenLessRole::RangeNe)
            .expect("range-ne");
        assert!(t.token_less_routes_complete(r_ne));
        assert_eq!(
            t.token_less_lookup_names(r_ne),
            &[DeclName::operator(OO::ExclaimEqual), DeclName::operator(OO::EqualEqual)]
        );
    });
}

/// WP-3962: every unqualified non-member function reference has a route
/// set. A non-call's route follows its target-type-selected overload.
#[test]
fn noncall_function_references_share_ordinary_lookup_routes() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{QualLink, REF_MEMBER, RouteKind, RouteState};

    let src = include_str!("../../../tests/conformance/written_refs/noncall-function-routes.cpp");
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        let expr_on = |line: u32, name: &str| {
            refs.iter()
                .find(|(_, r)| {
                    r.role == RefRole::Expr
                        && line_col(sm, r.range.lo).0 == line
                        && sm.span_text(r.range) == Some(name)
                })
                .map_or_else(|| panic!("missing expression {name:?} on line {line}"), |(id, _)| id)
        };

        let int_call = expr_on(19, "pickf");
        let double_call = expr_on(20, "pickf");
        assert_ne!(refs.get(int_call).entity, refs.get(double_call).entity);
        assert_ne!(refs.route_set_id(int_call), refs.route_set_id(double_call));
        for (line, call) in [
            (21, double_call), // address
            (22, int_call),    // function-to-pointer conversion
            (24, double_call), // default member initializer
            (25, double_call), // member function return
            (29, double_call), // argument
            (30, double_call), // static_cast
            (32, double_call), // function template definition
            (36, double_call), // lambda init-capture
        ] {
            let id = expr_on(line, "pickf");
            assert_eq!(refs.get(id).entity, refs.get(call).entity, "line {line}");
            assert_eq!(refs.route_state(id), RouteState::Complete, "line {line}");
            assert_eq!(refs.route_set_id(id), refs.route_set_id(call), "line {line}");
            let [route] = refs.routes(id) else { panic!("expected one route on line {line}") };
            assert_eq!(ast.decls.get(route.found).kind(), DeclKind::UsingShadow);
            assert!(matches!(route.kind, RouteKind::Ordinary { udir: None, .. }));
            assert!(refs.adl_set(id).is_none(), "line {line}");
        }

        for line in [53, 74] {
            let id = expr_on(line, "pickf");
            assert_eq!(refs.route_state(id), RouteState::Complete, "line {line}");
            let [route] = refs.routes(id) else { panic!("expected one route on line {line}") };
            assert!(matches!(route.kind, RouteKind::Ordinary { udir: Some(_), .. }));
        }
        let chain = expr_on(58, "pickf");
        assert_eq!(refs.route_state(chain), RouteState::Complete);
        let [route] = refs.routes(chain) else { panic!("expected one transitive route") };
        let directives = refs.route_udirs(route);
        assert_eq!(directives.len(), 2);
        assert!(
            ast.qual_steps(route)
                .iter()
                .copied()
                .eq(directives.iter().copied().map(kiln_ast::written_refs::QualStep::Udir))
        );

        let block_extern = expr_on(79, "local");
        let [route] = refs.routes(block_extern) else { panic!("expected one block extern route") };
        assert_eq!(refs.route_state(block_extern), RouteState::Complete);
        assert_eq!(line_col(sm, ast.decls.get(route.found).loc()).0, 78);
        assert!(matches!(route.kind, RouteKind::Ordinary { udir: None, .. }));

        let no_adl = expr_on(88, "convert");
        let entity = refs.get(no_adl).entity.expect("ordinary overload selected");
        assert_eq!(line_col(sm, ast.decls.get(entity).loc()).0, 86);
        assert_eq!(refs.route_state(no_adl), RouteState::Complete);
        assert!(refs.adl_set(no_adl).is_none());

        let qualified = expr_on(41, "pickf");
        assert_eq!(refs.route_state(qualified), RouteState::Complete);
        let routes = refs.routes(qualified);
        assert_eq!(routes.len(), 2);
        assert!(routes.iter().all(|route| {
            matches!(route.kind, RouteKind::Qualified { .. }) && ast.qual_steps(route).is_empty()
        }));
        assert_eq!(refs.route_state(expr_on(42, "pickf")), RouteState::NotInScope);

        let mut checked = 0;
        for (id, r) in refs.iter() {
            if r.role != RefRole::Expr
                || r.qualifier.link() != QualLink::None
                || r.flags & REF_MEMBER != 0
            {
                continue;
            }
            if r.entity.is_some_and(|e| {
                matches!(ast.decls.get(e).kind(), DeclKind::Function | DeclKind::FunctionTemplate)
            }) {
                assert_ne!(
                    refs.route_state(id),
                    RouteState::NotInScope,
                    "missing route set for {:?} at {:?}",
                    sm.span_text(r.range),
                    line_col(sm, r.range.lo),
                );
                checked += 1;
            }
        }
        assert!(checked >= 19, "too few function reference rows checked ({checked})");
    });
}

/// A template-id's selected specialization gets ordinary routes only
/// when the original lookup supplies them (WP-3962).
#[test]
fn noncall_template_ids_keep_only_proven_routes() {
    use kiln_ast::written_refs::{RouteKind, RouteState};

    let src = include_str!("../../../tests/conformance/written_refs/noncall-function-routes.cpp");
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        let explicit = refs
            .iter()
            .find(|(_, r)| line_col(sm, r.range.lo).0 == 91 && r.role == RefRole::Expr)
            .map(|(id, _)| id)
            .expect("the non-dependent template-id");
        assert_eq!(refs.route_state(explicit), RouteState::Incomplete);
        assert!(refs.routes(explicit).is_empty());
        let (entry, _) = refs
            .iter()
            .find(|(_, r)| r.role == RefRole::Expr && line_col(sm, r.range.lo).0 == 93)
            .expect("the dependent template-id");
        let (_, selected) =
            refs.specs().find(|(_, r)| r.entry == entry).expect("the instantiated template-id");
        assert_eq!(selected.entity, refs.get(explicit).entity);
        assert_eq!(refs.spec_route_state(selected), RouteState::Complete);
        let [route] = refs.spec_routes(selected) else { panic!("expected one template route") };
        assert_eq!(Some(route.found), selected.found);
        assert!(matches!(route.kind, RouteKind::Ordinary { udir: None, .. }));

        let (_, chained) = refs
            .specs()
            .find(|(_, r)| {
                r.entity.is_some() && sm.span_text(refs.get(r.entry).range) == Some("chained")
            })
            .expect("the instantiated name reached by transitive using-directives");
        assert_eq!(refs.spec_route_state(chained), RouteState::Complete);
        let [route] = refs.spec_routes(chained) else { panic!("expected one transitive route") };
        assert_eq!(refs.route_udirs(route).len(), 2);
    });
}

/// WP-3885: direct (non-overloaded) unqualified calls (block-scope using,
/// parenthesized `(f)(x)`, implicit-`this` member), `SubstRef` rows with
/// `-fkiln-written-ref-keys`, and fail-closed `ROUTES_COMPLETE` on template
/// token-less operators with definition-context `ord_override`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks direct calls, subst keys, and dependent range-for routes"
)]
fn wp3885_subst_keys_direct_calls_and_fail_closed() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{RefLookup, RefRole, RouteKind, TokenLessRole};

    let src = "\
namespace ns {
  void f(int) {}
  struct S {
    void m(int) {}
    void call_m() { m(1); }
  };
}
void test_direct() {
  using ns::f;
  f(1);
  (f)(2);
}
namespace legacy {
  namespace detail {
    template <class E> constexpr E operator|(E a, E b) { return E(unsigned(a) | unsigned(b)); }
  }
  using detail::operator|;
  enum F : unsigned { fx = 1, fy = 2 };
}
template <class...> using void_t = void;
template <class T, class = void> struct has_or { static constexpr int v = 0; };
template <class T> struct has_or<T, void_t<decltype(T{} | T{})>> { static constexpr int v = 1; };
int use_has_or = has_or<legacy::F>::v;
namespace before {
  struct It { int *p; };
  bool operator!=(It a, It b) { return a.p != b.p; }
  It &operator++(It &a) { ++a.p; return a; }
  int &operator*(It a) { return *a.p; }
  struct R { int a[2]; };
  It begin(R &r) { return {r.a}; }
  It end(R &r) { return {r.a + 2}; }
}
using namespace before;
template <class T> void dep_rf(T &r) { for (auto x : r) (void)x; }
void use_dep_rf(before::R &r) { dep_rf(r); }
";

    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { written_refs: true, written_ref_keys: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source compiles");
    let ast = &tu.ast;
    let t = &ast.written_refs;
    let qname = |d: kiln_ast::DeclId| {
        let mut s = String::new();
        kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut s);
        s
    };

    // Implicit-this member call `m(1)` on line 5 -> empty routes + ROUTES_COMPLETE (C1).
    let m_call = t
        .iter()
        .find(|(_, r)| r.role == RefRole::Expr && line_col(&sm, r.range.lo).0 == 5)
        .map(|(id, _)| id)
        .expect("m(1)");
    assert!(t.routes_complete(m_call));
    assert!(t.routes(m_call).is_empty());

    // Direct block-scope `f(1)` (line 10) and parenthesized `(f)(2)` (line 11):
    // Ordinary route with UsingShadow preserved!
    for line in [10u32, 11u32] {
        let f_call = t
            .iter()
            .find(|(_, r)| r.role == RefRole::Expr && line_col(&sm, r.range.lo).0 == line)
            .map_or_else(|| panic!("f call on line {line}"), |(id, _)| id);
        assert!(t.routes_complete(f_call));
        let rts = t.routes(f_call);
        assert_eq!(rts.len(), 1);
        assert_eq!(ast.decls.get(rts[0].found).kind(), DeclKind::UsingShadow);
        assert!(matches!(rts[0].kind, RouteKind::Ordinary { udir: None, .. }));
    }

    // SubstRef row from `OrType<legacy::F>`: carries R1's shadow route!
    let mut found_subst_route = false;
    for (kid, _) in t.subst_keys() {
        for r in t.subst_rows(kid) {
            if t.get(r.entry).role == RefRole::Operator && t.subst_routes_complete(r) {
                let rts = t.subst_routes(r);
                if rts.len() == 1
                    && ast.decls.get(rts[0].found).kind() == DeclKind::UsingShadow
                    && matches!(rts[0].kind, RouteKind::AdlNamespace { ns } if qname(ns) == "legacy")
                {
                    found_subst_route = true;
                }
            }
        }
    }
    assert!(found_subst_route, "expected SubstRef row for OrType<legacy::F> to carry R1 route");

    // WP-4786: `dep_rf(before::R&)` uses definition-context ordinary lookup
    // plus ADL (`how=both`) and now carries complete routes (ordinary + ADL)!
    let dep_ne = ast
        .token_less_selections()
        .find(|r| r.role == TokenLessRole::RangeNe && r.spec.is_some())
        .expect("dep RangeNe");
    assert_eq!(dep_ne.how, RefLookup::Both);
    assert!(
        t.token_less_routes_complete(dep_ne),
        "dependent range-for RangeNe must carry complete routes (WP-4786)"
    );
    let dep_rts = t.token_less_routes(dep_ne);
    assert!(
        dep_rts.iter().any(|rt| matches!(rt.kind, RouteKind::Ordinary { .. })),
        "expected definition-context Ordinary route in dep RangeNe: {dep_rts:?}"
    );
    assert!(
        dep_rts.iter().any(|rt| matches!(rt.kind, RouteKind::AdlNamespace { .. })),
        "expected AdlNamespace route in dep RangeNe: {dep_rts:?}"
    );
}

/// WP-3885: block-scope ordinary routes report the owning function (free
/// function, member function, ctor/dtor, namespaced function, block-local
/// extern decl, lambda, generic lambda, local class method, function template
/// and instantiation), and an `extern "C"` function redeclared in a second
/// namespace keeps the visible redeclaration in the associated namespace (C4).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers every block-scope ordinary route form and extern C redeclaration"
)]
fn wp3885_block_scope_ordinary_routes_and_extern_c_redecl() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{RefRole, RouteKind};

    let src = "\
namespace W { int w(int x) { return x; } }
int ext_w(int);
void g1() {
  using W::w;
  w(1);
}
struct S {
  S() { using W::w; w(1); }
  ~S() { using W::w; w(1); }
  void m() { using W::w; w(1); }
};
namespace N {
  void g5() { using W::w; w(1); }
}
void blk_ext() {
  int ext_w(int);
  ext_w(1);
}
void blk_nested() {
  using W::w;
  auto lam_own = []() { using W::w; w(1); };
  auto lam_out = []() { w(1); };
  auto glam = [](auto x) { using W::w; w(x); };
  struct Local {
    void m() { using W::w; w(1); }
    void m_out() { w(1); }
  };
  lam_own();
  lam_out();
  glam(1);
  Local{}.m();
  Local{}.m_out();
}
template <class T> void ft(T x) {
  using W::w;
  w(1);
  w(x);
}
void use_ft() { ft(1); }
namespace A { struct T {}; }
namespace B { extern \"C\" int cf(A::T); }
namespace A { extern \"C\" int cf(T); }
int extc_x = cf(A::T{});
";

    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { written_refs: true, written_ref_keys: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source compiles");
    let ast = &tu.ast;
    let t = &ast.written_refs;
    let qname = |d: kiln_ast::DeclId| {
        let mut s = String::new();
        kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut s);
        s
    };
    let expr_on = |line: u32, name: &str| {
        t.iter()
            .find(|(_, r)| {
                r.role == RefRole::Expr
                    && line_col(&sm, r.range.lo).0 == line
                    && sm.span_text(r.range) == Some(name)
            })
            .map_or_else(|| panic!("missing expr {name:?} on line {line}"), |(id, _)| id)
    };

    // Free function g1 (line 5), S::S (8), S::~S (9), S::m (10), N::g5 (13).
    for (line, expected_scope, expected_kind) in [
        (5u32, "g1", DeclKind::Function),
        (8, "S::S", DeclKind::CXXConstructor),
        (9, "S::~S", DeclKind::CXXDestructor),
        (10, "S::m", DeclKind::CXXMethod),
        (13, "N::g5", DeclKind::Function),
        (22, "blk_nested", DeclKind::Function),
        (26, "blk_nested", DeclKind::Function),
        (36, "ft", DeclKind::Function),
    ] {
        let id = expr_on(line, "w");
        assert!(t.routes_complete(id), "line {line}");
        let [rt] = t.routes(id) else { panic!("expected 1 route on line {line}") };
        assert_eq!(ast.decls.get(rt.found).kind(), DeclKind::UsingShadow, "line {line}");
        match rt.kind {
            RouteKind::Ordinary { scope, udir: None, .. } => {
                assert_eq!(ast.decls.get(scope).kind(), expected_kind, "line {line}");
                assert_eq!(qname(scope), expected_scope, "line {line}");
            }
            other => panic!("line {line}: unexpected route {other:?}"),
        }
    }

    // Block-local extern decl `int ext_w(int);` redeclaring outer `::ext_w` (line 17):
    // scope is `blk_ext` and `found` is the block-local redeclaration (NOT `::ext_w`).
    let ext_id = expr_on(17, "ext_w");
    assert!(t.routes_complete(ext_id));
    let [ext_rt] = t.routes(ext_id) else { panic!("expected 1 route on line 17") };
    assert_eq!(line_col(&sm, ast.decls.get(ext_rt.found).loc()).0, 16);
    assert!(matches!(
        ext_rt.kind,
        RouteKind::Ordinary { scope, udir: None, .. } if qname(scope) == "blk_ext"
    ));

    // Lambda own block (line 21): scope is the lambda's `operator()`.
    let lam_id = expr_on(21, "w");
    assert!(t.routes_complete(lam_id));
    let [lam_rt] = t.routes(lam_id) else { panic!("expected 1 route on line 21") };
    assert!(matches!(
        lam_rt.kind,
        RouteKind::Ordinary { scope, udir: None, .. }
            if ast.decls.get(scope).kind() == DeclKind::CXXMethod
                && qname(scope).ends_with("operator()")
    ));

    // Local class method own block (line 25): scope is `Local::m`.
    let loc_id = expr_on(25, "w");
    assert!(t.routes_complete(loc_id));
    let [loc_rt] = t.routes(loc_id) else { panic!("expected 1 route on line 25") };
    assert!(matches!(
        loc_rt.kind,
        RouteKind::Ordinary { scope, udir: None, .. }
            if ast.decls.get(scope).kind() == DeclKind::CXXMethod
                && qname(scope).ends_with("Local::m")
    ));

    // Generic lambda (line 23) and function template (line 37) instantiations:
    // SpecRef rows carry the pattern's owning function scope.
    let glam_entry = expr_on(23, "w");
    let glam_spec = t.specs().find(|(_, r)| r.entry == glam_entry).expect("glam spec").1;
    assert!(t.spec_routes_complete(glam_spec));
    let [glam_rt] = t.spec_routes(glam_spec) else { panic!("expected 1 route for glam") };
    assert!(matches!(
        glam_rt.kind,
        RouteKind::Ordinary { scope, udir: None, .. }
            if ast.decls.get(scope).kind() == DeclKind::CXXMethod
                && qname(scope).ends_with("operator()")
    ));

    let ft_entry = expr_on(37, "w");
    let ft_spec = t.specs().find(|(_, r)| r.entry == ft_entry).expect("ft spec").1;
    assert!(t.spec_routes_complete(ft_spec));
    let [ft_rt] = t.spec_routes(ft_spec) else { panic!("expected 1 route for ft") };
    assert!(matches!(
        ft_rt.kind,
        RouteKind::Ordinary { scope, udir: None, .. } if qname(scope) == "ft"
    ));

    // LOW 3: extern "C" function declared in B then redeclared in A:
    // `cf(A::T{})` (line 43) reports `AdlNamespace { ns: A }` with `found = A::cf` (line 42),
    // NOT `B::cf` (line 41).
    let cf_id = expr_on(43, "cf");
    assert!(t.routes_complete(cf_id));
    let [cf_rt] = t.routes(cf_id) else { panic!("expected 1 route for cf") };
    assert_eq!(qname(cf_rt.found), "A::cf");
    assert_eq!(line_col(&sm, ast.decls.get(cf_rt.found).loc()).0, 42);
    assert!(matches!(cf_rt.kind, RouteKind::AdlNamespace { ns } if qname(ns) == "A"));
}

/// WP-3961 (was WP-3885 MED 1, which failed these closed): transitive
/// `using namespace` chains and several directives reaching the same
/// namespace give one complete `Ordinary` route per directive path
/// (spec/ast.md §18.16.4), in declaration order of the path's directives,
/// each with the whole path; single-hop direct directives (including via an
/// inline namespace or alongside an unrelated transitive chain) keep one
/// one-directive route.
#[test]
fn transitive_and_multi_path_using_directive_routes_are_complete() {
    use kiln_ast::written_refs::{RouteKind, UdirPath};
    let src = "\
namespace C { int f(int); }
namespace A { using namespace C; }
namespace B { using namespace C; }
namespace UnrelInner { int g(int); }
namespace UnrelOuter { using namespace UnrelInner; }
int t3() { using namespace A; return f(3); }
namespace D {
  using namespace A;
  int d_call() { return f(3); }
}
int two_roots() { using namespace A; using namespace B; return f(3); }
int direct_plus_trans_ca() { using namespace C; using namespace A; return f(3); }
int direct_plus_trans_ac() { using namespace A; using namespace C; return f(3); }
int dup_block() { using namespace C; using namespace C; return f(3); }
namespace E {
  using namespace C;
  int block_and_ns() { using namespace C; return f(3); }
}
namespace DupNs {
  using namespace C;
  using namespace C;
  int dup_ns_call() { return f(3); }
}
int direct_block() { using namespace C; return f(3); }
namespace DirectNs {
  using namespace C;
  int direct_ns_call() { return f(3); }
}
namespace InlineHost {
  inline namespace V {
    using namespace C;
    int inline_ns_call() { return f(3); }
  }
}
int direct_with_unrel_trans() { using namespace UnrelOuter; using namespace C; return f(3); }
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("udir_chains.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source compiles");
    let ast = &tu.ast;
    let t = &ast.written_refs;
    let call_on = |line: u32| {
        t.iter()
            .find(|(_, r)| {
                r.role == RefRole::Expr
                    && line_col(&sm, r.range.lo).0 == line
                    && sm.span_text(r.range) == Some("f")
            })
            .map_or_else(|| panic!("missing call `f` on line {line}"), |(id, _)| id)
    };

    // Per line: each route's directive path, as `line:col` of each
    // directive.
    let pos = |d: kiln_ast::DeclId| {
        let (l, c) = line_col(&sm, ast.decls.get(d).loc());
        format!("{l}:{c}")
    };
    for (line, want) in [
        (6u32, &["6:12>2:15"][..]),
        (9, &["8:3>2:15"]),
        (11, &["11:19>2:15", "11:38>3:15"]),
        (12, &["12:30", "12:49>2:15"]),
        (13, &["13:30>2:15", "13:49"]),
        (14, &["14:19", "14:38"]),
        (17, &["16:3", "17:24"]),
        (22, &["20:3", "21:3"]),
        (24, &["24:22"]),
        (27, &["26:3"]),
        (32, &["31:5"]),
        (35, &["35:61"]),
    ] {
        let id = call_on(line);
        assert!(t.routes_complete(id), "line {line}: expected routes_complete");
        let got: Vec<String> = t
            .routes(id)
            .iter()
            .map(|rt| {
                let RouteKind::Ordinary { scope, udir: Some(p), .. } = rt.kind else {
                    panic!("line {line}: expected Ordinary with udir, got {:?}", rt.kind);
                };
                assert_eq!(scope, ast.tu, "line {line}: [namespace.udir]/2 scope");
                let dirs = t.udir_path(&p);
                assert_eq!(matches!(p, UdirPath::Chain(_)), dirs.len() > 1, "line {line}");
                assert_eq!(t.route_udirs(rt), dirs, "line {line}");
                dirs.iter().map(|&d| pos(d)).collect::<Vec<_>>().join(">")
            })
            .collect();
        assert_eq!(got, want, "line {line}");
    }
}

/// WP-3961 cost (spec/ast.md §18.16.4): route collection stays linear in
/// the directives on the paths it reports. A star of 1000 namespaces each
/// nominating `hub`, all nominated at file scope, gives 1000 two-directive
/// routes; 1000 directives to `hub` in one scope give 1000 one-directive
/// routes; a chain of 1000 directives gives one 1000-directive route. Each
/// whole compile stays under one second in a debug build. The file-scope
/// directives name their namespaces with `::`: an unqualified
/// namespace-name lookup searches every directive already in scope, so N
/// of them in one scope cost O(N^2) in lookup alone, routes or not.
#[test]
fn udir_path_routes_scale_linearly() {
    use kiln_ast::written_refs::RouteKind;
    use std::fmt::Write as _;
    const N: usize = 1000;
    let mut star = String::from("namespace hub { int f(int); }\n");
    for i in 0..N {
        writeln!(star, "namespace s{i} {{ using namespace hub; }}").unwrap();
    }
    for i in 0..N {
        writeln!(star, "using namespace ::s{i};").unwrap();
    }
    star.push_str("int g() { return f(1); }\n");
    let mut dups = String::from("namespace hub { int f(int); }\n");
    for _ in 0..N {
        dups.push_str("using namespace ::hub;\n");
    }
    dups.push_str("int g() { return f(1); }\n");
    let mut chain = String::from("namespace c0 { int f(int); }\n");
    for i in 1..N {
        writeln!(chain, "namespace c{i} {{ using namespace c{}; }}", i - 1).unwrap();
    }
    writeln!(chain, "using namespace c{};", N - 1).unwrap();
    chain.push_str("int g() { return f(1); }\n");
    for (name, src, routes, len) in
        [("star", star, N, 2), ("dups", dups, N, 1), ("chain", chain, 1, N)]
    {
        let sm = SourceManager::new();
        let file = sm.add_virtual(&format!("{name}.cpp"), src).expect("location space");
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
        let target = Target::for_arch(Arch::X86_64);
        let t0 = std::time::Instant::now();
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        let took = t0.elapsed();
        assert_eq!(engine.error_count(), 0, "{name}: the source compiles");
        let t = &tu.ast.written_refs;
        let (id, _) = t
            .iter()
            .find(|(_, r)| r.role == RefRole::Expr && sm.span_text(r.range) == Some("f"))
            .expect("the call");
        assert!(t.routes_complete(id), "{name}: complete");
        let rts = t.routes(id);
        assert_eq!(rts.len(), routes, "{name}: one route per path");
        for rt in rts {
            assert!(matches!(rt.kind, RouteKind::Ordinary { udir: Some(_), .. }), "{name}");
            assert_eq!(t.route_udirs(rt).len(), len, "{name}: the whole path");
        }
        assert!(took < std::time::Duration::from_secs(1), "{name}: {took:?}");
    }
}

/// WP-3885 LOW 2 & LOW 3 & LOW 4: `consteval` non-member operators peel
/// `ConstantExpr` so they hit `written_walk_prov.opers` without re-walking,
/// and UDLs (including `consteval` and class-returning temporaries) match
/// `last_udl` by `ExprId`.
#[test]
fn consteval_operator_and_udl_routes_use_cached_provenance() {
    use kiln_ast::written_refs::RouteKind;
    let src = "\
struct S { int v; };
consteval int operator+(S a, S b) { return a.v + b.v; }
struct Boxed { int v; ~Boxed() {} };
namespace U {
  consteval int operator\"\"_ce(unsigned long long n) { return int(n); }
  Boxed operator\"\"_bx(unsigned long long n) { return Boxed{int(n)}; }
}
using namespace U;
int test_ce() {
  int a = S{1} + S{2};
  int b = 3_ce;
  int c = (4_bx).v;
  return a + b + c;
}
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("consteval_op_udl.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source compiles");
    let ast = &tu.ast;
    let t = &ast.written_refs;

    let op_id = t
        .iter()
        .find(|(_, r)| r.role == RefRole::Operator && line_col(&sm, r.range.lo).0 == 10)
        .map(|(id, _)| id)
        .expect("consteval operator+ on line 10");
    assert!(t.routes_complete(op_id), "consteval operator+ routes should be complete");
    assert!(
        t.routes(op_id).iter().any(|rt| matches!(rt.kind, RouteKind::Ordinary { udir: None, .. })),
        "consteval operator+ should carry Ordinary route from cached walk",
    );

    for (line, label) in [(11u32, "consteval UDL"), (12, "temporary-returning UDL")] {
        let udl_id = t
            .iter()
            .find(|(_, r)| r.role == RefRole::UdSuffix && line_col(&sm, r.range.lo).0 == line)
            .map_or_else(|| panic!("missing UDL on line {line}"), |(id, _)| id);
        assert!(t.routes_complete(udl_id), "{label}: expected routes_complete");
        assert!(
            matches!(t.routes(udl_id), [rt] if matches!(rt.kind, RouteKind::Ordinary { udir: Some(_), .. })),
            "{label}: expected Ordinary udir route, got {:?}",
            t.routes(udl_id),
        );
    }
}

/// WP-3842: a binary `->*` fold whose written operands are non-overloadable
/// (`T*`, `X T::*`) records `dependent_oper_candidates` and two `DEPENDENT`
/// written-ref entries (one per `->*` token, slots 0 and 1) with the
/// definition-context found set and using-directive provenance, plus
/// per-specialization rows (`(builtin)`, `Unqualified` with `udir`, and `Adl`
/// without `udir`).
#[test]
fn binary_arrow_star_fold_written_refs_and_join() {
    let src = "\
struct D { int v; };
struct C { D d; int i; };
namespace adl_ns {
struct D { int v; };
struct C { D d; int i; };
}
namespace u_before {
int operator->*(const D&, int C::*);
}
using namespace u_before;
template <class T, class... X> auto pm_fold(T* p, X T::*... m) { return (p ->* ... ->* m); }
namespace u_after {
int operator->*(D&, int C::*);
}
using namespace u_after;
namespace adl_ns {
int operator->*(D&, int C::*);
}
int use() {
  C c{};
  adl_ns::C ac{};
  return pm_fold(&c, &C::d, &C::i) + pm_fold(&ac, &adl_ns::C::d, &adl_ns::C::i);
}
";
    with_ast(src, |ast, sm| {
        use kiln_ast::expr::ExprKind;
        use kiln_ast::written_refs::{
            PatternNode, REF_DEPENDENT, RefLookup, RefRole, SPEC_BUILTIN,
        };
        let t = &ast.written_refs;
        let folds: Vec<kiln_ast::ExprId> = (1..=ast.exprs.len() as u32)
            .map(kiln_ast::ExprId::new)
            .filter(|&e| ast.exprs.get(e).kind() == ExprKind::CXXFoldExpr)
            .collect();
        assert_eq!(folds.len(), 1, "one binary ->* fold");
        let fold = folds[0];
        let cands = ast
            .dependent_oper_candidates(fold)
            .expect("binary ->* fold must record dependent_oper_candidates");
        assert_eq!(cands.len(), 1, "only u_before::operator->* is in definition set");

        for slot in [0u8, 1u8] {
            let id = t
                .pattern_entry(PatternNode::Oper(fold, slot))
                .unwrap_or_else(|| panic!("missing pattern entry for slot {slot}"));
            let r = t.get(id);
            assert_eq!(r.role, RefRole::Operator);
            assert_ne!(r.flags & REF_DEPENDENT, 0);
            let set = t.found_at_definition(id).expect("found_at_definition");
            assert!(set.adl(), "found set carries ADL");
            assert_eq!(set.decls.len(), 1);

            let rows: Vec<_> = t.specs_of(id).map(|(_, s)| *s).collect();
            let builtins = rows.iter().filter(|s| s.flags & SPEC_BUILTIN != 0).count();
            assert_eq!(builtins, 2, "two specializations each have a built-in step (slot {slot})");
            let unqual = rows
                .iter()
                .find(|s| s.how == RefLookup::Unqualified)
                .expect("Unqualified row via u_before");
            assert!(unqual.udir.is_some(), "Unqualified row via u_before must record udir");
            let adl = rows.iter().find(|s| s.how == RefLookup::Adl).expect("Adl row via adl_ns");
            assert!(adl.udir.is_none(), "Adl row must not record udir");
            assert_eq!(line_col(sm, ast.decls.get(unqual.entity.expect("entity")).loc()).0, 8);
            assert_eq!(line_col(sm, ast.decls.get(adl.entity.expect("entity")).loc()).0, 17);
        }
    });
}

const MEMBER_HEAD_SRC: &str = "struct B { struct X { int m; }; template <class> struct Z { int m; }; };\n\
namespace n { struct S : B { struct X { int m; }; template <class> struct Z { int m; }; }; }\n\
template <class T, class U> concept C = sizeof(U) > 0;\n\
template <class P> struct F { template <class T, typename T::X *Q = nullptr, class U = typename T::X> static int g(T) { return 0; } };\n\
template <class P> struct K { template <class T, typename T::template Z<int> *Q = nullptr, class U = typename T::X> struct I { U u; }; };\n\
template <class P> struct A { template <class T, typename T::X *Q = nullptr, class U = typename T::X> using I = U; };\n\
template <class P> struct V { template <class T, typename T::template Z<int> *Q = nullptr, class U = typename T::X> static constexpr int v = sizeof(U); };\n\
template <class T> int pf() { C<typename T::X> auto v = 0; return v; }\n\
template <class T> C<typename T::X> auto pr() { return 0; }\n\
template <class T> C<typename T::X> auto pv = 0;\n\
int use = F<int>::g(n::S{}) + K<int>::I<n::S>{}.u.m + sizeof(A<int>::I<n::S>) + V<int>::v<n::S> + pf<n::S>() + pr<n::S>() + pv<n::S>;\n\
template <class P> struct UF { template <class T, typename T::X *Q = nullptr, class U = typename T::X> static int g(T) { return 0; } };\n\
template <class P> struct UK { template <class T, typename T::template Z<int> *Q = nullptr, class U = typename T::X> struct I { U u; }; };\n\
template <class T> int upf() { C<typename T::X> auto v = 0; return v; }\n\
UF<int> uf; UK<int> uk;\n";

/// spec/ast.md §18.9.1 "Completeness", §18.9.4 (WP-3919, WP-3920): every
/// dependent name in a used member template's head (a non-type
/// parameter's type, a `T::template Z<int>` type, a default type
/// argument; member function, class, alias and variable templates) and in
/// a used deduced placeholder's type-constraint has a row naming `n::S`'s
/// member; the same names in templates never used (their classes
/// instantiated) have none; and no recording site missed its pattern
/// entry, so "no rows" means "never substituted".
#[test]
fn member_template_head_and_placeholder_rows_are_complete() {
    use kiln_ast::written_refs::REF_DEPENDENT;
    with_ast(MEMBER_HEAD_SRC, |ast, sm| {
        let t = &ast.written_refs;
        assert!(t.spec_misses().is_empty(), "no misses: {:?}", t.spec_misses());
        let (mut used, mut unused) = (0, 0);
        for (id, r) in t.iter() {
            if r.flags & REF_DEPENDENT == 0 {
                continue;
            }
            let (line, _) = line_col(sm, r.range.lo);
            let rows: Vec<_> = t.specs_of(id).map(|(_, s)| *s).collect();
            match line {
                4..=10 => {
                    used += 1;
                    assert!(!rows.is_empty(), "line {line}: a used entry with no rows");
                    for s in &rows {
                        let e = s.entity.expect("resolved");
                        assert_eq!(line_col(sm, ast.decls.get(e).loc()).0, 2, "n::S's member");
                    }
                }
                12..=14 => {
                    unused += 1;
                    assert!(rows.is_empty(), "line {line}: an unused entry with rows {rows:?}");
                }
                _ => {}
            }
        }
        assert_eq!((used, unused), (11, 5));
    });
}

/// spec/ast.md §18.15.1 "Holders" (WP-3957): every recorded token-less row
/// has a holder by the rule of an entry's `enclosing`: a defaulted
/// comparison's rows its function, a structured binding's its
/// decomposition declaration, a conversion in a variable's initializer
/// the variable (claimed like the initializer's names), a conversion in a
/// `static_assert` the assertion, a range-for in a lambda the call
/// operator, and a per-specialization row the pattern's holder (as its
/// expression rows are held by their pattern entry), `spec` naming the
/// specialization.
#[test]
fn token_less_holders_and_claims() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{TokenLessCause, TokenLessRole};
    let src = r"
struct I { int p; bool operator!=(const I&) const; I& operator++(); int operator*() const; };
struct R { I b, e; I begin(); I end(); };
struct V { int x; };
bool operator==(const V&, const V&);
struct Eq { V v; bool operator==(const Eq&) const = default; };
long held = 1;
static_assert(2);
struct Agg { int a, b; };
auto [ga, gb] = Agg{1, 2};
int f(R& r) { auto l = [&] { int s = 0; for (int x : r) s += x; return s; }; return l(); }
template <class T> long g(T t) { long v = t; return v; }
long h() { return g(1) + g(2u); }
";
    let (ast, dump) = parse_tl(src, kiln_lex::Std::Cxx20, false);
    let all: Vec<_> = ast.token_less_selections().copied().collect();
    assert!(all.iter().all(|r| r.holder.is_some()), "every row has a holder:\n{dump}");
    for r in &all {
        let h = r.holder.expect("holder");
        match r.role {
            TokenLessRole::DefaultedCmpMember => {
                assert_eq!(r.cause, TokenLessCause::Decl(ast.first(h)), "{dump}");
                assert_eq!(ast.decls.get(h).kind(), DeclKind::CXXMethod, "{dump}");
            }
            TokenLessRole::Get => {
                assert_eq!(r.cause, TokenLessCause::Decl(h), "{dump}");
            }
            TokenLessRole::RangeBegin | TokenLessRole::RangeNe => {
                assert_eq!(ast.decls.get(h).kind(), DeclKind::CXXMethod, "lambda: {dump}");
            }
            _ => {}
        }
        if let Some(s) = r.spec {
            let pattern = ast.instantiated_from(s).expect("an instantiated specialization");
            let mut cur = Some(h);
            let mut inside = false;
            for _ in 0..16 {
                let Some(c) = cur else { break };
                assert_ne!(ast.first(c), ast.first(s), "held outside the specialization: {dump}");
                if ast.first(c) == ast.first(pattern) {
                    inside = true;
                    break;
                }
                cur = ast.decls.get(c).ctx();
            }
            assert!(inside, "a per-specialization row is held in the pattern: {r:?}\n{dump}");
        }
    }
    // Claims: the variable and the `static_assert` hold their conversions.
    assert!(dump.contains("builtin-conversion -> (builtin) in=held@"), "{dump}");
    assert!(dump.contains("builtin-conversion -> (builtin) in=static_assert@"), "{dump}");
    assert!(dump.contains("in=g@") && !dump.contains("in=g<"), "{dump}");
    assert!(dump.contains("spec=g<int>@") && dump.contains("spec=g<unsigned int>@"), "{dump}");
}

/// WP-3895: written-refs dump must use basename (not command-line relative
/// path) in `(anonymous struct/union at ...)` and must not duplicate enclosing
/// scopes (`U::U::`), for both main-file and included-header declarations.
#[test]
fn written_refs_dump_anonymous_member_basename_and_no_dup_scope() {
    let src = "\
namespace ns {
struct U {
  union {
    struct {
      int x;
    };
    float y;
  };
};
struct S {
  struct {
    int a;
  };
};
U u = { .x = 1 };
U v = { .y = 2.0f };
S s = { .a = 3 };
}
";
    let run_with_path = |path: &str| {
        let sm = SourceManager::new();
        let file = sm.add_virtual(path, src.to_owned()).expect("file");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        let errors: Vec<String> = sink
            .take()
            .iter()
            .filter(|d| d.level >= kiln_diag::Level::Error)
            .map(|d| d.message.clone())
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
        tu.ast.written_refs.dump(&tu.ast, &sm, Some(file))
    };

    let dump_nested = run_with_path("sub/dir/Inputs/anon_member.cpp");
    let dump_flat = run_with_path("anon_member.cpp");
    assert_eq!(dump_nested, dump_flat, "dump must be independent of cwd-relative path");
    assert!(
        !dump_nested.contains("sub/dir/Inputs/"),
        "dump must not embed command-line path:\n{dump_nested}"
    );
    assert!(
        dump_nested.contains(
            "ns::U::(anonymous union at anon_member.cpp:3:3)::(anonymous struct at anon_member.cpp:4:5)::x@5:11"
        ),
        "expected single-scoped nested anonymous struct/union with basename:\n{dump_nested}"
    );
    assert!(
        dump_nested.contains("ns::U::(anonymous union at anon_member.cpp:3:3)::y@7:11"),
        "expected single-scoped anonymous union with basename:\n{dump_nested}"
    );
    assert!(
        dump_nested.contains("ns::S::(anonymous struct at anon_member.cpp:11:3)::a@12:9"),
        "expected single-scoped anonymous struct with basename:\n{dump_nested}"
    );
}

/// WP-3927: a dependent operator whose specialization selects a namespace
/// operator template must resolve ordinary routes against the template
/// (`winner_key`), never against the template's pattern `FunctionDecl`
/// (which would dump `routes=incomplete`), while an instantiated block-scope
/// operator declaration still projects to its block-scope pattern declaration.
#[test]
fn dependent_namespace_operator_template_routes_complete() {
    let src = "\
namespace N {
  template <class T> struct X {};
  template <class T> bool operator<(X<T>, X<T>) { return false; }
  template <class T> bool c(T a) { return a < a; }
  bool u() { return c(X<int>{}); }
}
struct C { int v; };
bool operator==(C a, C b) { return a.v == b.v; }
template <class T> bool op_before(T a, T b) {
  bool operator==(T, T);
  return a == b;
}
template bool op_before<C>(C, C);
";
    let (count, dump, _) = run_src(src, true, |t| {
        for (id, _) in t.iter() {
            for (_, r) in t.specs_of(id) {
                assert!(t.spec_routes_complete(r), "expected complete routes on spec row {r:?}");
            }
        }
    });
    assert!(count > 0);
    assert!(!dump.contains("routes=incomplete"), "must not have incomplete routes:\n{dump}");
    assert!(
        dump.contains("routes=ord(N@1:11->N::operator<@3:27),adl-ns(N@1:11->N::operator<@3:27)"),
        "expected complete ord+adl-ns routes on N::operator<:\n{dump}"
    );
    assert!(
        dump.contains(
            "routes=ord(op_before@9:25->op_before(type-parameter-0-0, type-parameter-0-0)::operator==@10:8),adl-ns(::->operator==@8:6)"
        ),
        "expected complete ord+adl-ns routes on block-scope op_before<C>:\n{dump}"
    );
}

/// spec/ast.md §18.9.1 (WP-3933): definition-resolved template-pattern
/// expression entries that would have been dependent had the enclosing
/// template's arguments been unknown (`[temp.dep.type]/1`,
/// `[temp.dep.expr]/5`) carry `WrittenRef::would_be_dependent()`, while
/// plain non-template code, concrete/global references inside templates,
/// member templates of non-template classes, generic lambdas outside
/// templates, and truly dependent expressions (`REF_DEPENDENT`) do not.
#[test]
fn would_be_dependent_positive_and_negative_pairs() {
    use kiln_ast::written_refs::REF_DEPENDENT;
    let src = "\
int g() { return 1; }
struct Concrete { int m = 2; static constexpr int s = 3; };
struct Base { int bm = 4; static constexpr int bs = 5; };
struct Plain {
  int m = 6; static constexpr int s = 7;
  int f() { return this->m + m + Plain::m + Plain::s; }
  template <class U> int mt(U u) { return this->m + Plain::m + Plain::s + u; }
};
template <class T> struct Simple {
  int m = 1;
  int f(Simple &other) { return other.m; }
};
template <class T> struct DepBase { int dm = 8; static constexpr int ds = 9; };
template <class T> struct Box : Base, DepBase<T> {
  int m = 10; static constexpr int s = 11;
  int f(T t) {
    Concrete c{};
    Box<int> cb{};
    return this->m + m + Box::m + Box<T>::m + Box::s + Box<T>::s + s
         + this->bm + bm + Box::bm + Box<T>::bm + this->bs + Box::bs + Box<T>::bs
         + Base::bs + Concrete::s + c.m + cb.m + Box<int>::s + ::g()
         + this->dm + DepBase<T>::ds + t.val + T::k;
  }
  template <class U> int mt(U u) {
    Concrete c{};
    return this->m + Box::m + Box<T>::m + Box::s + Box<T>::s + c.m + ::g() + u;
  }
  int gl(T t) {
    T local = t;
    return [this, t, local](auto x) {
      return this->m + Box::m + Box<T>::m + t.val + local.val + ::g() + Concrete::s + x;
    }(1);
  }
};
template <int N> struct NttpOuter {
  template <class U> int mt(U u) { return N + u; }
};
int plain_gl(int p) { return [p](auto x) { return p + x + ::g() + Concrete::s; }(1); }
struct Item { int val = 1; static constexpr int k = 2; };
int run() {
  Plain pl{}; Simple<int> si{}; Box<Item> b{}; NttpOuter<5> no{};
  return pl.f() + pl.mt(1) + si.f(si) + b.f(Item{}) + b.mt(1) + b.gl(Item{}) + no.mt(1) + plain_gl(1);
}
";
    with_ast(src, |ast, sm| {
        let t = &ast.written_refs;
        assert!(
            t.spec_misses().is_empty(),
            "normal code must have zero misses: {:?}",
            t.spec_misses()
        );
        // Collect `(line, text)` of every `would_be_dependent` entry, and
        // verify mutual exclusion with `REF_DEPENDENT`.
        let mut marked: Vec<(u32, String)> = Vec::new();
        for (_, r) in t.iter() {
            if r.would_be_dependent() {
                assert_eq!(
                    r.flags & REF_DEPENDENT,
                    0,
                    "would_be_dependent must not overlap REF_DEPENDENT: {r:?}"
                );
                assert!(r.entity.is_some(), "would_be_dependent must be resolved: {r:?}");
                let (line, _) = line_col(sm, r.range.lo);
                let text = sm.span_text(r.range).unwrap_or("?").to_owned();
                marked.push((line, text));
            }
        }
        // Negative lines: Plain::f (6), Plain::mt (7), concrete/global line (21),
        // truly dependent line (22), plain_gl (38), run (42).
        for neg_line in [6u32, 7, 21, 22, 38, 42] {
            let bad: Vec<_> = marked.iter().filter(|(l, _)| *l == neg_line).collect();
            assert!(
                bad.is_empty(),
                "line {neg_line} must have no would_be_dependent entries: {bad:?}"
            );
        }
        // Positive lines:
        let on_line = |line: u32| -> Vec<&str> {
            marked.iter().filter(|(l, _)| *l == line).map(|(_, s)| s.as_str()).collect()
        };
        // Simple<T>::f: other.m
        assert_eq!(on_line(11), vec!["m"]);
        // Box<T>::f: this->m, m, Box::m, Box<T>::m, Box::s, Box<T>::s, s
        assert_eq!(on_line(19), vec!["m", "m", "m", "m", "s", "s", "s"]);
        // Box<T>::f: this->bm, bm, Box::bm, Box<T>::bm, this->bs, Box::bs, Box<T>::bs
        assert_eq!(on_line(20), vec!["bm", "bm", "bm", "bm", "bs", "bs", "bs"]);
        // Box<T>::mt<U>: this->m, Box::m, Box<T>::m, Box::s, Box<T>::s (not c.m, ::g, u)
        assert_eq!(on_line(26), vec!["m", "m", "m", "s", "s"]);
        // Box<T>::gl generic lambda: this->m, Box::m, Box<T>::m, t, local (not ::g, Concrete::s, x)
        assert_eq!(on_line(31), vec!["m", "m", "m", "t", "local"]);
        // NttpOuter<N>::mt<U>: outer NTTP N (not u)
        assert_eq!(on_line(36), vec!["N"]);
    });
}

/// §18.9.1, WP-4192: a concrete lookup gets a row or a miss. A
/// still-dependent call during guide synthesis records no miss.
#[test]
fn concrete_guide_lookup_outcomes() {
    use kiln_ast::decl::DeclKind;
    const GUIDES: &str =
        include_str!("../../../tests/conformance/written_refs/spec-concrete-coverage.cpp");
    const ALIASES: &str =
        include_str!("../../../tests/conformance/written_refs/alias-ctad-pre-key.cpp");

    for keys in [false, true] {
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        with_ast_options(GUIDES, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let [miss] = refs.spec_misses() else {
                panic!("expected one pre-specialization miss: {:?}", refs.spec_misses());
            };
            assert_eq!(line_col(sm, miss.at), (16, 26));
            assert_eq!(ast.decls.get(miss.spec).kind(), DeclKind::ClassTemplate);
            assert!(ast.instantiated_from(miss.spec).is_none());
            assert_eq!(line_col(sm, ast.decls.get(miss.spec).loc()), (15, 28));
            let resolutions = |line, text| {
                refs.specs()
                    .filter(|(_, r)| {
                        let entry = refs.get(r.entry);
                        line_col(sm, entry.range.lo).0 == line
                            && sm.span_text(entry.range) == Some(text)
                            && r.entity.is_some()
                    })
                    .count()
            };
            assert_eq!(resolutions(8, "valid"), 2);
            assert_eq!(resolutions(16, "X"), 1);
        });
        with_ast_options(ALIASES, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            assert!(refs.spec_misses().is_empty());
            let resolved: Vec<_> = refs
                .specs()
                .filter_map(|(_, r)| {
                    let entry = refs.get(r.entry);
                    (line_col(sm, entry.range.lo) == (9, 57)).then_some(r)
                })
                .collect();
            let [row] = resolved.as_slice() else {
                panic!("expected one GA5 resolution: {resolved:?}");
            };
            assert!(row.entity.is_some());
            assert_eq!(ast.decls.get(row.spec).kind(), DeclKind::TypeAliasTemplate);
            assert_eq!(line_col(sm, ast.decls.get(row.spec).loc()), (10, 26));
        });
    }
}

/// A failed partial match reports its attempted lookups. A successful
/// partial match records its outcome in the key when keys are enabled.
#[test]
fn concrete_partial_match_outcomes() {
    use kiln_ast::written_refs::{SpecMiss, SubstKind, SubstOutcome};
    const PARTIAL: &str =
        include_str!("../../../tests/conformance/written_refs/subst-partial-off.cpp");
    const PARTIAL_REPEATED: &str =
        include_str!("../../../tests/conformance/written_refs/spec-partial-missing-occurrence.cpp");
    // Put the final angle in a different expansion range. The match
    // still succeeds, but the enclosing file interval cannot identify
    // the occurrence in the template-id.
    let partial_without_bounds =
        format!("#define CLOSE >\n{}", PARTIAL_REPEATED.replace("T::type>> {", "T::type> CLOSE {"));

    for keys in [false, true] {
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        with_ast_options(&partial_without_bounds, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let (failed, completed): (Vec<&SpecMiss>, Vec<&SpecMiss>) = refs
                .spec_misses()
                .iter()
                .partition(|miss| ast.decls.get(miss.spec).loc() != miss.at);
            let failed: Vec<_> = failed.iter().map(|miss| line_col(sm, miss.at)).collect();
            if keys {
                assert!(failed.is_empty(), "{failed:?}");
                assert!(completed.is_empty(), "{completed:?}");
                let (id, key) = refs
                    .subst_keys()
                    .find(|(_, key)| key.outcome == SubstOutcome::Substituted)
                    .expect("one completed partial match");
                assert_eq!(refs.subst_key_len(), 2);
                assert_eq!(key.kind, SubstKind::PartialMatch);
                assert_eq!(refs.subst_misses(id), 1);
                assert!(key.unaccounted().unwrap() >= 1);
                return;
            }
            assert_eq!(failed, [(16, 48), (16, 66)]);
            let [miss] = completed.as_slice() else {
                panic!("expected one completed partial match miss: {completed:?}");
            };
            assert_eq!(line_col(sm, miss.at), (9, 26));
            let owner = ast.decls.get(miss.spec);
            assert!(ast.partial_spec_info(miss.spec).is_some());
            assert_eq!(owner.loc(), miss.at);
        });
        with_ast_options(PARTIAL, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let misses: Vec<_> =
                refs.spec_misses().iter().map(|miss| line_col(sm, miss.at)).collect();
            if keys {
                assert!(misses.is_empty(), "{misses:?}");
            } else {
                assert_eq!(misses, [(20, 29), (20, 34), (20, 50)]);
            }
            let selects_swap = |entry| sm.span_text(refs.get(entry).range) == Some("swap");
            assert!(!refs.specs().any(|(_, r)| selects_swap(r.entry)));
            let concrete = refs
                .subst_keys()
                .filter(|(_, key)| {
                    key.kind == SubstKind::PartialMatch && key.outcome == SubstOutcome::Substituted
                })
                .flat_map(|(id, _)| refs.subst_rows(id))
                .filter(|r| r.entity.is_some() && selects_swap(r.entry))
                .count();
            assert_eq!(concrete, usize::from(keys));
        });
    }
}

/// One missing pattern link in a later match must not invalidate the
/// complete key for a different match of the same written partial.
#[test]
fn misses_are_local_to_the_substitution_key() {
    use kiln_ast::written_refs::{PatternNode, SubstKind};
    use kiln_lex::Std;
    use kiln_parse::{continue_preprocessed, parse_prefix};
    use kiln_pp::{PpOptions, Preprocessor};

    let sm = SourceManager::new();
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let target = Target::for_arch(Arch::X86_64);
    let opts =
        ParseOptions { written_refs: true, written_ref_keys: true, ..ParseOptions::default() };
    let def = include_str!(
        "../../../tests/conformance/written_refs/subst-partial-dependent-template-qualifier.cpp"
    );
    let file = sm.add_virtual("def.h", def.to_owned()).expect("location space");
    let mut pp_opts = PpOptions::new(Std::Cxx20);
    pp_opts.parser_pragmas = true;
    pp_opts.main_is_header = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.enter_main_file(file);
    let mut prefix = parse_prefix(
        pp,
        Arc::clone(&interner),
        &engine,
        target.clone(),
        &opts,
        ConstexprLimits::default(),
    );
    prefix.ready.expect("prefix at rest");
    let refs = &mut prefix.sema.ast.written_refs;
    let [(id, complete)] = refs.subst_keys().map(|(id, k)| (id, *k)).collect::<Vec<_>>()[..] else {
        panic!("expected one complete partial match");
    };
    assert_eq!(complete.kind, SubstKind::PartialMatch);
    assert_eq!(complete.unaccounted(), Some(0));
    let row = refs
        .subst_rows(id)
        .iter()
        .find(|r| sm.span_text(refs.get(r.entry).range) == Some("X"))
        .expect("row for typename T::X")
        .entry;
    let nodes: Vec<_> = refs
        .pattern_nodes()
        .filter(|(node, entry)| matches!(node, PatternNode::Type(..)) && *entry == row)
        .collect();
    assert!(!nodes.is_empty(), "the original type links");
    for (node, _) in nodes {
        refs.forget_pattern_node(node, row);
    }

    let use_ = "struct Other { using X = int; };\nstatic_assert(E<Other, int>::present == 1);\n";
    let file = sm.add_virtual("inst.cpp", use_.to_owned()).expect("location space");
    let mut pp = Preprocessor::new(&sm, &engine, &interner, PpOptions::new(Std::Cxx20));
    pp.enter_main_file(file);
    let (tu, _) = continue_preprocessed(prefix.sema, pp, &target, &opts);
    assert_eq!(engine.error_count(), 0);
    let refs = &tu.ast.written_refs;
    assert!(refs.spec_misses().is_empty(), "{:?}", refs.spec_misses());
    assert_eq!(refs.subst_key(id), &complete);
    assert_eq!(refs.subst_rows(id).len(), 3);
    assert_eq!(refs.subst_misses(id), 0);
    let [(other_id, other)] = refs.subst_keys().filter(|&(k, _)| k != id).collect::<Vec<_>>()[..]
    else {
        panic!("expected a separate key for the second match");
    };
    assert_eq!(other.kind, complete.kind);
    assert_eq!(other.template, complete.template);
    assert_ne!(other.args, complete.args);
    assert_eq!(refs.subst_misses(other_id), 1);
    assert_eq!(other.unaccounted(), Some(2), "one missing row and one lookup miss");
    assert_eq!(refs.subst_rows(other_id).len(), 2);
}

/// WP-4470 ([temp.arg.general], [temp.spec.partial.match]): a default's
/// keyed miss does not replace its ordinary specialization miss. The miss
/// comes from a repeated dependent type in a requires-expression parameter
/// inside the default's lambda body.
#[test]
fn default_argument_key_keeps_the_specialization_miss() {
    use kiln_ast::written_refs::SubstKind;

    let src = include_str!(
        "../../../tests/conformance/written_refs/subst-default-requires-param-miss.cpp"
    );
    for keys in [false, true] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: keys,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        with_ast_options(src, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let [miss] = refs.spec_misses() else {
                panic!("one ordinary miss: {:?}", refs.spec_misses())
            };
            assert_eq!(line_col(sm, miss.at), (11, 78));
            assert_eq!(line_col(sm, ast.decls.get(miss.spec).loc()), (12, 8));
            if keys {
                let [(id, default), (_, partial)] = refs.subst_keys().collect::<Vec<_>>()[..]
                else {
                    panic!("the default and its enclosing partial match");
                };
                assert_eq!(default.kind, SubstKind::DefaultArg);
                assert_eq!(refs.subst_misses(id), 1);
                assert_eq!(partial.kind, SubstKind::PartialMatch);
                assert_eq!(partial.unaccounted(), Some(0));
            }
        });
    }
    let (off, _, _) = run_keys(src, false);
    let (on, _, _) = run_keys(src, true);
    let ordinary: Vec<_> =
        on.lines().filter(|l| !l.starts_with("keys ") && !l.contains(" key=")).collect();
    assert_eq!(ordinary, off.lines().collect::<Vec<_>>());
}

/// WP-4470, spec/ast.md §18.14.11 check 3: establish ownership by the
/// partial's template-id anchor, and allow a miss retained across a key gap.
#[test]
fn verifier_cross_checks_only_identifiable_partial_match_misses() {
    use kiln_ast::written_refs::{SpecMiss, Unrecorded};
    use kiln_lex::Std;
    use kiln_parse::parse_prefix;
    use kiln_pp::{PpOptions, Preprocessor};

    let src = include_str!(
        "../../../tests/conformance/written_refs/subst-partial-dependent-template-qualifier.cpp"
    );
    for (match_miss, gap, errors) in [(false, false, 0), (true, false, 1), (true, true, 0)] {
        let sm = SourceManager::new();
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let target = Target::for_arch(Arch::X86_64);
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: true, ..ParseOptions::default() };
        let file = sm.add_virtual("def.h", src.to_owned()).expect("location space");
        let mut pp_opts = PpOptions::new(Std::Cxx20);
        pp_opts.parser_pragmas = true;
        pp_opts.main_is_header = true;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
        pp.enter_main_file(file);
        let mut prefix = parse_prefix(
            pp,
            Arc::clone(&interner),
            &engine,
            target,
            &opts,
            ConstexprLimits::default(),
        );
        prefix.ready.expect("prefix at rest");
        let ast = &mut prefix.sema.ast;
        let refs = &mut ast.written_refs;
        let [(id, key)] = refs.subst_keys().collect::<Vec<_>>()[..] else {
            panic!("one partial match")
        };
        let partial = key.template;
        assert_eq!(key.unaccounted(), Some(0));
        let miss = if match_miss {
            SpecMiss {
                spec: partial,
                at: ast.decls.get(partial).loc(),
                frame: kiln_ast::written_refs::SpecMissFrame::KeylessFrame,
            }
        } else {
            let entry = refs.subst_rows(id)[0].entry;
            SpecMiss {
                spec: ast.tu,
                at: refs.get(entry).range.lo,
                frame: kiln_ast::written_refs::SpecMissFrame::Unknown,
            }
        };
        refs.note_spec_miss(miss);
        if gap {
            refs.note_unrecorded_keys(Unrecorded::PrefixKeys { files: 1 });
        }
        prefix.sema.report_written_ref_faults();
        assert_eq!(engine.error_count(), errors, "match_miss={match_miss}, gap={gap}");
    }
}

/// A member's leading return type is rebuilt in the current instantiation
/// before its declaration is complete. The later concrete substitution
/// still records the names of that return type.
#[test]
fn current_instantiation_rebuild_preserves_later_resolutions() {
    let src = "\
struct A { static constexpr int value = 2; };\n\
template<class T> struct C {\n\
\x20 static constexpr int N = sizeof(T);\n\
\x20 decltype(N + T::value) f();\n\
};\n\
template<class T> decltype(C<T>::N + T::value) C<T>::f() {\n\
\x20 return N + T::value;\n\
}\n\
int run() { return C<A>{}.f(); }\n";
    for keys in [false, true] {
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        with_ast_options(src, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            assert!(refs.spec_misses().is_empty(), "{:?}", refs.spec_misses());
            let (entry, _) = refs
                .iter()
                .find(|(_, r)| line_col(sm, r.range.lo) == (6, 41))
                .expect("the dependent name in the out-of-line return type");
            let rows: Vec<_> = refs.specs_of(entry).map(|(_, r)| r).collect();
            let [row] = rows.as_slice() else { panic!("expected one lookup: {rows:?}") };
            let decl = row.entity.expect("the real specialization resolves T::value");
            assert_eq!(line_col(sm, ast.decls.get(decl).loc()), (1, 33));
        });
    }
}

/// A leading type is looked up in the current instantiation once the
/// declarator-id is known. Its resolved names belong to the pattern.
#[test]
fn definition_time_rebuild_resolves_current_instantiation_members() {
    use kiln_ast::written_refs::{REF_DEPENDENT, RefLookup};

    let cases = [
        (
            "template<class T> struct C { using type = int; type f(); };\n\
             template<class T> typename C<T>::type C<T>::f() { return 0; }\n\
             int run() { C<int> c; return c.f(); }\n",
            (2, 34),
            "type",
            (1, 36),
        ),
        (
            "struct A { static constexpr int value = 2; };\n\
             template<class T> struct C { static constexpr int N = sizeof(T); decltype(N + T::value) h(); };\n\
             template<class T> decltype(C<T>::N + T::value) C<T>::h() { return 0; }\n\
             int run() { C<A> c; return c.h(); }\n",
            (3, 34),
            "N",
            (2, 51),
        ),
        (
            "template<class T> struct C { using type = int; static type sm; };\n\
             template<class T> typename C<T>::type C<T>::sm = 0;\n\
             int run() { return C<int>::sm; }\n",
            (2, 34),
            "type",
            (1, 36),
        ),
    ];
    for keys in [false, true] {
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        for (src, position, name, member) in cases {
            with_ast_options(src, &opts, 0, |ast, sm| {
                let refs = &ast.written_refs;
                let (id, entry) = refs
                    .iter()
                    .find(|(_, r)| {
                        line_col(sm, r.range.lo) == position && sm.span_text(r.range) == Some(name)
                    })
                    .expect("the current-instantiation member's pattern row");
                let entity = entry.entity.expect("the written class member");
                assert_eq!(line_col(sm, ast.decls.get(entity).loc()), member);
                assert_eq!(entry.flags & REF_DEPENDENT, 0);
                assert_eq!(entry.how, RefLookup::Qualified);
                assert_eq!(entry.would_be_dependent(), name == "N");
                assert!(refs.specs_of(id).next().is_none());
                assert!(
                    refs.subst_keys()
                        .all(|(key, _)| { refs.subst_rows(key).iter().all(|row| row.entry != id) })
                );
                assert!(refs.spec_misses().is_empty(), "{:?}", refs.spec_misses());
            });
        }
    }
}

#[test]
fn definition_time_rebuild_resolves_inherited_leading_type_members() {
    use kiln_ast::written_refs::{REF_DEPENDENT, RefLookup};

    let src = include_str!(
        "../../../tests/conformance/written_refs/current-instantiation-inherited-leading-type.cpp"
    );
    let (pattern, _) = src.split_once("int run()").expect("instantiation control");
    let cases = [
        ((8, 34), "In", RefRole::Nns, (6, 20), (8, 49)),
        ((8, 38), "type", RefRole::Type, (6, 59), (8, 49)),
        ((9, 27), "In", RefRole::Nns, (6, 20), (9, 40)),
        ((9, 31), "Q", RefRole::Expr, (6, 46), (9, 40)),
    ];
    for keys in [false, true] {
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        for src in [pattern, src] {
            with_ast_options(src, &opts, 0, |ast, sm| {
                let refs = &ast.written_refs;
                for (position, name, role, member, owner) in cases {
                    let mut entries = refs.iter().filter(|(_, entry)| {
                        line_col(sm, entry.range.lo) == position
                            && sm.span_text(entry.range) == Some(name)
                    });
                    let (id, entry) = entries.next().expect("the inherited member's pattern row");
                    assert!(entries.next().is_none(), "duplicate pattern row at {position:?}");
                    let entity = entry.entity.expect("the inherited member");
                    let enclosing = entry.enclosing.expect("the out-of-line definition");
                    assert_eq!(line_col(sm, ast.decls.get(entity).loc()), member);
                    assert_eq!(line_col(sm, ast.decls.get(enclosing).loc()), owner);
                    assert_eq!(entry.role, role);
                    assert_eq!(entry.how, RefLookup::Qualified);
                    assert_eq!(entry.flags & REF_DEPENDENT, 0);
                    assert_eq!(entry.would_be_dependent(), name == "Q");
                    assert!(refs.specs_of(id).next().is_none());
                    assert!(refs.subst_keys().all(|(key, _)| {
                        refs.subst_rows(key).iter().all(|row| row.entry != id)
                    }));
                }
                assert!(refs.spec_misses().is_empty(), "{:?}", refs.spec_misses());
            });
        }
    }
}

#[test]
fn out_of_line_current_instantiation_member_forms_written_refs() {
    use kiln_ast::written_refs::{REF_DEPENDENT, RefLookup};

    type Pos = (u32, u32);
    type DefCase = (Pos, &'static str, RefRole, Pos, Pos, bool);
    type SpecCase = (Pos, &'static str, RefRole, Pos, Pos);

    const DEF_RESOLVED: &[DefCase] = &[
        ((17, 45), "type", RefRole::Type, (12, 9), (17, 61), false),
        ((17, 52), "it", RefRole::Type, (7, 36), (17, 61), false),
        ((18, 45), "type", RefRole::Type, (12, 9), (18, 72), false),
        ((18, 52), "V", RefRole::Expr, (7, 66), (18, 72), false),
        ((19, 45), "type", RefRole::Type, (12, 9), (19, 61), false),
        ((19, 52), "it", RefRole::Type, (7, 36), (19, 61), false),
        ((26, 34), "In2", RefRole::Nns, (25, 41), (26, 50), false),
        ((26, 39), "type", RefRole::Type, (24, 59), (26, 50), false),
        ((27, 27), "In2", RefRole::Nns, (25, 41), (27, 41), false),
        ((27, 32), "Q", RefRole::Expr, (24, 46), (27, 41), true),
        ((34, 34), "In", RefRole::Nns, (33, 32), (34, 49), false),
        ((35, 27), "In", RefRole::Nns, (33, 32), (35, 40), false),
        ((36, 34), "In", RefRole::Nns, (33, 32), (36, 49), false),
        ((46, 27), "E", RefRole::Nns, (41, 18), (46, 40), false),
        ((46, 30), "e1", RefRole::Expr, (41, 22), (46, 40), true),
        ((55, 43), "Tm", RefRole::Nns, (51, 38), (55, 63), false),
        ((55, 52), "type", RefRole::Type, (51, 49), (55, 63), false),
        ((57, 36), "Tm", RefRole::Nns, (51, 38), (57, 54), false),
        ((57, 45), "Q", RefRole::Expr, (51, 80), (57, 54), true),
        ((66, 61), "C", RefRole::Nns, (64, 28), (66, 88), false),
        ((66, 67), "In", RefRole::Nns, (62, 20), (66, 88), false),
        ((66, 71), "type", RefRole::Type, (62, 59), (66, 88), false),
        ((67, 61), "C", RefRole::Nns, (64, 28), (67, 89), false),
        ((67, 67), "Own", RefRole::Nns, (64, 44), (67, 89), false),
    ];
    const SPEC_RESOLVED: &[SpecCase] = &[
        ((18, 59), "value", RefRole::Expr, (8, 33), (18, 72)),
        ((34, 38), "type", RefRole::Type, (33, 71), (34, 49)),
        ((35, 31), "Q", RefRole::Expr, (33, 58), (35, 40)),
        ((36, 38), "type", RefRole::Type, (33, 71), (32, 112)),
        ((67, 72), "type", RefRole::Type, (64, 56), (67, 89)),
    ];

    let src = include_str!(
        "../../../tests/conformance/written_refs/current-instantiation-member-forms.cpp"
    );
    let mut specs_by_mode = Vec::new();
    for keys in [false, true] {
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        with_ast_options(src, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            assert!(refs.spec_misses().is_empty(), "keys={keys}: {:?}", refs.spec_misses());
            let find_unique = |position, name| {
                let mut entries = refs.iter().filter(|(_, e)| {
                    line_col(sm, e.range.lo) == position && sm.span_text(e.range) == Some(name)
                });
                let found = entries.next().unwrap_or_else(|| {
                    panic!("missing row at {position:?} '{name}' (keys={keys})")
                });
                assert!(entries.next().is_none(), "duplicate row at {position:?}");
                found
            };

            for &(position, name, role, member, owner, would_be_dep) in DEF_RESOLVED {
                let (id, entry) = find_unique(position, name);
                let entity = entry.entity.expect("definition-time resolved entity");
                let enclosing = entry.enclosing.expect("enclosing out-of-line declaration");
                assert_eq!(line_col(sm, ast.decls.get(entity).loc()), member, "{position:?}");
                assert_eq!(line_col(sm, ast.decls.get(enclosing).loc()), owner, "{position:?}");
                assert_eq!(entry.role, role, "{position:?}");
                assert_eq!(entry.how, RefLookup::Qualified, "{position:?}");
                assert_eq!(entry.flags & REF_DEPENDENT, 0, "{position:?}");
                assert_eq!(entry.would_be_dependent(), would_be_dep, "{position:?}");
                assert!(refs.specs_of(id).next().is_none(), "{position:?}");
            }

            for &(position, name, role, member, spec_loc) in SPEC_RESOLVED {
                let (id, entry) = find_unique(position, name);
                assert_eq!(entry.role, role, "{position:?}");
                assert_ne!(entry.flags & REF_DEPENDENT, 0, "{position:?}");
                let rows: Vec<_> = refs.specs_of(id).map(|(_, r)| r).collect();
                let [row] = rows.as_slice() else {
                    panic!("expected one spec row at {position:?} '{name}': {rows:?}");
                };
                let entity = row.entity.expect("specialization-resolved entity");
                assert_eq!(line_col(sm, ast.decls.get(entity).loc()), member, "{position:?}");
                assert_eq!(line_col(sm, ast.decls.get(row.spec).loc()), spec_loc, "{position:?}");
            }

            let snapshot: Vec<_> = refs
                .specs()
                .map(|(_, r)| {
                    let e = refs.get(r.entry);
                    (
                        line_col(sm, e.range.lo),
                        line_col(sm, e.range.hi),
                        e.role,
                        line_col(sm, ast.decls.get(r.spec).loc()),
                        r.entity.map(|d| line_col(sm, ast.decls.get(d).loc())),
                        r.found.map(|d| line_col(sm, ast.decls.get(d).loc())),
                        r.how,
                    )
                })
                .collect();
            specs_by_mode.push(snapshot);
        });
    }
    assert_eq!(specs_by_mode[0], specs_by_mode[1], "specs() must be identical with keys off vs on");
}

#[test]
fn definition_time_rebuild_uses_the_base_type_occurrence() {
    let src = "\
template<class T> struct C { using Type = int; static Type value; };\n\
template<class T> alignas(sizeof(typename C<T>::Type)) typename C<T>::Type C<T>::value;\n\
int read() { return C<int>::value; }\n";
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        let named = |column| {
            refs.iter()
                .find(|(_, r)| line_col(sm, r.range.lo) == (2, column))
                .expect("the written type occurrence")
                .1
                .entity
        };
        assert!(named(49).is_none(), "an attribute operand has its own lookup context");
        let entity = named(71).expect("the rebuilt leading type names C::Type");
        assert_eq!(line_col(sm, ast.decls.get(entity).loc()), (1, 36));
    });
}

#[test]
#[allow(clippy::too_many_lines, reason = "one C++ fixture checks the written occurrence order")]
fn repeated_leading_types_resolve_at_each_occurrence() {
    let pattern = "template<class A, class B, class C> struct P {};
struct Input { using Z = int; };
template<class T> struct Traits { using Z = T; };
template<class T>
P<typename T::Z, typename T::Z, typename T::Z> free_fn() { return {}; }
template<class T> struct C {
  static P<typename T::Z, typename T::Z, typename T::Z> inside() { return {}; }
  using Alias = Traits<T>;
  static P<typename Alias::Z, typename Alias::Z, typename Alias::Z> by_alias();
  template<class U> struct In { using Z = int; };
  static P<typename C<T>::template In<T>::Z, typename C<T>::template In<T>::Z, typename C<T>::template In<T>::Z> by_member();
};
template<class T>
P<typename C<T>::Alias::Z, typename C<T>::Alias::Z, typename C<T>::Alias::Z> C<T>::by_alias() { return {}; }
template<class T>
P<typename C<T>::template In<T>::Z, typename C<T>::template In<T>::Z, typename C<T>::template In<T>::Z> C<T>::by_member() { return {}; }
template<class T>
P<P<typename T::Z, typename T::Z, typename T::Z>, typename T::Z, int> nested() { return {}; }
#define DEP typename T::Z
template<class T>
P<DEP, DEP, DEP> macro_fn() { return {}; }
template<class A, decltype(sizeof 0) Size, class B> struct WithSize {};
struct MacroInput { using Type = int; };
#define TYPE(T) typename T::Type
template<class T>
WithSize<typename T::Type, sizeof(TYPE(T)), typename T::Type> macro_size() { return {}; }
template<class T> T get();
template<class T>
P<typename T::Type, decltype(get<TYPE(T)>()), typename T::Type> macro_arg() { return {}; }
template<class...> using Ignored = int;
template<class T>
Ignored<typename T::Z, typename T::Z, typename T::Z> ignored() { return 0; }
template<class A, bool, class B> struct Checked {};
template<class T>
Checked<typename T::Z, requires { typename T::Nope; typename T::Z; }, typename T::Z> checked() { return {}; }
template<class T>
Checked<typename T::Type, requires (TYPE(T) p) { TYPE(T); }, typename T::Type> checked_params() { return {}; }
template<class T>
P<typename T::Type, decltype([] (TYPE(T) x) { return x; }(0)), typename T::Type> lambda_param() { return {}; }
template<class T>
typename T::Z (*returned(typename T::Z))(typename T::Z, typename T::Z) { return nullptr; }
template<class T>
typename T::Type (*cursor())[sizeof(typename T::Type)] { return nullptr; }
template<class T>
typename T::Type (*ptr())(typename T::Type) noexcept(sizeof(typename T::Type) != 0) { return nullptr; }
";
    let used = format!(
        "{pattern}auto a = free_fn<Input>();\n\
         auto b = C<Input>::inside();\n\
         auto c = C<Input>::by_alias();\n\
         auto d = C<Input>::by_member();\n\
         auto e = nested<Input>();\n\
         auto f = macro_fn<Input>();\n\
         auto g = macro_size<MacroInput>();\n\
         auto h = macro_arg<MacroInput>();\n\
         auto i = ignored<Input>();\n\
         auto j = checked<Input>();\n\
         auto k = checked_params<MacroInput>();\n\
         auto l = lambda_param<MacroInput>();\n\
         auto m = returned<Input>(0);\n\
         auto n = cursor<MacroInput>();\n\
         auto o = ptr<MacroInput>();\n"
    );
    let cases = [
        (5, &[15, 30, 45][..], "Z", (2, 22), (5, 48)),
        (7, &[24, 39, 54], "Z", (2, 22), (6, 26)),
        (9, &[28, 47, 66], "Z", (3, 41), (6, 26)),
        (11, &[43, 77, 111], "Z", (10, 39), (6, 26)),
        (14, &[25, 50, 75], "Z", (3, 41), (14, 84)),
        (16, &[34, 68, 102], "Z", (10, 39), (16, 111)),
        (18, &[17, 32, 47, 63], "Z", (2, 22), (18, 71)),
        (21, &[3, 8, 13], "Z", (2, 22), (21, 18)),
        (26, &[22, 35, 57], "Type", (23, 27), (26, 63)),
        (29, &[15, 34, 59], "Type", (23, 27), (29, 65)),
        (32, &[21, 36, 51], "Z", (2, 22), (32, 54)),
        (35, &[21, 83], "Z", (2, 22), (35, 86)),
        (37, &[21, 37, 50, 74], "Type", (23, 27), (37, 80)),
        (39, &[15, 34, 76], "Type", (23, 27), (39, 82)),
        (41, &[13, 38, 54, 69], "Z", (2, 22), (41, 17)),
        (43, &[13, 49], "Type", (23, 27), (43, 20)),
        (45, &[13, 39, 73], "Type", (23, 27), (45, 20)),
    ];
    for keys in [false, true] {
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        with_ast_options(pattern, &opts, 0, |ast, _| {
            assert!(ast.written_refs.spec_misses().is_empty());
        });
        with_ast_options(&used, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            for (line, columns, name, target, owner) in cases {
                for &col in columns {
                    let at = (line, col);
                    let (id, _) = refs
                        .iter()
                        .find(|(id, row)| {
                            row.role == RefRole::Type
                                && sm.span_text(row.range) == Some(name)
                                && line_col(sm, sm.expansion_loc(refs.name_lo(*id))) == at
                        })
                        .unwrap_or_else(|| panic!("no written {name} at {at:?}"));
                    let rows: Vec<_> = refs.specs_of(id).map(|(_, row)| row).collect();
                    let [row] = rows.as_slice() else {
                        panic!("expected one substitution row at {at:?}, got {rows:?}");
                    };
                    let entity = row.entity.expect("the resolved type alias");
                    assert_eq!(line_col(sm, ast.decls.get(entity).loc()), target, "{at:?}");
                    assert_eq!(line_col(sm, ast.decls.get(row.spec).loc()), owner, "{at:?}");
                }
            }
            let skipped = entry_at(refs, sm, (35, 65));
            assert!(refs.specs_of(skipped).next().is_none());
            assert!(refs.spec_misses().is_empty(), "{:?}", refs.spec_misses());
        });
    }
}

/// A missing pattern link accounts for its own occurrence without
/// borrowing a surviving link from another spelling of the same type.
#[test]
fn repeated_leading_types_report_each_missing_link() {
    use kiln_ast::written_refs::PatternNode;
    use kiln_lex::Std;
    use kiln_parse::{continue_preprocessed, parse_prefix};
    use kiln_pp::{PpOptions, Preprocessor};

    let pattern = "\
template<class A, class B, class C> struct P {};
struct Input { using Z = int; };
template<class T> P<typename T::Z, typename T::Z, typename T::Z> f() { return {}; }
";
    let pp_opts = |header| {
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.parser_pragmas = true;
        opts.main_is_header = header;
        opts
    };
    for keys in [false, true] {
        let sm = SourceManager::new();
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let target = Target::for_arch(Arch::X86_64);
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        let file = sm.add_virtual("def.h", pattern.to_owned()).expect("location space");
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts(true));
        pp.enter_main_file(file);
        let mut prefix = parse_prefix(
            pp,
            Arc::clone(&interner),
            &engine,
            target.clone(),
            &opts,
            ConstexprLimits::default(),
        );
        prefix.ready.expect("prefix at rest");
        let refs = &mut prefix.sema.ast.written_refs;
        let missing = [(3, 33), (3, 63)];
        for at in missing {
            let id = entry_at(refs, &sm, at);
            let (node, _) = refs
                .pattern_nodes()
                .find(|(node, entry)| matches!(node, PatternNode::Type(..)) && *entry == id)
                .expect("the original type link");
            refs.forget_pattern_node(node, id);
        }
        let file = sm
            .add_virtual("inst.cpp", "auto value = f<Input>();\n".to_owned())
            .expect("location space");
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts(false));
        pp.enter_main_file(file);
        let (tu, _) = continue_preprocessed(prefix.sema, pp, &target, &opts);
        assert_eq!(engine.error_count(), 0);
        let ast = &tu.ast;
        let refs = &ast.written_refs;
        let surviving = entry_at(refs, &sm, (3, 48));
        let rows: Vec<_> = refs.specs_of(surviving).map(|(_, row)| row).collect();
        let [row] = rows.as_slice() else { panic!("expected one surviving row, got {rows:?}") };
        let entity = row.entity.expect("the resolved Input::Z");
        assert_eq!(line_col(&sm, ast.decls.get(entity).loc()), (2, 22));
        assert_eq!(line_col(&sm, ast.decls.get(row.spec).loc()), (3, 66));
        // Explicit argument substitution has the written template as its
        // owner. The final substitution has the formed specialization.
        let (_, spec) = ast.spec_info(row.spec).expect("the formed specialization");
        let mut expected: Vec<_> = [spec.template, row.spec]
            .into_iter()
            .flat_map(|owner| missing.map(|at| (owner, at)))
            .collect();
        expected.sort_unstable();
        let mut misses: Vec<_> =
            refs.spec_misses().iter().map(|miss| (miss.spec, line_col(&sm, miss.at))).collect();
        misses.sort_unstable();
        assert_eq!(misses, expected);
        for at in missing {
            let id = entry_at(refs, &sm, at);
            assert!(refs.specs_of(id).next().is_none(), "misattributed row at {at:?}");
        }
    }
}

/// A lost link for a member-pointer class type fails closed at the
/// qualifier, even when the same type has another written occurrence.
#[test]
fn member_pointer_qualifier_reports_missing_link() {
    use kiln_ast::written_refs::PatternNode;
    use kiln_lex::Std;
    use kiln_parse::{continue_preprocessed, parse_prefix};
    use kiln_pp::{PpOptions, Preprocessor};

    let pattern = "\
template<class A, class B> struct P {};
struct S { struct X {}; };
template<class T> P<int T::X::*, int T::X::*> f() { return {}; }
";
    let pp_opts = |header| {
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.parser_pragmas = true;
        opts.main_is_header = header;
        opts
    };
    for keys in [false, true] {
        let sm = SourceManager::new();
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let target = Target::for_arch(Arch::X86_64);
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        let file = sm.add_virtual("def.h", pattern.to_owned()).expect("location space");
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts(true));
        pp.enter_main_file(file);
        let mut prefix = parse_prefix(
            pp,
            Arc::clone(&interner),
            &engine,
            target.clone(),
            &opts,
            ConstexprLimits::default(),
        );
        prefix.ready.expect("prefix at rest");
        let at = (3, 28);
        let refs = &mut prefix.sema.ast.written_refs;
        let missing = entry_at(refs, &sm, at);
        let (node, _) = refs
            .pattern_nodes()
            .find(|(node, entry)| matches!(node, PatternNode::Type(..)) && *entry == missing)
            .expect("the member-pointer class type link");
        refs.forget_pattern_node(node, missing);

        let file = sm
            .add_virtual("inst.cpp", "auto value = f<S>();\n".to_owned())
            .expect("location space");
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts(false));
        pp.enter_main_file(file);
        let (tu, _) = continue_preprocessed(prefix.sema, pp, &target, &opts);
        assert_eq!(engine.error_count(), 0);
        let ast = &tu.ast;
        let refs = &ast.written_refs;
        assert!(refs.specs_of(missing).next().is_none());
        let surviving = entry_at(refs, &sm, (3, 41));
        let rows: Vec<_> = refs.specs_of(surviving).map(|(_, row)| row).collect();
        let [row] = rows.as_slice() else { panic!("expected one surviving row, got {rows:?}") };
        let entity = row.entity.expect("the resolved S::X");
        assert_eq!(line_col(&sm, ast.decls.get(entity).loc()), (2, 19));
        let (_, spec) = ast.spec_info(row.spec).expect("the formed specialization");
        let mut owners: Vec<_> = refs
            .spec_misses()
            .iter()
            .map(|miss| {
                assert_eq!(line_col(&sm, miss.at), at);
                miss.spec
            })
            .collect();
        owners.sort_unstable();
        assert_eq!(owners, [spec.template, row.spec]);
    }
}

/// Overload resolution in the rebuild resolves the free-function name
/// on the written pattern as well as its current-instantiation arguments.
#[test]
fn definition_time_rebuild_resolves_nonmember_calls() {
    use kiln_ast::written_refs::{REF_DEPENDENT, RouteState};

    let src = "\
int g(int); long g(long);\n\
namespace ns { int q(int); long q(long); }\n\
template<class T> struct C {\n\
\x20 static constexpr int N = 1;\n\
\x20 decltype(g(N)) h(); decltype(ns::q(N)) h2();\n\
\x20 static decltype(g(N)) sv;\n\
};\n\
template<class T> decltype(g(C<T>::N)) C<T>::h() { return 0; }\n\
template<class T> decltype(ns::q(C<T>::N)) C<T>::h2() { return 0; }\n\
template<class T> decltype(g(C<T>::N)) C<T>::sv = 0;\n\
int run() { C<int> c; return c.h() + c.h2() + C<int>::sv; }\n";
    let partial = "\
int g(int); long g(long);\n\
template<class T> struct C;\n\
template<class T> struct C<T*> {\n\
\x20 static constexpr int N = 1;\n\
\x20 decltype(g(N)) h();\n\
};\n\
template<class T> decltype(g(C<T*>::N)) C<T*>::h() { return 0; }\n\
int run() { return C<int*>{}.h(); }\n";
    for keys in [false, true] {
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        let check = |ast: &kiln_ast::Ast, sm: &SourceManager, calls: &[[(u32, u32); 2]]| {
            let refs = &ast.written_refs;
            assert!(refs.spec_misses().is_empty(), "{:?}", refs.spec_misses());
            for &[position, target] in calls {
                let (id, entry) = refs
                    .iter()
                    .find(|(_, r)| line_col(sm, r.range.lo) == position)
                    .expect("the written callee");
                let entity = entry.entity.expect("the selected overload");
                assert_eq!(line_col(sm, ast.decls.get(entity).loc()), target);
                assert_eq!(entry.flags & REF_DEPENDENT, 0);
                assert!(!entry.would_be_dependent());
                assert_eq!(refs.route_state(id), RouteState::Complete);
                assert_eq!(
                    refs.routes(id).iter().filter(|r| refs.route_selected(id, r)).count(),
                    1,
                );
                assert!(refs.specs_of(id).next().is_none());
            }
        };
        with_ast_options(src, &opts, 0, |ast, sm| {
            check(ast, sm, &[[(8, 28), (1, 5)], [(9, 32), (2, 20)], [(10, 28), (1, 5)]]);
        });
        with_ast_options(partial, &opts, 0, |ast, sm| check(ast, sm, &[[(7, 28), (1, 5)]]));
    }
}

/// spec/ast.md §18.9.4 "Misses" (WP-3933): expression and operator recording
/// sites note a `SpecMiss` instead of silently dropping a row when a
/// dependent expression's or operator's pattern node is missing, while normal
/// expression substitution records spec rows with zero `SpecMiss`es.
#[test]
fn expression_spec_miss_backstop_catches_missing_pattern_nodes() {
    use kiln_ast::written_refs::PatternNode;
    use kiln_lex::Std;
    use kiln_parse::{continue_preprocessed, parse_prefix};
    use kiln_pp::{PpOptions, Preprocessor};
    let src = "\
struct A { int val; int operator+(const A &o) const { return val + o.val; } };
template <class T> int f(T t) { return t.val + (t + t); }
template int f<A>(A);
";
    // Control run: normal parse has zero misses and records rows for `val` and `+`.
    with_ast(src, |ast, _| {
        assert!(ast.written_refs.spec_misses().is_empty(), "{:?}", ast.written_refs.spec_misses());
        assert!(ast.written_refs.spec_len() >= 3);
    });

    // Now parse the template definition as a prefix, intentionally forget its
    // `PatternNode::Expr` and `PatternNode::Oper` entries to simulate dropped
    // pattern nodes, and instantiate `f<A>` — the backstop must record
    // explicit `SpecMiss` entries rather than dropping the rows silently.
    let def_src = "\
struct A { int val; int operator+(const A &o) const { return val + o.val; } };
template <class T> int f(T t) { return t.val + (t + t); }
";
    let sm = SourceManager::new();
    let f1 = sm.add_virtual("def.h", def_src.to_owned()).expect("file");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
    let pp_opts = |header: bool| {
        let mut o = PpOptions::new(Std::Cxx26);
        o.parser_pragmas = true;
        o.main_is_header = header;
        o
    };
    let mut pp1 = Preprocessor::new(&sm, &engine, &interner, pp_opts(true));
    pp1.enter_main_file(f1);
    let mut prefix = parse_prefix(
        pp1,
        Arc::clone(&interner),
        &engine,
        target.clone(),
        &opts,
        ConstexprLimits::default(),
    );
    prefix.ready.expect("prefix at rest");
    let dropped_nodes: Vec<(PatternNode, kiln_ast::written_refs::WrittenRefId)> =
        prefix.sema.ast.written_refs.pattern_nodes().collect();
    assert!(
        dropped_nodes.iter().any(|(n, _)| matches!(n, PatternNode::Expr(_)))
            && dropped_nodes.iter().any(|(n, _)| matches!(n, PatternNode::Oper(_, _))),
        "expected both Expr and Oper pattern nodes before dropping: {dropped_nodes:?}"
    );
    for &(node, id) in &dropped_nodes {
        prefix.sema.ast.written_refs.forget_pattern_node(node, id);
    }
    assert!(!prefix.sema.ast.written_refs.has_pattern_nodes());

    let f2 = sm.add_virtual("inst.cpp", "template int f<A>(A);\n".to_owned()).expect("file");
    let mut pp2 = Preprocessor::new(&sm, &engine, &interner, pp_opts(false));
    pp2.enter_main_file(f2);
    let (tu, _pp) = continue_preprocessed(prefix.sema, pp2, &target, &opts);
    let errs: Vec<_> =
        sink.take().into_iter().filter(|d| d.level >= kiln_diag::Level::Error).collect();
    assert!(errs.is_empty(), "{errs:?}");
    let misses = tu.ast.written_refs.spec_misses();
    assert!(
        misses.len() >= 3,
        "expected misses for dropped `t.val`, outer `+`, and inner `+`, got {misses:?}"
    );
    // Line 2: `template <class T> int f(T t) { return t.val + (t + t); }`
    // `val` is at col 42, outer `+` at col 46, inner `+` at col 51.
    for position in [(2, 42), (2, 46), (2, 51)] {
        let miss = misses
            .iter()
            .find(|m| line_col(&sm, m.at) == position)
            .unwrap_or_else(|| panic!("missing expression miss at {position:?} in {misses:?}"));
        assert_ne!(miss.spec, tu.ast.tu, "the function specialization owns this miss");
        assert!(tu.ast.spec_info(miss.spec).is_some());
    }
    let miss_locs: Vec<(u32, u32)> = misses.iter().map(|m| line_col(&sm, m.at)).collect();

    // Verify those expression/operator `SpecMiss` entries round-trip through
    // the PCH snapshot `WrittenRefsSection` identically.
    let mut w = kiln_snap::Writer::new();
    tu.ast.put_written_refs(&mut w);
    let bytes = w.into_bytes();
    let mut restored = tu.ast;
    let mut r = kiln_snap::Reader::new(&bytes);
    restored.get_written_refs(&mut r, (true, false), 0).expect("restored written refs");
    assert_eq!(r.remaining(), 0);
    let restored_locs: Vec<(u32, u32)> =
        restored.written_refs.spec_misses().iter().map(|m| line_col(&sm, m.at)).collect();
    assert_eq!(restored_locs, miss_locs, "expression spec_misses must survive snapshot round-trip");
}

/// spec/ast.md §18.9.1 (WP-3933 r2): constructor member initializers (`mem-init`)
/// of the current instantiation carry `would-be-dep` (matching `this->m`), while
/// base-class initializers and plain-class member initializers do not; a member
/// template's own template parameter `K` is not marked `would-be-dep` (while an
/// enclosing member `s` in its default argument is); and members of a local
/// class defined inside a templated member function carry `would-be-dep` as
/// members of a templated class / current instantiation (`[temp.pre]/8`,
/// `[temp.dep.type]/1`).
#[test]
fn would_be_dependent_mem_init_member_tmpl_and_local_class() {
    use kiln_ast::written_refs::{REF_DEPENDENT, RefRole};
    let src = "\
struct Base { int bm = 1; Base() {} };
struct Plain : Base {
  int m;
  Plain() : Base(), m(1) {}
  template <class U> Plain(U u) : Base(), m(u) {}
};
template <class T> struct A : Base {
  int m;
  static constexpr int s = 2;
  A() : Base(), m(s) {}
  template <int K = s> int dt() { return K; }
  int local_user() {
    struct Local {
      int lx;
      Local() : lx(1) {}
      int g() { return lx; }
    };
    Local l;
    return l.g() + l.lx;
  }
};
int run() {
  Plain p1; Plain p2(3);
  A<int> a;
  return p1.m + p2.m + a.m + a.dt() + a.dt<9>() + a.local_user();
}
";
    with_ast(src, |ast, sm| {
        let t = &ast.written_refs;
        assert!(t.spec_misses().is_empty(), "zero misses expected: {:?}", t.spec_misses());
        let mut marked: Vec<(u32, RefRole, String)> = Vec::new();
        for (_, r) in t.iter() {
            if r.would_be_dependent() {
                assert_eq!(r.flags & REF_DEPENDENT, 0);
                assert!(r.entity.is_some());
                let (line, _) = line_col(sm, r.range.lo);
                let text = sm.span_text(r.range).unwrap_or("?").to_owned();
                marked.push((line, r.role, text));
            }
        }
        let on_line = |line: u32| -> Vec<(RefRole, &str)> {
            marked.iter().filter(|(l, _, _)| *l == line).map(|(_, r, s)| (*r, s.as_str())).collect()
        };
        // Plain constructors (lines 4, 5) have no would-be-dep entries.
        assert!(on_line(4).is_empty(), "Plain() mem-init must not be marked: {:?}", on_line(4));
        assert!(on_line(5).is_empty(), "Plain(U) mem-init must not be marked: {:?}", on_line(5));
        // A() : Base(), m(s) {} (line 10): m (MemInit) and s (Expr), NOT Base.
        assert_eq!(on_line(10), vec![(RefRole::MemInit, "m"), (RefRole::Expr, "s")]);
        // template<int K = s> int dt() { return K; } (line 11): s only, NOT K!
        assert_eq!(on_line(11), vec![(RefRole::Expr, "s")]);
        // Local() : lx(1) {} (line 15): lx (MemInit).
        assert_eq!(on_line(15), vec![(RefRole::MemInit, "lx")]);
        // int g() { return lx; } (line 16): lx (Expr).
        assert_eq!(on_line(16), vec![(RefRole::Expr, "lx")]);
        // return l.g() + l.lx; (line 19): g and lx (Member), NOT l.
        assert_eq!(on_line(19), vec![(RefRole::Member, "g"), (RefRole::Member, "lx")]);
    });
}

/// WP-3933 perf guard: substituting a deep chain of non-dependent binary
/// operators (`template<int N> int f(){ return N+N+...; }`, 8,000 terms, 4
/// instantiations) with written-ref recording on must stay linear (not
/// quadratic from calling `contains_errors` before `should_have_oper` in
/// `maybe_note_oper_spec_miss`) and record zero `SpecMiss`es.
#[test]
#[ignore = "8000-term perf guard; run explicitly with --ignored --nocapture"]
fn deep_non_dependent_operator_chain_linear_with_written_refs() {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            use std::fmt::Write as _;

            let terms = 8000usize;
            let mut src = String::with_capacity(terms * 2 + 256);
            src.push_str("template<int N> int f() { return N");
            for _ in 1..terms {
                src.push_str("+N");
            }
            src.push_str("; }\nint g() { return ");
            let _ = writeln!(src, "f<1>() + f<2>() + f<3>() + f<4>(); }}");

            let sm = SourceManager::new();
            let file = sm.add_virtual("wp3933_deep_chain.cpp", src).expect("file");
            let interner = Arc::new(Interner::new());
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
            let target = Target::for_arch(Arch::X86_64);
            let t0 = std::time::Instant::now();
            let tu =
                parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
            let elapsed = t0.elapsed();
            eprintln!(
                "WP-3933 8000-term x4 instantiations (written_refs=on): {:.3}s, refs={}, misses={}",
                elapsed.as_secs_f64(),
                tu.ast.written_refs.len(),
                tu.ast.written_refs.spec_misses().len(),
            );
            assert_eq!(engine.error_count(), 0, "expected zero diagnostics");
            assert!(
                tu.ast.written_refs.spec_misses().is_empty(),
                "expected zero spec misses, got {:?}",
                tu.ast.written_refs.spec_misses(),
            );
        })
        .expect("spawn perf guard worker")
        .join()
        .expect("perf guard worker panicked");
}

/// Walks `ast.decls.lexical_ctx` from `d`, returning the first enclosing
/// class declaration (`CXXRecord` / `ClassTemplateSpecialization` /
/// `ClassTemplatePartialSpecialization`), if any.
fn lexical_enclosing_class(
    ast: &kiln_ast::Ast,
    mut d: kiln_ast::DeclId,
) -> Option<kiln_ast::DeclId> {
    for _ in 0..64 {
        let parent = ast.decls.lexical_ctx(d)?;
        if kiln_ast::assoc::is_class_kind(ast.decls.get(parent).kind()) {
            return Some(parent);
        }
        d = parent;
    }
    None
}

/// WP-4018: qualified non-enclosing vs unqualified friend function template
/// specialization parity on the exact repro.
#[test]
fn qualified_friend_param_owner_repro_parity() {
    use kiln_ast::decl::DeclKind;

    let qual_src = "\
namespace acme { template <class U> constexpr int g(U u) { return u.p; } }
namespace legacy {
  struct C {
    friend constexpr int ::acme::g<>(C);
  private:
    int p = 1;
  };
}
static_assert(::acme::g(legacy::C{}) == 1);
";
    let unqual_src = "\
namespace legacy {
  template <class U> constexpr int g(U u) { return u.p; }
  struct C {
    friend constexpr int g<>(C);
  private:
    int p = 1;
  };
}
static_assert(legacy::g(legacy::C{}) == 1);
";
    let check_repro = |src: &str, label: &str| {
        with_ast(src, |ast, sm| {
            let legacy = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::Namespace
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == "legacy")
                })
                .expect("namespace legacy");
            let class_c = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == "C")
                })
                .expect("struct legacy::C");
            let friend_decl = ast
                .decls
                .members(class_c)
                .find(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
                .expect("Friend decl in legacy::C");
            let c_ref = ast
                .written_refs
                .iter()
                .find(|(_, r)| {
                    r.role == RefRole::Type
                        && r.entity == Some(class_c)
                        && r.enclosing.is_some_and(|e| ast.decls.get(e).kind() == DeclKind::ParmVar)
                })
                .map_or_else(
                    || panic!("{label}: missing Type written_ref for C in param"),
                    |(_, r)| *r,
                );
            let pv = c_ref.enclosing.expect("enclosing ParmVar");
            assert_eq!(
                ast.decls.get(pv).ctx(),
                Some(friend_decl),
                "{label}: ParmVar ctx must be the Friend decl"
            );
            assert_eq!(
                ast.decls.lexical_ctx(pv),
                Some(friend_decl),
                "{label}: ParmVar lexical_ctx must be the Friend decl"
            );
            assert_eq!(
                lexical_enclosing_class(ast, pv),
                Some(class_c),
                "{label}: ParmVar must resolve lexically to legacy::C"
            );
            assert_eq!(
                ast.enclosing_namespace(pv),
                legacy,
                "{label}: ParmVar enclosing_namespace must be legacy"
            );
            let dump = ast.written_refs.dump(ast, sm, None);
            assert!(
                dump.contains("type  'C' -> legacy::C@") && dump.contains("in=(anonymous)@"),
                "{label}: unexpected dump:\n{dump}"
            );
        });
    };
    check_repro(qual_src, "qualified non-enclosing");
    check_repro(unqual_src, "unqualified");
}

const ALL_FRIEND_SHAPES: &str = "\
template <class U> constexpr int top_g(U u) { return u.p; }
namespace legacy { struct C; }
void top_f(legacy::C);

namespace acme {
  template <class U> constexpr int g(U u) { return u.p; }
  template <class U> constexpr int g_fp(void (*)(U)) { return 1; }
  template <class U> constexpr auto g_ret(U) -> void (*)(U) { return nullptr; }
  template <class U, class V> constexpr int g_dep(U x, V) { return x.p; }
  int f(legacy::C);
  int f_fp(void (*)(legacy::C));
  template <class T, class... Ts> void ft(T, legacy::C, Ts...);
  struct Other {
    Other(legacy::C);
    int m(legacy::C);
    template <class U> int mt(U u) { return u.p; }
    template <class U> int mt2(U u) { return u.p; }
  };
  template <class T> struct TmplOther {
    void tm(legacy::C);
  };
}

namespace legacy {
  struct C {
    friend constexpr int ::acme::g<>(C);
    friend constexpr int ::acme::g<C>(C named_c);
    friend constexpr int ::acme::g_fp<>(void (*)(C));
    friend constexpr auto ::acme::g_ret<>(C) -> void (*)(C);
    friend int ::acme::f(C);
    friend int ::acme::f_fp(void (*)(C));
    template <class T, class... Ts> friend void ::acme::ft(T, C, Ts...);
    friend ::acme::Other::Other(C);
    friend int ::acme::Other::m(C);
    friend int ::acme::Other::mt<>(C);
    friend int ::acme::Other::mt2(C);
    template <class T> friend void ::acme::TmplOther<T>::tm(C);
    friend constexpr int ::top_g<>(C);
    friend void ::top_f(C);
  private:
    int p = 1;
  };

  template <class T> struct Box {
    friend constexpr int ::acme::g<>(Box);
    friend constexpr int ::acme::g_dep<>(Box x, decltype(x));
    friend int ::acme::Other::mt<>(Box);
    friend int ::acme::Other::mt2(Box);
  private:
    int p = 2;
  };
}

namespace outer {
  template <class U> constexpr int og(U u) { return u.p; }
  namespace inner { struct E; }
  void of(inner::E);
  namespace inner {
    struct E {
      friend constexpr int ::outer::og<>(E);
      friend void ::outer::of(E);
    private:
      int p = 3;
    };
  }
}

namespace {
  struct TuLocal {
    friend constexpr int ::acme::g<>(TuLocal);
  private:
    int p = 4;
  };
}

static_assert(::acme::g(legacy::C{}) == 1);
static_assert(::acme::g(legacy::Box<int>{}) == 2);
static_assert(::acme::g_dep(legacy::Box<int>{}, legacy::Box<int>{}) == 2);
static_assert(::outer::og(outer::inner::E{}) == 3);
static_assert(::acme::g(TuLocal{}) == 4);
";

/// WP-4018: all five required friend shapes plus nested function-pointer
/// parameters, trailing return types, special-member friends, `[temp.friend]/5`
/// member friends, friend function templates with packs, class template
/// patterns and instantiations (including dependent `decltype(x)`), and
/// TU-local befriending classes.
#[test]
fn qualified_friend_param_owner_all_shapes() {
    use kiln_ast::decl::DeclKind;

    with_ast(ALL_FRIEND_SHAPES, |ast, sm| {
        let find_ns = |name: &str| {
            ast.decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::Namespace
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == name)
                })
                .unwrap_or_else(|| panic!("namespace {name}"))
        };
        let find_rec = |name: &str| {
            ast.decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == name)
                        && ast.definition(d) == Some(d)
                })
                .unwrap_or_else(|| panic!("record {name}"))
        };
        let (acme, legacy) = (find_ns("acme"), find_ns("legacy"));
        let (class_c, class_box) = (find_rec("C"), find_rec("Box"));
        let (class_e, class_tu_local) = (find_rec("E"), find_rec("TuLocal"));

        let mut checked = 0usize;
        for (_, r) in ast.written_refs.iter() {
            if r.role != RefRole::Type {
                continue;
            }
            let Some(pv) = r.enclosing else { continue };
            if ast.decls.get(pv).kind() != DeclKind::ParmVar {
                continue;
            }
            let (line, _) = line_col(sm, r.range.lo);
            let want_class = match r.entity {
                Some(e) if ast.first(e) == ast.first(class_c) && (25..=41).contains(&line) => {
                    class_c
                }
                Some(e) if ast.first(e) == ast.first(class_box) && (44..=51).contains(&line) => {
                    class_box
                }
                Some(e) if ast.first(e) == ast.first(class_e) && (58..=65).contains(&line) => {
                    class_e
                }
                Some(e)
                    if ast.first(e) == ast.first(class_tu_local) && (68..=74).contains(&line) =>
                {
                    class_tu_local
                }
                _ => continue,
            };
            checked += 1;
            let owner = ast.decls.get(pv).ctx().expect("ParmVar has ctx");
            assert_ne!(owner, acme, "line {line}: friend ParmVar {pv:?} owned by namespace acme");
            assert!(
                !matches!(
                    ast.decls.get(owner).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ),
                "line {line}: friend ParmVar {pv:?} owned by namespace/TU {owner:?}"
            );
            assert_eq!(lexical_enclosing_class(ast, pv), Some(want_class));
            if want_class == class_c && ast.decls.get(owner).kind() == DeclKind::Friend {
                assert_eq!(ast.enclosing_namespace(pv), legacy);
            }
            if want_class == class_tu_local {
                assert_eq!(ast.is_tu_local(pv), Some(true));
            }
        }
        assert!(checked >= 20, "expected >= 20 friend param refs across all shapes, got {checked}");
    });
}

/// WP-4018: error-recovery / ill-formed qualified friends must not panic or
/// leave any prototype `ParmVar` owned by a namespace.
#[test]
fn qualified_friend_param_owner_error_recovery() {
    use kiln_ast::decl::DeclKind;

    let ill_formed = "\
namespace acme {
  template <class U> void g(U) noexcept(true);
  int not_a_template;
}
namespace legacy {
  struct C {
    friend void ::acme::no_such<>(C);
    friend void ::acme::not_a_template<>(C);
    template <> friend void ::acme::g<>(C);
    friend void ::acme::g<>(C) noexcept(false);
    friend int ::acme::g<>(C);
  };
}
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("err.cpp", ill_formed.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert!(engine.error_count() > 0, "expected diagnostics on ill-formed friends");
    let ast = &tu.ast;
    let class_c = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::CXXRecord
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == "C")
        })
        .expect("struct C");
    let mut err_checked = 0usize;
    for (_, r) in ast.written_refs.iter() {
        if r.role == RefRole::Type
            && r.entity == Some(class_c)
            && let Some(pv) = r.enclosing
            && ast.decls.get(pv).kind() == DeclKind::ParmVar
        {
            err_checked += 1;
            let owner = ast.decls.get(pv).ctx().expect("ParmVar has ctx");
            assert!(
                !matches!(
                    ast.decls.get(owner).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ),
                "ill-formed friend ParmVar {pv:?} left owned by namespace/TU {owner:?}"
            );
            assert_eq!(lexical_enclosing_class(ast, pv), Some(class_c));
        }
    }
    assert!(err_checked >= 3, "expected ill-formed friend param refs, checked {err_checked}");
}

/// WP-4018 invariant sweep: across all friend-declaration corpus tests in
/// `tests/conformance/written_refs/`, `tests/conformance/class.friend/`, and
/// `tests/conformance/temp.friend/`, no prototype `ParmVar` created by a
/// friend declaration may be left owned by a namespace, translation unit, or
/// unrelated context.
#[test]
fn friend_param_owner_corpus_sweep() {
    use kiln_ast::decl::DeclKind;
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dirs = [
        root.join("tests/conformance/written_refs"),
        root.join("tests/conformance/class.friend"),
        root.join("tests/conformance/temp.friend"),
    ];
    let mut files = Vec::new();
    for dir in &dirs {
        for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{dir:?}: {e}")) {
            let path = entry.unwrap().path();
            if path.extension().and_then(|s| s.to_str()) == Some("cpp") {
                files.push(path);
            }
        }
    }
    files.sort();
    assert!(!files.is_empty());

    let mut friend_files = 0usize;
    let mut friend_params_checked = 0usize;
    for path in &files {
        let src = std::fs::read_to_string(path).unwrap();
        if !src.contains("friend") || src.contains("#include") || src.contains("import ") {
            continue;
        }
        friend_files += 1;
        let sm = SourceManager::new();
        let file = sm.add_virtual(&path.to_string_lossy(), src).expect("file");
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        let ast = &tu.ast;

        // Every ParmVar owned by a Friend must belong to a Friend whose ctx
        // is a class (never a namespace or TU).
        for d in ast.decls.ids() {
            if ast.decls.get(d).kind() != DeclKind::ParmVar {
                continue;
            }
            let Some(owner) = ast.decls.get(d).ctx() else { continue };
            if ast.decls.get(owner).kind() == DeclKind::Friend {
                friend_params_checked += 1;
                let rec = ast.decls.get(owner).ctx().expect("Friend has ctx");
                assert!(
                    kiln_ast::assoc::is_class_kind(ast.decls.get(rec).kind()),
                    "{}: Friend {owner:?} owning ParmVar {d:?} is not in a class ({:?})",
                    path.display(),
                    ast.decls.get(rec).kind(),
                );
            }
        }
        // Every written_ref on a line containing `friend ` whose enclosing is
        // a ParmVar must never have that ParmVar owned by a Namespace or TU.
        let text = sm.text(file);
        for (_, r) in ast.written_refs.iter() {
            let Some(pv) = r.enclosing else { continue };
            if ast.decls.get(pv).kind() != DeclKind::ParmVar {
                continue;
            }
            let Some(lc) = sm.line_col(sm.spelling_loc(r.range.lo)) else { continue };
            let line = text.lines().nth((lc.line as usize).saturating_sub(1)).unwrap_or("");
            if !line.contains("friend ") {
                continue;
            }
            // Skip lines that also contain a function body or top-level
            // non-friend declaration on the same line (e.g. one-line tests
            // with `void g(T); struct C { friend ... };`).
            if let Some(friend_col) = line.find("friend ")
                && (lc.col as usize) <= friend_col
            {
                continue;
            }
            friend_params_checked += 1;
            let owner = ast.decls.get(pv).ctx().expect("ParmVar has ctx");
            assert!(
                !matches!(
                    ast.decls.get(owner).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ),
                "{}:{}:{}: friend prototype ParmVar {pv:?} owned by namespace/TU {owner:?} ({:?}): {line}",
                path.display(),
                lc.line,
                lc.col,
                ast.decls.get(owner).kind(),
            );
        }
    }
    assert!(friend_files >= 50, "expected >= 50 friend corpus files swept, got {friend_files}");
    assert!(
        friend_params_checked >= 100,
        "expected >= 100 friend prototype params checked, got {friend_params_checked}"
    );
}

/// WP-4018 scaling guard: instantiating many class-template specializations
/// with a qualified friend when `Sema::unowned_params` already holds thousands
/// of unadopted nested prototype parameters must stay linear rather than
/// scanning all of `unowned_params` per friend instantiation.
#[test]
fn qualified_friend_param_owner_linear_with_unowned_params() {
    use std::fmt::Write as _;

    use kiln_ast::decl::DeclKind;

    let build_src = |n_unowned: usize, n_insts: usize| {
        let mut src = String::from(
            "namespace ops { template<class T> bool eq(const T&, const T&) { return true; } }\n",
        );
        for i in 0..n_unowned {
            let _ = writeln!(src, "void fp{i}(void (*cb)(int a{i}, int b{i}));");
        }
        src.push_str(
            "namespace box_ns {\n\
             template<class T> struct Box {\n\
               friend bool ::ops::eq<>(const Box&, const Box&);\n\
               T v;\n\
             };\n",
        );
        for i in 0..n_insts {
            let _ = writeln!(src, "struct Tag{i} {{}}; template struct Box<Tag{i}>;");
        }
        src.push_str("}\n");
        src
    };

    let src = build_src(2000, 500);
    let sm = SourceManager::new();
    let file = sm.add_virtual("wp4018_scaling.cpp", src).expect("file");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { written_refs: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let t0 = std::time::Instant::now();
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let elapsed = t0.elapsed();
    let ast = &tu.ast;
    // Sanity-check that friend prototype params are owned by Friend decls, not
    // `ops` or TU, and that the O(decls_created) scan stays well below any
    // quadratic blowup even in unoptimized debug builds.
    let mut friend_params = 0usize;
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() != DeclKind::ParmVar {
            continue;
        }
        let owner = ast.decls.get(d).ctx().expect("ParmVar has ctx");
        if ast.decls.get(owner).kind() == DeclKind::Friend {
            friend_params += 1;
        }
    }
    assert!(
        friend_params >= 2,
        "expected friend prototype params to be owned, got {friend_params}"
    );
    assert!(
        elapsed.as_secs_f64() < 15.0,
        "qualified friend instantiation with 4000 unowned prototype params took {:.2}s (quadratic scan?)",
        elapsed.as_secs_f64()
    );
}

/// WP-4083: `found_at_definition` `FoundDecl.found` records the redeclaration
/// lookup actually saw at that point (not `first(entity)`), agreeing with
/// `Route.found` across reopened namespaces, overload sets, function templates,
/// template-ids, operators (including `OperSearch::adl`), non-call `&f`, friend
/// specializations, block-scope `extern`, cross-namespace `extern "C"`,
/// using-shadows, and current-instantiation members.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers every dependent-row kind in one self-contained TU"
)]
fn found_at_definition_records_visible_redeclaration() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{RefRole, RouteKind};

    let src = "\
namespace N {
  struct S;
  extern int v;
  template <class U> struct CT;
  template <class U> extern int vt;
  void f(int);
  void f(double);
  void solo(int);
  template <class U> void ft(U);
  template <class U> void fr(U);
  struct Box { int x; };
  int operator+(Box, Box);
  bool operator==(Box, Box);
  bool operator!=(Box, Box);
}
namespace N {
  struct S { int x; };
  int v = 1;
  template <class U> struct CT { U x; };
  template <class U> int vt = 2;
  void f(int) {}
  void f(double) {}
  void solo(int) {}
  template <class U> void ft(U) {}
  template <class U> void fr(U) {}
  int operator+(Box a, Box b) { return a.x + b.x; }
  bool operator==(Box a, Box b) { return a.x == b.x; }
  bool operator!=(Box a, Box b) { return a.x != b.x; }
}
namespace Mid {
  struct Tag {};
  void mf(Tag);
}
using namespace Mid;
template <class T> void call_between(T x) { mf(x); }
namespace Mid {
  void mf(Tag) {}
}
namespace Sh {
  using N::f;
  using N::ft;
  using N::fr;
  template <class T> struct FriendRecSh {
    friend void fr<>(T);
  };
}
namespace ExtA { extern \"C\" void cf(int); }
namespace ExtB {
  extern \"C\" void cf(int);
  template <class T> void call_extc(T x) { cf(x); }
}
void blk_fn(int);
void blk_fn(double);
template <class T> void call_blk(T x) {
  void blk_fn(int);
  void blk_fn(double);
  blk_fn(x);
}
struct Base {
  static int bv;
  void bm(int);
  void bm(double);
  template <class U> void bmt(U);
};
int Base::bv = 3;
void Base::bm(int) {}
void Base::bm(double) {}
template <class U> void Base::bmt(U) {}
struct ExtraBase { operator int() const { return 0; } };
template <class T> struct Der : Base, T {
  using Base::bm;
  void run(T x) {
    this->bm(x);
    this->template bmt<T>(x);
    (void)this->bv;
  }
};
template <class T> struct FriendRec {
  friend void N::fr<>(T);
};
using namespace N;
template <class T> void use_names(T t) {
  N::S* ps = nullptr; (void)ps;
  (void)N::v;
  N::CT<T> ct{t}; (void)ct;
  (void)N::vt<T>;
  f(t);
  N::f(t);
  (f)(t);
  solo(t);
  ft(t);
  N::ft(t);
  ft<T>(t);
  N::ft<T>(t);
  Sh::f(t);
  Sh::ft<T>(t);
  void (*p1)(T) = &f; (void)p1;
  void (*p2)(T) = &N::f; (void)p2;
}
template <class T> void use_ops(T t, Box b) {
  (void)(t + b);
  (void)(t == b);
  (void)(t != b);
}
template <class... Ts> int use_fold(Ts... ts) { return (ts + ...); }
void trigger() {
  N::Box b{1};
  use_names(1);
  use_ops(b, b);
  use_fold(b, b);
  call_between(Mid::Tag{});
  ExtB::call_extc(1);
  call_blk(1);
  Der<ExtraBase> d;
  d.run(ExtraBase{});
  FriendRec<int> fr; (void)fr;
  Sh::FriendRecSh<int> fr2; (void)fr2;
}
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("wp4083.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx20,
        written_refs: true,
        written_ref_keys: true,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(
        engine.error_count(),
        0,
        "unexpected parse errors: {:?}",
        sink.diagnostics().iter().map(|d| &d.message).collect::<Vec<_>>()
    );
    let ast = &tu.ast;
    let t = &ast.written_refs;
    let line_of = |d: kiln_ast::DeclId| sm.line_col(ast.decls.get(d).loc()).unwrap().line;

    // Helper: find the dependent entry with `spelling` on `line` (1-based).
    let dep_on = |line: u32, role: RefRole, spelling: &str| {
        t.iter()
            .find(|(_, r)| {
                r.role == role
                    && sm.line_col(r.range.lo).is_some_and(|lc| lc.line == line)
                    && sm.span_text(r.range) == Some(spelling)
            })
            .unwrap_or_else(|| panic!("no {role:?} '{spelling}' on line {line}"))
            .0
    };
    let found_lines = |id| -> Vec<(u32, u32)> {
        let set = t.found_at_definition(id).expect("found_at_definition");
        let mut pairs: Vec<(u32, u32)> =
            set.decls.iter().map(|fd| (line_of(fd.decl), line_of(fd.found))).collect();
        pairs.sort_unstable();
        pairs
    };
    // Verify that every Ordinary route on the entry's cached pattern routes
    // and SpecRef rows has `Route.found == FoundDecl.found`.
    let check_routes_agree = |id| {
        let set = t.found_at_definition(id).expect("found_at_definition");
        for fd in set.decls {
            if let Some(rts) = t.pattern_ord_routes(id, fd.decl) {
                let ord: Vec<_> =
                    rts.iter().filter(|rt| matches!(rt.kind, RouteKind::Ordinary { .. })).collect();
                assert!(!ord.is_empty());
                for rt in ord {
                    assert_eq!(fd.found, rt.found, "pattern_ord_routes disagree on {id:?}");
                }
            }
        }
        for (_, sr) in t.specs_of(id) {
            for rt in t.spec_routes(sr) {
                if matches!(rt.kind, RouteKind::Ordinary { .. }) {
                    let key = ast.first(ast.strip_shadow(rt.found));
                    let fd = set.decls.iter().find(|fd| fd.decl == key).expect("in found set");
                    assert_eq!(
                        fd.found, rt.found,
                        "SpecRef Ordinary Route.found != FoundDecl.found"
                    );
                }
            }
        }
    };

    // Reopened namespace N: opening A is lines 6-14, opening B is lines 21-28.
    // Unqualified `f(t)` (line 87): both overloads point to opening B (lines 21, 22).
    let id_unq_f = dep_on(87, RefRole::Expr, "f");
    assert_eq!(found_lines(id_unq_f), vec![(6, 21), (7, 22)]);
    check_routes_agree(id_unq_f);

    // Qualified `N::f(t)` (line 88): closed set, both overloads point to opening B.
    let id_qual_f = dep_on(88, RefRole::Expr, "f");
    assert_eq!(found_lines(id_qual_f), vec![(6, 21), (7, 22)]);

    // Parenthesized `(f)(t)` (line 89): closed set, both overloads point to opening B.
    let id_paren_f = dep_on(89, RefRole::Expr, "f");
    assert_eq!(found_lines(id_paren_f), vec![(6, 21), (7, 22)]);
    check_routes_agree(id_paren_f);

    // Single non-template unqualified `solo(t)` (line 90): opening B (line 23).
    let id_solo = dep_on(90, RefRole::Expr, "solo");
    assert_eq!(found_lines(id_solo), vec![(8, 23)]);
    check_routes_agree(id_solo);

    // Function template `ft(t)` (line 91) & `N::ft(t)` (line 92): opening B (line 24).
    let id_ft = dep_on(91, RefRole::Expr, "ft");
    assert_eq!(found_lines(id_ft), vec![(9, 24)]);
    check_routes_agree(id_ft);
    let id_qual_ft = dep_on(92, RefRole::Expr, "ft");
    assert_eq!(found_lines(id_qual_ft), vec![(9, 24)]);

    // Function template-ids `ft<T>(t)` (line 93) & `N::ft<T>(t)` (line 94): opening B (line 24).
    let id_ft_id = dep_on(93, RefRole::Expr, "ft");
    assert_eq!(found_lines(id_ft_id), vec![(9, 24)]);
    check_routes_agree(id_ft_id);
    let id_qual_ft_id = dep_on(94, RefRole::Expr, "ft");
    assert_eq!(found_lines(id_qual_ft_id), vec![(9, 24)]);

    // Using-declarations `Sh::f(t)` (line 95) & `Sh::ft<T>(t)` (line 96): UsingShadows on lines 40, 41.
    let id_sh_f = dep_on(95, RefRole::Expr, "f");
    let sh_f_set = t.found_at_definition(id_sh_f).expect("Sh::f found set");
    assert_eq!(sh_f_set.decls.len(), 2);
    for fd in sh_f_set.decls {
        assert_eq!(ast.decls.get(fd.found).kind(), DeclKind::UsingShadow);
        assert_eq!(line_of(fd.found), 40);
    }
    let id_sh_ft = dep_on(96, RefRole::Expr, "ft");
    let sh_ft_set = t.found_at_definition(id_sh_ft).expect("Sh::ft found set");
    assert_eq!(sh_ft_set.decls.len(), 1);
    assert_eq!(ast.decls.get(sh_ft_set.decls[0].found).kind(), DeclKind::UsingShadow);
    assert_eq!(line_of(sh_ft_set.decls[0].found), 41);

    // Non-call overloaded `&f` (line 97) & `&N::f` (line 98): opening B (lines 21, 22).
    let id_addr_f = dep_on(97, RefRole::Expr, "f");
    assert_eq!(found_lines(id_addr_f), vec![(6, 21), (7, 22)]);
    check_routes_agree(id_addr_f);
    let id_qual_addr = dep_on(98, RefRole::Expr, "f");
    assert_eq!(found_lines(id_qual_addr), vec![(6, 21), (7, 22)]);

    // Dependent operators `+` (line 101), `==` (line 102), `!=` (line 103), fold `+` (line 105).
    let id_plus = dep_on(101, RefRole::Operator, "+");
    assert_eq!(found_lines(id_plus), vec![(12, 26)]);
    check_routes_agree(id_plus);
    for (sid, sr) in t.specs_of(id_plus) {
        if let Some(search) = t.spec_search(sid) {
            for fs in search.adl.into_iter().flatten() {
                let adl_pairs: Vec<_> = t
                    .found_set(fs)
                    .decls
                    .iter()
                    .map(|fd| (line_of(fd.decl), line_of(fd.found)))
                    .collect();
                assert_eq!(adl_pairs, vec![(12, 26)]);
            }
        }
        for rt in t.spec_routes(sr) {
            if matches!(rt.kind, RouteKind::AdlNamespace { .. }) {
                assert_eq!(line_of(rt.found), 26);
            }
        }
    }
    let id_eq = dep_on(102, RefRole::Operator, "==");
    assert_eq!(found_lines(id_eq), vec![(13, 27)]);
    check_routes_agree(id_eq);
    let id_ne = dep_on(103, RefRole::Operator, "!=");
    assert_eq!(found_lines(id_ne), vec![(13, 27), (14, 28)]);
    check_routes_agree(id_ne);
    let id_fold = dep_on(105, RefRole::Operator, "+");
    assert_eq!(found_lines(id_fold), vec![(12, 26)]);
    check_routes_agree(id_fold);

    // Template defined BETWEEN opening A (line 32) and opening B (line 37):
    // definition lookup saw line 32, so FoundDecl.found == Ordinary Route.found == 32,
    // while instantiation-time AdlNamespace Route.found == 37.
    let id_between = dep_on(35, RefRole::Expr, "mf");
    assert_eq!(found_lines(id_between), vec![(32, 32)]);
    check_routes_agree(id_between);
    let between_spec = t.specs_of(id_between).next().expect("call_between<Mid::Tag>").1;
    let adl_lines: Vec<_> = t
        .spec_routes(between_spec)
        .iter()
        .filter(|rt| matches!(rt.kind, RouteKind::AdlNamespace { .. }))
        .map(|rt| line_of(rt.found))
        .collect();
    assert_eq!(adl_lines, vec![37]);

    // Cross-namespace extern "C" redeclaration: ExtA::cf (line 47), ExtB::cf (line 49).
    let id_extc = dep_on(50, RefRole::Expr, "cf");
    assert_eq!(found_lines(id_extc), vec![(47, 49)]);
    check_routes_agree(id_extc);

    // Block-scope extern redeclarations: global blk_fn (lines 52, 53), block blk_fn (lines 55, 56).
    let id_blk = dep_on(57, RefRole::Expr, "blk_fn");
    assert_eq!(found_lines(id_blk), vec![(52, 55), (53, 56)]);
    check_routes_agree(id_blk);

    // Friend function template specializations: N::fr (redecl on line 25), Sh::FriendRecSh::fr (shadow on line 42).
    let id_n_fr = dep_on(79, RefRole::Elaborated, "fr");
    assert_eq!(found_lines(id_n_fr), vec![(10, 25)]);
    let id_shadow_friend = dep_on(44, RefRole::Elaborated, "fr");
    let sh_fr_set = t.found_at_definition(id_shadow_friend).expect("Sh::fr found set");
    assert_eq!(sh_fr_set.decls.len(), 1);
    assert_eq!(line_of(sh_fr_set.decls[0].decl), 10);
    assert_eq!(ast.decls.get(sh_fr_set.decls[0].found).kind(), DeclKind::UsingShadow);
    assert_eq!(line_of(sh_fr_set.decls[0].found), 42);

    // Current instantiation with dependent base: member using-shadow (line 71) +
    // non-dependent base members (bmt, bv) whose FoundDecl satisfies decl == first(strip_shadow(found)).
    let id_bm = dep_on(73, RefRole::Member, "bm");
    let bm_set = t.found_at_definition(id_bm).expect("this->bm found set");
    assert_eq!(bm_set.decls.len(), 2);
    for fd in bm_set.decls {
        assert_eq!(ast.decls.get(fd.found).kind(), DeclKind::UsingShadow);
        assert_eq!(line_of(fd.found), 71);
    }
    let id_bmt = dep_on(74, RefRole::Template, "bmt");
    let bmt_set = t.found_at_definition(id_bmt).expect("this->bmt found set");
    assert_eq!(bmt_set.decls.len(), 1);
    assert_eq!(line_of(bmt_set.decls[0].decl), 63);
    assert_eq!(line_of(bmt_set.decls[0].found), 68);
    // `this->bv` is a single non-overloaded static data member resolved at definition time.
    let id_static_member = dep_on(75, RefRole::Member, "bv");
    assert!(t.found_at_definition(id_static_member).is_none());
    let bv_ent = t.get(id_static_member).entity.expect("this->bv entity");
    assert_eq!(line_of(ast.first(bv_ent)), 60);
    assert_eq!(line_of(bv_ent), 65);
}

/// CWG 1558 (WP-4191): instantiation-dependent but non-dependent alias
/// specializations (`void_t<typename T::X>`) in template-head NTTPs,
/// `noexcept(...)`, `explicit(...)`, `alignas(...)`, and base specifiers are
/// substituted, so their `T::X -> n::S::X` written-reference rows arrive via
/// the ordinary substitution path with zero `spec_misses`.
#[test]
fn cwg1558_instantiation_dependent_rows_from_substitution() {
    use kiln_ast::written_refs::REF_DEPENDENT;

    let src = "\
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <class T, void_t<typename T::X> *P = nullptr> struct WCls {};
template <class T, void_t<typename T::X> *P = nullptr> int v_nttp = 0;
template <class T, void_t<typename T::X> *P = nullptr> using ANttp = T;
struct H { template <class T, void_t<typename T::X> *P = nullptr> int g(T) { return 0; } };
template <class T, void_t<typename T::X> *P = nullptr> concept CNttp = true;
template <class T> int fn_nx(T) noexcept(sizeof(void_t<typename T::X> *) > 0) { return 0; }
template <class T> struct MemNx { int m() noexcept(sizeof(void_t<typename T::X> *) > 0) { return 0; } };
template <class T> struct FnPtrNx { void (*fp)() noexcept(sizeof(void_t<typename T::X> *) > 0) = nullptr; };
struct CtorExplT { template <class T> explicit(sizeof(void_t<typename T::X> *) > 0) CtorExplT(T) {} };
struct CtorExplF { template <class T> explicit(sizeof(void_t<typename T::X> *) == 0) CtorExplF(T) {} };
template <class T> struct ClsExplF { explicit(sizeof(void_t<typename T::X> *) == 0) ClsExplF(int) {} };
template <class T, void_t<typename T::X> * = nullptr> constexpr int sf_nttp(T) { return 1; }
template <class T, void_t<typename T::X> *...Ps> constexpr int sf_pack(T) { return 1; }
template <class T> struct AlignW { alignas(sizeof(void_t<typename T::X> *)) char c; };
template <int> struct BaseB {};
template <class T> struct BaseW : BaseB<sizeof(void_t<typename T::X> *)> {};
template <class T> struct UnusedNx { int unused() noexcept(sizeof(void_t<typename T::X> *) > 0) { return 0; } };
WCls<n::S> w1;
int u2 = v_nttp<n::S>;
ANttp<n::S> w3;
int u4 = H{}.g(n::S{});
static_assert(CNttp<n::S>);
int u6 = fn_nx(n::S{});
int u7 = MemNx<n::S>{}.m();
FnPtrNx<n::S> w8;
CtorExplT w9{n::S{}};
CtorExplF w10 = n::S{};
ClsExplF<n::S> w11 = 0;
static_assert(sf_nttp(n::S{}) == 1);
static_assert(sf_pack(n::S{}) == 1);
AlignW<n::S> w14;
BaseW<n::S> w15;
UnusedNx<n::S> w16;
";
    with_ast(src, |ast, sm| {
        let t = &ast.written_refs;
        assert!(t.spec_misses().is_empty(), "zero misses expected: {:?}", t.spec_misses());
        let (mut used, mut unused) = (0usize, 0usize);
        for (id, r) in t.iter() {
            if r.flags & REF_DEPENDENT == 0 {
                continue;
            }
            let (line, _) = line_col(sm, r.range.lo);
            let rows: Vec<_> = t.specs_of(id).map(|(_, s)| *s).collect();
            match line {
                4..=17 | 19 => {
                    used += 1;
                    assert!(!rows.is_empty(), "line {line}: expected resolved spec row for T::X");
                    for s in &rows {
                        let e = s.entity.expect("resolved entity");
                        assert_eq!(
                            line_col(sm, ast.decls.get(e).loc()).0,
                            2,
                            "line {line}: expected n::S::X (line 2), not Base::X (line 1)"
                        );
                    }
                }
                20 => {
                    unused += 1;
                    assert!(
                        rows.is_empty(),
                        "line 20: unused member noexcept must not instantiate"
                    );
                }
                _ => {}
            }
        }
        assert_eq!((used, unused), (15, 1));
    });
}

const CWG1558_PARTIAL_SPEC_SRC: &str = "\
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <class...> struct Tuple {};
template <class T, void *P = nullptr> struct CP { static constexpr int v = 1; };
template <class T, void_t<typename T::Nope> *P> struct CP<T *, P> { static constexpr int v = 2; };
template <class T, void *P = nullptr> struct CPOk { static constexpr int v = 1; };
template <class T, void_t<typename T::X> *P> struct CPOk<T *, P> { static constexpr int v = 2; };
template <class T, auto P = (void *)nullptr> struct CPAuto { static constexpr int v = 1; };
template <class T, void_t<typename T::Nope> *P> struct CPAuto<T, P> { static constexpr int v = 2; };
template <class T, auto P = (void *)nullptr> struct CPAutoOk { static constexpr int v = 1; };
template <class T, void_t<typename T::X> *P> struct CPAutoOk<T, P> { static constexpr int v = 2; };
template <class T, void *P = nullptr> constexpr int vp = 1;
template <class T, void_t<typename T::Nope> *P> constexpr int vp<T *, P> = 2;
template <class T, void *P = nullptr> constexpr int vp_ok = 1;
template <class T, void_t<typename T::X> *P> constexpr int vp_ok<T *, P> = 2;
template <class T, void *...Ps> struct CPP { static constexpr int v = 1; };
template <class T, void_t<typename T::Nope> *...Ps> struct CPP<T *, Ps...> { static constexpr int v = 2; };
template <class T, void *...Ps> struct CPPOk { static constexpr int v = 1; };
template <class T, void_t<typename T::X> *...Ps> struct CPPOk<T *, Ps...> { static constexpr int v = 2; };
template <class T, void *...Ps> constexpr int vpp = 1;
template <class T, void_t<typename T::Nope> *...Ps> constexpr int vpp<T *, Ps...> = 2;
template <class T, void *...Ps> constexpr int vpp_ok = 1;
template <class T, void_t<typename T::X> *...Ps> constexpr int vpp_ok<T *, Ps...> = 2;
template <class U, void *...Ps> struct PE { static constexpr int v = 1; };
template <class... Ts, void_t<typename Ts::Nope> *...Ps> struct PE<Tuple<Ts...>, Ps...> { static constexpr int v = 2; };
template <class U, void *...Ps> struct PEOk { static constexpr int v = 1; };
template <class... Ts, void_t<typename Ts::X> *...Ps> struct PEOk<Tuple<Ts...>, Ps...> { static constexpr int v = 2; };
struct Host {
  template <class T, void *P = nullptr> struct MCOk { static constexpr int v = 1; };
  template <class T, void_t<typename T::X> *P> struct MCOk<T *, P> { static constexpr int v = 2; };
  template <class T, void *P = nullptr> static constexpr int mv_ok = 1;
  template <class T, void_t<typename T::X> *P> static constexpr int mv_ok<T *, P> = 2;
};
template <class U> struct HostT {
  template <class T, void *P = nullptr> struct MCOk { static constexpr int v = 1; };
  template <class T, void_t<typename T::X> *P> struct MCOk<T *, P> { static constexpr int v = 2; };
  template <class T, void *P = nullptr> static constexpr int mv_ok = 1;
  template <class T, void_t<typename T::X> *P> static constexpr int mv_ok<T *, P> = 2;
};
static_assert(CP<n::S *>::v == 1);
static_assert(CPOk<n::S *>::v == 2);
static_assert(CPAuto<n::S>::v == 1);
static_assert(CPAutoOk<n::S>::v == 2);
static_assert(vp<n::S *> == 1);
static_assert(vp_ok<n::S *> == 2);
static_assert(CPP<n::S *>::v == 1);
static_assert(CPP<n::S *, nullptr>::v == 1);
static_assert(CPPOk<n::S *>::v == 2);
static_assert(CPPOk<n::S *, nullptr>::v == 2);
static_assert(vpp<n::S *> == 1);
static_assert(vpp<n::S *, nullptr> == 1);
static_assert(vpp_ok<n::S *> == 2);
static_assert(vpp_ok<n::S *, nullptr> == 2);
static_assert(PE<Tuple<n::S>, nullptr>::v == 1);
static_assert(PEOk<Tuple<n::S>, nullptr>::v == 2);
static_assert(Host::MCOk<n::S *>::v == 2);
static_assert(Host::mv_ok<n::S *> == 2);
static_assert(HostT<int>::MCOk<n::S *>::v == 2);
static_assert(HostT<int>::mv_ok<n::S *> == 2);
";

/// WP-4210 (CWG 1558, `[temp.alias]`, `[temp.spec.partial.match]`):
/// instantiation-dependent NTTP types in class and variable template
/// partial-specialization heads (non-pack, empty/non-empty pack, pack-expansion,
/// and member partial specializations) record `type 'X' -> n::S::X` rows under
/// `SubstKind::PartialMatch` through the ordinary substitution path, while
/// `T::Nope` twins record failed keys with unresolved rows.
#[test]
fn cwg1558_partial_spec_head_rows_from_substitution() {
    use kiln_ast::written_refs::{REF_DEPENDENT, REF_UNRESOLVED, SubstKind, SubstOutcome};

    let src = CWG1558_PARTIAL_SPEC_SRC;
    let check_misses = |ast: &kiln_ast::Ast, sm: &SourceManager| {
        let mut lines: Vec<_> =
            ast.written_refs.spec_misses().iter().map(|m| line_col(sm, m.at).0).collect();
        lines.sort_unstable();
        assert_eq!(lines, [6, 10, 14, 18, 22, 26]);
    };
    with_ast(src, check_misses);
    // Without keys, the affected occurrences are ordinary misses.
    with_keys(src, |ast, sm| {
        let t = &ast.written_refs;
        assert!(t.spec_misses().is_empty());
        let (mut ok_entries, mut nope_entries) = (0usize, 0usize);
        for (id, r) in t.iter() {
            if r.flags & REF_DEPENDENT == 0 {
                continue;
            }
            let (line, _) = line_col(sm, r.range.lo);
            let keyed: Vec<_> = t.subst_rows_of(id).collect();
            match line {
                8 | 12 | 16 | 20 | 24 | 28 | 31 | 33 | 37 | 39 => {
                    ok_entries += 1;
                    let expected_count = if matches!(line, 20 | 24) { 2 } else { 1 };
                    assert_eq!(
                        keyed.len(),
                        expected_count,
                        "line {line}: expected {expected_count} PartialMatch row(s) for T::X, got {keyed:?}"
                    );
                    for &(kid, row) in &keyed {
                        assert_eq!(
                            t.subst_key(kid).kind,
                            SubstKind::PartialMatch,
                            "line {line}: expected PartialMatch key"
                        );
                        let e = row.entity.expect("resolved entity for T::X");
                        assert_eq!(
                            line_col(sm, ast.decls.get(e).loc()).0,
                            2,
                            "line {line}: expected n::S::X (line 2), not Base::X (line 1)"
                        );
                    }
                }
                6 | 10 | 14 | 18 | 22 | 26 => {
                    nope_entries += 1;
                    assert!(!keyed.is_empty(), "line {line}: missing failure evidence");
                    for (key, row) in keyed {
                        assert_eq!(t.subst_key(key).outcome, SubstOutcome::Failed);
                        assert_eq!(t.subst_key(key).unaccounted(), Some(0));
                        assert_ne!(row.flags & REF_UNRESOLVED, 0);
                    }
                }
                _ => {}
            }
        }
        assert_eq!((ok_entries, nope_entries), (10, 6));
    });
}

/// Parses `src` as C++20 with written refs both with keys off and keys on,
/// asserts zero diagnostics, zero `spec_misses`, and identical `specs()` rows,
/// and returns `(ast_on, sm_on, dump_on)` for further entry-level assertions.
fn parse_written_refs_keys_parity(name: &str, src: &str) -> (kiln_ast::Ast, SourceManager, String) {
    parse_written_refs_keys_parity_with_misses(name, src, &[])
}

fn parse_written_refs_keys_parity_with_misses(
    name: &str,
    src: &str,
    expected_misses: &[&str],
) -> (kiln_ast::Ast, SourceManager, String) {
    parse_written_refs_keys_parity_with_distinct_misses(name, src, expected_misses, expected_misses)
}

fn parse_written_refs_keys_parity_with_distinct_misses(
    name: &str,
    src: &str,
    off_misses: &[&str],
    on_misses: &[&str],
) -> (kiln_ast::Ast, SourceManager, String) {
    let run = |keys: bool| {
        let sm = SourceManager::new();
        let file = sm.add_virtual(name, src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: keys,
            ..ParseOptions::default()
        };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        assert_eq!(
            engine.error_count(),
            0,
            "{name} keys={keys} errors: {:?}",
            sink.diagnostics()
                .iter()
                .map(|d| (line_col(&sm, d.span.lo), &d.message))
                .collect::<Vec<_>>()
        );
        drop(engine);
        let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
        let misses: Vec<_> = dump.lines().filter(|line| line.starts_with("spec-miss  ")).collect();
        let expected = if keys { on_misses } else { off_misses };
        assert_eq!(misses, expected, "{name} keys={keys}\n{dump}");
        (tu.ast, sm, dump)
    };
    let (ast_off, sm_off, dump_off) = run(false);
    let (ast_on, sm_on, dump_on) = run(true);
    let spec_sig = |ast: &kiln_ast::Ast, sm: &SourceManager| {
        ast.written_refs
            .specs()
            .map(|(_, s)| {
                let entry_lc = line_col(sm, ast.written_refs.get(s.entry).range.lo);
                let ent_lc = s.entity.map(|e| line_col(sm, ast.decls.get(e).loc()));
                let spec_lc = line_col(sm, ast.decls.get(s.spec).loc());
                (entry_lc, ent_lc, spec_lc, s.flags)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        spec_sig(&ast_off, &sm_off),
        spec_sig(&ast_on, &sm_on),
        "{name}: specs() differed between keys off and keys on:\nOFF:\n{dump_off}\nON:\n{dump_on}"
    );
    (ast_on, sm_on, dump_on)
}

#[test]
fn member_pointer_qualifier_specs_have_keys_parity() {
    parse_written_refs_keys_parity(
        "subst-member-pointer-qualifiers.cpp",
        include_str!("../../../tests/conformance/written_refs/subst-member-pointer-qualifiers.cpp"),
    );
}

/// WP-4146 (origin WP-3920, also fixes WP-3964): a lambda's constrained
/// deduced trailing return type (`-> C<typename T::X> auto` / `decltype(auto)`,
/// generic or non-generic, called or uncalled) preserves written placeholder
/// constraint arguments through `begin_lambda_body` -> `dependent_auto`,
/// recording exact `SpecRef` rows with zero `spec_misses` and identical
/// `specs()` with keys on and off.
#[test]
fn lambda_constrained_deduced_return_type_spec_refs() {
    let src = "\
struct Base { struct X { int m; }; };
namespace n {
  struct S : Base { struct X { int m; }; };
  struct A { struct Y { int m; }; int m = 0; };
}
template <class T, class U> concept C = sizeof(U) > 0;
template <class T, class U, class V> concept C2 = sizeof(U) + sizeof(V) > 0;
template <class T> int fl_gen() { auto l = [](auto x) -> C<typename T::X> auto { return x; }; return l(1) + l(2L); }
template <class T> int fl_nongeneric() { auto l = []() -> C<typename T::X> auto { return 0; }; return l(); }
template <class T> int fl_decltype() { auto l = [](auto x) -> C<typename T::X> decltype(auto) { return x; }; return l(1); }
template <class T> int fl_uncalled() { auto l = [](auto x) -> C<typename T::X> auto { return x; }; (void)l; return 0; }
template <class T> int fl_both() { auto l = [](C<typename T::X> auto x) -> C<typename T::X> auto { return x; }; return l(1); }
template <class T> int fl_two_level() { auto l = []<class U>(U x) -> C2<typename T::X, typename U::Y> auto { return x.m; }; return l(n::A{}); }
template <class T> int fl_unused() { auto l = [](auto x) -> C<typename T::X> auto { return x; }; return l(1); }
template <class T> using ViaAlias = decltype([](auto x) -> C<typename T::X> auto { return x; });
template <class T, class Enable = void> struct PM {};
template <class T> struct PM<T, decltype((void)[](auto x) -> C<typename T::X> auto { return x; })> { static constexpr int v = 1; };
int r = fl_gen<n::S>() + fl_nongeneric<n::S>() + fl_decltype<n::S>() + fl_uncalled<n::S>() + fl_both<n::S>() + fl_two_level<n::S>() + PM<n::S>::v;
ViaAlias<n::S> va;
";
    let (ast_on, sm_on, dump_on) = parse_written_refs_keys_parity("wp4146.cpp", src);
    let t = &ast_on.written_refs;
    let (mut x_used, mut y_used, mut x_unused) = (0usize, 0usize, 0usize);
    for (id, r) in t.iter() {
        if r.flags & kiln_ast::written_refs::REF_DEPENDENT == 0 {
            continue;
        }
        let lc = line_col(&sm_on, r.range.lo);
        let text = sm_on.span_text(r.range).unwrap_or("");
        let rows: Vec<_> = t.specs_of(id).map(|(_, s)| *s).collect();
        match (lc.0, text) {
            (8..=13 | 15, "X") => {
                x_used += 1;
                assert!(!rows.is_empty(), "line {} col {}: missing SpecRef\n{dump_on}", lc.0, lc.1);
                for s in rows {
                    let e = s.entity.expect("resolved X");
                    assert_eq!(line_col(&sm_on, ast_on.decls.get(e).loc()).0, 3, "{dump_on}");
                }
            }
            (13, "Y") => {
                y_used += 1;
                assert!(!rows.is_empty(), "line 13: missing SpecRef for Y\n{dump_on}");
                for s in rows {
                    let e = s.entity.expect("resolved Y");
                    assert_eq!(line_col(&sm_on, ast_on.decls.get(e).loc()).0, 4, "{dump_on}");
                }
            }
            (14, "X") => {
                x_unused += 1;
                assert!(rows.is_empty(), "line 14: unused template must have 0 rows\n{dump_on}");
            }
            _ => {}
        }
    }
    assert_eq!((x_used, y_used, x_unused), (8, 1, 1), "{dump_on}");

    // With keys on, partial specialization matching (`PM<n::S>`, line 17) must
    // also record a keyed `SubstRef` row for `X` -> `n::S::X`.
    let pm_x = t
        .iter()
        .find(|(_, r)| {
            line_col(&sm_on, r.range.lo).0 == 17 && sm_on.span_text(r.range) == Some("X")
        })
        .expect("partial-spec lambda X")
        .0;
    let keyed_pm_x = t.subst_keys().flat_map(|(k, _)| t.subst_rows(k)).any(|sr| {
        sr.entry == pm_x
            && sr.entity.is_some_and(|e| line_col(&sm_on, ast_on.decls.get(e).loc()).0 == 3)
    });
    assert!(
        keyed_pm_x,
        "expected keyed SubstRef for PM<n::S>'s lambda return constraint\n{dump_on}"
    );
}

/// WP-4145 (origin WP-3919): `Substituter::written_types_of` checks access in
/// the specialization's own context (matching `get_function_spec_signature`)
/// and maps each redeclaration's own parameters onto `key`'s, so a qualified
/// friend function template with a private member in its trailing return type
/// records `SpecRef` rows with zero `spec_misses` and identical `specs()` with
/// keys on and off.
#[test]
fn qualified_friend_trailing_return_private_member_no_spec_miss() {
    let src = "\
namespace legacy {
  template <class T> auto peek(const T &t) -> decltype(t.secret) { return t.secret; }
  template <class T> auto peek_param(const typename T::Self &t) -> decltype(t.secret) { return t.secret; }
  template <class T> int peek_noexcept(const T &t) noexcept(noexcept(t.secret)) { return t.secret; }
  template <class T> int peek_req(const T &t) requires requires { t.secret; } { return t.secret; }
}
struct Helper {
  template <class T> static auto peek(const T &t) -> decltype(t.secret) { return t.secret; }
};
namespace acme {
  class Mine {
    using Self = Mine;
    int secret = 1;
    template <class T> friend auto legacy::peek(const T &t) -> decltype(t.secret);
    template <class T> friend auto legacy::peek_param(const typename T::Self &t) -> decltype(t.secret);
    template <class T> friend int legacy::peek_noexcept(const T &t) noexcept(noexcept(t.secret));
    template <class T> friend int legacy::peek_req(const T &t) requires requires { t.secret; };
    template <class T> friend auto Helper::peek(const T &t) -> decltype(t.secret);
  };
}
int call() {
  acme::Mine m;
  return legacy::peek(m)
    + legacy::peek_param<acme::Mine>(m)
    + legacy::peek_noexcept(m)
    + legacy::peek_req(m)
    + Helper::peek(m);
}
";
    let (ast_on, sm_on, dump_on) = parse_written_refs_keys_parity("wp4145.cpp", src);
    let t = &ast_on.written_refs;
    for line in [2u32, 3, 8, 14, 15, 18] {
        let entries: Vec<_> = t
            .iter()
            .filter(|(_, r)| {
                line_col(&sm_on, r.range.lo).0 == line && sm_on.span_text(r.range) == Some("secret")
            })
            .collect();
        assert!(!entries.is_empty(), "line {line}: expected secret entry\n{dump_on}");
        for (id, _) in entries {
            let rows: Vec<_> = t.specs_of(id).map(|(_, s)| *s).collect();
            assert!(!rows.is_empty(), "line {line}: missing SpecRef for secret\n{dump_on}");
            for s in rows {
                let e = s.entity.expect("resolved secret");
                assert_eq!(
                    line_col(&sm_on, ast_on.decls.get(e).loc()).0,
                    13,
                    "line {line}: expected acme::Mine::secret\n{dump_on}"
                );
            }
        }
    }
    let friend_self = t
        .iter()
        .find(|(_, r)| {
            line_col(&sm_on, r.range.lo).0 == 15 && sm_on.span_text(r.range) == Some("Self")
        })
        .expect("friend Self entry")
        .0;
    let self_rows: Vec<_> = t.specs_of(friend_self).map(|(_, s)| *s).collect();
    assert!(!self_rows.is_empty(), "line 15: missing SpecRef for friend Self\n{dump_on}");
    assert_eq!(
        line_col(&sm_on, ast_on.decls.get(self_rows[0].entity.expect("Self")).loc()).0,
        12,
        "acme::Mine::Self\n{dump_on}"
    );
}

/// The specialization records the friend declaration's own occurrence
/// in either namespace opening, independently of the key mode (WP-4375).
#[test]
fn friend_trailing_return_rows_across_namespace_openings() {
    const DEP: &str = include_str!(
        "../../../tests/conformance/written_refs/Inputs/spec-redecl-friend-namespace.h"
    );
    let forms = [
        (
            "unqualified.cpp",
            include_str!(
                "../../../tests/conformance/written_refs/spec-redecl-friend-namespace-unqualified.cpp"
            ),
        ),
        (
            "qualified.cpp",
            include_str!(
                "../../../tests/conformance/written_refs/spec-redecl-friend-namespace-qualified.cpp"
            ),
        ),
    ];
    for (name, src) in forms {
        let src = src.replacen("#include \"Inputs/spec-redecl-friend-namespace.h\"", DEP, 1);
        let field_line = src.lines().position(|line| line.contains("int secret = 1")).unwrap();
        let definition_line =
            src.lines().position(|line| line.contains("auto peek(const T &t)")).unwrap() + 1;
        let expected = format!(
            "spec-miss  {definition_line}:66 spec=legacy::peek@{definition_line}:35 frame=discarded-no-key"
        );
        let (ast, sm, dump) =
            parse_written_refs_keys_parity_with_distinct_misses(name, &src, &[&expected], &[]);
        let t = &ast.written_refs;
        let entries: Vec<_> = t
            .iter()
            .filter(|(_, r)| r.role == RefRole::Member && sm.span_text(r.range) == Some("secret"))
            .collect();
        assert_eq!(entries.len(), 3, "{name}: definition, body and friend occurrences\n{dump}");
        let mut spec = None;
        for (id, _) in entries {
            let rows: Vec<_> = t.specs_of(id).map(|(_, row)| row).collect();
            let [row] = rows.as_slice() else {
                panic!("{name}: expected one row for {id:?}\n{dump}")
            };
            let field = ast.decls.get(row.entity.expect("resolved private member"));
            assert_eq!(line_col(&sm, field.loc()).0 as usize, field_line + 1, "{name}\n{dump}");
            assert!(spec.replace(row.spec).is_none_or(|prev| prev == row.spec), "{name}\n{dump}");
        }
    }
}

/// Transparent linkage and export scopes still contribute the specialization
/// rows of every redeclaration in the namespace (WP-4389).
#[test]
fn transparent_redeclarations_record_specialization_rows() {
    const LINKAGE: &str = include_str!(
        "../../../tests/conformance/written_refs/Inputs/spec-redecl-transparent-linkage.h"
    );
    const EXPORTS: &str = include_str!(
        "../../../tests/conformance/written_refs/Inputs/spec-redecl-transparent-export.cppm"
    );
    let forms = [
        (
            "linkage.cpp",
            format!(
                "{LINKAGE}\nstatic_assert(n::linked(Arg{{}}) == 7 && n::ordinary(Arg{{}}) == 7);\nint read() {{ return n::variable<Arg>; }}"
            ),
            2,
        ),
        (
            "exports.cppm",
            format!(
                "{EXPORTS}\nstatic_assert(n::block(Arg{{}}) == 7 && n::singleton(Arg{{}}) == 7);"
            ),
            0,
        ),
    ];
    for (name, src, type_count) in forms {
        let declaration = src.lines().position(|line| line.contains("struct Arg")).unwrap() + 1;
        let (ast, sm, dump) = parse_written_refs_keys_parity(name, &src);
        let table = &ast.written_refs;
        for (role, spelling, count) in
            [(RefRole::Member, "value", 8), (RefRole::Type, "Type", type_count)]
        {
            let entries: Vec<_> = table
                .iter()
                .filter(|(_, entry)| {
                    entry.role == role && sm.span_text(entry.range) == Some(spelling)
                })
                .collect();
            assert_eq!(entries.len(), count, "{name}: occurrences of {spelling}\n{dump}");
            for (id, _) in entries {
                let rows: Vec<_> = table.specs_of(id).map(|(_, row)| row).collect();
                let [row] = rows.as_slice() else {
                    panic!("{name}: expected a single specialization row at {id:?}\n{dump}");
                };
                let entity = ast.decls.get(row.entity.expect("resolved field or type alias"));
                assert_eq!(line_col(&sm, entity.loc()).0 as usize, declaration, "{name}\n{dump}");
            }
        }
    }
}

/// WP-4147 (origin WP-3919): constructor mem-initializers naming dependent
/// bases register their pattern nodes in `resolve_written_mem_init` and
/// substitute under `WrittenScope::after(info.loc)` in `mem_initializer_one`,
/// recording exact `SpecRef` rows (direct, out-of-line, template-id, virtual,
/// pack expansion, qualified `UnresolvedUsing`) with zero `spec_misses` and
/// identical `specs()` with keys on and off.
#[test]
fn dependent_base_mem_initializer_spec_refs() {
    let src = "\
struct Bx {};
struct T1 {
  struct Bx { Bx(int) {} };
  template <class U> struct TBx { TBx(int) {} };
};
struct T2 {
  struct Bx { Bx(int) {} };
};
template <class T> struct S : T::Bx { S() : T::Bx(1) {} };
template <class T> struct S2 : T::Bx { S2(); };
template <class T> S2<T>::S2() : T::Bx(1) {}
template <class T> struct S3 : T::template TBx<int> { S3() : T::template TBx<int>(1) {} };
template <class T> struct S4 : virtual T::Bx { S4() : T::Bx(1) {} };
template <class... Ts> struct S5 : Ts::Bx... { S5() : Ts::Bx(1)... {} };
template <class T> struct S6 : T, T::Bx { using typename T::Bx; S6() : S6::Bx(1) {} };
template <class T> struct S_unused : T::Bx { S_unused() : T::Bx(1) {} };
S<T1> s1;
S2<T1> s2;
S3<T1> s3;
S4<T1> s4;
S5<T1, T2> s5;
S6<T1> s6;
";
    let (ast_on, sm_on, dump_on) = parse_written_refs_keys_parity("wp4147.cpp", src);
    let t = &ast_on.written_refs;
    let mem_init_on = |line: u32, spelling: &str| {
        t.iter()
            .find(|(_, r)| {
                r.role == RefRole::MemInit
                    && line_col(&sm_on, r.range.lo).0 == line
                    && sm_on.span_text(r.range) == Some(spelling)
            })
            .unwrap_or_else(|| panic!("no MemInit '{spelling}' on line {line}\n{dump_on}"))
            .0
    };

    for line in [9u32, 11, 13, 15] {
        let id = mem_init_on(line, "Bx");
        let rows: Vec<_> = t.specs_of(id).map(|(_, s)| *s).collect();
        assert_eq!(rows.len(), 1, "line {line}: expected 1 SpecRef for MemInit Bx\n{dump_on}");
        let e = rows[0].entity.expect("resolved Bx");
        assert_eq!(line_col(&sm_on, ast_on.decls.get(e).loc()).0, 3, "line {line}\n{dump_on}");
    }
    let id_tbx = mem_init_on(12, "TBx");
    let tbx_rows: Vec<_> = t.specs_of(id_tbx).map(|(_, s)| *s).collect();
    assert_eq!(tbx_rows.len(), 1, "line 12: expected 1 SpecRef for MemInit TBx\n{dump_on}");
    assert_eq!(
        line_col(&sm_on, ast_on.decls.get(tbx_rows[0].entity.expect("TBx")).loc()).0,
        4,
        "T1::TBx\n{dump_on}"
    );
    let id_pack = mem_init_on(14, "Bx");
    let mut pack_lines: Vec<u32> = t
        .specs_of(id_pack)
        .map(|(_, s)| line_col(&sm_on, ast_on.decls.get(s.entity.expect("pack Bx")).loc()).0)
        .collect();
    pack_lines.sort_unstable();
    assert_eq!(pack_lines, vec![3, 7], "line 14: expected T1::Bx and T2::Bx\n{dump_on}");
    let id_unused = mem_init_on(16, "Bx");
    assert_eq!(t.specs_of(id_unused).count(), 0, "line 16: unused template\n{dump_on}");
}

/// WP-4224 (`[temp.spec.partial.match]`, `[dcl.type.auto.deduct]`):
/// instantiation-dependent placeholder function-pointer NTTP types in partial
/// specialization heads (`auto (*P)(void_t<typename T::X> *)`,
/// `auto (*P)(typename T::X)`) record keyed `PartialMatch` rows for `n::S::X`
/// with zero `spec_misses`, while `T::Nope` twins record failed keys with
/// unresolved rows.
#[test]
fn placeholder_fn_ptr_partial_spec_head_rows() {
    use kiln_ast::written_refs::{REF_DEPENDENT, REF_UNRESOLVED, SubstKind, SubstOutcome};

    let src = "\
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
int f_vp(void *) { return 0; }
int f_sx(n::S::X) { return 0; }
template <class T, auto P> struct WNope { static constexpr int v = 1; };
template <class T, auto (*P)(void_t<typename T::Nope> *)> struct WNope<T, P> { static constexpr int v = 2; };
template <class T, auto P> struct WOk { static constexpr int v = 1; };
template <class T, auto (*P)(void_t<typename T::X> *)> struct WOk<T, P> { static constexpr int v = 2; };
template <class T, auto P> struct WDep { static constexpr int v = 1; };
template <class T, auto (*P)(typename T::X)> struct WDep<T, P> { static constexpr int v = 2; };
template <class T, auto P> constexpr int v_ok = 1;
template <class T, auto (*P)(void_t<typename T::X> *)> constexpr int v_ok<T, P> = 2;
static_assert(WNope<n::S, &f_vp>::v == 1);
static_assert(WOk<n::S, &f_vp>::v == 2);
static_assert(WDep<n::S, &f_sx>::v == 2);
static_assert(v_ok<n::S, &f_vp> == 2);
";
    with_ast(src, |ast, _sm| {
        assert!(
            ast.written_refs.spec_misses().is_empty(),
            "zero misses expected without keys: {:?}",
            ast.written_refs.spec_misses()
        );
    });
    with_keys(src, |ast, sm| {
        let t = &ast.written_refs;
        assert!(t.spec_misses().is_empty(), "zero misses expected: {:?}", t.spec_misses());
        let (mut ok_entries, mut nope_entries) = (0usize, 0usize);
        for (id, r) in t.iter() {
            if r.flags & REF_DEPENDENT == 0 {
                continue;
            }
            let (line, _) = line_col(sm, r.range.lo);
            let keyed: Vec<_> = t.subst_rows_of(id).collect();
            match line {
                9 | 11 | 13 => {
                    ok_entries += 1;
                    assert_eq!(keyed.len(), 1, "line {line}: expected 1 row, got {keyed:?}");
                    let &(kid, row) = &keyed[0];
                    assert_eq!(
                        t.subst_key(kid).kind,
                        SubstKind::PartialMatch,
                        "line {line}: expected PartialMatch key"
                    );
                    let e = row.entity.expect("resolved entity for T::X");
                    assert_eq!(
                        line_col(sm, ast.decls.get(e).loc()).0,
                        2,
                        "line {line}: expected n::S::X (line 2)"
                    );
                }
                7 => {
                    nope_entries += 1;
                    let [(key, row)] = keyed[..] else { panic!("expected one failure row") };
                    assert_eq!(t.subst_key(key).outcome, SubstOutcome::Failed);
                    assert_eq!(t.subst_key(key).unaccounted(), Some(0));
                    assert_ne!(row.flags & REF_UNRESOLVED, 0);
                }
                _ => {}
            }
        }
        assert_eq!((ok_entries, nope_entries), (3, 1));
    });
}

/// WP-4432 + WP-4433:
/// - WP-4432: an alias template inside a partial-specialization NTTP type
///   (`EI_t<true, void_t<typename T::X>> *P`, including nested aliases and
///   aliases already present in `alias_cache` from an earlier top-level use)
///   commits a linked `SubstKind::Alias` key (`unaccounted == 0`,
///   `RootTag::Type`), leaving the enclosing `PartialMatch` key with
///   `unaccounted == 0`. A failed alias leaves the enclosing failed match
///   with unlinked evidence.
/// - WP-4433: every macro-written NTTP-type occurrence
///   (`void_t<MX(typename T::X)> *Q, void_t<MX(typename T::X)> *R`, two
///   occurrences in one NTTP, two separate partial specializations, whole-type
///   macro NTTPs, and variable-template partials) receives a keyed
///   `PartialMatch` row for `n::S::X`, with `unaccounted == 0` and full
///   `specs()` parity between keys off and keys on.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins WP-4432 alias keys/delegations and WP-4433 macro NTTP occurrences"
)]
fn partial_spec_nttp_alias_delegation_and_macro_occurrences() {
    use kiln_ast::written_refs::{REF_DEPENDENT, RootTag, SubstKind, SubstOutcome};

    let src = "\
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <bool B, class T = void> struct EI { using type = T; };
template <class T> struct EI<false, T> {};
template <bool B, class T = void> using EI_t = typename EI<B, T>::type;
template <bool B, class T = void> using EI_t2 = EI_t<B, T>;
#define MX(x) x
#define MWRAP(x) void_t<x>

// Prime `alias_cache` with `EI_t<true, void>` outside any key scope first.
EI_t<true, void> *primed = nullptr;

template <class T, void *P> struct WAlias { static constexpr int v = 1; };
template <class T, EI_t<true, void_t<typename T::X>> *P> struct WAlias<T, P> { static constexpr int v = 2; };

template <class T, void *P> struct WAliasNested { static constexpr int v = 1; };
template <class T, EI_t2<true, void_t<typename T::X>> *P> struct WAliasNested<T, P> { static constexpr int v = 2; };

template <class T, void *P> struct WAliasFalse { static constexpr int v = 1; };
template <class T, EI_t<false, void_t<typename T::X>> *P> struct WAliasFalse<T, P> { static constexpr int v = 2; };

template <class T, void *P> constexpr int v_alias = 1;
template <class T, EI_t<true, void_t<typename T::X>> *P> constexpr int v_alias<T, P> = 2;

template <class T, auto Q, auto R> struct WMacTwo { static constexpr int v = 1; };
template <class T, void_t<MX(typename T::X)> *Q, void_t<MX(typename T::X)> *R> struct WMacTwo<T, Q, R> { static constexpr int v = 2; };

template <class T, auto P> struct WMacSame { static constexpr int v = 1; };
template <class T, void_t<MX(typename T::X), MX(typename T::X)> *P> struct WMacSame<T, P> { static constexpr int v = 2; };

template <class T, auto Q> struct WMacA { static constexpr int v = 1; };
template <class T, void_t<MX(typename T::X)> *Q> struct WMacA<T, Q> { static constexpr int v = 2; };

template <class T, auto R> struct WMacB { static constexpr int v = 1; };
template <class T, void_t<MX(typename T::X)> *R> struct WMacB<T, R> { static constexpr int v = 2; };

template <class T, auto Q, auto R> struct WMacWhole { static constexpr int v = 1; };
template <class T, MWRAP(typename T::X) *Q, MWRAP(typename T::X) *R> struct WMacWhole<T, Q, R> { static constexpr int v = 2; };

template <class T, auto Q, auto R> constexpr int v_mac = 1;
template <class T, void_t<MX(typename T::X)> *Q, void_t<MX(typename T::X)> *R> constexpr int v_mac<T, Q, R> = 2;

static_assert(WAlias<n::S, nullptr>::v == 2);
static_assert(WAliasNested<n::S, nullptr>::v == 2);
static_assert(WAliasFalse<n::S, nullptr>::v == 1);
static_assert(v_alias<n::S, nullptr> == 2);
static_assert(WMacTwo<n::S, (void *)0, (void *)0>::v == 2);
static_assert(WMacSame<n::S, (void *)0>::v == 2);
static_assert(WMacA<n::S, (void *)0>::v == 2);
static_assert(WMacB<n::S, (void *)0>::v == 2);
static_assert(WMacWhole<n::S, (void *)0, (void *)0>::v == 2);
static_assert(v_mac<n::S, (void *)0, (void *)0> == 2);
";
    let (ast, sm, dump) = parse_written_refs_keys_parity_with_distinct_misses(
        "wp4432_wp4433.cpp",
        src,
        &[
            "spec-miss  21:51 spec=WAliasFalse@21:66 frame=discarded-no-key",
            "spec-miss  6:67 spec=WAliasFalse@21:66 frame=discarded-no-key",
        ],
        &[],
    );
    let wr = &ast.written_refs;

    // 10 matching PartialMatch keys + 1 failed attempt (`WAliasFalse`)
    // + 3 Alias keys (`EI_t<true, void>`, `EI_t2<true, void>`, and failed `EI_t<false, void>`).
    let partial_keys: Vec<_> =
        wr.subst_keys().filter(|(_, k)| k.kind == SubstKind::PartialMatch).collect();
    let alias_keys: Vec<_> = wr.subst_keys().filter(|(_, k)| k.kind == SubstKind::Alias).collect();
    assert_eq!(partial_keys.len(), 11, "expected 10 matches and one failed attempt\n{dump}");
    assert_eq!(alias_keys.len(), 3, "expected 3 Alias keys (2 succeeded, 1 failed)\n{dump}");

    for (kid, k) in wr.subst_keys() {
        assert_eq!(
            k.unaccounted(),
            Some(0),
            "key {kid:?} ({:?}) had unaccounted={:?}\n{dump}",
            k.kind,
            k.unaccounted()
        );
        for &d in wr.subst_delegations(kid) {
            assert!(
                wr.is_delegation_linked(&ast, d),
                "key {kid:?} has unlinked delegation {d:?}\n{dump}"
            );
        }
    }

    // Pin the Alias keys: `EI_t` resolves `EI<true, void>::type` (1 row, Type root)
    // and fails for `EI<false, void>` (1 unresolved row, empty root);
    // `EI_t2` delegates to `EI_t` (0 rows, Type root, linked non-trivial delegation).
    let mut saw_ei_t = false;
    let mut saw_ei_t_failed = false;
    let mut saw_ei_t2 = false;
    for &(kid, k) in &alias_keys {
        let tpl_line = line_col(&sm, ast.decls.get(k.template).loc()).0;
        if k.outcome == SubstOutcome::Failed {
            assert_eq!(tpl_line, 6, "failed alias is EI_t on line 6\n{dump}");
            saw_ei_t_failed = true;
            assert!(wr.subst_root(kid).is_empty(), "failed alias root is empty\n{dump}");
            let [row] = wr.subst_rows(kid) else { panic!("one unresolved row\n{dump}") };
            assert!(row.entity.is_none());
            continue;
        }
        let root = wr.subst_root(kid);
        assert_eq!(root.len(), 1, "alias key root len\n{dump}");
        assert_eq!(root[0].tag, RootTag::Type, "alias key root tag\n{dump}");
        match tpl_line {
            6 => {
                saw_ei_t = true;
                let rows = wr.subst_rows(kid);
                assert_eq!(rows.len(), 1, "EI_t should bind `EI<true, void>::type`\n{dump}");
                let e = rows[0].entity.expect("EI<true, void>::type");
                assert_eq!(
                    line_col(&sm, ast.decls.get(e).loc()).0,
                    4,
                    "EI::type on line 4\n{dump}"
                );
            }
            7 => {
                saw_ei_t2 = true;
                assert!(wr.subst_rows(kid).is_empty(), "EI_t2 delegates to EI_t\n{dump}");
                let delegs = wr.subst_delegations(kid);
                assert_eq!(delegs.len(), 1, "EI_t2 delegation\n{dump}");
                assert_eq!(delegs[0].kind, SubstKind::Alias);
                assert!(!wr.is_delegation_trivial(&ast, delegs[0]));
                assert!(wr.is_delegation_linked(&ast, delegs[0]));
            }
            other => panic!("unexpected alias key template line {other}\n{dump}"),
        }
    }
    assert!(
        saw_ei_t && saw_ei_t_failed && saw_ei_t2,
        "expected EI_t, failed EI_t, and EI_t2 alias keys\n{dump}"
    );

    // Pin every `T::X` occurrence across all alias and macro NTTP partial specs.
    let mut keyed_counts: std::collections::BTreeMap<u32, usize> =
        std::collections::BTreeMap::new();
    let mut false_alias_entries = 0usize;
    for (id, r) in wr.iter() {
        if r.flags & REF_DEPENDENT == 0 {
            continue;
        }
        let line = line_col(&sm, r.range.lo).0;
        if line == 6 {
            // `typename EI<B, T>::type` inside `EI_t` is keyed under `SubstKind::Alias`
            // (resolved for `<true, void>` and unresolved/failed for `<false, void>`).
            let rows: Vec<_> = wr.subst_rows_of(id).collect();
            assert_eq!(rows.len(), 2, "line 6 EI::type rows\n{dump}");
            assert!(rows.iter().all(|&(kid, _)| wr.subst_key(kid).kind == SubstKind::Alias));
            assert!(rows.iter().any(|&(kid, row)| {
                wr.subst_key(kid).outcome == SubstOutcome::Substituted && row.entity.is_some()
            }));
            assert!(rows.iter().any(|&(kid, row)| {
                wr.subst_key(kid).outcome == SubstOutcome::Failed && row.entity.is_none()
            }));
            continue;
        }
        let rows: Vec<_> = wr.subst_rows_of(id).collect();
        if line == 21 {
            false_alias_entries += 1;
            let [(kid, row)] = rows[..] else { panic!("one reached lookup in the partial") };
            assert_eq!(wr.subst_key(kid).outcome, SubstOutcome::Failed);
            assert!(row.entity.is_some());
            continue;
        }
        assert_eq!(
            rows.len(),
            1,
            "line {line}: expected 1 PartialMatch row for occurrence {id:?}, got {rows:?}\n{dump}"
        );
        let (kid, row) = rows[0];
        assert_eq!(
            wr.subst_key(kid).kind,
            SubstKind::PartialMatch,
            "line {line}: expected PartialMatch key\n{dump}"
        );
        let e = row.entity.expect("resolved n::S::X");
        assert_eq!(
            line_col(&sm, ast.decls.get(e).loc()).0,
            2,
            "line {line}: expected n::S::X (line 2)\n{dump}"
        );
        *keyed_counts.entry(line).or_default() += 1;
    }
    assert_eq!(false_alias_entries, 1);
    // Single-occurrence lines: 15 (WAlias), 18 (WAliasNested), 24 (v_alias),
    // 33 (WMacA), 36 (WMacB).
    // Two-occurrence lines: 27 (WMacTwo Q+R), 30 (WMacSame), 39 (WMacWhole Q+R),
    // 42 (v_mac Q+R).
    for (line, want) in
        [(15, 1), (18, 1), (24, 1), (27, 2), (30, 2), (33, 1), (36, 1), (39, 2), (42, 2)]
    {
        assert_eq!(
            keyed_counts.get(&line).copied().unwrap_or(0),
            want,
            "line {line}: expected {want} keyed T::X occurrence(s), counts={keyed_counts:?}\n{dump}"
        );
    }
}

const WP4255_TTP_SRC: &str = "\
struct S {
  struct X {
    template <class U> struct Z { using type = U; };
  };
};
struct SBad {};
template <int *> struct IntHolder {};
template <long *> struct LongHolder {};
template <int *, int *> struct PairHolder {};
template <template <int *> class U> struct OuterHolder {};

template <class T, class Q> struct PP { static constexpr int v = 0; };
template <class T, template <typename T::X::template Z<int>::type *> class TT>
struct PP<T, TT<nullptr>> { static constexpr int v = 1; };

template <class T, class Q> constexpr int var_pp = 0;
template <class T, template <typename T::X::template Z<int>::type *> class TT>
constexpr int var_pp<T, TT<nullptr>> = 1;

template <class T, class Q> struct PNested { static constexpr int v = 0; };
template <class T, template <template <typename T::X::template Z<int>::type *> class U> class TT>
struct PNested<T, TT<IntHolder>> { static constexpr int v = 1; };

template <class T, class Q> struct PPair { static constexpr int v = 0; };
template <class T, template <typename T::X::template Z<int>::type *, typename T::X::template Z<int>::type *> class TT>
struct PPair<T, TT<nullptr, nullptr>> { static constexpr int v = 1; };

template <class U, template <typename U::X::template Z<int>::type *> class TT>
struct Foo {};
template <class T, class Q> struct PForeign { static constexpr int v = 0; };
template <class T> struct PForeign<T, Foo<T, IntHolder>> { static constexpr int v = 1; };

template <class O> struct Enclosing {
  template <class T, class Q> struct MP { static constexpr int v = 0; };
  template <class T, template <typename T::X::template Z<int>::type *> class TT>
  struct MP<T, TT<nullptr>> { static constexpr int v = 1; };
};

static_assert(PP<S, IntHolder<nullptr>>::v == 1);
static_assert(PP<S, LongHolder<nullptr>>::v == 0);
static_assert(PP<SBad, IntHolder<nullptr>>::v == 0);
static_assert(var_pp<S, IntHolder<nullptr>> == 1);
static_assert(var_pp<S, LongHolder<nullptr>> == 0);
static_assert(var_pp<SBad, IntHolder<nullptr>> == 0);
static_assert(PNested<S, OuterHolder<IntHolder>>::v == 1);
static_assert(PPair<S, PairHolder<nullptr, nullptr>>::v == 1);
static_assert(PForeign<S, Foo<S, IntHolder>>::v == 1);
static_assert(Enclosing<int>::MP<S, IntHolder<nullptr>>::v == 1);
";

/// WP-4255: `check_deduced_template_template_args` runs inside the
/// `PartialMatch` key scope so dependent TTP parameter types record keyed
/// `SubstRef` rows with `unaccounted == 0`, zero leaked `spec=` rows on both
/// matching and non-matching partials, and identical `specs()` with keys on
/// and keys off (under both clang-22 and clang-19 compatibility).
#[test]
fn partial_ttp_params_keyed_and_keys_parity() {
    use kiln_ast::written_refs::SubstOutcome;

    for compat in [22u32, 19u32] {
        let run = |keys: bool| {
            let sm = SourceManager::new();
            let file =
                sm.add_virtual("wp4255.cpp", WP4255_TTP_SRC.to_owned()).expect("location space");
            let interner = Arc::new(Interner::new());
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
            let opts = ParseOptions {
                std: kiln_lex::Std::Cxx20,
                clang_compat: compat,
                written_refs: true,
                written_ref_keys: keys,
                ..ParseOptions::default()
            };
            let target = Target::for_arch(Arch::X86_64);
            let tu =
                parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
            assert_eq!(engine.error_count(), 0, "compat={compat} keys={keys}");
            drop(engine);
            let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
            let misses: Vec<_> =
                dump.lines().filter(|line| line.starts_with("spec-miss  ")).collect();
            let expected = if keys {
                &[][..]
            } else {
                &[
                    "spec-miss  13:42 spec=PP@14:8 frame=discarded-no-key",
                    "spec-miss  13:62 spec=PP@14:8 frame=discarded-no-key",
                    "spec-miss  17:42 spec=var_pp@18:15 frame=discarded-no-key",
                    "spec-miss  17:62 spec=var_pp@18:15 frame=discarded-no-key",
                ][..]
            };
            assert_eq!(misses, expected, "compat={compat} keys={keys}\n{dump}");
            (tu.ast, sm, dump)
        };
        let (ast_off, sm_off, dump_off) = run(false);
        let (ast_on, sm_on, dump_on) = run(true);
        let spec_sig = |ast: &kiln_ast::Ast, sm: &SourceManager| {
            ast.written_refs
                .specs()
                .map(|(_, s)| {
                    (
                        line_col(sm, ast.written_refs.get(s.entry).range.lo),
                        s.entity.map(|e| line_col(sm, ast.decls.get(e).loc())),
                        line_col(sm, ast.decls.get(s.spec).loc()),
                        s.flags,
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            spec_sig(&ast_off, &sm_off),
            spec_sig(&ast_on, &sm_on),
            "compat={compat}: specs() differed between keys off and keys on:\nOFF:\n{dump_off}\nON:\n{dump_on}"
        );

        let t = &ast_on.written_refs;
        // Only `Foo` (line 29) should have `spec=` rows; no partial spec should
        // leak any `spec=` row into `specs()`.
        for (_, s) in t.specs() {
            let spec_line = line_col(&sm_on, ast_on.decls.get(s.spec).loc()).0;
            assert_eq!(
                spec_line, 29,
                "compat={compat}: leaked spec= row for line {spec_line}:\n{dump_on}"
            );
        }
        let keys: Vec<_> = t.subst_keys().collect();
        assert_eq!(keys.len(), 10, "compat={compat}: expected 6 matches and 4 failures\n{dump_on}");
        for (kid, k) in keys {
            assert_eq!(
                k.unaccounted(),
                Some(0),
                "compat={compat}: key {kid:?} had unaccounted={:?}\n{dump_on}",
                k.unaccounted()
            );
            let tpl_line = line_col(&sm_on, ast_on.decls.get(k.template).loc()).0;
            let n_rows = t.subst_rows(kid).len();
            if k.outcome == SubstOutcome::Failed {
                assert!(matches!(tpl_line, 14 | 18));
                assert!(matches!(n_rows, 1 | 3));
                assert!(t.subst_fail(kid).is_some());
                continue;
            }
            match tpl_line {
                14 | 18 | 22 | 36 => {
                    assert_eq!(n_rows, 3, "compat={compat} line {tpl_line}\n{dump_on}");
                }
                26 => assert_eq!(n_rows, 6, "compat={compat} PPair\n{dump_on}"),
                31 => assert_eq!(n_rows, 0, "compat={compat} PForeign\n{dump_on}"),
                other => panic!("compat={compat}: unexpected key template line {other}\n{dump_on}"),
            }
        }
    }
}

const WP4256_DESIG_SRC: &str = "\
template <class...> using void_t = void;
struct Inner { int b; };
struct Agg { int a; Inner inner; union { int u; }; };
struct Other { int b; };
struct NonAgg { NonAgg(int); int a; };
struct S { static constexpr int k = 1; };
int pick(Agg, int);
long pick(Other, double);

template <class T, class = void> struct PDesig { static constexpr int v = 0; };
template <class T>
struct PDesig<T, void_t<
    decltype(Agg{.a = T::k, .inner = {.b = T::k}, .u = T::k}),
    decltype(Agg{.inner.b = T::k}),
    decltype(pick({.b = T::k}, 1.0))>> { static constexpr int v = 1; };

template <class T, class = void> struct PDepAgg { static constexpr int v = 0; };
template <class T> struct PDepAgg<T, void_t<decltype(T{.a = 1})>> { static constexpr int v = 1; };

template <class T, class = void> constexpr int var_desig = 0;
template <class T> constexpr int var_desig<T, void_t<decltype(Agg{.a = T::k})>> = 1;

template <class T, bool = requires { Agg{.a = T::k}; }> struct PReq { static constexpr int v = 0; };
template <class T> struct PReq<T, true> { static constexpr int v = 1; };

template <class T, class = void> struct PLambda { static constexpr int v = 0; };
template <class T>
struct PLambda<T, decltype([](auto x) { return T{.a = x}; }, void())> { static constexpr int v = 1; };

template <class...> struct List {};
template <class T, class L, class = void> struct PPack { static constexpr int v = 0; };
template <class T, class... Ts>
struct PPack<T, List<Ts...>, void_t<decltype(Agg{.a = Ts{}})...>> { static constexpr int v = 1; };

template <class T> Agg non_dep_fn() { return Agg{.a = sizeof(T)}; }
template <class T> T dep_fn(int x) { return T{.a = x}; }

static_assert(PDesig<S>::v == 1);
static_assert(PDepAgg<Agg>::v == 1);
static_assert(PDepAgg<int>::v == 0);
static_assert(PDepAgg<NonAgg>::v == 0);
static_assert(PDepAgg<Other>::v == 0);
static_assert(var_desig<S> == 1);
static_assert(PReq<S>::v == 1);
static_assert(PLambda<Agg>::v == 1);
static_assert(PPack<S, List<>>::v == 1);
static_assert(PPack<S, List<int>>::v == 1);
Agg use_non_dep = non_dep_fn<S>();
Agg use_dep = dep_fn<Agg>(2);
";

/// WP-4256: dependent field designators (`RefRole::Designator`) record keyed
/// `SubstRef` rows in partial specialization matching (`unaccounted == 0`),
/// `SpecRef` rows in template instantiations, `SUBST_DEPENDENT` when still
/// dependent, `NotReached` in empty pack expansions, and identical `specs()`
/// with keys on and keys off.
#[test]
fn dependent_designator_keyed_and_keys_parity() {
    use kiln_ast::written_refs::SubstKind;

    let (ast_on, sm_on, dump_on) = parse_written_refs_keys_parity_with_misses(
        "wp4256.cpp",
        WP4256_DESIG_SRC,
        &["spec-miss  18:57 spec=PDepAgg@18:27 frame=discarded-no-key"],
    );
    let t = &ast_on.written_refs;
    let keys: Vec<_> = t.subst_keys().collect();
    assert_eq!(keys.iter().filter(|(_, k)| k.kind == SubstKind::PartialMatch).count(), 7);
    let defaults: Vec<_> = keys.iter().filter(|(_, k)| k.kind == SubstKind::DefaultArg).collect();
    assert_eq!(defaults.len(), 1, "expected a PReq default key\n{dump_on}");
    assert_eq!(t.subst_rows(defaults[0].0).len(), 2, "PReq default bindings\n{dump_on}");
    for (kid, k) in &keys {
        assert_eq!(
            k.unaccounted(),
            Some(0),
            "key {kid:?} had unaccounted={:?}\n{dump_on}",
            k.unaccounted()
        );
    }
    // Non-dependent designator at line 35 resolved at parse time (no SpecRef row).
    let non_dep_id = t
        .iter()
        .find(|(_, r)| r.role == RefRole::Designator && line_col(&sm_on, r.range.lo).0 == 35)
        .expect("non-dependent designator on line 35")
        .0;
    assert!(t.get(non_dep_id).entity.is_some(), "line 35 resolved at parse time\n{dump_on}");
    assert_eq!(t.specs_of(non_dep_id).count(), 0, "line 35 needs no SpecRef\n{dump_on}");

    // Dependent designator in `dep_fn` at line 36 has a SpecRef row to `Agg::a`.
    let dep_fn_id = t
        .iter()
        .find(|(_, r)| r.role == RefRole::Designator && line_col(&sm_on, r.range.lo).0 == 36)
        .expect("dependent designator on line 36")
        .0;
    let dep_fn_rows: Vec<_> = t.specs_of(dep_fn_id).map(|(_, s)| *s).collect();
    assert_eq!(dep_fn_rows.len(), 1, "line 36 SpecRef\n{dump_on}");
    assert_eq!(
        line_col(&sm_on, ast_on.decls.get(dep_fn_rows[0].entity.expect("Agg::a")).loc()).0,
        3,
        "Agg::a\n{dump_on}"
    );
}

/// WP-4256: hard-error failing designators in non-SFINAE template
/// instantiations record `(unresolved)` `SpecRef` rows with identical `specs()`
/// whether keys are on or off.
#[test]
fn dependent_designator_hard_error_unresolved_rows() {
    let err_src = "\
struct Agg { int a; };
struct NonAgg { NonAgg(int); int a; };
struct S { static constexpr int k = 1; };
template <class T> Agg f_nope() { return Agg{.nope = T::k}; }
template <class T> T f_dep() { return T{.a = 1}; }
void use() {
  (void)f_nope<S>();
  (void)f_dep<int>();
  (void)f_dep<NonAgg>();
}
";
    let run_err = |keys: bool| {
        let sm = SourceManager::new();
        let file = sm.add_virtual("wp4256_err.cpp", err_src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: keys,
            ..ParseOptions::default()
        };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        assert_eq!(engine.error_count(), 3, "keys={keys}: expected 3 hard designator errors");
        drop(engine);
        let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
        (tu.ast, sm, dump)
    };
    let (err_off, sm_off, _) = run_err(false);
    let (err_on, sm_on, dump_on) = run_err(true);
    let sig = |ast: &kiln_ast::Ast, sm: &SourceManager| {
        ast.written_refs
            .specs()
            .map(|(_, s)| {
                (
                    line_col(sm, ast.written_refs.get(s.entry).range.lo),
                    s.entity.map(|e| line_col(sm, ast.decls.get(e).loc())),
                    line_col(sm, ast.decls.get(s.spec).loc()),
                    s.flags,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        sig(&err_off, &sm_off),
        sig(&err_on, &sm_on),
        "hard-error specs() parity\n{dump_on}"
    );
    let nope_id = err_on
        .written_refs
        .iter()
        .find(|(_, r)| r.role == RefRole::Designator && line_col(&sm_on, r.range.lo).0 == 4)
        .expect("line 4 nope")
        .0;
    let nope_rows: Vec<_> = err_on.written_refs.specs_of(nope_id).map(|(_, s)| *s).collect();
    assert_eq!(nope_rows.len(), 1, "line 4 unresolved row\n{dump_on}");
    assert!(nope_rows[0].entity.is_none(), "line 4 must be unresolved\n{dump_on}");
    let dep_id = err_on
        .written_refs
        .iter()
        .find(|(_, r)| r.role == RefRole::Designator && line_col(&sm_on, r.range.lo).0 == 5)
        .expect("line 5 a")
        .0;
    let dep_rows: Vec<_> = err_on.written_refs.specs_of(dep_id).map(|(_, s)| *s).collect();
    assert_eq!(dep_rows.len(), 2, "line 5 unresolved rows for int and NonAgg\n{dump_on}");
    assert!(dep_rows.iter().all(|s| s.entity.is_none()), "line 5 must be unresolved\n{dump_on}");
}

/// WP-4313 (origin WP-4192): an expansion statement (`template for`) in a
/// non-template function expands its synthetic pattern outside any template
/// instantiation frame. Its dependent operators, calls, members, and nested
/// types must record real `SpecRef` rows keyed to the enclosing function
/// (never emitting a `spec-miss` on `(translation unit)`), with identical
/// `specs()` whether `-fkiln-written-ref-keys` is on or off, while nested
/// template instantiations, concepts, partial specializations, function
/// templates, and generic lambdas keep their own specialization keys.
#[test]
#[allow(clippy::too_many_lines, reason = "covers every expansion-statement written-ref case")]
fn expansion_stmt_in_non_template_fn_spec_refs() {
    use kiln_ast::written_refs::{REF_DEPENDENT, SPEC_BUILTIN, SubstKind};

    let run = |name: &str, src: &str, keys: bool| {
        let sm = SourceManager::new();
        let file = sm.add_virtual(name, src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx26,
            written_refs: true,
            written_ref_keys: keys,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        assert_eq!(
            engine.error_count(),
            0,
            "{name} keys={keys} errors: {:?}",
            sink.diagnostics()
                .iter()
                .map(|d| (line_col(&sm, d.span.lo), &d.message))
                .collect::<Vec<_>>()
        );
        drop(engine);
        let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
        assert!(
            tu.ast.written_refs.spec_misses().is_empty(),
            "{name} keys={keys}: unexpected spec_misses: {:?}\n{dump}",
            tu.ast.written_refs.spec_misses()
        );
        (tu.ast, sm, dump)
    };
    let check_parity = |name: &str, src: &str| {
        let (ast_off, sm_off, dump_off) = run(name, src, false);
        let (ast_on, sm_on, dump_on) = run(name, src, true);
        let spec_sig = |ast: &kiln_ast::Ast, sm: &SourceManager| {
            ast.written_refs
                .specs()
                .map(|(_, s)| {
                    let entry_lc = line_col(sm, ast.written_refs.get(s.entry).range.lo);
                    let ent_lc = s.entity.map(|e| line_col(sm, ast.decls.get(e).loc()));
                    let spec_lc = line_col(sm, ast.decls.get(s.spec).loc());
                    (entry_lc, ent_lc, spec_lc, s.flags, s.how)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            spec_sig(&ast_off, &sm_off),
            spec_sig(&ast_on, &sm_on),
            "{name}: specs() differed between keys off and on:\nOFF:\n{dump_off}\nON:\n{dump_on}"
        );
        (ast_on, sm_on, dump_on)
    };

    // 1. Minimal repro from the problem statement.
    let repro = "\
int ex(int t) { int n = 0; template for (auto x : {1, 2}) { n += x; } return n; }
int i = ex(0);
";
    let (ast, sm, dump) = check_parity("wp4313_repro.cpp", repro);
    let plus_eq = ast
        .written_refs
        .iter()
        .find(|(_, r)| r.role == RefRole::Operator && sm.span_text(r.range) == Some("+="))
        .expect("+= operator entry")
        .0;
    assert_ne!(ast.written_refs.get(plus_eq).flags & REF_DEPENDENT, 0);
    let rows: Vec<_> = ast.written_refs.specs_of(plus_eq).map(|(_, r)| *r).collect();
    assert_eq!(rows.len(), 1, "expected 1 builtin SpecRef row for +=\n{dump}");
    assert_ne!(rows[0].flags & SPEC_BUILTIN, 0, "expected SPEC_BUILTIN\n{dump}");
    assert_eq!(line_col(&sm, ast.decls.get(rows[0].spec).loc()).0, 1, "keyed to ex\n{dump}");

    // 2. Comprehensive non-template, template, nested, lambda, partial-spec,
    //    concept, forward-decl, explicit-spec, and empty expansion cases.
    let full = "\
namespace ns {
struct A { using T = int; int v; int m() const { return v; } };
struct B { using T = long; long v; long m() const { return v; } };
int& operator+=(int& lhs, A a) { lhs += a.v; return lhs; }
int f(int x) { return x; }
int f(A a) { return a.v; }
int adl_g(A a) { return a.v; }
int adl_g(B b) { return (int)b.v; }
int combine(int a, int b) { return a + b; }
int combine(int a, A b) { return a + b.v; }
int combine(A a, int b) { return a.v + b; }
int combine(A a, A b) { return a.v + b.v; }
}
struct Pair { int a; ns::A b; };
int ex_hetero() {
  int n = 0;
  template for (auto x : {1, ns::A{2}}) {
    n += x;
    n += ns::f(x);
  }
  template for (auto x : {ns::A{3}, ns::B{4}}) {
    typename decltype(x)::T y = x.v;
    n += (int)y + (int)x.m() + adl_g(x);
  }
  return n;
}
int ex_destruct() {
  int n = 0;
  Pair p{1, ns::A{2}};
  template for (auto x : p) {
    n += x;
    n += ns::f(x);
  }
  return n;
}
int ex_iter() {
  constexpr int arr[2] = {10, 20};
  int n = 0;
  template for (constexpr auto x : arr) { n += x; }
  return n;
}
template <class T>
int ex_t(T t) {
  int n = 0;
  template for (auto x : {1, t}) {
    n += x;
    n += ns::f(x);
  }
  return n;
}
int ex_nested() {
  int n = 0;
  template for (auto a : {1, ns::A{2}}) {
    template for (auto b : {3, ns::A{4}}) {
      n += ns::combine(a, b);
    }
  }
  return n;
}
template <class T>
int ex_nested_t(T t) {
  int n = 0;
  template for (auto a : {1, t}) {
    template for (auto b : {3, t}) {
      n += ns::combine(a, b);
    }
  }
  return n;
}
int ex_lambdas() {
  auto g = [](auto y) {
    int n = 0;
    template for (auto x : {1, ns::A{2}}) {
      n += ns::combine(x, y);
    }
    return n;
  };
  int r = g(0) + g(ns::A{5});
  template for (auto x : {1, ns::A{2}}) {
    auto inner_ng = [&]() { return ns::f(x); };
    auto inner_gen = [&](auto y) { return ns::combine(x, y); };
    r += inner_ng() + inner_gen(1) + inner_gen(ns::A{3});
  }
  auto outer_ng = []() {
    int n = 0;
    template for (auto x : {1, ns::A{2}}) { n += x; }
    return n;
  };
  return r + outer_ng();
}
template <class T> struct Wrap { static constexpr int val = 1; };
template <class T> struct Wrap<T*> { static constexpr int val = sizeof(typename T::T); };
template <class T> concept HasV = requires(T t) { t.v; };
template <class T> int helper(T t) { return ns::f(t); }
int ex_with_templates() {
  int n = 0;
  ns::A a{1};
  ns::B b{2};
  template for (auto p : {&a, &b}) { n += Wrap<decltype(p)>::val; }
  template for (auto x : {1, ns::A{2}}) {
    if constexpr (HasV<decltype(x)>) { n += x.v; }
    n += helper(x);
  }
  return n;
}
int ex_fwd(int);
int ex_fwd(int t) {
  int n = t;
  template for (auto x : {1, 2}) { n += x; }
  template for (auto x : {}) { n += x; }
  return n;
}
template <class T> int ex_spec(T);
template <> int ex_spec<int>(int t) {
  int n = t;
  template for (auto x : {1, ns::A{2}}) { n += x; }
  return n;
}
int use = ex_hetero() + ex_destruct() + ex_iter() + ex_t(ns::A{1}) + ex_nested()
        + ex_nested_t(ns::A{1}) + ex_lambdas() + ex_with_templates() + ex_fwd(1) + ex_spec(1);
";
    let (ast, sm, dump) = check_parity("wp4313_full.cpp", full);
    let t = &ast.written_refs;
    let entry_on = |line: u32, role: RefRole, spelling: &str| {
        t.iter()
            .find(|(_, r)| {
                r.role == role
                    && r.flags & REF_DEPENDENT != 0
                    && line_col(&sm, r.range.lo).0 == line
                    && sm.span_text(r.range) == Some(spelling)
            })
            .unwrap_or_else(|| panic!("no dependent {role:?} '{spelling}' on line {line}\n{dump}"))
            .0
    };
    let entity_lines = |id| {
        let mut v: Vec<Option<u32>> = t
            .specs_of(id)
            .map(|(_, s)| s.entity.map(|e| line_col(&sm, ast.decls.get(e).loc()).0))
            .collect();
        v.sort_unstable();
        v
    };
    let spec_lines = |id| {
        let mut v: Vec<u32> =
            t.specs_of(id).map(|(_, s)| line_col(&sm, ast.decls.get(s.spec).loc()).0).collect();
        v.sort_unstable();
        v.dedup();
        v
    };

    // ex_hetero (line 15): heterogeneous += (builtin + operator+=), f (int + A),
    // dependent type T (A::T + B::T), member v/m, ADL adl_g.
    let hetero_op = entry_on(18, RefRole::Operator, "+=");
    assert_eq!(entity_lines(hetero_op), vec![None, Some(4)], "hetero +=\n{dump}");
    assert_eq!(spec_lines(hetero_op), vec![15], "hetero += spec\n{dump}");
    let hetero_f = entry_on(19, RefRole::Expr, "f");
    assert_eq!(entity_lines(hetero_f), vec![Some(5), Some(6)], "hetero f\n{dump}");
    assert_eq!(spec_lines(hetero_f), vec![15], "hetero f spec\n{dump}");
    let hetero_ty = entry_on(22, RefRole::Type, "T");
    assert_eq!(entity_lines(hetero_ty), vec![Some(2), Some(3)], "hetero T\n{dump}");
    assert_eq!(spec_lines(hetero_ty), vec![15], "hetero T spec\n{dump}");
    let hetero_v = entry_on(22, RefRole::Member, "v");
    assert_eq!(entity_lines(hetero_v), vec![Some(2), Some(3)], "hetero v\n{dump}");
    let hetero_m = entry_on(23, RefRole::Member, "m");
    assert_eq!(entity_lines(hetero_m), vec![Some(2), Some(3)], "hetero m\n{dump}");
    let hetero_adl = entry_on(23, RefRole::Expr, "adl_g");
    assert_eq!(entity_lines(hetero_adl), vec![Some(7), Some(8)], "hetero adl_g\n{dump}");

    // ex_destruct (line 27) & ex_iter (line 36).
    let dest_op = entry_on(31, RefRole::Operator, "+=");
    assert_eq!(entity_lines(dest_op), vec![None, Some(4)], "destruct +=\n{dump}");
    assert_eq!(spec_lines(dest_op), vec![27], "destruct += spec\n{dump}");
    let iter_op = entry_on(39, RefRole::Operator, "+=");
    assert_eq!(entity_lines(iter_op), vec![None], "iter +=\n{dump}");
    assert_eq!(spec_lines(iter_op), vec![36], "iter += spec\n{dump}");

    // ex_t<ns::A> (line 43).
    let tpl_op = entry_on(46, RefRole::Operator, "+=");
    assert_eq!(entity_lines(tpl_op), vec![None, Some(4)], "ex_t +=\n{dump}");
    assert_eq!(spec_lines(tpl_op), vec![43], "ex_t += spec\n{dump}");

    // ex_nested (line 51) & ex_nested_t (line 61): all 4 combine overloads.
    let nested_c = entry_on(55, RefRole::Expr, "combine");
    assert_eq!(entity_lines(nested_c), vec![Some(9), Some(10), Some(11), Some(12)], "{dump}");
    assert_eq!(spec_lines(nested_c), vec![51], "ex_nested spec\n{dump}");
    let nested_t_c = entry_on(65, RefRole::Expr, "combine");
    assert_eq!(entity_lines(nested_t_c), vec![Some(9), Some(10), Some(11), Some(12)], "{dump}");
    assert_eq!(spec_lines(nested_t_c), vec![61], "ex_nested_t spec\n{dump}");

    // ex_lambdas (line 70): generic lambda (line 71), inner non-generic (line 80 -> spec 70),
    // inner generic (line 81 -> spec 81), outer non-generic (line 84 -> spec 84).
    let gen_lam_c = entry_on(74, RefRole::Expr, "combine");
    assert_eq!(entity_lines(gen_lam_c), vec![Some(9), Some(10), Some(11), Some(12)], "{dump}");
    assert_eq!(spec_lines(gen_lam_c), vec![71], "generic lambda spec\n{dump}");
    let inner_ng_f = entry_on(80, RefRole::Expr, "f");
    assert_eq!(entity_lines(inner_ng_f), vec![Some(5), Some(6)], "{dump}");
    assert_eq!(spec_lines(inner_ng_f), vec![70], "inner non-generic lambda spec\n{dump}");
    let inner_gen_c = entry_on(81, RefRole::Expr, "combine");
    assert_eq!(entity_lines(inner_gen_c), vec![Some(9), Some(10), Some(11), Some(12)], "{dump}");
    assert_eq!(spec_lines(inner_gen_c), vec![81], "inner generic lambda spec\n{dump}");
    let outer_ng_op = entry_on(86, RefRole::Operator, "+=");
    assert_eq!(entity_lines(outer_ng_op), vec![None, Some(4)], "{dump}");
    assert_eq!(spec_lines(outer_ng_op), vec![84], "outer non-generic lambda spec\n{dump}");

    // Nested templates / concepts / partial specializations inside ex_with_templates (line 95)
    // keep their own keys and are never hijacked by ex_with_templates.
    let wrap_t = entry_on(92, RefRole::Type, "T");
    assert_eq!(spec_lines(wrap_t), vec![92], "Wrap<T*>::val keeps its own spec\n{dump}");
    let hasv_v = entry_on(93, RefRole::Member, "v");
    assert_eq!(spec_lines(hasv_v), vec![93], "HasV keeps its own spec\n{dump}");
    let helper_f = entry_on(94, RefRole::Expr, "f");
    assert_eq!(spec_lines(helper_f), vec![94], "helper<T> keeps its own spec\n{dump}");
    let partial_keys: Vec<_> =
        t.subst_keys().filter(|(_, k)| k.kind == SubstKind::PartialMatch).collect();
    assert_eq!(partial_keys.len(), 2, "Wrap<A*> and Wrap<B*> PartialMatch keys\n{dump}");

    // Forward-declared ex_fwd (def line 107), empty expansion (line 110), explicit spec (line 114).
    let fwd_op = entry_on(109, RefRole::Operator, "+=");
    assert_eq!(spec_lines(fwd_op), vec![107], "forward-decl def spec\n{dump}");
    let empty_op = entry_on(110, RefRole::Operator, "+=");
    assert_eq!(t.specs_of(empty_op).count(), 0, "empty expansion has 0 spec rows\n{dump}");
    let expl_op = entry_on(116, RefRole::Operator, "+=");
    assert_eq!(entity_lines(expl_op), vec![None, Some(4)], "explicit spec +=\n{dump}");
    assert_eq!(spec_lines(expl_op), vec![114], "explicit spec key\n{dump}");
}

/// WP-4387: empty pack expansions skipping invalid non-pack operands in both
/// operand orders (function types, `decltype`, binary operators, NTTP packs,
/// `I<T::k>`, `I<sizeof(Ts)>`, folds) mark all skipped dependent written refs
/// as `NotReached` so every committed `PartialMatch` key has `unaccounted == 0`
/// and identical `specs()` with keys on and keys off.
#[test]
fn empty_pack_skips_non_pack_written_refs_accounted() {
    let src = "\
template <class...> struct L {};
template <class...> using void_t = void;
template <class, class> struct F2 {};
template <class, class, class> struct F3 {};
template <auto> struct I {};
template <int...> struct IL {};
template <class T> T declval();

template <class T, class Q, class = void> struct PA { static constexpr int v = 0; };
template <class T, class... Ts>
struct PA<T, L<Ts...>, void_t<void(typename T::X, Ts)...>> { static constexpr int v = 1; };

template <class T, class Q, class = void> struct PB { static constexpr int v = 0; };
template <class T, class... Ts>
struct PB<T, L<Ts...>, void_t<void(Ts, typename T::X)...>> { static constexpr int v = 1; };

template <class T, class Q, class = void> struct PExprA { static constexpr int v = 0; };
template <class T, class... Ts>
struct PExprA<T, L<Ts...>, void_t<decltype(declval<typename T::X>() + declval<Ts>())...>> {
  static constexpr int v = 1;
};

template <class T, class Q, class = void> struct PExprB { static constexpr int v = 0; };
template <class T, class... Ts>
struct PExprB<T, L<Ts...>, void_t<decltype(declval<Ts>() + declval<typename T::X>())...>> {
  static constexpr int v = 1;
};

template <class T, class Q, class = void> struct PNttp { static constexpr int v = 0; };
template <class T, int... Ns>
struct PNttp<T, IL<Ns...>, void_t<F2<typename T::X, I<Ns>>...>> { static constexpr int v = 1; };

template <class T, class Q, class = void> struct PK { static constexpr int v = 0; };
template <class T, class... Ts>
struct PK<T, L<Ts...>, void_t<F3<I<T::k>, Ts, int>...>> { static constexpr int v = 1; };

template <class T, class Q, bool = true> struct PFold { static constexpr int v = 0; };
template <class T, class... Ts>
struct PFold<T, L<Ts...>, (... && (sizeof(F2<typename T::X, Ts>) > 0))> {
  static constexpr int v = 1;
};

static_assert(PA<int, L<>>::v == 1);
static_assert(PB<int, L<>>::v == 1);
static_assert(PExprA<int, L<>>::v == 1);
static_assert(PExprB<int, L<>>::v == 1);
static_assert(PNttp<int, IL<>>::v == 1);
static_assert(PK<int, L<>>::v == 1);
static_assert(PFold<int, L<>>::v == 1);
";
    let (ast_on, _, dump_on) = parse_written_refs_keys_parity("wp4387_empty_pack.cpp", src);
    let keys: Vec<_> = ast_on.written_refs.subst_keys().collect();
    assert_eq!(keys.len(), 7, "expected 7 PartialMatch keys\n{dump_on}");
    for (kid, k) in &keys {
        assert_eq!(
            k.unaccounted(),
            Some(0),
            "key {kid:?} had unaccounted={:?}\n{dump_on}",
            k.unaccounted()
        );
    }
}

/// WP-4390: a variable declared `extern` twice in the same block chains into
/// one redeclaration group together with any later namespace/file-scope
/// declaration, producing `RefRole::Redecl` rows for both the second block
/// declaration and the file-scope declaration in both C++ and C modes, with
/// identical written-refs dumps whether substitution keys are on or off.
#[test]
fn local_extern_var_same_block_chain_and_written_refs() {
    use kiln_ast::decl::DeclKind;
    use kiln_lex::{CStd, Std};

    let cases: [(&str, Option<CStd>, &str); 2] = [
        (
            "wp4390_cxx.cpp",
            None,
            "void h() {\n  extern int bx;\n  extern int bx;\n  (void)bx;\n}\nint bx;\n",
        ),
        (
            "wp4390_c.c",
            Some(CStd::C17),
            "void h(void) {\n  extern int bx;\n  extern int bx;\n  (void)bx;\n}\nint bx;\n",
        ),
    ];

    for (name, c, src) in cases {
        let mut dumps = Vec::new();
        for keys in [false, true] {
            let sm = SourceManager::new();
            let file = sm.add_virtual(name, src.to_owned()).expect("location space");
            let interner = Arc::new(Interner::new());
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
            let opts = ParseOptions {
                std: Std::Cxx20,
                c,
                written_refs: true,
                written_ref_keys: keys,
                ..ParseOptions::default()
            };
            let target = Target::for_arch(Arch::X86_64);
            let tu =
                parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
            assert_eq!(engine.error_count(), 0, "{name} keys={keys}: unexpected errors");
            drop(engine);

            let ast = &tu.ast;
            let dump = ast.written_refs.dump(ast, &sm, Some(file));
            let bx_sym = interner.intern("bx");
            let mut vars: Vec<_> = (1..ast.decls.next_id().index())
                .map(kiln_ast::DeclId::new)
                .filter(|&d| {
                    let n = ast.decls.get(d);
                    n.kind() == DeclKind::Var && n.name().as_ident() == Some(bx_sym)
                })
                .collect();
            vars.sort_by_key(|&d| line_col(&sm, ast.decls.get(d).loc()));
            assert_eq!(vars.len(), 3, "{name} keys={keys}: expected 3 bx decls\n{dump}");
            let (v1, v2, v3) = (vars[0], vars[1], vars[2]);
            assert_eq!(ast.prev(v1), None, "{name} keys={keys}: v1 is first");
            assert_eq!(ast.prev(v2), Some(v1), "{name} keys={keys}: v2 chains to v1");
            assert_eq!(ast.prev(v3), Some(v2), "{name} keys={keys}: v3 chains to v2");
            assert_eq!(ast.first(v1), v1);
            assert_eq!(ast.first(v2), v1);
            assert_eq!(ast.first(v3), v1);

            let redecls: Vec<_> =
                ast.written_refs.iter().filter(|(_, r)| r.role == RefRole::Redecl).collect();
            assert_eq!(redecls.len(), 2, "{name} keys={keys}: expected 2 redecl rows\n{dump}");
            assert_eq!(redecls[0].1.entity, Some(v1), "{name} keys={keys}: v2 redecl -> v1");
            assert_eq!(ast.written_refs.declared(redecls[0].0), Some(v2));
            assert_eq!(line_col(&sm, redecls[0].1.range.lo), (3, 14));
            assert_eq!(redecls[1].1.entity, Some(v1), "{name} keys={keys}: v3 redecl -> v1");
            assert_eq!(ast.written_refs.declared(redecls[1].0), Some(v3));
            assert_eq!(line_col(&sm, redecls[1].1.range.lo), (6, 5));

            let exprs: Vec<_> =
                ast.written_refs.iter().filter(|(_, r)| r.role == RefRole::Expr).collect();
            assert_eq!(exprs.len(), 1, "{name} keys={keys}: expected 1 expr row\n{dump}");
            let expr_target = exprs[0].1.entity.expect("bx expr target");
            assert_eq!(ast.first(expr_target), v1, "{name} keys={keys}: expr chains to v1");

            dumps.push(dump);
        }
        assert_eq!(dumps[0], dumps[1], "{name}: dump differed between keys off and keys on");
    }
}

/// WP-4668: explicit destructor calls record `ExprArena::dtor_written_type`
/// (gated by `has_written_exprs || records_written_refs`) and a companion
/// `RefRole::Type` written-reference entry with alias/typedef entity,
/// using-shadow `found`, qualifier/routes, `tilde`, and matching lookup mark.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "end-to-end gate + written-refs checks for all dtor forms"
)]
fn destructor_written_types_and_gate() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;
    use kiln_ast::types::TypeView;
    use kiln_ast::written_refs::{REF_MEMBER, RefLookup};
    use kiln_lex::Std;

    const SRC: &str = "\
struct Impl {
  using self_type = Impl;
  ~Impl() {}
};
template <typename T>
struct Expected {
  using error_type = Impl;
  Impl *get();
  ~Expected() { get()->~error_type(); }
};
namespace detail {
struct Box { ~Box() {} };
using BoxAlias = Box;
using ShadowAlias = Box;
using IntAlias = int;
template <int N> struct X { ~X() {} };
template <int N> using XAlias = X<N>;
template <class T> struct Wrap { ~Wrap() {} };
template <class T> using WrapAlias = Wrap<T>;
} // namespace detail
using detail::IntAlias;
using detail::ShadowAlias;
constexpr int four() { return 4; }
struct SelfDtor {
  ~SelfDtor() {}
  void kill() { SelfDtor::~SelfDtor(); }
};
template <typename T> void dep_param(T *p) { p->~T(); }
void run(Impl *ip, detail::Box *bp, detail::X<4> *xp, detail::Wrap<int> *wp, int *ip2, Expected<int> *ep) {
  using namespace detail;
  Impl iv;
  ip->~Impl();
  ip->~self_type();
  bp->~BoxAlias();
  xp->~X<four()>();
  xp->~XAlias<4>();
  wp->~WrapAlias<int>();
  iv.~decltype(iv)();
  ip2->~IntAlias();
  dep_param(ip);
  dep_param(ip2);
  ep->~Expected();
}
void shadows(detail::Box *bp, int *ip2) {
  bp->~ShadowAlias();
  ip2->~IntAlias();
}
";

    let parse = |written_refs: bool| {
        let sm = SourceManager::new();
        let file = sm.add_virtual("dtor.cpp", SRC.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions {
            std: Std::Cxx20,
            written_refs,
            written_ref_marks: written_refs,
            ..ParseOptions::default()
        };
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0);
        drop(engine);
        (tu, sm, interner, file)
    };

    // Flags OFF: `ColdExprData::dtor_written_type` only stores types with
    // written expressions (`~X<four()>()`, `~decltype(iv)()`), while
    // `CXXPseudoDestructorExpr` returns its resolved destroyed type via the
    // accessor without cold storage.
    let (tu_off, sm_off, _, _) = parse(false);
    let ast_off = &tu_off.ast;
    let dtor_member_exprs =
        |ast: &kiln_ast::Ast, sm: &SourceManager| -> Vec<(u32, kiln_ast::ExprId)> {
            let mut out = Vec::new();
            for i in 1..=ast.exprs.len() {
                let e = kiln_ast::ExprId::new(i as u32);
                let n = ast.exprs.get(e);
                if n.kind() == ExprKind::MemberExpr
                    && ast.decls.get(ast.exprs.decl(e)).kind() == DeclKind::CXXDestructor
                {
                    out.push((line_col(sm, n.loc()).0, e));
                }
            }
            out
        };
    let off_members = dtor_member_exprs(ast_off, &sm_off);
    let off_at = |line: u32| -> Vec<Option<kiln_ast::QualType>> {
        off_members
            .iter()
            .filter(|&&(l, _)| l == line)
            .map(|&(_, e)| ast_off.exprs.dtor_written_type(e))
            .collect()
    };
    // `get()->~error_type()` (line 9): pattern + Expected<int> instantiation are both None with flags off.
    assert_eq!(off_at(9), vec![None, None], "flags-off Expected::~Expected has no cold dtor type");
    // `ip->~Impl()` (line 32), `bp->~BoxAlias()` (line 34), `wp->~WrapAlias<int>()` (line 37): None with flags off.
    assert_eq!(off_at(32), vec![None]);
    assert_eq!(off_at(34), vec![None]);
    assert_eq!(off_at(37), vec![None]);
    // `xp->~X<four()>()` (line 35), `xp->~XAlias<4>()` (line 36, NTTP literal), and `iv.~decltype(iv)()` (line 38): Some with flags off.
    assert!(off_at(35).iter().all(Option::is_some), "written-expr template-id stays recorded");
    assert!(off_at(36).iter().all(Option::is_some), "NTTP alias template-id stays recorded");
    assert!(off_at(38).iter().all(Option::is_some), "decltype stays recorded");
    // Pseudo-destructors (`p->~T()` line 26, `ip2->~IntAlias()` line 36): Some via accessor.
    let mut pseudo_count = 0usize;
    for i in 1..=ast_off.exprs.len() {
        let e = kiln_ast::ExprId::new(i as u32);
        if ast_off.exprs.get(e).kind() == ExprKind::CXXPseudoDestructorExpr {
            assert!(ast_off.exprs.dtor_written_type(e).is_some());
            pseudo_count += 1;
        }
    }
    assert!(pseudo_count >= 3, "expected pseudo-destructors, got {pseudo_count}");

    // Flags ON: every destructor MemberExpr has `dtor_written_type`, including
    // both the pattern and instantiated `Expected<int>::~Expected()`, and
    // `WrittenRefs` has both the tilde Member/Expr row and the companion Type row.
    let (tu_on, sm_on, _, file_on) = parse(true);
    let ast = &tu_on.ast;
    let on_members = dtor_member_exprs(ast, &sm_on);
    let expected_dtors: Vec<_> = on_members.iter().copied().filter(|&(l, _)| l == 9).collect();
    assert_eq!(expected_dtors.len(), 2, "pattern and Expected<int> instantiation");
    let mut typedef_decls = Vec::new();
    for &(_, e) in &expected_dtors {
        let qt = ast.exprs.dtor_written_type(e).expect("dtor_written_type on Expected::~Expected");
        match ast.types.view(qt.ty()) {
            TypeView::Typedef { decl, .. } => {
                assert_eq!(ast.decls.get(decl).kind(), DeclKind::TypeAlias);
                typedef_decls.push(decl);
            }
            other => panic!("expected Typedef(error_type), got {other:?}"),
        }
    }
    assert_ne!(
        typedef_decls[0], typedef_decls[1],
        "pattern and Expected<int> instantiation carry distinct error_type alias decls"
    );

    // Check `WrittenRefs` rows for `get()->~error_type()` (line 9), `SelfDtor::~SelfDtor()` (line 24),
    // `ip->~self_type()` (line 31), `bp->~BoxAlias()` (line 32), `bp->~ShadowAlias()` (line 42).
    let refs = &ast.written_refs;
    let dump = refs.dump(ast, &sm_on, Some(file_on));
    let only_at_line = |line: u32, role: RefRole| {
        let rows: Vec<_> = refs
            .iter()
            .filter(|(_, r)| line_col(&sm_on, r.range.lo).0 == line && r.role == role)
            .map(|(id, r)| (id, *r))
            .collect();
        assert_eq!(rows.len(), 1, "expected one {role:?} row on line {line}:\n{dump}");
        rows[0]
    };

    // Line 9: `get()->~error_type()` has both Member (Impl::~Impl) and Type (Expected::error_type) with matching tilde and mark.
    let (expected_mem_id, expected_mem) = only_at_line(9, RefRole::Member);
    let (expected_ty_id, expected_ty) = only_at_line(9, RefRole::Type);
    assert_eq!(ast.decls.get(expected_mem.entity.unwrap()).kind(), DeclKind::CXXDestructor);
    assert_eq!(ast.decls.get(expected_ty.entity.unwrap()).kind(), DeclKind::TypeAlias);
    assert_eq!(refs.tilde(expected_mem_id), refs.tilde(expected_ty_id));
    assert!(refs.tilde(expected_ty_id).is_some());
    assert_eq!(refs.mark_of(expected_mem_id), refs.mark_of(expected_ty_id));
    assert_eq!(expected_ty.how, RefLookup::Unqualified);

    // Line 26: `SelfDtor::~SelfDtor()` (implicit `this` qualified-id) has Expr + Type.
    let (self_dtor_expr_id, _) = only_at_line(26, RefRole::Expr);
    let (self_dtor_ty_id, self_dtor_ty) = only_at_line(26, RefRole::Type);
    assert_eq!(refs.tilde(self_dtor_expr_id), refs.tilde(self_dtor_ty_id));
    assert_eq!(self_dtor_ty.how, RefLookup::Injected);

    // Line 33: `ip->~self_type()` found in object's class (`REF_MEMBER`, `how=Member`, no udir).
    let (self_alias_id, self_alias) = only_at_line(33, RefRole::Type);
    assert_eq!(self_alias.flags & REF_MEMBER, REF_MEMBER);
    assert_eq!(self_alias.how, RefLookup::Member);
    assert!(refs.using_directive(self_alias_id).is_none());

    // Line 34: `bp->~BoxAlias()` found via `using namespace detail;`.
    let (box_alias_id, box_alias) = only_at_line(34, RefRole::Type);
    assert_eq!(box_alias.how, RefLookup::Unqualified);
    assert!(refs.using_directive(box_alias_id).is_some());
    assert!(!refs.routes(box_alias_id).is_empty());

    // Line 37: `wp->~WrapAlias<int>()` has `dtor_written_type` with flags on.
    assert!(on_members.iter().any(|&(l, e)| l == 37 && ast.exprs.dtor_written_type(e).is_some()));

    // Line 45: `bp->~ShadowAlias()` carries `found = UsingShadow`.
    let (_, shadow_alias) = only_at_line(45, RefRole::Type);
    assert!(shadow_alias.found.is_some_and(|f| ast.decls.get(f).kind() == DeclKind::UsingShadow));

    // Line 46: `ip2->~IntAlias()` (scalar pseudo-destructor) also carries `found = UsingShadow`.
    let (_, int_alias) = only_at_line(46, RefRole::Type);
    assert!(int_alias.found.is_some_and(|f| ast.decls.get(f).kind() == DeclKind::UsingShadow));
}

/// WP-4721: companion destructor `Type` rows carry an explicit typed link
/// (`WrittenRefs::dtor_primary` / `dtor_companion` / `is_dtor_companion`) to
/// their primary `Member`/`Expr` destructor row for both qualified and
/// unqualified destructor calls, while genuine pseudo-destructors carry no
/// companion link (`None`), and skipping companions leaves qualifier chains
/// non-forked.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers all qualified, unqualified, alias, and pseudo-dtor cases"
)]
fn dtor_companion_links_and_non_forked_chains() {
    use kiln_ast::written_refs::{QualLink, RefRole, WrittenRefId};

    let src = "\
namespace legacy::detail {
struct Item {
  ~Item() {}
  void self() { Item::~Item(); }
};
}
namespace legacy {
struct Wrapper {
  detail::Item member;
  void destroy() { member.detail::Item::~Item(); }
};
}
namespace fwd_ns {
class Buf;
template <class T> T as();
class Buf { public: ~Buf() {} };
void destroy_unqual() { as<Buf>().~Buf(); }
}
namespace alias_ns { using ItemAlias = legacy::detail::Item; }
using LocalAlias = legacy::detail::Item;
namespace scalar_ns { using ScalarAlias = int; }
using LocalScalar = int;
void exercise(legacy::detail::Item *p, int *ip) {
  using legacy::detail::Item;
  p->Item::~Item();
  p->~Item();
  p->LocalAlias::~LocalAlias();
  p->alias_ns::ItemAlias::~ItemAlias();
  ip->~LocalScalar();
  ip->scalar_ns::ScalarAlias::~ScalarAlias();
}
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("dtor_comp.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx17, written_refs: true, ..ParseOptions::default() };
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine.error_count(), 0);
    let ast = &tu.ast;
    let refs = &ast.written_refs;
    let line_of = |r: &kiln_ast::written_refs::WrittenRef| line_col(&sm, r.range.lo).0;
    let at_line = |line: u32, role: RefRole| -> Vec<WrittenRefId> {
        refs.iter()
            .filter(|(_, r)| line_of(r) == line && r.role == role)
            .map(|(id, _)| id)
            .collect()
    };
    let check_pair = |line: u32, primary_role: RefRole| -> (WrittenRefId, WrittenRefId) {
        let primaries = at_line(line, primary_role);
        assert_eq!(primaries.len(), 1, "line {line}: expected 1 {primary_role:?} row");
        let primary = primaries[0];
        let types: Vec<_> = at_line(line, RefRole::Type)
            .into_iter()
            .filter(|&id| refs.tilde(id).is_some())
            .collect();
        assert_eq!(types.len(), 1, "line {line}: expected 1 tilde Type companion");
        let companion = types[0];
        assert_eq!(refs.dtor_primary(companion), Some(primary), "line {line}");
        assert_eq!(refs.dtor_companion(primary), Some(companion), "line {line}");
        assert!(refs.is_dtor_companion(companion), "line {line}");
        assert!(!refs.is_dtor_companion(primary), "line {line}");
        (primary, companion)
    };

    // Line 4: `Item::~Item()` (implicit `this`, primary role `Expr`).
    check_pair(4, RefRole::Expr);
    // Line 10: `member.detail::Item::~Item()` (qualified repro).
    let (repro_mem, repro_comp) = check_pair(10, RefRole::Member);
    let repro_nns = at_line(10, RefRole::Nns);
    assert_eq!(repro_nns.len(), 2);
    assert_eq!(refs.get(repro_mem).qualifier.link(), QualLink::Entry(repro_nns[1]));
    assert_eq!(refs.get(repro_comp).qualifier.link(), QualLink::Entry(repro_nns[1]));
    // Non-forked successors of `detail` and `Item` when skipping companions.
    for (prefix, expected_succ) in [(repro_nns[0], repro_nns[1]), (repro_nns[1], repro_mem)] {
        let succs: Vec<_> = refs
            .iter()
            .filter(|&(id, r)| {
                !refs.is_dtor_companion(id) && r.qualifier.link() == QualLink::Entry(prefix)
            })
            .map(|(id, _)| id)
            .collect();
        assert_eq!(succs, vec![expected_succ]);
    }
    // Line 17: `as<Buf>().~Buf()` (unqualified forward-declared class dtor).
    let (buf_mem, buf_comp) = check_pair(17, RefRole::Member);
    assert_eq!(refs.get(buf_mem).qualifier.link(), QualLink::None);
    assert_eq!(refs.get(buf_comp).qualifier.link(), QualLink::None);
    // Line 25: plain `p->Item::~Item()`.
    check_pair(25, RefRole::Member);
    // Line 26: plain `p->~Item()`.
    check_pair(26, RefRole::Member);
    // Line 27: `p->LocalAlias::~LocalAlias()`.
    check_pair(27, RefRole::Member);
    // Line 28: `p->alias_ns::ItemAlias::~ItemAlias()` (InPrefix companion).
    let (alias_mem, alias_comp) = check_pair(28, RefRole::Member);
    let alias_nns = at_line(28, RefRole::Nns);
    assert_eq!(alias_nns.len(), 2);
    assert_eq!(refs.get(alias_mem).qualifier.link(), QualLink::Entry(alias_nns[1]));
    assert_eq!(refs.get(alias_comp).qualifier.link(), QualLink::Entry(alias_nns[0]));
    let alias_ns_succs: Vec<_> = refs
        .iter()
        .filter(|&(id, r)| {
            !refs.is_dtor_companion(id) && r.qualifier.link() == QualLink::Entry(alias_nns[0])
        })
        .map(|(id, _)| id)
        .collect();
    assert_eq!(alias_ns_succs, vec![alias_nns[1]]);

    // Lines 29 & 30: genuine scalar pseudo-destructors have NO companion link.
    for line in [29, 30] {
        assert!(at_line(line, RefRole::Member).is_empty(), "line {line}");
        let tilde_types: Vec<_> = at_line(line, RefRole::Type)
            .into_iter()
            .filter(|&id| refs.tilde(id).is_some())
            .collect();
        assert_eq!(tilde_types.len(), 1, "line {line}");
        assert_eq!(refs.dtor_primary(tilde_types[0]), None, "line {line}");
        assert!(!refs.is_dtor_companion(tilde_types[0]), "line {line}");
    }
    assert_eq!(refs.dtor_companions().len(), 7);
}

/// WP-4702: every function-prototype `ParmVar` receives an explicit canonical
/// non-`ParmVar` text-owning declaration via `WrittenRefs::prototype_param_owner`
/// (and `text_owner`), covering all prototype shapes at both compat 19 and 22,
/// and allocating nothing when `written_refs` is off.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers all 12 prototype-parameter shapes at compat 19 & 22"
)]
fn prototype_param_text_owner_all_shapes() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{RefRole, RouteKind};
    use kiln_lex::Std;

    let src = r"
namespace legacy {
struct Num {};
struct Tag {};
struct Arg {};
struct Ret {};
constexpr int operator*(Num) { return 5; }
template<class T> T value();

// 1. Default template argument with dependent operator in nested prototype.
template<class T, typename Pred = bool (*)(const decltype(*value<T>()) &)>
bool has() { return true; }

// 2. Function-template default template arg AND function-parameter default.
template<class T, class Pred = bool (*)(const T &)>
bool has_default(Pred = static_cast<bool (*)(const T &)>(nullptr)) { return true; }

struct LateHost {
  template<class T, class Pred = bool (*)(const T &)>
  bool member_has(Pred = static_cast<bool (*)(const T &)>(nullptr));
};

// 3. Alias targets (non-template and alias template).
using PlainAlias = bool (*)(const Num &);
template<class T>
using PredAlias = bool (*)(const decltype(*value<T>()) &);

// 4. Template-parameter types (function template and class template).
template<class T, bool (*P)(const decltype(*value<T>()) &)>
void tmpl_param_fn() {}
template<void (*P)(const Num &)>
struct TmplParamStruct {};

// 5. Callback field in a class template.
template<class R, class... Params>
struct FnRef {
  R (*callback)(long, Params...);
};

// 6. Nested callback types inside function parameters (named, unnamed, block-scope).
template<class T>
void sort_named(T *, T *, int (*cmp)(const T *, const T *));
template<class T>
void sort_unnamed(T *, T *, int (*)(const T *, const T *));
void outer_block() {
  void local_sort(int (*cmp)(const Num *, const Num *));
}

// 7. Class-template partial-specialization patterns.
template<class T>
struct Traits;
template<class R, class... A>
struct Traits<R (*)(A...)> {};
template<class T, class Sig>
struct OpTraits;
template<class T, class R>
struct OpTraits<T, R (*)(const decltype(*value<T>()) &)> {};

// 8. Doubly-nested prototypes (void (*(*)(Num))(Tag)) in alias & field.
using DoubleAlias = void (*(*)(const Num &))(const Tag &);
struct DoubleHost {
  void (*(*double_field)(const Num &))(const Tag &);
};

// 9-12. Function type nested as a template argument: Fn<R(Arg&)>.
template<class Sig>
struct Fn {};
struct Holder {
  Fn<Ret(Arg &)> member_handler;
  Fn<void(Fn<int(Arg &)>)> nested_member_handler;
};
Fn<Ret(Arg &)> ns_handler;
Fn<void(Fn<int(Arg &)>)> nested_ns_handler;
void param_handler_named(Fn<Ret(Arg &)> handler);
void param_handler_unnamed(Fn<Ret(Arg &)>);
void param_nested_handler(Fn<void(Fn<int(Arg &)>)> handler);

// 13. Non-template class head attributes (alignas after class-key and GNU aligned before).
struct alignas(sizeof(void (*)(Num))) AL {};
struct __attribute__((aligned(sizeof(void (*)(Num))))) AL2 {};

// 14. Explicit function instantiation (declares nothing -> prototype params unowned).
template<class F>
void hi(F) {}
template void hi<void (*)(Tag)>(void (*)(Tag));
struct ExplHost {
  template<class F>
  void member_hi(F) {}
};
template void ExplHost::member_hi<void (*)(Tag)>(void (*)(Tag));
} // namespace legacy
";

    for clang_compat in [19, 22] {
        // Flags-off check: zero prototype-owner entries and no written_refs mem_row.
        {
            let sm = SourceManager::new();
            let file = sm.add_virtual("wp4702_off.cpp", src.to_owned()).expect("file");
            let interner = Arc::new(Interner::new());
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let opts = ParseOptions {
                std: Std::Cxx20,
                clang_compat,
                written_refs: false,
                ..ParseOptions::default()
            };
            let tu = parse_tu(
                &sm,
                &interner,
                file,
                &engine,
                Target::for_arch(Arch::X86_64),
                &opts,
                ConstexprLimits::default(),
            );
            assert_eq!(engine.error_count(), 0, "compat={clang_compat} off: unexpected errors");
            assert!(tu.ast.written_refs.prototype_param_owners().is_empty());
            assert!(tu.ast.written_refs.mem_row().is_none());
        }

        let sm = SourceManager::new();
        let file = sm.add_virtual("wp4702_shapes.cpp", src.to_owned()).expect("file");
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions {
            std: Std::Cxx20,
            clang_compat,
            written_refs: true,
            ..ParseOptions::default()
        };
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "compat={clang_compat}: unexpected errors");
        let ast = &tu.ast;
        let refs = &ast.written_refs;
        let dump = refs.dump(ast, &sm, Some(file));

        // Global invariants on the entire table.
        let pairs = refs.prototype_param_owners();
        assert!(!pairs.is_empty(), "compat={clang_compat}: expected prototype param owners");
        assert!(
            pairs.windows(2).all(|w| w[0].0 < w[1].0),
            "compat={clang_compat}: prototype_param_owners not strictly sorted"
        );
        for &(param, owner) in pairs {
            assert_eq!(
                ast.decls.get(param).kind(),
                DeclKind::ParmVar,
                "compat={clang_compat}: key {param:?} is not ParmVar"
            );
            assert!(
                kiln_ast::written_refs::WrittenRefs::is_valid_prototype_param_owner_kind(
                    ast.decls.get(owner).kind()
                ),
                "compat={clang_compat}: prototype param {param:?} pointed to invalid owner {owner:?} ({:?})",
                ast.decls.get(owner).kind()
            );
            assert_eq!(refs.prototype_param_owner(param), Some(owner));
            assert_eq!(refs.text_owner(param), owner);
        }

        let find_decl = |name: &str, kind: DeclKind| -> kiln_ast::DeclId {
            let sym = interner.intern(name);
            ast.decls
                .ids()
                .find(|&d| {
                    let n = ast.decls.get(d);
                    n.kind() == kind && n.name().as_ident() == Some(sym)
                })
                .unwrap_or_else(|| panic!("compat={clang_compat}: missing {kind:?} '{name}'"))
        };
        let find_partial = |template_name: &str| -> kiln_ast::DeclId {
            let tmpl = find_decl(template_name, DeclKind::ClassTemplate);
            let &idx = ast.templates.partials_of(tmpl).first().unwrap_or_else(|| {
                panic!("compat={clang_compat}: missing partial spec '{template_name}'")
            });
            ast.templates.partial(idx).expect("partial info").partial
        };

        // Helper: collect text owners of all rows matching `role` and `text` on lines matching `needle`.
        let owners_on_line = |line_needle: &str,
                              role: RefRole,
                              text: &str|
         -> Vec<kiln_ast::DeclId> {
            let line_no =
                src.lines().enumerate().find(|(_, l)| l.contains(line_needle)).map_or_else(
                    || panic!("missing source line containing '{line_needle}'"),
                    |(i, _)| i as u32 + 1,
                );
            let mut out = Vec::new();
            for (_, r) in refs.iter() {
                if r.role == role
                    && line_col(&sm, r.range.lo).0 == line_no
                    && sm.span_text(r.range) == Some(text)
                {
                    let enc = r.enclosing.expect("row has enclosing");
                    assert_eq!(
                        ast.decls.get(enc).kind(),
                        DeclKind::ParmVar,
                        "compat={clang_compat}: expected prototype ParmVar enclosing on '{line_needle}' for '{text}'\n{dump}"
                    );
                    let owner = refs.prototype_param_owner(enc).unwrap_or_else(|| {
                        panic!(
                            "compat={clang_compat}: missing prototype_param_owner on '{line_needle}' for '{text}' ({enc:?})\n{dump}"
                        )
                    });
                    assert_eq!(refs.text_owner(enc), owner);
                    out.push(owner);
                }
            }
            assert!(
                !out.is_empty(),
                "compat={clang_compat}: no {role:?} '{text}' row found on '{line_needle}'\n{dump}"
            );
            out
        };

        // 1. Exact repro: `has()` default template arg dependent `*` operator.
        let legacy_ns = find_decl("legacy", DeclKind::Namespace);
        let has_fn = find_decl("has", DeclKind::Function);
        let has_line = src
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains("typename Pred = bool (*)(const decltype(*value<T>()) &)"))
            .map(|(i, _)| i as u32 + 1)
            .unwrap();
        let (op_id, op_row) = refs
            .iter()
            .find(|(_, r)| {
                r.role == RefRole::Operator
                    && line_col(&sm, r.range.lo).0 == has_line
                    && sm.span_text(r.range) == Some("*")
            })
            .unwrap_or_else(|| panic!("compat={clang_compat}: missing '*' row in has()\n{dump}"));
        let op_star = ast
            .decls
            .ids()
            .find(|&d| {
                let n = ast.decls.get(d);
                n.kind() == DeclKind::Function
                    && n.name().as_operator() == Some(kiln_ast::names::OverloadedOperator::Star)
            })
            .expect("legacy::operator*");
        let (_, op_route_set) = refs
            .pattern_ord_routes_iter()
            .find(|&((id, cand), _)| id == op_id && cand == ast.first(op_star))
            .unwrap_or_else(|| {
                panic!("compat={clang_compat}: missing pattern ordinary route for '*'\n{dump}")
            });
        assert_eq!(
            refs.route_state_of(Some(op_route_set)),
            kiln_ast::written_refs::RouteState::Complete,
            "compat={clang_compat}: '*' route set must be complete"
        );
        assert!(
            refs.routes_of(op_route_set)
                .iter()
                .any(|rt| matches!(rt.kind, RouteKind::Ordinary { .. })),
            "compat={clang_compat}: '*' must carry an Ordinary route"
        );
        let op_enc = op_row.enclosing.expect("'*' has enclosing");
        assert_eq!(ast.decls.get(op_enc).kind(), DeclKind::ParmVar);
        assert_eq!(ast.decls.get(op_enc).ctx(), Some(legacy_ns));
        assert_eq!(refs.prototype_param_owner(op_enc), Some(has_fn));
        assert_eq!(refs.text_owner(op_enc), has_fn);

        // 2. Function-template default template arg AND function-parameter default (inline + late).
        let has_default_fn = find_decl("has_default", DeclKind::Function);
        assert_eq!(
            owners_on_line(
                "template<class T, class Pred = bool (*)(const T &)>",
                RefRole::Type,
                "T"
            ),
            vec![has_default_fn]
        );
        assert_eq!(
            owners_on_line("bool has_default(Pred =", RefRole::Type, "T"),
            vec![has_default_fn]
        );
        let member_has_fn = find_decl("member_has", DeclKind::CXXMethod);
        assert_eq!(
            owners_on_line("bool member_has(Pred =", RefRole::Type, "T"),
            vec![member_has_fn]
        );

        // 3. Alias targets (non-template and template).
        let plain_alias = find_decl("PlainAlias", DeclKind::TypeAlias);
        assert_eq!(owners_on_line("using PlainAlias =", RefRole::Type, "Num"), vec![plain_alias]);
        let pred_alias = find_decl("PredAlias", DeclKind::TypeAlias);
        assert_eq!(owners_on_line("using PredAlias =", RefRole::Operator, "*"), vec![pred_alias]);

        // 4. Template-parameter types (function template and class template).
        let tmpl_param_fn = find_decl("tmpl_param_fn", DeclKind::Function);
        assert_eq!(
            owners_on_line("template<class T, bool (*P)(", RefRole::Operator, "*"),
            vec![tmpl_param_fn]
        );
        let tmpl_param_struct = find_decl("TmplParamStruct", DeclKind::CXXRecord);
        assert_eq!(
            owners_on_line("template<void (*P)(const Num &)>", RefRole::Type, "Num"),
            vec![tmpl_param_struct]
        );

        // 5. Callback field in a class template.
        let callback_field = find_decl("callback", DeclKind::Field);
        assert_eq!(
            owners_on_line("R (*callback)(long, Params...);", RefRole::Type, "Params"),
            vec![callback_field]
        );
        // Both prototype params (`long` and `Params...`) must point to `callback_field`.
        let cb_proto_count = pairs.iter().filter(|&&(_, o)| o == callback_field).count();
        assert_eq!(cb_proto_count, 2, "compat={clang_compat}: expected 2 proto params on callback");

        // 6. Nested callback types inside function parameters (named, unnamed, block-scope).
        let sort_named_fn = find_decl("sort_named", DeclKind::Function);
        let sort_named_line = src
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains("void sort_named("))
            .map(|(i, _)| i as u32 + 1)
            .unwrap();
        let sort_named_t_rows: Vec<_> = refs
            .iter()
            .filter(|(_, r)| {
                r.role == RefRole::Type
                    && line_col(&sm, r.range.lo).0 == sort_named_line
                    && sm.span_text(r.range) == Some("T")
            })
            .collect();
        assert_eq!(sort_named_t_rows.len(), 4, "compat={clang_compat}: 2 real + 2 proto T rows");
        // First two `T *` are real parameters of `sort_named` (ctx == sort_named, no proto link).
        for (_, r) in &sort_named_t_rows[..2] {
            let enc = r.enclosing.unwrap();
            assert_eq!(ast.decls.get(enc).kind(), DeclKind::ParmVar);
            assert_eq!(ast.decls.get(enc).ctx(), Some(sort_named_fn));
            assert_eq!(refs.prototype_param_owner(enc), None);
        }
        // Last two `const T *` are prototype parameters inside `cmp` (linked to `sort_named`).
        for (_, r) in &sort_named_t_rows[2..] {
            let enc = r.enclosing.unwrap();
            assert_eq!(ast.decls.get(enc).kind(), DeclKind::ParmVar);
            assert_eq!(ast.decls.get(enc).ctx(), Some(legacy_ns));
            assert_eq!(refs.prototype_param_owner(enc), Some(sort_named_fn));
        }
        // Real outer parameter `cmp` is NOT a prototype param; its ctx is `sort_named`.
        let cmp_param = ast
            .decls
            .ids()
            .find(|&d| {
                let n = ast.decls.get(d);
                n.kind() == DeclKind::ParmVar
                    && n.name().as_ident() == Some(interner.intern("cmp"))
                    && n.ctx() == Some(sort_named_fn)
            })
            .expect("cmp param of sort_named");
        assert_eq!(refs.prototype_param_owner(cmp_param), None);

        let sort_unnamed_fn = find_decl("sort_unnamed", DeclKind::Function);
        assert_eq!(
            pairs.iter().filter(|&&(_, o)| o == sort_unnamed_fn).count(),
            2,
            "compat={clang_compat}: expected 2 proto params on sort_unnamed"
        );
        let local_sort_fn = find_decl("local_sort", DeclKind::Function);
        assert_eq!(
            owners_on_line("void local_sort(", RefRole::Type, "Num"),
            vec![local_sort_fn, local_sort_fn]
        );

        // 7. Class-template partial-specialization patterns.
        let traits_partial = find_partial("Traits");
        assert_eq!(
            owners_on_line("struct Traits<R (*)(A...)>", RefRole::Type, "A"),
            vec![traits_partial]
        );
        let op_traits_partial = find_partial("OpTraits");
        assert_eq!(
            owners_on_line("struct OpTraits<T, R (*)(", RefRole::Operator, "*"),
            vec![op_traits_partial]
        );

        // 8. Doubly-nested prototypes (`void (*(*)(Num))(Tag)`).
        let double_alias = find_decl("DoubleAlias", DeclKind::TypeAlias);
        assert_eq!(owners_on_line("using DoubleAlias =", RefRole::Type, "Num"), vec![double_alias]);
        assert_eq!(owners_on_line("using DoubleAlias =", RefRole::Type, "Tag"), vec![double_alias]);
        let double_field = find_decl("double_field", DeclKind::Field);
        assert_eq!(
            owners_on_line("void (*(*double_field)", RefRole::Type, "Num"),
            vec![double_field]
        );
        assert_eq!(
            owners_on_line("void (*(*double_field)", RefRole::Type, "Tag"),
            vec![double_field]
        );

        // 9-12. Function type nested as a template argument (`Fn<R(Arg&)>` + nested `Fn<void(Fn<int(Arg&)>)>`).
        let member_handler = find_decl("member_handler", DeclKind::Field);
        assert_eq!(
            owners_on_line("Fn<Ret(Arg &)> member_handler;", RefRole::Type, "Arg"),
            vec![member_handler]
        );
        let nested_member_handler = find_decl("nested_member_handler", DeclKind::Field);
        assert_eq!(
            owners_on_line("Fn<void(Fn<int(Arg &)>)> nested_member_handler;", RefRole::Type, "Arg"),
            vec![nested_member_handler]
        );
        assert_eq!(
            pairs.iter().filter(|&&(_, o)| o == nested_member_handler).count(),
            2,
            "compat={clang_compat}: expected 2 proto params (outer + inner) on nested_member_handler"
        );
        let ns_handler = find_decl("ns_handler", DeclKind::Var);
        assert_eq!(
            owners_on_line("Fn<Ret(Arg &)> ns_handler;", RefRole::Type, "Arg"),
            vec![ns_handler]
        );
        let nested_ns_handler = find_decl("nested_ns_handler", DeclKind::Var);
        assert_eq!(
            owners_on_line("Fn<void(Fn<int(Arg &)>)> nested_ns_handler;", RefRole::Type, "Arg"),
            vec![nested_ns_handler]
        );
        assert_eq!(
            pairs.iter().filter(|&&(_, o)| o == nested_ns_handler).count(),
            2,
            "compat={clang_compat}: expected 2 proto params (outer + inner) on nested_ns_handler"
        );
        let param_handler_named = find_decl("param_handler_named", DeclKind::Function);
        assert_eq!(
            owners_on_line("void param_handler_named(", RefRole::Type, "Arg"),
            vec![param_handler_named]
        );
        let param_handler_unnamed = find_decl("param_handler_unnamed", DeclKind::Function);
        assert_eq!(
            owners_on_line("void param_handler_unnamed(", RefRole::Type, "Arg"),
            vec![param_handler_unnamed]
        );
        let param_nested_handler = find_decl("param_nested_handler", DeclKind::Function);
        assert_eq!(
            owners_on_line("void param_nested_handler(", RefRole::Type, "Arg"),
            vec![param_nested_handler]
        );
        assert_eq!(
            pairs.iter().filter(|&&(_, o)| o == param_nested_handler).count(),
            2,
            "compat={clang_compat}: expected 2 proto params (outer + inner) on param_nested_handler"
        );

        // 13. Non-template class head attributes claim their prototype params for the class.
        let al_cls = find_decl("AL", DeclKind::CXXRecord);
        assert_eq!(
            owners_on_line("struct alignas(sizeof(void (*)(Num))) AL {};", RefRole::Type, "Num"),
            vec![al_cls]
        );
        let gnu_aligned_cls = find_decl("AL2", DeclKind::CXXRecord);
        assert_eq!(
            owners_on_line(
                "struct __attribute__((aligned(sizeof(void (*)(Num))))) AL2 {};",
                RefRole::Type,
                "Num"
            ),
            vec![gnu_aligned_cls]
        );

        // 14. Explicit function instantiations (namespace-scope and out-of-line member)
        // declare nothing: their prototype parameters stay unowned (`None`), never
        // publishing a Namespace, TranslationUnit, or qualifier CXXRecord as owner.
        for line_needle in [
            "template void hi<void (*)(Tag)>(void (*)(Tag));",
            "template void ExplHost::member_hi<void (*)(Tag)>(void (*)(Tag));",
        ] {
            let line_no =
                src.lines().enumerate().find(|(_, l)| l.contains(line_needle)).map_or_else(
                    || panic!("missing source line '{line_needle}'"),
                    |(i, _)| i as u32 + 1,
                );
            let mut found_unowned = 0usize;
            for (_, r) in refs.iter() {
                if r.role == RefRole::Type
                    && line_col(&sm, r.range.lo).0 == line_no
                    && sm.span_text(r.range) == Some("Tag")
                {
                    let enc = r.enclosing.expect("Tag row has enclosing");
                    assert_eq!(
                        ast.decls.get(enc).kind(),
                        DeclKind::ParmVar,
                        "compat={clang_compat}: expected prototype ParmVar enclosing on '{line_needle}'\n{dump}"
                    );
                    assert_eq!(
                        refs.prototype_param_owner(enc),
                        None,
                        "compat={clang_compat}: explicit instantiation prototype param must be unowned on '{line_needle}'\n{dump}"
                    );
                    assert_eq!(refs.text_owner(enc), enc);
                    found_unowned += 1;
                }
            }
            assert_eq!(
                found_unowned, 2,
                "compat={clang_compat}: expected 2 unowned prototype Tag rows on '{line_needle}'\n{dump}"
            );
        }
    }
}

/// WP-4670 PR4: a memoised function template deduction failure replayed in a
/// second context (concept, alias template, partial specialization) delegates
/// to the committed `Deduction` key with zero misses and zero unaccounted rows.
#[test]
fn deduction_memoised_failure_replay_delegates_to_committed_key() {
    use kiln_ast::written_refs::{DeductionStep, SubstKind, SubstOutcome};

    let src = "\
struct Empty {};
template<class T> auto pick(T) -> typename T::missing;
long pick(...);

// First call warms fn_spec_failures and commits the Deduction key.
long first_call = pick(Empty{});

// Second contexts replay the memoised failure and must delegate to the key.
template<class T> concept HasPick = __is_same(decltype(pick(T{})), int);
static_assert(!HasPick<Empty>);

template<class T> using PickAlias = decltype(pick(T{}));
using A = PickAlias<Empty>;

template<class T, class = void> struct PickSpec { static constexpr int v = 0; };
template<class T> struct PickSpec<T, decltype((void)pick(T{}))> { static constexpr int v = 1; };
static_assert(PickSpec<Empty>::v == 1);
";
    for compat in [19, 22] {
        let sm = SourceManager::new();
        let file = sm.add_virtual("memo.cpp", src.to_owned()).unwrap();
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let diag = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
        let engine = DiagEngine::new(&sm, &diag, sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            clang_compat: compat,
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "compat={compat}: {:?}", sink.diagnostics());
        let refs = &tu.ast.written_refs;
        let dump = refs.dump(&tu.ast, &sm, Some(file));
        assert!(refs.spec_misses().is_empty(), "compat={compat}\n{dump}");

        let name =
            |d| tu.ast.decls.get(d).name().as_ident().map_or("", |s| tu.ast.symbols().as_str(s));
        let ded_keys: Vec<_> =
            refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Deduction).collect();
        assert_eq!(ded_keys.len(), 1, "compat={compat}\n{dump}");
        let (ded_id, ded_key) = ded_keys[0];
        assert_eq!(name(ded_key.template), "pick");
        assert_eq!(ded_key.outcome, SubstOutcome::Failed);
        assert_eq!(ded_key.unaccounted(), Some(0));
        let extra = ded_key.deduction().expect("DeductionExtra");
        assert_eq!(extra.step, DeductionStep::Signature);
        assert_eq!(extra.explicit_count, 0);

        for (caller_kind, caller_name) in [
            (SubstKind::Satisfaction, "HasPick"),
            (SubstKind::Alias, "PickAlias"),
            (SubstKind::PartialMatch, "PickSpec"),
        ] {
            let (cid, ckey) = refs
                .subst_keys()
                .find(|(_, k)| k.kind == caller_kind && name(k.template) == caller_name)
                .unwrap_or_else(|| panic!("missing {caller_kind:?} {caller_name}\n{dump}"));
            assert_eq!(ckey.unaccounted(), Some(0), "{caller_name}\n{dump}");
            assert_eq!(refs.subst_misses(cid), 0, "{caller_name}\n{dump}");
            assert!(
                refs.subst_delegations(cid)
                    .iter()
                    .any(|e| refs.subst_delegation_key(*e) == Some(ded_id)),
                "{caller_name} must delegate to memoised Deduction key\n{dump}"
            );
        }
    }
}

/// WP-4670 PR4: each withholding case keeps the old miss and withholds a
/// `Deduction` key:
/// 1. dependent arguments / unexpanded pack
/// 2. closure type created inside the attempt appearing in its arguments
/// 3. partial ordering (synthetic placeholder types)
/// 4. attempt with no written owner (synthesized implicit deduction guide)
/// 5. diagnosed error and instantiation depth limit
#[test]
#[allow(clippy::too_many_lines, reason = "covers all five Deduction withholding categories")]
fn deduction_withholding_cases_keep_old_miss() {
    use kiln_ast::written_refs::SubstKind;

    let run = |name: &str, src: &str, compat: u32, depth: u32, expect_errors: bool| {
        let sm = SourceManager::new();
        let file = sm.add_virtual(name, src.to_owned()).unwrap();
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let diag = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
        let engine = DiagEngine::new(&sm, &diag, sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            clang_compat: compat,
            inst_limits: kiln_sema::templ::stack::InstLimits { depth, backtrace: 10 },
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: !expect_errors,
            ..ParseOptions::default()
        };
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        if expect_errors {
            assert!(engine.error_count() > 0, "{name} compat={compat}: expected error");
        } else {
            assert_eq!(engine.error_count(), 0, "{name} compat={compat}: {:?}", sink.diagnostics());
        }
        drop(engine);
        (tu.ast, sm, file)
    };

    for compat in [19, 22] {
        // 1. Dependent arguments / unexpanded pack.
        let (ast, sm, file) = run(
            "dep.cpp",
            "\
template<class... Ts> int dep_fn(typename Ts::missing...);
template<class... Us> void outer(Us... us) { dep_fn(us...); }
",
            compat,
            1024,
            false,
        );
        let dump = ast.written_refs.dump(&ast, &sm, Some(file));
        assert!(
            !ast.written_refs.subst_keys().any(|(_, k)| k.kind == SubstKind::Deduction),
            "dependent args must not commit Deduction key\n{dump}"
        );

        // 2. Closure type created inside the attempt appears in its arguments.
        let (ast, sm, file) = run(
            "closure.cpp",
            "\
struct Empty {};
template<class T, class L = decltype([]{})> auto clo_fn(T) -> typename T::missing;
long clo_fn(...);
long r = clo_fn(Empty{});
",
            compat,
            1024,
            false,
        );
        let dump = ast.written_refs.dump(&ast, &sm, Some(file));
        assert!(
            !ast.written_refs.subst_keys().any(|(_, k)| k.kind == SubstKind::Deduction),
            "closure-in-args attempt must be withheld\n{dump}"
        );
        assert!(
            !ast.written_refs.spec_misses().is_empty(),
            "withheld closure attempt must keep old spec-miss\n{dump}"
        );

        // 3. Partial ordering synthesizes unique placeholder types.
        let (ast, sm, file) = run(
            "partial_order.cpp",
            "\
template<class T> struct Wrap { using type = T; };
template<class T> int po(T, typename Wrap<T>::type * = 0) { return 1; }
template<class T> int po(T *) { return 2; }
int r = po((int *)0);
",
            compat,
            1024,
            false,
        );
        let dump = ast.written_refs.dump(&ast, &sm, Some(file));
        assert!(
            !ast.written_refs.subst_keys().any(|(_, k)| k.kind == SubstKind::Deduction),
            "partial ordering must not commit synthetic Deduction key\n{dump}"
        );

        // 4. Attempt with no written owner: synthesized implicit deduction guide.
        let (ast, sm, file) = run(
            "synth_guide.cpp",
            "\
struct Empty {};
struct HasM { using missing = int; };
template<class T = HasM> struct Box {
  Box(T, typename T::missing * = 0);
  Box(const Empty &);
};
Box b(Empty{});
",
            compat,
            1024,
            false,
        );
        let dump = ast.written_refs.dump(&ast, &sm, Some(file));
        assert!(
            !ast.written_refs.subst_keys().any(|(_, k)| k.kind == SubstKind::Deduction),
            "synthesized implicit deduction guide has no written owner and must be withheld\n{dump}"
        );

        // 5a. Diagnosed hard error inside deduction (outside immediate context).
        let (ast, sm, file) = run(
            "diagnosed.cpp",
            "\
struct Empty {};
template<class T> struct Boom { using type = typename T::missing; };
template<class T> typename Boom<T>::type hard(T);
long hard(...);
int r = hard(Empty{});
",
            compat,
            1024,
            true,
        );
        let dump = ast.written_refs.dump(&ast, &sm, Some(file));
        assert!(
            !ast.written_refs.subst_keys().any(|(_, k)| k.kind == SubstKind::Deduction),
            "diagnosed deduction error must not commit Deduction key\n{dump}"
        );

        // 5b. Instantiation depth limit hit during deduction.
        let (ast, sm, file) = run(
            "depth.cpp",
            "\
template<int N> struct Step { using type = typename Step<N - 1>::type; };
template<> struct Step<0> { using type = int; };
template<int N> typename Step<N>::type deep_fn();
long deep_fn(...);
int r = deep_fn<16>();
",
            compat,
            4,
            true,
        );
        let dump = ast.written_refs.dump(&ast, &sm, Some(file));
        assert!(
            !ast.written_refs.subst_keys().any(|(_, k)| k.kind == SubstKind::Deduction),
            "depth-limited deduction must not commit Deduction key\n{dump}"
        );
    }
}

/// WP-4670 PR4: with substitution keys off, failed and rejected function
/// template deductions allocate nothing in the substitution table and leave
/// the memory-report rows unchanged.
#[test]
fn deduction_keys_off_allocate_nothing_and_memory_report_unchanged() {
    let src = "\
template<class T> struct rr { using type = T; };
template<class T> struct rr<T &> { using type = T; };
template<class T> typename T::missing fail_fn(T);
long fail_fn(...);
template<class T> T &&fwd_fn(typename rr<T>::type &t) { return static_cast<T &&>(t); }
template<class T> T &&fwd_fn(typename rr<T>::type &&t) { return static_cast<T &&>(t); }
struct Empty {};
long use() {
  double d = 0;
  fwd_fn<double &>(d);
  return fail_fn(Empty{});
}
";
    for written_refs in [false, true] {
        let sm = SourceManager::new();
        let file = sm.add_virtual("off.cpp", src.to_owned()).unwrap();
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs,
            written_ref_keys: false,
            ..ParseOptions::default()
        };
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "{:?}", sink.diagnostics());
        let refs = &tu.ast.written_refs;
        assert_eq!(refs.subst_mem(), (0, 0));
        assert_eq!(refs.roots_mem(), (0, 0));
        assert!(refs.roots_mem_rows().is_none());
        assert_eq!(refs.subst_attempt_limit_hits(), 0);
        if written_refs {
            assert!(!refs.spec_misses().is_empty());
        } else {
            assert!(refs.spec_misses().is_empty());
        }
    }
}

/// WP-4670 PR4: repeating a `Post`-rejected deduction (e.g. a constructor
/// template whose deferred `explicit(cond)` ran on the first attempt before
/// `original_arg_mismatch` rejected it) hits the cached specialization and
/// reuses the committed `Rejected` key without falsely marking `diverged`.
#[test]
fn deduction_cached_post_rejection_does_not_diverge() {
    use kiln_ast::written_refs::{DeductionStep, SubstKind, SubstOutcome};

    let src = "\
template<class T> struct Trait { static constexpr bool flag = true; };
template<class T> struct Box {
  Box() = default;
  Box(const Box &) = default;
  template<class U> explicit(!Trait<U>::flag) Box(Box<U> &&) {}
};
void use(const Box<int> &a, const Box<int> &b) {
  Box<int> c(static_cast<const Box<int> &&>(a));
  Box<int> d(static_cast<const Box<int> &&>(b));
  (void)c;
  (void)d;
}
";
    for compat in [19, 22] {
        with_keys_in_compat(src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            assert!(refs.spec_misses().is_empty(), "{dump}");
            let post_keys: Vec<_> = refs
                .subst_keys()
                .filter(|&(_, k)| {
                    k.kind == SubstKind::Deduction
                        && k.deduction().is_some_and(|d| d.step == DeductionStep::Post)
                })
                .collect();
            assert_eq!(post_keys.len(), 1, "expected one Post Deduction key\n{dump}");
            let (id, key) = post_keys[0];
            assert_eq!(key.outcome, SubstOutcome::Rejected, "{dump}");
            assert!(!refs.subst_diverged(id), "cached Post repeat must not diverge\n{dump}");
            assert_eq!(key.unaccounted(), Some(0), "{dump}");
            assert!(refs.subst_fail(id).is_none(), "{dump}");
            assert!(!refs.subst_rows(id).is_empty(), "{dump}");
        });
    }
}

/// WP-4670 PR4 + WP-4732: repeating a cached `Post`-rejected deduction with the
/// SAME explicit-argument count (`0 -> 0`, `1 -> 1`, `2 -> 2`) still re-runs
/// explicit-argument and default-argument steps; when a later overload changes
/// how a row in those steps binds, that committed `Deduction` key must be marked
/// `diverged`. Repeating with a DIFFERENT explicit-argument count (`0 -> 1`)
/// commits its own key delegating to `e0` without marking `e0` `diverged` until
/// `e0` itself is repeated with conflicting evidence.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers compat 19/22 divergence across explicit counts 0, 1, 2, and 0->1->0"
)]
fn deduction_cached_replay_marks_diverged_when_default_arg_rebinds() {
    use kiln_ast::written_refs::{DeductionExtra, DeductionStep, SubstKind, SubstOutcome};

    // Exact same-extra `Post`-rejected cached replay (e0 -> e0) where ADL default-arg `g` rebinds.
    let post_e0_src = "\
namespace n { struct X {}; template<class A> int g(A); }
template<class T> struct Trait { static constexpr bool flag = true; };
template<class T> struct Box {
  Box() = default;
  Box(const Box &) = default;
  template<class U, class V = decltype(g(U{}))> explicit(!Trait<U>::flag) Box(Box<U> &&) {}
};
void use(const Box<n::X> &a) { Box<n::X> c(static_cast<const Box<n::X> &&>(a)); (void)c; }
namespace n { int g(X); }
void use2(const Box<n::X> &b) { Box<n::X> d(static_cast<const Box<n::X> &&>(b)); (void)d; }
";
    // Same-count `e1 -> e1` cached `Post`-rejected replay where ADL default-arg `g` rebinds.
    let post_e1_src = "\
namespace n { struct X {}; template<class A> int g(A); }
template<class T> struct Wrap {};
template<class W, class U, class V = decltype(g(U{}))> int h(W, Wrap<U> &&);
template<class W, class U> int h(W, const Wrap<U> &);
int use1(const Wrap<n::X> &a) { return h<int>(0, static_cast<const Wrap<n::X> &&>(a)); }
namespace n { int g(X); }
int use2(const Wrap<n::X> &b) { return h<int>(0, static_cast<const Wrap<n::X> &&>(b)); }
";
    // Same-count `e2 -> e2` cached `Post`-rejected replay where ADL default-arg `g` rebinds.
    let post_e2_src = "\
namespace n { struct X {}; template<class A> int g(A); }
template<class T> struct Wrap {};
template<class W1, class W2, class U, class V = decltype(g(U{}))> int h(W1, W2, Wrap<U> &&);
template<class W1, class W2, class U> int h(W1, W2, const Wrap<U> &);
int use1(const Wrap<n::X> &a) { return h<int, long>(0, 0L, static_cast<const Wrap<n::X> &&>(a)); }
namespace n { int g(X); }
int use2(const Wrap<n::X> &b) { return h<int, long>(0, 0L, static_cast<const Wrap<n::X> &&>(b)); }
";
    // Cross-count (`e0 -> e1`): `e1` commits its own key delegating to `e0` without
    // marking `e0` diverged; a later `e0` repeat after `int g(X)` DOES diverge `e0`.
    let post_cross_src = "\
namespace n { struct X {}; template<class A> int g(A); }
template<class T> struct Wrap {};
template<class W, class U, class V = decltype(g(U{}))> int h(W, Wrap<U> &&);
template<class W, class U> int h(W, const Wrap<U> &);
int use1(const Wrap<n::X> &a) { return h(0, static_cast<const Wrap<n::X> &&>(a)); }
namespace n { int g(X); }
int use2(const Wrap<n::X> &b) { return h<int>(0, static_cast<const Wrap<n::X> &&>(b)); }
";
    let post_cross_then_e0_src = "\
namespace n { struct X {}; template<class A> int g(A); }
template<class T> struct Wrap {};
template<class W, class U, class V = decltype(g(U{}))> int h(W, Wrap<U> &&);
template<class W, class U> int h(W, const Wrap<U> &);
int use1(const Wrap<n::X> &a) { return h(0, static_cast<const Wrap<n::X> &&>(a)); }
namespace n { int g(X); }
int use2(const Wrap<n::X> &b) { return h<int>(0, static_cast<const Wrap<n::X> &&>(b)); }
int use3(const Wrap<n::X> &c) { return h(0, static_cast<const Wrap<n::X> &&>(c)); }
";
    for compat in [19, 22] {
        for (label, src, ec) in
            [("e0", post_e0_src, 0u8), ("e1", post_e1_src, 1u8), ("e2", post_e2_src, 2u8)]
        {
            with_keys_in_compat(src, compat, |ast, sm| {
                let refs = &ast.written_refs;
                let dump = refs.dump(ast, sm, None);
                assert!(refs.spec_misses().is_empty(), "{label} compat={compat}\n{dump}");
                let post_keys: Vec<_> = refs
                    .subst_keys()
                    .filter(|&(_, k)| {
                        k.kind == SubstKind::Deduction
                            && k.deduction().is_some_and(|d| {
                                d.step == DeductionStep::Post && d.explicit_count == ec
                            })
                    })
                    .collect();
                assert_eq!(
                    post_keys.len(),
                    1,
                    "{label} compat={compat}: expected one Post/e{ec} key\n{dump}"
                );
                let (id, key) = post_keys[0];
                assert_eq!(key.outcome, SubstOutcome::Rejected, "{label} compat={compat}\n{dump}");
                assert!(
                    refs.subst_diverged(id),
                    "{label} compat={compat}: same-count cached Post repeat with rebound default arg must diverge\n{dump}"
                );
                assert!(
                    key.unaccounted().is_some_and(|n| n >= 1),
                    "{label} compat={compat}\n{dump}"
                );
            });
        }

        with_keys_in_compat(post_cross_src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            assert!(refs.spec_misses().is_empty(), "compat={compat}\n{dump}");
            let e0_keys: Vec<_> = refs
                .subst_keys()
                .filter(|&(_, k)| {
                    k.kind == SubstKind::Deduction
                        && k.deduction()
                            .is_some_and(|d| d.step == DeductionStep::Post && d.explicit_count == 0)
                })
                .collect();
            let e1_keys: Vec<_> = refs
                .subst_keys()
                .filter(|&(_, k)| {
                    k.kind == SubstKind::Deduction
                        && k.deduction()
                            .is_some_and(|d| d.step == DeductionStep::Post && d.explicit_count == 1)
                })
                .collect();
            assert_eq!(e0_keys.len(), 1, "compat={compat}: expected one e0 Post key\n{dump}");
            assert_eq!(e1_keys.len(), 1, "compat={compat}: expected one e1 Post key\n{dump}");
            let (id0, k0) = e0_keys[0];
            let (id1, k1) = e1_keys[0];
            assert_eq!(k0.outcome, SubstOutcome::Rejected, "compat={compat}\n{dump}");
            assert_eq!(k1.outcome, SubstOutcome::Rejected, "compat={compat}\n{dump}");
            assert!(
                !refs.subst_diverged(id0),
                "compat={compat}: different explicit_count (e1) must not mark e0 diverged\n{dump}"
            );
            assert!(!refs.subst_diverged(id1), "compat={compat}\n{dump}");
            assert_eq!(k0.unaccounted(), Some(0), "compat={compat}\n{dump}");
            assert_eq!(k1.unaccounted(), Some(0), "compat={compat}\n{dump}");
            assert!(
                refs.subst_delegations(id1).iter().any(|d| {
                    d.kind == SubstKind::Deduction
                        && d.extra == DeductionExtra::new(DeductionStep::Post, 0, 0).encode()
                }),
                "compat={compat}: e1 must delegate to e0\n{dump}"
            );
        });

        with_keys_in_compat(post_cross_then_e0_src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            assert!(refs.spec_misses().is_empty(), "compat={compat}\n{dump}");
            let e0_id = refs
                .subst_keys()
                .find_map(|(id, k)| {
                    (k.kind == SubstKind::Deduction
                        && k.deduction().is_some_and(|d| {
                            d.step == DeductionStep::Post && d.explicit_count == 0
                        }))
                    .then_some(id)
                })
                .expect("e0 Post key");
            let e1_id = refs
                .subst_keys()
                .find_map(|(id, k)| {
                    (k.kind == SubstKind::Deduction
                        && k.deduction().is_some_and(|d| {
                            d.step == DeductionStep::Post && d.explicit_count == 1
                        }))
                    .then_some(id)
                })
                .expect("e1 Post key");
            assert!(
                refs.subst_diverged(e0_id),
                "compat={compat}: repeating e0 after overload change must diverge e0\n{dump}"
            );
            assert!(
                !refs.subst_diverged(e1_id),
                "compat={compat}: e1 was only run once and must not diverge\n{dump}"
            );
        });
    }
}

/// WP-4732: repeating a cached `Post`-rejected deduction with a different
/// explicit-argument count (`0 -> 1 -> 2`, `1 -> 0 -> 2`, and parameter packs
/// with partial explicit arguments) when nothing changed must NOT falsely mark
/// the earlier key `diverged`, even when explicit-argument substitution buffers
/// rows (e.g. `SUBST_DEPENDENT` rows) absent from the earlier key. Repeating
/// a pack call with the SAME explicit count when an ADL default arg rebinds
/// still marks that key `diverged`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers 0->1->2, 1->0->2, pack partial explicit args, and same-count pack divergence"
)]
fn deduction_cached_post_replay_across_explicit_counts_does_not_diverge() {
    use kiln_ast::written_refs::{DeductionStep, SubstKind, SubstOutcome};

    // 0 -> 1 -> 2 where `e1` and `e2` substitute `typename Triple<W1, W2, U>::type`
    // while `U` is still dependent, producing `SUBST_DEPENDENT` rows absent from `e0`.
    let src_0_1_2 = "\
template<class T> struct Wrap {};
template<class W1, class W2, class U> struct Triple { using type = W1; };
template<class W1, class W2, class U> typename Triple<W1, W2, U>::type h(W1, W2, Wrap<U> &&);
template<class W1, class W2, class U> W1 h(W1, W2, const Wrap<U> &);
int use0(const Wrap<int> &a) { return h(0, 0L, static_cast<const Wrap<int> &&>(a)); }
int use1(const Wrap<int> &b) { return h<int>(0, 0L, static_cast<const Wrap<int> &&>(b)); }
int use2(const Wrap<int> &c) { return h<int, long>(0, 0L, static_cast<const Wrap<int> &&>(c)); }
";
    // 1 -> 0 -> 2: `e1` commits first, then `e0`, then `e2`.
    let src_1_0_2 = "\
template<class T> struct Wrap {};
template<class W1, class W2, class U> struct Triple { using type = W1; };
template<class W1, class W2, class U> typename Triple<W1, W2, U>::type h(W1, W2, Wrap<U> &&);
template<class W1, class W2, class U> W1 h(W1, W2, const Wrap<U> &);
int use1(const Wrap<int> &a) { return h<int>(0, 0L, static_cast<const Wrap<int> &&>(a)); }
int use0(const Wrap<int> &b) { return h(0, 0L, static_cast<const Wrap<int> &&>(b)); }
int use2(const Wrap<int> &c) { return h<int, long>(0, 0L, static_cast<const Wrap<int> &&>(c)); }
";
    // Parameter packs: 0 -> 1 -> 2 and 1 -> 0 -> 2 with partial explicit pack args.
    let pack_0_1_2 = "\
template<class T> struct Wrap {};
template<class... Ts> struct PackRet { using type = int; };
template<class... Ts> typename PackRet<Ts...>::type hp(Wrap<Ts> &&...);
template<class... Ts> int hp(const Wrap<Ts> &...);
int use0(const Wrap<int> &a, const Wrap<long> &b, const Wrap<short> &c) {
  return hp(static_cast<const Wrap<int> &&>(a), static_cast<const Wrap<long> &&>(b),
            static_cast<const Wrap<short> &&>(c));
}
int use1(const Wrap<int> &a, const Wrap<long> &b, const Wrap<short> &c) {
  return hp<int>(static_cast<const Wrap<int> &&>(a), static_cast<const Wrap<long> &&>(b),
                 static_cast<const Wrap<short> &&>(c));
}
int use2(const Wrap<int> &a, const Wrap<long> &b, const Wrap<short> &c) {
  return hp<int, long>(static_cast<const Wrap<int> &&>(a), static_cast<const Wrap<long> &&>(b),
                       static_cast<const Wrap<short> &&>(c));
}
";
    let pack_1_0_2 = "\
template<class T> struct Wrap {};
template<class... Ts> struct PackRet { using type = int; };
template<class... Ts> typename PackRet<Ts...>::type hp(Wrap<Ts> &&...);
template<class... Ts> int hp(const Wrap<Ts> &...);
int use1(const Wrap<int> &a, const Wrap<long> &b, const Wrap<short> &c) {
  return hp<int>(static_cast<const Wrap<int> &&>(a), static_cast<const Wrap<long> &&>(b),
                 static_cast<const Wrap<short> &&>(c));
}
int use0(const Wrap<int> &a, const Wrap<long> &b, const Wrap<short> &c) {
  return hp(static_cast<const Wrap<int> &&>(a), static_cast<const Wrap<long> &&>(b),
            static_cast<const Wrap<short> &&>(c));
}
int use2(const Wrap<int> &a, const Wrap<long> &b, const Wrap<short> &c) {
  return hp<int, long>(static_cast<const Wrap<int> &&>(a), static_cast<const Wrap<long> &&>(b),
                       static_cast<const Wrap<short> &&>(c));
}
";
    // Same-count pack repeat (`1 -> 1`) where an ADL default arg rebinds MUST diverge `e1`.
    let pack_diverge_e1 = "\
namespace n { struct X {}; template<class A> int g(A); }
template<class T> struct Wrap {};
template<class A, class V = decltype(g(A{})), class... Ts>
int hpd(A, Wrap<Ts> &&...);
template<class A, class... Ts> int hpd(A, const Wrap<Ts> &...);
int use1(const Wrap<int> &b) {
  return hpd<n::X>(n::X{}, static_cast<const Wrap<int> &&>(b));
}
namespace n { int g(X); }
int use2(const Wrap<int> &b) {
  return hpd<n::X>(n::X{}, static_cast<const Wrap<int> &&>(b));
}
";
    for compat in [19, 22] {
        for (label, src, expect_ecs) in [
            ("0->1->2", src_0_1_2, &[0u8, 1, 2][..]),
            ("1->0->2", src_1_0_2, &[1u8, 2][..]),
            ("pack 0->1->2", pack_0_1_2, &[0u8, 1, 2][..]),
            ("pack 1->0->2", pack_1_0_2, &[1u8, 2][..]),
        ] {
            with_keys_in_compat(src, compat, |ast, sm| {
                let refs = &ast.written_refs;
                let dump = refs.dump(ast, sm, None);
                assert!(refs.spec_misses().is_empty(), "{label} compat={compat}\n{dump}");
                let post_keys: Vec<_> = refs
                    .subst_keys()
                    .filter(|&(_, k)| {
                        k.kind == SubstKind::Deduction
                            && k.deduction().is_some_and(|d| d.step == DeductionStep::Post)
                    })
                    .collect();
                for &ec in expect_ecs {
                    assert!(
                        post_keys
                            .iter()
                            .any(|&(_, k)| k.deduction().is_some_and(|d| d.explicit_count == ec)),
                        "{label} compat={compat}: missing Post/e{ec} key\n{dump}"
                    );
                }
                for &(id, key) in &post_keys {
                    assert_eq!(
                        key.outcome,
                        SubstOutcome::Rejected,
                        "{label} compat={compat}\n{dump}"
                    );
                    assert!(
                        !refs.subst_diverged(id),
                        "{label} compat={compat}: benign cross-count replay must not diverge\n{dump}"
                    );
                    assert_eq!(key.unaccounted(), Some(0), "{label} compat={compat}\n{dump}");
                }
            });
        }

        with_keys_in_compat(pack_diverge_e1, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            assert!(refs.spec_misses().is_empty(), "pack diverge compat={compat}\n{dump}");
            let e1_keys: Vec<_> = refs
                .subst_keys()
                .filter(|&(_, k)| {
                    k.kind == SubstKind::Deduction
                        && k.deduction()
                            .is_some_and(|d| d.step == DeductionStep::Post && d.explicit_count == 1)
                })
                .collect();
            assert_eq!(e1_keys.len(), 1, "pack diverge compat={compat}\n{dump}");
            let (id, key) = e1_keys[0];
            assert!(
                refs.subst_diverged(id),
                "pack diverge compat={compat}: same-count e1 pack repeat with rebound default arg must diverge\n{dump}"
            );
            assert!(key.unaccounted().is_some_and(|n| n >= 1), "compat={compat}\n{dump}");
        });
    }
}

/// WP-4732: memoised-failure replays in different contexts (concepts, call sites,
/// overloads) with same vs different explicit-argument counts (`0 -> 1`, `1 -> 0`,
/// `1 -> 2`, `1 -> 1`), including `Signature` failures, `Post` `explicit(cond)`
/// failures, and compat-19 cached `Post` constraint failures.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers memoised Signature/Post failures across concepts and explicit counts"
)]
fn deduction_memoised_failure_replay_across_contexts_and_explicit_counts() {
    use kiln_ast::written_refs::{DeductionStep, SubstKind, SubstOutcome};

    // Memoised `Signature`-failed deduction replayed from distinct concepts with
    // `1 -> 0 -> 2 -> 1`: every concept delegates cleanly with 0 unaccounted and 0 diverged.
    let sig_concepts_src = "\
struct Empty {};
template<class W, class U> struct Pair { using type = W; };
template<class W, class U> auto fail_fn(W, U) -> decltype(typename Pair<W, U>::type{}, typename U::missing{});
template<class T> concept C1 = requires(T t) { fail_fn<int>(0, t); };
template<class T> concept C0 = requires(T t) { fail_fn(0, t); };
template<class T> concept C2 = requires(T t) { fail_fn<int, T>(0, t); };
template<class T> concept C1b = requires(T t) { fail_fn<int>(0, t); };
static_assert(!C1<Empty>);
static_assert(!C0<Empty>);
static_assert(!C2<Empty>);
static_assert(!C1b<Empty>);
";
    // Memoised `Post` `explicit(cond)` failure replayed across call sites with `0 -> 0`.
    let explicit_post_fail_src = "\
struct Empty {};
template<class T> struct Box {
  Box() = default;
  template<class U> explicit(U::missing) Box(U) {}
  Box(const Empty &) {}
};
void use1(const Empty &e) { Box<int> a(e); (void)a; }
void use2(const Empty &e) { Box<int> b(e); (void)b; }
";
    // Compat-19 cached `Post` constraint failure: benign `0 -> 0 -> 1` must not
    // falsely diverge, while `0 -> 0` with rebound ADL default arg MUST diverge.
    let constraint_post_benign = "\
template<class T> struct Trait { using type = T; };
template<class T> concept Never = false;
template<class W, class U = typename Trait<W>::type>
  requires Never<W>
typename Trait<U>::type cf(W);
template<class W> long cf(W);
long a = cf(0);
long b = cf(0);
long c = cf<int>(0);
";
    let constraint_post_diverge = "\
namespace n { struct X {}; template<class A> int g(A); }
template<class T> struct Trait { using type = T; };
template<class T> concept Never = false;
template<class W, class U = decltype(g(W{}))>
  requires Never<W>
typename Trait<U>::type cf(W);
long cf(...);
long a = cf(n::X{});
namespace n { int g(X); }
long b = cf(n::X{});
";
    for compat in [19, 22] {
        with_keys_in_compat(sig_concepts_src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            assert!(refs.spec_misses().is_empty(), "sig concepts compat={compat}\n{dump}");
            let sat_keys: Vec<_> =
                refs.subst_keys().filter(|&(_, k)| k.kind == SubstKind::Satisfaction).collect();
            assert_eq!(sat_keys.len(), 4, "compat={compat}: expected 4 Satisfaction keys\n{dump}");
            for &(id, key) in &sat_keys {
                assert_eq!(key.unaccounted(), Some(0), "compat={compat}\n{dump}");
                assert!(
                    refs.subst_delegations(id).iter().any(|d| d.kind == SubstKind::Deduction),
                    "compat={compat}: every concept must delegate to a Deduction key\n{dump}"
                );
            }
            for (id, key) in refs.subst_keys().filter(|&(_, k)| k.kind == SubstKind::Deduction) {
                assert_eq!(key.outcome, SubstOutcome::Failed, "compat={compat}\n{dump}");
                assert!(!refs.subst_diverged(id), "compat={compat}\n{dump}");
                assert_eq!(key.unaccounted(), Some(0), "compat={compat}\n{dump}");
            }
        });

        with_keys_in_compat(explicit_post_fail_src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            assert!(refs.spec_misses().is_empty(), "explicit fail compat={compat}\n{dump}");
            let post_keys: Vec<_> = refs
                .subst_keys()
                .filter(|&(_, k)| {
                    k.kind == SubstKind::Deduction
                        && k.deduction().is_some_and(|d| d.step == DeductionStep::Post)
                })
                .collect();
            assert_eq!(post_keys.len(), 1, "compat={compat}\n{dump}");
            let (id, key) = post_keys[0];
            assert_eq!(key.outcome, SubstOutcome::Failed, "compat={compat}\n{dump}");
            assert!(!refs.subst_diverged(id), "compat={compat}\n{dump}");
            assert_eq!(key.unaccounted(), Some(0), "compat={compat}\n{dump}");
        });
    }

    with_keys_in_compat(constraint_post_benign, 19, |ast, sm| {
        let refs = &ast.written_refs;
        let dump = refs.dump(ast, sm, None);
        assert!(refs.spec_misses().is_empty(), "constraint benign compat=19\n{dump}");
        for (id, key) in refs.subst_keys().filter(|&(_, k)| k.kind == SubstKind::Deduction) {
            assert!(
                !refs.subst_diverged(id),
                "compat=19: benign constraint replay must not diverge\n{dump}"
            );
            assert_eq!(key.unaccounted(), Some(0), "compat=19\n{dump}");
        }
    });

    with_keys_in_compat(constraint_post_diverge, 19, |ast, sm| {
        let refs = &ast.written_refs;
        let dump = refs.dump(ast, sm, None);
        assert!(refs.spec_misses().is_empty(), "constraint diverge compat=19\n{dump}");
        let post_keys: Vec<_> = refs
            .subst_keys()
            .filter(|&(_, k)| {
                k.kind == SubstKind::Deduction
                    && k.deduction()
                        .is_some_and(|d| d.step == DeductionStep::Post && d.explicit_count == 0)
            })
            .collect();
        assert_eq!(post_keys.len(), 1, "compat=19: expected one Post/e0 key\n{dump}");
        let (id, key) = post_keys[0];
        assert_eq!(key.outcome, SubstOutcome::Failed, "{dump}");
        assert!(
            refs.subst_diverged(id),
            "compat=19: cached Post constraint replay with rebound default arg must diverge\n{dump}"
        );
        assert!(key.unaccounted().is_some_and(|n| n >= 1), "{dump}");
    });
}

/// WP-4711 + WP-4715: base-qualified destructor calls reached through a
/// derived object (`p->Base::~Base()`, `p->B::~B()`, `p->B::~Base()`,
/// `p->Base::~B()`) preserve `ExprArena::dtor_written_type` across the
/// derived-to-base object conversion (non-template, template pattern, and
/// template instantiation), and current-instantiation prefix destructor calls
/// (`p->E::A::~A()`, `p->E<T>::A::~A()`) record both `dtor_written_type` and
/// the prefix-qualified companion `Type` row.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "flags-off + flags-on checks for base-qualified and CI-prefix dtors"
)]
fn destructor_written_types_base_qualified_and_ci_prefix() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;
    use kiln_ast::types::TypeView;
    use kiln_ast::written_refs::{QualLink, RefLookup};
    use kiln_lex::Std;

    const SRC: &str = "\
struct Other { ~Other() {} };
struct Impl { ~Impl() {} };
struct Base { ~Base() {} };
struct Derived : Base { ~Derived() {} };
using B = Base;
void non_tmpl(Derived *p) {
  p->Base::~Base();
  p->B::~B();
  p->B::~Base();
  p->Base::~B();
}
template <class T>
void tmpl(Derived *p) {
  p->Base::~Base();
  p->B::~B();
  p->B::~Base();
  p->Base::~B();
}
template <class T>
struct E {
  using A = Impl;
  void f(Impl *p) {
    using A = Other;
    p->E::A::~A();
    p->E<T>::A::~A();
  }
};
void use(Derived *d, Impl *p) {
  non_tmpl(d);
  tmpl<int>(d);
  E<int> e;
  e.f(p);
}
";

    let parse = |written_refs: bool| {
        let sm = SourceManager::new();
        let file = sm.add_virtual("dtor_base.cpp", SRC.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions {
            std: Std::Cxx20,
            written_refs,
            written_ref_marks: written_refs,
            ..ParseOptions::default()
        };
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0);
        drop(engine);
        (tu, sm, file)
    };

    let dtor_members = |ast: &kiln_ast::Ast, sm: &SourceManager| -> Vec<(u32, kiln_ast::ExprId)> {
        let mut out = Vec::new();
        for i in 1..=ast.exprs.len() {
            let e = kiln_ast::ExprId::new(i as u32);
            let n = ast.exprs.get(e);
            if n.kind() == ExprKind::MemberExpr
                && ast.decls.get(ast.exprs.decl(e)).kind() == DeclKind::CXXDestructor
            {
                out.push((line_col(sm, n.loc()).0, e));
            }
        }
        out
    };

    // Flags OFF: none of these have written expressions, so all are `None`.
    let (tu_off, sm_off, _) = parse(false);
    let off = dtor_members(&tu_off.ast, &sm_off);
    for &(line, expect_count) in
        &[(7, 1), (8, 1), (9, 1), (10, 1), (14, 2), (15, 2), (16, 2), (17, 2), (24, 2), (25, 2)]
    {
        let got: Vec<_> = off
            .iter()
            .filter(|&&(l, _)| l == line)
            .map(|&(_, e)| tu_off.ast.exprs.dtor_written_type(e))
            .collect();
        // `member_call_object` rebuilds a new MemberExpr on derived-to-base
        // cast, leaving the pre-cast expr in the arena alongside the cast one.
        assert!(got.len() >= expect_count, "line {line}: expected >= {expect_count} exprs");
        assert!(got.iter().all(Option::is_none), "line {line}: flags-off must be None");
    }

    // Flags ON: every CXXMemberCallExpr's callee MemberExpr carries the
    // exact written destroyed type (both non-template and pattern+instantiation).
    let (tu_on, sm_on, file_on) = parse(true);
    let ast = &tu_on.ast;
    let call_callees = |line: u32| -> Vec<kiln_ast::ExprId> {
        let mut out = Vec::new();
        for i in 1..=ast.exprs.len() {
            let e = kiln_ast::ExprId::new(i as u32);
            if ast.exprs.get(e).kind() == ExprKind::CXXMemberCallExpr {
                let callee = ast.exprs.callee(e);
                let cn = ast.exprs.get(callee);
                if cn.kind() == ExprKind::MemberExpr
                    && ast.decls.get(ast.exprs.decl(callee)).kind() == DeclKind::CXXDestructor
                    && line_col(&sm_on, cn.loc()).0 == line
                {
                    out.push(callee);
                }
            }
        }
        out
    };

    // Lines 7, 9 (non_tmpl) and 14, 16 (tmpl): `~Base()` -> Record(Base).
    for &(line, count) in &[(7, 1), (9, 1), (14, 2), (16, 2)] {
        let callees = call_callees(line);
        assert_eq!(callees.len(), count, "line {line}: expected {count} destructor call callees");
        for callee in callees {
            let qt = ast
                .exprs
                .dtor_written_type(callee)
                .unwrap_or_else(|| panic!("line {line}: missing dtor_written_type on callee"));
            assert!(
                matches!(ast.types.view(qt.ty()), TypeView::Record(_)),
                "line {line}: expected Record(Base), got {:?}",
                ast.types.view(qt.ty())
            );
        }
    }

    // Lines 8, 10 (non_tmpl) and 15, 17 (tmpl): `~B()` -> Typedef(B).
    for &(line, count) in &[(8, 1), (10, 1), (15, 2), (17, 2)] {
        let callees = call_callees(line);
        assert_eq!(callees.len(), count, "line {line}: expected {count} destructor call callees");
        for callee in callees {
            let qt = ast
                .exprs
                .dtor_written_type(callee)
                .unwrap_or_else(|| panic!("line {line}: missing dtor_written_type on callee"));
            assert!(
                matches!(ast.types.view(qt.ty()), TypeView::Typedef { decl, .. } if ast.decls.get(decl).kind() == DeclKind::TypeAlias),
                "line {line}: expected Typedef(B), got {:?}",
                ast.types.view(qt.ty())
            );
        }
    }

    // Lines 24 (`p->E::A::~A()`) and 25 (`p->E<T>::A::~A()`): pattern + E<int>
    // instantiation both carry distinct `E::A` / `E<int>::A` alias decls.
    for line in [24u32, 25] {
        let callees = call_callees(line);
        assert_eq!(callees.len(), 2, "line {line}: pattern + E<int> instantiation");
        let decls: Vec<_> = callees
            .iter()
            .map(|&c| {
                let qt = ast.exprs.dtor_written_type(c).expect("dtor_written_type on CI prefix");
                match ast.types.view(qt.ty()) {
                    TypeView::Typedef { decl, .. } => {
                        assert_eq!(ast.decls.get(decl).kind(), DeclKind::TypeAlias);
                        decl
                    }
                    other => panic!("line {line}: expected Typedef(E::A), got {other:?}"),
                }
            })
            .collect();
        assert_ne!(decls[0], decls[1], "line {line}: pattern and E<int> alias decls differ");
    }

    // Check companion written-ref rows on lines 24 and 25 (`q=<E>`, matching tilde & mark).
    let refs = &ast.written_refs;
    let dump = refs.dump(ast, &sm_on, Some(file_on));
    for line in [24u32, 25] {
        let mems: Vec<_> = refs
            .iter()
            .filter(|(_, r)| line_col(&sm_on, r.range.lo).0 == line && r.role == RefRole::Member)
            .collect();
        let tys: Vec<_> = refs
            .iter()
            .filter(|(id, r)| {
                line_col(&sm_on, r.range.lo).0 == line
                    && r.role == RefRole::Type
                    && refs.tilde(*id).is_some()
            })
            .collect();
        assert_eq!(mems.len(), 1, "line {line} member row:\n{dump}");
        assert_eq!(tys.len(), 1, "line {line} tilde type row:\n{dump}");
        let (mem_id, mem) = mems[0];
        let (ty_id, ty) = tys[0];
        assert_eq!(ast.decls.get(mem.entity.unwrap()).kind(), DeclKind::CXXDestructor);
        assert_eq!(ast.decls.get(ty.entity.unwrap()).kind(), DeclKind::TypeAlias);
        assert_eq!(refs.tilde(mem_id), refs.tilde(ty_id));
        assert_eq!(refs.mark_of(mem_id), refs.mark_of(ty_id));
        assert_eq!(ty.how, RefLookup::Qualified);
        let QualLink::Entry(prefix_id) = ty.qualifier.link() else {
            panic!("line {line}: expected Entry qualifier pointing to E:\n{dump}");
        };
        let prefix_ent = refs.get(prefix_id).entity.unwrap();
        assert!(
            matches!(
                ast.decls.get(prefix_ent).kind(),
                DeclKind::CXXRecord | DeclKind::ClassTemplate
            ),
            "line {line}: prefix qualifier should name E, got {:?}",
            ast.decls.get(prefix_ent).kind()
        );
    }
}

/// spec/ast.md §18.16.1 (WP-4730): failed unqualified/ADL call and operator
/// lookup rows across alias, default-argument, partial, satisfaction, and
/// specialization tables carry complete route sets (empty when nothing was
/// found, or populated with every ordinary and ADL candidate found).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "verifies failed call and operator route sets across alias, default, satisfaction keys"
)]
fn failed_lookup_rows_carry_complete_route_sets() {
    use kiln_ast::written_refs::{
        REF_UNRESOLVED, RefRole, RouteKind, RouteState, SubstKind, SubstOutcome,
    };

    const SRC: &str = r"
namespace legacy {
struct Empty {};
struct WithAdl {};
int pick(double);
int operator+(WithAdl, int);
}
int ord_only(int);
int pick(int);
int operator-(legacy::WithAdl);
template<class T> T* ptr();
template<class T> T val();
template<class...> using V = void;

template<class T> using R0 = decltype(resolve(ptr<T>()));
template<class T> using R1 = decltype(ord_only(ptr<T>()));
template<class T> using R2 = decltype(pick(ptr<T>()));
template<class T> using Add = decltype(val<T>() + val<T>());
template<class T> using Neg = decltype(-val<T>());

template<class T, class = decltype(resolve(ptr<T>()))> struct Def { using type = int; };

template<class T, class = void> struct H0 { static constexpr bool v = false; };
template<class T> struct H0<T, V<R0<T>>> { static constexpr bool v = true; };
template<class T, class = void> struct H1 { static constexpr bool v = false; };
template<class T> struct H1<T, V<R1<T>>> { static constexpr bool v = true; };
template<class T, class = void> struct H2 { static constexpr bool v = false; };
template<class T> struct H2<T, V<R2<T>>> { static constexpr bool v = true; };
template<class T, class = void> struct HAdd { static constexpr bool v = false; };
template<class T> struct HAdd<T, V<Add<T>>> { static constexpr bool v = true; };
template<class T, class = void> struct HNeg { static constexpr bool v = false; };
template<class T> struct HNeg<T, V<Neg<T>>> { static constexpr bool v = true; };
template<class T, class = void> struct HDef { static constexpr bool v = false; };
template<class T> struct HDef<T, V<Def<T>>> { static constexpr bool v = true; };

template<class T> concept CanResolve = requires(T* p) { resolve(p); };
template<class T> concept CanAdd = requires(T a) { a + a; };

static_assert(!H0<legacy::Empty>::v);
static_assert(!H1<legacy::Empty>::v);
static_assert(!H2<legacy::WithAdl>::v);
static_assert(!HAdd<legacy::Empty>::v);
static_assert(!HAdd<legacy::WithAdl>::v);
static_assert(!HNeg<legacy::Empty>::v);
static_assert(!HDef<legacy::Empty>::v);
static_assert(!CanResolve<legacy::Empty>);
static_assert(!CanAdd<legacy::WithAdl>);
";

    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            std: kiln_lex::Std::Cxx20,
            ..ParseOptions::default()
        };
        with_ast_options(SRC, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let find_failed = |kind: SubstKind, tmpl_name: &str, spelling: &str, role: RefRole| {
                let mut hits = Vec::new();
                for (kid, k) in refs.subst_keys() {
                    if k.kind != kind
                        || !matches!(k.outcome, SubstOutcome::Failed | SubstOutcome::Unsatisfied)
                    {
                        continue;
                    }
                    let dname = ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .map(|s| ast.symbols().as_str(s));
                    if dname != Some(tmpl_name) {
                        continue;
                    }
                    for row in refs.subst_rows(kid) {
                        let e = refs.get(row.entry);
                        if row.entity.is_none()
                            && row.flags & REF_UNRESOLVED != 0
                            && e.role == role
                            && sm.span_text(e.range) == Some(spelling)
                        {
                            hits.push((kid, *row));
                        }
                    }
                }
                hits
            };

            // R0<legacy::Empty>: empty complete route set.
            let r0 = find_failed(SubstKind::Alias, "R0", "resolve", RefRole::Expr);
            assert_eq!(r0.len(), 1, "compat={clang_compat}");
            assert_eq!(refs.subst_route_state(&r0[0].1), RouteState::Complete);
            assert!(refs.subst_routes(&r0[0].1).is_empty());

            // R1<legacy::Empty>: ordinary non-viable candidate.
            let r1 = find_failed(SubstKind::Alias, "R1", "ord_only", RefRole::Expr);
            assert_eq!(r1.len(), 1, "compat={clang_compat}");
            assert_eq!(refs.subst_route_state(&r1[0].1), RouteState::Complete);
            assert_eq!(refs.subst_routes(&r1[0].1).len(), 1);
            assert!(matches!(refs.subst_routes(&r1[0].1)[0].kind, RouteKind::Ordinary { .. }));

            // R2<legacy::WithAdl>: ordinary + ADL non-viable candidates.
            let r2 = find_failed(SubstKind::Alias, "R2", "pick", RefRole::Expr);
            assert_eq!(r2.len(), 1, "compat={clang_compat}");
            assert_eq!(refs.subst_route_state(&r2[0].1), RouteState::Complete);
            let r2_routes = refs.subst_routes(&r2[0].1);
            assert!(r2_routes.iter().any(|rt| matches!(rt.kind, RouteKind::Ordinary { .. })));
            assert!(r2_routes.iter().any(|rt| matches!(rt.kind, RouteKind::AdlNamespace { .. })));

            // Add: both Empty and WithAdl are in `legacy`, so ADL finds `legacy::operator+`.
            let adds = find_failed(SubstKind::Alias, "Add", "+", RefRole::Operator);
            assert_eq!(adds.len(), 2, "compat={clang_compat}");
            for (_, row) in &adds {
                assert_eq!(refs.subst_route_state(row), RouteState::Complete);
                assert!(refs.subst_adl_set(row).is_some());
                assert!(
                    refs.subst_routes(row)
                        .iter()
                        .any(|rt| matches!(rt.kind, RouteKind::AdlNamespace { .. }))
                );
            }

            // Neg<legacy::Empty>: ordinary non-viable unary operator-.
            let neg = find_failed(SubstKind::Alias, "Neg", "-", RefRole::Operator);
            assert_eq!(neg.len(), 1, "compat={clang_compat}");
            assert_eq!(refs.subst_route_state(&neg[0].1), RouteState::Complete);
            assert!(
                refs.subst_routes(&neg[0].1)
                    .iter()
                    .any(|rt| matches!(rt.kind, RouteKind::Ordinary { .. }))
            );

            // DefaultArg key: Def<legacy::Empty> failed call.
            let def = find_failed(SubstKind::DefaultArg, "Def", "resolve", RefRole::Expr);
            assert_eq!(def.len(), 1, "compat={clang_compat}");
            assert_eq!(refs.subst_route_state(&def[0].1), RouteState::Complete);
            assert!(refs.subst_routes(&def[0].1).is_empty());

            // Satisfaction keys: CanResolve (empty complete) & CanAdd (ADL non-viable operator+).
            let sat_call =
                find_failed(SubstKind::Satisfaction, "CanResolve", "resolve", RefRole::Expr);
            assert_eq!(sat_call.len(), 1, "compat={clang_compat}");
            assert_eq!(refs.subst_route_state(&sat_call[0].1), RouteState::Complete);
            assert!(refs.subst_routes(&sat_call[0].1).is_empty());

            let sat_op = find_failed(SubstKind::Satisfaction, "CanAdd", "+", RefRole::Operator);
            assert_eq!(sat_op.len(), 1, "compat={clang_compat}");
            assert_eq!(refs.subst_route_state(&sat_op[0].1), RouteState::Complete);
            assert!(
                refs.subst_routes(&sat_op[0].1)
                    .iter()
                    .any(|rt| matches!(rt.kind, RouteKind::AdlNamespace { .. }))
            );
        });
    }
}

/// WP-4704: late unqualified destructor-name failures record `naming` and
/// `found` for found-but-unusable and ambiguous lookups across `Alias`,
/// `DefaultArg`, and `PartialMatch` keys, while the fail-closed backstop
/// poisons pseudo-destructor failures whose row lacks evidence (scalar `~Q()`
/// or mismatched `~decltype(typename T::D{})()`).
#[test]
fn late_unqualified_destructor_failed_evidence_and_backstop() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let src = "\
template<class...> using void_t = void;
struct WrongType { using Q = int; };
struct SameBase1 { using Q = int; };
struct SameBase2 { using Q = int; };
struct SameBases : SameBase1, SameBase2 {};
struct AmbBase1 { using Q = char; };
struct AmbBase2 { using Q = int; };
struct AmbBases : AmbBase1, AmbBase2 {};
struct WrongD { using D = int; };

template<class T> using ADtor = decltype((*(T*)0).~Q());
template<class T, class U = decltype((*(T*)0).~Q())> struct WDtor {};
template<class T, class = void> struct PDtor { static constexpr bool v = false; };
template<class T> struct PDtor<T, void_t<decltype((*(T*)0).~Q())>> {
  static constexpr bool v = true;
};
template<class T> using ADtorDecltype = decltype(((T*)0)->~decltype(typename T::D{})());

template<class T> concept CADtor = requires { typename ADtor<T>; };
template<class T> concept CWDtor = requires { typename WDtor<T>; };
template<class T> concept CPDtor = PDtor<T>::v;
template<class T> concept CADtorDecltype = requires { typename ADtorDecltype<T>; };

static_assert(!CADtor<WrongType> && !CWDtor<WrongType> && !CPDtor<WrongType>);
static_assert(!CADtor<SameBases> && !CADtor<AmbBases>);
static_assert(!CADtor<int>);
static_assert(!CADtorDecltype<WrongD>);
";

    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { written_refs: true, written_ref_keys: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source compiles");
    let ast = &tu.ast;
    let refs = &ast.written_refs;
    let dump = refs.dump(ast, &sm, Some(file));
    let qname = |d: kiln_ast::DeclId| {
        let mut s = String::new();
        kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut s);
        s
    };

    // WrongType across Alias, DefaultArg, and PartialMatch: naming=WrongType + found=WrongType::Q.
    let mut wrong_kinds = Vec::new();
    let mut same_bases_ok = false;
    let mut amb_bases_ok = false;
    for (kid, k) in refs.subst_keys() {
        if k.outcome != SubstOutcome::Failed {
            continue;
        }
        let rows = refs.subst_rows(kid);
        assert_eq!(rows.len(), 1, "expected 1 failed lookup row for {kid:?}:\n{dump}");
        let row = rows[0];
        let naming = row.naming_class.map(qname);
        let found = row.found.map(qname);
        match (naming.as_deref(), found.as_deref()) {
            (Some("WrongType"), Some("WrongType::Q")) => wrong_kinds.push(k.kind),
            (Some("SameBases"), Some("SameBase1::Q")) => same_bases_ok = true,
            (Some("AmbBases"), None) => amb_bases_ok = true,
            other => panic!("unexpected failed key row {other:?} for {kid:?}:\n{dump}"),
        }
    }
    assert!(wrong_kinds.contains(&SubstKind::Alias), "missing WrongType Alias:\n{dump}");
    assert!(wrong_kinds.contains(&SubstKind::DefaultArg), "missing WrongType DefaultArg:\n{dump}");
    assert!(
        wrong_kinds.contains(&SubstKind::PartialMatch),
        "missing WrongType PartialMatch:\n{dump}"
    );
    assert!(same_bases_ok, "missing SameBases failed row with found=SameBase1::Q:\n{dump}");
    assert!(amb_bases_ok, "missing AmbBases failed row with naming=AmbBases:\n{dump}");

    // Fail-closed backstop: ADtor<int> and ADtorDecltype<WrongD> must NOT commit
    // Failed keys; their caller Satisfaction keys must report unaccounted > 0.
    assert!(
        !dump.contains("key=alias:ADtor@11:25<int>"),
        "ADtor<int> must fail closed (poisoned):\n{dump}"
    );
    assert!(
        !dump.contains("key=alias:ADtorDecltype@17:25<WrongD>"),
        "ADtorDecltype<WrongD> must fail closed (poisoned):\n{dump}"
    );
    assert!(
        dump.contains("unaccounted-delegation=alias:ADtor@11:25<int>"),
        "CADtor<int> must surface unaccounted delegation:\n{dump}"
    );
    assert!(
        dump.contains("unaccounted-delegation=alias:ADtorDecltype@17:25<WrongD>"),
        "CADtorDecltype<WrongD> must surface unaccounted delegation:\n{dump}"
    );
}

#[test]
fn pure_dependent_values_and_bases_close_key_accounts() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let source =
        include_str!("../../../tests/conformance/written_refs/subst-pure-dependent-values.cpp");
    for compat in [19, 22] {
        with_keys_in_compat(source, compat, |ast, _| {
            let refs = &ast.written_refs;
            let mut pure_partial = 0;
            let mut pure_defaults = 0;
            let mut dtor_sat = 0;
            let mut dtor_unsat = 0;
            let mut impure_missed = 0;
            for (id, key) in refs.subst_keys() {
                let decl = ast.decls.get(key.template);
                let name = decl.name().as_ident().map(|n| ast.symbols().as_str(n));
                let ctx_name = decl
                    .ctx()
                    .and_then(|c| ast.decls.get(c).name().as_ident())
                    .map(|n| ast.symbols().as_str(n));
                match (key.kind, name, ctx_name) {
                    (SubstKind::PartialMatch, Some("MatchPureBase"), _) => {
                        assert_eq!(key.unaccounted(), Some(0), "compat {compat}");
                        assert_eq!(refs.subst_misses(id), 0, "compat {compat}");
                        assert_eq!(refs.subst_rows(id).len(), 1, "compat {compat}");
                        pure_partial += 1;
                    }
                    (
                        SubstKind::DefaultArg,
                        Some("BitWidth" | "match_cv" | "selector" | "pick" | "UseCond"),
                        _,
                    ) => {
                        assert_eq!(key.unaccounted(), Some(0), "{name:?} compat {compat}");
                        assert_eq!(refs.subst_misses(id), 0, "{name:?} compat {compat}");
                        pure_defaults += 1;
                    }
                    (SubstKind::Satisfaction, None, Some("DtorSat")) => {
                        assert_eq!(key.outcome, SubstOutcome::Substituted, "compat {compat}");
                        assert_eq!(key.unaccounted(), Some(0), "compat {compat}");
                        assert_eq!(refs.subst_misses(id), 0, "compat {compat}");
                        dtor_sat += 1;
                    }
                    (SubstKind::Satisfaction, None, Some("DtorUnsat")) => {
                        assert_eq!(key.outcome, SubstOutcome::Unsatisfied, "compat {compat}");
                        assert_eq!(key.unaccounted(), Some(0), "compat {compat}");
                        assert_eq!(refs.subst_misses(id), 0, "compat {compat}");
                        dtor_unsat += 1;
                    }
                    (SubstKind::Satisfaction, Some("BoxFour" | "ViaWrapper"), _)
                    | (
                        SubstKind::Satisfaction,
                        None,
                        Some("DtorBox" | "DtOr" | "DtNeg" | "DtEq" | "DtCmp"),
                    )
                    | (
                        SubstKind::DefaultArg,
                        Some(
                            "UseOr" | "UseNeg" | "UseEq" | "UseCmp" | "UseCondEnum" | "UseCondConv",
                        ),
                        _,
                    )
                    | (SubstKind::PartialMatch, Some("MatchSibling"), _) => {
                        assert_eq!(key.unaccounted(), Some(1), "{name:?}/{ctx_name:?}");
                        assert_eq!(refs.subst_misses(id), 1, "{name:?}/{ctx_name:?}");
                        impure_missed += 1;
                    }
                    _ => {}
                }
            }
            assert_eq!(
                (pure_partial, pure_defaults, dtor_sat, dtor_unsat, impure_missed),
                (1, 8, 1, 1, 14),
                "compat {compat}"
            );
        });
    }
}

/// spec/ast.md §18.16.1 (WP-4730): failed unqualified implicit-`this`
/// overloaded member calls record empty `Complete` route sets (`routes=none`)
/// on non-template entry rows, class-template specialization rows, and
/// SFINAE / substitution-key rows, with zero `KILN_VERIFY_WRITTEN_REFS`
/// invariant P faults at both clang-compat 19 and 22.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "verifies entry, spec, subst-key, and negative cases at compat 19 and 22"
)]
fn failed_implicit_this_member_calls_carry_empty_complete_routes() {
    use kiln_ast::written_refs::{REF_UNRESOLVED, RefRole, RouteState, SubstKind, SubstOutcome};

    const REPRO: &str = "\
struct M { int f(char); int f(short); void t(int* p) { f(p); } };
template<class T> struct MT { int f(char); int f(short); void t(T* p) { f(p); } };
template struct MT<int>;
";

    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            std: kiln_lex::Std::Cxx20,
            ..ParseOptions::default()
        };
        // Expect exactly 2 overload-resolution errors (`M::t` and `MT<int>::t`)
        // and 0 `drv_verify_written_refs` faults.
        with_ast_options(REPRO, &opts, 2, |ast, sm| {
            let refs = &ast.written_refs;
            let entry_f = entry_at(refs, sm, (1, 56));
            let er = refs.get(entry_f);
            assert!(er.entity.is_none(), "compat={clang_compat}");
            assert_ne!(er.flags & REF_UNRESOLVED, 0, "compat={clang_compat}");
            assert_eq!(refs.route_state(entry_f), RouteState::Complete, "compat={clang_compat}");
            assert!(refs.routes(entry_f).is_empty(), "compat={clang_compat}");

            let pat_f = entry_at(refs, sm, (2, 73));
            let specs: Vec<_> =
                refs.specs().filter(|(_, s)| s.entry == pat_f).map(|(_, s)| *s).collect();
            assert_eq!(specs.len(), 1, "compat={clang_compat}");
            assert!(specs[0].entity.is_none(), "compat={clang_compat}");
            assert_ne!(specs[0].flags & REF_UNRESOLVED, 0, "compat={clang_compat}");
            assert_eq!(
                refs.spec_route_state(&specs[0]),
                RouteState::Complete,
                "compat={clang_compat}"
            );
            assert!(refs.spec_routes(&specs[0]).is_empty(), "compat={clang_compat}");

            // The side table records both failed unqualified implicit-`this` call sites.
            assert!(
                refs.is_failed_unqual_member_call(entry_f),
                "compat={clang_compat}: M::t entry call must be recorded"
            );
            assert!(
                refs.is_failed_unqual_member_call(pat_f),
                "compat={clang_compat}: MT<int>::t pattern entry call must be recorded"
            );
        });
    }

    // SFINAE / substitution-key variants (unsatisfied `requires` clauses on
    // non-static member function templates in both a non-template class and a
    // class template, where implicit `this` is in scope).
    let sfinae_src = r"
struct M {
    int f(char);
    int f(short);
    template<class U> int req_f(U* p) requires requires { f(p); } { return 1; }
    int req_f(void*) { return 0; }
    void use(int* p) { (void)req_f(p); }
};
template<class T> struct MT {
    int f(char);
    int f(short);
    template<class U> int req_f(U* p) requires requires { f(p); } { return 1; }
    int req_f(void*) { return 0; }
    void use(T* p) { (void)req_f(p); }
};
template struct MT<int>;
";

    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            std: kiln_lex::Std::Cxx20,
            ..ParseOptions::default()
        };
        with_ast_options(sfinae_src, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let mut satisfaction_hits = 0usize;
            for (kid, k) in refs.subst_keys() {
                if k.kind != SubstKind::Satisfaction || k.outcome != SubstOutcome::Unsatisfied {
                    continue;
                }
                for row in refs.subst_rows(kid) {
                    let e = refs.get(row.entry);
                    if row.entity.is_none()
                        && row.flags & REF_UNRESOLVED != 0
                        && e.role == RefRole::Expr
                        && sm.span_text(e.range) == Some("f")
                    {
                        assert!(row.naming_class.is_none(), "compat={clang_compat}");
                        assert_eq!(
                            refs.subst_route_state(row),
                            RouteState::Complete,
                            "compat={clang_compat}"
                        );
                        assert!(refs.subst_routes(row).is_empty(), "compat={clang_compat}");
                        satisfaction_hits += 1;
                    }
                }
            }
            assert_eq!(
                satisfaction_hits, 2,
                "compat={clang_compat}: expected unsatisfied Satisfaction rows for both M::req_f and MT<int>::req_f"
            );
        });
    }

    // Negative check: uncalled `f;`, undeclared `unknown_var;`, explicit
    // `this->f(p);`, and qualified `B::g(p);` stay `NotInScope` with zero
    // `drv_verify_written_refs` faults.
    let neg_src = "\
struct B { int g(char); int g(short); };
struct M : B {
  int f(char);
  int f(short);
  void t(int* p) {
    this->f(p);
    B::g(p);
    f;
    unknown_var;
  }
};
";
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            std: kiln_lex::Std::Cxx20,
            ..ParseOptions::default()
        };
        let sm = SourceManager::new();
        let file = sm.add_virtual("neg.cpp", neg_src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        let verify_errs = sink
            .diagnostics()
            .iter()
            .filter(|d| d.id == Some(kiln_diag::DiagId::drv_verify_written_refs))
            .count();
        assert_eq!(verify_errs, 0, "compat={clang_compat}: unexpected invariant P fault");
        let refs = &tu.ast.written_refs;
        assert!(
            refs.failed_unqual_member_calls().is_empty(),
            "compat={clang_compat}: non-call/explicit/qualified rows must not be recorded"
        );
        for (line, col) in [(6, 11), (7, 8), (8, 5), (9, 5)] {
            let id = entry_at(refs, &sm, (line, col));
            assert_eq!(
                refs.route_state(id),
                RouteState::NotInScope,
                "compat={clang_compat} at {line}:{col}"
            );
        }
    }

    // Erroneous-argument calls abort before member overload resolution (at
    // compat 22 call recovery drops erroneous arguments from `RecoveryExpr`):
    // they must not trigger invariant P and must stay `NotInScope`.
    let err_arg_src = "\
struct E {
  int f(char);
  int f(short);
  void t(int* p) {
    f(undeclared_x);
    f(p, undeclared_x);
    f(undeclared_x + 1);
    f((undeclared_x));
  }
};
";
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            std: kiln_lex::Std::Cxx20,
            ..ParseOptions::default()
        };
        let sm = SourceManager::new();
        let file = sm.add_virtual("err_arg.cpp", err_arg_src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        let diags = sink.diagnostics();
        let verify_errs: Vec<_> = diags
            .iter()
            .filter(|d| d.id == Some(kiln_diag::DiagId::drv_verify_written_refs))
            .collect();
        assert!(
            verify_errs.is_empty(),
            "compat={clang_compat}: unexpected invariant P fault on erroneous-arg call: {verify_errs:?}"
        );
        assert_eq!(
            engine.error_count(),
            4,
            "compat={clang_compat}: expected 4 undeclared-identifier errors"
        );
        let refs = &tu.ast.written_refs;
        assert!(
            refs.failed_unqual_member_calls().is_empty(),
            "compat={clang_compat}: erroneous-arg calls must not enter failed_unqual_member_calls"
        );
        for line in 5..=8 {
            let id = entry_at(refs, &sm, (line, 5));
            assert_eq!(
                refs.route_state(id),
                RouteState::NotInScope,
                "compat={clang_compat} at {line}:5"
            );
        }
    }
}

#[test]
fn pure_dependent_base_chain_memoized_stress() {
    use std::fmt::Write as _;
    use std::time::Instant;

    use kiln_ast::written_refs::SubstKind;

    let mut src = String::new();
    let _ = writeln!(src, "template<class T> struct Leaf {{ static constexpr int value = 1; }};");
    for p in 0..25 {
        let _ = writeln!(src, "template<class T> struct Tag{p} {{}};");
    }
    let _ = writeln!(src, "template<class T> struct L0 {{ using type = Leaf<T>; }};");
    for p in 0..25 {
        let _ =
            writeln!(src, "template<class T> struct L0<Tag{p}<T>> {{ using type = Leaf<T>; }};");
    }
    for layer in 1..5 {
        let prev = layer - 1;
        let _ = writeln!(src, "template<class T> struct L{layer} : L{prev}<T> {{}};");
        for p in 0..25 {
            let _ =
                writeln!(src, "template<class T> struct L{layer}<Tag{p}<T>> : L{prev}<T> {{}};");
        }
    }
    let _ = writeln!(src, "template<class T> struct Chain : L4<T>::type {{}};");
    let _ = writeln!(
        src,
        "template<class T, int = Chain<T>::value> struct Use {{ static constexpr int v = 1; }};"
    );
    for k in 0..24 {
        let _ = writeln!(src, "struct K{k} {{}};");
        let _ = writeln!(src, "static_assert(Use<Tag{k}<K{k}>>::v == 1);");
    }
    // Verify purity cache invalidation when a constrained partial is added later.
    let _ = writeln!(
        src,
        "template<class T> concept HasBar = requires(T t) {{ bar(t); }};\n\
         template<class T> struct Late {{ using type = Leaf<T>; }};\n\
         template<class T> struct LateChain : Late<T>::type {{}};\n\
         template<class T, int = LateChain<T>::value> struct UseLate {{ static constexpr int v = 1; }};\n\
         struct Before {{}};\n\
         static_assert(UseLate<Before>::v == 1);\n\
         template<class T> requires HasBar<T> struct Late<T*> {{ using type = Leaf<T>; }};\n\
         struct After {{}};\n\
         static_assert(UseLate<After*>::v == 1);"
    );

    let start = Instant::now();
    with_keys_in_compat(&src, 22, |ast, _| {
        let elapsed = start.elapsed();
        let refs = &ast.written_refs;
        let mut pure_use = 0;
        let mut late_before = 0;
        let mut late_after = 0;
        for (id, key) in refs.subst_keys() {
            if key.kind != SubstKind::DefaultArg {
                continue;
            }
            let name =
                ast.decls.get(key.template).name().as_ident().map(|n| ast.symbols().as_str(n));
            match name {
                Some("Use") => {
                    assert_eq!(key.unaccounted(), Some(0));
                    assert_eq!(refs.subst_misses(id), 0);
                    pure_use += 1;
                }
                Some("UseLate") => {
                    if refs.subst_misses(id) == 0 {
                        assert_eq!(key.unaccounted(), Some(0));
                        late_before += 1;
                    } else {
                        assert_eq!(key.unaccounted(), Some(1));
                        assert_eq!(refs.subst_misses(id), 1);
                        late_after += 1;
                    }
                }
                _ => {}
            }
        }
        assert_eq!(pure_use, 24);
        assert_eq!(late_before, 1);
        assert_eq!(late_after, 1);
        assert!(
            elapsed.as_secs_f64() < 5.0,
            "5x25 memoized purity stress took too long: {elapsed:?}"
        );
    });
}

const PURE_DEPENDENT_VALUE_ARMS_SRC: &str = r#"
enum PlainEnum { PE_ONE = 1 };
constexpr int k_plain = 5;

// Every accepted ExprKind in is_pure_dependent_value_expr:
// 1. IntegerLiteral + BinaryOperator + DeclRefExpr (NTTP) + ParenExpr
template<class T, T V> struct PureIntBin { static constexpr int value = (V) + 1; };
template<class T, int = PureIntBin<T, 3>::value> struct UseIntBin { static constexpr int v = 1; };

// 2. CXXBoolLiteralExpr + ConditionalOperator (scalar ?:)
template<class T, T V> struct PureBoolCond { static constexpr bool value = V ? true : false; };
template<class T, bool = PureBoolCond<T, 3>::value> struct UseBoolCond { static constexpr int v = 1; };

// 3. ConditionalOperator (scalar ?: returning int, exact repro shape)
template<class T, T V> struct CondOp { static constexpr int value = V ? 1 : 2; };
template<class T, int = CondOp<T, 3>::value> struct UseCond { static constexpr int v = 1; };

// 4. CharacterLiteral
template<class T, T V> struct PureChar { static constexpr char value = V ? 'a' : 'b'; };
template<class T, char = PureChar<T, 1>::value> struct UseChar { static constexpr int v = 1; };

// 5. FloatingLiteral
template<class T, T V> struct PureFloat { static constexpr bool value = (V ? 1.0 : 2.0) > 0.0; };
template<class T, bool = PureFloat<T, 1>::value> struct UseFloat { static constexpr int v = 1; };

// 6. CXXNullPtrLiteralExpr
template<class T, T V> struct PureNullPtr {
  static constexpr bool value = (V ? nullptr : nullptr) == nullptr;
};
template<class T, bool = PureNullPtr<T, 1>::value> struct UseNullPtr { static constexpr int v = 1; };

// 7. StringLiteral (lvalue reference to array avoids ArrayToPointerDecay)
template<class T, bool B> struct PureStr {
  static constexpr const char (&value)[2] = B ? "a" : "b";
};
template<class T, bool = (PureStr<T, true>::value[0] == 'a')> struct UseStr {
  static constexpr int v = 1;
};

// 8. DeclRefExpr (non-dependent constexpr var)
template<class T, T V> struct PureVarRef { static constexpr int value = V + k_plain; };
template<class T, int = PureVarRef<T, 2>::value> struct UseVarRef { static constexpr int v = 1; };

// 9. DeclRefExpr (non-dependent enumerator inside CXXStaticCastExpr)
template<class T, T V> struct PureEnumRef {
  static constexpr int value = V + static_cast<int>(PE_ONE);
};
template<class T, int = PureEnumRef<T, 2>::value> struct UseEnumRef { static constexpr int v = 1; };

// 10. SizeOfPackExpr
template<class... Ts> struct PurePackSize {
  static constexpr unsigned long value = sizeof...(Ts);
};
template<class T, unsigned long = PurePackSize<T, T>::value> struct UsePackSize {
  static constexpr int v = 1;
};

// 11. UnaryExprOrTypeTraitExpr (sizeof, alignof, __alignof)
template<class T> struct PureSizeAlign {
  static constexpr unsigned long value = sizeof(T) + alignof(T) + __alignof(T);
};
template<class T, unsigned long = PureSizeAlign<T>::value> struct UseSizeAlign {
  static constexpr int v = 1;
};

// 12. TypeTraitExpr
template<class T> struct PureTypeTrait {
  static constexpr bool value = __is_same(T, int) && __is_integral(T);
};
template<class T, bool = PureTypeTrait<T>::value> struct UseTypeTrait {
  static constexpr int v = 1;
};

// 13. UnaryOperator (scalar)
template<class T, T V> struct PureUnary { static constexpr int value = -V; };
template<class T, int = PureUnary<T, 3>::value> struct UseUnary { static constexpr int v = 1; };

// 14. CStyleCastExpr
template<class T, T V> struct PureCStyleCast { static constexpr long value = (long)V; };
template<class T, long = PureCStyleCast<T, 3>::value> struct UseCStyleCast {
  static constexpr int v = 1;
};

// 15. CXXStaticCastExpr
template<class T, T V> struct PureStaticCast {
  static constexpr long value = static_cast<long>(V);
};
template<class T, long = PureStaticCast<T, 3>::value> struct UseStaticCast {
  static constexpr int v = 1;
};

// 16. CXXFunctionalCastExpr (value-dependent non-type-dependent operand builds CXXFunctionalCastExpr)
template<class T, int V> struct PureFuncCast { static constexpr long value = long(V); };
template<class T, long = PureFuncCast<T, 3>::value> struct UseFuncCast {
  static constexpr int v = 1;
};

// 17. ConditionalOperator inside variable template initializer (Satisfaction key)
template<class T> constexpr bool pure_cond_var = __is_integral(T) ? true : false;
template<class T> struct DtorCondPure { ~DtorCondPure() requires pure_cond_var<T>; ~DtorCondPure(); };

// Soundness controls for ?: (must fail closed with unaccounted=1, misses=1):
namespace N {
enum E { a = 1, b = 2 };
struct ConvInt {
  constexpr operator int() const { return 1; }
};
constexpr ConvInt conv_obj{};
struct ConvBool {
  int x;
  constexpr operator bool() const { return x != 0; }
};
}

// Enum condition in ?:
template<class T, int = CondOp<T, T::a>::value> struct UseCondEnumCond {
  static constexpr int v = 1;
};
// Enum arms in ?:
template<class T, bool B> struct CondEnumArms { static constexpr int value = B ? T::a : T::b; };
template<class T, int = CondEnumArms<T, true>::value> struct UseCondEnumArms {
  static constexpr int v = 1;
};
// Class temporary arm with conversion function in ?:
template<class T, T V> struct CondClassTemp {
  static constexpr int value = V ? N::ConvInt{} : 2;
};
template<class T, int = CondClassTemp<T, 1>::value> struct UseCondClassTemp {
  static constexpr int v = 1;
};
// Class variable arm (DeclRefExpr -> UserDefinedConversion) in ?:
template<class T, T V> struct CondClassVar {
  static constexpr int value = V ? N::conv_obj : 2;
};
template<class T, int = CondClassVar<T, 1>::value> struct UseCondClassVar {
  static constexpr int v = 1;
};
// Class condition (NTTP with operator bool) in ?:
template<class T, T V> struct CondClassCond { static constexpr int value = V ? 1 : 2; };
template<class T, int = CondClassCond<T, N::ConvBool{1}>::value> struct UseCondClassCond {
  static constexpr int v = 1;
};

static_assert(UseIntBin<int>::v == 1);
static_assert(UseBoolCond<int>::v == 1);
static_assert(UseCond<int>::v == 1);
static_assert(UseChar<int>::v == 1);
static_assert(UseFloat<int>::v == 1);
static_assert(UseNullPtr<int>::v == 1);
static_assert(UseStr<int>::v == 1);
static_assert(UseVarRef<int>::v == 1);
static_assert(UseEnumRef<int>::v == 1);
static_assert(UsePackSize<int>::v == 1);
static_assert(UseSizeAlign<int>::v == 1);
static_assert(UseTypeTrait<int>::v == 1);
static_assert(UseUnary<int>::v == 1);
static_assert(UseCStyleCast<int>::v == 1);
static_assert(UseStaticCast<int>::v == 1);
static_assert(UseFuncCast<int>::v == 1);
static_assert(sizeof(DtorCondPure<int>) == 1);

static_assert(UseCondEnumCond<N::E>::v == 1);
static_assert(UseCondEnumArms<N::E>::v == 1);
static_assert(UseCondClassTemp<int>::v == 1);
static_assert(UseCondClassVar<int>::v == 1);
static_assert(UseCondClassCond<N::ConvBool>::v == 1);
"#;

fn collect_pure_fixture_expr_kinds(
    ast: &kiln_ast::Ast,
) -> std::collections::HashSet<kiln_ast::expr::ExprKind> {
    let mut seen = std::collections::HashSet::new();
    let mut stack = Vec::new();
    for d in ast.decls.ids() {
        let Some(v) = ast.decls.var(d) else { continue };
        let Some(init) = v.init else { continue };
        if !ast.exprs.get(init).deps().contains(kiln_ast::expr::ExprDeps::VALUE) {
            continue;
        }
        let owner = ast
            .decls
            .get(d)
            .ctx()
            .and_then(|c| ast.decls.get(c).name().as_ident())
            .map(|n| ast.symbols().as_str(n));
        let var = ast.decls.get(d).name().as_ident().map(|n| ast.symbols().as_str(n));
        if owner.is_some_and(|n| n.starts_with("Pure") || n == "CondOp")
            || var == Some("pure_cond_var")
        {
            stack.push(init);
            while let Some(e) = stack.pop() {
                seen.insert(ast.exprs.get(e).kind());
                ast.exprs.children_into(e, &ast.lists, &mut stack);
            }
        }
    }
    seen
}

const PURE_DEPENDENT_VALUE_ARMS_PURE: &[&str] = &[
    "UseIntBin",
    "UseBoolCond",
    "UseCond",
    "UseChar",
    "UseFloat",
    "UseNullPtr",
    "UseStr",
    "UseVarRef",
    "UseEnumRef",
    "UsePackSize",
    "UseSizeAlign",
    "UseTypeTrait",
    "UseUnary",
    "UseCStyleCast",
    "UseStaticCast",
    "UseFuncCast",
];
const PURE_DEPENDENT_VALUE_ARMS_IMPURE: &[&str] = &[
    "UseCondEnumCond",
    "UseCondEnumArms",
    "UseCondClassTemp",
    "UseCondClassVar",
    "UseCondClassCond",
];
const PURE_DEPENDENT_VALUE_ARMS_KINDS: &[kiln_ast::expr::ExprKind] = {
    use kiln_ast::expr::ExprKind;
    &[
        ExprKind::IntegerLiteral,
        ExprKind::CXXBoolLiteralExpr,
        ExprKind::CharacterLiteral,
        ExprKind::FloatingLiteral,
        ExprKind::CXXNullPtrLiteralExpr,
        ExprKind::StringLiteral,
        ExprKind::DeclRefExpr,
        ExprKind::SizeOfPackExpr,
        ExprKind::UnaryExprOrTypeTraitExpr,
        ExprKind::TypeTraitExpr,
        ExprKind::UnaryOperator,
        ExprKind::BinaryOperator,
        ExprKind::ConditionalOperator,
        ExprKind::CStyleCastExpr,
        ExprKind::CXXStaticCastExpr,
        ExprKind::CXXFunctionalCastExpr,
    ]
};

#[test]
fn pure_dependent_value_expr_all_arms_and_conditional_op() {
    use kiln_ast::written_refs::SubstKind;

    for compat in [19, 22] {
        with_keys_in_compat(PURE_DEPENDENT_VALUE_ARMS_SRC, compat, |ast, _| {
            let seen_kinds = collect_pure_fixture_expr_kinds(ast);
            for kind in PURE_DEPENDENT_VALUE_ARMS_KINDS {
                assert!(
                    seen_kinds.contains(kind),
                    "compat {compat}: accepted arm {kind:?} was not exercised"
                );
            }
            let refs = &ast.written_refs;
            let mut pure_seen = std::collections::HashSet::new();
            let mut impure_seen = std::collections::HashSet::new();
            let mut dtor_pure = 0;
            for (id, key) in refs.subst_keys() {
                let decl = ast.decls.get(key.template);
                let name = decl.name().as_ident().map(|n| ast.symbols().as_str(n));
                let ctx_name = decl
                    .ctx()
                    .and_then(|c| ast.decls.get(c).name().as_ident())
                    .map(|n| ast.symbols().as_str(n));
                match (key.kind, name, ctx_name) {
                    (SubstKind::DefaultArg, Some(n), _)
                        if PURE_DEPENDENT_VALUE_ARMS_PURE.contains(&n) =>
                    {
                        assert_eq!(key.unaccounted(), Some(0), "{n} compat {compat}");
                        assert_eq!(refs.subst_misses(id), 0, "{n} compat {compat}");
                        pure_seen.insert(n);
                    }
                    (SubstKind::DefaultArg, Some(n), _)
                        if PURE_DEPENDENT_VALUE_ARMS_IMPURE.contains(&n) =>
                    {
                        assert_eq!(key.unaccounted(), Some(1), "{n} compat {compat}");
                        assert_eq!(refs.subst_misses(id), 1, "{n} compat {compat}");
                        impure_seen.insert(n);
                    }
                    (SubstKind::Satisfaction, None, Some("DtorCondPure")) => {
                        assert_eq!(key.unaccounted(), Some(0), "DtorCondPure compat {compat}");
                        assert_eq!(refs.subst_misses(id), 0, "DtorCondPure compat {compat}");
                        dtor_pure += 1;
                    }
                    _ => {}
                }
            }
            assert_eq!(
                pure_seen.len(),
                PURE_DEPENDENT_VALUE_ARMS_PURE.len(),
                "compat {compat}: {pure_seen:?}"
            );
            assert_eq!(
                impure_seen.len(),
                PURE_DEPENDENT_VALUE_ARMS_IMPURE.len(),
                "compat {compat}: {impure_seen:?}"
            );
            assert_eq!(dtor_pure, 1, "compat {compat}");
        });
    }
}

const TAINT_PROPAGATION_BASE_SRC: &str = r"
struct Tag { static constexpr int value = 1; };
template<class T> struct PureBase { using type = Tag; };
template<class T> struct EmptyBase {};

// Positive control: complete untainted base without `type` + pure base => pure.
template<class T> struct UntaintedMulti : EmptyBase<T>, PureBase<T> {};
template<class T> struct DerivedUntainted : UntaintedMulti<T>::type {};
template<class T, int = DerivedUntainted<T>::value> struct UseUntainted {
  static constexpr int v = 1;
};
// Also warms PureBase's member-type purity cache before the tainted multi-base checks.
static_assert(UseUntainted<int>::v == 1);

// 1. Cycle on first base, pure second base => must fail closed.
template<class T> struct CycleFirst;
template<class T> struct CycleFirst<T*> : PureBase<T> {};
template<class T> struct CycleFirst : CycleFirst<T*>, PureBase<T> {};
template<class T> struct DerivedCycleFirst : CycleFirst<T>::type {};
template<class T, int = DerivedCycleFirst<T>::value> struct UseCycleFirst {
  static constexpr int v = 1;
};
static_assert(UseCycleFirst<int*>::v == 1);

// 2. Pure first base, cycle on second base => must fail closed.
template<class T> struct CycleSecond;
template<class T> struct CycleSecond<T*> : PureBase<T> {};
template<class T> struct CycleSecond : PureBase<T>, CycleSecond<T*> {};
template<class T> struct DerivedCycleSecond : CycleSecond<T>::type {};
template<class T, int = DerivedCycleSecond<T>::value> struct UseCycleSecond {
  static constexpr int v = 1;
};
static_assert(UseCycleSecond<int*>::v == 1);

// 3. Incomplete (forward-declared) first base, pure second base => must fail closed.
template<class T> struct IncompleteBase;
template<class T> struct IncompleteMulti : IncompleteBase<T>, PureBase<T> {};
template<class T> struct IncompleteMulti<T*> : PureBase<T> {};
template<class T> struct DerivedIncomplete : IncompleteMulti<T>::type {};
template<class T, int = DerivedIncomplete<T>::value> struct UseIncomplete {
  static constexpr int v = 1;
};
static_assert(UseIncomplete<int*>::v == 1);
";

#[test]
fn record_member_type_taint_propagation_fails_closed() {
    use std::fmt::Write as _;

    use kiln_ast::written_refs::SubstKind;

    let mut src = String::from(TAINT_PROPAGATION_BASE_SRC);

    // 4. Depth-limit (>16) first base, pure second base => must fail closed.
    let _ = writeln!(src, "struct Deep0 {{}};");
    for i in 1..=18 {
        let prev = i - 1;
        let _ = writeln!(src, "struct Deep{i} : Deep{prev} {{}};");
    }
    let _ = writeln!(
        src,
        "template<class T> struct DepthMulti : Deep18, PureBase<T> {{}};\n\
         template<class T> struct DerivedDepth : DepthMulti<T>::type {{}};\n\
         template<class T, int = DerivedDepth<T>::value> struct UseDepth {{ static constexpr int v = 1; }};\n\
         static_assert(UseDepth<int>::v == 1);"
    );

    // 5. Step-budget-exhausting diamond DAG (>4096 visits at depth 12) + cached pure base => must fail closed.
    let _ = writeln!(src, "struct Dag0A {{}}; struct Dag0B {{}};");
    for i in 1..=12 {
        let prev = i - 1;
        let _ = writeln!(
            src,
            "struct Dag{i}A : Dag{prev}A, Dag{prev}B {{}}; struct Dag{i}B : Dag{prev}A, Dag{prev}B {{}};"
        );
    }
    let _ = writeln!(
        src,
        "template<class T> struct BudgetMulti : Dag12A, PureBase<T> {{}};\n\
         template<class T> struct DerivedBudget : BudgetMulti<T>::type {{}};\n\
         template<class T, int = DerivedBudget<T>::value> struct UseBudget {{ static constexpr int v = 1; }};\n\
         static_assert(UseBudget<int>::v == 1);"
    );

    let fail_closed = ["UseCycleFirst", "UseCycleSecond", "UseIncomplete", "UseDepth", "UseBudget"];
    for compat in [19, 22] {
        with_keys_in_compat(&src, compat, |ast, _| {
            let refs = &ast.written_refs;
            let mut untainted = 0;
            let mut closed_seen = std::collections::HashSet::new();
            for (id, key) in refs.subst_keys() {
                if key.kind != SubstKind::DefaultArg {
                    continue;
                }
                let name =
                    ast.decls.get(key.template).name().as_ident().map(|n| ast.symbols().as_str(n));
                match name {
                    Some("UseUntainted") => {
                        assert_eq!(key.unaccounted(), Some(0), "UseUntainted compat {compat}");
                        assert_eq!(refs.subst_misses(id), 0, "UseUntainted compat {compat}");
                        untainted += 1;
                    }
                    Some(n) if fail_closed.contains(&n) => {
                        assert_eq!(key.unaccounted(), Some(1), "{n} compat {compat}");
                        assert_eq!(refs.subst_misses(id), 1, "{n} compat {compat}");
                        closed_seen.insert(n);
                    }
                    _ => {}
                }
            }
            assert_eq!(untainted, 1, "compat {compat}");
            assert_eq!(closed_seen.len(), fail_closed.len(), "compat {compat}: {closed_seen:?}");
        });
    }
}

/// WP-4670 PR 5 ([temp.deduct.general]/8, [basic.lookup.argdep]):
/// repeating a failed `Alias` template after a newly declared ADL overload
/// changes an earlier row binding while failing at the same failure point.
/// Production `Skip` marks that key `diverged` (WP-4665); the shadow repeat
/// under `verify_written_refs` marks it the same way, so the verifier neither
/// fails valid C++ code, alters the `WrittenRefs` dump, nor reports a mismatch
/// that production already flags.
#[test]
fn shadow_failed_repeat_reports_without_failing_valid_cpp() {
    const SOURCE: &str = r"
namespace ns {
struct Tag {};
}

int first_fn(...);

template<class T> T&& declval();
template<class T> using Probe = decltype(first_fn(declval<T>()), second_fn(declval<T>()));

template<class T, class = Probe<T>> int check(int);
template<class T> long check(...);

long before_adl = check<ns::Tag>(0);

namespace ns {
int first_fn(Tag);
}

long after_adl = check<ns::Tag>(0);
static_assert(__is_same(decltype(before_adl), long));
static_assert(__is_same(decltype(after_adl), long));
";

    for clang_compat in [19, 22] {
        let run_case = |verify_written_refs: bool| {
            let sm = SourceManager::new();
            let file = sm.add_virtual("shadow_repeat.cpp", SOURCE.to_owned()).expect("loc");
            let interner = Arc::new(Interner::new());
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
            let opts = ParseOptions {
                std: kiln_lex::Std::Cxx20,
                clang_compat,
                written_refs: true,
                written_ref_keys: true,
                verify_written_refs,
                ..ParseOptions::default()
            };
            let target = Target::for_arch(Arch::X86_64);
            let tu =
                parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
            let diags = sink.take();
            assert!(
                diags.is_empty(),
                "compat {clang_compat} verify={verify_written_refs} unexpected diags: {diags:?}"
            );
            let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
            (dump, tu.shadow_failed_repeat_mismatches)
        };

        let (dump_off, mm_off) = run_case(false);
        let (dump_on, mm_on) = run_case(true);
        assert_eq!(
            dump_off, dump_on,
            "verifier must not alter WrittenRefs dump (compat {clang_compat})"
        );
        assert!(
            dump_on.lines().any(|l| l.starts_with("keys  key=alias:Probe@9:25<ns::Tag> rows=")
                && l.contains(" diverged")),
            "Probe<ns::Tag> must be diverged after the ADL repeat (compat {clang_compat}):\n{dump_on}"
        );
        assert!(mm_off.is_empty());
        assert!(
            mm_on.is_empty(),
            "production already flags Probe<ns::Tag> (compat {clang_compat}): {mm_on:?}"
        );
    }
}

/// WP-4670 PR 5 (F1): repeating a failed `Alias` that instantiates a class
/// template whose body runs a discarded function template deduction (and nested
/// failed partial match) reuses the cached class specialization on the second
/// attempt, omitting those `Deduction`/`PartialMatch` delegations; shadow
/// comparison treats that cached-reuse omission as consistent (0 mismatches)
/// while keeping the `WrittenRefs` dump byte-identical with the verifier on/off.
#[test]
fn shadow_failed_repeat_cached_class_reuse_has_zero_mismatches() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    const SOURCE: &str = r"
struct Tag {};
template<class T> T&& declval();

template<class T> auto inner_probe(T) -> typename T::no_such_member;
char inner_probe(...);

template<class T, class = void> struct InnerTrait { static constexpr int v = 1; };
template<class T> struct InnerTrait<T, typename T::no_such_type> { static constexpr int v = 2; };

template<class T> struct CachedBox {
    static constexpr int v = sizeof(inner_probe(declval<T>())) + InnerTrait<T>::v;
};

template<class T> using OuterFail = decltype(CachedBox<T>::v, missing_fn(declval<T>()));

template<class T, class = OuterFail<T>> int check(int);
template<class T> long check(...);

long r1 = check<Tag>(0);
long r2 = check<Tag>(0);
static_assert(__is_same(decltype(r1), long));
static_assert(__is_same(decltype(r2), long));
";

    for clang_compat in [19, 22] {
        let run_case = |verify_written_refs: bool| {
            let sm = SourceManager::new();
            let file = sm.add_virtual("shadow_cached_class.cpp", SOURCE.to_owned()).expect("loc");
            let interner = Arc::new(Interner::new());
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
            let opts = ParseOptions {
                std: kiln_lex::Std::Cxx20,
                clang_compat,
                written_refs: true,
                written_ref_keys: true,
                verify_written_refs,
                ..ParseOptions::default()
            };
            let target = Target::for_arch(Arch::X86_64);
            let tu =
                parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
            let diags = sink.take();
            assert!(
                diags.is_empty(),
                "compat {clang_compat} verify={verify_written_refs} unexpected diags: {diags:?}"
            );
            let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
            let outer_has_attempt_deleg =
                tu.ast.written_refs.subst_keys().any(|(id, k)| {
                    k.kind == SubstKind::Alias
                        && k.outcome == SubstOutcome::Failed
                        && tu
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .map(|s| tu.ast.symbols().as_str(s))
                            == Some("OuterFail")
                        && tu.ast.written_refs.subst_delegations(id).iter().any(|d| {
                            matches!(d.kind, SubstKind::Deduction | SubstKind::PartialMatch)
                        })
                });
            (dump, tu.shadow_failed_repeat_mismatches, outer_has_attempt_deleg)
        };

        let (dump_off, mm_off, has_deleg_off) = run_case(false);
        let (dump_on, mm_on, has_deleg_on) = run_case(true);
        assert!(has_deleg_off && has_deleg_on, "compat {clang_compat}:\n{dump_on}");
        assert_eq!(
            dump_off, dump_on,
            "verifier must not alter WrittenRefs dump (compat {clang_compat})"
        );
        assert!(mm_off.is_empty());
        assert!(
            mm_on.is_empty(),
            "cached class reuse must produce 0 shadow repeat mismatches (compat {clang_compat}): {mm_on:?}"
        );
    }
}

/// WP-4670 PR 5 (F2): an explicit-argument function template deduction whose
/// return type carries a still-dependent `::type` (or dependent alias /
/// multi-dependent `enable_if`) during `ExplicitArgSubstitution` did not
/// perform a lookup yet; rejecting at `Deduce` or delegating to a failed alias
/// at `Signature` must leave 0 `SpecMiss`es and `unaccounted=0` on every
/// `Deduction` key.
#[test]
fn explicit_arg_rejected_deduction_still_dependent_no_miss() {
    use kiln_ast::written_refs::SubstKind;

    const SOURCE: &str = r"
template<bool B, class T = void> struct EnableIf {};
template<class T> struct EnableIf<true, T> { using type = T; };
template<bool B, class T = void> using EnableIfT = typename EnableIf<B, T>::type;

template<int I, class T> struct Elem { using type = T; };
template<class T> struct Pair {};
template<class... Ts> struct Tuple {};

// Pattern 1: explicit-arg rejected deduction with dependent ::type in return type (std::get<0>(pair) vs tuple)
template<int I, class T> typename Elem<I, Pair<T>>::type& get_val(Pair<T>&);
template<int I, class... Ts> EnableIfT<(I >= sizeof...(Ts))> get_val(const Tuple<Ts...>&) = delete;
template<int I, class... Ts> int& get_val(Tuple<Ts...>&);

// Pattern 2: multi-dependent return type with explicit bool arg (std::__copy_move_a2)
template<class T> struct IsChar { static constexpr bool value = false; };
template<class T> struct Iter {};
template<bool Move, class T>
typename EnableIf<IsChar<T>::value, T*>::type copy_impl(Iter<T>, Iter<T>, T*);
template<bool Move, class In, class Out>
Out copy_impl(In, In, Out);

int& use_get(Tuple<int, long>& t) { return get_val<0>(t); }
char* use_copy(char* a, char* b, char* out) { return copy_impl<false>(a, b, out); }
";

    for clang_compat in [19, 22] {
        let sm = SourceManager::new();
        let file = sm.add_virtual("explicit_dep_ret.cpp", SOURCE.to_owned()).expect("loc");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            clang_compat,
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        drop(engine);
        let diags = sink.take();
        let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
        assert!(diags.is_empty(), "compat {clang_compat} unexpected diags: {diags:?}\n{dump}");
        assert!(
            tu.shadow_failed_repeat_mismatches.is_empty(),
            "compat {clang_compat} unexpected shadow mismatches: {:?}",
            tu.shadow_failed_repeat_mismatches
        );
        assert!(
            tu.ast.written_refs.spec_misses().is_empty(),
            "compat {clang_compat} unexpected spec misses:\n{dump}"
        );
        let mut deduce_count = 0usize;
        for (_, k) in tu.ast.written_refs.subst_keys() {
            if k.kind == SubstKind::Deduction {
                deduce_count += 1;
                assert_eq!(
                    k.unaccounted(),
                    Some(0),
                    "compat {clang_compat} deduction key unaccounted != 0:\n{dump}"
                );
            }
        }
        assert!(deduce_count >= 3, "compat {clang_compat} expected >= 3 deduce keys:\n{dump}");
    }
}

/// WP-4670 PR 5 (F6): when an explicit-argument deduction step carries a
/// still-dependent tail (`::type`, `::val`) whose qualifier prefix already
/// bound during that step (`Sel<0>::Inner`, `Sel<0>::Mem::Tm`), every bound
/// qualifier component MUST get a concrete row under the `Deduction` key
/// (never `unaccounted=0` without those rows), and a bound qualifier hidden
/// inside an unkeyed dependent alias must fail closed (`unaccounted >= 1` and
/// a `SpecMiss`).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers carry_qual_lookup2, carry_qual_member, and hidden-alias fail-closed cases"
)]
fn carry_qual_lookup2_and_carry_qual_member_record_bound_qualifier_rows() {
    use kiln_ast::written_refs::{SUBST_DEPENDENT, SubstKind, SubstOutcome};

    // Repro 1: `carry_qual_lookup2` (`Sel<I>::template Inner<U>::type`)
    const CARRY_QUAL_LOOKUP2: &str = r"
template<int I> struct Sel { template<class U> struct Inner { using type = U; }; };
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> typename Sel<I>::template Inner<U>::type& h(pr<U>&);
template<int I, class... T> int& h(tup<T...>&);
int& f(tup<int, long>& t) { return h<0>(t); }
";

    // Repro 2: `carry_qual_member` (`Sel<I>::Mem::template Tm<U>::type`) + expr carry
    const CARRY_QUAL_MEMBER: &str = r"
template<int I> struct Sel {
    struct Mem {
        template<class U> struct Tm {
            using type = U;
            static constexpr int val = 1;
        };
    };
};
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> typename Sel<I>::Mem::template Tm<U>::type& hm(pr<U>&);
template<int I, class... T> int& hm(tup<T...>&);
template<int I, class U> decltype(Sel<I>::Mem::template Tm<U>::val) he(pr<U>&);
template<int I, class... T> int he(tup<T...>&);
int& fm(tup<int, long>& t) { return hm<0>(t); }
int fe(tup<int, long>& t) { return he<0>(t); }
";

    // Dependent alias hiding a bound qualifier during explicit-arg carry -> fail closed!
    const HIDDEN_ALIAS_QUAL: &str = r"
template<int I> struct Sel { template<class U> struct Inner { using type = U; }; };
template<int I, class U> using Helper = typename Sel<I>::template Inner<U>::type;
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> Helper<I, U>& ha(pr<U>&);
template<int I, class... T> int& ha(tup<T...>&);
int& fa(tup<int, long>& t) { return ha<0>(t); }
";

    let run = |name: &str, src: &str, clang_compat: u32, verify_written_refs: bool| {
        let sm = SourceManager::new();
        let file = sm.add_virtual(name, src.to_owned()).expect("loc");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            clang_compat,
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs,
            ..ParseOptions::default()
        };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        drop(engine);
        let diags = sink.take();
        let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
        assert!(
            diags.is_empty(),
            "{name} compat {clang_compat} verify={verify_written_refs} diags: {diags:?}\n{dump}"
        );
        assert!(
            tu.shadow_failed_repeat_mismatches.is_empty(),
            "{name} compat {clang_compat} shadow mismatches: {:?}",
            tu.shadow_failed_repeat_mismatches
        );
        (tu, sm, dump)
    };

    for clang_compat in [19, 22] {
        // 1. carry_qual_lookup2: `'Inner'` gets a concrete row under the rejected Deduction key.
        let (_, _, dump_off) =
            run("carry_qual_lookup2.cpp", CARRY_QUAL_LOOKUP2, clang_compat, false);
        let (tu, sm, dump_on) =
            run("carry_qual_lookup2.cpp", CARRY_QUAL_LOOKUP2, clang_compat, true);
        assert_eq!(dump_off, dump_on, "carry_qual_lookup2 compat {clang_compat}");
        let refs = &tu.ast.written_refs;
        assert!(refs.spec_misses().is_empty(), "compat {clang_compat}:\n{dump_on}");
        let deduce_keys: Vec<_> = refs
            .subst_keys()
            .filter(|(_, k)| k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Rejected)
            .collect();
        assert_eq!(deduce_keys.len(), 1, "compat {clang_compat}:\n{dump_on}");
        let (kid, key) = deduce_keys[0];
        assert_eq!(key.unaccounted(), Some(0), "compat {clang_compat}:\n{dump_on}");
        let rows = refs.subst_rows(kid);
        assert!(
            rows.iter().any(|r| {
                r.entity.is_some()
                    && r.flags & SUBST_DEPENDENT == 0
                    && sm.span_text(refs.get(r.entry).range) == Some("Inner")
            }),
            "carry_qual_lookup2 must record concrete row for 'Inner' (compat {clang_compat}):\n{dump_on}"
        );

        // 2. carry_qual_member: BOTH `'Mem'` and `'Tm'` get concrete rows (type & expr).
        let (_, _, dump_off) = run("carry_qual_member.cpp", CARRY_QUAL_MEMBER, clang_compat, false);
        let (tu, sm, dump_on) = run("carry_qual_member.cpp", CARRY_QUAL_MEMBER, clang_compat, true);
        assert_eq!(dump_off, dump_on, "carry_qual_member compat {clang_compat}");
        let refs = &tu.ast.written_refs;
        assert!(refs.spec_misses().is_empty(), "compat {clang_compat}:\n{dump_on}");
        let deduce_keys: Vec<_> = refs
            .subst_keys()
            .filter(|(_, k)| k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Rejected)
            .collect();
        assert_eq!(deduce_keys.len(), 2, "compat {clang_compat}:\n{dump_on}");
        for (kid, key) in deduce_keys {
            assert_eq!(key.unaccounted(), Some(0), "compat {clang_compat}:\n{dump_on}");
            let rows = refs.subst_rows(kid);
            for expected in ["Mem", "Tm"] {
                assert!(
                    rows.iter().any(|r| {
                        r.entity.is_some()
                            && r.flags & SUBST_DEPENDENT == 0
                            && sm.span_text(refs.get(r.entry).range) == Some(expected)
                    }),
                    "carry_qual_member missing concrete row for '{expected}' (compat {clang_compat}):\n{dump_on}"
                );
            }
        }

        // 3. Dependent alias hiding a bound qualifier fails closed (never unaccounted=0 without row).
        let (_, _, dump_off) = run("hidden_alias_qual.cpp", HIDDEN_ALIAS_QUAL, clang_compat, false);
        let (tu, _, dump_on) = run("hidden_alias_qual.cpp", HIDDEN_ALIAS_QUAL, clang_compat, true);
        assert_eq!(dump_off, dump_on, "hidden_alias_qual compat {clang_compat}");
        let refs = &tu.ast.written_refs;
        assert!(
            !refs.spec_misses().is_empty(),
            "hidden bound qualifier inside dependent alias must fail closed with SpecMiss (compat {clang_compat}):\n{dump_on}"
        );
        for (_, k) in refs.subst_keys() {
            if k.kind == SubstKind::Deduction {
                assert!(
                    k.unaccounted().is_none_or(|n| n > 0),
                    "deduce key without bound-qualifier row must not claim unaccounted=0:\n{dump_on}"
                );
            }
        }
    }
}

/// WP-4670 PR 5 (F7): by-construction fail-closed still-dependent carry when a
/// member-access template name binds during explicit-argument substitution
/// (`ma4` and `dv<typename Sel<I>::Mem&>().template tm<U>(0)`). Because `tm`
/// bound in `Sel<0>::Mem` without recording a concrete keyed row
/// (`recorded < bound`), `'tm'` stays reached so the rejected `Deduction` key
/// charges `unaccounted=1` and preserves its `SpecMiss` (never failing open).
#[test]
fn still_dependent_carry_fails_closed_on_unrecorded_member_template_lookup() {
    use kiln_ast::written_refs::{SUBST_DEPENDENT, SubstKind, SubstOutcome};

    const MA4: &str = r"
template<int I> struct Sel { struct Mem { template<class U> int tm(int); }; };
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> decltype(typename Sel<I>::Mem().template tm<U>(0)) h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";

    const DV_REF: &str = r"
template<class T> T dv();
template<int I> struct Sel { struct Mem { template<class U> int tm(int); }; };
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> decltype(dv<typename Sel<I>::Mem&>().template tm<U>(0)) h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";

    let run = |name: &str, src: &str, clang_compat: u32, verify_written_refs: bool| {
        let sm = SourceManager::new();
        let file = sm.add_virtual(name, src.to_owned()).expect("loc");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            clang_compat,
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs,
            ..ParseOptions::default()
        };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        drop(engine);
        let diags = sink.take();
        let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
        assert!(
            diags.is_empty(),
            "{name} compat {clang_compat} verify={verify_written_refs} diags: {diags:?}\n{dump}"
        );
        assert!(
            tu.shadow_failed_repeat_mismatches.is_empty(),
            "{name} compat {clang_compat} shadow mismatches: {:?}",
            tu.shadow_failed_repeat_mismatches
        );
        (tu, sm, dump)
    };

    for clang_compat in [19, 22] {
        for (label, src) in [("ma4.cpp", MA4), ("ma4_dv_ref.cpp", DV_REF)] {
            let (_, _, dump_off) = run(label, src, clang_compat, false);
            let (tu, sm, dump_on) = run(label, src, clang_compat, true);
            assert_eq!(dump_off, dump_on, "{label} compat {clang_compat}");
            let refs = &tu.ast.written_refs;
            let deduce_keys: Vec<_> = refs
                .subst_keys()
                .filter(|(_, k)| {
                    k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Rejected
                })
                .collect();
            assert_eq!(deduce_keys.len(), 1, "{label} compat {clang_compat}:\n{dump_on}");
            let (kid, key) = deduce_keys[0];
            assert_eq!(
                key.unaccounted(),
                Some(1),
                "{label} must fail closed with unaccounted=1 (compat {clang_compat}):\n{dump_on}"
            );
            assert_eq!(
                refs.subst_misses(kid),
                1,
                "{label} must record 1 miss on deduce key (compat {clang_compat}):\n{dump_on}"
            );
            assert!(
                refs.subst_rows(kid).iter().any(|r| {
                    r.entity.is_some()
                        && r.flags & SUBST_DEPENDENT == 0
                        && sm.span_text(refs.get(r.entry).range) == Some("Mem")
                }),
                "{label} must keep concrete row for 'Mem' (compat {clang_compat}):\n{dump_on}"
            );
            assert!(
                refs.spec_misses().iter().any(|m| {
                    refs.iter()
                        .any(|(_, e)| e.range.lo == m.at && sm.span_text(e.range) == Some("tm"))
                }),
                "{label} must keep SpecMiss at 'tm' (compat {clang_compat}):\n{dump_on}"
            );
        }
    }
}

fn parse_written_refs_checked(
    name: &str,
    src: &str,
    clang_compat: u32,
    verify_written_refs: bool,
) -> (kiln_parse::ParsedTu, SourceManager, String) {
    let sm = SourceManager::new();
    let file = sm.add_virtual(name, src.to_owned()).expect("loc");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx20,
        clang_compat,
        written_refs: true,
        written_ref_keys: true,
        verify_written_refs,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    drop(engine);
    let diags = sink.take();
    let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
    assert!(
        diags.is_empty(),
        "{name} compat {clang_compat} verify={verify_written_refs} diags: {diags:?}\n{dump}"
    );
    assert!(
        tu.shadow_failed_repeat_mismatches.is_empty(),
        "{name} compat {clang_compat} shadow mismatches: {:?}",
        tu.shadow_failed_repeat_mismatches
    );
    (tu, sm, dump)
}

/// WP-4761 (F8, `[over.ref]/1`, `[temp.deduct.general]/8`): sibling
/// still-dependent carries on one member access (`'tm'` and `'->'`) must stay
/// independent when overloaded `operator->` resolves during explicit-argument
/// substitution (`arrowop`, chained `P1 -> P2 -> Mem*`, and alias route
/// `aliasB`), so `'->'` is never dropped after `'tm'` keeps its own miss.
#[test]
fn wp4761_sibling_arrow_member_carries_fail_closed() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    const ARROWOP: &str = r"
template<class T> T dv();
template<int I> struct Sel { struct Mem { template<class U> int tm(int); }; struct P { Mem* operator->(); }; };
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> decltype(dv<typename Sel<I>::P&>()->template tm<U>(0)) h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";
    const ARROWOP_CHAIN: &str = r"
template<class T> T dv();
template<int I> struct Sel {
  struct Mem { template<class U> int tm(int); };
  struct P2 { Mem* operator->(); };
  struct P1 { P2 operator->(); };
};
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> decltype(dv<typename Sel<I>::P1&>()->template tm<U>(0)) h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";
    const ALIAS_B: &str = r"
template<class T> T dv();
template<int I> struct Sel { struct Mem { template<class U> int tm(int); }; struct P { Mem* operator->(); }; };
template<int I, class U> using A = decltype(dv<typename Sel<I>::P&>()->template tm<U>(0));
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> A<I, U> h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";

    let has_miss = |tu: &kiln_parse::ParsedTu, sm: &SourceManager, tok: &str| {
        let refs = &tu.ast.written_refs;
        refs.spec_misses().iter().any(|m| {
            refs.iter().any(|(_, e)| e.range.lo == m.at && sm.span_text(e.range) == Some(tok))
        })
    };

    for clang_compat in [19, 22] {
        for (label, src) in [("arrowop.cpp", ARROWOP), ("arrowop_chain.cpp", ARROWOP_CHAIN)] {
            let (_, _, off) = parse_written_refs_checked(label, src, clang_compat, false);
            let (tu, sm, on) = parse_written_refs_checked(label, src, clang_compat, true);
            assert_eq!(off, on, "{label} compat {clang_compat}");
            let refs = &tu.ast.written_refs;
            let deduce: Vec<_> = refs
                .subst_keys()
                .filter(|(_, k)| {
                    k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Rejected
                })
                .collect();
            assert_eq!(deduce.len(), 1, "{label} compat {clang_compat}:\n{on}");
            let (kid, key) = deduce[0];
            assert_eq!(key.unaccounted(), Some(2), "{label} compat {clang_compat}:\n{on}");
            assert_eq!(refs.subst_misses(kid), 2, "{label} compat {clang_compat}:\n{on}");
            assert!(has_miss(&tu, &sm, "->"), "{label} missing '->' miss:\n{on}");
            assert!(has_miss(&tu, &sm, "tm"), "{label} missing 'tm' miss:\n{on}");
        }

        let (_, _, off) = parse_written_refs_checked("aliasB.cpp", ALIAS_B, clang_compat, false);
        let (tu, sm, on) = parse_written_refs_checked("aliasB.cpp", ALIAS_B, clang_compat, true);
        assert_eq!(off, on, "aliasB compat {clang_compat}");
        assert!(has_miss(&tu, &sm, "->"), "aliasB missing '->' miss:\n{on}");
        assert!(has_miss(&tu, &sm, "tm"), "aliasB missing 'tm' miss:\n{on}");
    }
}

fn count_concrete_arrow_rows(
    tu: &kiln_parse::ParsedTu,
    sm: &SourceManager,
    kid: kiln_ast::written_refs::SubstKeyId,
) -> usize {
    use kiln_ast::written_refs::SUBST_DEPENDENT;
    let refs = &tu.ast.written_refs;
    refs.subst_rows(kid)
        .iter()
        .filter(|r| {
            r.entity.is_some()
                && r.flags & SUBST_DEPENDENT == 0
                && sm.span_text(refs.get(r.entry).range) == Some("->")
        })
        .count()
}

/// WP-4761 (F9, `[over.ref]/1`, `[expr.prim.id.dtor]`,
/// `[temp.deduct.general]/8`): overloaded `operator->` resolved during
/// explicit-argument substitution of a pseudo-destructor (`->~U()`, single and
/// chained `P1 -> P2 -> Mem*`, plus ADL route) records concrete keyed `'->'`
/// rows; removing `operator->` fails at `'->'` with
/// `sema_member_reference_suggestion`.
#[test]
fn wp4761_arrow_pseudo_dtor_single_chain_adl_and_noop() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};
    use kiln_diag::DiagId;

    const ARROWDTOR: &str = r"
template<class T> T dv();
template<int I> struct Sel { struct Mem {}; struct P { Mem* operator->(); }; };
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> decltype(dv<typename Sel<I>::P&>()->~U()) h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";
    const ARROWDTOR_NOOP: &str = r"
template<class T> T dv();
template<int I> struct Sel { struct Mem {}; struct P {}; };
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> decltype(dv<typename Sel<I>::P&>()->~U()) h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";
    const ARROWDTOR_CHAIN: &str = r"
template<class T> T dv();
template<int I> struct Sel {
  struct Mem {};
  struct P2 { Mem* operator->(); };
  struct P1 { P2 operator->(); };
};
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> decltype(dv<typename Sel<I>::P1&>()->~U()) h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";
    const ARROWDTOR_ADL: &str = r"
namespace ns {
  template<int I> struct Tag {};
  template<int I> struct Mem {};
  template<int I> struct P { Mem<I>* operator->(); };
  template<int I> P<I>& pick(Tag<I>);
}
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> decltype(pick(ns::Tag<I>{})->~U()) h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";

    for clang_compat in [19, 22] {
        for (label, src, expect_arrows) in [
            ("arrowdtor.cpp", ARROWDTOR, 1usize),
            ("arrowdtor_chain.cpp", ARROWDTOR_CHAIN, 2),
            ("arrowdtor_adl.cpp", ARROWDTOR_ADL, 1),
        ] {
            let (_, _, off) = parse_written_refs_checked(label, src, clang_compat, false);
            let (tu, sm, on) = parse_written_refs_checked(label, src, clang_compat, true);
            assert_eq!(off, on, "{label} compat {clang_compat}");
            let refs = &tu.ast.written_refs;
            let deduce: Vec<_> = refs
                .subst_keys()
                .filter(|(_, k)| {
                    k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Rejected
                })
                .collect();
            assert_eq!(deduce.len(), 1, "{label} compat {clang_compat}:\n{on}");
            let (kid, key) = deduce[0];
            assert_eq!(key.unaccounted(), Some(0), "{label} compat {clang_compat}:\n{on}");
            assert_eq!(count_concrete_arrow_rows(&tu, &sm, kid), expect_arrows, "{label}:\n{on}");
            assert!(refs.spec_misses().is_empty(), "{label} unexpected miss:\n{on}");
        }

        let (_, _, off) =
            parse_written_refs_checked("arrowdtor_noop.cpp", ARROWDTOR_NOOP, clang_compat, false);
        let (tu, sm, on) =
            parse_written_refs_checked("arrowdtor_noop.cpp", ARROWDTOR_NOOP, clang_compat, true);
        assert_eq!(off, on, "arrowdtor_noop compat {clang_compat}");
        let refs = &tu.ast.written_refs;
        let failed: Vec<_> = refs
            .subst_keys()
            .filter(|(_, k)| k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Failed)
            .collect();
        assert_eq!(failed.len(), 1, "arrowdtor_noop:\n{on}");
        let (fk, fk_info) = failed[0];
        assert_eq!(fk_info.unaccounted(), Some(0), "arrowdtor_noop:\n{on}");
        let sf = refs.subst_fail(fk).expect("subst_fail");
        assert_eq!(
            sf.reason.diag(),
            Some(DiagId::sema_member_reference_suggestion),
            "arrowdtor_noop:\n{on}"
        );
        assert_eq!(sm.span_text(refs.get(sf.entry.expect("at")).range), Some("->"));
    }
}

/// WP-4761 (F9, `[over.ref]/1`, `[expr.prim.id.dtor]`,
/// `[temp.deduct.general]/8`): alias-template route, cache order (accepted
/// scalar pseudo-destructor call before and after rejected deduction), and a
/// regression guard for conversion-function member access (`ARROWCONV`) through
/// overloaded `operator->` all record concrete keyed `'->'` rows.
#[test]
fn wp4761_arrow_pseudo_dtor_alias_cache_and_conv() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    const ARROWDTOR_ALIAS: &str = r"
template<class T> T dv();
template<int I> struct Sel { struct Mem {}; struct P { Mem* operator->(); }; };
template<int I, class U> using A = decltype(dv<typename Sel<I>::P&>()->~U());
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> A<I, U> h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";
    const ARROWDTOR_CACHE: &str = r"
template<class T> T dv();
template<int I> struct Sel { struct P { int* operator->(); }; };
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> decltype(dv<typename Sel<I>::P&>()->~U()) h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f1(tup<int, long>& t, pr<int>& p) { h<0>(p); return h<0>(t); }
int f2(tup<int, long>& t, pr<int>& p) { int r = h<1>(t); h<1>(p); return r; }
";
    // Regression guard (already passed on base): concrete conversion-function
    // member access through overloaded `operator->` keeps its concrete `'->'` row.
    const ARROWCONV: &str = r"
template<class T> T dv();
template<int I> struct Sel { struct Mem { operator int(); }; struct P { Mem* operator->(); }; };
template<class T> struct pr {};
template<class... T> struct tup {};
template<int I, class U> decltype(dv<typename Sel<I>::P&>()->operator int(), dv<U>()) h(pr<U>&);
template<int I, class... T> int h(tup<T...>&);
int f(tup<int, long>& t) { return h<0>(t); }
";

    for clang_compat in [19, 22] {
        let (_, _, off) =
            parse_written_refs_checked("arrowdtor_alias.cpp", ARROWDTOR_ALIAS, clang_compat, false);
        let (tu, sm, on) =
            parse_written_refs_checked("arrowdtor_alias.cpp", ARROWDTOR_ALIAS, clang_compat, true);
        assert_eq!(off, on, "arrowdtor_alias compat {clang_compat}");
        let refs = &tu.ast.written_refs;
        let alias_keys: Vec<_> =
            refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Alias).collect();
        assert_eq!(alias_keys.len(), 1, "arrowdtor_alias:\n{on}");
        assert_eq!(alias_keys[0].1.unaccounted(), Some(0), "arrowdtor_alias:\n{on}");
        assert_eq!(
            count_concrete_arrow_rows(&tu, &sm, alias_keys[0].0),
            1,
            "arrowdtor_alias:\n{on}"
        );

        let (_, _, off) =
            parse_written_refs_checked("arrowdtor_cache.cpp", ARROWDTOR_CACHE, clang_compat, false);
        let (tu, sm, on) =
            parse_written_refs_checked("arrowdtor_cache.cpp", ARROWDTOR_CACHE, clang_compat, true);
        assert_eq!(off, on, "arrowdtor_cache compat {clang_compat}");
        let refs = &tu.ast.written_refs;
        let deduce: Vec<_> = refs
            .subst_keys()
            .filter(|(_, k)| k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Rejected)
            .collect();
        assert_eq!(deduce.len(), 2, "arrowdtor_cache:\n{on}");
        for (kid, key) in deduce {
            assert_eq!(key.unaccounted(), Some(0), "arrowdtor_cache:\n{on}");
            assert_eq!(count_concrete_arrow_rows(&tu, &sm, kid), 1, "arrowdtor_cache:\n{on}");
        }

        let (_, _, off) =
            parse_written_refs_checked("arrowconv.cpp", ARROWCONV, clang_compat, false);
        let (tu, sm, on) =
            parse_written_refs_checked("arrowconv.cpp", ARROWCONV, clang_compat, true);
        assert_eq!(off, on, "arrowconv compat {clang_compat}");
        let refs = &tu.ast.written_refs;
        let deduce: Vec<_> = refs
            .subst_keys()
            .filter(|(_, k)| k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Rejected)
            .collect();
        assert_eq!(deduce.len(), 1, "arrowconv:\n{on}");
        assert_eq!(count_concrete_arrow_rows(&tu, &sm, deduce[0].0), 1, "arrowconv:\n{on}");
    }
}

/// WP-4742: `WrittenRefs::subst_region(ast, id)` gives every reached and failed
/// entry of a `SubstKind::Deduction` key an exact, stable pattern-relative
/// coordinate across the function template's declaration pattern:
/// WP-4742 ([temp.deduct]/7-8, [temp.deduct.call], [temp.arg.explicit],
/// [temp.constr.decl], [except.spec]/13, [dcl.fct]/22): pattern-relative
/// coordinates for `SubstKind::Deduction` keys.
/// 1. Leading return type failure (repro + namespace relocation equivalence),
/// 2. Reached-and-succeeded entries (in both `Failed` and `Rejected` keys),
/// 3. SFINAE failure in a parameter type (preserving parameter index and
///    excluding default function arguments),
/// 4. SFINAE failure in a trailing return type,
/// 5. Deduction failure inside a default template argument (single decl and
///    redeclaration) plus template-parameter-list `NttpType` / `TtpParams`,
/// 6. Trailing `requires` clause (without disrupting `Satisfaction`) and
///    `noexcept` specifier (free, member late-parsed, and local-scope SFINAE)
///    plus conditional `explicit(...)`,
/// 7. Stability across repeated deductions,
/// 8. Mixed explicit template-head + abbreviated `C auto` parameters fail
///    closed on `Satisfaction` (`unaccounted=?`, no spurious `foreign`).
#[test]
#[allow(clippy::too_many_lines, reason = "covers all Deduction pattern-relative coordinate parts")]
fn deduction_pattern_relative_coordinates() {
    use kiln_ast::written_refs::{DeductionStep, RegionPart, SubstKind, SubstOutcome};

    let coord_of = |ast: &kiln_ast::Ast,
                    sm: &SourceManager,
                    id: kiln_ast::written_refs::SubstKeyId,
                    target: kiln_ast::written_refs::WrittenRefId|
     -> (RegionPart, u16, usize, String) {
        let refs = &ast.written_refs;
        let region: Vec<_> = refs.subst_region(ast, id).collect();
        let mut ord = 0usize;
        for &(entry, part, idx) in &region {
            if entry == target {
                let text = sm.span_text(refs.get(entry).range).unwrap_or("?").to_owned();
                return (part, idx, ord, text);
            }
            if region
                .iter()
                .find(|&&(e, _, _)| e == target)
                .is_some_and(|&(_, tp, ti)| tp == part && ti == idx)
            {
                ord += 1;
            }
        }
        panic!("entry {} not found in subst_region for key {}", target.index(), id.index());
    };

    let region_coords = |ast: &kiln_ast::Ast,
                         sm: &SourceManager,
                         id: kiln_ast::written_refs::SubstKeyId|
     -> Vec<(RegionPart, u16, String)> {
        let refs = &ast.written_refs;
        refs.subst_region(ast, id)
            .map(|(entry, part, idx)| {
                let text = sm.span_text(refs.get(entry).range).unwrap_or("?").to_owned();
                (part, idx, text)
            })
            .collect()
    };

    let name_of = |ast: &kiln_ast::Ast, d: kiln_ast::DeclId| -> String {
        ast.decls
            .get(d)
            .name()
            .as_ident()
            .map_or_else(String::new, |s| ast.symbols().as_str(s).to_owned())
    };

    // 1 + 7: Repro (`Failed` at `T::member`) + repeated deductions + namespace relocation.
    let repro_src = "\
struct X {};
namespace from {
template<class T> typename T::member pick(T) { return 1; }
long pick(...) { return 0; }
}
namespace to {
template<class T> typename T::member pick(T) { return 1; }
long pick(...) { return 0; }
}
int use() {
  return from::pick(X{}) + from::pick(X{}) + to::pick(X{}) + to::pick(X{});
}
";
    for compat in [19, 22] {
        with_keys_in_compat(repro_src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            let ded: Vec<_> =
                refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Deduction).collect();
            assert_eq!(ded.len(), 2, "compat={compat}\n{dump}");
            let mut coords = Vec::new();
            for (id, key) in ded {
                assert_eq!(key.outcome, SubstOutcome::Failed, "{dump}");
                assert_eq!(key.unaccounted(), Some(0), "{dump}");
                assert!(!refs.subst_diverged(id), "repeated deductions must not diverge\n{dump}");
                let rows = refs.subst_rows(id);
                assert_eq!(rows.len(), 1, "{dump}");
                let fail_entry = refs.subst_fail(id).and_then(|f| f.entry).expect("fail entry");
                assert_eq!(fail_entry, rows[0].entry);
                let c = coord_of(ast, sm, id, fail_entry);
                assert_eq!(c, (RegionPart::ReturnType, 0, 0, "member".to_owned()), "{dump}");
                coords.push(region_coords(ast, sm, id));
            }
            assert_eq!(coords[0], coords[1], "relocated templates must share exact coordinates");
        });
    }

    // 2 + 3 + 4: Reached-and-succeeded entries (Failed + Rejected), parameter-type failure
    // (with default function arg excluded), and trailing return type failure.
    let sig_src = "\
struct X {};
struct HasOk { using ok = int; };
template<class T> struct rr { using type = T; };
template<class T> struct rr<T &> { using type = T; };

// Parameter 0 succeeds (`ok`), trailing return type fails (`missing`).
template<class T> auto trail_fail(T, typename T::ok) -> typename T::missing;
long trail_fail(...);

// Parameter 1 fails (`pbad`), default function arg (`T::ignored_def`) is excluded from ParamType.
template<class T> int param_fail(T, typename T::pbad * = T::ignored_def);
long param_fail(...);

// Reached-and-succeeded in a Rejected Deduction key (`rr<T>::type`).
template<class T> T &&fwd_fn(typename rr<T>::type &t) { return static_cast<T &&>(t); }
template<class T> T &&fwd_fn(typename rr<T>::type &&t) { return static_cast<T &&>(t); }

long use() {
  double d = 0;
  fwd_fn<double &>(d);
  return trail_fail(HasOk{}, 0) + param_fail(X{});
}
";
    for compat in [19, 22] {
        with_keys_in_compat(sig_src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            let mut saw_trail = false;
            let mut saw_param = false;
            let mut saw_fwd = false;
            for (id, key) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Deduction) {
                assert_eq!(key.unaccounted(), Some(0), "{dump}");
                match name_of(ast, key.template).as_str() {
                    "trail_fail" => {
                        saw_trail = true;
                        assert_eq!(key.outcome, SubstOutcome::Failed, "{dump}");
                        assert_eq!(
                            region_coords(ast, sm, id),
                            vec![
                                (RegionPart::ParamType, 1, "ok".to_owned()),
                                (RegionPart::ReturnType, 0, "missing".to_owned()),
                            ],
                            "{dump}"
                        );
                        let rows = refs.subst_rows(id);
                        assert_eq!(rows.len(), 2, "{dump}");
                        let ok_row = rows.iter().find(|r| r.entity.is_some()).expect("ok row");
                        let fail_entry =
                            refs.subst_fail(id).and_then(|f| f.entry).expect("fail entry");
                        assert_eq!(
                            coord_of(ast, sm, id, ok_row.entry),
                            (RegionPart::ParamType, 1, 0, "ok".to_owned())
                        );
                        assert_eq!(
                            coord_of(ast, sm, id, fail_entry),
                            (RegionPart::ReturnType, 0, 0, "missing".to_owned())
                        );
                    }
                    "param_fail" => {
                        saw_param = true;
                        assert_eq!(key.outcome, SubstOutcome::Failed, "{dump}");
                        // Default function argument `T::ignored_def` must NOT appear in ParamType.
                        assert_eq!(
                            region_coords(ast, sm, id),
                            vec![(RegionPart::ParamType, 1, "pbad".to_owned())],
                            "{dump}"
                        );
                        let fail_entry =
                            refs.subst_fail(id).and_then(|f| f.entry).expect("fail entry");
                        assert_eq!(
                            coord_of(ast, sm, id, fail_entry),
                            (RegionPart::ParamType, 1, 0, "pbad".to_owned())
                        );
                    }
                    "fwd_fn" => {
                        saw_fwd = true;
                        assert_eq!(key.outcome, SubstOutcome::Rejected, "{dump}");
                        let rows = refs.subst_rows(id);
                        assert_eq!(rows.len(), 1, "{dump}");
                        assert!(rows[0].entity.is_some(), "{dump}");
                        assert_eq!(
                            coord_of(ast, sm, id, rows[0].entry),
                            (RegionPart::ParamType, 0, 0, "type".to_owned())
                        );
                    }
                    other => panic!("unexpected Deduction key for {other}\n{dump}"),
                }
            }
            assert!(saw_trail && saw_param && saw_fwd, "compat={compat}\n{dump}");
        });
    }

    // 5: Default template argument failure (direct + redeclared), plus NttpType & TtpParams.
    let head_src = "\
struct X {};
struct HasOk { using ok = int; };
template<class T, class U = typename T::def_bad> int def_direct(T);
long def_direct(...);

template<class T, class U> int def_redecl(T);
template<class T, class U = typename T::redecl_bad> int def_redecl(T);
long def_redecl(...);

template<class T, typename T::nttp_bad N> int nttp_fail(T);
template<class, int> long nttp_fail(...);

template<int N> struct Box {};
template<class T, template<typename T::ok> class C> typename T::ret_bad ttp_fn(T, C<0>);
long ttp_fn(...);

long use() {
  return def_direct(X{}) + def_redecl(X{}) + nttp_fail<X, 0>(X{}) + ttp_fn(HasOk{}, Box<0>{});
}
";
    for compat in [19, 22] {
        with_keys_in_compat(head_src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            // Function template default args stay on the Deduction key, never DefaultArg keys.
            assert!(
                !refs.subst_keys().any(|(_, k)| k.kind == SubstKind::DefaultArg),
                "function template defaults must not create DefaultArg keys\n{dump}"
            );
            let mut seen = std::collections::HashSet::new();
            for (id, key) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Deduction) {
                assert_eq!(key.outcome, SubstOutcome::Failed, "{dump}");
                let tname = name_of(ast, key.template);
                // WP-4720: a failure in a non-type template parameter's type is
                // recorded on a child `NttpType` key the `Deduction` key delegates to.
                let fail_key = if tname == "nttp_fail" {
                    refs.subst_delegations(id)
                        .iter()
                        .find_map(|&d| {
                            (d.kind == SubstKind::NttpType)
                                .then(|| refs.subst_delegation_key(d))
                                .flatten()
                        })
                        .expect("NttpType delegation")
                } else {
                    id
                };
                let fail_entry =
                    refs.subst_fail(fail_key).and_then(|f| f.entry).expect("fail entry");
                let extra = key.deduction().expect("DeductionExtra");
                match tname.as_str() {
                    "def_direct" => {
                        assert_eq!(key.unaccounted(), Some(0), "{dump}");
                        assert_eq!(extra.step, DeductionStep::Default, "{dump}");
                        assert_eq!(extra.index, 1, "{dump}");
                        assert_eq!(
                            coord_of(ast, sm, id, fail_entry),
                            (RegionPart::DefaultArg, 1, 0, "def_bad".to_owned())
                        );
                    }
                    "def_redecl" => {
                        assert_eq!(key.unaccounted(), Some(0), "{dump}");
                        assert_eq!(extra.step, DeductionStep::Default, "{dump}");
                        assert_eq!(extra.index, 1, "{dump}");
                        assert_eq!(
                            coord_of(ast, sm, id, fail_entry),
                            (RegionPart::DefaultArg, 1, 0, "redecl_bad".to_owned())
                        );
                    }
                    "nttp_fail" => {
                        assert_eq!(key.unaccounted(), Some(0), "{dump}");
                        assert_eq!(extra.step, DeductionStep::Explicit, "{dump}");
                        assert_eq!(extra.index, 1, "{dump}");
                        assert_eq!(
                            coord_of(ast, sm, fail_key, fail_entry),
                            (RegionPart::NttpType, 1, 0, "nttp_bad".to_owned())
                        );
                    }
                    "ttp_fn" => {
                        assert_eq!(extra.step, DeductionStep::Signature, "{dump}");
                        assert_eq!(
                            region_coords(ast, sm, id),
                            vec![
                                (RegionPart::TtpParams, 1, "ok".to_owned()),
                                (RegionPart::ReturnType, 0, "ret_bad".to_owned()),
                            ],
                            "{dump}"
                        );
                        assert_eq!(
                            coord_of(ast, sm, id, fail_entry),
                            (RegionPart::ReturnType, 0, 0, "ret_bad".to_owned())
                        );
                    }
                    other => panic!("unexpected Deduction key for {other}\n{dump}"),
                }
                seen.insert(tname);
            }
            assert_eq!(seen.len(), 4, "compat={compat}: {seen:?}\n{dump}");
        });
    }

    // 6: Trailing `requires`, `noexcept` (free, member late-parsed, and local-scope SFINAE),
    // and conditional `explicit(...)`.
    let clauses_src = "\
struct X {};
struct Good { using ok = int; static constexpr bool req_ok = false; };

// Trailing requires + default arg evidence -> Deduction delegates to Satisfaction.
template<class T, class = typename T::ok>
int req_fn(T) requires (T::req_ok);
long req_fn(...);

// Free function template with deferred noexcept(T::noex).
template<class T> typename T::ret_bad free_noex(T) noexcept(T::noex);
long free_noex(...);

// Member function template with late-parsed noexcept(T::mem_noex).
struct S {
  template<class T> typename T::mem_bad mem_noex(T) noexcept(T::mem_noex);
  static long mem_noex(...);
};

// Conditional explicit(...) on a constructor template (Post rejection).
template<class T> struct Trait { static constexpr bool flag = true; };
template<class T> struct CtorBox {
  CtorBox() = default;
  CtorBox(const CtorBox &) = default;
  template<class U> explicit(!Trait<U>::flag) CtorBox(CtorBox<U> &&) {}
};

// Generic lambda in local scope where noexcept(T::local_noex) fails in SFINAE.
template<class F, class T> auto call_lam(F f, T t) -> decltype(f(t));
long call_lam(...);

long use(const CtorBox<int> &box) {
  auto lam = []<class T>(T) noexcept(T::local_noex) { return 1; };
  CtorBox<int> copy(static_cast<const CtorBox<int> &&>(box));
  (void)copy;
  S s;
  return req_fn(Good{}) + free_noex(X{}) + s.mem_noex(X{}) + call_lam(lam, X{});
}
";
    for compat in [19, 22] {
        with_keys_in_compat(clauses_src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            let mut saw_req = false;
            let mut saw_free_noex = false;
            let mut saw_mem_noex = false;
            let mut saw_local_noex = false;
            let mut saw_explicit = false;
            for (id, key) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Deduction) {
                assert_eq!(key.unaccounted(), Some(0), "{dump}");
                let tname = name_of(ast, key.template);
                match tname.as_str() {
                    "call_lam" => {}
                    "req_fn" => {
                        saw_req = true;
                        assert_eq!(key.outcome, SubstOutcome::Failed, "{dump}");
                        assert_eq!(
                            region_coords(ast, sm, id),
                            vec![
                                (RegionPart::DefaultArg, 1, "ok".to_owned()),
                                (RegionPart::Constraint, 0, "req_ok".to_owned()),
                            ],
                            "{dump}"
                        );
                        // Verify delegated Satisfaction key still sees ONLY Constraint.
                        let sat_id = refs
                            .subst_delegations(id)
                            .iter()
                            .find_map(|&d| {
                                (d.kind == SubstKind::Satisfaction)
                                    .then(|| refs.subst_delegation_key(d))
                                    .flatten()
                            })
                            .expect("Satisfaction delegation");
                        assert_eq!(
                            region_coords(ast, sm, sat_id),
                            vec![(RegionPart::Constraint, 0, "req_ok".to_owned())],
                            "{dump}"
                        );
                    }
                    "free_noex" => {
                        saw_free_noex = true;
                        assert_eq!(
                            region_coords(ast, sm, id),
                            vec![
                                (RegionPart::ReturnType, 0, "ret_bad".to_owned()),
                                (RegionPart::Noexcept, 0, "noex".to_owned()),
                            ],
                            "{dump}"
                        );
                        let fail_entry =
                            refs.subst_fail(id).and_then(|f| f.entry).expect("fail entry");
                        assert_eq!(
                            coord_of(ast, sm, id, fail_entry),
                            (RegionPart::ReturnType, 0, 0, "ret_bad".to_owned())
                        );
                    }
                    "mem_noex" => {
                        saw_mem_noex = true;
                        assert_eq!(
                            region_coords(ast, sm, id),
                            vec![
                                (RegionPart::ReturnType, 0, "mem_bad".to_owned()),
                                (RegionPart::Noexcept, 0, "mem_noex".to_owned()),
                            ],
                            "{dump}"
                        );
                        let fail_entry =
                            refs.subst_fail(id).and_then(|f| f.entry).expect("fail entry");
                        assert_eq!(
                            coord_of(ast, sm, id, fail_entry),
                            (RegionPart::ReturnType, 0, 0, "mem_bad".to_owned())
                        );
                    }
                    "" => {
                        let rc = region_coords(ast, sm, id);
                        if rc == vec![(RegionPart::Noexcept, 0, "local_noex".to_owned())] {
                            // Generic lambda `operator()` template failing in `noexcept(...)`.
                            saw_local_noex = true;
                            assert_eq!(key.outcome, SubstOutcome::Failed, "{dump}");
                            let fail_entry =
                                refs.subst_fail(id).and_then(|f| f.entry).expect("fail entry");
                            assert_eq!(
                                coord_of(ast, sm, id, fail_entry),
                                (RegionPart::Noexcept, 0, 0, "local_noex".to_owned())
                            );
                        } else {
                            // Constructor template `CtorBox::CtorBox` with conditional `explicit(...)`.
                            saw_explicit = true;
                            assert_eq!(key.outcome, SubstOutcome::Rejected, "{dump}");
                            assert_eq!(
                                rc,
                                vec![
                                    (RegionPart::Explicit, 0, "flag".to_owned()),
                                    (RegionPart::Explicit, 0, "!".to_owned()),
                                ],
                                "{dump}"
                            );
                            let rows = refs.subst_rows(id);
                            assert_eq!(rows.len(), 2, "{dump}");
                            assert_eq!(
                                coord_of(ast, sm, id, rows[0].entry),
                                (RegionPart::Explicit, 0, 0, "flag".to_owned())
                            );
                            assert_eq!(
                                coord_of(ast, sm, id, rows[1].entry),
                                (RegionPart::Explicit, 0, 1, "!".to_owned())
                            );
                        }
                    }
                    other => panic!("unexpected Deduction key for {other}\n{dump}"),
                }
            }
            assert!(
                saw_req && saw_free_noex && saw_mem_noex && saw_local_noex && saw_explicit,
                "compat={compat}\n{dump}"
            );
        });
    }

    // 8: Mixed explicit template-head + invented abbreviated `C auto`
    // parameters ([dcl.fct]/22, [temp.constr.decl]/3): Satisfaction must fail
    // closed (`unaccounted=?`, zero foreign rows) rather than claiming
    // completeness over only the explicit head's `requires`-clause, while the
    // explicit parameter spelling keeps `unaccounted=1` + `unaccounted-silent`.
    let mixed_head_src = "\
template<class T> concept C = sizeof(T) > 1;
template<class T, class U> concept D = sizeof(T) == sizeof(U);
struct Y { using x = long; };
struct Z {};

template<class T> requires C<T>
int mixed(T, C auto, D<typename T::x> auto) { return 1; }
long mixed(...) { return 0; }

template<class T, C A, D<typename T::x> B> requires C<T>
int explicit_form(T, A, B) { return 1; }
long explicit_form(...) { return 0; }

long use() {
  return mixed(Y{}, char{}, 1L)
       + mixed(Y{}, 1L, 1L)
       + mixed(Z{}, 1L, 1L)
       + explicit_form(Y{}, char{}, 1L);
}
";
    for compat in [19, 22] {
        with_keys_in_compat(mixed_head_src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            let mut mixed_sat = 0usize;
            let mut explicit_sat = 0usize;
            for (id, key) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Satisfaction) {
                match name_of(ast, key.template).as_str() {
                    "mixed" => {
                        mixed_sat += 1;
                        assert_eq!(
                            key.unaccounted(),
                            None,
                            "mixed explicit+abbreviated head must withhold Satisfaction account (compat={compat})\n{dump}"
                        );
                        assert!(
                            !refs.has_subst_region_for(key.template, SubstKind::Satisfaction),
                            "mixed head must not carry a partial Constraint region\n{dump}"
                        );
                        assert_eq!(
                            refs.subst_foreign(id),
                            0,
                            "withheld Satisfaction key must not report foreign rows\n{dump}"
                        );
                    }
                    "explicit_form" => {
                        explicit_sat += 1;
                        assert_eq!(
                            key.unaccounted(),
                            Some(1),
                            "explicit spelling must keep unaccounted=1 (compat={compat})\n{dump}"
                        );
                        assert!(dump.contains("unaccounted-silent="), "{dump}");
                    }
                    _ => {}
                }
            }
            assert_eq!(mixed_sat, 3, "compat={compat}\n{dump}");
            assert_eq!(explicit_sat, 1, "compat={compat}\n{dump}");
        });
    }
}

/// WP-4742 ([temp.param], [temp.deduct]/7): a function template whose
/// declaration pattern produces more than `u16::MAX` region spans (e.g.
/// 66,000 template parameters with dependent defaults) withholds its region
/// cleanly instead of panicking.
#[test]
fn deduction_region_withheld_past_u16_span_limit() {
    use std::fmt::Write as _;

    let mut src = String::with_capacity(2_200_000);
    src.push_str("template<class T");
    for i in 0..66_000usize {
        let _ = write!(src, ", class U{i} = typename T::d{i}");
    }
    src.push_str("> void h(T);\n");

    with_keys_in_compat(&src, 22, |ast, _sm| {
        let ft = ast
            .members(ast.tu)
            .find(|&d| {
                let n = ast.decls.get(d);
                n.kind() == kiln_ast::decl::DeclKind::FunctionTemplate
                    && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == "h")
            })
            .expect("FunctionTemplate h");
        assert!(
            !ast.written_refs.has_subst_region(ft),
            "function template past u16::MAX spans must withhold its region cleanly"
        );
    });
}

/// WP-4705: `Deduction` NNS-access failures record `at=` on the failing
/// dependent qualifier entry across both unconstrained and constrained
/// (`requires`) function templates, using the incremental `KeyScopes` index.
#[test]
fn deduction_nns_access_failure_records_at() {
    use std::fmt::Write;

    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    let mut src = String::from(
        "struct A { private: struct Inner { using type = int; }; };\n\
         template<class T> concept AnyType = true;\n",
    );
    for i in 0..8 {
        let _ = writeln!(
            src,
            "template<class T> auto f{i}(int) -> typename T::Inner::type;\n\
             template<class T> long f{i}(...);\n\
             static_assert(__is_same(decltype(f{i}<A>(0)), long));"
        );
    }
    let _ = writeln!(
        src,
        "template<class T> requires AnyType<T> auto fc(int) -> typename T::Inner::type;\n\
         template<class T> long fc(...);\n\
         static_assert(__is_same(decltype(fc<A>(0)), long));"
    );

    for compat in [19, 22] {
        with_keys_in_compat(&src, compat, |ast, sm| {
            let refs = &ast.written_refs;
            let mut checked = 0;
            for (id, key) in refs.subst_keys() {
                if key.kind != SubstKind::Deduction || key.outcome != SubstOutcome::Failed {
                    continue;
                }
                let fail = refs.subst_fail(id).expect("failed Deduction key has subst_fail");
                let at = fail.entry.expect("Deduction NNS access failure records at=");
                let entry = refs.get(at);
                assert_eq!(
                    sm.span_text(entry.range),
                    Some("Inner"),
                    "compat {compat}: at= must point to private NNS component Inner"
                );
                assert_eq!(key.unaccounted(), Some(0), "compat {compat}");
                checked += 1;
            }
            assert_eq!(
                checked, 9,
                "compat {compat}: 8 unconstrained + 1 constrained Deduction keys"
            );
        });
    }
}

/// WP-4720: `SubstKind::NttpType` records distinct per-instantiation ADL
/// bindings (`NT<n1::A, 0>` / `NT<n1::D, 0>` / `NT<n2::C, 0>`, flipping under
/// `-DPROOF` when `A` moves from `n1` into `n2`), retires `unkeyed.nttp-type`
/// marks, and fails closed when an NTTP type or argument conversion evaluates
/// a dependent constexpr body.
#[test]
fn wp4720_nttp_type_keys_rebind_adl_and_fail_closed_on_dependent_values() {
    use kiln_ast::written_refs::{RootTag, SpecUnkeyedKind, SubstKind};

    let base = include_str!("../../../tests/conformance/written_refs/subst-nttp-type-keys.cpp");
    for (proof, expected_a_ns) in [(false, "n1"), (true, "n2")] {
        let src = if proof { format!("#define PROOF 1\n{base}") } else { base.to_owned() };
        let (ast, _, dump) = parse_written_refs_keys_parity("wp4720-proof.cpp", &src);
        let refs = &ast.written_refs;
        assert!(
            refs.specs().all(|(_, r)| !r.was_unkeyed(SpecUnkeyedKind::NttpType)),
            "proof={proof}: unexpected unkeyed nttp-type row:\n{dump}"
        );
        let nt_keys: Vec<_> = refs
            .subst_keys()
            .filter(|(_, k)| {
                k.kind == SubstKind::NttpType
                    && ast.decls.get(k.template).name().as_ident().map(|s| ast.symbols().as_str(s))
                        == Some("NT")
            })
            .collect();
        assert_eq!(nt_keys.len(), 3, "proof={proof}:\n{dump}");
        for (id, k) in &nt_keys {
            assert_eq!(k.unaccounted(), Some(0), "proof={proof}:\n{dump}");
            assert_eq!(refs.subst_root(*id).len(), 1, "proof={proof}:\n{dump}");
            assert_eq!(refs.subst_root(*id)[0].tag, RootTag::Type, "proof={proof}:\n{dump}");
        }
        let a_arg = format!("{expected_a_ns}::A");
        for (arg, ns) in [(a_arg.as_str(), expected_a_ns), ("n1::D", "n1"), ("n2::C", "n2")] {
            assert!(
                dump.lines().any(|line| {
                    line.contains(&format!("'f' -> {ns}::f"))
                        && line.contains(" key=nttp-type:NT@")
                        && line.contains(&format!("<{arg}>#1"))
                }),
                "proof={proof} arg={arg} ns={ns}:\n{dump}"
            );
        }
    }

    let dep_val_src = r"
struct Base0 {};
template <class T> T mk();
namespace n1 {
    struct A : Base0 {};
    char f(Base0);
    int g(Base0);
}
template <class T> constexpr int pick_sz() { return sizeof(f(mk<T>())); }
template <class T, int (*P)[pick_sz<T>()]> struct ArrPtr {};
int arr1[1];
ArrPtr<n1::A, &arr1> ap;

template <class T> struct Wrap {
    constexpr operator int() const { return sizeof(f(mk<T>())); }
};
template <class T, decltype(g(mk<T>())) N> struct ConvNttp { static constexpr int v = N; };
template <class T> concept CheckConv = ConvNttp<T, Wrap<T>{}>::v > 0;
static_assert(CheckConv<n1::A>);
template <class T, decltype(g(mk<T>())) N = Wrap<T>{}> struct DefConvNttp {
    static constexpr int v = N;
};
DefConvNttp<n1::A> dc;
";
    for compat in [19, 22] {
        with_keys_in_compat(dep_val_src, compat, |ast, _| {
            let refs = &ast.written_refs;
            let name = |d| ast.decls.get(d).name().as_ident().map(|n| ast.symbols().as_str(n));
            let mut saw_arr = false;
            let mut saw_check = false;
            let mut saw_def = false;
            for (id, key) in refs.subst_keys() {
                match (key.kind, name(key.template)) {
                    (SubstKind::NttpType, Some("ArrPtr")) => {
                        assert_eq!(key.unaccounted(), Some(1), "ArrPtr compat {compat}");
                        assert_eq!(refs.subst_misses(id), 1, "ArrPtr compat {compat}");
                        saw_arr = true;
                    }
                    (SubstKind::Satisfaction, Some("CheckConv")) => {
                        assert_eq!(key.unaccounted(), Some(1), "CheckConv compat {compat}");
                        assert_eq!(refs.subst_misses(id), 1, "CheckConv compat {compat}");
                        saw_check = true;
                    }
                    (SubstKind::DefaultArg, Some("DefConvNttp")) => {
                        assert_eq!(key.unaccounted(), Some(1), "DefConvNttp compat {compat}");
                        assert_eq!(refs.subst_misses(id), 1, "DefConvNttp compat {compat}");
                        saw_def = true;
                    }
                    (SubstKind::NttpType, Some("ConvNttp" | "DefConvNttp")) => {
                        assert_eq!(key.unaccounted(), Some(0), "compat {compat}");
                    }
                    _ => {}
                }
            }
            assert!(saw_arr && saw_check && saw_def, "compat {compat}");
        });
    }
}

/// §18.14.1 / §18.14.3 (WP-4665): key identity is not pure under point-of-use
/// ADL or class completion. Repeated concrete `DefaultArg`, `NttpType`, and
/// (at compat >= 22, where sugared `alias_cache` misses) `Alias` substitutions
/// with the same canonical arguments before and after a better ADL candidate
/// (or type completion) mark the committed key `diverged`, mark uncovered
/// ordinary rows (or record a `SpecMiss` when no ordinary specialization row
/// exists), and produce byte-identical dumps with `verify_written_refs` off vs
/// on. Concrete `Satisfaction` checks are cached per atom/mapping (matching
/// clang) so repeated calls stay `unaccounted=0` and non-diverged; the
/// `Satisfaction` outcome-flip and `SpecMiss` paths are covered directly by
/// unit tests in `kiln_sema::written_keys`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers concrete DefaultArg/NttpType/Alias/cached-Satisfaction/root ADL matrix"
)]
fn wp4665_concrete_keys_diverge_and_remark_under_point_of_use_adl() {
    use kiln_ast::written_refs::{SpecUnkeyedKind, SubstKind, SubstOutcome};

    const ADL_SOURCE: &str = r"
namespace n {
struct List {};
int f(...);
short g(List);
}
template<class, class> struct Pair {};
template<class L, class D = Pair<decltype(f(L{})), decltype(g(L{}))>>
struct Sel { using type = D; };
template<class L> using Wrap = Sel<L>;
template<class L, decltype(f(L{})) V = 0>
struct Nt { static constexpr auto value = V; };
template<class L> using Al = decltype(f(L{}));
template<class T> struct Box {
  template<class L> static int m(L) requires (sizeof(f(L{})) >= 1) { return 1; }
  template<class L> static int eq1(L) requires (sizeof(f(L{})) == 1) { return 1; }
  template<class L> static int eq1(L) { return 2; }
};

using L1 = n::List;
using S1 = Sel<n::List>::type;
using N1 = decltype(Nt<n::List>::value);
using A1 = Al<n::List>;
int b1 = Box<int>::m(n::List{});
int e1 = Box<int>::eq1(n::List{});

#ifndef CONTROL
namespace n {
char f(List);
}
#endif

using S2 = Wrap<n::List>::type;
using N2 = decltype(Nt<n::List>::value);
using A2 = Al<L1>;
int b2 = Box<int>::m(n::List{});
int e2 = Box<int>::eq1(n::List{});
";

    const ROOT_ONLY_SOURCE: &str = r"
struct Incomplete;
template<class T> struct Tag { using type = T; };
template<class T, bool B = (sizeof(typename Tag<T>::type*) > 0) && requires { sizeof(T); }>
struct HasSize { static constexpr bool value = B; };
static_assert(!HasSize<Incomplete>::value);
struct Incomplete {};
static_assert(HasSize<Incomplete>::value);
";

    let control_src = format!("#define CONTROL 1\n{ADL_SOURCE}");
    for clang_compat in [19, 22] {
        for (label, source, diverge) in
            [("adl-rebind", ADL_SOURCE, true), ("control", control_src.as_str(), false)]
        {
            let mut dumps = Vec::new();
            for verify_written_refs in [false, true] {
                let opts = ParseOptions {
                    written_refs: true,
                    written_ref_keys: true,
                    verify_written_refs,
                    clang_compat,
                    ..ParseOptions::default()
                };
                with_ast_options(source, &opts, 0, |ast, sm| {
                    let refs = &ast.written_refs;
                    dumps.push(refs.dump(ast, sm, None));

                    let decl_name =
                        |d| ast.decls.get(d).name().as_ident().map(|s| ast.symbols().as_str(s));
                    let mut saw_default = false;
                    let mut saw_nttp = false;
                    let mut saw_alias_al = false;
                    let mut saw_alias_wrap = false;
                    let mut saw_sat_m = false;
                    let mut saw_sat_eq1 = false;
                    let mut default_id = None;

                    for (id, key) in refs.subst_keys() {
                        match (key.kind, decl_name(key.template)) {
                            (SubstKind::DefaultArg, Some("Sel")) => {
                                saw_default = true;
                                default_id = Some(id);
                                assert_eq!(
                                    refs.subst_diverged(id),
                                    diverge,
                                    "DefaultArg Sel ({label}, compat={clang_compat}, verify={verify_written_refs})"
                                );
                                assert_eq!(key.unaccounted(), Some(u16::from(diverge)));
                            }
                            (SubstKind::NttpType, Some("Nt")) => {
                                saw_nttp = true;
                                assert_eq!(
                                    refs.subst_diverged(id),
                                    diverge,
                                    "NttpType Nt ({label}, compat={clang_compat}, verify={verify_written_refs})"
                                );
                                assert_eq!(key.unaccounted(), Some(u16::from(diverge)));
                            }
                            (SubstKind::Alias, Some("Al")) => {
                                saw_alias_al = true;
                                // Compat 22 misses sugared `alias_cache` on `Al<L1>` and
                                // re-substitutes with the same canonical `<n::List>`; compat 19
                                // hits canonical `alias_cache` so no second substitution runs.
                                let expect_alias_div = diverge && clang_compat >= 22;
                                assert_eq!(
                                    refs.subst_diverged(id),
                                    expect_alias_div,
                                    "Alias Al ({label}, compat={clang_compat}, verify={verify_written_refs})"
                                );
                                assert_eq!(key.unaccounted(), Some(u16::from(expect_alias_div)));
                            }
                            (SubstKind::Alias, Some("Wrap")) => {
                                saw_alias_wrap = true;
                                let delegs = refs.subst_delegations(id);
                                assert!(
                                    delegs
                                        .iter()
                                        .any(|&d| refs.subst_delegation_key(d) == default_id
                                            || (d.kind == SubstKind::DefaultArg
                                                && decl_name(d.template) == Some("Sel"))),
                                    "Wrap must delegate to Sel's DefaultArg key"
                                );
                            }
                            (SubstKind::Satisfaction, Some("m")) => {
                                saw_sat_m = true;
                                assert_eq!(key.outcome, SubstOutcome::Substituted);
                                // Atomic constraint satisfaction is cached per (atom, mapping),
                                // so the second call reuses the first run's answer without
                                // rebinding `f`.
                                assert!(!refs.subst_diverged(id));
                                assert_eq!(key.unaccounted(), Some(0));
                            }
                            (SubstKind::Satisfaction, Some("eq1")) => {
                                saw_sat_eq1 = true;
                                assert_eq!(key.outcome, SubstOutcome::Unsatisfied);
                                assert!(!refs.subst_diverged(id));
                                assert_eq!(key.unaccounted(), Some(0));
                            }
                            _ => {}
                        }
                    }
                    assert!(
                        saw_default
                            && saw_nttp
                            && saw_alias_al
                            && saw_alias_wrap
                            && saw_sat_m
                            && saw_sat_eq1,
                        "missing expected concrete keys ({label}, compat={clang_compat})"
                    );

                    // Unkeyed ordinary row marks: only the uncovered `n::f(List)` rows are marked.
                    let count_marked = |kind: SpecUnkeyedKind| {
                        refs.specs()
                            .filter(|(_, r)| r.was_unkeyed(kind))
                            .map(|(_, r)| sm.span_text(refs.get(r.entry).range).unwrap_or("?"))
                            .collect::<Vec<_>>()
                    };
                    if diverge {
                        assert_eq!(count_marked(SpecUnkeyedKind::DefaultArg), vec!["f"]);
                        assert_eq!(count_marked(SpecUnkeyedKind::NttpType), vec!["f"]);
                        if clang_compat >= 22 {
                            assert_eq!(count_marked(SpecUnkeyedKind::Alias), vec!["f"]);
                        } else {
                            assert!(count_marked(SpecUnkeyedKind::Alias).is_empty());
                        }
                        assert!(refs.spec_misses().is_empty());
                    } else {
                        assert!(count_marked(SpecUnkeyedKind::DefaultArg).is_empty());
                        assert!(count_marked(SpecUnkeyedKind::NttpType).is_empty());
                        assert!(count_marked(SpecUnkeyedKind::Alias).is_empty());
                        assert!(refs.spec_misses().is_empty());
                    }
                });
            }
            assert_eq!(
                dumps[0], dumps[1],
                "verify=false vs verify=true dumps must be byte-identical ({label}, compat={clang_compat})"
            );
        }

        // Root-only divergence (class completion flips `requires { sizeof(T); }` from false to
        // true without changing any name lookup): must mark the committed DefaultArg key diverged.
        let mut root_dumps = Vec::new();
        for verify_written_refs in [false, true] {
            let opts = ParseOptions {
                written_refs: true,
                written_ref_keys: true,
                verify_written_refs,
                clang_compat,
                ..ParseOptions::default()
            };
            with_ast_options(ROOT_ONLY_SOURCE, &opts, 0, |ast, sm| {
                let refs = &ast.written_refs;
                root_dumps.push(refs.dump(ast, sm, None));
                let mut saw_has_size = false;
                for (id, key) in refs.subst_keys() {
                    if key.kind == SubstKind::DefaultArg
                        && ast
                            .decls
                            .get(key.template)
                            .name()
                            .as_ident()
                            .map(|s| ast.symbols().as_str(s))
                            == Some("HasSize")
                    {
                        saw_has_size = true;
                        assert!(
                            refs.subst_diverged(id),
                            "root-only completion divergence must mark DefaultArg key diverged"
                        );
                        assert_eq!(key.unaccounted(), Some(1));
                    }
                }
                assert!(saw_has_size);
            });
        }
        assert_eq!(root_dumps[0], root_dumps[1]);
    }
}

#[test]
fn wp4698_concrete_alias_root_replay_preserves_keys_and_failed_specs() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::SubstKind;

    let src = r"
template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
struct true_type { static constexpr bool value = true; };
struct false_type { static constexpr bool value = false; };
template<class...> using expand_to_true = true_type;
template<class... P> expand_to_true<enable_if_t<P::value>...> and_helper(int);
template<class...> false_type and_helper(...);
template<class... P> using And = decltype(and_helper<P...>(0));
template<class T> struct is_class : false_type {};
template<class T> struct Fancy { static constexpr bool value = T::nope; };
template<class P, enable_if_t<And<is_class<P>, Fancy<P>>::value, int> = 0>
void to_address(const P&);
template<class P> void to_address(P*);
typedef char *CharPtr;
void use(char *p, const char *q, CharPtr r) {
    to_address(p);
    to_address(p);
    to_address(q);
    to_address(r);
}
";
    let count_and_helper_specs = |ast: &kiln_ast::Ast| {
        ast.decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function
                    && ast.spec_info(d).is_some()
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|n| ast.symbols().as_str(n) == "and_helper")
            })
            .count()
    };
    for compat in [19, 22] {
        let mut baseline_specs = 0usize;
        let base_opts = ParseOptions { clang_compat: compat, ..ParseOptions::default() };
        with_ast_options(src, &base_opts, 0, |ast, _sm| {
            baseline_specs = count_and_helper_specs(ast);
        });
        let key_opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat: compat,
            ..ParseOptions::default()
        };
        with_ast_options(src, &key_opts, 0, |ast, _sm| {
            assert_eq!(
                count_and_helper_specs(ast),
                baseline_specs,
                "compat {compat}: extra and_helper specializations with keys on"
            );
            let refs = &ast.written_refs;
            assert!(
                refs.spec_misses().is_empty(),
                "compat {compat}: unexpected spec misses: {:?}",
                refs.spec_misses()
            );
            let mut saw_and = 0usize;
            let mut saw_to_address = 0usize;
            for (id, key) in refs.subst_keys() {
                let name =
                    ast.decls.get(key.template).name().as_ident().map(|n| ast.symbols().as_str(n));
                match (key.kind, name) {
                    (SubstKind::Alias, Some("And")) => {
                        assert_eq!(key.unaccounted(), Some(0), "And compat {compat}");
                        assert_eq!(refs.subst_misses(id), 0, "And compat {compat}");
                        saw_and += 1;
                    }
                    (SubstKind::Deduction, Some("to_address")) => {
                        assert_eq!(key.unaccounted(), Some(0), "to_address compat {compat}");
                        assert_eq!(refs.subst_misses(id), 0, "to_address compat {compat}");
                        saw_to_address += 1;
                    }
                    _ => {}
                }
            }
            assert_eq!(saw_and, 2, "compat {compat}");
            assert_eq!(saw_to_address, 2, "compat {compat}");
        });
    }
}

#[test]
fn wp4687_member_using_nns_written_spec_rows() {
    // 1. Inheriting constructor (with injected-class-name `S` and `S<T>`) and
    //    member using-declarations sharing the same dependent type with
    //    base-specifiers and across consecutive using-declarations (including
    //    a long member name closer to the next qualifier than to its own).
    let src = r"
template <class T> struct TupleOf { using type = T*; };
template <class A, class B> struct Common {
    Common() = default;
    Common(int) {}
};
template <class B> struct Base {
    using inner_type = B;
    int a_very_long_inherited_member_name() { return 1; }
    int g() { return 2; }
};
template <class T>
struct S : Common<S, typename TupleOf<T>::type>, Base<typename TupleOf<T>::type> {
    using Common<S, typename TupleOf<T>::type>::Common;
    using Base<typename TupleOf<T>::type>::a_very_long_inherited_member_name;
    using Base<typename TupleOf<T>::type>::g;
    using typename Base<typename TupleOf<T>::type>::inner_type;
};
S<int> s(1);
int r = s.a_very_long_inherited_member_name() + s.g();
S<int>::inner_type p = nullptr;
";
    let (_, dump, _) = run_src(src, true, |_| {});
    assert!(!dump.contains("spec-miss"), "unexpected spec-miss:\n{dump}");
    let type_spec_rows = dump
        .lines()
        .filter(|l| l.contains("type  'type' -> TupleOf<int>::type") && l.contains("spec=S<int>"))
        .count();
    // 2 in base-specifiers + 4 in member using-declarations.
    assert_eq!(type_spec_rows, 6, "expected 6 spec rows for `type`:\n{dump}");
}

#[test]
fn wp4687_member_using_nns_nested_pack_and_alias_qualifiers() {
    // Multi-component qualifiers, repeated dependent types inside one
    // qualifier, conversion/operator using-declarations, alias-template
    // qualifiers with concrete underlying class, and pack expansions (both
    // non-empty and empty).
    let rich = r"
template <class T> struct TupleOf { using type = T*; };
template <class A, class B> struct PairBase {
    int h() { return 1; }
};
template <class A> struct Outer {
    template <class B> struct Inner {
        int f() { return 2; }
    };
};
template <class B> struct ConvBase {
    operator B() const { return nullptr; }
    ConvBase& operator=(int) { return *this; }
};
struct ConcreteBase {
    int k() { return 3; }
};
template <class> using AlwaysBase = ConcreteBase;
template <class X, class B> struct PackBase {
    int p(X) { return 4; }
};

template <class T>
struct Rich
    : PairBase<typename TupleOf<T>::type, typename TupleOf<T>::type>,
      Outer<typename TupleOf<T>::type>::template Inner<typename TupleOf<T>::type>,
      ConvBase<typename TupleOf<T>::type>,
      AlwaysBase<typename TupleOf<T>::type> {
    using PairBase<typename TupleOf<T>::type, typename TupleOf<T>::type>::h;
    using Outer<typename TupleOf<T>::type>::template Inner<typename TupleOf<T>::type>::f;
    using ConvBase<typename TupleOf<T>::type>::operator T*;
    using ConvBase<typename TupleOf<T>::type>::operator=;
    using AlwaysBase<typename TupleOf<T>::type>::k;
};

template <class T, class... Ts>
struct Variadic : PackBase<Ts, typename TupleOf<T>::type>... {
    using PackBase<Ts, typename TupleOf<T>::type>::p...;
};

Rich<int> r1;
int v1 = r1.h() + r1.f() + r1.k();
int* cv = r1;
Variadic<char, int, long> v2;
int v3 = v2.p(1) + v2.p(2L);
Variadic<double> v_empty;
";
    let (_, dump_rich, _) = run_src(rich, true, |_| {});
    assert!(!dump_rich.contains("spec-miss"), "unexpected spec-miss in rich:\n{dump_rich}");
    let rich_rows = dump_rich
        .lines()
        .filter(|l| {
            l.contains("type  'type' -> TupleOf<int>::type") && l.contains("spec=Rich<int>")
        })
        .count();
    // Base-specifiers: 2 + 2 + 1 + 1 = 6
    // Using-declarations: 2 + 2 + 1 (operator T*) + 1 (operator=) + 1 (AlwaysBase) = 7
    assert_eq!(rich_rows, 13, "expected 13 spec rows for `Rich<int>`:\n{dump_rich}");
    let variadic_rows = dump_rich
        .lines()
        .filter(|l| {
            l.contains("type  'type' -> TupleOf<char>::type")
                && l.contains("spec=Variadic<char, int, long>")
        })
        .count();
    // 1 in base pack expansion + 1 in using pack expansion.
    assert_eq!(variadic_rows, 2, "expected 2 spec rows for `Variadic`:\n{dump_rich}");
}

#[test]
fn wp4687_member_using_nns_macros_decltype_local_and_lambda() {
    // Macro-expanded qualifiers/declarators, decltype(...) qualifiers,
    // block-scope using-declarations, and still-dependent qualifiers rebuilt
    // in a generic lambda local class.
    let macros_and_local = r"
template <class T> struct TupleOf { using type = T*; };
template <class B> struct Base {
    int g() { return 1; }
    enum E { Val = 7 };
};
#define BASE_QUAL Base<typename TupleOf<T>::type>
#define USE_G(B) using B::g;
template <class T>
struct MacroS : Base<typename TupleOf<T>::type> {
    using BASE_QUAL::g;
};
template <class T>
struct MacroArgS : Base<typename TupleOf<T>::type> {
    USE_G(Base<typename TupleOf<T>::type>)
};
template <class B> Base<B> make_base();
template <class T>
struct DecltypeS : Base<typename TupleOf<T>::type> {
    using decltype(make_base<typename TupleOf<T>::type>())::g;
};
template <class T> int local_fn() {
    using E1 = typename Base<typename TupleOf<T>::type>::E;
    using Base<typename TupleOf<T>::type>::E::Val;
    return static_cast<int>(E1::Val) + Val;
}
template <class A, class B> struct TwoBase {
    int m() { return 5; }
};
template <class T> int nested_lambda() {
    auto lam = [](auto x) {
        struct Local
            : TwoBase<typename TupleOf<T>::type, typename TupleOf<decltype(x)>::type> {
            using TwoBase<typename TupleOf<T>::type, typename TupleOf<decltype(x)>::type>::m;
        };
        Local l;
        return l.m();
    };
    return lam(1L);
}
MacroS<int> ms;
MacroArgS<int> mas;
DecltypeS<int> ds;
int ml = ms.g() + mas.g() + ds.g() + local_fn<int>() + nested_lambda<int>();
";
    let (_, dump_ml, _) = run_src(macros_and_local, true, |_| {});
    assert!(!dump_ml.contains("spec-miss"), "unexpected spec-miss in macros_and_local:\n{dump_ml}");
    assert_eq!(
        dump_ml
            .lines()
            .filter(|l| {
                l.contains("type  'type' -> TupleOf<int>::type") && l.contains("spec=MacroS<int>")
            })
            .count(),
        2,
        "MacroS<int>:\n{dump_ml}"
    );
    assert_eq!(
        dump_ml
            .lines()
            .filter(|l| {
                l.contains("type  'type' -> TupleOf<int>::type")
                    && l.contains("spec=MacroArgS<int>")
            })
            .count(),
        2,
        "MacroArgS<int>:\n{dump_ml}"
    );
    assert_eq!(
        dump_ml
            .lines()
            .filter(|l| {
                l.contains("type  'type' -> TupleOf<int>::type")
                    && l.contains("spec=DecltypeS<int>")
            })
            .count(),
        2,
        "DecltypeS<int>:\n{dump_ml}"
    );
    assert_eq!(
        dump_ml
            .lines()
            .filter(|l| {
                l.contains("type  'type' -> TupleOf<int>::type") && l.contains("spec=local_fn<int>")
            })
            .count(),
        2,
        "local_fn<int>:\n{dump_ml}"
    );
    assert_eq!(
        dump_ml.lines().filter(|l| l.contains("type  'type' -> TupleOf<long>::type")).count(),
        2,
        "generic lambda local class TupleOf<long>::type:\n{dump_ml}"
    );
}

#[test]
fn wp4687_reappearing_leading_qualifier_per_occurrence_rows() {
    // p15: leading `Base<typename TupleOf<T>::type>` reappears inside `X<...>`,
    // plus multi-declarator `using` and `using typename` in the same shape.
    let p15 = "\
template <class T> struct TupleOf { using type = T*; };
template <class B> struct Base {
    using inner = B;
    template <class U> struct X {
        using t = U;
        int f() { return 1; }
        int g() { return 2; }
    };
};
template <class T>
struct S : Base<typename TupleOf<T>::type>::template X<typename Base<typename TupleOf<T>::type>::inner> {
    using Base<typename TupleOf<T>::type>::template X<typename Base<typename TupleOf<T>::type>::inner>::f,
          Base<typename TupleOf<T>::type>::template X<typename Base<typename TupleOf<T>::type>::inner>::g;
    using typename Base<typename TupleOf<T>::type>::template X<typename Base<typename TupleOf<T>::type>::inner>::t;
};
S<int> s;
int r = s.f() + s.g();
S<int>::t v = nullptr;
";
    let (_, dump_p15, _) = run_src(p15, true, |_| {});
    assert!(!dump_p15.contains("spec-miss"), "unexpected spec-miss in p15:\n{dump_p15}");
    for expected in [
        "11:38-11:42  type  'type' -> TupleOf<int>::type@1:43 spec=S<int>@11:8",
        "11:91-11:95  type  'type' -> TupleOf<int>::type@1:43 spec=S<int>@11:8",
        "11:98-11:103  type  'inner' -> Base<int *>::inner@3:11 spec=S<int>@11:8",
        "11:54-11:55  base  'X' -> Base<int *>::X@4:31 spec=S<int>@11:8",
        "12:37-12:41  type  'type' -> TupleOf<int>::type@1:43 spec=S<int>@11:8",
        "12:90-12:94  type  'type' -> TupleOf<int>::type@1:43 spec=S<int>@11:8",
        "12:97-12:102  type  'inner' -> Base<int *>::inner@3:11 spec=S<int>@11:8",
        "12:53-12:54  nns  'X' -> Base<int *>::X@4:31 spec=S<int>@11:8",
        "12:105-12:106  using-decl  'f' -> Base<int *>::X<int *>::f@6:13 spec=S<int>@11:8",
        "13:37-13:41  type  'type' -> TupleOf<int>::type@1:43 spec=S<int>@11:8",
        "13:90-13:94  type  'type' -> TupleOf<int>::type@1:43 spec=S<int>@11:8",
        "13:97-13:102  type  'inner' -> Base<int *>::inner@3:11 spec=S<int>@11:8",
        "13:53-13:54  nns  'X' -> Base<int *>::X@4:31 spec=S<int>@11:8",
        "13:105-13:106  using-decl  'g' -> Base<int *>::X<int *>::g@7:13 spec=S<int>@11:8",
        "14:46-14:50  type  'type' -> TupleOf<int>::type@1:43 spec=S<int>@11:8",
        "14:99-14:103  type  'type' -> TupleOf<int>::type@1:43 spec=S<int>@11:8",
        "14:106-14:111  type  'inner' -> Base<int *>::inner@3:11 spec=S<int>@11:8",
        "14:62-14:63  nns  'X' -> Base<int *>::X@4:31 spec=S<int>@11:8",
        "14:114-14:115  using-decl  't' -> Base<int *>::X<int *>::t@5:15 spec=S<int>@11:8",
    ] {
        assert!(
            dump_p15.lines().any(|l| l == expected),
            "missing exact row `{expected}` in p15:\n{dump_p15}"
        );
    }

    // p17: leading `A<T>` reappears inside `X<typename TupleOf<T>::type, typename A<T>::inner>`.
    let p17 = "\
template <class T> struct TupleOf { using type = T*; };
template <class T> struct A {
    using inner = T;
    template <class U, class V> struct X { int g() { return 1; } };
};
template <class T>
struct S : A<T>::template X<typename TupleOf<T>::type, typename A<T>::inner> {
    using A<T>::template X<typename TupleOf<T>::type, typename A<T>::inner>::g;
};
S<int> s;
int r = s.g();
";
    let (_, dump_p17, _) = run_src(p17, true, |_| {});
    assert!(!dump_p17.contains("spec-miss"), "unexpected spec-miss in p17:\n{dump_p17}");
    for expected in [
        "7:50-7:54  type  'type' -> TupleOf<int>::type@1:43 spec=S<int>@7:8",
        "7:71-7:76  type  'inner' -> A<int>::inner@3:11 spec=S<int>@7:8",
        "7:27-7:28  base  'X' -> A<int>::X@4:40 spec=S<int>@7:8",
        "8:49-8:53  type  'type' -> TupleOf<int>::type@1:43 spec=S<int>@7:8",
        "8:70-8:75  type  'inner' -> A<int>::inner@3:11 spec=S<int>@7:8",
        "8:26-8:27  nns  'X' -> A<int>::X@4:40 spec=S<int>@7:8",
        "8:78-8:79  using-decl  'g' -> A<int>::X<int *, int>::g@4:48 spec=S<int>@7:8",
    ] {
        assert!(
            dump_p17.lines().any(|l| l == expected),
            "missing exact row `{expected}` in p17:\n{dump_p17}"
        );
    }
}

#[test]
fn wp4687_reappearing_leading_qualifier_diag_loc() {
    // p18: `Base<int*>` explicitly specialized without `X` reports the error
    // at `X` (9:53, matching clang 19/22), not at the inner `Base` (9:64).
    let p18 = "\
template <class T> struct TupleOf { using type = T*; };
template <class B> struct Base {
    using inner = B;
    template <class U> struct X { int g() { return 1; } };
};
template <> struct Base<int*> { using inner = int*; };
template <class T>
struct S {
    using Base<typename TupleOf<T>::type>::template X<typename Base<typename TupleOf<T>::type>::inner>::g;
};
S<int> s;
";
    for compat in [19, 22] {
        for written_refs in [false, true] {
            let sm = SourceManager::new();
            let file = sm.add_virtual("p18.cpp", p18.to_owned()).expect("location space");
            let interner = Arc::new(Interner::new());
            let sink = MemorySink::new();
            let engine = DiagEngine::new(
                &sm,
                &DiagOptions { clang_compat: compat, ..DiagOptions::default() },
                sink.clone(),
            );
            let opts =
                ParseOptions { written_refs, clang_compat: compat, ..ParseOptions::default() };
            let target = Target::for_arch(Arch::X86_64);
            let _tu =
                parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
            let rendered: Vec<String> = sink
                .diagnostics()
                .iter()
                .map(|d| {
                    let (line, col) = sm.line_col(d.span.lo).map_or((0, 0), |lc| (lc.line, lc.col));
                    format!("{line}:{col} {:?} {}", d.level, d.message)
                })
                .collect();
            assert!(
                rendered
                    .iter()
                    .any(|m| m.starts_with("9:53 ") && m.contains("no member named 'X'")),
                "compat={compat} written_refs={written_refs}: expected error at 9:53 (X), got:\n{}",
                rendered.join("\n")
            );
        }
    }
}

/// WP-4788, spec/ast.md §18.9.4 & §18.9.5: every `SpecMiss` carries a
/// `SpecMissFrame` classifying why the miss happened, printed as `frame=<class>`
/// in the dump (`DiscardedNoKey`, `CommittedRepeat`, `KeylessFrame`,
/// `Instantiation`).
#[test]
fn wp4788_spec_miss_frame_classes() {
    use kiln_ast::written_refs::SpecMissFrame;

    let parse = |name: &str, src: &str, keys: bool| {
        let sm = SourceManager::new();
        let file = sm.add_virtual(name, src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: keys,
            ..ParseOptions::default()
        };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        assert_eq!(engine.error_count(), 0, "{name}: unexpected errors: {:?}", sink.diagnostics());
        drop(engine);
        let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
        (tu.ast, dump)
    };

    // 1. DiscardedNoKey: rejected SFINAE deduction without keys.
    let (ast_dnk, dump_dnk) = parse(
        "wp4788_dnk.cpp",
        "template <class T> auto len(T t) -> decltype(t.size()) { return t.size(); }\n\
         int len(...) { return 0; }\n\
         int r = len(1);\n",
        false,
    );
    assert_eq!(ast_dnk.written_refs.spec_misses().len(), 1, "{dump_dnk}");
    assert_eq!(ast_dnk.written_refs.spec_misses()[0].frame, SpecMissFrame::DiscardedNoKey);
    assert!(
        dump_dnk.contains("spec-miss  1:48 spec=len@1:25 frame=discarded-no-key"),
        "{dump_dnk}"
    );

    // 2. CommittedRepeat: WP-4665 repeat of a committed Deduction key that
    //    diverges under later ADL.
    let (ast_rep, dump_rep) = parse(
        "wp4788_rep.cpp",
        "namespace ns { struct Tag {}; }\n\
         template <class T>\n\
         auto probe(T t) -> decltype(first_fn(t), second_fn(t), 0) { return 1; }\n\
         int probe(...) { return 0; }\n\
         int a = probe(ns::Tag{});\n\
         namespace ns { int first_fn(Tag); }\n\
         int b = probe(ns::Tag{});\n",
        true,
    );
    assert_eq!(ast_rep.written_refs.spec_misses().len(), 1, "{dump_rep}");
    assert_eq!(ast_rep.written_refs.spec_misses()[0].frame, SpecMissFrame::CommittedRepeat);
    assert!(
        dump_rep.contains("spec-miss  3:42 spec=probe@3:6 frame=committed-repeat"),
        "{dump_rep}"
    );

    // 3. KeylessFrame: implicit deduction guide pre-key substitution.
    let (ast_kl, dump_kl) = parse(
        "wp4788_kl.cpp",
        "template <class T> struct Outer {\n\
           template <class U> struct Inner {\n\
             Inner(U, typename T::X = {});\n\
           };\n\
         };\n\
         struct S { using X = int; };\n\
         Outer<S>::Inner x(1);\n",
        true,
    );
    assert_eq!(ast_kl.written_refs.spec_misses().len(), 1, "{dump_kl}");
    assert_eq!(ast_kl.written_refs.spec_misses()[0].frame, SpecMissFrame::KeylessFrame);
    assert!(
        dump_kl.contains("spec-miss  3:22 spec=Outer::Inner@2:27 frame=keyless-frame"),
        "{dump_kl}"
    );

    // 4. Instantiation: requires-expression parameter type inside a lambda
    //    instantiated in a function template specialization body.
    let (ast_inst, dump_inst) = parse(
        "wp4788_inst.cpp",
        "struct S { struct X { int m; }; };\n\
         template<class T> int body(T) {\n\
           auto l = [] { return requires(typename T::X p) { p.m; }; };\n\
           typename T::X o{};\n\
           return l() + o.m;\n\
         }\n\
         int r = body(S{});\n",
        true,
    );
    assert_eq!(ast_inst.written_refs.spec_misses().len(), 1, "{dump_inst}");
    assert_eq!(ast_inst.written_refs.spec_misses()[0].frame, SpecMissFrame::Instantiation);
    assert!(dump_inst.contains("spec=body<S>@2:23 frame=instantiation"), "{dump_inst}");

    // 5. Keyed explicit-argument deduction frame: a miss while a live
    //    non-repeat Deduction key scope is active must classify as
    //    `Instantiation`, never `KeylessFrame`.
    let (ast_kded, dump_kded) = parse(
        "wp4788_keyed_deduction.cpp",
        "struct S { struct X { int m; }; };\n\
         template<class T> int k(decltype([] { return requires(typename T::X p) { p.m; }; }()) = {}) {\n\
           typename T::X o{};\n\
           return o.m;\n\
         }\n\
         int r = k<S>();\n",
        true,
    );
    assert!(!ast_kded.written_refs.spec_misses().is_empty(), "{dump_kded}");
    assert!(
        ast_kded.written_refs.spec_misses().iter().all(|m| m.frame == SpecMissFrame::Instantiation),
        "live keyed deduction frame must not classify as KeylessFrame:\n{dump_kded}"
    );
    assert!(!dump_kded.contains("frame=keyless-frame"), "{dump_kded}");
}

/// WP-4788, spec/ast.md §18.9.4: `SpecMiss` layout, `Unknown` fail-closed dump,
/// and `(spec, at)` dedup keeping the strongest severity (`Instantiation <
/// Unknown < KeylessFrame < CommittedRepeat < DiscardedNoKey`).
///
/// `SpecMissFrame::Unknown` is a defensive empty-stack fallback with no known
/// natural source reproducer, so this test exercises it via direct
/// `WrittenRefs::note_spec_miss` injection.
#[test]
fn wp4788_spec_miss_frame_unknown_and_dedup() {
    use kiln_ast::written_refs::{SpecMiss, SpecMissFrame};

    assert_eq!(size_of::<SpecMiss>(), 12);
    for (i, &frame) in SpecMissFrame::ALL.iter().enumerate() {
        assert_eq!(frame as usize, i);
        assert_eq!(SpecMissFrame::from_u8(frame as u8), Some(frame));
    }
    assert_eq!(SpecMissFrame::from_u8(SpecMissFrame::ALL.len() as u8), None);

    let sm = SourceManager::new();
    let file = sm
        .add_virtual(
            "wp4788_dedup.cpp",
            "struct S { struct X { int m; }; };\n\
             template<class T> int body(T) {\n\
               auto l = [] { return requires(typename T::X p) { p.m; }; };\n\
               typename T::X o{};\n\
               return l() + o.m;\n\
             }\n\
             int r = body(S{});\n"
                .to_owned(),
        )
        .expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink);
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx20,
        written_refs: true,
        written_ref_keys: true,
        ..ParseOptions::default()
    };
    let mut tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine.error_count(), 0);
    drop(engine);

    let inst_miss = tu.ast.written_refs.spec_misses()[0];
    assert_eq!(inst_miss.frame, SpecMissFrame::Instantiation);
    for weaker in [
        SpecMissFrame::Unknown,
        SpecMissFrame::KeylessFrame,
        SpecMissFrame::CommittedRepeat,
        SpecMissFrame::DiscardedNoKey,
    ] {
        tu.ast.written_refs.note_spec_miss(SpecMiss { frame: weaker, ..inst_miss });
    }
    assert_eq!(tu.ast.written_refs.spec_misses().len(), 1);
    assert_eq!(tu.ast.written_refs.spec_misses()[0].frame, SpecMissFrame::Instantiation);

    let other_loc = tu.ast.decls.get(tu.ast.tu).loc();
    for frame in [
        SpecMissFrame::DiscardedNoKey,
        SpecMissFrame::CommittedRepeat,
        SpecMissFrame::KeylessFrame,
        SpecMissFrame::Unknown,
        SpecMissFrame::DiscardedNoKey,
    ] {
        tu.ast.written_refs.note_spec_miss(SpecMiss { spec: tu.ast.tu, at: other_loc, frame });
    }
    assert_eq!(tu.ast.written_refs.spec_misses().len(), 2);
    assert_eq!(tu.ast.written_refs.spec_misses()[1].frame, SpecMissFrame::Unknown);
    let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
    assert!(dump.contains("spec=(translation unit) frame=unknown"), "{dump}");
}

fn parse_wp4659(
    name: &str,
    src: &str,
    clang_compat: u32,
    written_ref_keys: bool,
    verify_written_refs: bool,
) -> (kiln_parse::ParsedTu, SourceManager, String) {
    let sm = SourceManager::new();
    let file = sm.add_virtual(name, src.to_owned()).expect("loc");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx20,
        clang_compat,
        written_refs: true,
        written_ref_keys,
        verify_written_refs,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    drop(engine);
    let diags = sink.take();
    let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
    assert!(
        diags.is_empty(),
        "{name} compat {clang_compat} keys={written_ref_keys} verify={verify_written_refs} diags: {diags:?}\n{dump}"
    );
    (tu, sm, dump)
}

/// WP-4659 (`[temp.mem]`, `[temp.param]/12`, `[temp.res.general]/6`):
/// member class, alias, variable, and function templates whose default
/// template argument reads an enclosing template parameter replay the
/// enclosing specialization's concrete binding and route onto the
/// `DefaultArg` key (`unaccounted=0`), with keys-off/on and verifier-off/on
/// parity across clang 19 and 22.
#[test]
fn wp4659_member_template_defaults_record_enclosing_routes() {
    use kiln_ast::written_refs::SubstKind;

    const MEMBER_CLASS: &str = "\
struct A { template<class X> struct Y {}; };
template<class T> struct O {
  template<class U, class V = typename T::template Y<U>> struct I {};
};
O<A>::I<int> x;
";
    const MEMBER_ALIAS: &str = "\
struct A { template<class X> struct Y {}; };
template<class T> struct O {
  template<class U, class V = typename T::template Y<U>> using I = V;
};
O<A>::I<int> x;
";
    const MEMBER_VAR: &str = "\
struct A { template<class X> struct Y {}; };
template<class T> struct O {
  template<class U, class V = typename T::template Y<U>> static constexpr int v = 1;
};
int x = O<A>::v<int>;
";
    const MEMBER_FN: &str = "\
struct A { template<class X> struct Y {}; };
template<class T> struct O {
  template<class U, class V = typename T::template Y<U>> static V f(U);
};
template<class T> concept HasF = requires { O<T>::template f<int>(0); };
static_assert(HasF<A>);
template<class T> auto g(int) -> decltype(O<T>::template f<int>(0));
template<class T> int g(...);
A::Y<int> r = g<A>(0);
";

    for compat in [19, 22] {
        for (label, src) in [
            ("member_class.cpp", MEMBER_CLASS),
            ("member_alias.cpp", MEMBER_ALIAS),
            ("member_var.cpp", MEMBER_VAR),
        ] {
            let (tu_off, _, _) = parse_wp4659(label, src, compat, false, false);
            assert_eq!(tu_off.ast.written_refs.subst_keys().count(), 0, "{label} keys-off");
            let (_, _, dump_off) = parse_wp4659(label, src, compat, true, false);
            let (tu, sm, dump_on) = parse_wp4659(label, src, compat, true, true);
            assert_eq!(dump_off, dump_on, "{label} compat {compat}");
            let refs = &tu.ast.written_refs;
            let keys: Vec<_> =
                refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::DefaultArg).collect();
            assert_eq!(keys.len(), 1, "{label} compat {compat}:\n{dump_on}");
            let (kid, key) = keys[0];
            assert_eq!(key.unaccounted(), Some(0), "{label} compat {compat}:\n{dump_on}");
            assert!(
                refs.subst_rows(kid).iter().any(|r| {
                    sm.span_text(refs.get(r.entry).range) == Some("Y")
                        && r.entity.is_some()
                        && refs.subst_routes_complete(r)
                }),
                "{label} must replay 'Y' with complete member route:\n{dump_on}"
            );
        }

        let (_, _, dump_off) = parse_wp4659("member_fn.cpp", MEMBER_FN, compat, true, false);
        let (tu, _, dump_on) = parse_wp4659("member_fn.cpp", MEMBER_FN, compat, true, true);
        assert_eq!(dump_off, dump_on, "member_fn compat {compat}");
        for (_, k) in tu.ast.written_refs.subst_keys() {
            assert_eq!(k.unaccounted(), Some(0), "member_fn compat {compat}:\n{dump_on}");
        }
    }
}

/// WP-4659 (`[temp.mem]`, `[temp.param]/12`, `[basic.lookup.argdep]`):
/// enclosing-class replay covers dependent type members, static data members,
/// built-in operators, enum constants, ADL calls, inherited base members, and
/// `using`-declaration shadows with complete routes.
#[test]
fn wp4659_member_defaults_type_val_enum_adl_base_and_shadow() {
    use kiln_ast::written_refs::SubstKind;

    const TYPE_VAL_ENUM: &str = "\
template<class, class> struct P {};
struct A { using X = int; static constexpr int val = 7; };
enum class E { V = 2 };
template<class T> struct O {
  template<class U, class V = P<typename T::X, U>> struct It {};
  template<class U, int N = T::val + (int)sizeof(U)> struct Iv {};
};
template<class T> struct Oe {
  template<class U, int N = (int)T::V + (int)sizeof(U)> struct Ie {};
};
O<A>::It<long> x1;
O<A>::Iv<int> x2;
Oe<E>::Ie<int> x3;
";
    const ADL_BASE_SHADOW: &str = "\
namespace ns { struct A {}; constexpr int helper(A) { return 3; } }
struct Base { template<class X> struct Y {}; };
struct Der : Base {};
struct Shad : Base { using Base::Y; };
template<class T> struct Oa {
  template<class U, int N = helper(T{}) + (int)sizeof(U)> struct I {};
};
template<class T> struct Ob {
  template<class U, class V = typename T::template Y<U>> struct I {};
};
Oa<ns::A>::I<int> x1;
Ob<Der>::I<int> x2;
Ob<Shad>::I<int> x3;
";

    for compat in [19, 22] {
        for (label, src, expect_keys, required_routed) in [
            ("type_val_enum.cpp", TYPE_VAL_ENUM, 3usize, &["X", "val"][..]),
            ("adl_base_shadow.cpp", ADL_BASE_SHADOW, 3usize, &["helper", "Y"][..]),
        ] {
            let (_, _, dump_off) = parse_wp4659(label, src, compat, true, false);
            let (tu, sm, dump_on) = parse_wp4659(label, src, compat, true, true);
            assert_eq!(dump_off, dump_on, "{label} compat {compat}");
            let refs = &tu.ast.written_refs;
            let keys: Vec<_> =
                refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::DefaultArg).collect();
            assert_eq!(keys.len(), expect_keys, "{label} compat {compat}:\n{dump_on}");
            for (_, key) in &keys {
                assert_eq!(key.unaccounted(), Some(0), "{label} compat {compat}:\n{dump_on}");
            }
            for &tok in required_routed {
                assert!(
                    keys.iter().any(|&(kid, _)| {
                        refs.subst_rows(kid).iter().any(|r| {
                            sm.span_text(refs.get(r.entry).range) == Some(tok)
                                && r.entity.is_some()
                                && refs.subst_routes_complete(r)
                        })
                    }),
                    "{label} missing routed '{tok}':\n{dump_on}"
                );
            }
        }
    }
}

/// WP-4659 (`[temp.mem]`, `[temp.spec.partial.member]`, `[temp.deduct.general]/8`):
/// multi-level enclosing templates, non-template nested classes, out-of-line
/// member template definitions, enclosing & member partial specializations,
/// SFINAE failures (before & after the enclosing lookup), dependent-prior
/// member aliases, and cache order all commit complete `unaccounted=0` keys
/// with complete routes for enclosing-class lookups.
#[test]
fn wp4659_nested_out_of_line_partial_sfinae_and_cache_order() {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    const NESTED_OUTLINE_PARTIAL: &str = "\
template<class, class> struct P {};
struct A { using X = int; template<class Z> struct Y {}; };
struct B { template<class Z> struct Y {}; };
template<class T> struct O1 {
  template<class S> struct O2 {
    template<class U, class V = P<typename T::X, typename S::template Y<U>>> struct I {};
  };
  struct Mid {
    template<class U, class V = typename T::template Y<U>> struct I {};
  };
};
template<class T> struct Ool {
  template<class U, class V = typename T::template Y<U>> struct I;
};
template<class T> template<class U, class V> struct Ool<T>::I {};
template<class T> struct Op;
template<class T> struct Op<T*> {
  template<class U, class V = typename T::template Y<U>> struct I { static constexpr int k = 1; };
  template<class U> struct I<U*, typename T::template Y<U*>> { static constexpr int k = 2; };
};
O1<A>::O2<B>::I<long> x1;
O1<A>::Mid::I<int> x2;
Ool<A>::I<int> x3;
static_assert(Op<A*>::I<int*>::k == 2);
static_assert(Op<A*>::I<int>::k == 1);
";
    const SFINAE_AND_CACHE: &str = "\
template<class, class> struct P {};
struct A { template<class X> struct Y {}; };
struct B { template<class X> struct Y {}; };
template<class T> struct O {
  template<class U, class V = typename T::template Y<U>> struct I {};
  template<class W> using Use = I<W>;
  template<class U, class V = P<typename T::template Y<U>, typename U::missing>> struct Bad1 {};
  template<class U, class V = P<typename U::missing, typename T::template Y<U>>> struct Bad2 {};
};
template<class T> concept C = requires { typename O<T>::template I<int>; };
static_assert(C<A>);
O<A>::I<int> a;
O<B>::I<int> b;
static_assert(C<B>);
O<A>::Use<int> u;
template<class T> auto t1(int) -> typename O<T>::template Bad1<int>;
template<class T> int t1(...);
template<class T> auto t2(int) -> typename O<T>::template Bad2<int>;
template<class T> int t2(...);
int r = t1<A>(0) + t2<A>(0);
";

    for compat in [19, 22] {
        let (_, _, off1) =
            parse_wp4659("nested_outline_partial.cpp", NESTED_OUTLINE_PARTIAL, compat, true, false);
        let (tu1, _, on1) =
            parse_wp4659("nested_outline_partial.cpp", NESTED_OUTLINE_PARTIAL, compat, true, true);
        assert_eq!(off1, on1, "nested_outline_partial compat {compat}");
        let refs1 = &tu1.ast.written_refs;
        let defs1: Vec<_> =
            refs1.subst_keys().filter(|(_, k)| k.kind == SubstKind::DefaultArg).collect();
        assert_eq!(defs1.len(), 5, "nested_outline_partial compat {compat}:\n{on1}");
        for (_, k) in refs1.subst_keys() {
            assert_eq!(k.unaccounted(), Some(0), "nested_outline_partial compat {compat}:\n{on1}");
        }

        let (_, _, off2) =
            parse_wp4659("sfinae_and_cache.cpp", SFINAE_AND_CACHE, compat, true, false);
        let (tu2, sm2, on2) =
            parse_wp4659("sfinae_and_cache.cpp", SFINAE_AND_CACHE, compat, true, true);
        assert_eq!(off2, on2, "sfinae_and_cache compat {compat}");
        let refs2 = &tu2.ast.written_refs;
        let failed_defs: Vec<_> = refs2
            .subst_keys()
            .filter(|(_, k)| k.kind == SubstKind::DefaultArg && k.outcome == SubstOutcome::Failed)
            .collect();
        assert_eq!(failed_defs.len(), 2, "sfinae_and_cache compat {compat}:\n{on2}");
        for (kid, key) in failed_defs {
            assert_eq!(key.unaccounted(), Some(0), "failed default compat {compat}:\n{on2}");
            assert!(
                refs2.subst_rows(kid).iter().any(|r| {
                    sm2.span_text(refs2.get(r.entry).range) == Some("Y")
                        && r.entity.is_some()
                        && refs2.subst_routes_complete(r)
                }),
                "failed default must keep routed 'Y' (compat {compat}):\n{on2}"
            );
        }
        for (_, k) in refs2.subst_keys() {
            assert_eq!(k.unaccounted(), Some(0), "sfinae_and_cache compat {compat}:\n{on2}");
        }
    }
}

/// [over.match.oper]/3.4, spec/ast.md §8.5 (WP-4766): under C++17, `OperLookups`
/// and `WrittenRefs` definition-context found sets on dependent `!=` carry no
/// rewritten `operator==` candidates (while keeping direct `operator!=`), whereas
/// C++20 records `operator==` in both `OperLookups` and `WrittenRefs`.
#[test]
fn wp4766_oper_lookups_and_written_refs_omit_rewrites_in_cxx17() {
    use kiln_lex::Std;

    const SRC: &str = "\
namespace legacy {
  struct Num { int v; };
  bool operator==(Num, Num);
  template<class T> bool differ(T a, T b) { return a != b; }
  template<auto A> int nonzero() { static_assert(A != 0u); return 0; }
}
namespace direct {
  struct Box { int v; };
  bool operator==(Box, Box);
  bool operator!=(Box, Box);
  template<class T> bool differ(T a, T b) { return a != b; }
}
int ok = legacy::nonzero<1u>();
";
    let dump_for = |std: Std| -> String {
        let sm = SourceManager::new();
        let file = sm.add_virtual("wp4766.cpp", SRC.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions {
            std,
            written_refs: true,
            written_ref_keys: true,
            ..ParseOptions::default()
        };
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "unexpected errors under {std:?}");
        tu.ast.written_refs.dump(&tu.ast, &sm, Some(file))
    };

    let d17 = dump_for(Std::Cxx17);
    assert!(
        !d17.contains("def=legacy::operator=="),
        "C++17 must not record legacy::operator== in != def set:\n{d17}"
    );
    assert!(
        !d17.contains("def=direct::operator=="),
        "C++17 must not record direct::operator== in != def set:\n{d17}"
    );
    assert!(!d17.contains("search=operator==:"), "C++17 must not search operator== for !=:\n{d17}");
    assert!(
        d17.contains("def=direct::operator!="),
        "C++17 must still record direct::operator!=:\n{d17}"
    );

    let d20 = dump_for(Std::Cxx20);
    assert!(
        d20.lines().filter(|l| l.contains("def=legacy::operator==")).count() == 2,
        "C++20 must record legacy::operator== on both differ and nonzero !=:\n{d20}"
    );
    assert!(
        d20.contains("def=direct::operator!=") && d20.contains("def=direct::operator=="),
        "C++20 must record both direct::operator!= and direct::operator==:\n{d20}"
    );
    assert!(d20.contains("search=operator==:"), "C++20 must search operator== for !=:\n{d20}");
}

const WP4477_SRC: &str = r"
template <class...> using Void = void;
template <class A, class B> struct Pair { A first; B second; };
namespace n {
    struct Base {};
    struct Base2 {};
    struct S {
        struct X {};
        using I = int;
        using B = Base;
    };
    struct S2 {
        struct X {};
        using I = long;
        using B = Base2;
    };
}

#define PASS(x) x
#define PASS2(x) PASS(x)
#define WHOLE typename T::X
#define TY PASS(typename T::X)
#define FIELD(name) typename T::X name;
#define TWO_FIELDS typename T::X m1; typename T::X m2;
#define PAIR(x) Pair<x, x>

template <class T> struct Body {
    PASS(typename T::X) f1;
    PASS(typename T::X) f2;
    PASS2(typename T::X) n1;
    PASS2(typename T::X) n2;
    WHOLE w1;
    WHOLE w2;
    typename T::X mix1;
    PASS(typename T::X) mix2;
    PASS(typename T::X) mix3;
    typename T::X mix4;
    FIELD(mf1)
    FIELD(mf2)
    TWO_FIELDS
    const PASS(typename T::X) cf1{};
    const PASS(typename T::X) cf2{};
    PAIR(typename T::X) p1;
    PAIR(typename T::X) p2;
    PASS(typename T::X) md1, (*md2)(PASS(typename T::X));
    PASS(typename T::X) (*md_g)(PASS(typename T::X)), (*md_h)(PASS(typename T::X));
    TY (*ty_g)(TY), (*ty_h)(TY);
    static PASS(typename T::X) s1;
    static PASS(typename T::X) s2;
    typedef PASS(typename T::X) TD1;
    typedef PASS(typename T::X) TD2;
    using A1 = PASS(typename T::X);
    using A2 = PASS(typename T::X);
    PASS(typename T::X) r1();
    PASS(typename T::X) r2();
    auto tr1() -> PASS(typename T::X);
    auto tr2() -> PASS(typename T::X);
    operator PASS(typename T::X)();
    void fn1(PASS(typename T::X) a, PASS(typename T::X) b);
    void fn2(PASS(typename T::X), PASS(typename T::X));
    enum E1 : PASS(typename T::I);
    enum E2 : PASS(typename T::I);
    friend PASS(typename T::X);
    friend PASS(typename T::X);
    int arr1[sizeof(PASS(typename T::X))];
    int arr2[sizeof(PASS(typename T::X))];
    template <PASS(typename T::I) V1, PASS(typename T::I) V2> struct MN {};
    template <class U> using MA1 = PASS(typename T::X);
    template <class U> using MA2 = PASS(typename T::X);
    template <class U> static PASS(typename T::X) mt1;
    template <class U> static PASS(typename T::X) mt2;
};

template <class T> PASS(typename T::X) Body<T>::s1{};
template <class T> PASS(typename T::X) Body<T>::s2{};

template <class T> struct Derived : PASS(T::B) {
    PASS(typename T::B) b1;
    PASS(typename T::B) b2;
};

template <class T, class = void> struct PartialPlainArg {};
template <class T> struct PartialPlainArg<T, Void<typename T::X>> {
    PASS(typename T::X) a;
    PASS(typename T::X) b;
};

template <class T, class = void> struct PartialMacroArg {};
template <class T> struct PartialMacroArg<T, Void<PASS(typename T::X)>> {
    PASS(typename T::X) a;
    PASS(typename T::X) b;
};

template <class T, class = void> PASS(typename T::X) vt{};
template <class T> PASS(typename T::X) vt<T, Void<typename T::X>>{};

Body<n::S> body_inst;
Body<n::S2> body_inst2;
auto *s1_ptr = &Body<n::S>::s1;
auto *s2_ptr = &Body<n::S>::s2;
auto *s1_ptr2 = &Body<n::S2>::s1;
auto *s2_ptr2 = &Body<n::S2>::s2;
Body<n::S>::MN<1, 2> mn_inst;
Body<n::S2>::MN<1L, 2L> mn_inst2;
Body<n::S>::MA1<int> ma1_inst;
Body<n::S>::MA2<int> ma2_inst;
Body<n::S2>::MA1<int> ma1_inst2;
Body<n::S2>::MA2<int> ma2_inst2;
auto *mt1_ptr = &Body<n::S>::mt1<int>;
auto *mt2_ptr = &Body<n::S>::mt2<int>;
auto *mt1_ptr2 = &Body<n::S2>::mt1<int>;
auto *mt2_ptr2 = &Body<n::S2>::mt2<int>;
Derived<n::S> derived_inst;
Derived<n::S2> derived_inst2;
PartialPlainArg<n::S> partial_plain_inst;
PartialPlainArg<n::S2> partial_plain_inst2;
PartialMacroArg<n::S> partial_macro_inst;
PartialMacroArg<n::S2> partial_macro_inst2;
auto *vt_ptr = &vt<n::S>;
auto *vt_ptr2 = &vt<n::S2>;
";

/// WP-4477 (`[temp.inst]`, `[dcl.decl]`, `[temp.spec.partial.match]`,
/// `[temp.arg.general]`): macro-spelled repeated dependent names across member
/// declarations, shared multi-declarator decl-specifiers, and partial
/// specialization bodies each get their own distinct per-specialization rows.
#[test]
fn wp4477_macro_spelled_member_decls_get_distinct_spec_rows() {
    let src = WP4477_SRC;
    for compat in [19, 22] {
        for keys in [false, true] {
            let opts = ParseOptions {
                written_refs: true,
                written_ref_keys: keys,
                verify_written_refs: true,
                clang_compat: compat,
                ..ParseOptions::default()
            };
            with_ast_options(src, &opts, 0, |ast, sm| {
                let refs = &ast.written_refs;
                assert!(
                    refs.spec_misses().is_empty(),
                    "compat {compat} keys={keys}: unexpected spec misses: {:?}",
                    refs.spec_misses()
                );

                let src_lines: Vec<&str> = src.lines().collect();
                let mut dep_entries = 0usize;
                let mut vt_partial_specs = 0usize;
                let mut vt_partial_entries = 0usize;
                for (id, row) in refs.iter() {
                    if row.flags & kiln_ast::written_refs::REF_DEPENDENT == 0 {
                        continue;
                    }
                    if !matches!(row.role, RefRole::Type | RefRole::Base) {
                        continue;
                    }
                    let text = sm.span_text(row.range).unwrap_or("");
                    if !matches!(text, "X" | "I" | "B") {
                        continue;
                    }
                    dep_entries += 1;
                    let specs: Vec<_> = refs.specs_of(id).collect();
                    let keyed: Vec<_> = refs.subst_rows_of(id).collect();
                    let exp_line = sm.line_col(sm.expansion_loc(row.range.lo)).unwrap().line;
                    let line_text =
                        src_lines.get(exp_line.saturating_sub(1) as usize).copied().unwrap_or("");
                    if line_text.contains("template <class T, class = void> PASS(") {
                        // Primary variable template never selected (partial wins).
                        continue;
                    }
                    if line_text.contains("Void<") && !line_text.contains("vt<T,") {
                        // Class partial-argument X entries must carry only the
                        // partial-match keyed rows (never body spec rows).
                        assert!(
                            specs.is_empty(),
                            "compat {compat} keys={keys}: partial-arg '{text}' at line {exp_line} ({line_text:?}) got body spec rows: {specs:?}"
                        );
                        if keys {
                            assert_eq!(
                                keyed.len(),
                                2,
                                "compat {compat} keys={keys}: partial-arg '{text}' at line {exp_line} ({line_text:?}) expected 2 partial keyed rows, got {keyed:?}"
                            );
                        }
                    } else if line_text.contains("vt<T,") {
                        // Variable template partial has its declared type (2 specs)
                        // and its Void<typename T::X> arg (2 partial keyed rows
                        // when keys are on, 0 spec rows when keys are off).
                        vt_partial_entries += 1;
                        vt_partial_specs += specs.len();
                        if keys {
                            assert_eq!(
                                specs.len() + keyed.len(),
                                2,
                                "compat {compat} keys={keys}: var partial '{text}' at line {exp_line} expected 2 rows, got specs={specs:?} keyed={keyed:?}"
                            );
                        } else {
                            assert!(
                                specs.is_empty() || specs.len() == 2,
                                "compat {compat} keys={keys}: var partial '{text}' at line {exp_line} expected 0 or 2 spec rows, got {specs:?}"
                            );
                        }
                    } else {
                        assert_eq!(
                            specs.len(),
                            2,
                            "compat {compat} keys={keys}: dependent '{text}' at exp line {exp_line} ({line_text:?}) expected 2 distinct specialization rows, got specs={specs:?} keyed={keyed:?}"
                        );
                    }
                }
                assert_eq!(
                    vt_partial_entries, 2,
                    "compat {compat} keys={keys}: vt partial entries"
                );
                assert_eq!(vt_partial_specs, 2, "compat {compat} keys={keys}: vt partial specs");
                assert!(
                    dep_entries >= 54,
                    "compat {compat} keys={keys}: expected >= 54 dependent entries, got {dep_entries}"
                );
            });
        }
    }
}

/// WP-4477 (`[temp.inst]`): many macro-spelled members repeating the same
/// dependent type key must resolve in `O(log N)` per lookup via the cached
/// expansion-order index rather than scanning all recorded occurrences.
#[test]
fn wp4477_many_macro_spelled_members_stay_linear() {
    use std::fmt::Write as _;

    let mut src = String::from("#define PASS(x) x\n");
    for i in 1..=8 {
        let _ = writeln!(src, "struct S{i} {{ struct X {{}}; }};");
    }
    src.push_str("template <class T> struct B {\n");
    for i in 1..=500 {
        let _ = writeln!(src, "  PASS(typename T::X) m{i};");
    }
    src.push_str("};\n");
    for i in 1..=8 {
        let _ = writeln!(src, "B<S{i}> b{i};");
    }

    let opts = ParseOptions {
        written_refs: true,
        written_ref_keys: true,
        verify_written_refs: true,
        ..ParseOptions::default()
    };
    with_ast_options(&src, &opts, 0, |ast, sm| {
        let refs = &ast.written_refs;
        assert!(refs.spec_misses().is_empty(), "{:?}", refs.spec_misses());
        let mut count = 0usize;
        for (id, row) in refs.iter() {
            if row.flags & kiln_ast::written_refs::REF_DEPENDENT != 0
                && row.role == RefRole::Type
                && sm.span_text(row.range) == Some("X")
            {
                assert_eq!(refs.specs_of(id).count(), 8);
                count += 1;
            }
        }
        assert_eq!(count, 500);
    });

    // 2000 shared-specifier declarators + 2000 array-bound members stay linear
    // (`O(log N)` extent lookup + short hole lists).
    let mut big = String::from(
        "struct S1 { struct X {}; };\n\
         struct S2 { struct X {}; };\n\
         template <class T> struct Big {\n\
           void (*s0)(typename T::X)",
    );
    for i in 1..2000 {
        let _ = write!(big, ", (*s{i})(typename T::X)");
    }
    big.push_str(";\n");
    for i in 0..2000 {
        let _ = writeln!(big, "  int (*a{i}[sizeof(typename T::X)])(typename T::X);");
    }
    big.push_str("};\nBig<S1> g1;\nBig<S2> g2;\n");

    let start = std::time::Instant::now();
    with_ast_options(&big, &opts, 0, |ast, sm| {
        let refs = &ast.written_refs;
        assert!(refs.spec_misses().is_empty(), "{:?}", refs.spec_misses());
        let mut count = 0usize;
        for (id, row) in refs.iter() {
            if row.flags & kiln_ast::written_refs::REF_DEPENDENT != 0
                && row.role == RefRole::Type
                && sm.span_text(row.range) == Some("X")
            {
                assert_eq!(refs.specs_of(id).count(), 2);
                count += 1;
            }
        }
        assert_eq!(count, 6000);
    });
    assert!(
        start.elapsed().as_secs() < 30,
        "2000 shared + 2000 array-bound declarators took {:?}",
        start.elapsed()
    );
}

/// WP-4477 (`[temp.inst]`, `[dcl.decl]`): function types written inside a
/// decl-specifier (template arguments like `Fn<void(typename T::X)>`,
/// `Id<void(*)(typename T::X)>`, `__typeof__(void(typename T::X))`,
/// `decltype(...)`, or combined with declarator-level function-pointer params)
/// must keep the decl-specifier floor and never skip their parameter
/// occurrences before the declarator-id.
#[test]
fn wp4477_function_type_in_decl_specifier_keeps_its_spec_rows() {
    let src = r"
#define PASS(x) x
template <class F> struct Fn {};
template <class F> struct Id { using type = F; };
struct S1 { struct X {}; };
struct S2 { struct X {}; };
template <class T> struct Handler {
    Fn<void(typename T::X)> on_a;
    Fn<void(typename T::X)> on_b;
    Fn<void(PASS(typename T::X))> on_c;
    Id<void(*)(typename T::X)> on_d;
    __typeof__(void(typename T::X)) *on_e;
    typedef __typeof__(void(typename T::X)) typeof_fn_t;
    decltype(static_cast<void(*)(typename T::X)>(nullptr)) on_f;
    Fn<void(typename T::X)> (*g)(typename T::X), (*h)(typename T::X);
    Fn<void(typename T::X)> single_only;
    typename T::X last;
};
template <class T> struct Solo {
    Fn<void(typename T::X)> a;
};
Handler<S1> h1;
Handler<S2> h2;
Solo<S1> s1;
Solo<S2> s2;
";
    for keys in [false, true] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: keys,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        with_ast_options(src, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            assert!(
                refs.spec_misses().is_empty(),
                "keys={keys}: unexpected spec misses: {:?}",
                refs.spec_misses()
            );
            let mut dep_x = 0usize;
            for (id, row) in refs.iter() {
                if row.flags & kiln_ast::written_refs::REF_DEPENDENT != 0
                    && row.role == RefRole::Type
                    && sm.span_text(row.range) == Some("X")
                {
                    dep_x += 1;
                    let specs: Vec<_> = refs.specs_of(id).collect();
                    let line = sm.line_col(sm.expansion_loc(row.range.lo)).unwrap().line;
                    assert_eq!(
                        specs.len(),
                        2,
                        "keys={keys}: X at line {line} expected 2 spec rows, got {specs:?}"
                    );
                }
            }
            assert_eq!(dep_x, 13, "keys={keys}: expected 13 dependent X entries");
        });
    }
}

/// WP-4477 (`[temp.inst]`, `[dcl.decl]`): generated declarator shape matrix
/// covering every declarator chunk (plain, pointer, lvalue/rvalue ref, constant
/// and dependent-sized array, function pointer, member data pointer, member
/// function pointer, nested combinations, trailing return types, typedefs,
/// static data members, type aliases, member-function leading returns, and
/// named/unnamed parameters), dependent `T::X` in every position (decl-specifier,
/// class qualifier, parameter list, prefix/trailing return, array bound),
/// cardinality (1 member, 2 members, shared decl-specifier), and plain + macro
/// spellings. Asserts per-occurrence `(line:col)` specialization rows with zero
/// silent drops and zero spec misses.
#[test]
#[allow(clippy::too_many_lines, reason = "generated declarator shape matrix")]
fn wp4477_declarator_shape_matrix() {
    struct Case {
        name: String,
        body: String,
        /// Exact expected count of dependent `X` rows in `written_refs`.
        /// When `check_source_locs` is true, also verifies every `::X`
        /// `(line, col)` in `body` has 2 distinct specialization rows.
        expected_x: usize,
        check_source_locs: bool,
    }

    fn count_source_x(body: &str) -> usize {
        body.match_indices("::X").count()
    }

    fn push_plain(cases: &mut Vec<Case>, name: impl Into<String>, body: impl Into<String>) {
        let body = body.into();
        let expected_x = count_source_x(&body);
        assert!(expected_x > 0, "matrix cell must contain at least one ::X");
        cases.push(Case { name: name.into(), body, expected_x, check_source_locs: true });
    }

    fn push_macro(
        cases: &mut Vec<Case>,
        name: impl Into<String>,
        body: impl Into<String>,
        expected_x: usize,
    ) {
        cases.push(Case {
            name: name.into(),
            body: body.into(),
            expected_x,
            check_source_locs: false,
        });
    }

    let mut cases = Vec::new();

    // 1. Declarator chunk x decl-specifier matrix (single, pair, shared decl-specifier).
    let value_bases = [
        ("int", "int"),
        ("dep", "typename T::X"),
        ("fn_dep", "Fn<typename T::X>"),
        ("fn_sig", "Fn<void(typename T::X)>"),
        ("pass", "PASS(typename T::X)"),
        ("typeof_fnptr", "__typeof__(void(*)(typename T::X))"),
        ("decltype_fnptr", "decltype(static_cast<void(*)(typename T::X)>(nullptr))"),
    ];
    let ret_bases = [
        ("void", "void"),
        ("dep", "typename T::X"),
        ("fn_dep", "Fn<typename T::X>"),
        ("fn_sig", "Fn<void(typename T::X)>"),
        ("pass", "PASS(typename T::X)"),
    ];
    let classes = [
        ("fn_x", "Fn<typename T::X>"),
        ("pair_xx", "Pair<typename T::X, typename T::X>"),
        ("fn_sig", "Fn<void(typename T::X)>"),
        ("pass_fn_x", "Fn<PASS(typename T::X)>"),
    ];
    let params =
        [("dep", "typename T::X"), ("fn_x", "Fn<typename T::X>"), ("pass", "PASS(typename T::X)")];

    // Plain, pointer, lvalue ref, rvalue ref, constant array, dependent-sized array.
    for (bname, base) in value_bases {
        if base != "int" {
            push_plain(&mut cases, format!("plain_1_{bname}"), format!("{base} a;"));
            push_plain(&mut cases, format!("plain_2_{bname}"), format!("{base} a;\n{base} b;"));
            push_plain(&mut cases, format!("plain_shared_{bname}"), format!("{base} a, b;"));
            push_plain(&mut cases, format!("ptr_2_{bname}"), format!("{base} *a;\n{base} *b;"));
            push_plain(&mut cases, format!("ptr_shared_{bname}"), format!("{base} *a, *b;"));
            push_plain(&mut cases, format!("lref_2_{bname}"), format!("{base} &a;\n{base} &b;"));
            push_plain(&mut cases, format!("rref_2_{bname}"), format!("{base} &&a;\n{base} &&b;"));
            push_plain(
                &mut cases,
                format!("arr_const_2_{bname}"),
                format!("{base} a[2];\n{base} b[2];"),
            );
        }
        push_plain(
            &mut cases,
            format!("arr_dep_1_{bname}"),
            format!("{base} a[sizeof(typename T::X)];"),
        );
        push_plain(
            &mut cases,
            format!("arr_dep_shared_{bname}"),
            format!("{base} a[sizeof(typename T::X)], b[sizeof(typename T::X)];"),
        );
    }

    // Function pointers across return base x param x cardinality.
    for (bname, base) in ret_bases {
        for (pname, param) in params {
            push_plain(
                &mut cases,
                format!("fnptr_1_{bname}_{pname}"),
                format!("{base} (*fp)({param});"),
            );
            push_plain(
                &mut cases,
                format!("fnptr_2_{bname}_{pname}"),
                format!("{base} (*fp)({param});\n{base} (*fq)({param});"),
            );
            push_plain(
                &mut cases,
                format!("fnptr_shared_{bname}_{pname}"),
                format!("{base} (*fp)({param}), (*fq)({param});"),
            );
        }
    }

    // Member data pointers across value base x class x cardinality.
    for (bname, base) in [("int", "int"), ("dep", "typename T::X"), ("fn_dep", "Fn<typename T::X>")]
    {
        for (cname, cls) in
            [("fn_x", "Fn<typename T::X>"), ("pair_xx", "Pair<typename T::X, typename T::X>")]
        {
            push_plain(
                &mut cases,
                format!("mdata_1_{bname}_{cname}"),
                format!("{base} {cls}::*mp;"),
            );
            push_plain(
                &mut cases,
                format!("mdata_2_{bname}_{cname}"),
                format!("{base} {cls}::*mp;\n{base} {cls}::*mq;"),
            );
            push_plain(
                &mut cases,
                format!("mdata_shared_{bname}_{cname}"),
                format!("{base} {cls}::*mp, {cls}::*mq;"),
            );
        }
    }

    // Member function pointers across return base x class x param x cardinality (q01, q02, q09).
    for (bname, base) in ret_bases {
        for (cname, cls) in classes {
            let param = if bname == "pass" { "PASS(typename T::X)" } else { "typename T::X" };
            push_plain(
                &mut cases,
                format!("mfn_1_{bname}_{cname}"),
                format!("{base} ({cls}::*mp)({param});"),
            );
            push_plain(
                &mut cases,
                format!("mfn_2_{bname}_{cname}"),
                format!("{base} ({cls}::*mp)({param});\n{base} ({cls}::*mq)({param});"),
            );
            push_plain(
                &mut cases,
                format!("mfn_shared_int_dep_{bname}_{cname}"),
                format!("{base} ({cls}::*mp)(int), ({cls}::*mq)({param});"),
            );
            push_plain(
                &mut cases,
                format!("mfn_shared_both_{bname}_{cname}"),
                format!("{base} ({cls}::*mp)({param}), ({cls}::*mq)({param});"),
            );
        }
    }

    // Nested combinations (fn-ptr returning fn-ptr, fn-ptr returning mfn-ptr,
    // mfn-ptr returning mfn-ptr, array/dep-array/ref of mfn-ptr, ptr-to-array-of-fn-ptr,
    // trailing return types, dynamic exc / noexcept, typedefs, static, aliases,
    // member fn leading return, named/unnamed params).
    let nested_plain = [
        (
            "nested_fnptr_ret_fnptr",
            "void (*(*fp)(typename T::X))(typename T::X);\n\
             Fn<typename T::X> (*(*fq)(Fn<typename T::X>))(typename T::X);",
        ),
        (
            "nested_fnptr_ret_mfnptr",
            "void (Fn<typename T::X>::*(*fp)(typename T::X))(typename T::X);\n\
             Fn<typename T::X> (Fn<typename T::X>::*(*fq)(typename T::X))(typename T::X);",
        ),
        (
            "nested_mfnptr_ret_mfnptr",
            "void (Fn<typename T::X>::*(Fn<typename T::X>::*mp)(typename T::X))(typename T::X);\n\
             Fn<typename T::X> (Fn<typename T::X>::*(Fn<typename T::X>::*mq)(typename T::X))(typename T::X);",
        ),
        (
            "nested_mfnptr_ret_mfnptr_shared",
            "Fn<typename T::X> (Fn<typename T::X>::*(Fn<typename T::X>::*mp)(int))(typename T::X),\n\
             (Fn<typename T::X>::*(Fn<typename T::X>::*mq)(typename T::X))(typename T::X);",
        ),
        (
            "nested_mfnptr_arr_const",
            "void (Fn<typename T::X>::*arr[2])(typename T::X);\n\
             Fn<typename T::X> (Fn<typename T::X>::*arr2[2])(typename T::X);",
        ),
        (
            "nested_mfnptr_arr_dep",
            "void (Fn<typename T::X>::*arr[sizeof(typename T::X)])(typename T::X);\n\
             Fn<typename T::X> (Fn<typename T::X>::*arr2[sizeof(typename T::X)])(typename T::X);",
        ),
        (
            "nested_mfnptr_ref",
            "void (Fn<typename T::X>::*&ref)(typename T::X);\n\
             Fn<typename T::X> (Fn<typename T::X>::*&&rref)(typename T::X);",
        ),
        (
            "nested_ptr_to_arr_of_fnptr",
            "void (*(*pa)[2])(typename T::X);\n\
             Fn<typename T::X> (*(*pb)[sizeof(typename T::X)])(typename T::X);",
        ),
        (
            "nested_trailing_ret_fnptr",
            "auto (*fp)(typename T::X) -> Fn<typename T::X>;\n\
             auto (*fq)(typename T::X) -> typename T::X;",
        ),
        (
            "nested_trailing_ret_mfnptr",
            "auto (Fn<typename T::X>::*mp)(typename T::X) -> Fn<typename T::X>;\n\
             auto (Fn<typename T::X>::*mq)(typename T::X) -> typename T::X;",
        ),
        (
            "nested_trailing_ret_mfnptr_nested_typeid",
            "auto (Fn<typename T::X>::*mp)(typename T::X) -> void (Fn<typename T::X>::*)(typename T::X);",
        ),
        (
            "nested_trailing_ret_mfnptr_arr_ref",
            "auto (Fn<typename T::X>::*arr[2])(typename T::X) -> Fn<typename T::X>;\n\
             auto (Fn<typename T::X>::*&ref)(typename T::X) -> Fn<typename T::X>;",
        ),
        (
            "nested_mfnptr_in_template_arg_and_declarator",
            "Fn<void (Fn<typename T::X>::*)(typename T::X)> (Fn<typename T::X>::*mp)(typename T::X),\n\
             (Fn<typename T::X>::*mq)(typename T::X);",
        ),
        (
            "nested_mfnptr_noexcept",
            "void (Fn<typename T::X>::*mp)(typename T::X) noexcept(sizeof(typename T::X) > 0);\n\
             auto (*fp)(typename T::X) noexcept(sizeof(typename T::X) > 0) -> typename T::X;\n\
             auto (Fn<typename T::X>::*mq)(typename T::X) noexcept(sizeof(typename T::X) > 0) -> Fn<typename T::X>;",
        ),
        (
            "nested_typedef_mfnptr",
            "typedef void (Fn<typename T::X>::*mp_t)(int), (Fn<typename T::X>::*mq_t)(typename T::X);",
        ),
        (
            "nested_static_mfnptr",
            "static void (Fn<typename T::X>::*mp)(int), (Fn<typename T::X>::*mq)(typename T::X);",
        ),
        (
            "nested_using_alias_mfnptr",
            "using u1 = void (Fn<typename T::X>::*)(typename T::X);\n\
             using u2 = Fn<typename T::X> (Fn<typename T::X>::*)(typename T::X);",
        ),
        (
            "nested_member_fn_leading_ret_mfnptr",
            "void (Fn<typename T::X>::* get(typename T::X))(typename T::X);",
        ),
        (
            "nested_member_fn_params_mfnptr",
            "void take_named(void (Fn<typename T::X>::*p)(typename T::X));\n\
             void take_unnamed(void (Fn<typename T::X>::*)(typename T::X));",
        ),
        (
            "nested_typeof_and_decltype_with_mfnptr",
            "typedef __typeof__(void(typename T::X)) tf1, tf2;\n\
             __typeof__(void(typename T::X)) *p1, *p2;\n\
             __typeof__(void(*)(typename T::X)) (Fn<typename T::X>::*mp)(typename T::X);\n\
             decltype(static_cast<void(*)(typename T::X)>(nullptr)) (Fn<typename T::X>::*mq)(typename T::X);\n\
             decltype(sizeof(typename T::X)) (Fn<typename T::X>::*mr)(typename T::X);",
        ),
        (
            "nested_same_fn_type_in_ret_class_param",
            "Fn<typename T::X> (Fn<typename T::X>::*mp)(Fn<typename T::X>);\n\
             Fn<typename T::X> (Fn<typename T::X>::*mq)(int), (Fn<typename T::X>::*mr)(Fn<typename T::X>);\n\
             void (*(*fp)(Fn<typename T::X>))(Fn<typename T::X>);",
        ),
        (
            "nested_cv_ref_qualified_mfnptr",
            "void (Fn<typename T::X>::* const mp)(typename T::X) const &;\n\
             void (Fn<typename T::X>::*mq)(typename T::X) const, (Fn<typename T::X>::*mr)(typename T::X) volatile &&;",
        ),
        (
            "nested_multi_param_mfnptr_and_fnptr",
            "void (Fn<typename T::X>::*mp)(typename T::X, Fn<typename T::X>, PASS(typename T::X));\n\
             void (*(*fp)(typename T::X, int))(int, typename T::X);",
        ),
        (
            "nested_ptr_to_mptr_and_grouped_parens",
            "void (Fn<typename T::X>::**mpp)(typename T::X);\n\
             int Fn<typename T::X>::**mdp;\n\
             int (Fn<typename T::X>::*(*pa)[2]);\n\
             void ((Fn<typename T::X>::*(gp)))(typename T::X);\n\
             Fn<typename T::X> ((*gfp))(typename T::X);",
        ),
        (
            "nested_2d_dep_arr_and_fn_ret_ptr_to_dep_arr",
            "void (Fn<typename T::X>::*arr[sizeof(typename T::X)][sizeof(typename T::X)])(typename T::X);\n\
             Fn<typename T::X> (*get(typename T::X))[sizeof(typename T::X)];",
        ),
        (
            "nested_pass_shared_mfnptr",
            "PASS(void) (Fn<PASS(typename T::X)>::*mp)(int), (Fn<PASS(typename T::X)>::*mq)(PASS(typename T::X));",
        ),
    ];
    for (name, body) in nested_plain {
        push_plain(&mut cases, name, body);
    }

    // Macro-spelled cells (q06 and macro variants).
    push_macro(&mut cases, "macro_full_mfn_1", "DECL_MP(mp)", 2);
    push_macro(&mut cases, "macro_full_mfn_2", "DECL_MP(mp)\nDECL_MP(mq)", 4);
    push_macro(&mut cases, "macro_two_shared_mfn", "TWO_MP", 3);
    push_macro(&mut cases, "macro_dup_arg_mfn_1", "DUP_MP(typename T::X, mp)", 2);
    push_macro(
        &mut cases,
        "macro_dup_arg_mfn_2",
        "DUP_MP(typename T::X, mp)\nDUP_MP(typename T::X, mq)",
        4,
    );
    push_macro(
        &mut cases,
        "macro_reorder_arg_mfn",
        "REORD_MP(mp, Fn<typename T::X>, typename T::X)\n\
         REORD_MP(mq, Fn<typename T::X>, typename T::X)",
        4,
    );
    push_macro(
        &mut cases,
        "macro_split_head_mfn",
        "MP_HEAD mp)(typename T::X);\nMP_HEAD mq)(typename T::X);",
        4,
    );
    push_macro(
        &mut cases,
        "macro_spec_shared_mfn",
        "SPEC_FN (Fn<typename T::X>::*mp)(typename T::X), (Fn<typename T::X>::*mq)(typename T::X);",
        5,
    );

    let preamble = "\
#define PASS(x) x
#define DECL_MP(id) void (Fn<typename T::X>::*id)(typename T::X);
#define TWO_MP void (Fn<typename T::X>::*mp)(int), (Fn<typename T::X>::*mq)(typename T::X);
#define DUP_MP(TY, ID) void (Fn<TY>::*ID)(TY);
#define REORD_MP(ID, CLS, ARG) void (CLS::*ID)(ARG);
#define MP_HEAD void (Fn<typename T::X>::*
#define SPEC_FN Fn<typename T::X>
template <class F> struct Fn {};
template <class A, class B> struct Pair {};
struct S1 { struct X {}; };
struct S2 { struct X {}; };
template <class T> struct Box {
";
    let epilogue = "\n};\nint _sz1 = sizeof(Box<S1>);\nint _sz2 = sizeof(Box<S2>);\n";

    let body_start_line = preamble.lines().count() as u32 + 1;
    assert!(cases.len() >= 100, "expected >= 100 matrix cells, got {}", cases.len());

    for case in &cases {
        let src = format!("{preamble}{}{epilogue}", case.body);
        let expected_locs: Vec<(u32, u32)> = if case.check_source_locs {
            let mut locs = Vec::new();
            for (idx, line) in case.body.lines().enumerate() {
                let line_no = body_start_line + idx as u32;
                for (pos, _) in line.match_indices("::X") {
                    let col_no = (pos + 2) as u32 + 1; // 1-based column of 'X'
                    locs.push((line_no, col_no));
                }
            }
            locs
        } else {
            Vec::new()
        };

        for keys in [false, true] {
            let opts = ParseOptions {
                written_refs: true,
                written_ref_keys: keys,
                verify_written_refs: true,
                ..ParseOptions::default()
            };
            with_ast_options(&src, &opts, 0, |ast, sm| {
                let refs = &ast.written_refs;
                assert!(
                    refs.spec_misses().is_empty(),
                    "case={} keys={keys}: unexpected spec misses: {:?}\nsrc:\n{src}",
                    case.name,
                    refs.spec_misses()
                );
                let mut found_locs = Vec::new();
                let mut dep_x_count = 0usize;
                for (id, row) in refs.iter() {
                    if row.flags & kiln_ast::written_refs::REF_DEPENDENT != 0
                        && row.role == RefRole::Type
                        && sm.span_text(row.range) == Some("X")
                    {
                        dep_x_count += 1;
                        let specs: Vec<_> = refs.specs_of(id).collect();
                        let lc = sm.line_col(sm.spelling_loc(row.range.lo)).unwrap();
                        assert_eq!(
                            specs.len(),
                            2,
                            "case={} keys={keys}: X at {}:{} expected 2 spec rows, got {specs:?}\nsrc:\n{src}",
                            case.name,
                            lc.line,
                            lc.col
                        );
                        assert!(
                            specs[0].1.entity.is_some()
                                && specs[1].1.entity.is_some()
                                && specs[0].1.entity != specs[1].1.entity,
                            "case={} keys={keys}: X at {}:{} spec rows must resolve to distinct S1::X / S2::X entities, got {specs:?}",
                            case.name,
                            lc.line,
                            lc.col
                        );
                        found_locs.push((lc.line, lc.col));
                    }
                }
                assert_eq!(
                    dep_x_count, case.expected_x,
                    "case={} keys={keys}: expected {} dependent X entries, got {dep_x_count}\nsrc:\n{src}",
                    case.name, case.expected_x
                );
                if case.check_source_locs {
                    found_locs.sort_unstable();
                    assert_eq!(
                        found_locs, expected_locs,
                        "case={} keys={keys}: mismatch in per-occurrence (line, col) positions\nsrc:\n{src}",
                        case.name
                    );
                }
            });
        }
    }

    // Fail-closed cells (design §7 item 5): residual order-dependent holes
    // (such as a nested parameter array bound registered after an outer return
    // type already claimed inside it, or a lambda with the same key inside an
    // array bound) must never silently drop an `X` — every dependent `X` has
    // either 2 distinct specialization rows or a fail-closed `spec_miss`.
    let fail_closed = [
        (
            "fail_closed_hole_after_outer_event",
            "void (*(*cb)(int (*q[sizeof(typename T::X)])(int)))(typename T::X);",
            true,
        ),
        (
            "fail_closed_lambda_in_array_bound",
            "int (*p[sizeof([](typename T::X) { return 0; })])(typename T::X);",
            false,
        ),
    ];
    for (name, body, expect_miss) in fail_closed {
        let src = format!("{preamble}{body}{epilogue}");
        let expected_x = count_source_x(body);
        for keys in [false, true] {
            let opts = ParseOptions {
                written_refs: true,
                written_ref_keys: keys,
                verify_written_refs: true,
                ..ParseOptions::default()
            };
            with_ast_options(&src, &opts, 0, |ast, sm| {
                let refs = &ast.written_refs;
                let miss_locs: std::collections::BTreeSet<(u32, u32)> = refs
                    .spec_misses()
                    .iter()
                    .map(|m| {
                        let lc = sm.line_col(sm.spelling_loc(m.at)).unwrap();
                        (lc.line, lc.col)
                    })
                    .collect();
                if expect_miss {
                    assert!(
                        !miss_locs.is_empty(),
                        "case={name} keys={keys}: expected fail-closed spec_miss, got none"
                    );
                }
                let mut dep_x = 0usize;
                for (id, row) in refs.iter() {
                    if row.flags & kiln_ast::written_refs::REF_DEPENDENT != 0
                        && row.role == RefRole::Type
                        && sm.span_text(row.range) == Some("X")
                    {
                        dep_x += 1;
                        let lc = sm.line_col(sm.spelling_loc(row.range.lo)).unwrap();
                        let specs: Vec<_> = refs.specs_of(id).collect();
                        let has_two_distinct = specs.len() == 2
                            && specs[0].1.entity.is_some()
                            && specs[1].1.entity.is_some()
                            && specs[0].1.entity != specs[1].1.entity;
                        let has_miss = miss_locs.contains(&(lc.line, lc.col));
                        assert!(
                            has_two_distinct || has_miss,
                            "case={name} keys={keys}: X at {}:{} has neither 2 distinct rows nor a spec-miss (specs={specs:?}, misses={miss_locs:?})",
                            lc.line,
                            lc.col
                        );
                    }
                }
                assert_eq!(dep_x, expected_x, "case={name} keys={keys}: expected {expected_x} X");
            });
        }
    }
}

/// WP-4477 (`[temp.deduct.call]`, `[dcl.fct]`): function template parameter
/// extents are keyed by the parameter declaration rather than comparing the
/// substitution anchor against the declarator-id, so call-site anchors during
/// explicit-argument substitution, deduction, redeclaration-after-call,
/// macro-spelled parameters, member-function-pointer parameters, trailing
/// return types, and default arguments all produce zero misses and exact
/// per-specialization rows.
#[test]
fn wp4477_function_template_param_extents_with_call_site_anchor() {
    let src = r"
#define PASS(x) x
template <class F> struct Fn {};
struct S1 { struct X {}; };
struct S2 { struct X {}; };

template <class T>
void fp(void (*cb)(typename T::X), typename T::X);

template <class T>
void mfp(void (Fn<typename T::X>::*mp)(typename T::X), PASS(typename T::X));

template <class T>
auto trailing_cb(void (*cb)(typename T::X), typename T::X = {}) -> Fn<typename T::X> {
    return {};
}

template <class T>
void with_default(void (*cb)(typename T::X) = nullptr);

template <class T>
void deduced_cb(void (*cb)(typename T::X), T*);

void cb1(S1::X) {}
void cb2(S2::X) {}

void call_site() {
    fp<S1>(nullptr, {});
    fp<S2>(nullptr, {});
    mfp<S1>(nullptr, {});
    mfp<S2>(nullptr, {});
    (void)trailing_cb<S1>(nullptr);
    (void)trailing_cb<S2>(nullptr);
    with_default<S1>();
    with_default<S2>();
    S1 s1{};
    S2 s2{};
    deduced_cb(cb1, &s1);
    deduced_cb(cb2, &s2);
}

// Redeclaration after the call site: `redecl_written_types` substitutes its
// parameters with its own parameter extents.
template <class T>
void fp(void (*cb)(typename T::X), typename T::X) {}

template <class T>
void mfp(void (Fn<typename T::X>::*mp)(typename T::X), PASS(typename T::X)) {}
";
    for keys in [false, true] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: keys,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        with_ast_options(src, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            assert!(
                refs.spec_misses().is_empty(),
                "keys={keys}: unexpected spec misses: {:?}",
                refs.spec_misses()
            );
            let mut dep_x = 0usize;
            for (id, row) in refs.iter() {
                if row.flags & kiln_ast::written_refs::REF_DEPENDENT != 0
                    && row.role == RefRole::Type
                    && sm.span_text(row.range) == Some("X")
                {
                    dep_x += 1;
                    let specs: Vec<_> = refs.specs_of(id).collect();
                    let lc = sm.line_col(sm.spelling_loc(row.range.lo)).unwrap();
                    assert_eq!(
                        specs.len(),
                        2,
                        "keys={keys}: X at {}:{} expected 2 spec rows, got {specs:?}",
                        lc.line,
                        lc.col
                    );
                    assert!(
                        specs[0].1.entity.is_some()
                            && specs[1].1.entity.is_some()
                            && specs[0].1.entity != specs[1].1.entity,
                        "keys={keys}: X at {}:{} must resolve to distinct S1::X / S2::X entities",
                        lc.line,
                        lc.col
                    );
                }
            }
            // fp(2) + mfp(3) + trailing_cb(3) + with_default(1) + deduced_cb(1)
            // + redecl fp(2) + redecl mfp(3) = 15 dependent X occurrences.
            assert_eq!(dep_x, 15, "keys={keys}: expected 15 dependent X entries");
        });
    }
}

/// WP-4477 (`[dcl.attr]`, `[dcl.decl]`): expression operands of declarator
/// attributes inside `[begin, end)` (such as `[[gnu::aligned(alignof(T::X))]]`,
/// `__attribute__((aligned(alignof(T::X))))`, and `[[clang::annotate(..., sizeof(T::X))]]`)
/// are pre-registered as holes on entry to `WrittenSide::Extent`, so outer type
/// substitution never claims an attribute's token and the exit sweep produces
/// zero spurious `spec-miss` entries.
#[test]
fn wp4477_declarator_attribute_operands_holed_in_extent() {
    let src = r#"
struct S1 { struct X { int v; }; };
struct S2 { struct X { double v; }; };

template <class T>
struct Attrs {
    typename T::X a [[gnu::aligned(alignof(typename T::X))]];
    typename T::X (*fp [[gnu::aligned(alignof(typename T::X))]])(typename T::X);
    typename T::X (*g [[gnu::aligned(alignof(typename T::X))]])(typename T::X),
                  (*h [[gnu::aligned(alignof(typename T::X))]])(typename T::X);
    typename T::X gnu_a __attribute__((aligned(alignof(typename T::X))));
    typename T::X ann_a [[clang::annotate("tag", sizeof(typename T::X))]];
};

template <class T>
void fn_attr(typename T::X (*p [[gnu::aligned(alignof(typename T::X))]])(typename T::X)) {}

Attrs<S1> a1;
Attrs<S2> a2;
void call_fn_attr() {
    fn_attr<S1>(nullptr);
    fn_attr<S2>(nullptr);
}
"#;
    for keys in [false, true] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: keys,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        with_ast_options(src, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            assert!(
                refs.spec_misses().is_empty(),
                "keys={keys}: unexpected spec misses: {:?}",
                refs.spec_misses()
            );
            let mut dep_x = 0usize;
            for (id, row) in refs.iter() {
                if row.flags & kiln_ast::written_refs::REF_DEPENDENT != 0
                    && row.role == RefRole::Type
                    && sm.span_text(row.range) == Some("X")
                {
                    dep_x += 1;
                    let specs: Vec<_> = refs.specs_of(id).collect();
                    let lc = sm.line_col(sm.spelling_loc(row.range.lo)).unwrap();
                    assert_eq!(
                        specs.len(),
                        2,
                        "keys={keys}: X at {}:{} expected 2 spec rows, got {specs:?}",
                        lc.line,
                        lc.col
                    );
                    assert!(
                        specs[0].1.entity.is_some()
                            && specs[1].1.entity.is_some()
                            && specs[0].1.entity != specs[1].1.entity,
                        "keys={keys}: X at {}:{} must resolve to distinct S1::X / S2::X entities",
                        lc.line,
                        lc.col
                    );
                }
            }
            // a(2) + fp(3) + g,h(5) + gnu_a(2) + ann_a(2) + fn_attr(3) = 17.
            assert_eq!(dep_x, 17, "keys={keys}: expected 17 dependent X entries");
        });
    }
}

const WP4789_OK_SRC: &str = "\
namespace N {
  int f(int);
  struct Tag { friend int h(Tag) { return 1; } };
}
using N::f;
struct M {
  int f(char);
  int f(short);
  template<class U> int mt(U);
  void t() { f((char)0); f((short)0); mt(0); mt<int>(0); }
};
struct Base { int u(char); int u(short); };
template<class T> struct MT : Base {
  using Base::u;
  int f(char);
  int f(short);
  static int s(char);
  static int s(short);
  template<class U> int mt(U);
  void t(T* p, N::Tag tag) {
    f((char)0);
    f((short)0);
    u((char)0);
    mt(0);
    mt<int>(0);
    this->f((char)0);
    MT::f((char)0);
    int (*fp)(char) = &s;
    (void)fp;
    h(tag);
    { using N::f; f(0); }
    [this] { f((char)0); }();
    [this](auto x) { f(x); }((short)0);
  }
  template<class U> int req_ok(U x) requires requires { f(x); } { return 1; }
  void use() { (void)req_ok((char)0); (void)req_ok((short)0); }
};
template struct MT<int>;
";

/// spec/ast.md §18.16.1 (WP-4789): successful unqualified implicit-`this`
/// member calls carry empty `Complete` route sets (`routes=none`) across
/// non-template entry rows (including second overloads and deduced member
/// templates), class-template specialization rows, member function templates,
/// lambdas capturing `this`, and `Satisfaction` key rows, while non-member
/// calls keep their ordinary/ADL routes and explicit/qualified/non-call member
/// uses stay `NotInScope` at both clang-compat 19 and 22.
#[test]
fn wp4789_successful_implicit_this_member_calls_carry_routes() {
    use kiln_ast::written_refs::{RouteState, SubstKind, SubstOutcome};

    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            std: kiln_lex::Std::Cxx20,
            ..ParseOptions::default()
        };
        with_ast_options(WP4789_OK_SRC, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            // Non-template entry rows (all 4 calls in M::t).
            for col in [14, 26, 39, 46] {
                let id = entry_at(refs, sm, (10, col));
                assert_eq!(refs.route_state(id), RouteState::Complete, "M::t col={col}");
                assert!(refs.routes(id).is_empty(), "M::t col={col}");
            }
            // Class-template spec rows for implicit-this calls -> Complete, routes=none.
            for (line, col) in
                [(21, 5), (22, 5), (23, 5), (24, 5), (25, 5), (32, 14), (33, 22), (35, 57)]
            {
                let pat = entry_at(refs, sm, (line, col));
                let specs: Vec<_> = refs.specs_of(pat).map(|(_, s)| *s).collect();
                assert!(!specs.is_empty(), "compat={clang_compat} {line}:{col}: missing spec row");
                for s in specs {
                    assert!(s.entity.is_some());
                    assert_eq!(
                        refs.spec_route_state(&s),
                        RouteState::Complete,
                        "compat={clang_compat} {line}:{col}"
                    );
                    assert!(refs.spec_routes(&s).is_empty(), "compat={clang_compat} {line}:{col}");
                }
            }
            // Non-member hidden friend `h(tag)` and block-scope `using N::f; f(0);`
            // keep their non-empty ADL / Ordinary routes.
            let h_id = entry_at(refs, sm, (30, 5));
            assert_eq!(refs.route_state(h_id), RouteState::Complete);
            assert!(!refs.routes(h_id).is_empty());
            let nf_id = entry_at(refs, sm, (31, 19));
            assert_eq!(refs.route_state(nf_id), RouteState::Complete);
            assert!(!refs.routes(nf_id).is_empty());
            // Explicit `this->f`, qualified `MT::f`, and non-call `&s` stay NotInScope.
            for (line, col) in [(26, 11), (27, 9), (28, 24)] {
                let pat = entry_at(refs, sm, (line, col));
                for (_, s) in refs.specs_of(pat) {
                    assert_eq!(
                        refs.spec_route_state(s),
                        RouteState::NotInScope,
                        "compat={clang_compat} {line}:{col} must stay NotInScope"
                    );
                }
            }
            // Satisfaction key rows for `requires { f(x); }` -> Complete, routes=none.
            let sat_rows = refs
                .subst_keys()
                .filter(|(_, k)| {
                    k.kind == SubstKind::Satisfaction && k.outcome == SubstOutcome::Substituted
                })
                .flat_map(|(kid, _)| refs.subst_rows(kid))
                .filter(|row| sm.span_text(refs.get(row.entry).range) == Some("f"))
                .inspect(|row| {
                    assert_eq!(refs.subst_route_state(row), RouteState::Complete);
                    assert!(refs.subst_routes(row).is_empty());
                })
                .count();
            assert_eq!(sat_rows, 2, "compat={clang_compat}: expected 2 satisfied sat rows");
        });
    }
}

/// spec/ast.md §18.16.1, C5 (WP-4789): unqualified implicit-`this` member calls
/// that depend on a dependent base (`D : Base, T` or `using T::f;`) MUST fail
/// closed as `RouteState::Incomplete` (never `Complete`), while a class
/// declaring `f` itself hides `T::f` per `[class.member.lookup]/2` and stays
/// `Complete`.
#[test]
fn wp4789_implicit_this_member_calls_dependent_bases_fail_closed() {
    use kiln_ast::written_refs::RouteState;

    const SRC: &str = "\
struct Empty {};
struct Base {
  int f(char);
  int f(short);
  int g(int);
  static int s(char);
  static int s(short);
};
template<class T> struct DOvl : Base, T {
  void m() { f((char)0); g(0); }
  struct Inner { void sm() { s((char)0); } };
};
template<class T> struct DUsing : T {
  using T::f;
  using T::g;
  using T::s;
  void m() { f((char)0); g(0); s((char)0); }
};
template<class T> struct DDeclares : T {
  int f(char);
  int f(short);
  void m() { f((char)0); }
};
template struct DOvl<Empty>;
template struct DUsing<Base>;
template struct DDeclares<Base>;
";

    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            std: kiln_lex::Std::Cxx20,
            ..ParseOptions::default()
        };
        with_ast_options(SRC, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            // Dependent-base spec rows -> MUST be Incomplete (never Complete).
            for (line, col) in [(10, 14), (17, 14), (17, 26), (17, 32)] {
                let pat = entry_at(refs, sm, (line, col));
                let specs: Vec<_> = refs.specs_of(pat).map(|(_, s)| *s).collect();
                assert_eq!(specs.len(), 1, "compat={clang_compat} {line}:{col}");
                assert_eq!(
                    refs.spec_route_state(&specs[0]),
                    RouteState::Incomplete,
                    "compat={clang_compat} {line}:{col} must be Incomplete"
                );
            }
            // Dependent-base entry rows (single `g(0)` in DOvl, inherited static `s` in Inner)
            // -> MUST be Incomplete (never Complete).
            for (line, col) in [(10, 26), (11, 30)] {
                let id = entry_at(refs, sm, (line, col));
                assert_eq!(
                    refs.route_state(id),
                    RouteState::Incomplete,
                    "compat={clang_compat} {line}:{col} must be Incomplete"
                );
            }
            // DDeclares declares `f` itself (hides T::f) -> Complete, routes=none.
            let dec_pat = entry_at(refs, sm, (22, 14));
            let dec_specs: Vec<_> = refs.specs_of(dec_pat).map(|(_, s)| *s).collect();
            assert_eq!(dec_specs.len(), 1, "compat={clang_compat}");
            assert_eq!(refs.spec_route_state(&dec_specs[0]), RouteState::Complete);
            assert!(refs.spec_routes(&dec_specs[0]).is_empty());
        });
    }

    // Failed implicit-this call in `D : Base, T` also fails closed to Incomplete.
    let fail_dep_src = "\
struct Empty {};
struct Base { int f(char); int f(short); };
template<class T> struct DFail : Base, T { void m(int* p) { f(p); } };
template struct DFail<Empty>;
";
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            std: kiln_lex::Std::Cxx20,
            ..ParseOptions::default()
        };
        with_ast_options(fail_dep_src, &opts, 1, |ast, sm| {
            let refs = &ast.written_refs;
            let pat = entry_at(refs, sm, (3, 61));
            let specs: Vec<_> = refs.specs_of(pat).map(|(_, s)| *s).collect();
            assert_eq!(specs.len(), 1, "compat={clang_compat}");
            assert_eq!(refs.spec_route_state(&specs[0]), RouteState::Incomplete);
        });
    }
}

fn assert_wp4757_case(label: &str, src: &str, expect_alias_rows: usize) {
    use kiln_ast::written_refs::{SubstKind, SubstOutcome};

    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat,
            std: kiln_lex::Std::Cxx20,
            ..ParseOptions::default()
        };
        let sm = SourceManager::new();
        let file =
            sm.add_virtual(&format!("{label}_{clang_compat}.cpp"), src.to_owned()).expect("loc");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(
            &sm,
            &DiagOptions { clang_compat, ..DiagOptions::default() },
            sink.clone(),
        );
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        let errs: Vec<_> = sink
            .diagnostics()
            .iter()
            .filter(|d| {
                d.level >= kiln_diag::Level::Error
                    || d.id == Some(kiln_diag::DiagId::drv_verify_written_refs)
            })
            .map(|d| format!("{:?}: {}", d.id, d.message))
            .collect();
        assert!(
            errs.is_empty(),
            "{label} compat={clang_compat}: unexpected errors/verifier faults:\n{}",
            errs.join("\n")
        );
        let refs = &tu.ast.written_refs;
        assert!(
            refs.spec_misses().is_empty(),
            "{label} compat={clang_compat}: unexpected spec-misses: {:?}",
            refs.spec_misses()
        );
        let mut failed_deductions = 0usize;
        let mut matched_alias = false;
        for (kid, k) in refs.subst_keys() {
            if k.kind == SubstKind::Deduction && k.outcome == SubstOutcome::Failed {
                failed_deductions += 1;
                assert_eq!(
                    k.unaccounted(),
                    Some(0),
                    "{label} compat={clang_compat}: Deduction key must be complete, got {:?}",
                    k.unaccounted()
                );
            }
            if k.kind == SubstKind::Alias
                && k.outcome == SubstOutcome::Substituted
                && refs.subst_rows(kid).len() == expect_alias_rows
                && k.unaccounted() == Some(0)
            {
                matched_alias = true;
            }
        }
        assert!(
            failed_deductions >= 1,
            "{label} compat={clang_compat}: expected at least one Failed Deduction key"
        );
        assert!(
            matched_alias,
            "{label} compat={clang_compat}: expected complete Alias key with {expect_alias_rows} row(s)"
        );
    }
}

/// WP-4757: canonical-root replay (`Sema::replay_alias_key_root`) under
/// `-fclang-compat=22` re-substitutes an alias template with canonical
/// arguments while `written_refs` is temporarily turned off. It must not leak
/// nested alias lookups or bound-lookup counts into an enclosing failed
/// `Deduction` attempt. Covers:
/// (a) `std::optional` converting-ctor shape (`not_self<U>` -> `rem_cvref_t<U>`
///     with sugared class-template-specialization reference arg `Opt<int>&`),
/// (b) `std::from_chars<long double>` shape (`is_std_int<T>` ->
///     `is_signed_int<T>` -> `rem_cv_t<T>` with sugared `SubstTemplateTypeParm`
///     arg), and
/// (c) a still-dependent carry expression inside a failing deduction whose
///     nested alias triggers canonical-root replay.
#[test]
fn wp4757_alias_root_replay_does_not_leak_attempt_misses() {
    let opt_src = "\
template<class T> struct rem_cv { using type = T; };
template<class T> struct rem_cv<const T> { using type = T; };
template<class T> using rem_cv_t = typename rem_cv<T>::type;
template<class T> struct rem_ref { using type = T; };
template<class T> struct rem_ref<T&> { using type = T; };
template<class T> using rem_ref_t = typename rem_ref<T>::type;
template<class T> using rem_cvref_t = typename rem_cv<typename rem_ref<T>::type>::type;

template<bool B, class T = void> struct en_if {};
template<class T> struct en_if<true, T> { using type = T; };
template<bool B, class T = void> using en_if_t = typename en_if<B, T>::type;

template<class T, class U> struct is_same { static constexpr bool value = false; };
template<class T> struct is_same<T, T> { static constexpr bool value = true; };

template<class T>
struct Opt {
    Opt() = default;
    template<class U> using not_self = is_same<Opt, rem_cvref_t<U>>;
    template<class U, en_if_t<!not_self<U>::value && is_same<T, U>::value, bool> = true>
    Opt(U&&) {}
    template<class U> Opt(const Opt<U>&) {}
};

void test() {
    Opt<int> x;
    Opt<long> cold(x);
    Opt<long> warm(x);
    (void)cold;
    (void)warm;
}
";

    let from_chars_src = "\
template<class T> struct rem_cv { using type = T; };
template<class T> struct rem_cv<const T> { using type = T; };
template<class T> using rem_cv_t = typename rem_cv<T>::type;

template<bool B, class T = void> struct en_if {};
template<class T> struct en_if<true, T> { using type = T; };
template<bool B, class T = void> using en_if_t = typename en_if<B, T>::type;

template<class T, class U> struct is_same { static constexpr bool value = false; };
template<class T> struct is_same<T, T> { static constexpr bool value = true; };

template<class... Bs> struct or_ { static constexpr bool value = false; };
template<class B, class... Bs> struct or_<B, Bs...> {
    static constexpr bool value = B::value || or_<Bs...>::value;
};

template<class T, class... Ts> using is_one_of = or_<is_same<T, Ts>...>;
template<class T> using is_signed_int = is_one_of<rem_cv_t<T>, int, long>;
template<class T> using is_std_int = or_<is_signed_int<T>>;

template<class T, en_if_t<or_<is_std_int<T>, is_same<char, rem_cv_t<T>>>::value, int> = 0>
void fc(T&) {}
void fc(const long double&) {}

void test() {
    long double ld = 0.0L;
    fc(ld);
    fc(ld);
}
";

    let carry_src = "\
template<class T> struct rem_cv { using type = T; };
template<class T> struct rem_cv<const T> { using type = T; };
template<class T> using rem_cv_t = typename rem_cv<T>::type;
template<class T> struct tag_of { using type = rem_cv_t<T>; static constexpr bool ok = false; };
template<class T> using wrap_t = tag_of<rem_cv_t<T>>;

template<bool B, class T = void> struct en_if {};
template<class T> struct en_if<true, T> { using type = T; };
template<bool B, class T = void> using en_if_t = typename en_if<B, T>::type;

template<class T> struct Box {};
template<class T, class U, en_if_t<wrap_t<T>::ok && (sizeof(U) > 0), int> = 0>
void g(T&, U) {}
void g(const Box<int>&, int) {}

void test() {
    Box<int> b;
    g(b, 1);
    g(b, 2);
}
";

    for (label, src, expect_alias_rows) in [
        ("optional_converting_ctor", opt_src, 2usize),
        ("from_chars_long_double", from_chars_src, 1usize),
        ("carry_expr_with_alias_replay", carry_src, 1usize),
    ] {
        assert_wp4757_case(label, src, expect_alias_rows);
    }
}

/// WP-4792 (`[temp.alias]`, `[temp.deduct]`, `spec/ast.md` §18.14.10):
/// when a canonical-root alias replay (`Sema::replay_alias_key_root`) runs
/// inside a carried, still-dependent type or expression node of an enclosing
/// failing deduction attempt, `in_written_resolution_trial()` must remain true
/// across nested `AliasTemplate` frames (`replaying_alias_root || !records_written_refs()`)
/// so semantic lookups inside the replay do not call `note_attempt_bound_lookup`
/// and inflate the carried node's bound-lookup delta.
#[test]
fn wp4792_alias_root_replay_inside_carried_still_dependent_node() {
    // During explicit-arg substitution of `probe_type<MyInt>(0, 0, 0)` ([temp.deduct]):
    // `T` substitutes to sugared `MyInt` while `U` stays dependent, so
    // `typename StillDep<Outer<T>, U>::type` is carried as still-dependent.
    // Substituting its first template argument `Outer<MyInt>` ([temp.alias])
    // triggers `replay_alias_key_root` with canonical `int`, which pushes a
    // nested `AliasTemplate` frame for `Inner<int>` and performs a concrete
    // member lookup on `Wrap<int>::type`. The attempt then fails SFINAE on
    // its second parameter (`typename Wrap<T>::missing`) before the carried
    // node ever resolves.
    let carried_type_src = "\
template<class X> struct Wrap { using type = X; };
template<class X> using Inner = typename Wrap<X>::type;
template<class X> using Outer = Inner<X>;
template<class A, class B> struct StillDep { using type = int; };

template<class T, class U>
int probe_type(typename StillDep<Outer<T>, U>::type, typename Wrap<T>::missing, U);
template<class T>
int probe_type(...);

using MyInt = int;
int r = probe_type<MyInt>(0, 0, 0);
";

    // Same mechanism on a carried, still-dependent expression node
    // (`StillDep<Outer<T>, U>::val` inside `decltype(...)`) during explicit-arg
    // substitution of `probe_expr<MyInt>(0, 0, 0)`.
    let carried_expr_src = "\
template<class X> struct Wrap { using type = X; };
template<class X> using Inner = typename Wrap<X>::type;
template<class X> using Outer = Inner<X>;
template<class A, class B> struct StillDep { static constexpr int val = 0; };

template<class T, class U>
int probe_expr(decltype(StillDep<Outer<T>, U>::val), typename Wrap<T>::missing, U);
template<class T>
int probe_expr(...);

using MyInt = int;
int r = probe_expr<MyInt>(0, 0, 0);
";

    for (label, src) in [
        ("carried_still_dependent_expr_with_nested_alias_replay", carried_expr_src),
        ("carried_still_dependent_type_with_nested_alias_replay", carried_type_src),
    ] {
        assert_wp4757_case(label, src, 1);
    }
}

const WP4669_CASES: &[(&str, &str)] = &[
    (
        "basic",
        "\
template<class... Xs> struct Tuple {};
template<class T> T& value();
template<class... T> struct Types {
  using type = Tuple<decltype(*value<T>())...>;
};
template<class Derived, class Tup, class... T>
struct Base {
  Base(int) {}
};
template<class... T>
struct Zip : Base<Zip<T...>, typename Types<T...>::type, T...> {
  using Base<Zip, typename Types<T...>::type, T...>::Base;
};
Zip<int*, int*> z(1);
",
    ),
    (
        "template_ctor_and_alias_and_ns",
        "\
namespace adt {
template<class... Xs> struct tuple {
  tuple() = default;
  template<class... Us> tuple(Us&&...) {}
};
template<class T> T& declval();
template<class... T>
struct ZipTupleType {
  using type = tuple<decltype(*declval<T>())...>;
};
template<class DerivedT, class ValueT>
struct iterator_facade_base {};
template<class DerivedT, class ValueT, class... Iters>
struct zip_common : iterator_facade_base<DerivedT, ValueT> {
  tuple<Iters...> iterators;
  zip_common(tuple<Iters...> &&ts) : iterators(ts) {}
  template<class... Args> zip_common(int, Args&&...) {}
};
template<class... Iters>
struct zip_shortest
    : zip_common<zip_shortest<Iters...>, typename ZipTupleType<Iters...>::type, Iters...> {
  using zip_common<zip_shortest, typename ZipTupleType<Iters...>::type, Iters...>::zip_common;
};
}
void f() {
  adt::zip_shortest<int*, int*> z1(adt::tuple<int*, int*>{});
  adt::zip_shortest<int*, int*> z2(1, 2, 3);
  (void)z1;
  (void)z2;
}
",
    ),
    (
        "alias_and_pack_base_and_nested_typename",
        "\
template<class... Xs> struct Tuple {};
template<class T> T& value();
template<class... T> using TypesAlias = Tuple<decltype(*value<T>())...>;
template<class... T> struct Types {
  struct Inner { using type = Tuple<decltype(*value<T>())...>; };
};
template<class Derived, class Tup, class... T>
struct Base {
  Base() = default;
  template<class U> Base(U = 0) {}
};
template<class... T>
struct ZipAlias : Base<ZipAlias<T...>, TypesAlias<T...>, T...> {
  using Base<ZipAlias, TypesAlias<T...>, T...>::Base;
};
template<class... T>
struct ZipNested : Base<ZipNested<T...>, typename Types<T...>::Inner::type, T...> {
  using Base<ZipNested, typename Types<T...>::Inner::type, T...>::Base;
};
template<class... Bs>
struct Multi : Bs... {
  using Bs::Bs...;
};
struct B1 { B1() = default; B1(int) {} };
struct B2 { B2() = default; B2(double) {} };
ZipAlias<int*, int*> za(1);
ZipNested<int*, int*> zn(1);
Multi<B1, B2> m1(1);
Multi<B1, B2> m2(2.0);
",
    ),
    (
        "direct_decltype_and_adl_in_using_base",
        "\
namespace adl {
struct Iter { int x; };
int& operator*(Iter& i) { return i.x; }
}
template<class... Xs> struct Tuple {};
template<class T> T& value();
template<class... T> struct Types {
  using type = Tuple<decltype(*value<T>())...>;
};
template<class Derived, class Tup, class... T>
struct Base {
  Base(int) {}
};
template<class... T>
struct Zip : Base<Zip<T...>, Tuple<decltype(*value<T>())...>, T...> {
  using Base<Zip, Tuple<decltype(*value<T>())...>, T...>::Base;
};
template<class... T>
struct ZipAdl : Base<ZipAdl<T...>, typename Types<T...>::type, T...> {
  using Base<ZipAdl, typename Types<T...>::type, T...>::Base;
};
Zip<int*, adl::Iter> z1(1);
ZipAdl<int*, adl::Iter> z2(1);
",
    ),
    (
        "dependent_member_base_partial_typedef_and_two_level",
        "\
template<class... Xs> struct Tuple {};
template<class T> T& value();
template<class... T> struct Types {
  using type = Tuple<decltype(*value<T>())...>;
};
template<class Derived, class Tup, class... T>
struct Base {
  Base(int) {}
};
template<class Derived, class Tup, class... T>
struct Mid : Base<Derived, Tup, T...> {
  using Base<Derived, Tup, T...>::Base;
};
struct Holder {
  template<class Tup> struct DepBase {
    DepBase(int) {}
  };
};
template<class H, class... T>
struct DepZip : H::template DepBase<typename Types<T...>::type> {
  using H::template DepBase<typename Types<T...>::type>::DepBase;
};
template<class... T>
struct AliasZip : Base<AliasZip<T...>, typename Types<T...>::type, T...> {
  using Super = Base<AliasZip, typename Types<T...>::type, T...>;
  using Super::Super;
};
template<class T> struct PartZip;
template<class... T>
struct PartZip<Tuple<T...>> : Base<PartZip<Tuple<T...>>, typename Types<T...>::type, T...> {
  using Base<PartZip, typename Types<T...>::type, T...>::Base;
};
template<class... T>
struct TwoLevel : Mid<TwoLevel<T...>, typename Types<T...>::type, T...> {
  using Mid<TwoLevel, typename Types<T...>::type, T...>::Mid;
};
DepZip<Holder, int*, double*> dz(1);
AliasZip<int*, double*> az(1);
PartZip<Tuple<int*, double*>> pz(1);
TwoLevel<int*, int*> tl(1);
",
    ),
    (
        "macro_empty_pack_qualified_multi_sfinae_and_pack_expansion",
        "\
namespace ns {
template<class... Xs> struct Tuple {};
template<class T> T& value();
template<class... T> struct Types {
  using type = Tuple<decltype(*value<T>())...>;
};
template<class Derived, class Tup, class... T>
struct Base {
  Base() = default;
  Base(int) {}
};
template<class Tup>
struct Base2 {
  Base2() = default;
  Base2(double) {}
};
template<class Derived, class Tup, class... T>
using BaseAlias = Base<Derived, Tup, T...>;
template<class T, class R = typename Types<T>::type>
using DefAlias = R;
}
#define INHERIT_BASE(D, ... ) using ns::Base<D, typename ns::Types<__VA_ARGS__>::type, __VA_ARGS__>::Base
template<class... T>
struct ZipMacro : ns::Base<ZipMacro<T...>, typename ns::Types<T...>::type, T...> {
  INHERIT_BASE(ZipMacro, T...);
};
template<class... T>
struct ZipEmpty : ns::Base<ZipEmpty<T...>, typename ns::Types<T...>::type, T...> {
  using ns::Base<ZipEmpty, typename ns::Types<T...>::type, T...>::Base;
};
template<class... T>
struct ZipMulti
    : ::ns::Base<ZipMulti<T...>, typename ::ns::Types<T...>::type, T...>,
      ::ns::Base2<typename ::ns::Types<T...>::type> {
  using ::ns::Base<ZipMulti, typename ::ns::Types<T...>::type, T...>::Base,
        ::ns::Base2<typename ::ns::Types<T...>::type>::Base2;
};
template<class... T>
struct ZipAlias : ns::BaseAlias<ZipAlias<T...>, typename ns::Types<T...>::type, T...> {
  using ns::BaseAlias<ZipAlias, typename ns::Types<T...>::type, T...>::BaseAlias;
};
template<class... T>
struct PackCtor : ns::Base<PackCtor<T...>, typename ns::Types<T>::type, T>... {
  using ns::Base<PackCtor, typename ns::Types<T>::type, T>::Base...;
};
template<class... T>
struct DefAliasZip : ns::Base<DefAliasZip<T...>, ns::DefAlias<T>..., T...> {
  using ns::Base<DefAliasZip, ns::DefAlias<T>..., T...>::Base;
};
template<class OuterT>
struct Outer {
  template<class... T>
  struct NestedZip : ns::Base<NestedZip<T...>, typename ns::Types<OuterT, T...>::type, T...> {
    using ns::Base<NestedZip, typename ns::Types<OuterT, T...>::type, T...>::Base;
  };
};
template<class... T>
auto make_zip(int n) -> decltype(ZipEmpty<T...>(n)) { return ZipEmpty<T...>(n); }
ZipMacro<int*, int*> zmac(1);
ZipEmpty<> ze(1);
ZipMulti<int*, int*> zm1(1);
ZipMulti<int*, int*> zm2(2.0);
ZipAlias<int*, int*> za(1);
PackCtor<int*, double*> pc;
PackCtor<> pc0;
DefAliasZip<int*> daz(1);
Outer<char*>::NestedZip<int*> nz(1);
auto zs = make_zip<int*, int*>(1);
",
    ),
];

fn check_wp4669_case(name: &str, src: &str, std: kiln_lex::Std, compat: u32, keys: bool) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("zip.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let diag = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &diag, sink.clone());
    let opts = ParseOptions {
        std,
        written_refs: true,
        written_ref_keys: keys,
        verify_written_refs: keys,
        clang_compat: compat,
        ..ParseOptions::default()
    };
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    let errs: Vec<String> = sink
        .diagnostics()
        .iter()
        .map(|d| {
            let lc = sm.line_col(d.span.lo).map_or((0, 0), |l| (l.line, l.col));
            format!("{}:{} {:?} {}", lc.0, lc.1, d.level, d.message)
        })
        .collect();
    assert_eq!(
        engine.error_count(),
        0,
        "case={name} std={std:?} compat={compat} keys={keys} diags:\n{}",
        errs.join("\n")
    );
    let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
    assert!(
        tu.ast.written_refs.spec_misses().is_empty(),
        "case={name} std={std:?} compat={compat} keys={keys} unexpected spec_misses:\n{dump}"
    );
    if keys {
        for (kid, key) in tu.ast.written_refs.subst_keys() {
            assert_eq!(
                key.unaccounted(),
                Some(0),
                "case={name} std={std:?} compat={compat}: key {kid:?} non-zero unaccounted:\n{dump}"
            );
            assert!(
                !tu.ast.written_refs.subst_diverged(kid),
                "case={name} std={std:?} compat={compat}: key {kid:?} diverged:\n{dump}"
            );
        }
    }
    let refs = &tu.ast.written_refs;
    for (wid, r) in refs.iter() {
        if r.flags & kiln_ast::written_refs::REF_DEPENDENT == 0 {
            continue;
        }
        let Some(lc) = sm.line_col(sm.spelling_loc(r.range.lo)) else { continue };
        let line_text = src.lines().nth((lc.line - 1) as usize).unwrap_or("");
        if !line_text.trim_start().starts_with("using ") || line_text.contains(" = ") {
            continue;
        }
        let has_spec = refs.specs().any(|(_, s)| {
            s.entry == wid
                && (s.entity.is_some() || s.flags & kiln_ast::written_refs::SPEC_BUILTIN != 0)
        });
        assert!(
            has_spec,
            "case={name} std={std:?} compat={compat} keys={keys}: \
             dependent entry at {}:{} ({line_text:?}) has NO concrete spec= row!\n{dump}",
            lc.line, lc.col
        );
    }
    if name == "basic" {
        for expected in [
            "11:52-11:56  type  'type' -> Types<int *, int *>::type@4:9 spec=Zip<int *, int *>@11:8",
            "12:41-12:45  type  'type' -> Types<int *, int *>::type@4:9 spec=Zip<int *, int *>@11:8",
            "12:54-12:58  using-decl  'Base' -> Base<Zip<int *, int *>, Tuple<int &, int &>, int *, int *>::Base@8:3 spec=Zip<int *, int *>@11:8",
        ] {
            assert!(
                dump.lines().any(|l| l == expected),
                "basic std={std:?} compat={compat} keys={keys}: missing `{expected}`:\n{dump}"
            );
        }
    }
}

#[test]
fn wp4669_inheriting_ctor_using_base_no_spec_miss() {
    for (name, src) in WP4669_CASES {
        for std in [kiln_lex::Std::Cxx17, kiln_lex::Std::Cxx20] {
            for compat in [19, 22] {
                for keys in [false, true] {
                    check_wp4669_case(name, src, std, compat, keys);
                }
            }
        }
    }
}

#[test]
fn wp4669_inheriting_ctor_using_concept_and_explicit_inst() {
    let concept_src = "\
template<class... Xs> struct Tuple {};
template<class T> T& value();
template<class... T> struct Types {
  using type = Tuple<decltype(*value<T>())...>;
};
template<class Derived, class Tup, class... T>
struct Base {
  Base(int) {}
};
template<class... T>
struct Zip : Base<Zip<T...>, typename Types<T...>::type, T...> {
  using Base<Zip, typename Types<T...>::type, T...>::Base;
};
template<class... T>
concept ZipConstructible = requires(int n) { Zip<T...>(n); };
template<class Arg, class... T>
concept ZipFrom = requires(Arg a) { Zip<T...>(a); };
static_assert(ZipConstructible<int*, int*>);
static_assert(ZipFrom<int, int*, int*>);
static_assert(!ZipFrom<const char*, int*, int*>);
template struct Zip<double*, double*>;
";
    for compat in [19, 22] {
        let sm = SourceManager::new();
        let file = sm.add_virtual("concept_zip.cpp", concept_src.to_owned()).expect("loc");
        let interner = Arc::new(Interner::new());
        let diag = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &diag, sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat: compat,
            ..ParseOptions::default()
        };
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "compat={compat} diags: {:?}", sink.diagnostics());
        let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
        assert!(
            tu.ast.written_refs.spec_misses().is_empty(),
            "compat={compat} unexpected spec_misses:\n{dump}"
        );
        let keys: Vec<_> = tu.ast.written_refs.subst_keys().collect();
        assert!(!keys.is_empty(), "compat={compat}: expected Satisfaction key\n{dump}");
        for (kid, key) in keys {
            assert_eq!(
                key.unaccounted(),
                Some(0),
                "compat={compat} key {kid:?} non-zero unaccounted:\n{dump}"
            );
            assert!(!tu.ast.written_refs.subst_diverged(kid), "compat={compat}:\n{dump}");
        }
        for needle in [
            "11:52-11:56  type  'type' -> Types<int *, int *>::type@4:9 spec=Zip<int *, int *>@11:8",
            "12:41-12:45  type  'type' -> Types<int *, int *>::type@4:9 spec=Zip<int *, int *>@11:8",
            "12:54-12:58  using-decl  'Base' -> Base<Zip<int *, int *>, Tuple<int &, int &>, int *, int *>::Base@8:3 spec=Zip<int *, int *>@11:8",
            "11:52-11:56  type  'type' -> Types<double *, double *>::type@4:9 spec=Zip<double *, double *>@21:17",
            "12:41-12:45  type  'type' -> Types<double *, double *>::type@4:9 spec=Zip<double *, double *>@21:17",
            "12:54-12:58  using-decl  'Base' -> Base<Zip<double *, double *>, Tuple<double &, double &>, double *, double *>::Base@8:3 spec=Zip<double *, double *>@21:17",
        ] {
            assert!(
                dump.lines().any(|l| l == needle),
                "compat={compat}: missing `{needle}`:\n{dump}"
            );
        }
    }
}

#[test]
fn wp4669_inheriting_ctor_using_cold_warm_parity() {
    let base_src = "\
template<class... Xs> struct Tuple {};
template<class T> T& value();
template<class... T> struct Types {
  using type = Tuple<decltype(*value<T>())...>;
};
template<class Derived, class Tup, class... T>
struct Base {
  Base(int) {}
};
template<class... T>
struct Zip : Base<Zip<T...>, typename Types<T...>::type, T...> {
  using Base<Zip, typename Types<T...>::type, T...>::Base;
};
";
    let cold_src = format!("{base_src}Zip<int*, int*> z(1);\n");
    let warm_src = format!(
        "{base_src}using Warm = typename Types<int*, int*>::type;\nZip<int*, int*> z(1);\n"
    );
    for compat in [19, 22] {
        let zip_rows = |src: &str| -> Vec<String> {
            let sm = SourceManager::new();
            let file = sm.add_virtual("parity.cpp", src.to_owned()).expect("loc");
            let interner = Arc::new(Interner::new());
            let diag = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &diag, sink.clone());
            let opts = ParseOptions {
                std: kiln_lex::Std::Cxx20,
                written_refs: true,
                written_ref_keys: true,
                verify_written_refs: true,
                clang_compat: compat,
                ..ParseOptions::default()
            };
            let tu = parse_tu(
                &sm,
                &interner,
                file,
                &engine,
                Target::for_arch(Arch::X86_64),
                &opts,
                ConstexprLimits::default(),
            );
            assert_eq!(engine.error_count(), 0, "compat={compat} diags: {:?}", sink.diagnostics());
            let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
            assert!(tu.ast.written_refs.spec_misses().is_empty(), "compat={compat}:\n{dump}");
            dump.lines()
                .filter(|l| l.contains("spec=Zip<int *, int *>"))
                .map(str::to_owned)
                .collect()
        };
        let cold = zip_rows(&cold_src);
        let warm = zip_rows(&warm_src);
        assert_eq!(cold.len(), 3, "compat={compat}: cold={cold:#?}");
        assert_eq!(cold, warm, "compat={compat}: cold vs warm Zip<int*, int*> rows diverged");
    }
}

/// WP-4786 (absorbing WP-3980 range-for, WP-2913 range-for, WP-3808):
/// dependent range-for pattern rows, complete definition-context ordinary
/// routes, per-specialization rows across every range/iterator shape (including
/// reduced LLVM `find_singleton`, `json::Array::Array`, and
/// `JSONScopedPrinter::printListImpl` patterns, member/ADL/hidden-friend/
/// rewritten-`==`, dependent-to-array, pack-expanded `{xs...}`, fold-expanded
/// heterogeneous pack of ranges, and still-dependent nested generic lambdas),
/// plus member-operator ADL sets (`WP-3808`).
#[test]
#[allow(clippy::too_many_lines, reason = "covers every dependent range-for and member-ADL shape")]
fn wp4786_dependent_range_for_all_shapes_and_member_adl() {
    use kiln_ast::written_refs::{
        REF_REWRITTEN, RefLookup, RouteKind, TokenLessCause, TokenLessRole,
    };

    let src = r"
namespace std {
  template <class T> struct initializer_list {
    const T *p;
    decltype(sizeof 0) n;
    const T *begin() const { return p; }
    const T *end() const { return p + n; }
  };
  template <class R, class... A> struct coroutine_traits {
    using promise_type = typename R::promise_type;
  };
  template <class P = void> struct coroutine_handle;
  template <> struct coroutine_handle<void> {
    static coroutine_handle from_address(void *) noexcept { return {}; }
  };
  template <class P> struct coroutine_handle : coroutine_handle<> {
    static coroutine_handle from_address(void *) noexcept { return {}; }
  };
}

// 1. Reduced STLExtras.h:1780 (`find_singleton`) — uninstantiated AND instantiated.
namespace stl_ns {
  struct DummyA {};
  bool operator!=(const DummyA &, const DummyA &) { return false; }
  template <class T, class RangeT>
  T *find_singleton_uninst(const RangeT &R) {
    T *First = nullptr;
    for (const auto &A : R) {
      if (First) return nullptr;
      First = &const_cast<T &>(A);
    }
    return First;
  }
}

// 2. Reduced JSON.h:175 (`Array::Array(const Collection&)`) — member ctor template
//    in a namespace with `operator!=`.
namespace json_ns {
  struct Value { int v; };
  bool operator!=(const Value &a, const Value &b) { return a.v != b.v; }
  struct Array {
    int count = 0;
    template <class Collection>
    Array(const Collection &C) {
      for (const auto &V : C) {
        count += V;
      }
    }
  };
}

// 3. Reduced ScopedPrinter.h:751 (`printListImpl`) — range-for inside lambda in
//    member function template instantiated with pointer-iterator ArrayRef<T>.
namespace sp_ns {
  template <class T> struct ArrayRef {
    const T *p;
    int n;
    const T *begin() const { return p; }
    const T *end() const { return p + n; }
  };
  struct Printer {
    int total = 0;
    template <class Fn> void run(Fn f) { f(); }
    template <class T> void printListImpl(const T &List) {
      run([&]() {
        for (const auto &Item : List)
          total += Item;
      });
    }
  };
}

// 4. Member begin/end + member !=/++/* (WP-3808: member !=/++/* MUST carry ADL,
//    member begin/end MUST NOT).
namespace mem_ns {
  struct It {
    int *p;
    bool operator!=(const It &o) const { return p != o.p; }
    It &operator++() { ++p; return *this; }
    int operator*() const { return *p; }
  };
  struct Vec {
    int a[2];
    It begin() { return {a}; }
    It end() { return {a + 2}; }
  };
}

// 5. ADL begin/end + hidden-friend rewritten operator== + non-member ++/*.
namespace hf_ns {
  struct It {
    int *p;
    friend bool operator==(It a, It b) { return a.p == b.p; }
  };
  It &operator++(It &a) { ++a.p; return a; }
  int operator*(It a) { return *a.p; }
  struct Seq { int a[2]; };
  It begin(Seq &s) { return {s.a}; }
  It end(Seq &s) { return {s.a + 2}; }
}

// 6. Generic dependent range-for instantiated with member, ADL/hidden-friend, and
//    dependent-range-becoming-array (`int[2]`).
template <class R> int sum_any(R &r) {
  int s = 0;
  for (auto x : r) s += x;
  return s;
}

// 7. Pack-expanded `{xs...}` range-for.
template <class... Ts> int sum_init_pack(Ts... xs) {
  int s = 0;
  for (auto x : {xs...}) s += x;
  return s;
}

// 8. Fold-expanded lambda over heterogeneous pack of ranges.
template <class... Rs> int sum_pack_ranges(Rs &...rs) {
  int s = 0;
  ([&] {
    for (auto x : rs) s += x;
  }(), ...);
  return s;
}

// 9. Still-dependent nested generic lambda inside outer template.
template <class Outer> int nested_gen_lam(Outer, mem_ns::Vec &mv, hf_ns::Seq &hs) {
  auto lam = [](auto &r) {
    int s = 0;
    for (auto x : r) s += x;
    return s;
  };
  return lam(mv) + lam(hs);
}

// 10. WP-3808 on OperatorCoAwait and DefaultedCmpMember with member operators.
namespace wp3808_ns {
  struct Ready {
    bool await_ready() const noexcept { return true; }
    void await_suspend(std::coroutine_handle<>) const noexcept {}
    void await_resume() const noexcept {}
  };
  struct Task {
    struct promise_type {
      Task get_return_object() { return {}; }
      Ready initial_suspend() noexcept { return {}; }
      Ready final_suspend() noexcept { return {}; }
      void return_void() {}
      void unhandled_exception() {}
    };
  };
  struct Aw {
    Ready operator co_await() const { return {}; }
  };
  Task coro(Aw a) { co_await a; }

  struct Field {
    int v;
    bool operator==(const Field &o) const { return v == o.v; }
  };
  struct Holder {
    Field f;
    bool operator==(const Holder &) const = default;
  };
  bool eq(const Holder &a, const Holder &b) { return a == b; }
}

int driver() {
  int arr[2] = {1, 2};
  json_ns::Array ja(arr);
  sp_ns::Printer pr;
  sp_ns::ArrayRef<int> aref{arr, 2};
  pr.printListImpl(aref);
  mem_ns::Vec mv{{3, 4}};
  hf_ns::Seq hs{{5, 6}};
  return ja.count
      + pr.total
      + sum_any(mv)
      + sum_any(hs)
      + sum_any(arr)
      + sum_init_pack(1, 2, 3)
      + sum_pack_ranges(mv, hs, arr)
      + nested_gen_lam(0, mv, hs);
}
";

    let (ast, dump) = parse_tl(src, kiln_lex::Std::Cxx20, false);

    // Every dependent CXXForRangeStmt recorded in `OperLookups::by_stmt` must
    // have complete pattern + specialization routes (`stmt_oper_routes_complete`).
    let mut dep_stmts: Vec<kiln_ast::StmtId> = Vec::new();
    for r in ast.token_less_selections().filter(|r| r.is_dependent()) {
        if let TokenLessCause::Stmt(s) = r.cause
            && !dep_stmts.contains(&s)
        {
            dep_stmts.push(s);
        }
    }
    assert!(
        dep_stmts.len() >= 7,
        "expected >= 7 dependent range-for stmts, got {}:\n{dump}",
        dep_stmts.len()
    );
    for &s in &dep_stmts {
        assert!(
            ast.dependent_stmt_oper_candidates(s).is_some(),
            "missing OperLookups::by_stmt for {s:?}"
        );
        assert!(
            ast.stmt_oper_routes_complete(s),
            "dependent range-for {s:?} must have complete routes:\n{dump}"
        );
        let pat_roles: Vec<_> = ast
            .token_less_for(TokenLessCause::Stmt(s))
            .filter(|r| r.is_dependent())
            .map(|r| r.role)
            .collect();
        for expected in [
            TokenLessRole::RangeBegin,
            TokenLessRole::RangeEnd,
            TokenLessRole::RangeNe,
            TokenLessRole::RangeInc,
            TokenLessRole::RangeDeref,
        ] {
            assert!(
                pat_roles.contains(&expected),
                "missing dependent pattern row {expected:?} on {s:?}"
            );
        }
    }

    // Uninstantiated `find_singleton_uninst` carries its definition-context
    // ordinary route to `stl_ns::operator!=`!
    let stl_ne = ast
        .token_less_selections()
        .find(|r| {
            r.is_dependent()
                && r.role == TokenLessRole::RangeNe
                && ast.token_less_routes(r).iter().any(|rt| {
                    matches!(rt.kind, RouteKind::Ordinary { .. })
                        && dump.contains("stl_ns::operator!=")
                })
        })
        .expect("find_singleton_uninst RangeNe pattern row");
    assert!(ast.token_less_routes_complete(stl_ne));

    // `json_ns::Array::Array` instantiated with `int[2]` has complete routes and
    // built-in per-spec rows for all 5 roles.
    assert!(
        dump.contains("spec=json_ns::Array::Array<int[2]>")
            && dump.contains("range-deref -> (builtin) in=json_ns::Array::Array"),
        "missing built-in spec rows for json_ns::Array::Array<int[2]>:\n{dump}"
    );

    // `sp_ns::Printer::printListImpl<sp_ns::ArrayRef<int>>` has all 5 roles.
    for role_s in ["range-begin", "range-end", "range-ne", "range-inc", "range-deref"] {
        assert!(
            dump.lines().any(|l| l.contains(role_s)
                && l.contains("spec=sp_ns::Printer::printListImpl<sp_ns::ArrayRef<int>>")),
            "missing {role_s} for printListImpl<ArrayRef<int>>:\n{dump}"
        );
    }

    // `sum_any<int[2]>` (dependent range becoming array): all 5 roles Builtin, adl=None, complete!
    let sum_any_arr_rows: Vec<_> = ast
        .token_less_selections()
        .filter(|r| {
            !r.is_dependent()
                && r.how == RefLookup::Builtin
                && r.spec.is_some()
                && matches!(
                    r.role,
                    TokenLessRole::RangeBegin
                        | TokenLessRole::RangeEnd
                        | TokenLessRole::RangeNe
                        | TokenLessRole::RangeInc
                        | TokenLessRole::RangeDeref
                )
        })
        .collect();
    assert!(
        sum_any_arr_rows.iter().all(|r| r.adl.is_none() && ast.token_less_routes_complete(r)),
        "built-in array/pointer iterator rows must have adl=None and complete routes"
    );

    // Member begin/end has adl=None; member !=/++/* has adl=Some (WP-3808)!
    for r in ast.token_less_selections().filter(|r| r.how == RefLookup::Member) {
        match r.role {
            TokenLessRole::RangeBegin | TokenLessRole::RangeEnd => {
                assert!(r.adl.is_none(), "member {:?} does not run ADL: {r:?}", r.role);
            }
            TokenLessRole::RangeNe
            | TokenLessRole::RangeInc
            | TokenLessRole::RangeDeref
            | TokenLessRole::OperatorCoAwait
            | TokenLessRole::DefaultedCmpMember => {
                assert!(r.adl.is_some(), "WP-3808: member {:?} must carry ADL set: {r:?}", r.role);
            }
            _ => {}
        }
    }

    // Hidden-friend rewritten `operator==` in `hf_ns`: `REF_REWRITTEN`, `how=Adl`, complete!
    let hf_ne = ast
        .token_less_selections()
        .find(|r| {
            !r.is_dependent()
                && r.role == TokenLessRole::RangeNe
                && r.flags & REF_REWRITTEN != 0
                && r.how == RefLookup::Adl
        })
        .expect("hidden-friend rewritten RangeNe");
    assert!(ast.token_less_routes_complete(hf_ne));
    assert!(
        ast.token_less_routes(hf_ne)
            .iter()
            .any(|rt| matches!(rt.kind, RouteKind::AdlFriend { .. })),
        "expected AdlFriend route for hidden-friend operator=="
    );

    // Pack-expanded `{xs...}`: all 5 roles recorded on `sum_init_pack<int, int, int>`.
    for role_s in ["range-begin", "range-end", "range-ne", "range-inc", "range-deref"] {
        assert!(
            dump.lines()
                .any(|l| l.contains(role_s) && l.contains("spec=sum_init_pack<int, int, int>")),
            "missing {role_s} for pack-expanded init-list range-for:\n{dump}"
        );
    }

    // Fold-expanded lambda over heterogeneous pack of ranges: distinct rows for
    // mem_ns::Vec::begin, hf_ns::begin, and (builtin) int[2] under one spec!
    assert!(
        dump.lines().any(|l| l.contains("range-begin -> mem_ns::Vec::begin")
            && l.contains("spec=sum_pack_ranges<mem_ns::Vec, hf_ns::Seq, int[2]>")),
        "missing mem_ns::Vec::begin in fold-expanded pack:\n{dump}"
    );
    assert!(
        dump.lines().any(|l| l.contains("range-begin -> hf_ns::begin")
            && l.contains("spec=sum_pack_ranges<mem_ns::Vec, hf_ns::Seq, int[2]>")),
        "missing hf_ns::begin in fold-expanded pack:\n{dump}"
    );
    assert!(
        dump.lines().any(|l| l.contains("range-begin -> (builtin)")
            && l.contains("spec=sum_pack_ranges<mem_ns::Vec, hf_ns::Seq, int[2]>")),
        "missing (builtin) int[2] in fold-expanded pack:\n{dump}"
    );

    // Still-dependent nested generic lambda: both instantiations attach to the
    // SAME root pattern `CXXForRangeStmt` (`nested_gen_lam`)!
    let nested_lam_begins: Vec<_> = ast
        .token_less_selections()
        .filter(|r| {
            !r.is_dependent()
                && r.role == TokenLessRole::RangeBegin
                && r.spec.is_some()
                && dump.contains("nested_gen_lam")
                && ast
                    .token_less_for(r.cause)
                    .any(|p| p.is_dependent() && p.role == TokenLessRole::RangeBegin)
        })
        .collect();
    assert!(!nested_lam_begins.is_empty());

    // Zero incomplete token-less routes and zero false Clang divergences!
    assert!(!dump.contains("routes=incomplete"), "expected zero incomplete routes:\n{dump}");
    assert!(
        ast.known_divergences().is_empty(),
        "expected zero Clang divergences on non-diverging shapes: {:?}",
        ast.known_divergences()
    );
}

/// WP-4786 (absorbing WP-3820 and WP-3824 range-for divergence):
/// Pins the dependent range-for operator binding rule against empirical
/// GCC 16.1 and Clang 19/22 behavior, and verifies that
/// `KnownDivergenceKind::RangeForDefinitionLookup` fires if and only if
/// Clang 19/22 diverge from Kiln/GCC.
///
/// Empirical oracle results (verified on g++-16 16.1.0, clang++-19, clang++-22,
/// `-std=c++20`):
/// - Positive cases (Clang 19/22 differ from Kiln/GCC -> divergence recorded):
///   1. `def_ns` non-member `!=`/`++`/`*` with deferred EOF instantiation
///      (even when called from inside `def_ns`): GCC-16 OK, Clang 19/22 ERR.
///   2. `def_ns` C++20 rewritten `operator==` with deferred EOF instantiation:
///      GCC-16 OK, Clang 19/22 ERR.
///   3. `def_ns` `operator*` beating ADL template `iter_ns::operator*` at EOF:
///      GCC-16 picks `def_ns` (returns 20), Clang 19/22 pick ADL (return 10).
///   4. `def_ns` `operator*` hiding global `::operator*` at EOF:
///      GCC-16 picks `def_ns` (returns 20), Clang 19/22 pick `::` (return 10).
///   5. Block-local `using op_ns::operator!=;` inside a `constexpr` template
///      function called inside `def_ns`: GCC-16 OK, Clang 19/22 ERR.
///   6. `def_ns` `auto`-return-type template called from outside `def_ns`:
///      GCC-16 OK, Clang 19/22 ERR.
/// - Negative controls (Clang 19/22 agree with Kiln/GCC -> NO divergence):
///   1. Global `::operator!=`/`++`/`*` declared before template: all OK.
///   2. Global `using op_ns::operator!=;` / `using namespace op_ns;` at `::`
///      before template: all OK.
///   3. `constexpr` template in `def_ns` instantiated immediately inside
///      `def_ns` (at namespace scope or inside a function in `def_ns`): all OK.
///   4. `auto`-return-type template in `def_ns` instantiated immediately
///      inside `def_ns`: all OK.
///   5. Member, ADL, Both, and Builtin range-for ops: all OK.
#[test]
#[allow(clippy::too_many_lines, reason = "positive and negative Clang 19/22 divergence matrix")]
fn wp4786_range_for_definition_lookup_pinned_and_divergences() {
    use kiln_ast::written_refs::KnownDivergenceKind;

    // Positive case 1: def_ns !=, ++, * deferred to EOF (even called from def_ns).
    let pos1 = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
}
namespace def_ns {
  bool operator!=(it_ns::It a, it_ns::It b) { return a.n != b.n; }
  void operator++(it_ns::It &a) { ++a.n; }
  int operator*(it_ns::It) { return 7; }
  template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
  int call_inside() { return sum(it_ns::R{}); }
}
";
    let (ast1, dump1) = parse_tl(pos1, kiln_lex::Std::Cxx20, false);
    assert_eq!(
        ast1.known_divergences().len(),
        3,
        "expected 3 divergences (!=, ++, *) for deferred def_ns range-for:\n{dump1}"
    );
    assert!(
        ast1.known_divergences()
            .iter()
            .all(|d| d.kind == KnownDivergenceKind::RangeForDefinitionLookup && d.entity.is_some())
    );
    assert!(
        dump1.lines().any(|l| l.starts_with("divergence  10:")
            && l.contains("range-for-definition-lookup -> def_ns::operator!=")),
        "missing expected divergence line:\n{dump1}"
    );

    // Positive case 2: def_ns rewritten operator== at EOF.
    let pos2 = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  void operator++(It &a) { ++a.n; }
  int operator*(It) { return 1; }
}
namespace def_ns {
  bool operator==(it_ns::It a, it_ns::It b) { return a.n == b.n; }
  template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
}
int f() { return def_ns::sum(it_ns::R{}); }
";
    let (ast2, dump2) = parse_tl(pos2, kiln_lex::Std::Cxx20, false);
    assert_eq!(ast2.known_divergences().len(), 1, "expected 1 divergence (rewritten ==):\n{dump2}");
    assert!(dump2.contains("range-for-definition-lookup -> def_ns::operator=="));

    // Positive case 3: def_ns beats ADL template at EOF (GCC: 20, Clang 19/22: 10).
    let pos3 = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
  template <class T> int operator*(T) { return 10; }
}
namespace def_ns {
  int operator*(it_ns::It) { return 20; }
  template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
}
int f() { return def_ns::sum(it_ns::R{}); }
";
    let (ast3, dump3) = parse_tl(pos3, kiln_lex::Std::Cxx20, false);
    assert_eq!(
        ast3.known_divergences().len(),
        1,
        "expected 1 divergence (def_ns beats ADL):\n{dump3}"
    );
    assert!(dump3.contains("range-for-definition-lookup -> def_ns::operator*"));

    // Positive case 4: def_ns hides global ::operator* at EOF (GCC: 20, Clang 19/22: 10).
    let pos4 = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
}
int operator*(it_ns::It) { return 10; }
namespace def_ns {
  int operator*(it_ns::It) { return 20; }
  template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
}
int f() { return def_ns::sum(it_ns::R{}); }
";
    let (ast4, dump4) = parse_tl(pos4, kiln_lex::Std::Cxx20, false);
    assert_eq!(
        ast4.known_divergences().len(),
        1,
        "expected 1 divergence (def_ns hides ::):\n{dump4}"
    );
    assert!(dump4.contains("range-for-definition-lookup -> def_ns::operator*"));

    // Positive case 5: block-local `using` inside constexpr template called inside def_ns.
    let pos5 = r"
namespace it_ns {
  struct It { int n; };
  struct R { constexpr It begin() const { return {0}; } constexpr It end() const { return {1}; } };
  constexpr void operator++(It &a) { ++a.n; }
  constexpr int operator*(It) { return 1; }
}
namespace op_ns {
  constexpr bool operator!=(it_ns::It a, it_ns::It b) { return a.n != b.n; }
}
namespace def_ns {
  template <class C> constexpr int sum(const C &c) {
    using op_ns::operator!=;
    int s = 0;
    for (auto x : c) s += x;
    return s;
  }
  constexpr int v = sum(it_ns::R{});
}
";
    let (ast5, dump5) = parse_tl(pos5, kiln_lex::Std::Cxx20, false);
    assert_eq!(
        ast5.known_divergences().len(),
        1,
        "expected 1 divergence (block-local using):\n{dump5}"
    );
    assert!(dump5.contains("range-for-definition-lookup -> op_ns::operator!="));

    // Positive case 6: auto-return template in def_ns called from outside def_ns.
    let pos6 = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  void operator++(It &a) { ++a.n; }
  int operator*(It) { return 1; }
}
namespace def_ns {
  bool operator!=(it_ns::It a, it_ns::It b) { return a.n != b.n; }
  template <class C> auto sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
}
int f() { return def_ns::sum(it_ns::R{}); }
";
    let (ast6, dump6) = parse_tl(pos6, kiln_lex::Std::Cxx20, false);
    assert_eq!(
        ast6.known_divergences().len(),
        1,
        "expected 1 divergence (auto outside def_ns):\n{dump6}"
    );
    assert!(dump6.contains("range-for-definition-lookup -> def_ns::operator!="));

    // Negative controls: Clang 19/22 agree with Kiln/GCC on ALL of these -> ZERO divergences!
    let neg = r"
namespace it1 {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
}
bool operator!=(it1::It a, it1::It b) { return a.n != b.n; }
void operator++(it1::It &a) { ++a.n; }
int operator*(it1::It) { return 1; }

namespace it2 {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  void operator++(It &a) { ++a.n; }
  int operator*(It) { return 1; }
}
namespace op_global {
  bool operator!=(it2::It a, it2::It b) { return a.n != b.n; }
}
using op_global::operator!=;

namespace it3 {
  struct It { int n; };
  struct R { constexpr It begin() const { return {0}; } constexpr It end() const { return {1}; } };
}
namespace def_imm {
  constexpr bool operator!=(it3::It a, it3::It b) { return a.n != b.n; }
  constexpr void operator++(it3::It &a) { ++a.n; }
  constexpr int operator*(it3::It) { return 1; }
  template <class C> constexpr int csum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
  template <class C> auto asum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
  constexpr int v1 = csum(it3::R{});
  int inside_fn() {
    constexpr int v2 = csum(it3::R{});
    return v2 + asum(it3::R{});
  }
}

template <class C> int sum_global(const C &c) { int s = 0; for (auto x : c) s += x; return s; }

int run_neg() {
  int arr[2] = {1, 2};
  return sum_global(it1::R{}) + sum_global(it2::R{}) + sum_global(arr) + def_imm::inside_fn();
}
";
    let (ast_neg, dump_neg) = parse_tl(neg, kiln_lex::Std::Cxx20, false);
    assert!(
        ast_neg.known_divergences().is_empty(),
        "negative controls must record ZERO divergences, got {:?}:\n{dump_neg}",
        ast_neg.known_divergences()
    );
    assert!(!dump_neg.contains("divergence  "));

    // Opt-in check: with `written_refs: false`, zero divergences are recorded.
    let sm = SourceManager::new();
    let file = sm.add_virtual("off.cpp", pos1.to_owned()).expect("loc");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, written_refs: false, ..ParseOptions::default() };
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine.error_count(), 0);
    assert!(tu.ast.known_divergences().is_empty());
}

/// WP-4786: dependent range-for completeness (`stmt_oper_routes_complete`)
/// requires all five roles on the pattern and on every specialization; non-plain
/// member `begin`/`end` calls (callable data members with `operator()`,
/// pointer-to-function data members, surrogate conversion data members) record
/// fail-closed `Member` rows with `routes=incomplete` (`adl=None`), while array
/// and mixed array+class templates remain complete.
#[test]
#[allow(clippy::too_many_lines, reason = "range-for completeness and non-plain member matrix")]
fn wp4786_range_for_completeness_and_non_plain_member_begin_end() {
    use kiln_ast::written_refs::{RefLookup, TokenLessCause, TokenLessRole};

    let helper = |src: &str| {
        let (ast, dump) = parse_tl(src, kiln_lex::Std::Cxx20, false);
        let stmts: Vec<kiln_ast::StmtId> = ast
            .token_less_selections()
            .filter(|r| r.is_dependent())
            .filter_map(|r| match r.cause {
                TokenLessCause::Stmt(s) => Some(s),
                _ => None,
            })
            .fold(Vec::new(), |mut acc, s| {
                if !acc.contains(&s) {
                    acc.push(s);
                }
                acc
            });
        (ast, dump, stmts)
    };

    let common = r"
struct It {
  int *p;
  bool operator!=(const It &o) const { return p != o.p; }
  It &operator++() { ++p; return *this; }
  int operator*() const { return *p; }
};
struct Vec {
  int a[2] = {1, 2};
  It begin() { return {a}; }
  It end() { return {a + 2}; }
};
struct Fn {
  int *a;
  It operator()() const { return {a}; }
};
struct R1 {
  int a[2] = {3, 4};
  Fn begin{a};
  Fn end{a + 2};
};
int g_arr[2] = {5, 6};
It mk_b() { return {g_arr}; }
It mk_e() { return {g_arr + 2}; }
struct R2 {
  It (*begin)() = mk_b;
  It (*end)() = mk_e;
};
struct Surr {
  using FP = It (*)();
  FP fn;
  operator FP() const { return fn; }
};
struct R3 {
  Surr begin{mk_b};
  Surr end{mk_e};
};
";

    // 1. Callable data member R1 (`Fn::operator()`): fail-closed Member rows,
    //    `stmt_oper_routes_complete == false`.
    let src_r1 = format!(
        "{common}\ntemplate<class T> int sum(T &t) {{ int s = 0; for (auto x : t) s += x; return s; }}\nint use() {{ R1 r; return sum(r); }}\n"
    );
    let (ast_r1, dump_r1, stmts_r1) = helper(&src_r1);
    assert_eq!(stmts_r1.len(), 1);
    assert!(
        !ast_r1.stmt_oper_routes_complete(stmts_r1[0]),
        "callable-member R1 must not be complete:\n{dump_r1}"
    );
    for role in [TokenLessRole::RangeBegin, TokenLessRole::RangeEnd] {
        let row = ast_r1
            .token_less_for(TokenLessCause::Stmt(stmts_r1[0]))
            .find(|r| !r.is_dependent() && r.role == role)
            .unwrap_or_else(|| panic!("missing fail-closed {role:?} row for R1:\n{dump_r1}"));
        assert_eq!(row.how, RefLookup::Member, "R1 {role:?} must be Member:\n{dump_r1}");
        assert!(row.adl.is_none(), "R1 {role:?} member lookup must not set ADL:\n{dump_r1}");
        assert!(
            !ast_r1.token_less_routes_complete(row),
            "R1 {role:?} must have routes=incomplete:\n{dump_r1}"
        );
    }

    // 2. Pointer-to-function data member R2: `how=Member` (NOT Adl!), `adl=None`,
    //    `routes=incomplete`, `stmt_oper_routes_complete == false`.
    let src_r2 = format!(
        "{common}\ntemplate<class T> int sum(T &t) {{ int s = 0; for (auto x : t) s += x; return s; }}\nint use() {{ R2 r; return sum(r); }}\n"
    );
    let (ast_r2, dump_r2, stmts_r2) = helper(&src_r2);
    assert_eq!(stmts_r2.len(), 1);
    assert!(
        !ast_r2.stmt_oper_routes_complete(stmts_r2[0]),
        "fn-ptr data member R2 must not be complete:\n{dump_r2}"
    );
    for role in [TokenLessRole::RangeBegin, TokenLessRole::RangeEnd] {
        let row = ast_r2
            .token_less_for(TokenLessCause::Stmt(stmts_r2[0]))
            .find(|r| !r.is_dependent() && r.role == role)
            .unwrap_or_else(|| panic!("missing fail-closed {role:?} row for R2:\n{dump_r2}"));
        assert_eq!(row.how, RefLookup::Member, "R2 {role:?} must be Member:\n{dump_r2}");
        assert!(row.adl.is_none(), "R2 {role:?} must have adl=None:\n{dump_r2}");
        assert!(
            !ast_r2.token_less_routes_complete(row),
            "R2 {role:?} must have routes=incomplete:\n{dump_r2}"
        );
    }

    // 3. Surrogate conversion data member R3: fail-closed Member rows, incomplete.
    let src_r3 = format!(
        "{common}\ntemplate<class T> int sum(T &t) {{ int s = 0; for (auto x : t) s += x; return s; }}\nint use() {{ R3 r; return sum(r); }}\n"
    );
    let (ast_r3, dump_r3, stmts_r3) = helper(&src_r3);
    assert_eq!(stmts_r3.len(), 1);
    assert!(
        !ast_r3.stmt_oper_routes_complete(stmts_r3[0]),
        "surrogate data member R3 must not be complete:\n{dump_r3}"
    );

    // 4. Array range-for (`int[N]`): complete!
    let src_arr = r"
template<class T> int sum(T &t) { int s = 0; for (auto x : t) s += x; return s; }
int use() { int a[3] = {1, 2, 3}; return sum(a); }
";
    let (ast_arr, dump_arr, stmts_arr) = helper(src_arr);
    assert_eq!(stmts_arr.len(), 1);
    assert!(
        ast_arr.stmt_oper_routes_complete(stmts_arr[0]),
        "array range-for must remain complete:\n{dump_arr}"
    );

    // 5. Mixed template instantiated with BOTH array `int[2]` AND normal class `Vec`: complete!
    let src_arr_vec = format!(
        "{common}\ntemplate<class T> int sum(T &t) {{ int s = 0; for (auto x : t) s += x; return s; }}\nint use() {{ int a[2] = {{1, 2}}; Vec v; return sum(a) + sum(v); }}\n"
    );
    let (ast_av, dump_av, stmts_av) = helper(&src_arr_vec);
    assert_eq!(stmts_av.len(), 1);
    assert!(
        ast_av.stmt_oper_routes_complete(stmts_av[0]),
        "mixed array + class template must be complete:\n{dump_av}"
    );

    // 6. Mixed template instantiated with BOTH normal class `Vec` AND `R1`: incomplete!
    let src_vec_r1 = format!(
        "{common}\ntemplate<class T> int sum(T &t) {{ int s = 0; for (auto x : t) s += x; return s; }}\nint use() {{ Vec v; R1 r; return sum(v) + sum(r); }}\n"
    );
    let (ast_vr, dump_vr, stmts_vr) = helper(&src_vec_r1);
    assert_eq!(stmts_vr.len(), 1);
    assert!(
        !ast_vr.stmt_oper_routes_complete(stmts_vr[0]),
        "mixed Vec + R1 template must be incomplete:\n{dump_vr}"
    );

    // 7. Fold-expanded pack containing BOTH `Vec` AND `R1` under one spec: incomplete!
    let src_fold_r1 = format!(
        "{common}\ntemplate<class... Rs> int sum_pack(Rs &...rs) {{ int s = 0; ([&] {{ for (auto x : rs) s += x; }}(), ...); return s; }}\nint use() {{ Vec v; R1 r; return sum_pack(v, r); }}\n"
    );
    let (fold_ast, fold_dump, fold_stmts) = helper(&src_fold_r1);
    assert_eq!(fold_stmts.len(), 1);
    assert!(
        !fold_ast.stmt_oper_routes_complete(fold_stmts[0]),
        "fold pack with Vec + R1 must be incomplete:\n{fold_dump}"
    );
}

/// WP-4786: full Clang 19/22 instantiation-scope (`CurScope`) + member/ADL/built-in
/// model for `KnownDivergenceKind::RangeForDefinitionLookup`.
///
/// Covers all four non-trivial divergence shapes where Kiln's winner is `Adl`,
/// `Member`, `Unqualified` (still visible at POI), or `Builtin`, plus ambiguity,
/// C++20 rewritten `==`, immediate caller-scope / block-`using` instantiations,
/// and negative controls where Clang picks the same canonical declaration.
#[test]
#[allow(clippy::too_many_lines, reason = "full positive and negative Clang divergence matrix")]
fn wp4786_range_for_clang_divergence_full_model() {
    use kiln_ast::written_refs::KnownDivergenceKind;

    // Shape 1: `div_hidden_global` — `def_ns` hides `::operator*(it_ns::It)` with
    // unrelated `operator*(Other)`; Kiln picks ADL template `it_ns::operator*`,
    // Clang 19/22 pick `::operator*`.
    let shape1 = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
  template <class T> int operator*(T) { return 10; }
}
int operator*(it_ns::It) { return 20; }
namespace def_ns {
  struct Other {};
  int operator*(Other) { return 99; }
  template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
}
int f() { return def_ns::sum(it_ns::R{}); }
";
    let (a1, d1) = parse_tl(shape1, kiln_lex::Std::Cxx20, false);
    assert_eq!(a1.known_divergences().len(), 1, "shape1 expected 1 divergence:\n{d1}");
    assert_eq!(a1.known_divergences()[0].kind, KnownDivergenceKind::RangeForDefinitionLookup);
    assert!(d1.contains("range-for-definition-lookup -> it_ns::operator*"), "shape1:\n{d1}");

    // Shape 2: `div_adl_better_at_poi` — ADL template `it_ns::operator*` vs better
    // non-template `::operator*(it_ns::It)` declared after the template definition.
    let shape2 = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
  template <class T> int operator*(T) { return 10; }
}
template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
int operator*(it_ns::It) { return 20; }
int f() { return sum(it_ns::R{}); }
";
    let (a2, d2) = parse_tl(shape2, kiln_lex::Std::Cxx20, false);
    assert_eq!(a2.known_divergences().len(), 1, "shape2 expected 1 divergence:\n{d2}");
    assert!(d2.contains("range-for-definition-lookup -> it_ns::operator*"), "shape2:\n{d2}");

    // Shape 3: `div_member_vs_later_global` — member `It::operator*() const` vs
    // better non-member `::operator*(It&)` declared at POI.
    let shape3 = r"
namespace it_ns {
  struct It {
    int n;
    int operator*() const { return 10; }
  };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
}
template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
int operator*(it_ns::It &) { return 20; }
int f() { return sum(it_ns::R{}); }
";
    let (a3, d3) = parse_tl(shape3, kiln_lex::Std::Cxx20, false);
    assert_eq!(a3.known_divergences().len(), 1, "shape3 expected 1 divergence:\n{d3}");
    assert!(d3.contains("range-for-definition-lookup -> it_ns::It::operator*"), "shape3:\n{d3}");

    // Shape 4: `div_unq_and_better_later` — `::operator*(const It&)` visible at def
    // vs better `::operator*(It&)` declared later before POI.
    let shape4 = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
}
int operator*(const it_ns::It &) { return 10; }
template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
int operator*(it_ns::It &) { return 20; }
int f() { return sum(it_ns::R{}); }
";
    let (a4, d4) = parse_tl(shape4, kiln_lex::Std::Cxx20, false);
    assert_eq!(a4.known_divergences().len(), 1, "shape4 expected 1 divergence:\n{d4}");
    assert!(d4.contains("range-for-definition-lookup -> operator*"), "shape4:\n{d4}");

    // Shape 5: ambiguity at POI (Kiln picks ADL `it_ns::operator*`, Clang is ambiguous).
    let shape5 = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
  int operator*(It) { return 10; }
}
template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
int operator*(it_ns::It) { return 20; }
int f() { return sum(it_ns::R{}); }
";
    let (a5, d5) = parse_tl(shape5, kiln_lex::Std::Cxx20, false);
    assert_eq!(a5.known_divergences().len(), 1, "shape5 expected 1 divergence:\n{d5}");
    assert!(d5.contains("range-for-definition-lookup -> it_ns::operator*"), "shape5:\n{d5}");

    // Shape 6: C++20 rewritten `operator==` template beaten by later non-template `::operator==`.
    let shape6 = r"
namespace it_ns {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  void operator++(It &a) { ++a.n; }
  int operator*(It) { return 10; }
  template <class T> bool operator==(T a, T b) { return a.n == b.n; }
}
template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
bool operator==(it_ns::It a, it_ns::It b) { return a.n != b.n; }
int f() { return sum(it_ns::R{}); }
";
    let (a6, d6) = parse_tl(shape6, kiln_lex::Std::Cxx20, false);
    assert_eq!(a6.known_divergences().len(), 1, "shape6 expected 1 divergence:\n{d6}");
    assert!(d6.contains("range-for-definition-lookup -> it_ns::operator=="), "shape6:\n{d6}");

    // Shape 7: built-in `!=` on `it_ns::E` beaten by later `::operator==(it_ns::E, it_ns::E)` at POI.
    let shape7 = r"
namespace it_ns {
  enum E { E0 = 0, E1 = 1 };
  struct R { E begin() const { return E0; } E end() const { return E1; } };
  E &operator++(E &e) { e = E1; return e; }
  int operator*(E) { return 10; }
}
template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
bool operator==(it_ns::E, it_ns::E) { return true; }
int f() { return sum(it_ns::R{}); }
";
    let (a7, d7) = parse_tl(shape7, kiln_lex::Std::Cxx20, false);
    assert_eq!(a7.known_divergences().len(), 1, "shape7 expected 1 divergence:\n{d7}");
    assert_eq!(a7.known_divergences()[0].entity, None, "builtin divergence entity must be None");
    assert!(d7.contains("range-for-definition-lookup -> (none)"), "shape7:\n{d7}");

    // Shape 8: immediate `constexpr` call inside `caller_ns` / block-local `using`.
    let shape8 = r"
namespace it_ns {
  struct It { int n; };
  struct R { constexpr It begin() const { return {0}; } constexpr It end() const { return {1}; } };
  constexpr bool operator!=(It a, It b) { return a.n != b.n; }
  constexpr void operator++(It &a) { ++a.n; }
  template <class T> constexpr int operator*(T) { return 10; }
}
namespace op_ns {
  constexpr int operator*(it_ns::It) { return 20; }
}
namespace def_ns {
  template <class C> constexpr int sum1(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
  template <class C> constexpr int sum2(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
}
namespace caller_ns {
  constexpr int operator*(it_ns::It) { return 20; }
  constexpr int v1 = def_ns::sum1(it_ns::R{});
}
int f() {
  using op_ns::operator*;
  constexpr int v2 = def_ns::sum2(it_ns::R{});
  return caller_ns::v1 + v2;
}
";
    let (a8, d8) = parse_tl(shape8, kiln_lex::Std::Cxx20, false);
    assert_eq!(a8.known_divergences().len(), 2, "shape8 expected 2 divergences:\n{d8}");

    // Negative controls: Clang picks the EXACT SAME canonical winner as Kiln -> ZERO divergences!
    let neg_all = r"
// N1: worse candidate declared later at POI
namespace n1 {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
  int operator*(It &) { return 10; }
}
template <class C> int sum_n1(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
int operator*(const n1::It &) { return 20; }

// N2: unrelated overload declared later at POI
namespace n2 {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
}
struct Unrel {};
int operator*(n2::It) { return 10; }
template <class C> int sum_n2(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
int operator*(Unrel) { return 20; }

// N3: redeclaration of the SAME operator after template def
namespace n3 {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
}
int operator*(n3::It);
template <class C> int sum_n3(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
int operator*(n3::It) { return 10; }

// N4: member wins over worse later global
namespace n4 {
  struct It { int n; int operator*() { return 10; } };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
}
template <class C> int sum_n4(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
int operator*(const n4::It &) { return 20; }

// N5: deferred call from caller_ns with caller_ns::operator* (Clang instantiates at ::)
namespace n5 {
  struct It { int n; };
  struct R { It begin() const { return {0}; } It end() const { return {1}; } };
  bool operator!=(It a, It b) { return a.n != b.n; }
  void operator++(It &a) { ++a.n; }
  template <class T> int operator*(T) { return 10; }
}
namespace def_n5 {
  template <class C> int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
}
namespace caller_n5 {
  int operator*(n5::It) { return 20; }
  int call() { return def_n5::sum(n5::R{}); }
}

// N6: immediate constexpr inside def_ns where def_ns hides ::operator*
namespace n6 {
  struct It { int n; };
  struct R { constexpr It begin() const { return {0}; } constexpr It end() const { return {1}; } };
  constexpr bool operator!=(It a, It b) { return a.n != b.n; }
  constexpr void operator++(It &a) { ++a.n; }
  template <class T> constexpr int operator*(T) { return 10; }
}
constexpr int operator*(n6::It) { return 20; }
namespace def_n6 {
  struct Other {};
  constexpr int operator*(Other) { return 99; }
  template <class C> constexpr int sum(const C &c) { int s = 0; for (auto x : c) s += x; return s; }
  constexpr int v = sum(n6::R{});
}

int run_neg() {
  return sum_n1(n1::R{}) + sum_n2(n2::R{}) + sum_n3(n3::R{}) + sum_n4(n4::R{})
      + caller_n5::call() + def_n6::v;
}
";
    let (aneg, dneg) = parse_tl(neg_all, kiln_lex::Std::Cxx20, false);
    assert!(
        aneg.known_divergences().is_empty(),
        "negative controls must record ZERO divergences, got {:?}:\n{dneg}",
        aneg.known_divergences()
    );
    assert!(!dneg.contains("routes=incomplete"), "probe must not leave incomplete routes:\n{dneg}");
}

/// WP-4804: substitution-key headers must distinguish class-type, pointer,
/// member-pointer, float, large-array NTTP values (`[temp.type]/2`) and
/// `CXXNewExpr` CTAD return types without header collisions.
#[test]
fn wp4804_subst_key_headers_distinguish_nttp_values_and_new_expr() {
    let src = r"
struct idx {
  const int* p;
  constexpr bool operator==(const idx&) const = default;
};
template <class T> inline constexpr int tag_v = 0;
template <idx Id> struct Box { using type = int; };
template <idx Id> using splice = typename Box<Id>::type;

// 1. Class-type NTTP with pointer to variable-template specializations.
using S1 = splice<idx{&tag_v<int>}>;
using S2 = splice<idx{&tag_v<double>}>;

// 2. Deduced `auto` NTTP with distinct pointer types to the same object / nullptr.
int g_obj = 0;
template <auto P> struct PtrBox { using type = decltype(P); };
template <auto P> using ptr_alias = typename PtrBox<P>::type;
using P1 = ptr_alias<&g_obj>;
using P2 = ptr_alias<(const int*)&g_obj>;
using P3 = ptr_alias<(const void*)&g_obj>;
using P4 = ptr_alias<(int*)nullptr>;
using P5 = ptr_alias<(char*)nullptr>;

// 3. Base subobject vs. complete object void* inside a class-type NTTP.
struct Base { int a; };
struct Derived : Base { int b; };
Derived g_der{1, 2};
struct VoidPtr { const void* p; };
template <VoidPtr V> struct VBox { using type = int; };
template <VoidPtr V> using v_alias = typename VBox<V>::type;
using V1 = v_alias<VoidPtr{&g_der}>;
using V2 = v_alias<VoidPtr{static_cast<const Base*>(&g_der)}>;

// 4. Diamond member-pointer conversion paths inside a class-type NTTP.
struct MA { int x; };
struct MB : MA {};
struct MC : MA {};
struct MD : MB, MC {};
struct MemPtr { int MD::* p; };
template <MemPtr M> struct MBox { using type = int; };
template <MemPtr M> using m_alias = typename MBox<M>::type;
using M1 = m_alias<MemPtr{static_cast<int MD::*>(static_cast<int MB::*>(&MA::x))}>;
using M2 = m_alias<MemPtr{static_cast<int MD::*>(static_cast<int MC::*>(&MA::x))}>;

// 5. Large array (>32 elements) inside a class-type NTTP differing past index 32.
struct LongStr {
  char buf[40];
  constexpr LongStr(char last) : buf{} { buf[39] = last; }
};
template <LongStr L> struct LBox { using type = int; };
template <LongStr L> using l_alias = typename LBox<L>::type;
using L1 = l_alias<LongStr{'a'}>;
using L2 = l_alias<LongStr{'b'}>;

// 6. Signed zero (+0.0 vs -0.0) inside a class-type NTTP.
struct Flt { double d; };
template <Flt F> struct FBox { using type = int; };
template <Flt F> using f_alias = typename FBox<F>::type;
using F1 = f_alias<Flt{+0.0}>;
using F2 = f_alias<Flt{-0.0}>;

// 7. Dependent CTAD `new` return types in overloaded function templates.
template <class T> struct NA { T v; NA(T x) : v(x) {} };
template <class T> struct NK { T v; NK(T x) : v(x) {} };
template <class T> auto f_new(T t) -> decltype(new NA(t)) { return new NA(t); }
template <class T> auto f_new(T t) -> decltype(new NK(t)) { return new NK(t); }
NA<int>* (*fn1)(int) = &f_new<int>;
NK<int>* (*fn2)(int) = &f_new<int>;
";
    for compat in [19, 22] {
        let sm = SourceManager::new();
        let file = sm.add_virtual("wp4804.cpp", src.to_owned()).expect("loc");
        let interner = Arc::new(Interner::new());
        let diag = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &diag, sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat: compat,
            ..ParseOptions::default()
        };
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "compat={compat} diags: {:?}", sink.diagnostics());
        assert!(
            tu.ast.written_refs.duplicate_subst_headers(&tu.ast, &sm, Some(file)).is_empty(),
            "compat={compat}: unexpected duplicate substitution-key headers"
        );
        let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
        assert!(dump.contains("idx{&tag_v<int>}"), "compat={compat}:\n{dump}");
        assert!(dump.contains("idx{&tag_v<double>}"), "compat={compat}:\n{dump}");
        assert!(dump.contains("(int *)&g_obj"), "compat={compat}:\n{dump}");
        assert!(dump.contains("(const int *)&g_obj"), "compat={compat}:\n{dump}");
        assert!(dump.contains("(const void *)&g_obj"), "compat={compat}:\n{dump}");
        assert!(dump.contains("(int *)nullptr"), "compat={compat}:\n{dump}");
        assert!(dump.contains("(char *)nullptr"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&g_der.(Base)"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&MA::x[base:MB->MD]"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&MA::x[base:MC->MD]"), "compat={compat}:\n{dump}");
        assert!(dump.contains("new NA("), "compat={compat}:\n{dump}");
        assert!(dump.contains("new NK("), "compat={compat}:\n{dump}");
    }
}

/// WP-4804: diamond base chains (pointer-to-base and pointer-to-field) and
/// template base classes (pointer-to-base, pointer-to-field, and member
/// pointers) stay distinct in substitution-key headers.
#[test]
fn wp4804_subst_key_headers_distinguish_diamond_and_template_base_paths() {
    let src = r"
struct VoidPtr { const void* p; };
template <VoidPtr V> struct VBox { using type = int; };
template <VoidPtr V> using v_alias = typename VBox<V>::type;

struct IntPtr { const int* p; };
template <IntPtr P> struct IBox { using type = int; };
template <IntPtr P> using i_alias = typename IBox<P>::type;

// 1. Diamond pointer-to-base and pointer-to-field subobject paths.
struct MA { int x; };
struct MB : MA {};
struct MC : MA {};
struct MD : MB, MC {};
MD g_md{};
using D1 = v_alias<VoidPtr{static_cast<const MA*>(static_cast<const MB*>(&g_md))}>;
using D2 = v_alias<VoidPtr{static_cast<const MA*>(static_cast<const MC*>(&g_md))}>;
using DF1 = i_alias<IntPtr{&static_cast<const MB&>(g_md).x}>;
using DF2 = i_alias<IntPtr{&static_cast<const MC&>(g_md).x}>;

// 2. Template-base pointer-to-base, pointer-to-field, and member-pointer paths.
template <int N> struct TB { int y; };
struct TE : TB<1>, TB<2> {};
TE g_te{};
using TB1 = v_alias<VoidPtr{static_cast<const TB<1>*>(&g_te)}>;
using TB2 = v_alias<VoidPtr{static_cast<const TB<2>*>(&g_te)}>;
using TBF1 = i_alias<IntPtr{&static_cast<const TB<1>&>(g_te).y}>;
using TBF2 = i_alias<IntPtr{&static_cast<const TB<2>&>(g_te).y}>;

struct TBase { int z; };
template <int N> struct TMid : TBase {};
struct TDer : TMid<1>, TMid<2> {};
struct TMemPtr { int TDer::* p; };
template <TMemPtr M> struct TMBox { using type = int; };
template <TMemPtr M> using tm_alias = typename TMBox<M>::type;
using TM1 = tm_alias<TMemPtr{static_cast<int TDer::*>(static_cast<int TMid<1>::*>(&TBase::z))}>;
using TM2 = tm_alias<TMemPtr{static_cast<int TDer::*>(static_cast<int TMid<2>::*>(&TBase::z))}>;
";
    for compat in [19, 22] {
        let sm = SourceManager::new();
        let file = sm.add_virtual("wp4804_bases.cpp", src.to_owned()).expect("loc");
        let interner = Arc::new(Interner::new());
        let diag = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &diag, sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            clang_compat: compat,
            ..ParseOptions::default()
        };
        let tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "compat={compat} diags: {:?}", sink.diagnostics());
        assert!(
            tu.ast.written_refs.duplicate_subst_headers(&tu.ast, &sm, Some(file)).is_empty(),
            "compat={compat}: unexpected duplicate substitution-key headers"
        );
        let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
        assert!(dump.contains("&g_md.(MB).(MA)"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&g_md.(MC).(MA)"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&g_md.(MB).(MA).x"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&g_md.(MC).(MA).x"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&g_te.(TB<1>)"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&g_te.(TB<2>)"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&g_te.(TB<1>).y"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&g_te.(TB<2>).y"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&TBase::z[base:TMid<1>->TDer]"), "compat={compat}:\n{dump}");
        assert!(dump.contains("&TBase::z[base:TMid<2>->TDer]"), "compat={compat}:\n{dump}");
    }
}

/// WP-4804: deeply nested class-type NTTP aggregates (`W<200>`, `W<500>`)
/// print completely without depth truncation or call-stack overflow in
/// substitution-key headers.
#[test]
fn wp4804_deep_aggregate_nttp_keys_do_not_truncate_or_overflow() {
    let run_depth = |depth: u32| {
        let src = format!(
            r"
template <int N> struct W {{
  W<N - 1> inner;
  constexpr W(int x) : inner(x) {{}}
}};
template <> struct W<0> {{
  int leaf;
  constexpr W(int x) : leaf(x) {{}}
}};
template <auto V> struct Box {{ using type = int; }};
template <auto V> using alias_v = typename Box<V>::type;

using A1 = alias_v<W<{depth}>(1)>;
using A2 = alias_v<W<{depth}>(2)>;
"
        );
        for compat in [19, 22] {
            let sm = SourceManager::new();
            let file = sm.add_virtual("wp4804_deep.cpp", src.clone()).expect("loc");
            let interner = Arc::new(Interner::new());
            let diag = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &diag, sink.clone());
            let opts = ParseOptions {
                std: kiln_lex::Std::Cxx20,
                written_refs: true,
                written_ref_keys: true,
                verify_written_refs: true,
                clang_compat: compat,
                ..ParseOptions::default()
            };
            let tu = parse_tu(
                &sm,
                &interner,
                file,
                &engine,
                Target::for_arch(Arch::X86_64),
                &opts,
                ConstexprLimits::default(),
            );
            assert_eq!(
                engine.error_count(),
                0,
                "depth={depth} compat={compat} diags: {:?}",
                sink.diagnostics()
            );
            assert!(
                tu.ast.written_refs.duplicate_subst_headers(&tu.ast, &sm, Some(file)).is_empty(),
                "depth={depth} compat={compat}: unexpected duplicate substitution-key headers"
            );
            let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
            let headers: Vec<&str> = dump
                .lines()
                .filter_map(|l| l.strip_prefix("keys  key="))
                .filter_map(|l| l.split_once(" rows=").map(|(h, _)| h))
                .collect();
            assert_eq!(headers.len(), 2, "depth={depth} compat={compat}:\n{dump}");
            for h in &headers {
                assert!(!h.contains("{...}"), "depth={depth} compat={compat}: truncated key {h}");
            }
            let open = "{".repeat(depth as usize + 1);
            let close = "}".repeat(depth as usize + 1);
            assert!(
                headers.iter().any(|h| h.contains(&format!("W<{depth}>{open}1{close}"))),
                "depth={depth} compat={compat}:\n{dump}"
            );
            assert!(
                headers.iter().any(|h| h.contains(&format!("W<{depth}>{open}2{close}"))),
                "depth={depth} compat={compat}:\n{dump}"
            );
        }
    };
    // Deep recursive template instantiation (W<200>, W<500>) needs more than
    // Rust's 2 MiB unit-test thread stack in unoptimized debug builds (sema
    // recursion); the aggregate printer itself is iterative (tested at depth
    // 5000 on the default stack in `kiln_ast::consts::print::tests`).
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run_depth(200);
            run_depth(500);
        })
        .expect("spawn")
        .join()
        .expect("W<200> and W<500>");
}

/// WP-4804: implicit-`this` member calls in template instantiations keep
/// their route set when nested argument calls or lazy instantiation of the
/// callee's body overwrite `spec_last` / `subst.last` before `act_on_call`.
#[test]
fn wp4804_nested_implicit_this_member_call_keeps_routes() {
    let src = r"
template <class T> struct Alloc {
  constexpr int tag() const { return 1; }
};
template <class T> struct Vec {
  Alloc<T> a;
  constexpr Vec() = default;
  constexpr explicit Vec(Alloc<T> al) : a(al) {}
  constexpr const Alloc<T>& base_alloc() const { return a; }
  constexpr Alloc<T> get_allocator() const { return Alloc<T>(base_alloc()); }
  constexpr int leaf() const { return a.tag(); }
  constexpr int outer(int x) const { return x; }
  constexpr int run() const {
    Vec tmp(get_allocator());
    return outer(leaf()) + tmp.leaf();
  }
};
constexpr int v = Vec<int>{}.run();
static_assert(v == 2);
";
    for keys in [false, true] {
        let sm = SourceManager::new();
        let file = sm.add_virtual("wp4804_routes.cpp", src.to_owned()).expect("loc");
        let interner = Arc::new(Interner::new());
        let diag = DiagOptions::default();
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &diag, sink.clone());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: keys,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        let _tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "keys={keys} diags: {:?}", sink.diagnostics());
    }
}

const WP4809_SRC: &str = "\
template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;

template<class T> inline constexpr bool IsNullable = false;
template<class T> inline constexpr bool IsNullable<T*> = true;

template<class T, class Enable = void> struct ValueIsPresent {
  static bool isPresent(const T&) { return true; }
};
template<class T>
struct ValueIsPresent<T, enable_if_t<IsNullable<T>>> {
  static bool isPresent(const T& t) { return bool(t); }
};

template<class Outer> struct Wrap {
  template<class T, class Enable = void> struct VIP {};
  template<class T> struct VIP<T, enable_if_t<IsNullable<T>>> {};
  template<class U> using Res = enable_if_t<IsNullable<U>>;
  template<class U, bool B = IsNullable<U>> static bool check() { return B; }
};

template<class T, bool B = IsNullable<T>> struct Holder {};
template<class U> struct UseHolder { Holder<U> h; };

namespace inner {
  template<class T> inline constexpr bool AliasedFlag = false;
}
namespace mid {
  using inner::AliasedFlag;
}
namespace outer_ns {
  using mid::AliasedFlag;
  template<class T, bool B = AliasedFlag<T>> struct AliasedHolder {};
  template<class U> struct UseAliased {
    AliasedHolder<U> h;
    using R = enable_if_t<outer_ns::AliasedFlag<U>>;
  };
}

struct BaseFlag {
  template<class U> static constexpr bool MemberFlag = true;
};
template<class T> struct DerivedFlag : BaseFlag {
  using BaseFlag::MemberFlag;
  template<class U> static auto m() -> enable_if_t<MemberFlag<U>>;
};

namespace scope_v {
  template<class T> inline constexpr bool same_name = true;
  template<class T> constexpr bool use_v_unqual() { return same_name<T>; }
}
namespace scope_f {
  template<class T> constexpr bool same_name() { return false; }
  template<class T> constexpr bool use_f_unqual() { return same_name<T>(); }
}
template<class T> constexpr bool use_v_qual() { return scope_v::same_name<T>; }
template<class T> constexpr bool use_f_qual() { return scope_f::same_name<T>(); }

template<class T> int ovl(T);
template<class T> int ovl(T, int);
template<class T> int call_ovl(T x) { return ovl(x); }
template<class T> int call_ovl_tid(T x) { return ovl<T>(x); }

int plain_var = 1;
template<class T> constexpr bool dep_qual_flag() { return T::template MemberFlag<T>; }

void instantiate() {
  (void)ValueIsPresent<int*>::isPresent(nullptr);
  Wrap<int> w; (void)w;
  DerivedFlag<int> d; (void)d;
  (void)IsNullable<int>;
  (void)plain_var;
}
";

fn wp4809_find_var_template(ast: &kiln_ast::Ast, name: &str) -> kiln_ast::ids::DeclId {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::ids::DeclId;

    (1..ast.decls.len())
        .map(|i| DeclId::new(i as u32))
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::VarTemplate
                && ast.first(d) == d
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .unwrap_or_else(|| panic!("missing VarTemplate '{name}'"))
}

#[allow(clippy::too_many_lines, reason = "end-to-end variable-template-id matrix check")]
fn wp4809_check_exprs(ast: &kiln_ast::Ast, sm: &SourceManager, compat: u32, keys: bool) {
    use std::collections::HashMap;

    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;
    use kiln_ast::ids::{DeclId, ExprId};

    let is_nullable = wp4809_find_var_template(ast, "IsNullable");
    let aliased_flag = wp4809_find_var_template(ast, "AliasedFlag");
    let member_flag = wp4809_find_var_template(ast, "MemberFlag");
    let same_name_var = wp4809_find_var_template(ast, "same_name");

    let mut written_by_loc: HashMap<kiln_source::Loc, (Option<DeclId>, Option<DeclId>)> =
        HashMap::new();
    for (_, r) in ast.written_refs.iter() {
        written_by_loc.insert(sm.spelling_loc(r.range.lo), (r.entity, r.found));
    }

    let mut is_nullable_nodes = Vec::new();
    let mut aliased_nodes = Vec::new();
    let mut member_nodes = Vec::new();
    let mut same_name_var_nodes = Vec::new();
    let mut non_var_ules = 0usize;
    let mut dep_qual_seen = 0usize;

    for i in 1..ast.exprs.len() {
        let e = ExprId::new(i as u32);
        let k = ast.exprs.get(e).kind();
        let got = ast.unresolved_var_template_with_shadow(e);
        assert_eq!(ast.unresolved_var_template(e), got.map(|(t, _)| t));
        if k == ExprKind::DependentScopeDeclRefExpr {
            dep_qual_seen += 1;
            assert_eq!(got, None);
            continue;
        }
        if k != ExprKind::UnresolvedLookupExpr {
            assert_eq!(got, None, "non-UnresolvedLookupExpr {k:?} must return None");
            continue;
        }
        let uname = ast.unresolved_name(e).as_ident().map_or("", |s| ast.symbols().as_str(s));
        let loc = sm.spelling_loc(ast.exprs.get(e).loc());
        let lc = sm.line_col(loc).expect("lc");
        match uname {
            "IsNullable" => {
                assert_eq!(got, Some((is_nullable, None)), "compat={compat} keys={keys} at {lc:?}");
                is_nullable_nodes.push((e, lc));
            }
            "AliasedFlag" => {
                let (t, sh) = got.expect("AliasedFlag must bind to VarTemplate");
                assert_eq!(t, aliased_flag, "compat={compat} keys={keys} at {lc:?}");
                let sh = sh.expect("AliasedFlag must preserve UsingShadow");
                assert_eq!(ast.decls.get(sh).kind(), DeclKind::UsingShadow);
                aliased_nodes.push((e, lc));
            }
            "MemberFlag" => {
                let (t, sh) = got.expect("MemberFlag must bind to VarTemplate");
                assert_eq!(t, member_flag, "compat={compat} keys={keys} at {lc:?}");
                let sh = sh.expect("MemberFlag must preserve UsingShadow");
                assert_eq!(ast.decls.get(sh).kind(), DeclKind::UsingShadow);
                member_nodes.push((e, lc));
            }
            "same_name" if lc.line == 51 || lc.line == 57 => {
                assert_eq!(got, Some((same_name_var, None)), "at {lc:?}");
                same_name_var_nodes.push((e, lc));
            }
            "same_name" | "ovl" => {
                assert_eq!(
                    got, None,
                    "function template / overload '{uname}' at {lc:?} must return None"
                );
                non_var_ules += 1;
            }
            _ => {}
        }
        // Single-source-of-truth parity with written-refs on every pattern node
        // (instantiation copies of class-template members hold the instantiated
        // class's `UsingShadow`, whose `instantiated_from` is the pattern's).
        if let Some((t, sh)) = got
            && let Some(&(wr_ent, wr_found)) = written_by_loc.get(&loc)
        {
            assert_eq!(wr_ent, Some(t), "written_refs entity mismatch at {lc:?}");
            if let Some(wf) = wr_found {
                let sh_matches = sh == Some(wf)
                    || sh.is_some_and(|s| {
                        ast.strip_shadow(s) == t && ast.decls.get(s).kind() == DeclKind::UsingShadow
                    });
                assert!(
                    sh_matches,
                    "written_refs found mismatch at {lc:?}: wr_found={wf:?} sh={sh:?}"
                );
            }
        }
    }

    // Pattern + instantiation/default-arg copies:
    // - IsNullable: line 12 (ValueIsPresent partial spec), line 18 (Wrap::VIP pattern + Wrap<int>::VIP copy),
    //   line 19 (Wrap::Res pattern + Wrap<int>::Res copy), line 20 (Wrap::check pattern + Wrap<int>::check copy),
    //   line 23 (Holder default arg pattern + UseHolder<U> default-arg substitution copy).
    assert!(
        is_nullable_nodes.iter().filter(|(_, lc)| lc.line == 12).count() >= 1,
        "Casting.h ValueIsPresent partial spec head missing: {is_nullable_nodes:?}"
    );
    assert!(
        is_nullable_nodes.iter().filter(|(_, lc)| lc.line == 18).count() >= 2,
        "partial-spec instantiation copy missing: {is_nullable_nodes:?}"
    );
    assert!(
        is_nullable_nodes.iter().filter(|(_, lc)| lc.line == 19).count() >= 2,
        "class-template member alias instantiation copy missing: {is_nullable_nodes:?}"
    );
    assert!(
        is_nullable_nodes.iter().filter(|(_, lc)| lc.line == 20).count() >= 2,
        "function default-arg instantiation copy missing: {is_nullable_nodes:?}"
    );
    assert!(
        is_nullable_nodes.iter().filter(|(_, lc)| lc.line == 23).count() >= 2,
        "default template-argument substitution copy missing: {is_nullable_nodes:?}"
    );
    // AliasedFlag: line 34 (pattern + UseAliased default-arg copy) + line 37 (qualified).
    assert!(
        aliased_nodes.iter().filter(|(_, lc)| lc.line == 34).count() >= 2,
        "using-shadowed default-arg copy missing: {aliased_nodes:?}"
    );
    assert!(
        aliased_nodes.iter().any(|(_, lc)| lc.line == 37),
        "qualified using-shadowed VarTemplate missing: {aliased_nodes:?}"
    );
    // MemberFlag: line 46 (DerivedFlag pattern + DerivedFlag<int> instantiation copy).
    assert!(
        member_nodes.iter().filter(|(_, lc)| lc.line == 46).count() >= 2,
        "class using-shadowed instantiation copy missing: {member_nodes:?}"
    );
    assert_eq!(same_name_var_nodes.len(), 2, "unqualified + qualified var same_name");
    assert!(non_var_ules >= 4, "function template same_name + ovl controls: {non_var_ules}");
    assert!(dep_qual_seen >= 1, "dependent qualifier control missing");

    // Confirm instantiation copies genuinely lack their own written-ref rows
    // (one written-ref row per written occurrence, multiple AST ExprIds).
    let is_nullable_wr_count =
        ast.written_refs.iter().filter(|(_, r)| r.entity == Some(is_nullable)).count();
    assert!(
        is_nullable_nodes.len() > is_nullable_wr_count,
        "expected more IsNullable ULEs ({}) than written-ref rows ({is_nullable_wr_count})",
        is_nullable_nodes.len()
    );
}

#[test]
fn wp4809_unresolved_var_template_query_and_copies() {
    for compat in [19, 22] {
        for keys in [false, true] {
            let sm = SourceManager::new();
            let file = sm.add_virtual("wp4809.cpp", WP4809_SRC.to_owned()).expect("loc");
            let interner = Arc::new(Interner::new());
            let diag = DiagOptions { clang_compat: compat, ..DiagOptions::default() };
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &diag, sink.clone());
            let opts = ParseOptions {
                std: kiln_lex::Std::Cxx20,
                written_refs: true,
                written_ref_keys: keys,
                verify_written_refs: true,
                decl_extents: true,
                clang_compat: compat,
                ..ParseOptions::default()
            };
            let tu = parse_tu(
                &sm,
                &interner,
                file,
                &engine,
                Target::for_arch(Arch::X86_64),
                &opts,
                ConstexprLimits::default(),
            );
            assert_eq!(engine.error_count(), 0, "{:?}", sink.diagnostics());
            assert!(tu.ast.written_refs.spec_misses().is_empty());
            wp4809_check_exprs(&tu.ast, &sm, compat, keys);
        }
    }

    // Ambiguous lookup error control: every expression returns None.
    let ambig_src = "\
namespace A { template<class T> constexpr bool amb = true; }
namespace B { template<class T> constexpr bool amb = false; }
using namespace A;
using namespace B;
template<class T> constexpr bool f() { return amb<T>; }
";
    let sm = SourceManager::new();
    let file = sm.add_virtual("ambig.cpp", ambig_src.to_owned()).expect("loc");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &ParseOptions { std: kiln_lex::Std::Cxx20, written_refs: true, ..ParseOptions::default() },
        ConstexprLimits::default(),
    );
    assert!(engine.error_count() > 0, "ambiguous lookup must diagnose");
    for i in 1..tu.ast.exprs.len() {
        let e = kiln_ast::ids::ExprId::new(i as u32);
        assert_eq!(tu.ast.unresolved_var_template(e), None);
    }
}

fn collect_wp4824_tmpl_arg0s(
    ast: &kiln_ast::Ast,
    ty: kiln_ast::QualType,
    tmpl_name: &str,
    out: &mut Vec<kiln_ast::types::ArgView>,
) {
    use kiln_ast::types::{ArgView, Nns, TypeView};

    match ast.types.view(ty.ty()) {
        TypeView::TemplateSpecialization { name, args, underlying, .. } => {
            if let Some(d) = ast.types.template_decl(name)
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == tmpl_name)
                && let Some(&a0) = ast.types.args(args).first()
            {
                out.push(a0.view());
            }
            for &a in ast.types.args(args) {
                if let ArgView::Type(t) = a.view() {
                    collect_wp4824_tmpl_arg0s(ast, t, tmpl_name, out);
                }
            }
            if let Some(u) = underlying {
                collect_wp4824_tmpl_arg0s(ast, u, tmpl_name, out);
            }
        }
        TypeView::DependentName { nns, .. }
        | TypeView::DependentTemplateSpecialization { nns, .. } => {
            let mut cur = Some(nns);
            while let Some(n) = cur {
                if let Nns::Type { ty, .. } = ast.types.nns_view(n) {
                    collect_wp4824_tmpl_arg0s(ast, ty, tmpl_name, out);
                }
                cur = ast.types.nns_prefix(n);
            }
        }
        TypeView::Pointer(inner)
        | TypeView::LValueRef(inner)
        | TypeView::RValueRef(inner)
        | TypeView::Elaborated { named: inner, .. }
        | TypeView::Typedef { underlying: inner, .. }
        | TypeView::Using { underlying: inner, .. }
        | TypeView::Paren(inner) => collect_wp4824_tmpl_arg0s(ast, inner, tmpl_name, out),
        TypeView::Function(p) => {
            collect_wp4824_tmpl_arg0s(ast, p.ret(), tmpl_name, out);
            for &param in ast.types.params(&p) {
                collect_wp4824_tmpl_arg0s(ast, param, tmpl_name, out);
            }
        }
        _ => {}
    }
}

fn assert_wp4824_expr_with_profile(
    ast: &kiln_ast::Ast,
    sm: &SourceManager,
    args: &[kiln_ast::types::ArgView],
    expected_line: u32,
    shared_profile_line: Option<u32>,
    ctx: &str,
) {
    use kiln_ast::types::{ArgView, TemplateArg};

    assert!(!args.is_empty(), "{ctx}: expected at least one template argument");
    for &av in args {
        match av {
            ArgView::Expr { expr, profile: Some(p) } => {
                let prof_expr = ast
                    .types
                    .profile_expr(p)
                    .unwrap_or_else(|| panic!("{ctx}: profile must carry expr"));
                let expr_lc = sm
                    .line_col(ast.exprs.get(expr).loc())
                    .unwrap_or_else(|| panic!("{ctx}: kept expr must have valid source loc"));
                assert_eq!(
                    expr_lc.line, expected_line,
                    "{ctx}: kept expr must come from line {expected_line}, got {expr_lc:?}"
                );
                if let Some(other_line) = shared_profile_line {
                    let prof_lc =
                        sm.line_col(ast.exprs.get(prof_expr).loc()).unwrap_or_else(|| {
                            panic!("{ctx}: profile_expr must have valid source loc")
                        });
                    assert_eq!(
                        prof_lc.line, other_line,
                        "{ctx}: profile_expr(p) must point to earlier shared-profile line {other_line}, got {prof_lc:?}"
                    );
                    assert_ne!(
                        expr, prof_expr,
                        "{ctx}: kept expr must not be replaced by profile_expr(p)"
                    );
                }
                let ta = TemplateArg::expr(expr, Some(p));
                assert_eq!(
                    ast.types.canonical_arg(ta),
                    TemplateArg::profile(p),
                    "{ctx}: profile must remain canonical"
                );
            }
            other => panic!("{ctx}: expected ArgView::Expr with profile, got {other:?}"),
        }
    }
}

const WP4824_SRC: &str = r"
template <bool B, class T = void> struct en { using type = T; };
template <class A, class B> struct same { static constexpr bool value = false; };
template <class T> T&& dv();
template <class S> using gen_t = decltype(dv<S&>().generate());
template <class U> struct eng;
template <class S> using other = typename en<same<S, eng<unsigned>>::value>::type;
template <class S, class = other<S>> void use_other(S&) {}
template <class S, class E, class G = gen_t<S>> using ifs_for = typename en<same<S, E>::value>::type;
template <class S, class E> using ifs_for_no_g = typename en<same<S, E>::value>::type;

template <class U> struct eng {
  template <class S> using ifs = ifs_for<S, eng>;
  template <class S> using ifs_ptr = ifs_for<S, eng>*;
  template <class S> using ifs_no_g = ifs_for_no_g<S, eng>;
  struct nested {
    template <class S> using nifs = ifs_for<S, eng>;
    template <class S, class = nifs<S>> void apply(S&) {}
  };
  eng() {}
  template <class S, class = ifs<S>> explicit eng(S&) {}
  template <class S, class = ifs_ptr<S>> void seed_ptr(S&) {}
  template <class S, class = ifs_no_g<S>> void seed_no_g(S&) {}
  template <class S, class = ifs<S>> void seed_ool(S&);
};
template <class U> template <class S, class> void eng<U>::seed_ool(S&) {}

using MyU = unsigned;
eng<MyU> e;
eng<unsigned>::nested ne;

template <class S> using top_ifs = ifs_for<S, eng<MyU>>;
template <class S> using top_ifs_fn = void(ifs_for<S, eng<unsigned>>*);
template <class S, class = top_ifs<S>> void top_fn(S&) {}
template <class S, class = top_ifs_fn<S>> void top_fn2(S&) {}
";

/// WP-4824: a dependent alias or NTTP-type key root (including a member alias
/// template instantiated through its class, such as `eng<unsigned>::ifs<S>`,
/// nested/non-member aliases, and pointer/function wrappers) must keep
/// `ArgView::Expr` with its profile rather than collapsing non-type expression
/// arguments to `ArgView::Profile` alone, must keep the alias's own expression
/// rather than an earlier declaration sharing the same `ProfileId`, and must
/// canonicalize use-site sugar while preserving profile identity.
#[test]
#[allow(clippy::too_many_lines, reason = "compat 19 and 22 alias root and shared-profile test")]
fn wp4824_member_alias_dependent_root_keeps_expr_arg_and_profile() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::types::{ArgView, TemplateArg};
    use kiln_ast::written_refs::SubstKind;

    const OTHER_LINE: u32 = 7;
    const IFS_FOR_LINE: u32 = 9;
    const IFS_FOR_NO_G_LINE: u32 = 10;

    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx23,
            written_refs: true,
            written_ref_keys: true,
            decl_extents: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        with_ast_options(WP4824_SRC, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            let mut alias_keys = 0;
            for (id, k) in refs.subst_keys() {
                if k.kind != SubstKind::Alias {
                    continue;
                }
                alias_keys += 1;
                let root = refs.subst_root(id);
                assert_eq!(root.len(), 1, "compat={clang_compat}\n{dump}");
                let ty = root[0].as_type().expect("alias root type");
                let mut en_args = Vec::new();
                collect_wp4824_tmpl_arg0s(ast, ty, "en", &mut en_args);
                assert_wp4824_expr_with_profile(
                    ast,
                    sm,
                    &en_args,
                    IFS_FOR_LINE,
                    Some(OTHER_LINE),
                    &format!("compat={clang_compat} alias root\n{dump}"),
                );
            }
            assert_eq!(
                alias_keys, 5,
                "compat={clang_compat} expected ifs, ifs_ptr, nifs, top_ifs, top_ifs_fn\n{dump}"
            );
            assert!(
                !dump.lines().any(|l| l.starts_with("keys  ") && l.contains("MyU")),
                "compat={clang_compat}: typedef sugar MyU leaked into canonical keys\n{dump}"
            );

            let mut checked_aliases = 0;
            let mut checked_ctor_default = false;
            for d in ast.decls.ids() {
                let kind = ast.decls.get(d).kind();
                if kind == DeclKind::TypeAliasTemplate
                    && ast.instantiated_from(d).is_some()
                    && let Some(name) = ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .map(|s| ast.symbols().as_str(s))
                        .filter(|&n| matches!(n, "ifs" | "ifs_ptr" | "ifs_no_g" | "nifs"))
                {
                    let pat = ast.template_info(d).and_then(|i| i.pattern).unwrap();
                    let u = ast.decls.typedef(pat).unwrap().underlying;
                    let mut en_args = Vec::new();
                    collect_wp4824_tmpl_arg0s(ast, u, "en", &mut en_args);
                    let expected_line =
                        if name == "ifs_no_g" { IFS_FOR_NO_G_LINE } else { IFS_FOR_LINE };
                    assert_wp4824_expr_with_profile(
                        ast,
                        sm,
                        &en_args,
                        expected_line,
                        Some(OTHER_LINE),
                        &format!("compat={clang_compat} member alias {name}"),
                    );
                    checked_aliases += 1;
                }
                if kind == DeclKind::FunctionTemplate
                    && ast.instantiated_from(d).is_some()
                    && let Some(pat) = ast.template_info(d).and_then(|i| i.pattern)
                    && ast.decls.get(pat).kind() == DeclKind::CXXConstructor
                    && let Some(pl) = ast.template_info(d).map(|i| i.params)
                    && let Some(p1) = ast
                        .lists
                        .iter::<kiln_ast::DeclId>(ast.templates.param_list(pl).params)
                        .nth(1)
                    && let Some(ArgView::Type(def_ty)) =
                        ast.templates.defaults.get(p1).map(TemplateArg::view)
                {
                    let mut en_args = Vec::new();
                    collect_wp4824_tmpl_arg0s(ast, def_ty, "en", &mut en_args);
                    assert_wp4824_expr_with_profile(
                        ast,
                        sm,
                        &en_args,
                        IFS_FOR_LINE,
                        Some(OTHER_LINE),
                        &format!("compat={clang_compat} ctor default"),
                    );
                    checked_ctor_default = true;
                }
            }
            assert_eq!(
                checked_aliases, 4,
                "compat={clang_compat}: expected 4 instantiated member aliases"
            );
            assert!(
                checked_ctor_default,
                "compat={clang_compat}: missing instantiated ctor default"
            );
        });
    }
}

/// WP-4824: a dependent-prior `NttpType` key root (such as `nttp-type:PairGate`
/// with a dependent prior template argument and explicit NTTP argument) must
/// keep `ArgView::Expr` with its profile rather than collapsing the expression
/// argument to `ArgView::Profile` alone, must keep `PairGate`'s own expression
/// rather than an earlier declaration sharing the same `ProfileId`, and must
/// canonicalize use-site typedef sugar, at both Clang 19 and Clang 22
/// compatibility modes.
#[test]
fn wp4824_nttp_type_dependent_root_keeps_expr_arg_and_profile() {
    use kiln_ast::written_refs::SubstKind;

    const OTHER_GATE_LINE: u32 = 6;
    const PAIR_GATE_NTTP_LINE: u32 = 12;

    let src = "\
template <bool B> struct Box {};
template <class T> struct IsDef { static constexpr bool value = __is_constructible(T); };

using MyInt = int;
template <class S>
using other_gate = Box<__is_constructible(S) && IsDef<int>::value>*;
template <class S, class = other_gate<S>> void use_other_gate(S&) {}

template <
    class T1,
    class T2,
    Box<__is_constructible(T1) && IsDef<T2>::value>* = nullptr>
struct PairGate {
    static constexpr int ok = 1;
};

template <class S> using GateUse = PairGate<S, MyInt>;
template <class S> int take_gate(GateUse<S>*);
int check = PairGate<int, int>::ok;
";

    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: true,
            decl_extents: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        with_ast_options(src, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            let mut dep_nttp_keys = 0;
            for (id, k) in refs.subst_keys() {
                if k.kind != SubstKind::NttpType {
                    continue;
                }
                let root = refs.subst_root(id);
                if root.len() != 1 {
                    continue;
                }
                let Some(ty) = root[0].as_type() else { continue };
                if !ast.types.is_dependent(ty) {
                    continue;
                }
                dep_nttp_keys += 1;
                let mut box_args = Vec::new();
                collect_wp4824_tmpl_arg0s(ast, ty, "Box", &mut box_args);
                assert_wp4824_expr_with_profile(
                    ast,
                    sm,
                    &box_args,
                    PAIR_GATE_NTTP_LINE,
                    Some(OTHER_GATE_LINE),
                    &format!("compat={clang_compat} PairGate NttpType root\n{dump}"),
                );
            }
            assert_eq!(
                dep_nttp_keys, 1,
                "compat={clang_compat}: expected 1 dependent PairGate NttpType key\n{dump}"
            );
            assert!(
                dump.lines().any(|l| l.starts_with("keys  key=nttp-type:PairGate@")
                    && l.contains("<type-parameter-0-0, int>#2")),
                "compat={clang_compat}: expected canonical dependent PairGate NttpType key\n{dump}"
            );
            assert!(
                !dump.lines().any(|l| l.starts_with("keys  key=nttp-type:PairGate@")
                    && l.contains("<type-parameter-0-0, MyInt>#2")),
                "compat={clang_compat}: typedef sugar MyInt leaked into NttpType key identity\n{dump}"
            );
        });
    }
}

/// WP-4843 (`[temp.param]`, `[temp.res.dep]`, `[temp.names]`, `spec/ast.md`
/// §18.9.4, §18.14.2): pattern-level member template `DefaultArg` substitution
/// `B::template MemRebind<U>::v` must record `SUBST_DEPENDENT` rows for both
/// the dependent `RefRole::Nns` (`MemRebind`) and terminal `RefRole::Expr` (`v`)
/// entries so the pattern-level key has `unaccounted=0` alongside the complete
/// concrete instantiated keys.
#[test]
fn wp4843_member_template_default_dependent_nns_repro() {
    use kiln_ast::written_refs::{RefRole, SUBST_DEPENDENT, SubstKind};

    let repro = "\
struct Base { struct In { template <class X> struct Rebind { static constexpr int m = 9; }; }; };
template <class T> struct Box : T { using typename T::In; template <class U, int N = In::template Rebind<U>::m> struct MemRebind { static constexpr int v = N; }; };
template <class B> struct User { template <class U, int N = B::template MemRebind<U>::v> struct Y { static constexpr int v = N; }; static constexpr int b = Y<char>::v; };
int r = User<Box<Base>>::b;
";

    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: true,
            decl_extents: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        with_ast_options(repro, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            let (mut saw_pattern_y, mut saw_inst_y, mut saw_box_mem) = (false, false, false);
            for (id, k) in refs.subst_keys() {
                assert_eq!(k.unaccounted(), Some(0), "compat={clang_compat}\n{dump}");
                if k.kind != SubstKind::DefaultArg {
                    continue;
                }
                let rows = refs.subst_rows(id);
                let is_inst = ast.instantiated_from(k.template).is_some();
                let name =
                    ast.decls.get(k.template).name().as_ident().map(|s| ast.symbols().as_str(s));
                match (name, is_inst) {
                    (Some("Y"), false) => {
                        saw_pattern_y = true;
                        assert_eq!(rows.len(), 2, "compat={clang_compat}\n{dump}");
                        let mut roles = Vec::new();
                        for row in rows {
                            assert!(
                                row.entity.is_none() && row.flags & SUBST_DEPENDENT != 0,
                                "compat={clang_compat}: expected SUBST_DEPENDENT row\n{dump}"
                            );
                            roles.push(refs.get(row.entry).role);
                        }
                        assert!(
                            roles.contains(&RefRole::Nns) && roles.contains(&RefRole::Expr),
                            "compat={clang_compat}: roles={roles:?}\n{dump}"
                        );
                    }
                    (Some("Y"), true) => {
                        saw_inst_y = true;
                        assert_eq!(rows.len(), 2, "compat={clang_compat}\n{dump}");
                        assert!(
                            rows.iter()
                                .all(|r| r.entity.is_some() && r.flags & SUBST_DEPENDENT == 0),
                            "compat={clang_compat}: instantiated key rows must be concrete\n{dump}"
                        );
                    }
                    (Some("MemRebind"), true) => {
                        saw_box_mem = true;
                        assert_eq!(rows.len(), 3, "compat={clang_compat}\n{dump}");
                    }
                    _ => {}
                }
            }
            assert!(saw_pattern_y && saw_inst_y && saw_box_mem, "compat={clang_compat}\n{dump}");
            assert!(!dump.contains("unaccounted-silent="), "compat={clang_compat}\n{dump}");
        });
    }
}

const WP4843_SIBLINGS_SRC: &str = "\
struct Base {
  struct Inner {
    static constexpr int v = 1;
    static constexpr int f(char) { return 2; }
    using type = int;
    template <class Z> struct Deep { static constexpr int d = 2; using type = Z; };
    template <class Z> struct TT { static constexpr int v = 7; };
  };
  template <class X> struct Mem {
    static constexpr int v = 3;
    static constexpr int f(X) { return 4; }
    using type = X;
    template <class Z> struct Nested { static constexpr int w = 4; using type = Z; };
  };
  template <class X> struct TT {};
};
template <int N> struct IntWrap { static constexpr int v = N; };

template <class B> struct S {
  template <class U, class R = typename B::template Mem<U>::type>
  struct Y1 { using type = R; };
  using t1 = typename Y1<char>::type;

  template <class U, int N = B::Inner::v>
  struct Y2 { static constexpr int v = N; };
  static constexpr int v2 = Y2<char>::v;

  template <class U, class R = typename B::Inner::type>
  struct Y3 { using type = R; };
  using t3 = typename Y3<char>::type;

  template <class U, int N = B::template Mem<U>::template Nested<U>::w>
  struct Y4 { static constexpr int v = N; };
  static constexpr int v4 = Y4<char>::v;

  template <class U, class R = typename B::Inner::template Deep<U>::type>
  struct Y5 { using type = R; };
  using t5 = typename Y5<char>::type;

  template <class U, template <class> class F = B::template TT>
  struct Y6 { using type = F<U>; };
  using t6 = typename Y6<char>::type;

  template <class U, template <class> class F = B::template Mem<U>::template Nested>
  struct Y7 { using type = F<U>; };
  using t7 = typename Y7<char>::type;

  template <class U, template <class> class F = B::Inner::template TT>
  struct Y8 { static constexpr int v = F<U>::v; };
  static constexpr int v8 = Y8<char>::v;

  template <class U, int N = B::template Mem<U>::f(U{})>
  struct Y9 { static constexpr int v = N; };
  static constexpr int v9 = Y9<char>::v;

  template <class U, int N = B::template Mem<U>::v>
  static constexpr int var = N;
  static constexpr int v10 = var<char>;

  template <class U, int N = B::template Mem<U>::v>
  using A = IntWrap<N>;
  using a11 = A<char>;

  template <class... Us> struct PackHolder {
    template <class W, int N = (0 + ... + B::template Mem<Us>::v)>
    struct P { static constexpr int v = N; };
    static constexpr int pv = P<char>::v;
  };

  template <class U, int N = decltype(B{})::Inner::v>
  struct Y12 { static constexpr int v = N; };
  static constexpr int v12 = Y12<char>::v;

  template <class U, class R = int B::Inner::template Deep<U>::*>
  struct Y13 { using type = R; };
  using t13 = typename Y13<char>::type;

  template <class U, int N = Base::template Mem<U>::v + B::template Mem<U>::v>
  struct Y14 { static constexpr int v = N; };
  static constexpr int v14 = Y14<char>::v;
};

using test_all = S<Base>;
int check = test_all::v2 + test_all::v4 + test_all::v8 + test_all::v9 + test_all::v10
          + test_all::a11::v + test_all::PackHolder<>::pv
          + test_all::PackHolder<char, int>::pv + test_all::v12 + test_all::v14;
";

/// WP-4843 (`[temp.param]`, `[temp.res.dep]`, `[temp.names]`, `spec/ast.md`
/// §18.9.4, §18.14.2): sibling qualified-dependent NNS shapes across member
/// class, variable, and alias template defaults (type defaults, identifier NNS,
/// nested multi-level NNS, template-template defaults, qualified calls,
/// `decltype` qualifiers, pointer-to-member qualifiers, pack expansions, and
/// mixed concrete + still-dependent defaults) must all produce complete
/// pattern-level `DefaultArg` keys (`unaccounted=0`, zero silent entries).
#[test]
fn wp4843_member_template_default_dependent_nns_siblings() {
    use kiln_ast::written_refs::SubstKind;

    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: true,
            decl_extents: true,
            verify_written_refs: true,
            clang_compat,
            ..ParseOptions::default()
        };
        with_ast_options(WP4843_SIBLINGS_SRC, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            let dump = refs.dump(ast, sm, None);
            let mut pattern_rows = std::collections::BTreeMap::new();
            for (id, k) in refs.subst_keys() {
                assert_eq!(k.unaccounted(), Some(0), "compat={clang_compat}\n{dump}");
                if k.kind == SubstKind::DefaultArg && ast.instantiated_from(k.template).is_none() {
                    let name = ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .map(|s| ast.symbols().as_str(s).to_owned())
                        .unwrap_or_default();
                    pattern_rows.insert(name, refs.subst_rows(id).len());
                }
            }
            let expected: &[(&str, usize)] = &[
                ("A", 2),
                ("P", 4),
                ("Y1", 2),
                ("Y2", 2),
                ("Y3", 2),
                ("Y4", 3),
                ("Y5", 3),
                ("Y6", 1),
                ("Y7", 2),
                ("Y8", 2),
                ("Y9", 2),
                ("Y12", 2),
                ("Y13", 2),
                ("Y14", 4),
                ("var", 2),
            ];
            for &(name, want_rows) in expected {
                assert_eq!(
                    pattern_rows.get(name).copied(),
                    Some(want_rows),
                    "compat={clang_compat}: pattern DefaultArg key for '{name}'\n{dump}"
                );
            }
            assert!(!dump.contains("unaccounted-silent="), "compat={clang_compat}\n{dump}");
        });
    }
}
