//! Qualified lookup into a namespace on the finished unit
//! ([namespace.qual]/2, [namespace.def.general]/7, [namespace.udir],
//! [namespace.unnamed]/1, [namespace.udecl], [namespace.memdef]/3;
//! spec/ast.md §4.3.1, WP-3848): `kiln_ast::lookup_in_namespace` read from
//! the `Ast` alone after the translation unit, with no live sema. Each
//! plain expectation matches what clang++-19 finds for the equivalent
//! `N::name` (cross-checked with `static_assert`s on which declaration was
//! used, and "no member named" for the empty results). The counterfactual
//! cases (a declaration moved between namespaces) match clang on the
//! source with the move made by hand.

use std::fmt::Write as _;
use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::ns_lookup::{
    NewNs, NsCounterfactual, NsHeld, NsHow, NsLookup, NsRef, NsUsing, NsUsingSet, NsViewError,
    lookup_in_namespace, ns_closure, resolve_ns_path,
};
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// A parsed unit: the `Ast` (sema dropped), its interner and sources.
struct Unit {
    ast: Ast,
    i: Arc<Interner>,
    sm: SourceManager,
}

/// Parses `src`, which must compile without errors (warnings allowed:
/// an inline namespace reopened non-inline warns, as in clang).
fn parse(src: &str) -> Unit {
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let ast = parse_file(&sm, &i, file, &engine, target, &ParseOptions::default());
    let errors: Vec<String> =
        sink.take().iter().filter(|d| d.level == Level::Error).map(|d| d.message.clone()).collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");
    drop(engine);
    Unit { ast, i, sm }
}

impl Unit {
    /// The namespace at path `p` (`"A::B"`; `""` is the translation
    /// unit; an empty component is the unnamed namespace).
    fn ns(&self, p: &str) -> DeclId {
        let mut cur = self.ast.tu;
        if p.is_empty() {
            return cur;
        }
        for c in p.split("::") {
            cur = if c.is_empty() {
                self.ast
                    .members(cur)
                    .find(|&m| {
                        let d = self.ast.decls.get(m);
                        d.kind() == DeclKind::Namespace && d.name().is_empty()
                    })
                    .expect("an unnamed namespace")
            } else {
                self.ast
                    .lookup_local(cur, self.id(c))
                    .iter()
                    .find(|&d| self.ast.decls.get(d).kind() == DeclKind::Namespace)
                    .unwrap_or_else(|| panic!("namespace {c} in {p}"))
            };
        }
        self.ast.first(cur)
    }

    fn id(&self, s: &str) -> DeclName {
        DeclName::ident(self.i.intern(s))
    }

    /// The only declaration named `n` in namespace `p` (its own table).
    fn decl(&self, p: &str, n: &str) -> DeclId {
        let r = self.ast.lookup_local(self.ns(p), self.id(n));
        r.single().unwrap_or_else(|| panic!("one {n} in {p}: {:?}", r.to_vec()))
    }

    fn line(&self, d: DeclId) -> u32 {
        self.sm.line_col(self.ast.decls.get(d).loc()).map_or(0, |l| l.line)
    }

    fn name(&self, d: DeclId) -> String {
        let n = self.ast.names.simple_spelling(self.ast.decls.get(d).name(), &self.i);
        match n {
            Some(s) if s.is_empty() => "(anon)".to_owned(),
            Some(s) => s,
            None => "?".to_owned(),
        }
    }

    /// A namespace or declaration: its name, `new:name` for a namespace
    /// of the view `cf`.
    fn r(&self, r: NsRef, cf: &NsCounterfactual<'_>) -> String {
        match r {
            NsRef::Real(d) => self.name(d),
            NsRef::New(i) => format!("new:{}", self.i.as_str(cf.new_ns[i as usize].name)),
        }
    }

    /// `using@<shadow line, or - when only the view brings it>:<namespace
    /// holding the using-declaration><+ recomputed, ? not recomputed>`.
    fn using(&self, u: NsUsing, cf: &NsCounterfactual<'_>) -> String {
        let line = u.shadow.map_or("-".to_owned(), |s| self.line(s).to_string());
        let set = match u.set {
            NsUsingSet::Unit => "",
            NsUsingSet::Recomputed => "+",
            NsUsingSet::NotRecomputed => "?",
        };
        format!("using@{line}:{}{set}", self.r(u.at, cf))
    }

    fn held(&self, h: NsHeld, cf: &NsCounterfactual<'_>) -> String {
        match h {
            NsHeld::Own => "own".to_owned(),
            NsHeld::Inline { via } => format!("inline({})", self.r(via, cf)),
            NsHeld::UsingDecl(u) => self.using(u, cf),
        }
    }

    /// `name@line how` per declaration found, `; `-separated.
    fn render(&self, r: &NsLookup, cf: &NsCounterfactual<'_>) -> String {
        let mut s = String::new();
        for f in &r.found {
            if !s.is_empty() {
                s.push_str("; ");
            }
            match f.decl {
                NsRef::Real(d) => write!(s, "{}@{} ", self.name(d), self.line(d)).unwrap(),
                NsRef::New(_) => write!(s, "{} ", self.r(f.decl, cf)).unwrap(),
            }
            match &f.how {
                NsHow::Own => s.push_str("own"),
                NsHow::Inline { via } => write!(s, "inline({})", self.r(*via, cf)).unwrap(),
                NsHow::UsingDecl(u) => s.push_str(&self.using(*u, cf)),
                NsHow::Directive { path, directive, held } => {
                    let p: Vec<String> = path.iter().map(|&n| self.r(n, cf)).collect();
                    let d = directive.map_or("none".to_owned(), |d| {
                        assert_eq!(self.ast.decls.get(d).kind(), DeclKind::UsingDirective);
                        let t = self.ast.using_target(d).map(|t| self.ast.first(t));
                        assert_eq!(t.map(NsRef::Real), Some(path[0]));
                        format!("@{}", self.line(d))
                    });
                    write!(s, "dir[{}]{d}/{}", p.join(","), self.held(*held, cf)).unwrap();
                }
            }
        }
        s
    }

    /// The rendered plain lookup of `name` in `p`; also checks that an
    /// empty counterfactual gives the identical answer.
    fn q(&self, p: &str, name: DeclName) -> String {
        let ns = NsRef::Real(self.ns(p));
        let plain = lookup_in_namespace(&self.ast, ns, name, &NsCounterfactual::NONE).unwrap();
        let empty = NsCounterfactual::default();
        assert_eq!(plain, lookup_in_namespace(&self.ast, ns, name, &empty).unwrap());
        self.render(&plain, &empty)
    }

    fn qi(&self, p: &str, n: &str) -> String {
        self.q(p, self.id(n))
    }

    /// The rendered lookup under a counterfactual.
    fn qc(&self, p: &str, n: &str, cf: &NsCounterfactual<'_>) -> String {
        self.qr(NsRef::Real(self.ns(p)), n, cf)
    }

    /// The rendered lookup of `n` in `ns` under a counterfactual.
    fn qr(&self, ns: NsRef, n: &str, cf: &NsCounterfactual<'_>) -> String {
        self.render(&lookup_in_namespace(&self.ast, ns, self.id(n), cf).unwrap(), cf)
    }

    /// The namespace `path` (`"acme::a"`) names from the translation unit
    /// under `cf`, rendered.
    fn resolve(&self, path: &str, cf: &NsCounterfactual<'_>) -> String {
        let syms: Vec<_> = path.split("::").map(|c| self.i.intern(c)).collect();
        resolve_ns_path(&self.ast, cf, NsRef::Real(self.ast.tu), &syms)
            .unwrap()
            .map_or("none".to_owned(), |r| self.r(r, cf))
    }

    /// The only member of kind `kind` among namespace `p`'s members
    /// (first declaration), through no nested context.
    fn member(&self, p: &str, kind: DeclKind) -> DeclId {
        let v: Vec<DeclId> = self
            .ast
            .redecls_of(self.ns(p))
            .flat_map(|r| self.ast.members(r).collect::<Vec<_>>())
            .filter(|&m| self.ast.decls.get(m).kind() == kind)
            .collect();
        assert_eq!(v.len(), 1, "one {kind:?} in {p}: {v:?}");
        v[0]
    }
}

/// [namespace.qual]/2: N's own declarations, across its reopenings, the
/// latest declaration of each entity, every member of an overload set in
/// order of first declaration.
#[test]
fn own_declarations() {
    let u = parse(
        "namespace N {
           int f(int);
           void g();
         }
         namespace N {
           int f(long);
           void g();
           int f(int);
         }",
    );
    assert_eq!(u.qi("N", "f"), "f@8 own; f@6 own");
    assert_eq!(u.qi("N", "g"), "g@7 own");
    assert_eq!(u.qi("N", "nope"), "");
}

/// [namespace.def.general]/7: members of the inline namespace set, nested
/// inline namespaces, and an inline namespace reopened without `inline`
/// (still inline, [namespace.def.general]/3; clang warns).
#[test]
fn inline_namespace_members() {
    let u = parse(
        "namespace N {
           inline namespace I {
             inline namespace J { int g(); }
             int h();
           }
           int h(int);
         }
         namespace N { inline namespace K {} }
         namespace N { namespace K { int k; } }",
    );
    assert_eq!(u.qi("N", "g"), "g@3 inline(J)");
    assert_eq!(u.qi("N::I", "g"), "g@3 inline(J)");
    assert_eq!(u.qi("N", "h"), "h@4 inline(I); h@6 own");
    assert_eq!(u.qi("N", "k"), "k@9 inline(K)");
}

/// [namespace.qual]/2, [namespace.udir]/4: a chain of three directives
/// with a cycle (`A` nominates `B`, `B` nominates `A`) ends; each
/// namespace is searched once; a name nowhere is not found.
#[test]
fn directive_chain_with_cycle() {
    let u = parse(
        "namespace A {} namespace B {}
         namespace D { int x; }
         namespace C { using namespace D; }
         namespace A { using namespace B; }
         namespace B { using namespace A; using namespace C; }",
    );
    assert_eq!(u.qi("A", "x"), "x@2 dir[B,C,D]@4/own");
    assert_eq!(u.qi("B", "x"), "x@2 dir[C,D]@5/own");
    assert_eq!(u.qi("A", "nope"), "");
}

/// [namespace.qual]/2: a name N declares hides its directive closure.
#[test]
fn own_name_hides_the_closure() {
    let u = parse(
        "namespace D { int x; int y; }
         namespace H { using namespace D; int x; }",
    );
    assert_eq!(u.qi("H", "x"), "x@2 own");
    assert_eq!(u.qi("H", "y"), "y@1 dir[D]@2/own");
}

/// Two directive chains reaching one declaration report it once, with a
/// shortest chain, the first in declaration order. Sema's depth-first
/// walk reaches `S` through `Q` first; the query reports `[S]`.
#[test]
fn two_paths_one_declaration() {
    let u = parse(
        "namespace S { int s; }
         namespace Q { using namespace S; }
         namespace P { using namespace Q; using namespace S; }
         namespace S2 { int s2; }
         namespace Q2 { using namespace S2; }
         namespace R2 { using namespace S2; }
         namespace P2 { using namespace R2; using namespace Q2; }
         namespace S4 { int s4; }
         namespace U { using S4::s4; }
         namespace P4 { using namespace U; using namespace S4; }",
    );
    assert_eq!(u.qi("P", "s"), "s@1 dir[S]@3/own");
    assert_eq!(u.qi("P2", "s2"), "s2@4 dir[R2,S2]@7/own");
    // Same entity through `U`'s using-declaration and `S4` itself: once,
    // `U` first in declaration order.
    assert_eq!(u.qi("P4", "s4"), "s4@8 dir[U]@10/using@9:U");
}

/// [namespace.udecl]/1: a using-declaration in the searched namespace;
/// the target is reported with its shadow.
#[test]
fn using_declaration_in_namespace() {
    let u = parse(
        "namespace D { int x; }
         namespace UD { using D::x; }
         namespace W { inline namespace V { using D::x; } }",
    );
    assert_eq!(u.qi("UD", "x"), "x@1 using@2:UD");
    assert_eq!(u.qi("W", "x"), "x@1 using@3:V");
}

/// [namespace.memdef]/3: a hidden friend is visible only to
/// argument-dependent lookup, so neither `F::hf` nor `F2::hf` finds it.
#[test]
fn hidden_friend_not_found() {
    let u = parse(
        "namespace F { struct S { friend void hf(S); }; }
         namespace F2 { using namespace F; }",
    );
    assert_eq!(u.qi("F", "hf"), "");
    assert_eq!(u.qi("F2", "hf"), "");
}

/// The client's repro: `acme` nominates `other`, which declares
/// `operator==(G, int)`; `legacy` declares no `operator==`.
const REPRO: &str = "struct G { int v; };
constexpr bool operator==(G, long) { return true; }
namespace other { constexpr bool operator==(G, int) { return false; } }
namespace acme { using namespace other; }
namespace legacy { constexpr bool k() { return G{1} == 1; } }";

/// [namespace.qual]/2 with an operator-function-id.
#[test]
fn operator_function_id_repro() {
    let u = parse(REPRO);
    let eq = DeclName::operator(OverloadedOperator::EqualEqual);
    assert_eq!(u.q("acme", eq), "operator==@3 dir[other]@4/own");
    assert_eq!(u.q("legacy", eq), "");
    assert_eq!(u.q("", eq), "operator==@2 own");
}

/// [namespace.unnamed]/1: an unnamed namespace's members are found
/// through the implicit using-directive in its parent.
#[test]
fn unnamed_namespace_member() {
    let u = parse(
        "namespace AN { namespace { int an; } }
         namespace { int tan; }",
    );
    assert_eq!(u.qi("AN", "an"), "an@1 dir[(anon)]@1/own");
    assert_eq!(u.qi("", "tan"), "tan@2 dir[(anon)]@2/own");
}

/// [namespace.udir]/2: a using-directive in a function body is not a
/// member of the enclosing namespace; `FD::z` finds nothing.
#[test]
fn block_scope_directive_not_followed() {
    let u = parse(
        "namespace Z { int z; }
         namespace FD { inline void fn() { using namespace Z; (void)z; } }",
    );
    assert_eq!(u.qi("FD", "z"), "");
}

/// A counterfactual with nothing in it is the plain answer (every `q`
/// above checks it); here an `add` under another name changes nothing
/// either: the repro's `k` moved into `acme` is no `operator==`.
#[test]
fn counterfactual_repro_move_of_k() {
    let u = parse(REPRO);
    let k = u.decl("legacy", "k");
    let acme = u.ns("acme");
    let legacy = NsRef::Real(u.ns("legacy"));
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(acme), k)],
        remove: &[(legacy, k)],
        ..Default::default()
    };
    let eq = DeclName::operator(OverloadedOperator::EqualEqual);
    let r = lookup_in_namespace(&u.ast, NsRef::Real(acme), eq, &cf).unwrap();
    assert_eq!(u.render(&r, &cf), "operator==@3 dir[other]@4/own");
    assert_eq!(u.qc("acme", "k", &cf), "k@5 own");
    assert_eq!(u.qc("legacy", "k", &cf), "");
}

/// An added declaration is an own member of its destination, so it hides
/// the destination's directive closure (`other::f`), and is found through
/// a directive or an inline namespace reaching the destination.
#[test]
fn counterfactual_add_hides_closure() {
    let u = parse(
        "namespace other { int f(); }
         namespace acme { using namespace other; inline namespace in {} }
         namespace legacy { int f(int); }
         namespace user { using namespace acme; }",
    );
    let f = u.decl("legacy", "f");
    assert_eq!(u.qi("acme", "f"), "f@1 dir[other]@2/own");
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("acme")), f)], ..Default::default() };
    assert_eq!(u.qc("acme", "f", &cf), "f@3 own");
    assert_eq!(u.qc("user", "f", &cf), "f@3 dir[acme]@4/own");
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("acme::in")), f)], ..Default::default() };
    assert_eq!(u.qc("acme", "f", &cf), "f@3 inline(in)");
    assert_eq!(u.qc("user", "f", &cf), "f@3 dir[acme]@4/inline(in)");
}

/// A removal that empties a namespace's own set makes the lookup search
/// its directive closure again; a removal reaches every redeclaration.
#[test]
fn counterfactual_remove_reopens_closure() {
    let u = parse(
        "namespace D { int x; }
         namespace N { using namespace D; extern int x; }
         namespace N { extern int x; }",
    );
    assert_eq!(u.qi("N", "x"), "x@3 own");
    let x = u.ast.first(u.decl("N", "x"));
    let cf = NsCounterfactual { remove: &[(NsRef::Real(u.ns("N")), x)], ..Default::default() };
    assert_eq!(u.qc("N", "x", &cf), "x@1 dir[D]@2/own");
}

/// A move (add at the destination + remove at the source) seen from a
/// namespace that nominates both the old and the new home.
#[test]
fn counterfactual_move_between_nominated_homes() {
    let u = parse(
        "namespace Old { int m(); int keep(); }
         namespace New { int other(); }
         namespace Q { using namespace Old; using namespace New; }",
    );
    let m = u.decl("Old", "m");
    assert_eq!(u.qi("Q", "m"), "m@1 dir[Old]@3/own");
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(u.ns("New")), m)],
        remove: &[(NsRef::Real(u.ns("Old")), m)],
        ..Default::default()
    };
    assert_eq!(u.qc("Q", "m", &cf), "m@1 dir[New]@3/own");
    assert_eq!(u.qc("Old", "m", &cf), "");
    assert_eq!(u.qc("New", "m", &cf), "m@1 own");
    assert_eq!(u.qc("Q", "keep", &cf), "keep@1 dir[Old]@3/own");
}

impl Unit {
    /// [`ns_closure`] of `p` under `cf`, rendered `ns[path]; ...`.
    fn closure(&self, p: &str, cf: &NsCounterfactual<'_>) -> String {
        let v = ns_closure(&self.ast, NsRef::Real(self.ns(p)), cf).unwrap();
        let v: Vec<String> = v
            .iter()
            .map(|(n, path)| {
                let path: Vec<String> = path.iter().map(|&x| self.r(x, cf)).collect();
                format!("{}[{}]", self.r(*n, cf), path.join(","))
            })
            .collect();
        v.join("; ")
    }

    fn sym(&self, s: &str) -> kiln_source::symbol::Symbol {
        self.i.intern(s)
    }
}

/// The client's rule `legacy => acme` where no `acme` exists in the
/// unit: a new namespace, `legacy::a` re-homed into it with its content,
/// `legacy::f` moved. Under the view `acme::a::g` finds `g`
/// ([namespace.qual]/2 through a namespace the unit does not have);
/// clang agrees on the source with the move made by hand.
#[test]
fn counterfactual_new_destination_namespace() {
    let u = parse("namespace legacy { int f(); namespace a { int g(); } }");
    let (f, a) = (u.decl("legacy", "f"), u.ns("legacy::a"));
    let new_ns = [NewNs { parent: NsRef::Real(u.ast.tu), name: u.sym("acme"), inline: false }];
    let cf = NsCounterfactual {
        new_ns: &new_ns,
        rehome_ns: &[(a, NsRef::New(0))],
        add: &[(NsRef::New(0), f)],
        remove: &[(NsRef::Real(u.ns("legacy")), f)],
    };
    assert_eq!(u.resolve("legacy::a", &NsCounterfactual::NONE), "a");
    assert_eq!(u.resolve("acme", &NsCounterfactual::NONE), "none");
    assert_eq!(u.resolve("acme", &cf), "new:acme");
    assert_eq!(u.resolve("acme::a", &cf), "a");
    assert_eq!(u.resolve("legacy::a", &cf), "none");
    assert_eq!(u.qr(NsRef::Real(a), "g", &cf), "g@1 own");
    assert_eq!(u.qr(NsRef::New(0), "f", &cf), "f@1 own");
    assert_eq!(u.qr(NsRef::New(0), "a", &cf), "a@1 own");
    assert_eq!(u.qc("legacy", "f", &cf), "");
    assert_eq!(u.qc("legacy", "a", &cf), "");
    assert_eq!(u.qc("", "acme", &cf), "new:acme own");
    // An index past `new_ns` is an error.
    let r = lookup_in_namespace(&u.ast, NsRef::New(7), u.id("f"), &cf);
    assert_eq!(r, Err(NsViewError::NoSuchNewNs(7)));
}

/// [namespace.def.general]/7 for the view's namespaces: a new inline
/// namespace's members are members of its parent; an inline namespace
/// re-homed elsewhere takes its members (and its name) along.
#[test]
fn counterfactual_inline_layout() {
    let u = parse(
        "namespace lib { inline namespace v1 { int f(); } }
         namespace other {}",
    );
    let f = u.decl("lib::v1", "f");
    assert_eq!(u.qi("lib", "f"), "f@1 inline(v1)");
    let new_ns = [NewNs { parent: NsRef::Real(u.ns("lib")), name: u.sym("v2"), inline: true }];
    let cf = NsCounterfactual {
        new_ns: &new_ns,
        add: &[(NsRef::New(0), f)],
        remove: &[(NsRef::Real(u.ns("lib::v1")), f)],
        ..Default::default()
    };
    assert_eq!(u.qc("lib", "f", &cf), "f@1 inline(new:v2)");
    assert_eq!(u.resolve("lib::v2", &cf), "new:v2");
    let cf = NsCounterfactual {
        rehome_ns: &[(u.ns("lib::v1"), NsRef::Real(u.ns("other")))],
        ..Default::default()
    };
    assert_eq!(u.qc("lib", "f", &cf), "");
    assert_eq!(u.qc("lib", "v1", &cf), "");
    assert_eq!(u.qc("other", "f", &cf), "f@1 inline(v1)");
    assert_eq!(u.resolve("other::v1", &cf), "v1");
}

/// [namespace.udir]: adding or removing a using-directive changes the
/// closure.
#[test]
fn counterfactual_using_directives() {
    let u = parse(
        "namespace D1 { int x; }
         namespace D2 { int x; int y; }
         namespace S { using namespace D1; }
         namespace T {}
         namespace W { using namespace D2; }",
    );
    let (us, uw) =
        (u.member("S", DeclKind::UsingDirective), u.member("W", DeclKind::UsingDirective));
    assert_eq!(u.qi("S", "x"), "x@1 dir[D1]@3/own");
    let cf = NsCounterfactual { remove: &[(NsRef::Real(u.ns("S")), us)], ..Default::default() };
    assert_eq!(u.qc("S", "x", &cf), "");
    assert_eq!(u.closure("S", &cf), "");
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("T")), us)], ..Default::default() };
    assert_eq!(u.qc("T", "x", &cf), "x@1 dir[D1]@3/own");
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(u.ns("S")), uw)],
        remove: &[(NsRef::Real(u.ns("S")), us)],
        ..Default::default()
    };
    assert_eq!(u.qc("S", "x", &cf), "x@2 dir[D2]@5/own");
    assert_eq!(u.closure("S", &NsCounterfactual::NONE), "D1[D1]");
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("D1")), uw)], ..Default::default() };
    assert_eq!(u.closure("S", &cf), "D1[D1]; D2[D1,D2]");
    // `D1` declares `x`, so the walk for `x` stops there; `y` goes on.
    assert_eq!(u.qc("S", "x", &cf), "x@1 dir[D1]@3/own");
    assert_eq!(u.qc("S", "y", &cf), "y@2 dir[D1,D2]@3/own");
}

/// [namespace.udecl]/1: an added or removed using-declaration (or one
/// shadow of it) is found, or not, like an own declaration, reported as a
/// using-declaration.
#[test]
fn counterfactual_using_declarations() {
    let u = parse(
        "namespace U1 { int u; int v(); }
         namespace UA { using U1::u; }
         namespace UB { using U1::v; }
         namespace UC { using namespace UA; }",
    );
    assert_eq!(u.qi("UA", "u"), "u@1 using@2:UA");
    assert_eq!(u.qi("UC", "u"), "u@1 dir[UA]@4/using@2:UA");
    let ua = u.member("UA", DeclKind::Using);
    let cf = NsCounterfactual { remove: &[(NsRef::Real(u.ns("UA")), ua)], ..Default::default() };
    assert_eq!(u.qc("UA", "u", &cf), "");
    assert_eq!(u.qc("UC", "u", &cf), "");
    let shadow = u.decl("UA", "u");
    let cf =
        NsCounterfactual { remove: &[(NsRef::Real(u.ns("UA")), shadow)], ..Default::default() };
    assert_eq!(u.qc("UC", "u", &cf), "");
    // The using-declaration's set is recomputed under the view: removing
    // its target leaves it bringing in nothing.
    let cf = NsCounterfactual {
        remove: &[(NsRef::Real(u.ns("U1")), u.decl("U1", "u"))],
        ..Default::default()
    };
    assert_eq!(u.qc("UA", "u", &cf), "");
    let ub = u.member("UB", DeclKind::Using);
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("UA")), ub)], ..Default::default() };
    assert_eq!(u.qc("UA", "v", &cf), "v@1 using@3:UA+");
    assert_eq!(u.qc("UC", "v", &cf), "v@1 dir[UA]@4/using@3:UA+");
    let vs = u.decl("UB", "v");
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("UC")), vs)], ..Default::default() };
    assert_eq!(u.qc("UC", "v", &cf), "v@1 using@3:UC+");
}

/// [namespace.alias]: an alias as a directive's target resolves to its
/// namespace; an added alias is found by its name and followed by
/// `resolve_ns_path`; a removed one is not. A type is not a namespace
/// ([basic.lookup.qual.general]/1).
#[test]
fn counterfactual_namespace_aliases() {
    let u = parse(
        "namespace real { int r; namespace deep { int d; } struct S {}; }
         namespace al = real;
         namespace U2 { using namespace al; }
         namespace host {}
         namespace hid { int deep; using namespace real; }",
    );
    let alias = u.decl("", "al");
    // A variable neither answers nor hides a nested-name-specifier.
    assert_eq!(u.resolve("hid::deep", &NsCounterfactual::NONE), "deep");
    assert_eq!(u.qi("hid", "deep"), "deep@5 own");
    assert_eq!(u.qi("U2", "r"), "r@1 dir[real]@3/own");
    assert_eq!(u.resolve("al::deep", &NsCounterfactual::NONE), "deep");
    assert_eq!(u.resolve("U2::deep", &NsCounterfactual::NONE), "deep");
    assert_eq!(u.resolve("real::S", &NsCounterfactual::NONE), "none");
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("host")), alias)], ..Default::default() };
    assert_eq!(u.qc("host", "al", &cf), "al@2 own");
    assert_eq!(u.resolve("host::al::deep", &cf), "deep");
    let cf = NsCounterfactual { remove: &[(NsRef::Real(u.ast.tu), alias)], ..Default::default() };
    assert_eq!(u.resolve("al", &cf), "none");
    assert_eq!(u.resolve("real", &cf), "real");
    let ud = u.member("U2", DeclKind::UsingDirective);
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("host")), ud)], ..Default::default() };
    assert_eq!(u.qc("host", "r", &cf), "r@1 dir[real]@3/own");
}

/// [`ns_closure`] on the unit: the chain-with-cycle example, breadth
/// first, `A` itself excluded.
#[test]
fn closure_enumeration() {
    let u = parse(
        "namespace A {} namespace B {}
         namespace D { int x; }
         namespace C { using namespace D; }
         namespace A { using namespace B; }
         namespace B { using namespace A; using namespace C; }
         namespace P { using namespace C; using namespace D; }",
    );
    assert_eq!(u.closure("A", &NsCounterfactual::NONE), "B[B]; C[B,C]; D[B,C,D]");
    assert_eq!(u.closure("P", &NsCounterfactual::NONE), "C[C]; D[D]");
    assert_eq!(u.closure("D", &NsCounterfactual::NONE), "");
}

/// [namespace.udecl]/1: under a view, a using-declaration brings in what
/// its qualified name finds under the same view, so an overload added to
/// (or removed from) the namespace it names changes what it brings in.
/// A `using enum` is not recomputed and says so.
#[test]
fn counterfactual_using_declaration_recomputed() {
    let u = parse(
        "namespace detail { void to_s(int); }
         namespace api { using detail::to_s; }
         namespace legacy { void to_s(long); }
         namespace user { using namespace api; }
         namespace E1 { enum class C { a }; }
         namespace UE { using enum E1::C; }",
    );
    let (detail, legacy) = (NsRef::Real(u.ns("detail")), NsRef::Real(u.ns("legacy")));
    let moved = u.decl("legacy", "to_s");
    assert_eq!(u.qi("api", "to_s"), "to_s@1 using@2:api");
    let cf = NsCounterfactual {
        add: &[(detail, moved)],
        remove: &[(legacy, moved)],
        ..Default::default()
    };
    assert_eq!(u.qc("api", "to_s", &cf), "to_s@1 using@2:api+; to_s@3 using@-:api+");
    assert_eq!(
        u.qc("user", "to_s", &cf),
        "to_s@1 dir[api]@4/using@2:api+; to_s@3 dir[api]@4/using@-:api+"
    );
    // The reverse: the target leaves the named namespace.
    let gone =
        NsCounterfactual { remove: &[(detail, u.decl("detail", "to_s"))], ..Default::default() };
    assert_eq!(u.qc("api", "to_s", &gone), "");
    assert_eq!(u.qc("user", "to_s", &gone), "");
    assert_eq!(u.qi("UE", "a"), "a@5 using@6:UE");
    assert_eq!(u.qc("UE", "a", &cf), "a@5 using@6:UE?");
}

/// Namespaces move only through `rehome_ns`: a `Namespace` declaration in
/// `add` or `remove`, a non-namespace or alias in `rehome_ns`, a
/// non-namespace query, an out-of-range `DeclId` and a `New` index past
/// `new_ns` are errors, not half-moves or panics.
#[test]
fn counterfactual_rejected_entries() {
    let u = parse(
        "namespace L { inline namespace v1 { int f; } }
         namespace al = L;",
    );
    let (l, v1, f, alias) = (u.ns("L"), u.ns("L::v1"), u.decl("L::v1", "f"), u.decl("", "al"));
    let look = |ns: NsRef, cf: &NsCounterfactual<'_>| {
        lookup_in_namespace(&u.ast, ns, u.id("f"), cf).map(|r| u.render(&r, cf))
    };
    let lr = NsRef::Real(l);
    let cf = NsCounterfactual { remove: &[(lr, v1)], ..Default::default() };
    assert_eq!(look(lr, &cf), Err(NsViewError::NamespaceInAddRemove(v1)));
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ast.tu), v1)], ..Default::default() };
    assert_eq!(look(lr, &cf), Err(NsViewError::NamespaceInAddRemove(v1)));
    let cf = NsCounterfactual { rehome_ns: &[(f, lr)], ..Default::default() };
    assert_eq!(look(lr, &cf), Err(NsViewError::RehomeNotNamespace(f)));
    let cf =
        NsCounterfactual { rehome_ns: &[(alias, NsRef::Real(u.ast.tu))], ..Default::default() };
    assert_eq!(look(lr, &cf), Err(NsViewError::RehomeNotNamespace(alias)));
    assert_eq!(look(NsRef::Real(f), &NsCounterfactual::NONE), Err(NsViewError::NotANamespace(f)));
    let far = DeclId::new(u.ast.decls.next_id().index() + 10);
    let cf = NsCounterfactual { add: &[(lr, far)], ..Default::default() };
    assert_eq!(look(lr, &cf), Err(NsViewError::NoSuchDecl(far)));
    assert_eq!(look(NsRef::Real(far), &NsCounterfactual::NONE), Err(NsViewError::NoSuchDecl(far)));
    let new_ns = [NewNs { parent: NsRef::New(5), name: u.sym("n"), inline: false }];
    let cf = NsCounterfactual { new_ns: &new_ns, ..Default::default() };
    assert_eq!(look(lr, &cf), Err(NsViewError::NoSuchNewNs(5)));
    // The move the client meant: `v1` re-homed, members and all.
    let cf = NsCounterfactual { rehome_ns: &[(v1, NsRef::Real(u.ast.tu))], ..Default::default() };
    assert_eq!(look(lr, &cf), Ok(String::new()));
    assert_eq!(look(NsRef::Real(u.ast.tu), &cf), Ok("f@1 inline(v1)".to_owned()));
}

/// [dcl.link]/6: `extern "C"` functions of one name in two namespaces are
/// one entity; a removal is scoped to the namespace it names.
#[test]
fn counterfactual_scoped_remove_extern_c() {
    let u = parse(
        "namespace a { extern \"C\" int cfn(); }
         namespace b { extern \"C\" int cfn(); }",
    );
    assert_eq!(u.qi("a", "cfn"), "cfn@1 own");
    assert_eq!(u.qi("b", "cfn"), "cfn@2 own");
    let a = NsRef::Real(u.ns("a"));
    let cf = NsCounterfactual { remove: &[(a, u.decl("a", "cfn"))], ..Default::default() };
    assert_eq!(u.qc("a", "cfn", &cf), "");
    assert_eq!(u.qc("b", "cfn", &cf), "cfn@2 own");
}

/// The view's directive path (a removed directive makes kiln read the
/// directive declarations): an unnamed namespace's implicit directive and
/// a directive inside `extern "C++"` still count.
#[test]
fn counterfactual_directive_declarations_read() {
    let u = parse(
        "namespace D { int d; }
         namespace E { int e; }
         namespace X { extern \"C++\" { using namespace D; } using namespace E; namespace { int an; } }",
    );
    let x = u.ns("X");
    let ue = u
        .ast
        .members(x)
        .find(|&m| {
            u.ast.decls.get(m).kind() == DeclKind::UsingDirective
                && u.ast.using_target(m).map(|t| u.ast.first(t)) == Some(u.ns("E"))
        })
        .expect("using namespace E");
    assert_eq!(u.qi("X", "d"), "d@1 dir[D]@3/own");
    let cf = NsCounterfactual { remove: &[(NsRef::Real(x), ue)], ..Default::default() };
    assert_eq!(u.qc("X", "d", &cf), "d@1 dir[D]@3/own");
    assert_eq!(u.qc("X", "e", &cf), "");
    assert_eq!(u.qc("X", "an", &cf), "an@3 dir[(anon)]@3/own");
    assert_eq!(u.closure("X", &cf), "D[D]; (anon)[(anon)]");
}

/// [namespace.def.general]/7 under a re-homing: nested inline namespaces
/// move with their outer one.
#[test]
fn counterfactual_rehome_nested_inline() {
    let u = parse(
        "namespace L2 { inline namespace v1 { inline namespace v1a { int g; } } }
         namespace M {}",
    );
    assert_eq!(u.qi("L2", "g"), "g@1 inline(v1a)");
    let cf = NsCounterfactual {
        rehome_ns: &[(u.ns("L2::v1"), NsRef::Real(u.ns("M")))],
        ..Default::default()
    };
    assert_eq!(u.qc("L2", "g", &cf), "");
    assert_eq!(u.qc("M", "g", &cf), "g@1 inline(v1a)");
    assert_eq!(u.resolve("M::v1::v1a", &cf), "v1a");
    assert_eq!(u.resolve("M::v1a", &cf), "v1a");
}

/// A view whose namespace tree has a cycle (two new namespaces each the
/// other's parent; a namespace re-homed under its own child) is an error.
#[test]
fn counterfactual_parent_cycle() {
    let u = parse("namespace A { namespace B {} }");
    let new_ns = [
        NewNs { parent: NsRef::New(1), name: u.sym("x"), inline: true },
        NewNs { parent: NsRef::New(0), name: u.sym("y"), inline: true },
    ];
    let cf = NsCounterfactual { new_ns: &new_ns, ..Default::default() };
    let r = lookup_in_namespace(&u.ast, NsRef::Real(u.ast.tu), u.id("x"), &cf);
    assert!(matches!(r, Err(NsViewError::ParentCycle(_))), "{r:?}");
    let cf = NsCounterfactual {
        rehome_ns: &[(u.ns("A"), NsRef::Real(u.ns("A::B")))],
        ..Default::default()
    };
    let r = lookup_in_namespace(&u.ast, NsRef::Real(u.ns("A")), u.id("B"), &cf);
    assert!(matches!(r, Err(NsViewError::ParentCycle(_))), "{r:?}");
}
