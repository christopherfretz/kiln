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

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use kiln_ast::decl::{DeclKind, FriendKind};
use kiln_ast::names::{DeclName, DeclNameView, OverloadedOperator};
use kiln_ast::ns_lookup::{
    NewNs, NsCounterfactual, NsFound, NsHeld, NsHow, NsLookup, NsRef, NsUsing, NsUsingSet,
    NsViewError, lookup_in_namespace, ns_closure, resolve_ns_path,
};
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

#[path = "ns_qual_lookup/rename.rs"]
mod rename;
#[path = "ns_qual_lookup/rename_rewrites.rs"]
mod rename_rewrites;
#[path = "ns_qual_lookup/tag_layout.rs"]
mod tag_layout;

/// A parsed unit: the `Ast` (sema dropped), its interner and sources.
struct Unit {
    ast: Ast,
    i: Arc<Interner>,
    sm: SourceManager,
    /// The source text.
    src: String,
}

/// Parses `src`, which must compile without errors (warnings allowed:
/// an inline namespace reopened non-inline warns, as in clang), with the
/// written-reference and declaration-extent tables on (the written names
/// of using-directives).
fn parse(src: &str) -> Unit {
    parse_with(src, true)
}

/// [`parse`], the written-reference and declaration-extent tables on or
/// off.
fn parse_with(src: &str, written: bool) -> Unit {
    match parse_checked(src, written) {
        Ok(u) => u,
        Err(errors) => panic!("unexpected errors: {errors:?}"),
    }
}

/// [`parse_with`], the errors returned instead.
fn parse_checked(src: &str, written: bool) -> Result<Unit, Vec<String>> {
    parse_checked_with_headers(src, written, &[])
}

fn parse_checked_with_headers(
    src: &str,
    written: bool,
    headers: &[(&str, &str)],
) -> Result<Unit, Vec<String>> {
    parse_checked_at(src, written, headers, Arch::X86_64)
}

fn parse_checked_at(
    src: &str,
    written: bool,
    headers: &[(&str, &str)],
    arch: Arch,
) -> Result<Unit, Vec<String>> {
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(arch);
    let opts = ParseOptions { written_refs: written, decl_extents: written, ..Default::default() };
    let ast = if headers.is_empty() {
        parse_file(&sm, &i, file, &engine, target, &opts)
    } else {
        let mut options = kiln_pp::PpOptions::new(opts.std);
        options.parser_pragmas = true;
        let resolver = headers
            .iter()
            .fold(kiln_pp::MemoryResolver::new(), |r, &(n, text)| r.with_header(n, text));
        let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &i, options);
        pp.set_include_resolver(Box::new(resolver));
        pp.enter_main_file(file);
        kiln_parse::parse_preprocessed(
            pp,
            Arc::clone(&i),
            &engine,
            target,
            &opts,
            kiln_parse::ConstexprLimits::default(),
        )
        .0
        .ast
    };
    let errors: Vec<String> =
        sink.take().iter().filter(|d| d.level == Level::Error).map(|d| d.message.clone()).collect();
    drop(engine);
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Unit { ast, i, sm, src: src.to_owned() })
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
    /// empty counterfactual gives the identical answer, and that an
    /// unrelated view (a new namespace nothing names) gives the same
    /// declarations, held the same way (using-declarations recomputed by
    /// the point-of-declaration rule match the unit's shadows).
    fn q(&self, p: &str, name: DeclName) -> String {
        let ns = NsRef::Real(self.ns(p));
        let plain = lookup_in_namespace(&self.ast, ns, name, &NsCounterfactual::NONE).unwrap();
        let empty = NsCounterfactual::default();
        assert_eq!(plain, lookup_in_namespace(&self.ast, ns, name, &empty).unwrap());
        let other = [NewNs {
            parent: NsRef::Real(self.ast.tu),
            name: self.i.intern("zz_unrelated"),
            inline: false,
        }];
        let cf = NsCounterfactual { new_ns: &other, ..NsCounterfactual::NONE };
        let viewed = lookup_in_namespace(&self.ast, ns, name, &cf).unwrap();
        assert_eq!(unit_sets(&plain), unit_sets(&viewed), "an unrelated view changes {p}");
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
        self.render(&self.view(ns, self.id(n), cf).unwrap(), cf)
    }

    /// The error of the lookup of `n` in `p` under a counterfactual.
    fn qe(&self, p: &str, n: &str, cf: &NsCounterfactual<'_>) -> NsViewError {
        self.view(NsRef::Real(self.ns(p)), self.id(n), cf).map(|r| self.render(&r, cf)).unwrap_err()
    }

    /// [`lookup_in_namespace`] under `cf`, checked against the moved
    /// program ([`assert_view_matches_move`]).
    fn view(
        &self,
        ns: NsRef,
        name: DeclName,
        cf: &NsCounterfactual<'_>,
    ) -> Result<NsLookup, NsViewError> {
        let r = lookup_in_namespace(&self.ast, ns, name, cf);
        assert_view_matches_move(self, cf, ns, name);
        r
    }

    /// The text of declaration `d`'s whole extent (spec/ast.md §19),
    /// whitespace collapsed; its name and kind when it has none.
    fn decl_text(&self, d: DeclId) -> String {
        let text = self.ast.decl_extent(d).and_then(|e| {
            let lo = self.sm.file_loc_at_macro_start(e.full.lo)?;
            let hi = self.sm.file_loc_at_macro_end(e.full.hi)?;
            self.sm.same_entry_distance(lo, hi)?;
            self.sm.span_text(kiln_source::Span::new(lo, hi))
        });
        match text {
            Some(t) => t.split_whitespace().collect::<Vec<_>>().join(" "),
            None => format!("{}#{:?}", self.name(d), self.ast.decls.get(d).kind()),
        }
    }

    /// The `::`-separated names of the namespaces from the translation
    /// unit to `n` (an unnamed one is an empty component), as
    /// [`Unit::ns`] takes them.
    fn ns_path(&self, n: DeclId) -> String {
        let mut parts = Vec::new();
        let mut cur = self.ast.first(n);
        while cur != self.ast.tu {
            let d = self.ast.decls.get(cur);
            parts.push(if d.name().is_empty() { String::new() } else { self.name(cur) });
            cur = self.ast.first(d.ctx().expect("a namespace's parent"));
        }
        parts.reverse();
        parts.join("::")
    }

    /// `r`'s namespace path ([`Unit::ns_path`]), including any namespaces
    /// the view creates. The new namespaces have no declaration IDs
    /// shared with the independently parsed program.
    fn ns_ref_path(&self, mut r: NsRef, cf: &NsCounterfactual<'_>) -> Option<String> {
        let mut parts = Vec::new();
        for _ in 0..=cf.new_ns.len() {
            match r {
                NsRef::Real(d) => {
                    let real = self.ast.resolve_alias(d);
                    let mut path = self.ns_path(real);
                    if real != self.ast.tu && !parts.is_empty() {
                        path.push_str("::");
                    }
                    parts.reverse();
                    path.push_str(&parts.join("::"));
                    return Some(path);
                }
                NsRef::New(i) => {
                    let n = cf.new_ns.get(i as usize)?;
                    parts.push(self.i.as_str(n.name));
                    r = n.parent;
                }
            }
        }
        None
    }

    /// The scope `x` is a member of under `cf`, spelled: a namespace by
    /// its path (an added declaration's destination), a class or
    /// enumeration by its own place and name; `None` for a declaration
    /// `cf` only removes.
    fn place(&self, x: DeclId, cf: &NsCounterfactual<'_>) -> Option<String> {
        let ast = &self.ast;
        let mut parts = Vec::new();
        let mut cur = x;
        for _ in 0..64 {
            let c = ast.primary_context(ast.redecl_context(ast.decls.get(cur).ctx()?));
            if !matches!(ast.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
                // A member of a class or enumeration (listed in `cf` or
                // not, it moves with it).
                parts.push(self.name(c));
                cur = c;
                continue;
            }
            if let Some(&(at, _)) = cf.add.iter().find(|&&(_, a)| a == cur) {
                parts.push(self.ns_ref_path(at, cf)?);
            } else if cf.remove.iter().any(|&(_, r)| r == cur) {
                return None;
            } else {
                parts.push(self.ns_path(c));
            }
            break;
        }
        parts.reverse();
        Some(parts.join("::"))
    }

    /// A lookup result as the moved program would spell it: each entity
    /// by its namespace's path and the texts of its declarations there
    /// under `cf` (a namespace by its path), the reported declaration by
    /// its text and its ordinal among them (declaration order: moved ones
    /// keep theirs), how it became visible by namespace paths and the
    /// text and namespace of the using-declaration or directive taken
    /// (not lines or identities), sorted. `None` when a
    /// using-declaration's set was not recomputed (no claim).
    fn canonical(&self, r: &NsLookup, cf: &NsCounterfactual<'_>) -> Option<Vec<String>> {
        let ast = &self.ast;
        let home = |x: DeclId| self.place(x, cf);
        let ns_path = |n| self.ns_ref_path(n, cf);
        // A declaration written at namespace scope (not a friend or a
        // block-scope one, which no move pastes).
        let at_ns = |x: DeclId| {
            ast.decls.lexical_ctx(x).is_some_and(|c| {
                matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::Namespace
                        | DeclKind::TranslationUnit
                        | DeclKind::LinkageSpec
                        | DeclKind::Export
                )
            })
        };
        let entity = |r: NsRef| -> Option<String> {
            let NsRef::Real(d) = r else {
                return Some(format!("namespace {}", ns_path(r)?));
            };
            if ast.decls.get(d).kind() == DeclKind::Namespace {
                return Some(format!("namespace {}", ns_path(r)?));
            }
            let h = home(d);
            let mut decls: Vec<DeclId> =
                ast.redecls_of(d).filter(|&x| at_ns(x) && home(x) == h).collect();
            decls.sort_by_key(|x| x.index());
            let ordinal = decls.iter().position(|&x| x == d);
            let texts: Vec<String> = decls.iter().map(|&x| self.decl_text(x)).collect();
            let place = h.unwrap_or_else(|| "?".to_owned());
            Some(format!("{place}:: {} @{ordinal:?} of [{}]", self.decl_text(d), texts.join(" | ")))
        };
        // The namespace-scope using-declarations and directives under
        // `cf` by `(namespace, text)`, in declaration order (moved ones
        // keep theirs): their ordinals among those written the same way.
        let usings: std::cell::OnceCell<SameText> = std::cell::OnceCell::new();
        let ordinal = |x: DeclId| -> usize {
            let index = usings.get_or_init(|| {
                let mut all: Vec<DeclId> = cf.add.iter().map(|&(_, a)| a).collect();
                let mut ctxs = vec![ast.tu];
                while let Some(c) = ctxs.pop() {
                    for m in ast.members(c) {
                        match ast.decls.get(m).kind() {
                            DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export => {
                                ctxs.push(m);
                            }
                            DeclKind::Using | DeclKind::UsingDirective | DeclKind::UsingEnum => {
                                all.push(m);
                            }
                            _ => {}
                        }
                    }
                }
                all.sort_unstable();
                all.dedup();
                let mut index: SameText = HashMap::new();
                for m in all {
                    index.entry((home(m), self.decl_text(m))).or_default().push(m.index());
                }
                index
            });
            index
                .get(&(home(x), self.decl_text(x)))
                .and_then(|v| v.iter().position(|&i| i == x.index()))
                .unwrap_or(0)
        };
        // A directive by its text, ordinal and namespace (a
        // using-declaration by its text and ordinal: `at` gives its
        // namespace).
        let taken = |x: Option<DeclId>, at: bool| match x {
            Some(x) if at => format!("`{}`#{}", self.decl_text(x), ordinal(x)),
            Some(x) => {
                format!("`{}`#{} in {}", self.decl_text(x), ordinal(x), home(x).unwrap_or_default())
            }
            None => "-".to_owned(),
        };
        let held = |h: &NsHeld| -> Option<String> {
            Some(match h {
                NsHeld::Own => "own".to_owned(),
                NsHeld::Inline { via } => format!("inline({})", ns_path(*via)?),
                NsHeld::UsingDecl(u) => {
                    if u.set == NsUsingSet::NotRecomputed {
                        return None;
                    }
                    format!("using({}, {})", ns_path(u.at)?, taken(u.using_decl, true))
                }
            })
        };
        let mut out = Vec::new();
        for f in &r.found {
            let how = match &f.how {
                NsHow::Own => "own".to_owned(),
                NsHow::Inline { via } => format!("inline({})", ns_path(*via)?),
                NsHow::UsingDecl(u) => held(&NsHeld::UsingDecl(*u))?,
                NsHow::Directive { path, directive, held: h } => {
                    let p: Option<Vec<String>> = path.iter().map(|&n| ns_path(n)).collect();
                    format!("dir[{}] {}/{}", p?.join(","), taken(*directive, false), held(h)?)
                }
            };
            out.push(format!("{} :: {how}", entity(f.decl)?));
        }
        out.sort();
        Some(out)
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

/// What [`assert_view_matches_move`] did with one lookup, summed over a
/// test run (per thread).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HarnessCounts {
    /// Moved programs whose plain answer the view's matched.
    matched: u32,
    /// Matches under any view that creates a namespace.
    matched_new_ns: u32,
    /// Matches whose query or answer names a created namespace.
    matched_new_ns_names: u32,
    /// Lookups the view refused (or answered with a set it did not
    /// recompute), at either placement.
    refused: u32,
    /// Moved programs kiln rejects (outside the contract).
    ill_formed: u32,
    /// Views the harness cannot spell as a moved program (for example,
    /// a re-homed namespace or a member of a linkage block).
    unspellable: u32,
}

thread_local! {
    static HARNESS: std::cell::Cell<HarnessCounts> = const {
        std::cell::Cell::new(HarnessCounts {
            matched: 0, matched_new_ns: 0, matched_new_ns_names: 0,
            refused: 0, ill_formed: 0, unspellable: 0,
        })
    };
}

/// Adds to this thread's [`HarnessCounts`].
fn harness_count(f: impl FnOnce(&mut HarnessCounts)) {
    HARNESS.with(|h| {
        let mut c = h.get();
        f(&mut c);
        h.set(c);
    });
}

/// This thread's [`HarnessCounts`], reset.
fn harness_take() -> HarnessCounts {
    HARNESS.with(|h| h.replace(HarnessCounts::default()))
}

/// Counts by [`kiln_ast::ns_lookup::view_tally`] name.
type Tally = HashMap<&'static str, u64>;

thread_local! {
    /// The accept arms of the view's matched answers and the refusal
    /// rules of its refusals ([`assert_view_matches_move`]).
    static TALLIES: std::cell::RefCell<(Tally, Tally)> =
        std::cell::RefCell::new((Tally::new(), Tally::new()));
}

/// This thread's accept-arm and refusal-rule tallies, reset.
fn tally_take() -> (Tally, Tally) {
    TALLIES.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

/// Adds `b` to `a`.
fn merge_tally(a: &mut Tally, b: &Tally) {
    for (&k, &v) in b {
        *a.entry(k).or_default() += v;
    }
}

/// `name count` pairs, sorted by name.
fn show_tally(t: &Tally) -> String {
    let mut v: Vec<_> = t.iter().collect();
    v.sort();
    v.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", ")
}

thread_local! {
    /// The last moved programs parsed ([`parse_moved`]).
    static MOVED: std::cell::RefCell<Vec<(String, Option<std::rc::Rc<Unit>>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// `src` parsed, `None` when kiln rejects it. A view's independently
/// placed destination openings are reused by each query of that view.
fn parse_moved(src: &str) -> Option<std::rc::Rc<Unit>> {
    if let Some(u) =
        MOVED.with(|m| m.borrow().iter().find(|(s, _)| s == src).map(|(_, u)| u.clone()))
    {
        return u;
    }
    let u = parse_checked(src, true).ok().map(std::rc::Rc::new);
    MOVED.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 64 {
            m.remove(0);
        }
        m.push((src.to_owned(), u.clone()));
    });
    u
}

/// The declaration whose text stands for `d` in a moved program: a
/// shadow's using-declaration, else `d`; `None` for one written inside
/// another declaration (an enumerator, an anonymous union's member: its
/// carrier's text moves it), and `Err` for one the harness cannot spell
/// (a member of a linkage block or `export` block).
fn spelled(u: &Unit, d: DeclId) -> Result<Option<DeclId>, ()> {
    let ast = &u.ast;
    let d = match ast.decls.get(d).kind() {
        DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => ast.shadow_using(d).ok_or(())?,
        _ => d,
    };
    match ast.decls.lexical_ctx(d).map(|c| ast.decls.get(c).kind()) {
        Some(DeclKind::Namespace | DeclKind::TranslationUnit) => Ok(Some(d)),
        Some(DeclKind::LinkageSpec | DeclKind::Export) | None => Err(()),
        Some(_) => Ok(None),
    }
}

/// The declarations to paste in `at`, followed by its new child
/// namespaces in view order, with their own declarations nested inside.
fn nested_paste(
    u: &Unit,
    at: NsRef,
    pastes: &mut HashMap<NsRef, String>,
    children: &mut HashMap<NsRef, Vec<(NsRef, NewNs)>>,
) -> String {
    let mut text = pastes.remove(&at).unwrap_or_default();
    for (r, n) in children.remove(&at).unwrap_or_default() {
        let inline = if n.inline { "inline " } else { "" };
        let body = nested_paste(u, r, pastes, children);
        writeln!(text, "\n{inline}namespace {} {{\n{body}}}", u.i.as_str(n.name)).unwrap();
    }
    text
}

/// The outermost text of each added declaration, with created
/// namespaces spelled inside the nearest existing opening.
fn source_pastes(
    u: &Unit,
    cf: &NsCounterfactual<'_>,
    extent: &impl Fn(DeclId) -> Option<(usize, usize)>,
) -> Option<Vec<(DeclId, String)>> {
    let ast = &u.ast;
    let normalize = |r| match r {
        NsRef::Real(d) => NsRef::Real(ast.first(ast.resolve_alias(d))),
        NsRef::New(_) => r,
    };
    let mut adds = Vec::new();
    for &(at, a) in cf.add {
        let Some(a) = spelled(u, a).ok()? else { continue };
        let (lo, hi) = extent(a)?;
        adds.push((lo, hi, normalize(at)));
    }
    adds.sort_unstable_by_key(|&(lo, hi, _)| (lo, std::cmp::Reverse(hi)));
    let mut pastes: HashMap<NsRef, String> = HashMap::new();
    let mut previous = None;
    for (lo, hi, at) in adds {
        if let Some((end, parent)) = previous
            && lo < end
        {
            if hi <= end && at == parent {
                continue;
            }
            return None;
        }
        writeln!(pastes.entry(at).or_default(), "\n{}\n;", &u.src[lo..hi]).unwrap();
        previous = Some((hi, at));
    }
    let mut children: HashMap<_, Vec<_>> = HashMap::new();
    for (i, &n) in cf.new_ns.iter().enumerate() {
        let parent = normalize(n.parent);
        pastes.entry(parent).or_default();
        children.entry(parent).or_default().push((NsRef::New(u32::try_from(i).ok()?), n));
    }
    let mut roots: Vec<_> = pastes
        .keys()
        .filter_map(|&at| match at {
            NsRef::Real(n) => Some(n),
            NsRef::New(_) => None,
        })
        .collect();
    roots.sort_unstable();
    let texts: Vec<_> = roots
        .into_iter()
        .map(|n| (n, nested_paste(u, NsRef::Real(n), &mut pastes, &mut children)))
        .collect();
    if !pastes.is_empty() || !children.is_empty() {
        return None;
    }
    Some(texts)
}

/// The written program at both ends of every admissible opening, with
/// independent choices for different destinations. Created namespaces
/// are opened inside the nearest existing namespace. A tag whose
/// extent is inside another edit moves with that carrier's text.
fn moved_sources(u: &Unit, cf: &NsCounterfactual<'_>) -> Option<Vec<String>> {
    let ast = &u.ast;
    if !cf.rehome_ns.is_empty() {
        return None;
    }
    let main = u.sm.file_ids().next()?;
    let off = |l: kiln_source::Loc| {
        u.sm.offset_of(l).and_then(|(file, o)| (file == main).then_some(o as usize))
    };
    let extent = |d: DeclId| {
        let full = ast.decl_extent(d)?.full;
        let lo = off(u.sm.file_loc_at_macro_start(full.lo)?)?;
        let hi = off(u.sm.file_loc_at_macro_end(full.hi)?)?;
        (lo < hi).then_some((lo, hi))
    };
    let mut cuts = Vec::new();
    for &(_, r) in cf.remove {
        let Some(r) = spelled(u, r).ok()? else { continue };
        cuts.push(extent(r)?);
    }
    cuts.sort_unstable_by_key(|&(lo, hi)| (lo, std::cmp::Reverse(hi)));
    let mut outer: Vec<(usize, usize)> = Vec::new();
    for (lo, hi) in cuts {
        if let Some(&(_, end)) = outer.last()
            && lo < end
        {
            if hi <= end {
                continue;
            }
            return None;
        }
        outer.push((lo, hi));
    }
    let cuts = outer;

    let texts = source_pastes(u, cf, &extent)?;
    let mut positions = Vec::new();
    for (n, _) in &texts {
        let mut openings = Vec::new();
        if *n == ast.tu {
            openings.extend([0, u.src.len()]);
        } else {
            for o in ast.redecls_of(*n) {
                let body = ast.decl_extent(o)?.body;
                openings.extend([off(body.lo)? + 1, off(body.hi)?.checked_sub(1)?]);
            }
        }
        openings.sort_unstable();
        positions.push(openings);
    }
    let write = |indices: &[usize]| {
        let mut edits: Vec<_> = cuts.iter().map(|&(lo, hi)| (lo, hi, "")).collect();
        for ((_, text), (choices, &index)) in texts.iter().zip(positions.iter().zip(indices)) {
            let pos = choices[index];
            if cuts.iter().any(|&(lo, hi)| lo < pos && pos < hi) {
                return None;
            }
            edits.push((pos, pos, text.as_str()));
        }
        // Later edits first, with cuts before pastes sharing an offset.
        edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut moved = u.src.clone();
        for (lo, hi, t) in edits {
            moved.replace_range(lo..hi, t);
        }
        Some(moved)
    };

    // Keep the two original extremes first for the placement-sensitive
    // twins, then enumerate every remaining combination.
    let first = vec![0; positions.len()];
    let last: Vec<_> = positions.iter().map(|p| p.len() - 1).collect();
    let mut out = vec![write(&first)?, write(&last)?];
    let mut next = first;
    while let Some(i) = (0..next.len()).rfind(|&i| next[i] < last[i]) {
        next[i] += 1;
        next[i + 1..].fill(0);
        if next != last {
            out.push(write(&next)?);
        }
    }
    Some(out)
}

/// Declaration indices by `(namespace path, text)` ([`Unit::canonical`]).
type SameText = HashMap<(Option<String>, String), Vec<u32>>;

/// The differential check of spec/ast.md §4.3.1: the program `cf` stands
/// for, written out by [`moved_sources`] at every opening, parsed by
/// kiln and asked the plain lookup of `name` in `ns`, must give what the
/// view gives, unless the view refuses (or flags a set it did not
/// recompute) or kiln rejects the moved program. Counted in
/// [`HarnessCounts`].
fn assert_view_matches_move(u: &Unit, cf: &NsCounterfactual<'_>, ns: NsRef, name: DeclName) {
    if cf.is_empty() {
        return;
    }
    kiln_ast::ns_lookup::view_tally();
    let viewed = lookup_in_namespace(&u.ast, ns, name, cf);
    let used = kiln_ast::ns_lookup::view_tally();
    let names_new_ns = matches!(ns, NsRef::New(_))
        || viewed.as_ref().is_ok_and(|r| r.found.iter().any(|f| matches!(f.decl, NsRef::New(_))));
    let Ok(Some(viewed)) = viewed.as_ref().map(|r| u.canonical(r, cf)) else {
        harness_count(|c| c.refused += 1);
        // Each refusal by the rules the stability test met (a structural
        // refusal when none).
        let mut why: Vec<&'static str> =
            used.iter().filter(|(n, _)| n.starts_with('-')).map(|&(n, _)| n).collect();
        if why.is_empty() {
            why.push("structural");
        }
        TALLIES.with(|t| {
            for n in why {
                *t.borrow_mut().1.entry(n).or_default() += 1;
            }
        });
        return;
    };
    let mut matched = false;
    let spelled_name = match u.ast.names.view(name) {
        DeclNameView::Identifier(s) => Some(u.i.as_str(s).to_owned()),
        DeclNameView::Operator(_) => u.ast.names.simple_spelling(name, &u.i),
        _ => None,
    };
    let (Some(qpath), Some(name_s), Some(sources)) =
        (u.ns_ref_path(ns, cf), spelled_name, moved_sources(u, cf))
    else {
        harness_count(|c| c.unspellable += 1);
        return;
    };
    for (placement, moved) in sources.into_iter().enumerate() {
        let Some(m) = parse_moved(&moved) else {
            harness_count(|c| c.ill_formed += 1);
            continue;
        };
        let mname = match u.ast.names.view(name) {
            DeclNameView::Operator(op) => DeclName::operator(op),
            _ => m.id(&name_s),
        };
        let plain =
            lookup_in_namespace(&m.ast, NsRef::Real(m.ns(&qpath)), mname, &NsCounterfactual::NONE)
                .expect("a plain lookup");
        let expect = m.canonical(&plain, &NsCounterfactual::NONE).expect("a plain answer");
        assert_eq!(
            viewed, expect,
            "the view differs at placement {placement} for {qpath}::{name_s}:\n{}\n--- moved:\n{moved}",
            u.src
        );
        harness_count(|c| {
            c.matched += 1;
            c.matched_new_ns += u32::from(!cf.new_ns.is_empty());
            c.matched_new_ns_names += u32::from(names_new_ns);
        });
        matched = true;
    }
    if matched {
        TALLIES.with(|t| {
            for &(n, k) in &used {
                if n.starts_with('+') {
                    *t.borrow_mut().0.entry(n).or_default() += k;
                }
            }
        });
    }
}

/// `r`'s results with recomputed using-declaration sets marked as the
/// unit's, in a fixed order (a recomputed set comes at the
/// using-declaration's first entry).
fn unit_sets(r: &NsLookup) -> Vec<String> {
    // A refused set (`NotRecomputed`) is flagged and holds the unit's
    // shadows: the same declarations.
    let unit = |u: &mut NsUsing| u.set = NsUsingSet::Unit;
    let mut v: Vec<String> = r
        .found
        .iter()
        .cloned()
        .map(|mut f| {
            match &mut f.how {
                NsHow::UsingDecl(u) | NsHow::Directive { held: NsHeld::UsingDecl(u), .. } => {
                    unit(u);
                }
                _ => {}
            }
            format!("{f:?}")
        })
        .collect();
    v.sort();
    v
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
    let r = u.view(NsRef::Real(acme), eq, &cf).unwrap();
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

/// A class first declared in the added declaration's body, by a friend
/// declaration or by an elaborated-type-specifier: the first declares no name
/// for lookup, the second a member of the destination that the added
/// declaration carries, whichever list holds it (spec/ast.md §6.1).
#[test]
fn counterfactual_add_of_a_class_that_declares_another() {
    // `S` is in A and in B now, so B finds its own one before the directive;
    // B's `E` hides A's, and A finds `E` only when its `S` declares it.
    let in_b = ["E@2 own", "S@1 own", "E@2 dir[B]@3/own", "S@1 dir[B]@3/own"];
    for (body, a_e) in [
        ("namespace Z {} struct S { friend struct E; };", ""),
        ("struct S { struct E* p; }; struct E { int k; };", "E@1 own"),
        ("struct S { struct E* p; };", "E@1 own"),
    ] {
        let u = parse(&format!(
            "namespace A {{ {body} }}
             namespace B {{ struct E {{}}; using namespace A; }}
             namespace C {{ using namespace B; inline namespace J {{}} }}"
        ));
        let s = u.decl("A", "S");
        let all = ["A", "B", "C"].map(|ns| NsRef::Real(u.ns(ns)));
        assert_eq!(u.qi("A", "E"), a_e, "{body}");
        let add = &[(all[1], s)][..];
        let moved = NsCounterfactual { add, remove: &[(all[0], s)], ..Default::default() };
        for ns in all {
            for name in ["E", "S"] {
                assert_view_matches_move(&u, &moved, ns, u.id(name));
            }
        }
        // Added without the removal: one declaration in two namespaces, which
        // the comparison with a written program has no name for.
        let added = NsCounterfactual { add, ..Default::default() };
        let view = |ns, n| {
            kiln_ast::ns_lookup::view_tally();
            match lookup_in_namespace(&u.ast, ns, u.id(n), &added) {
                Ok(r) => u.render(&r, &added),
                Err(NsViewError::Unanswerable(_)) => {
                    let rules = kiln_ast::ns_lookup::view_tally();
                    let rules: Vec<&str> = rules.iter().map(|&(rule, _)| rule).collect();
                    format!("refused {}", rules.concat())
                }
                Err(e) => panic!("{body}: {e:?}"),
            }
        };
        let got = all.map(|ns| ["E", "S"].map(|n| view(ns, n)));
        let mut want = [&[a_e, "S@1 own"], &in_b[..]].concat();
        if body.contains("struct E* p") {
            // The added `S` declares `E`, and A keeps `S` and so `E` too: a
            // partial move of `E`, which every view of the name refuses.
            for e in [0, 2, 4] {
                want[e] = "refused -layout:elaborated-tag";
            }
        }
        assert_eq!(got.concat(), want, "{body}");
    }
}

/// A removal that empties a namespace's own set makes the lookup search
/// its directive closure again. A removal is per declaration: the entity
/// stays while another declaration of it is left.
#[test]
fn counterfactual_remove_reopens_closure() {
    let u = parse(
        "namespace D { int x; }
         namespace N { using namespace D; extern int x; }
         namespace N { extern int x; }",
    );
    assert_eq!(u.qi("N", "x"), "x@3 own");
    let (n, last) = (NsRef::Real(u.ns("N")), u.decl("N", "x"));
    let first = u.ast.first(last);
    let cf = NsCounterfactual { remove: &[(n, first)], ..Default::default() };
    assert_eq!(u.qc("N", "x", &cf), "x@3 own");
    let cf = NsCounterfactual { remove: &[(n, first), (n, last)], ..Default::default() };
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
        ..Default::default()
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
    let r = u.view(NsRef::New(7), u.id("f"), &cf);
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
        "namespace D2 { int x; int y; }
         namespace D1 { int x; }
         namespace S { using namespace D1; }
         namespace T {}
         namespace W { using namespace D2; }",
    );
    let (us, uw) =
        (u.member("S", DeclKind::UsingDirective), u.member("W", DeclKind::UsingDirective));
    assert_eq!(u.qi("S", "x"), "x@2 dir[D1]@3/own");
    let cf = NsCounterfactual { remove: &[(NsRef::Real(u.ns("S")), us)], ..Default::default() };
    assert_eq!(u.qc("S", "x", &cf), "");
    assert_eq!(u.closure("S", &cf), "");
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("T")), us)], ..Default::default() };
    assert_eq!(u.qc("T", "x", &cf), "x@2 dir[D1]@3/own");
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(u.ns("S")), uw)],
        remove: &[(NsRef::Real(u.ns("S")), us)],
        ..Default::default()
    };
    assert_eq!(u.qc("S", "x", &cf), "x@1 dir[D2]@5/own");
    assert_eq!(u.closure("S", &NsCounterfactual::NONE), "D1[D1]");
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("D1")), uw)], ..Default::default() };
    assert_eq!(u.closure("S", &cf), "D1[D1]; D2[D1,D2]");
    // `D1` declares `x`, so the walk for `x` stops there; `y` goes on.
    assert_eq!(u.qc("S", "x", &cf), "x@2 dir[D1]@3/own");
    assert_eq!(u.qc("S", "y", &cf), "y@1 dir[D1,D2]@3/own");
    // `D1` declared before `D2`: the directive moved into `D1` names no
    // `D2` there (clang: no namespace named `D2`), so the view is refused.
    let u = parse(
        "namespace D1 { int x; }
         namespace D2 { int x; int y; }
         namespace S { using namespace D1; }
         namespace T {}
         namespace W { using namespace D2; }",
    );
    let uw = u.member("W", DeclKind::UsingDirective);
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("D1")), uw)], ..Default::default() };
    assert_eq!(u.qe("S", "y", &cf), NsViewError::Unanswerable(uw));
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
    // its target leaves it naming nothing, which is ill-formed.
    let cf = NsCounterfactual {
        remove: &[(NsRef::Real(u.ns("U1")), u.decl("U1", "u"))],
        ..Default::default()
    };
    assert_eq!(u.qe("UA", "u", &cf), NsViewError::UsingNamesNothing(ua));
    // An added using-declaration has no place in the declaration order;
    // `U1::v` precedes `UA` and `UC`, so every place there sees it.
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

/// [namespace.udecl]/1, /11: under a view, a using-declaration brings in
/// what its qualified name finds under the same view among the
/// declarations before it, so an overload removed from the namespace it
/// names is no longer brought in, and a set left empty is an ill-formed
/// program. An added declaration has no place in the declaration order
/// (the view does not say where it is inserted), so a recomputation that
/// meets one is refused (`NotRecomputed`): moving `to_s(long)` from
/// `legacy`, declared after the using-declaration, into `detail`, declared
/// before it, brings it in when pasted into `detail`'s block (clang finds
/// both overloads) and not when pasted after `api`. A `using enum` is not
/// recomputed and says so.
#[test]
fn counterfactual_using_declaration_recomputed() {
    let u = parse(
        "namespace detail { void to_s(int); void to_s(char); }
         namespace api { using detail::to_s; }
         namespace user { using namespace api; }
         namespace E1 { enum class C { a }; }
         namespace UE { using enum E1::C; }
         namespace legacy { void to_s(long); }",
    );
    let (detail, legacy) = (NsRef::Real(u.ns("detail")), NsRef::Real(u.ns("legacy")));
    let own = u.ast.lookup_local(u.ns("detail"), u.id("to_s")).to_vec();
    assert_eq!(u.qi("api", "to_s"), "to_s@1 using@2:api; to_s@1 using@2:api");
    let moved = u.decl("legacy", "to_s");
    let cf = NsCounterfactual {
        add: &[(detail, moved)],
        remove: &[(legacy, moved)],
        ..Default::default()
    };
    assert_eq!(u.qc("api", "to_s", &cf), "to_s@1 using@2:api?; to_s@1 using@2:api?");
    assert_eq!(
        u.qc("user", "to_s", &cf),
        "to_s@1 dir[api]@3/using@2:api?; to_s@1 dir[api]@3/using@2:api?"
    );
    // One overload removed: recomputed exactly.
    let one = NsCounterfactual { remove: &[(detail, own[1])], ..Default::default() };
    assert_eq!(u.qc("api", "to_s", &one), "to_s@1 using@2:api+");
    // The reverse: the targets leave the named namespace, and the
    // using-declaration names nothing.
    let gone =
        NsCounterfactual { remove: &[(detail, own[0]), (detail, own[1])], ..Default::default() };
    let api_using = u.member("api", DeclKind::Using);
    assert_eq!(u.qe("api", "to_s", &gone), NsViewError::UsingNamesNothing(api_using));
    assert_eq!(u.qe("user", "to_s", &gone), NsViewError::UsingNamesNothing(api_using));
    assert_eq!(u.qi("UE", "a"), "a@4 using@5:UE");
    assert_eq!(u.qc("UE", "a", &cf), "a@4 using@5:UE?");
}

/// An added using-directive has no place in the declaration order
/// either: a recomputation whose lookup meets one is refused, while the
/// plain lookup through it (no point of declaration) is answered.
#[test]
fn counterfactual_added_directive_before_using() {
    let u = parse(
        "namespace S { void g(int); }
         namespace R { void g(long); }
         namespace T { using namespace S; }
         namespace V { using T::g; }
         namespace K { using namespace R; }",
    );
    assert_eq!(u.qi("V", "g"), "g@1 using@4:V");
    let kd = u.member("K", DeclKind::UsingDirective);
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("T")), kd)], ..Default::default() };
    assert_eq!(u.qc("V", "g", &cf), "g@1 using@4:V?");
    assert_eq!(u.qc("T", "g", &cf), "g@1 dir[S]@3/own; g@2 dir[R]@5/own");
    // `R` declared after `T`: the added directive names nothing there.
    let u = parse(
        "namespace S { void g(int); }
         namespace T { using namespace S; }
         namespace R { void g(long); }
         namespace K { using namespace R; }",
    );
    let kd = u.member("K", DeclKind::UsingDirective);
    let cf = NsCounterfactual { add: &[(NsRef::Real(u.ns("T")), kd)], ..Default::default() };
    assert_eq!(u.qe("T", "g", &cf), NsViewError::Unanswerable(kd));
}

/// A re-homing that moves a declaration relative to a using-declaration
/// (an inline namespace moved into the namespace it names) leaves their
/// order unknown: refused. One the recomputation never meets does not.
#[test]
fn counterfactual_rehome_relative_order() {
    let u = parse(
        "namespace A { inline namespace v1 { void f(int); } }
         namespace B { using A::f; }
         namespace C { inline namespace v2 { void f(long); } }
         namespace D {}",
    );
    assert_eq!(u.qi("B", "f"), "f@1 using@2:B");
    let into = [(u.ns("C::v2"), NsRef::Real(u.ns("A")))];
    let cf = NsCounterfactual { rehome_ns: &into, ..Default::default() };
    assert_eq!(u.qc("B", "f", &cf), "f@1 using@2:B?");
    let away = [(u.ns("C::v2"), NsRef::Real(u.ns("D")))];
    let cf = NsCounterfactual { rehome_ns: &away, ..Default::default() };
    assert_eq!(u.qc("B", "f", &cf), "f@1 using@2:B+");
}

/// A removal is per declaration ([namespace.memdef]/3): removing only a
/// friend declaration leaves the namespace-scope one; removing only the
/// namespace-scope one leaves a hidden friend, which qualified lookup does
/// not find.
#[test]
fn counterfactual_remove_per_declaration() {
    let u = parse("namespace A { struct S { friend void f(S); }; void f(S); }");
    let a = NsRef::Real(u.ns("A"));
    let ns_decl = u.decl("A", "f");
    let friend = u
        .ast
        .redecls_of(ns_decl)
        .find(|&r| u.ast.decls.get(r).misc().friend() != FriendKind::None)
        .expect("the friend declaration");
    assert_eq!(u.qi("A", "f"), "f@1 own");
    let cf = NsCounterfactual { remove: &[(a, friend)], ..Default::default() };
    assert_eq!(u.qc("A", "f", &cf), "f@1 own");
    let cf = NsCounterfactual { remove: &[(a, ns_decl)], ..Default::default() };
    assert_eq!(u.qc("A", "f", &cf), "");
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
    let look =
        |ns: NsRef, cf: &NsCounterfactual<'_>| u.view(ns, u.id("f"), cf).map(|r| u.render(&r, cf));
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
    let r = u.view(NsRef::Real(u.ast.tu), u.id("x"), &cf);
    assert!(matches!(r, Err(NsViewError::ParentCycle(_))), "{r:?}");
    let cf = NsCounterfactual {
        rehome_ns: &[(u.ns("A"), NsRef::Real(u.ns("A::B")))],
        ..Default::default()
    };
    let r = u.view(NsRef::Real(u.ns("A")), u.id("B"), &cf);
    assert!(matches!(r, Err(NsViewError::ParentCycle(_))), "{r:?}");
}

/// A `remove` names the namespace the declaration is a member of: `f`
/// declared in inline namespace `v1` is removed from `v1` (and so from
/// `lib`); naming `lib` is an error, not a removal that does nothing.
#[test]
fn counterfactual_remove_not_a_member() {
    let u = parse(
        "namespace lib { inline namespace v1 { void f(); } }
         namespace other {}
         namespace use { using lib::f; }",
    );
    let (lib, v1) = (NsRef::Real(u.ns("lib")), NsRef::Real(u.ns("lib::v1")));
    let other = NsRef::Real(u.ns("other"));
    let f = u.decl("lib::v1", "f");
    let cf = NsCounterfactual { add: &[(other, f)], remove: &[(lib, f)], ..Default::default() };
    assert_eq!(u.qe("other", "f", &cf), NsViewError::NotAMember { ns: lib, decl: f });
    let shadow = u.decl("use", "f");
    let cf = NsCounterfactual { remove: &[(lib, shadow)], ..Default::default() };
    assert_eq!(u.qe("use", "f", &cf), NsViewError::NotAMember { ns: lib, decl: shadow });
    let cf = NsCounterfactual { add: &[(other, f)], remove: &[(v1, f)], ..Default::default() };
    assert_eq!(u.qc("lib", "f", &cf), "");
    assert_eq!(u.qc("other", "f", &cf), "f@1 own");
}

/// The names written in using-directives and using-declarations were
/// resolved in the unit. A view that may change what they denote (a new
/// or re-homed namespace or an added alias named like a component) is
/// refused, never answered with the old namespace. With the written-reference and
/// declaration-extent tables on, a directive is checked by its written
/// name; without them its name is not known and any change a
/// nested-name-specifier can see refuses it. A using-declaration's
/// qualifier is always known.
#[test]
fn counterfactual_written_names() {
    let src = "namespace detail { int f(long); }
         namespace acme { using namespace detail; }
         namespace acme2 { using detail::f; }
         int f(int);
         namespace acme3 { using namespace ::detail; }
         namespace hold { namespace detail = ::acme3; }
         namespace mover { namespace m {} }";
    let u = parse(src);
    let acme = NsRef::Real(u.ns("acme"));
    let dir = u.member("acme", DeclKind::UsingDirective);
    let fi = u.decl("", "f");
    // `detail` written in `acme` would name the new `acme::detail`.
    let made = [NewNs { parent: acme, name: u.sym("detail"), inline: false }];
    let cf = NsCounterfactual { new_ns: &made, add: &[(NsRef::New(0), fi)], ..Default::default() };
    assert_eq!(u.qe("acme", "f", &cf), NsViewError::Unanswerable(dir));
    assert_eq!(u.qc("acme2", "f", &cf), "f@1 using@3:acme2?");
    // A new namespace of another name: answered.
    let unrelated = [NewNs { parent: acme, name: u.sym("other"), inline: false }];
    let cf =
        NsCounterfactual { new_ns: &unrelated, add: &[(NsRef::New(0), fi)], ..Default::default() };
    assert_eq!(u.qc("acme", "f", &cf), "f@1 dir[detail]@2/own");
    assert_eq!(u.qc("acme2", "f", &cf), "f@1 using@3:acme2+");
    // An alias named `detail` added to `acme`.
    let alias = u.decl("hold", "detail");
    let cf = NsCounterfactual { add: &[(acme, alias)], ..Default::default() };
    assert_eq!(u.qe("acme", "f", &cf), NsViewError::Unanswerable(dir));
    // A re-homing of a namespace that neither encloses the directive nor
    // holds a `detail`: answered, `detail` and `::detail` alike.
    let mv = [(u.ns("mover::m"), NsRef::Real(u.ast.tu))];
    let cf = NsCounterfactual { rehome_ns: &mv, ..Default::default() };
    assert_eq!(u.qc("acme", "f", &cf), "f@1 dir[detail]@2/own");
    assert_eq!(u.qc("acme3", "f", &cf), "f@1 dir[detail]@5/own");
    // The written names not recorded.
    let bare = parse_with(src, false);
    let unrelated =
        [NewNs { parent: NsRef::Real(bare.ns("acme")), name: bare.sym("other"), inline: false }];
    let cf = NsCounterfactual { new_ns: &unrelated, ..Default::default() };
    let no_evidence = NsViewError::MacroStateUnknown;
    assert_eq!(bare.qe("acme", "f", &cf), no_evidence);
    assert_eq!(bare.qe("acme2", "f", &cf), no_evidence);
    // A change no nested-name-specifier sees is answerable with source
    // evidence. The same move without the tables refuses before lookup.
    let cf_of = |u: &Unit| {
        let g = u.decl("", "f");
        ([(NsRef::Real(u.ns("detail")), g)], [(NsRef::Real(u.ast.tu), g)])
    };
    let (add, remove) = cf_of(&u);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    assert_eq!(u.qc("acme", "f", &cf), "f@1 dir[detail]@2/own; f@4 dir[detail]@2/own");
    let (add, remove) = cf_of(&bare);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    assert_eq!(bare.qe("acme", "f", &cf), NsViewError::MacroStateUnknown);
}

/// A re-homing changes an unqualified written name only when the
/// re-homed namespace is named like a component, encloses the directive
/// or using-declaration, or holds (in its subtree, its inline set or its
/// nominated namespaces) a namespace a component's name finds. Otherwise
/// `using namespace std;` and `using std::swap;` are answered.
#[test]
fn counterfactual_rehome_written_names() {
    let u = parse(
        "namespace std { void swap(int&, int&); }
         namespace app { using namespace std; }
         namespace app2 { using std::swap; }
         namespace other { namespace inner { int k; } }
         namespace pkg { inline namespace v1 { namespace std { void swap(long&, long&); } } }
         namespace host {}",
    );
    let dir = u.member("app", DeclKind::UsingDirective);
    assert_eq!(u.qi("app", "swap"), "swap@1 dir[std]@2/own");
    assert_eq!(u.qi("app2", "swap"), "swap@1 using@3:app2");
    // Unrelated: answered.
    let mv = [(u.ns("other::inner"), NsRef::Real(u.ast.tu))];
    let cf = NsCounterfactual { rehome_ns: &mv, ..Default::default() };
    assert_eq!(u.qc("app", "swap", &cf), "swap@1 dir[std]@2/own");
    assert_eq!(u.qc("app2", "swap", &cf), "swap@1 using@3:app2+");
    // `pkg::v1` (inline, declaring a `std`) moved into `app` would make
    // `std` there name `app::v1::std`: refused.
    let mv = [(u.ns("pkg::v1"), NsRef::Real(u.ns("app")))];
    let cf = NsCounterfactual { rehome_ns: &mv, ..Default::default() };
    assert_eq!(u.qe("app", "swap", &cf), NsViewError::Unanswerable(dir));
    let mv = [(u.ns("pkg::v1"), NsRef::Real(u.ns("app2")))];
    let cf = NsCounterfactual { rehome_ns: &mv, ..Default::default() };
    assert_eq!(u.qc("app2", "swap", &cf), "swap@1 using@3:app2?");
    // The scope holding the directive (or using-declaration) moved.
    let mv = [(u.ns("app"), NsRef::Real(u.ns("host")))];
    let cf = NsCounterfactual { rehome_ns: &mv, ..Default::default() };
    assert_eq!(u.qe("app", "swap", &cf), NsViewError::Unanswerable(dir));
    let mv = [(u.ns("app2"), NsRef::Real(u.ns("host")))];
    let cf = NsCounterfactual { rehome_ns: &mv, ..Default::default() };
    assert_eq!(u.qc("app2", "swap", &cf), "swap@1 using@3:app2?");
}

/// A move of part of an entity (only the definition of `A::f`) pastes a
/// declaration of a different entity (`B::f`; `f(1)` from `C` becomes
/// ambiguous): refused. Moving every declaration is answered. A
/// declaration the view removes is not reported: the one left is.
#[test]
fn counterfactual_partial_move() {
    let u = parse(
        "namespace A { void f(int);
           void f(int) {} }
         namespace B {}
         namespace C { using namespace A; using namespace B; }",
    );
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let def = u.decl("A", "f");
    let decl = u.ast.first(def);
    assert_eq!(u.qi("C", "f"), "f@2 dir[A]@4/own");
    let cf = NsCounterfactual { add: &[(b, def)], remove: &[(a, def)], ..Default::default() };
    assert_eq!(u.qe("C", "f", &cf), NsViewError::Unanswerable(def));
    assert_eq!(u.qe("B", "f", &cf), NsViewError::Unanswerable(def));
    let cf = NsCounterfactual {
        add: &[(b, decl), (b, def)],
        remove: &[(a, decl), (a, def)],
        ..Default::default()
    };
    assert_eq!(u.qc("C", "f", &cf), "f@2 dir[B]@4/own");
    // Only removed: the declaration left is reported.
    let cf = NsCounterfactual { remove: &[(a, def)], ..Default::default() };
    assert_eq!(u.qc("A", "f", &cf), "f@1 own");
    assert_eq!(u.qc("C", "f", &cf), "f@1 dir[A]@4/own");
}

/// An added using-declaration (`using std::swap;` moved) has no place in
/// its new namespace; its set is exact when every place there gives the
/// same one, else refused: the qualifier names something else from there
/// (1), the recomputation meets an added declaration (2), or a
/// declaration of the name follows the namespace's first declaration (3).
#[test]
fn counterfactual_added_using_declaration() {
    let base = "namespace std { void swap(int&, int&); }
         namespace lib { using std::swap; }
         namespace app {}
         namespace z { void swap(long&, long&); }\n";
    let moved = |u: &Unit, to: &str| {
        let using = u.member("lib", DeclKind::Using);
        (NsRef::Real(u.ns("lib")), using, NsRef::Real(u.ns(to)))
    };
    let u = parse(base);
    let (lib, using, app) = moved(&u, "app");
    let cf =
        NsCounterfactual { add: &[(app, using)], remove: &[(lib, using)], ..Default::default() };
    assert_eq!(u.qc("app", "swap", &cf), "swap@1 using@2:app+");
    assert_eq!(u.qc("lib", "swap", &cf), "");
    // (1) `std` from `app2` names `app2::std`.
    let u = parse(&format!("{base}namespace app2 {{ namespace std {{}} }}"));
    let (lib, using, app2) = moved(&u, "app2");
    let cf =
        NsCounterfactual { add: &[(app2, using)], remove: &[(lib, using)], ..Default::default() };
    assert_eq!(u.qc("app2", "swap", &cf), "swap@1 using@2:app2?");
    // (1) at the translation unit: a nominated namespace declares `std`.
    let u =
        parse(&format!("{base}namespace other {{ namespace std {{}} }} using namespace other;"));
    let (lib, using, app) = moved(&u, "app");
    let cf =
        NsCounterfactual { add: &[(app, using)], remove: &[(lib, using)], ..Default::default() };
    assert_eq!(u.qc("app", "swap", &cf), "swap@1 using@2:app?");
    // (2) `z::swap` moved into `std` too.
    let u = parse(base);
    let (lib, using, app) = moved(&u, "app");
    let (z, zs, std) = (NsRef::Real(u.ns("z")), u.decl("z", "swap"), NsRef::Real(u.ns("std")));
    let cf = NsCounterfactual {
        add: &[(app, using), (std, zs)],
        remove: &[(lib, using), (z, zs)],
        ..Default::default()
    };
    assert_eq!(u.qc("app", "swap", &cf), "swap@1 using@2:app?");
    // (3) `std` reopened after `app` with another `swap`.
    let u = parse(&format!("{base}namespace std {{ void swap(char&, char&); }}"));
    let (lib, using, app) = moved(&u, "app");
    let cf =
        NsCounterfactual { add: &[(app, using)], remove: &[(lib, using)], ..Default::default() };
    assert_eq!(u.qc("app", "swap", &cf), "swap@1 using@2:app?");
}

/// A using-declaration whose recomputation reaches one that is refused
/// (`using N::E::a;` names an enumerator through an enumeration, so it is
/// not recomputed) is refused too, not reported as recomputed.
#[test]
fn counterfactual_not_recomputed_propagates() {
    let u = parse(
        "namespace N { enum class E { a }; }
         namespace A { using N::E::a; }
         namespace B { using A::a; }
         namespace O {}",
    );
    assert_eq!(u.qi("B", "a"), "a@1 using@3:B");
    let e = u.decl("N", "E");
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(u.ns("O")), e)],
        remove: &[(NsRef::Real(u.ns("N")), e)],
        ..Default::default()
    };
    assert_eq!(u.qc("A", "a", &cf), "a@1 using@2:A?");
    assert_eq!(u.qc("B", "a", &cf), "a@1 using@3:B?");
}

/// [namespace.udecl]/1: a using-declaration that names nothing under the
/// view is an ill-formed program, an error, not a declaration that
/// silently stops hiding the closure (`f` moved from `A` to `C`; `B`
/// nominates `C`). One reached through another using-declaration too.
#[test]
fn counterfactual_using_names_nothing() {
    let u = parse(
        "namespace A { void f(); }
         namespace C {}
         namespace B { using A::f; using namespace C; }
         namespace D { using B::f; }",
    );
    let f = u.decl("A", "f");
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(u.ns("C")), f)],
        remove: &[(NsRef::Real(u.ns("A")), f)],
        ..Default::default()
    };
    let bu = u.member("B", DeclKind::Using);
    assert_eq!(u.qe("B", "f", &cf), NsViewError::UsingNamesNothing(bu));
    assert_eq!(u.qe("D", "f", &cf), NsViewError::UsingNamesNothing(bu));
    assert_eq!(u.qc("C", "f", &cf), "f@1 own");
}

/// [namespace.udecl]/11: a using-declaration brings in only what precedes
/// it, in the unit and under any view: `f(double)` declared after it, and
/// `hf(S)`, a hidden friend until redeclared after it, are not brought in;
/// `k`, redeclared after it, is reported by the declaration it names. An
/// unrelated view gives the plain answer (also checked by every `qi`).
#[test]
fn counterfactual_point_of_declaration() {
    let u = parse(
        "namespace A { struct S { friend void hf(S); }; void hf(int); void f(int); void k(); }
         namespace B { using A::f; using A::k; using A::hf; }
         namespace A { void f(double); void k(); void hf(S); }
         namespace Z { int z; }",
    );
    assert_eq!(u.qi("B", "f"), "f@1 using@2:B");
    assert_eq!(u.qi("B", "k"), "k@1 using@2:B");
    assert_eq!(u.qi("B", "hf"), "hf@1 using@2:B");
    let cf = NsCounterfactual {
        remove: &[(NsRef::Real(u.ns("Z")), u.decl("Z", "z"))],
        ..Default::default()
    };
    assert_eq!(u.qc("B", "f", &cf), "f@1 using@2:B+");
    assert_eq!(u.qc("B", "k", &cf), "k@1 using@2:B+");
    assert_eq!(u.qc("B", "hf", &cf), "hf@1 using@2:B+");
}

/// Recomputations nest at most 64 deep; past that the set is refused
/// (`NotRecomputed`). A diamond of using-declarations 40 deep is computed
/// once per using-declaration.
#[test]
fn counterfactual_using_depth_bound() {
    let mut src = String::from("namespace N0 { void f(); }\n");
    for k in 1..=70 {
        writeln!(src, "namespace N{k} {{ using N{}::f; }}", k - 1).unwrap();
    }
    src.push_str("namespace P0 { void g(); } namespace Q0 { using P0::g; }\n");
    for k in 1..=40 {
        let p = k - 1;
        writeln!(
            src,
            "namespace P{k} {{ using P{p}::g; using Q{p}::g; }} \
             namespace Q{k} {{ using P{p}::g; using Q{p}::g; }}"
        )
        .unwrap();
    }
    src.push_str("namespace Z { int z; }\n");
    let u = parse(&src);
    assert_eq!(u.qi("N70", "f"), "f@1 using@71:N70");
    let cf = NsCounterfactual {
        remove: &[(NsRef::Real(u.ns("Z")), u.decl("Z", "z"))],
        ..Default::default()
    };
    assert_eq!(u.qc("N10", "f", &cf), "f@1 using@11:N10+");
    assert_eq!(u.qc("N70", "f", &cf), "f@1 using@71:N70?");
    assert_eq!(u.qc("P40", "g", &cf), "g@72 using@112:P40+");
}

/// An added using-declaration's qualifier is looked up from its new
/// namespace with only what precedes that namespace, component by
/// component: an alias declared after it (unqualified or after `::`), a
/// component declared inside a later reopening, or one made ambiguous by
/// a later inline namespace refuses the set. A namespace reopened later
/// does not.
#[test]
fn counterfactual_added_using_qualifier_positions() {
    let moved = |src: &str| {
        let u = parse(src);
        let using = u.member("lib", DeclKind::Using);
        let (lib, app) = (NsRef::Real(u.ns("lib")), NsRef::Real(u.ns("app")));
        let add = [(app, using)];
        let remove = [(lib, using)];
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        u.qc("app", "f", &cf)
    };
    let alias_after = "namespace impl { void f(); }
         namespace app {}
         namespace X = impl;
         namespace lib { using X::f; }";
    assert_eq!(moved(alias_after), "f@1 using@4:app?");
    assert_eq!(moved(&alias_after.replace("X::f", "::X::f")), "f@1 using@4:app?");
    let alias_before = "namespace impl { void f(); }
         namespace X = impl;
         namespace app {}
         namespace lib { using X::f; }";
    assert_eq!(moved(alias_before), "f@1 using@4:app+");
    assert_eq!(moved(&alias_before.replace("X::f", "::X::f")), "f@1 using@4:app+");
    let member_after = "namespace impl { void f(); }
         namespace a {}
         namespace app {}
         namespace a { namespace b = ::impl; }
         namespace lib { using a::b::f; }";
    assert_eq!(moved(member_after), "f@1 using@5:app?");
    let ambiguous_after = "namespace a { namespace b { void f(); } }
         namespace lib { using a::b::f; }
         namespace a { inline namespace v { namespace b {} } }
         namespace app {}";
    assert_eq!(moved(ambiguous_after), "f@1 using@2:app?");
    let reopened_after = "namespace a { namespace b { void f(); } }
         namespace app {}
         namespace a { void g(); }
         namespace lib { using a::b::f; }";
    assert_eq!(moved(reopened_after), "f@1 using@4:app+");
}

/// [namespace.udecl]/14: an added using-declaration whose function has
/// the parameter-type-list of a function its new namespace declares
/// (before or after), or that meets a variable of the name there, is
/// refused; another overload is answered.
#[test]
fn counterfactual_added_using_destination_conflict() {
    let moved = |src: &str| {
        let u = parse(src);
        let using = u.member("lib", DeclKind::Using);
        let (lib, app) = (NsRef::Real(u.ns("lib")), NsRef::Real(u.ns("app")));
        let add = [(app, using)];
        let remove = [(lib, using)];
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        u.qc("app", "swap", &cf)
    };
    let base = "namespace s { void swap(int&, int&); }
         namespace lib { using s::swap; }\n";
    assert_eq!(
        moved(&format!("{base}namespace app {{ void swap(int&, int&); }}")),
        "swap@3 own; swap@1 using@2:app?"
    );
    assert_eq!(
        moved(&format!("{base}namespace app {{ int swap; }}")),
        "swap@3 own; swap@1 using@2:app?"
    );
    assert_eq!(
        moved(&format!("{base}namespace app {{ void swap(double&, double&); }}")),
        "swap@3 own; swap@1 using@2:app+"
    );
    // The destination declared first, its conflicting function later.
    let early = "namespace s { void swap(int&, int&); }
         namespace app {}
         namespace lib { using s::swap; }
         namespace app { void swap(int&, int&); }";
    assert_eq!(moved(early), "swap@4 own; swap@1 using@3:app?");
}

/// A declaration moved into a namespace that declares the name: another
/// overload is answered; a function with its parameter-type-list (the
/// pasted declaration would redeclare it), a class declared there, or a
/// using-declaration bringing such a function in is refused.
#[test]
fn counterfactual_move_into_declaring_namespace() {
    let moved = |src: &str, n: &str| {
        let u = parse(src);
        let d = u.decl("A", n);
        let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
        let add = [(b, d)];
        let remove = [(a, d)];
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        u.view(b, u.id(n), &cf).map(|r| u.render(&r, &cf)).map_err(|e| (e, d))
    };
    let refused = |r: Result<String, (NsViewError, DeclId)>| match r {
        Err((NsViewError::Unanswerable(x), d)) => x == d,
        _ => false,
    };
    assert!(refused(moved("namespace A { void f(); } namespace B { void f(); }", "f")));
    assert!(refused(moved("namespace A { struct S {}; } namespace B { struct S; }", "S")));
    assert!(refused(moved(
        "namespace s { void f(); } namespace A { void f(); } namespace B { using s::f; }",
        "f"
    )));
    assert_eq!(
        moved("namespace A { void f(); }\nnamespace B { void f(int); }", "f"),
        Ok("f@2 own; f@1 own".to_owned())
    );
    assert_eq!(
        moved(
            "namespace A { void f(); }\nnamespace s { void f(int); }\nnamespace B { using s::f; }",
            "f"
        ),
        Ok("f@2 using@3:B+; f@1 own".to_owned())
    );
}

/// A shadow whose declaration the view removes reports the latest
/// declaration left before the using-declaration.
#[test]
fn counterfactual_removed_shadow_target() {
    let u = parse(
        "namespace A { void f(); }
         namespace A { void f(); }
         namespace B { using A::f; }",
    );
    let f2 = u.decl("A", "f");
    assert_eq!(u.line(f2), 2);
    assert_eq!(u.qi("B", "f"), "f@2 using@3:B");
    let cf = NsCounterfactual { remove: &[(NsRef::Real(u.ns("A")), f2)], ..Default::default() };
    assert_eq!(u.qc("B", "f", &cf), "f@1 using@3:B+");
}

/// A function template's explicit specialization left behind, or an
/// explicit instantiation of it, makes its move partial: refused. With
/// the specialization removed too, answered.
#[test]
fn counterfactual_template_partial_move() {
    let src = "namespace A { template<class T> void f(T); template<> void f<int>(int); }
         namespace B {}";
    let u = parse(src);
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let t = u.decl("A", "f");
    assert_eq!(u.ast.decls.get(t).kind(), DeclKind::FunctionTemplate);
    let cf = NsCounterfactual { add: &[(b, t)], remove: &[(a, t)], ..Default::default() };
    assert_eq!(u.qe("B", "f", &cf), NsViewError::Unanswerable(t));
    let spec = u.member("A", DeclKind::Function);
    let cf =
        NsCounterfactual { add: &[(b, t)], remove: &[(a, t), (a, spec)], ..Default::default() };
    assert_eq!(u.qc("B", "f", &cf), "f@1 own");
    let u = parse(
        "namespace A { template<class T> void f(T) {} template void f<int>(int); }
         namespace B {}",
    );
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let t = u.decl("A", "f");
    let cf = NsCounterfactual { add: &[(b, t)], remove: &[(a, t)], ..Default::default() };
    assert_eq!(u.qe("B", "f", &cf), NsViewError::Unanswerable(t));
}

/// A using-declaration moved together with an overload from its own
/// namespace: answered while its set does not clash with the overload,
/// refused once the namespace it names gained one of the same
/// parameter-type-list after it ([namespace.udecl]/14).
#[test]
fn counterfactual_move_using_with_overload() {
    let moved = |src: &str| {
        let u = parse(src);
        let using = u.member("lib", DeclKind::Using);
        let fi = u.member("lib", DeclKind::Function);
        let (lib, app) = (NsRef::Real(u.ns("lib")), NsRef::Real(u.ns("app")));
        let add = [(app, using), (app, fi)];
        let remove = [(lib, using), (lib, fi)];
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        u.view(app, u.id("f"), &cf).map(|r| u.render(&r, &cf)).map_err(|e| (e, fi))
    };
    let base = "namespace X { void f(); }
         namespace lib { using X::f; void f(int); }\n";
    assert_eq!(
        moved(&format!("{base}namespace app {{}}")),
        Ok("f@1 using@2:app+; f@2 own".to_owned())
    );
    let r = moved(&format!("{base}namespace X {{ void f(int); }} namespace app {{}}"));
    assert!(matches!(r, Err((NsViewError::Unanswerable(x), fi)) if x == fi), "{r:?}");
}

/// An added using-directive's written name is looked up again from its
/// new namespace, by position: a namespace of that name nearer the
/// destination, or one a directive there makes visible, refuses it; a
/// name that still finds the same namespace (or one after `::`) is
/// answered.
#[test]
fn counterfactual_added_directive_written_name() {
    let moved = |src: &str| {
        let u = parse(src);
        let dir = u.member("lib", DeclKind::UsingDirective);
        let (lib, app) = (NsRef::Real(u.ns("lib")), NsRef::Real(u.ns("P::app")));
        let add = [(app, dir)];
        let remove = [(lib, dir)];
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        u.view(app, u.id("f"), &cf).map(|r| u.render(&r, &cf)).map_err(|e| (e, dir))
    };
    let refused = |r: Result<String, (NsViewError, DeclId)>| matches!(r, Err((NsViewError::Unanswerable(x), d)) if x == d);
    assert!(refused(moved(
        "namespace A { void f(); } namespace lib { using namespace A; }
         namespace P { namespace A {} namespace app {} }"
    )));
    assert!(refused(moved(
        "namespace A { void f(); } namespace lib { using namespace A; }
         namespace Q { namespace A { void f(int); } }
         namespace P { using namespace Q; namespace app {} }"
    )));
    assert!(refused(moved(
        "namespace A { void f(); } namespace P { namespace app {} }
         namespace B = A; namespace lib { using namespace B; }"
    )));
    assert_eq!(
        moved(
            "namespace A { void f(); }\nnamespace lib { using namespace A; }\nnamespace P { namespace app {} }"
        ),
        Ok("f@1 dir[A]@2/own".to_owned())
    );
    assert_eq!(
        moved(
            "namespace A { void f(); }\nnamespace lib { using namespace ::A; }
             namespace P { namespace A {} namespace app {} }"
        ),
        Ok("f@1 dir[A]@2/own".to_owned())
    );
}

/// An unscoped enumeration's enumerators and a namespace-scope anonymous
/// union's members are declared in the namespace with it: moving the
/// enumeration (the union) without them refuses lookups of their names
/// at both ends; moving them along is answered, and checked against the
/// destination's declarations.
#[test]
fn counterfactual_move_carried_members() {
    let u = parse("namespace A { enum E { f }; }\nnamespace B {}");
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let (en, fe) = (u.decl("A", "E"), u.decl("A", "f"));
    let cf = NsCounterfactual { add: &[(b, en)], remove: &[(a, en)], ..Default::default() };
    assert_eq!(u.qe("A", "f", &cf), NsViewError::Unanswerable(fe));
    assert_eq!(u.qe("B", "f", &cf), NsViewError::Unanswerable(en));
    let cf = NsCounterfactual {
        add: &[(b, en), (b, fe)],
        remove: &[(a, en), (a, fe)],
        ..Default::default()
    };
    assert_eq!(u.qc("A", "f", &cf), "");
    assert_eq!(u.qc("B", "f", &cf), "f@1 own");
    // The enumerator alone.
    let cf = NsCounterfactual { add: &[(b, fe)], remove: &[(a, fe)], ..Default::default() };
    assert_eq!(u.qe("A", "f", &cf), NsViewError::Unanswerable(fe));
    // Into a namespace with a function of the enumerator's name.
    let u = parse("namespace A { enum E { f }; }\nnamespace B { void f(int); }");
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let (en, fe) = (u.decl("A", "E"), u.decl("A", "f"));
    let cf = NsCounterfactual {
        add: &[(b, en), (b, fe)],
        remove: &[(a, en), (a, fe)],
        ..Default::default()
    };
    assert_eq!(u.qe("B", "f", &cf), NsViewError::Unanswerable(fe));
    // A namespace-scope anonymous union.
    let u = parse("namespace A { static union { int x; }; }\nnamespace B {}");
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let rec = u.member("A", DeclKind::CXXRecord);
    let var = u.member("A", DeclKind::Var);
    let x = u.decl("A", "x");
    let cf = NsCounterfactual {
        add: &[(b, rec), (b, var)],
        remove: &[(a, rec), (a, var)],
        ..Default::default()
    };
    assert_eq!(u.qe("A", "x", &cf), NsViewError::Unanswerable(x));
    assert_eq!(u.qe("B", "x", &cf), NsViewError::Unanswerable(rec));
    let cf = NsCounterfactual {
        add: &[(b, rec), (b, var), (b, x)],
        remove: &[(a, rec), (a, var), (a, x)],
        ..Default::default()
    };
    assert_eq!(u.qc("A", "x", &cf), "");
    assert_eq!(u.qc("B", "x", &cf), "x@1 own");
}

/// A function template moved with its explicit specialization (both
/// listed) is refused in the destination: the two declarations of `f`
/// there are grouped only when both are stable, and neither is (a
/// function template after the front is not walked; the
/// specialization's template-id names the template it specializes,
/// table A `SpecTarget`, no accept arm). The specialization moved
/// without it is refused too.
#[test]
fn counterfactual_template_moved_with_specialization() {
    let u = parse(
        "namespace A { template<class T> void f(T); template<> void f<int>(int); }
         namespace B {}",
    );
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let t = u.decl("A", "f");
    let spec = u.member("A", DeclKind::Function);
    let cf = NsCounterfactual {
        add: &[(b, t), (b, spec)],
        remove: &[(a, t), (a, spec)],
        ..Default::default()
    };
    assert_eq!(u.qe("B", "f", &cf), NsViewError::Unanswerable(t));
    assert_eq!(u.qc("A", "f", &cf), "");
    let cf = NsCounterfactual { add: &[(b, spec)], remove: &[(a, spec)], ..Default::default() };
    assert_eq!(u.qe("B", "f", &cf), NsViewError::Unanswerable(spec));
    assert_eq!(u.qc("A", "f", &cf), "f@1 own");
}

/// A `remove` in a third namespace (neither end of a move) is seen by
/// every lookup that reaches it: through a using-directive, through a
/// using-declaration (recomputed, or ill-formed once it names nothing),
/// and through a written name (an alias a qualifier goes through).
#[test]
fn counterfactual_remove_in_third_namespace() {
    let u = parse(
        "namespace S { void f(); void f(int); int h; }
         namespace Z { using S::f; }
         namespace A { void g(); }
         namespace B {}
         namespace Q { using namespace Z; using namespace S; }
         namespace N { namespace Y = S; }
         namespace C { using N::Y::h; }",
    );
    let (na, nb, ns) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")), NsRef::Real(u.ns("S")));
    let g = u.decl("A", "g");
    let (f0, f1) = {
        let v: Vec<DeclId> = u.ast.lookup_local(u.ns("S"), u.id("f")).iter().collect();
        (v[0], v[1])
    };
    let h = u.decl("S", "h");
    assert_eq!(u.qi("Q", "f"), "f@1 dir[Z]@5/using@2:Z; f@1 dir[Z]@5/using@2:Z");
    let cf =
        NsCounterfactual { add: &[(nb, g)], remove: &[(na, g), (ns, f1)], ..Default::default() };
    assert_eq!(u.qc("Q", "f", &cf), "f@1 dir[Z]@5/using@2:Z+");
    let cf = NsCounterfactual {
        add: &[(nb, g)],
        remove: &[(na, g), (ns, f0), (ns, f1)],
        ..Default::default()
    };
    assert!(matches!(u.qe("Q", "f", &cf), NsViewError::UsingNamesNothing(_)));
    let cf =
        NsCounterfactual { add: &[(nb, g)], remove: &[(na, g), (ns, h)], ..Default::default() };
    assert_eq!(u.qc("Q", "h", &cf), "");
    let y = u.decl("N", "Y");
    let cf = NsCounterfactual {
        add: &[(nb, g)],
        remove: &[(na, g), (NsRef::Real(u.ns("N")), y)],
        ..Default::default()
    };
    assert_eq!(u.qc("C", "h", &cf), "h@1 using@7:C?");
}

/// A namespace or alias the view adds under a component's name changes
/// what a written path names: a using-declaration's qualifier, a
/// using-directive's name, and a namespace alias's target (followed by
/// `resolve_ns_path`, or named as the namespace to look in) are refused,
/// and so is an alias added where its target names another namespace.
#[test]
fn counterfactual_added_name_on_written_path() {
    let u = parse(
        "namespace X { namespace Y { void f(); void g(); } }
         namespace P { namespace app { using X::Y::f; using namespace X::Y; } }
         namespace N { namespace B = X::Y; }
         namespace H { namespace X = ::N; }",
    );
    let (p, n) = (NsRef::Real(u.ns("P")), NsRef::Real(u.ns("N")));
    let dir = u.member("P::app", DeclKind::UsingDirective);
    let made = [NewNs { parent: p, name: u.sym("X"), inline: false }];
    let cf = NsCounterfactual { new_ns: &made, ..Default::default() };
    assert_eq!(u.qc("P::app", "f", &cf), "f@1 using@2:app?");
    assert_eq!(u.qe("P::app", "g", &cf), NsViewError::Unanswerable(dir));
    // An alias named `X` added to `P`.
    let hx = u.decl("H", "X");
    let cf = NsCounterfactual { add: &[(p, hx)], ..Default::default() };
    assert_eq!(u.qc("P::app", "f", &cf), "f@1 using@2:app?");
    assert_eq!(u.qe("P::app", "g", &cf), NsViewError::Unanswerable(dir));
    // `B`'s target `X::Y`, written in `N`, with a new `N::X`.
    let b = u.decl("N", "B");
    let made = [NewNs { parent: n, name: u.sym("X"), inline: false }];
    let cf = NsCounterfactual { new_ns: &made, ..Default::default() };
    let path = [u.sym("N"), u.sym("B")];
    assert_eq!(
        resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &path),
        Err(NsViewError::Unanswerable(b))
    );
    assert_eq!(
        u.view(NsRef::Real(b), u.id("f"), &cf).map(|r| u.render(&r, &cf)),
        Err(NsViewError::Unanswerable(b))
    );
    // Unrelated: answered.
    let made = [NewNs { parent: n, name: u.sym("other"), inline: false }];
    let cf = NsCounterfactual { new_ns: &made, ..Default::default() };
    assert_eq!(u.resolve("N::B", &cf), "Y");
    // `B` moved into `P`, which declares an `X` of its own.
    let u = parse(
        "namespace X { namespace Y {} }
         namespace N { namespace B = X::Y; }
         namespace P { namespace X {} namespace app {} }",
    );
    let b = u.decl("N", "B");
    let (n, app) = (NsRef::Real(u.ns("N")), NsRef::Real(u.ns("P::app")));
    let cf = NsCounterfactual { add: &[(app, b)], remove: &[(n, b)], ..Default::default() };
    let path = [u.sym("P"), u.sym("app"), u.sym("B")];
    assert_eq!(
        resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &path),
        Err(NsViewError::Unanswerable(b))
    );
}

/// The cost of a lookup under a view stays linear in the view's size when
/// it moves unscoped enumerations with their enumerators: the
/// carried-member check runs for the looked-up name only (an enumerator
/// or carrier of another name costs O(1)). Measured in deterministic work
/// units (`kiln_ast::ns_lookup::view_steps`) against the same view with
/// functions in place of the enumerators (the quadratic check made the
/// ratio about 60); wall time is printed for diagnostics only.
#[test]
fn counterfactual_carried_members_cost_is_linear() {
    let (enums, per, funcs) = (40, 100, 16000);
    let build = |with_enums: bool| {
        let mut s = String::from("namespace A {\n");
        for e in 0..enums {
            if with_enums {
                let _ = write!(s, "enum E{e} {{");
                for k in 0..per {
                    let _ = write!(s, "e{e}_{k},");
                }
                s += "};\n";
            } else {
                let _ = writeln!(s, "enum E{e} {{}};");
                for k in 0..per {
                    let _ = writeln!(s, "void e{e}_{k}();");
                }
            }
        }
        for i in 0..funcs {
            let _ = writeln!(s, "void g{i}();");
        }
        s += "}\nnamespace B {}\n";
        parse(&s)
    };
    let measure = |u: &Unit| {
        let (src, dst) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
        let mut moved = Vec::new();
        for m in u.ast.members(u.ns("A")) {
            moved.push(m);
            if u.ast.decls.get(m).kind() == DeclKind::Enum {
                moved.extend(u.ast.members(m));
            }
        }
        let add: Vec<_> = moved.iter().map(|&m| (dst, m)).collect();
        let remove: Vec<_> = moved.iter().map(|&m| (src, m)).collect();
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert_eq!(u.qc("B", "zzz", &cf), "");
        let found = u.qc("B", "e3_7", &cf);
        assert!(found.starts_with("e3_7@") && found.ends_with(" own"), "{found}");
        kiln_ast::ns_lookup::view_steps();
        let start = std::time::Instant::now();
        let r = lookup_in_namespace(&u.ast, dst, u.id("zzz"), &cf);
        let e = start.elapsed();
        assert!(r.is_ok());
        (kiln_ast::ns_lookup::view_steps(), e)
    };
    let (with, tw) = measure(&build(true));
    let (without, two) = measure(&build(false));
    eprintln!(
        "enumerators moved: {with} steps ({tw:?}); functions instead: {without} steps ({two:?})"
    );
    assert!(
        without >= (enums * per + funcs) as u64,
        "view_steps counter unexpectedly low for moved declarations: {without}"
    );
    assert!(
        with <= without * 2,
        "moving enumerators made the lookup superlinear: {with} steps against {without} steps"
    );
}

/// An alias whose written target is the namespace it moves into: the
/// target's name is looked up from that namespace's first declaration,
/// which it finds (clang accepts `namespace X { namespace AX = X; }`).
#[test]
fn counterfactual_alias_moved_into_its_target() {
    let u = parse(
        "namespace X { int f; }
         namespace N { namespace AX = X; }",
    );
    let (x, n) = (NsRef::Real(u.ns("X")), NsRef::Real(u.ns("N")));
    let ax = u.decl("N", "AX");
    let cf = NsCounterfactual { add: &[(x, ax)], remove: &[(n, ax)], ..Default::default() };
    assert_eq!(u.resolve("X::AX", &cf), "X");
    assert_eq!(u.resolve("X::AX::AX", &cf), "X");
}

/// A moved class's friend functions are declared in its new namespace
/// ([namespace.memdef]/3), hidden or not: one that may conflict with, or
/// redeclare, a declaration of its name there is refused like an added
/// declaration (clang on the moved source: "functions that differ only
/// in their return type cannot be overloaded"; a definition twice: a
/// redefinition). One that cannot correspond is answered.
#[test]
fn counterfactual_move_class_with_friends() {
    let moved = |src: &str| {
        let u = parse(src);
        let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
        let c = u.decl("A", "C");
        let cf = NsCounterfactual { add: &[(b, c)], remove: &[(a, c)], ..Default::default() };
        u.view(b, u.id("f"), &cf).map(|r| u.render(&r, &cf))
    };
    let refused = |r: Result<String, NsViewError>| matches!(r, Err(NsViewError::Unanswerable(_)));
    assert!(refused(moved(
        "namespace A { struct C { friend int f(); }; }\nnamespace B { void f(); }"
    )));
    assert!(refused(moved(
        "namespace A { struct C { friend void f() {} }; }\nnamespace B { void f() {} }"
    )));
    // A friend redeclaring a function of its namespace moves too.
    assert!(refused(moved(
        "namespace A { int f(); struct C { friend int f(); }; }\nnamespace B { void f(); }"
    )));
    // A nested class's friend, and a friend function template.
    assert!(refused(moved(
        "namespace A { struct C { struct D { friend int f(); }; }; }\nnamespace B { void f(); }"
    )));
    assert!(refused(moved(
        "namespace A { struct C { template <class T> friend void f(T); }; }
         namespace B { template <class T> void f(T); }"
    )));
    // Another parameter-type-list: an overload, the hidden friend not found.
    assert_eq!(
        moved("namespace A { struct C { friend int f(int); }; }\nnamespace B { void f(); }"),
        Ok("f@2 own".to_owned())
    );
    assert_eq!(
        moved("namespace A { struct C { friend int f(); }; }\nnamespace B {}"),
        Ok(String::new())
    );
    // Against an added declaration, and another moved class's friend.
    let u = parse(
        "namespace A { struct C { friend int f(); }; }
         namespace D { struct E { friend void f(); }; void f(); }
         namespace B {}",
    );
    let (na, nb, nd) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")), NsRef::Real(u.ns("D")));
    let (cc, ce) = (u.decl("A", "C"), u.decl("D", "E"));
    let df = u.decl("D", "f");
    let cf = NsCounterfactual {
        add: &[(nb, cc), (nb, df)],
        remove: &[(na, cc), (nd, df)],
        ..Default::default()
    };
    assert!(refused(u.view(nb, u.id("f"), &cf).map(|r| u.render(&r, &cf))));
    let cf = NsCounterfactual {
        add: &[(nb, cc), (nb, ce)],
        remove: &[(na, cc), (nd, ce)],
        ..Default::default()
    };
    assert!(refused(u.view(nb, u.id("f"), &cf).map(|r| u.render(&r, &cf))));
}

/// A namespace-scope structured binding declaration declares its
/// bindings with its (unnamed) variable ([dcl.struct.bind]): they move
/// together, or the lookup is refused.
#[test]
fn counterfactual_move_structured_bindings() {
    let u = parse(
        "struct P { int a, b; };
         namespace A { static auto [a, b] = P{1, 2}; }
         namespace B {}",
    );
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let var = u.member("A", DeclKind::Var);
    let (ba, bb) = (u.decl("A", "a"), u.decl("A", "b"));
    // The variable alone.
    let cf = NsCounterfactual { add: &[(b, var)], remove: &[(a, var)], ..Default::default() };
    assert_eq!(u.qe("B", "a", &cf), NsViewError::Unanswerable(var));
    assert_eq!(u.qe("A", "a", &cf), NsViewError::Unanswerable(ba));
    // A binding alone.
    let cf = NsCounterfactual { add: &[(b, ba)], remove: &[(a, ba)], ..Default::default() };
    assert_eq!(u.qe("B", "a", &cf), NsViewError::Unanswerable(ba));
    assert_eq!(u.qe("A", "a", &cf), NsViewError::Unanswerable(ba));
    // All of it.
    let cf = NsCounterfactual {
        add: &[(b, var), (b, ba), (b, bb)],
        remove: &[(a, var), (a, ba), (a, bb)],
        ..Default::default()
    };
    assert_eq!(u.qc("A", "a", &cf), "");
    assert_eq!(u.qc("B", "b", &cf), "b@2 own");
}

/// The lookup of `name` in `B` after class `C` of `A` moves to `B`
/// (rendered, or the error).
fn move_c(src: &str, name: &str) -> Result<String, NsViewError> {
    let u = parse(src);
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let c = u.decl("A", "C");
    let cf = NsCounterfactual { add: &[(b, c)], remove: &[(a, c)], ..Default::default() };
    u.view(b, u.id(name), &cf).map(|r| u.render(&r, &cf))
}

fn refused(r: &Result<String, NsViewError>) -> bool {
    matches!(r, Err(NsViewError::Unanswerable(_)))
}

/// A friend of a class template (or of a member class template) may have
/// dependent types, so it conflicts with any declaration of another
/// entity at its destination (clang 19 on the moved source: "functions
/// that differ only in their return type", "redefinition of 'f'").
#[test]
fn counterfactual_move_templated_friends() {
    for src in [
        "namespace A { template <class T> struct C { friend void f(T) {} }; }
         namespace B { int f(int); }
         A::C<int> x;",
        "namespace A { struct C { template <class T> struct D { friend void f(T) {} }; }; }
         namespace B { int f(int); }
         A::C::D<int> x;",
        "namespace A { template <class T> struct C { friend void f(T) {} }; }
         namespace B { void f(long) {} }
         A::C<long> x;",
    ] {
        assert!(refused(&move_c(src, "f")), "{src}");
    }
}

/// A nested class defined outside its class carries its friends with the
/// class; a member defined outside the class (in the namespace the class
/// leaves) makes the move ill-formed (clang 19: "cannot define or
/// redeclare 'm' here because namespace 'A' does not enclose namespace
/// 'C'").
#[test]
fn counterfactual_move_class_out_of_line_members() {
    assert!(refused(&move_c(
        "namespace A { struct C { struct D; }; struct C::D { friend int f(); }; }
         namespace B { void f(); }",
        "f"
    )));
    for src in [
        "namespace A { struct C { void m(); }; void C::m() {} }\nnamespace B {}",
        "namespace A { struct C { struct D; }; struct C::D {}; }\nnamespace B {}",
        "namespace A { struct C { static int v; }; int C::v = 1; }\nnamespace B {}",
        "namespace A { struct C { struct D { void m(); }; }; void C::D::m() {} }\nnamespace B {}",
        "namespace A { template <class T> struct C { void m(); };
                       template <class T> void C<T>::m() {} }
         namespace B {}",
    ] {
        assert!(refused(&move_c(src, "C")), "{src}");
    }
    // Members defined in the class move with it.
    assert_eq!(
        move_c("namespace A { struct C { void m() {} struct D {}; }; }\nnamespace B {}", "C"),
        Ok("C@1 own".to_owned())
    );
    // LOW-1 (WP-4001): a friend declaration in `C` whose function is also
    // declared at namespace scope in `A` is NOT an out-of-line member of `C`,
    // so moving `C` is accepted; adding a real out-of-line member still refuses.
    assert_eq!(
        move_c(
            "namespace A { void f(int); struct C { friend void f(int); }; }
             namespace B { void f(char); }",
            "C"
        ),
        Ok("C@1 own".to_owned())
    );
    assert_eq!(
        move_c(
            "namespace A { void f(int); struct C { friend void f(int); }; }
             namespace B { void f(char); }",
            "f"
        ),
        Ok("f@2 own".to_owned())
    );
    assert!(refused(&move_c(
        "namespace A { void f(int); struct C { friend void f(int); void m(); }; void C::m() {} }
         namespace B { void f(char); }",
        "C"
    )));
}

/// An unqualified `friend class D` names (or declares) a class of the
/// innermost enclosing namespace, looked up again where the class moves
/// (clang 19: "template 'D' cannot be referenced with the 'class'
/// specifier", the same for a typedef); one found in the class itself
/// stays.
#[test]
fn counterfactual_move_class_friend_classes() {
    for src in [
        "namespace A { class D; struct C { friend class D; }; }
         namespace B { template <class> class D; }",
        "namespace A { class D; struct C { friend class D; }; }
         namespace B { typedef int D; }",
        "namespace A { struct C { friend class D; }; }
         namespace B { typedef int D; }",
    ] {
        assert!(refused(&move_c(src, "D")), "{src}");
    }
    // Another class of that name, or none: befriended or declared there.
    assert_eq!(
        move_c(
            "namespace A { class D; struct C { friend class D; }; }\nnamespace B { class D; }",
            "D"
        ),
        Ok("D@2 own".to_owned())
    );
    assert_eq!(
        move_c("namespace A { class D; struct C { friend class D; }; }\nnamespace B {}", "D"),
        Ok(String::new())
    );
    assert_eq!(
        move_c(
            "namespace A { struct C { class D; friend class D; }; }\nnamespace B { typedef int D; }",
            "D"
        ),
        Ok("D@2 own".to_owned())
    );
}

/// A friend naming a specialization (`friend void g<>(int)`) is matched
/// against the templates its name finds where the class goes (clang 19
/// without one: "no function template matches function template
/// specialization 'g'"): refused.
#[test]
fn counterfactual_move_class_friend_specialization() {
    let src = "namespace A { template <class T> void g(T); struct C { friend void g<>(int); }; }
               namespace B {}";
    assert!(refused(&move_c(src, "g")));
}

/// A class nested deeper than the walk's bound is not read: the lookups
/// in its destination are refused, not answered without its friends.
#[test]
fn counterfactual_move_class_nesting_bound() {
    let nest = |depth: usize| {
        let mut s = String::from("namespace A { struct C { ");
        for k in 0..depth {
            let _ = write!(s, "struct N{k} {{ ");
        }
        s += "friend int f(); ";
        for _ in 0..depth {
            s += "}; ";
        }
        s += "}; }\nnamespace B { void f(); int g(); }";
        s
    };
    assert!(refused(&move_c(&nest(10), "f")));
    assert_eq!(move_c(&nest(10), "g"), Ok("g@2 own".to_owned()));
    assert!(refused(&move_c(&nest(70), "g")));
}

/// A tuple-like structured binding's holding variable moves with its
/// binding: the binding moved with all of its declaration is answered.
#[test]
fn counterfactual_move_tuple_like_bindings() {
    let u = parse(
        "namespace std {
           template <class> struct tuple_size;
           template <unsigned long, class> struct tuple_element;
         }
         struct P { int x, y; template <unsigned long I> int get() const { return I ? y : x; } };
         template <> struct std::tuple_size<P> { static constexpr unsigned long value = 2; };
         template <unsigned long I> struct std::tuple_element<I, P> { using type = int; };
         namespace A { auto [a, b] = P{1, 2}; }
         namespace B {}",
    );
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let all: Vec<DeclId> =
        u.ast.redecls_of(u.ns("A")).flat_map(|r| u.ast.members(r).collect::<Vec<_>>()).collect();
    let add: Vec<_> = all.iter().map(|&m| (b, m)).collect();
    let remove: Vec<_> = all.iter().map(|&m| (a, m)).collect();
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    assert_eq!(u.qc("A", "a", &cf), "");
    assert_eq!(u.qc("B", "a", &cf), "a@8 own");
}

/// Moving n using-directives costs a lookup work linear in n: whether a
/// nominated namespace finds a written name is answered once per name,
/// not by a lookup in every nominated namespace at each check. Counted in
/// deterministic work units (`kiln_ast::ns_lookup::view_steps`); wall time
/// is printed for diagnostics only.
#[test]
fn counterfactual_directive_move_cost_is_linear() {
    let measure = |n: usize| {
        let mut s = String::new();
        for k in 0..n {
            let _ = writeln!(s, "namespace D{k} {{ int x{k}; }}");
        }
        // `::`-qualified: the unit's own lookup of each name then reads
        // the global namespace alone, not the directives before it.
        s += "namespace A {\n";
        for k in 0..n {
            let _ = writeln!(s, "using namespace ::D{k};");
        }
        s += "}\nnamespace B {}\n";
        let u = parse(&s);
        let (src, dst) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
        let ds: Vec<DeclId> = u.ast.members(u.ns("A")).collect();
        let add: Vec<_> = ds.iter().map(|&m| (dst, m)).collect();
        let remove: Vec<_> = ds.iter().map(|&m| (src, m)).collect();
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        kiln_ast::ns_lookup::view_steps();
        let start = std::time::Instant::now();
        let r = lookup_in_namespace(&u.ast, dst, u.id("x0"), &cf).expect("answered");
        let e = start.elapsed();
        assert_eq!(r.found.len(), 1);
        (kiln_ast::ns_lookup::view_steps(), e)
    };
    let (s1, t1) = measure(1000);
    let (s2, t2) = measure(2000);
    let (s4, t4) = measure(4000);
    eprintln!(
        "directives moved: 1000 in {s1} steps ({t1:?}); 2000 in {s2} steps ({t2:?}); 4000 in {s4} steps ({t4:?})"
    );
    assert!(s1 >= 1000, "directives moved view_steps unexpectedly low for 1000: {s1}");
    assert!(
        s2 * 10 <= s1 * 25,
        "moving directives made the lookup superlinear (2x): {s2} steps for 2000 against {s1} for 1000"
    );
    assert!(
        s4 * 10 <= s1 * 50,
        "moving directives made the lookup superlinear (4x): {s4} steps for 4000 against {s1} for 1000"
    );
}

/// Moving n overloads of one name together costs a lookup of that name
/// work linear in n: the conflict test keys the declarations by
/// parameter-type-list instead of comparing them pairwise (which took
/// 0.7 s for 1,000 and 11 s for 4,000 in a debug build), and each moved
/// function's parameter types are checked against the names its own
/// declaration writes (the destination's adds indexed by name, not read
/// again for each). Counted in work units
/// (`kiln_ast::ns_lookup::view_steps`); wall time is printed only.
#[test]
fn counterfactual_overload_move_cost_is_linear() {
    let measure = |n: usize| {
        let mut s = String::new();
        for k in 0..n {
            let _ = writeln!(s, "struct S{k} {{}};");
        }
        s += "namespace A {\n";
        for k in 0..n {
            let _ = writeln!(s, "void f(S{k});");
        }
        s += "}\nnamespace B {}\n";
        let u = parse(&s);
        let (src, dst) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
        let fs: Vec<DeclId> = u.ast.members(u.ns("A")).collect();
        let add: Vec<_> = fs.iter().map(|&m| (dst, m)).collect();
        let remove: Vec<_> = fs.iter().map(|&m| (src, m)).collect();
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        kiln_ast::ns_lookup::view_steps();
        let start = std::time::Instant::now();
        let r = lookup_in_namespace(&u.ast, dst, u.id("f"), &cf).expect("answered");
        let e = start.elapsed();
        assert_eq!(r.found.len(), n);
        (kiln_ast::ns_lookup::view_steps(), e)
    };
    let (small, ts) = measure(500);
    let (large, tl) = measure(2000);
    println!("overloads moved: 500 in {small} steps ({ts:?}); 2000 in {large} steps ({tl:?})");
    // Linear: four times the work for four times the overloads (pairwise
    // comparison, or reading every add again per function, is sixteen).
    assert!(
        large <= small * 5,
        "moving overloads made the lookup superlinear: {large} steps for 2000 against {small} for 500"
    );
    // A using-declaration of n overloads moved next to another of n: the
    // destination's set is summarized by parameter-type-list too (pairwise,
    // 2,000 took 0.35 s).
    let using = |n: usize| {
        let mut s = String::new();
        for k in 0..n {
            let _ = writeln!(s, "struct S{k} {{}}; struct T{k} {{}};");
        }
        s += "namespace C {\n";
        for k in 0..n {
            let _ = writeln!(s, "void f(S{k});");
        }
        s += "}\nnamespace D {\n";
        for k in 0..n {
            let _ = writeln!(s, "void f(T{k});");
        }
        s += "}\nnamespace A { using C::f; }\nnamespace B { using D::f; }\n";
        let u = parse(&s);
        let (src, dst) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
        let ud: Vec<DeclId> = u.ast.members(u.ns("A")).collect();
        let add: Vec<_> = ud.iter().map(|&m| (dst, m)).collect();
        let remove: Vec<_> = ud.iter().map(|&m| (src, m)).collect();
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        kiln_ast::ns_lookup::view_steps();
        let start = std::time::Instant::now();
        let r = lookup_in_namespace(&u.ast, dst, u.id("f"), &cf).expect("answered");
        let e = start.elapsed();
        assert_eq!(r.found.len(), 2 * n);
        (kiln_ast::ns_lookup::view_steps(), e)
    };
    let (small, ts) = using(500);
    let (large, tl) = using(2000);
    println!("using sets: 500 in {small} steps ({ts:?}); 2000 in {large} steps ({tl:?})");
    assert!(
        large <= small * 5,
        "two using-declarations' sets compared superlinearly: {large} steps for 2000 against {small} for 500"
    );
}

/// An `extern "C"` or `export` block is not a declaration a view moves:
/// its members are listed instead (the block in `add` or `remove` is an
/// error, like a namespace).
#[test]
fn counterfactual_linkage_block_in_add_remove() {
    let u = parse("namespace A { extern \"C\" { void f(); } }\nnamespace B {}");
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let ls = u.member("A", DeclKind::LinkageSpec);
    let cf = NsCounterfactual { add: &[(b, ls)], ..Default::default() };
    assert_eq!(u.qe("B", "f", &cf), NsViewError::NamespaceInAddRemove(ls));
    let cf = NsCounterfactual { remove: &[(a, ls)], ..Default::default() };
    assert_eq!(u.qe("A", "f", &cf), NsViewError::NamespaceInAddRemove(ls));
    let fd = u.decl("A", "f");
    let cf = NsCounterfactual { add: &[(b, fd)], remove: &[(a, fd)], ..Default::default() };
    assert_eq!(u.qc("B", "f", &cf), "f@1 own");
}

/// A lookup walking many nominated namespaces reads only each one's own
/// `add`s: its cost does not grow with the adds to other namespaces
/// (before the adds were indexed by namespace, 4,000 adds and 1,000
/// using-directives took 1 s in a debug build). Counted in work units
/// (`kiln_ast::ns_lookup::view_steps`); wall time is printed only.
#[test]
fn counterfactual_closure_walk_cost_ignores_other_adds() {
    let mut s = String::new();
    for k in 0..1000 {
        let _ = writeln!(s, "namespace D{k} {{ int x{k}; }}");
    }
    s += "namespace N {\n";
    for k in 0..1000 {
        let _ = writeln!(s, "using namespace D{k};");
    }
    s += "}\nnamespace A {\n";
    for k in 0..4000 {
        let _ = writeln!(s, "void g{k}();");
    }
    s += "}\nnamespace B {}\n";
    let u = parse(&s);
    let (src, dst) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let gs: Vec<DeclId> = u.ast.members(u.ns("A")).collect();
    let measure = |n: usize| {
        let add: Vec<_> = gs[..n].iter().map(|&m| (dst, m)).collect();
        let remove: Vec<_> = gs[..n].iter().map(|&m| (src, m)).collect();
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        kiln_ast::ns_lookup::view_steps();
        let start = std::time::Instant::now();
        let r = lookup_in_namespace(&u.ast, NsRef::Real(u.ns("N")), u.id("zzz"), &cf);
        let e = start.elapsed();
        assert!(r.expect("answered").found.is_empty());
        (kiln_ast::ns_lookup::view_steps(), e)
    };
    let (small, ts) = measure(1000);
    let (large, tl) = measure(4000);
    println!("closure walk: 1000 adds: {small} steps ({ts:?}); 4000: {large} steps ({tl:?})");
    // The walk reads each namespace it visits and that namespace's own
    // adds (none here): the adds to `B` cost it nothing. (The view's
    // indexes read each add once, outside the walk.)
    assert_eq!(large, small, "the closure walk read the adds to another namespace");
    assert!(small >= 1001, "the walk visits `N` and its 1,000 namespaces: {small}");
}

/// [namespace.def.general]/2: a namespace re-homed or created where its
/// name is already declared would extend the namespace of that name
/// there (or, for any other declaration, be an error); the view does not
/// merge namespaces, so every lookup under it is refused (clang 19 on the
/// moved source finds `B::X::y` and `B::X::z` alike, `B::y` through an
/// inline `X`, and rejects `int X;` beside `namespace X`).
#[test]
fn counterfactual_namespace_into_same_name() {
    let refuse_all = |src: &str, mv: bool, probes: &[(&str, &str)]| {
        let u = parse(src);
        let b = NsRef::Real(u.ns("B"));
        let rehome = [(u.ns("A::X"), b)];
        let new = [NewNs { parent: b, name: u.sym("X"), inline: false }];
        let cf = if mv {
            NsCounterfactual { rehome_ns: &rehome, ..Default::default() }
        } else {
            NsCounterfactual { new_ns: &new, ..Default::default() }
        };
        for &(p, n) in probes {
            let r = u.view(NsRef::Real(u.ns(p)), u.id(n), &cf);
            assert!(matches!(r, Err(NsViewError::Unanswerable(_))), "{src} {p}::{n}: {r:?}");
        }
        if !mv {
            let r = u.view(NsRef::New(0), u.id("z"), &cf);
            assert!(matches!(r, Err(NsViewError::Unanswerable(_))), "{src} new X: {r:?}");
        }
    };
    let both = "namespace A { namespace X { int y; } } namespace B { namespace X { int z; } }";
    refuse_all(both, true, &[("B", "X"), ("B::X", "z"), ("A::X", "y"), ("A", "X")]);
    refuse_all(both, false, &[("B", "X"), ("B::X", "z")]);
    let inline =
        "namespace A { namespace X { int y; } } namespace B { inline namespace X { int z; } }";
    refuse_all(inline, true, &[("B", "y"), ("B", "z"), ("A::X", "y")]);
    let var = "namespace A { namespace X { int y; } } namespace B { int X; }";
    refuse_all(var, true, &[("B", "X"), ("A::X", "y")]);
    refuse_all(var, false, &[("B", "X")]);
    // Two namespaces re-homed or created under one name in one parent.
    let u = parse("namespace A { namespace X { int y; } } namespace B {} namespace C {}");
    let c = NsRef::Real(u.ns("C"));
    let new = [NewNs { parent: c, name: u.sym("X"), inline: false }];
    let rehome = [(u.ns("A::X"), c)];
    let cf = NsCounterfactual { new_ns: &new, rehome_ns: &rehome, ..Default::default() };
    assert_eq!(u.qe("C", "X", &cf), NsViewError::Unanswerable(u.ns("A::X")));
    let two = [
        NewNs { parent: c, name: u.sym("N"), inline: false },
        NewNs { parent: c, name: u.sym("N"), inline: false },
    ];
    let cf = NsCounterfactual { new_ns: &two, ..Default::default() };
    assert!(matches!(u.qe("C", "N", &cf), NsViewError::Unanswerable(_)));
    // An `add` of the name to the parent.
    let y = u.decl("A::X", "y");
    let new = [NewNs { parent: c, name: u.sym("y"), inline: false }];
    let cf = NsCounterfactual { new_ns: &new, add: &[(c, y)], ..Default::default() };
    assert_eq!(u.qe("C", "y", &cf), NsViewError::Unanswerable(y));
    // A free name: answered.
    let cf = NsCounterfactual { rehome_ns: &rehome, ..Default::default() };
    assert_eq!(u.qc("C", "X", &cf), "X@1 own");
    assert_eq!(u.qc("A", "X", &cf), "");
}

/// A namespace definition in `Ap` can extend a namespace first declared
/// in its inline `A`. The view may not treat those as distinct namespaces
/// just because the new one was requested under `A` ([namespace.def.general]/2).
#[test]
fn counterfactual_new_namespace_overlaps_inline_ancestor() {
    let src = "namespace Ap { inline namespace A { void g(); } }\n\
               namespace Ap { namespace N { void h(int); void h(long); } }";
    for inline in [true, false] {
        let source =
            if inline { src.to_owned() } else { src.replace("inline namespace", "namespace") };
        let unit = parse(&source);
        let ancestor = unit.ns("Ap");
        let inline_parent = unit.ns("Ap::A");
        let existing = unit.ns("Ap::N");
        let moved_fn = unit.decl("Ap::A", "g");
        let new_ns =
            [NewNs { parent: NsRef::Real(inline_parent), name: unit.sym("N"), inline: false }];
        let cf = NsCounterfactual {
            new_ns: &new_ns,
            add: &[(NsRef::New(0), moved_fn)],
            remove: &[(NsRef::Real(inline_parent), moved_fn)],
            ..Default::default()
        };
        assert_eq!(unit.qi("Ap", "N"), "N@2 own");
        for rewrite in moved_sources(&unit, &cf).expect("both extreme placements") {
            let pasted = parse(&rewrite);
            let direct = pasted.ns("Ap::N");
            let nested = pasted.ns("Ap::A::N");
            let count = |scope, name| {
                lookup_in_namespace(
                    &pasted.ast,
                    NsRef::Real(scope),
                    pasted.id(name),
                    &NsCounterfactual::NONE,
                )
                .unwrap()
                .found
                .len()
            };
            assert_eq!(direct == nested, inline, "{rewrite}");
            assert_eq!(count(pasted.ns("Ap"), "N"), 1);
            assert_eq!(count(nested, "g"), 1);
            assert_eq!(count(direct, "h"), 2);
            assert_eq!(count(nested, "h"), if inline { 2 } else { 0 });
        }
        if inline {
            kiln_ast::ns_lookup::view_tally();
            let answer = lookup_in_namespace(&unit.ast, NsRef::Real(ancestor), unit.id("N"), &cf);
            let used = kiln_ast::ns_lookup::view_tally();
            assert_eq!(answer, Err(NsViewError::InlineNamespaceCollision(existing)));
            assert!(used.iter().any(|&(rule, _)| rule == "-L1:inline-ancestor"), "{used:?}");
        } else {
            assert_eq!(unit.qc("Ap", "N", &cf), "N@2 own");
            assert_eq!(unit.qr(NsRef::New(0), "g", &cf), "g@1 own");
        }
    }
}

#[test]
fn moved_sources_open_nested_new_namespaces_at_both_extremes() {
    let u = parse(
        "namespace A { void /*first*/ f(); void /*second*/ f(); }\n\
         namespace B { int begin; }\n\
         namespace B { int end; }",
    );
    let (a, b) = (u.ns("A"), u.ns("B"));
    let mut fs: Vec<_> = u.ast.redecls_of(u.decl("A", "f")).collect();
    fs.sort_unstable();
    let [first, second] = fs[..] else { panic!("two declarations") };
    let new_ns = [
        NewNs { parent: NsRef::New(1), name: u.sym("Child"), inline: true },
        NewNs { parent: NsRef::Real(b), name: u.sym("Outer"), inline: false },
    ];
    let cf = NsCounterfactual {
        new_ns: &new_ns,
        add: &[(NsRef::New(0), second), (NsRef::New(0), first)],
        remove: &[(NsRef::Real(a), first), (NsRef::Real(a), second)],
        ..Default::default()
    };
    let placements = moved_sources(&u, &cf).expect("all openings");
    assert_eq!(placements.len(), 4);
    let (early, late) = (&placements[0], &placements[1]);
    assert!(early.find("namespace Outer").unwrap() < early.find("int begin").unwrap());
    assert!(late.find("int end").unwrap() < late.find("namespace Outer").unwrap());
    for moved in placements {
        assert!(moved.find("/*first*/").unwrap() < moved.find("/*second*/").unwrap());
        let m = parse(&moved);
        let ns = m.ns("B::Outer::Child");
        assert!(m.ast.decls.namespace(ns).unwrap().is_inline());
        let found = m.decl("B::Outer::Child", "f");
        assert!(m.decl_text(found).contains("/*second*/"));
        assert_eq!(m.qi("A", "f"), "");
    }
    assert_eq!(u.qc("B", "Outer", &cf), "new:Outer own");
    assert_eq!(u.qr(NsRef::New(1), "Child", &cf), "new:Child own");
    assert_eq!(u.qr(NsRef::New(1), "f", &cf), "f@1 inline(new:Child)");
    assert_eq!(u.qr(NsRef::New(0), "f", &cf), "f@1 own");
}

#[test]
fn moved_sources_keep_the_paste_when_it_starts_at_the_cut() {
    let u = parse("namespace A{void g();}");
    let a = NsRef::Real(u.ns("A"));
    let g = u.decl("A", "g");
    let new_ns = [NewNs { parent: a, name: u.sym("Fresh"), inline: false }];
    let cf = NsCounterfactual {
        new_ns: &new_ns,
        add: &[(NsRef::New(0), g)],
        remove: &[(a, g)],
        ..Default::default()
    };
    for moved in moved_sources(&u, &cf).expect("both extreme placements") {
        let m = parse(&moved);
        assert_eq!(m.qi("A", "g"), "");
        assert!(m.qi("A::Fresh", "g").ends_with(" own"), "{moved}");
    }
    harness_take();
    assert_eq!(u.qr(NsRef::New(0), "g", &cf), "g@1 own");
    let counts = harness_take();
    assert_eq!(counts.matched_new_ns, 2, "{counts:?}");
}

/// [dcl.type.elab]: before the global `Plain`, the moved parameter
/// introduces a declaration of `Fresh::Plain` that the moved class then
/// redeclares. After the global `Plain`, only the moved class declares
/// `Fresh::Plain`. The answer must account for every allowed paste.
#[test]
fn counterfactual_elaborated_tag_can_change_a_moved_class_declaration_set() {
    for (src, counts, refuses) in [
        (
            "struct Plain {}; namespace A { void f(struct Plain*); struct Plain { int x; }; }",
            [2, 1],
            true,
        ),
        (
            "struct Different {}; namespace A { void f(struct Different*); struct Plain { int x; }; }",
            [1, 1],
            false,
        ),
    ] {
        let unit = parse(src);
        let origin = NsRef::Real(unit.ns("A"));
        let function = unit.decl("A", "f");
        let plain = unit.decl("A", "Plain");
        let fresh = NsRef::New(0);
        let new_ns =
            [NewNs { parent: NsRef::Real(unit.ast.tu), name: unit.sym("Fresh"), inline: false }];
        let cf = NsCounterfactual {
            new_ns: &new_ns,
            add: &[(fresh, function), (fresh, plain)],
            remove: &[(origin, function), (origin, plain)],
            ..Default::default()
        };
        for (moved, count) in
            moved_sources(&unit, &cf).expect("both placements").into_iter().zip(counts)
        {
            let pasted = parse(&moved);
            let lookup = lookup_in_namespace(
                &pasted.ast,
                NsRef::Real(pasted.ns("Fresh")),
                pasted.id("Plain"),
                &NsCounterfactual::NONE,
            )
            .unwrap();
            let [NsFound { decl: NsRef::Real(decl), how: NsHow::Own }] = lookup.found.as_slice()
            else {
                panic!("expected the moved Plain, got {lookup:?}");
            };
            assert_eq!(pasted.ast.redecls_of(*decl).count(), count, "{moved}");
        }
        if refuses {
            kiln_ast::ns_lookup::view_tally();
            let answer = lookup_in_namespace(&unit.ast, fresh, unit.id("Plain"), &cf);
            let used = kiln_ast::ns_lookup::view_tally();
            assert!(matches!(answer, Err(NsViewError::Unanswerable(_))), "{answer:?}");
            assert!(used.iter().any(|&(rule, _)| rule == "-layout:elaborated-tag"), "{used:?}");
        } else {
            harness_take();
            assert_eq!(unit.qr(fresh, "Plain", &cf), "Plain@1 own");
            let comparisons = harness_take();
            assert_eq!(comparisons.matched_new_ns, 2, "{comparisons:?}");
        }
    }
}

/// [dcl.type.elab]/3: an early paste can introduce a tag in an
/// existing namespace before the tag reference can find its original
/// declaration. An inline destination also contributes the tag to
/// qualified lookup in its parent.
#[test]
fn counterfactual_early_paste_can_introduce_a_tag_in_an_existing_namespace() {
    for (src, destination, queries, counts) in [
        (
            "namespace T { void k(); } struct Plain {}; \
             namespace S { void f(struct Plain*); } namespace T {}",
            "T",
            &["T"][..],
            [1, 0],
        ),
        (
            "namespace P { inline namespace T { void k(); } } struct Plain {}; \
             namespace S { void f(struct Plain*); }",
            "P::T",
            &["P", "P::T"][..],
            [1, 1],
        ),
        (
            "struct Plain; namespace T { void k(); } struct Plain {}; \
             namespace S { void f(struct Plain*); } namespace T {}",
            "T",
            &["T"][..],
            [0, 0],
        ),
    ] {
        let unit = parse(src);
        let source = NsRef::Real(unit.ns("S"));
        let target = NsRef::Real(unit.ns(destination));
        let function = unit.decl("S", "f");
        let cf = NsCounterfactual {
            add: &[(target, function)],
            remove: &[(source, function)],
            ..Default::default()
        };
        for (rewrite, count) in
            moved_sources(&unit, &cf).expect("both placements").into_iter().zip(counts)
        {
            let pasted = parse(&rewrite);
            for scope in queries {
                let found = lookup_in_namespace(
                    &pasted.ast,
                    NsRef::Real(pasted.ns(scope)),
                    pasted.id("Plain"),
                    &NsCounterfactual::NONE,
                )
                .unwrap();
                assert_eq!(found.found.len(), count, "{scope} in {rewrite}");
            }
        }
        for scope in queries {
            if counts[0] != 0 {
                kiln_ast::ns_lookup::view_tally();
                let at = NsRef::Real(unit.ns(scope));
                let answer = lookup_in_namespace(&unit.ast, at, unit.id("Plain"), &cf);
                let used = kiln_ast::ns_lookup::view_tally();
                assert!(matches!(answer, Err(NsViewError::Unanswerable(_))), "{scope}: {answer:?}");
                assert!(used.iter().any(|&(rule, _)| rule == "-layout:elaborated-tag"), "{used:?}");
            } else {
                assert_eq!(unit.qc(scope, "Plain", &cf), "");
            }
        }
    }
}

/// A destination or query in the tag-placement cases.
#[derive(Clone, Copy)]
enum TagProbeScope {
    R(&'static str),
    N(u32),
}

impl TagProbeScope {
    fn resolve(self, unit: &Unit) -> NsRef {
        match self {
            Self::R(path) => NsRef::Real(unit.ns(path)),
            Self::N(index) => NsRef::New(index),
        }
    }
}

/// Check the refusal at the queried name and compare any answer with
/// both pasted programs. Earlier ordinary declarations provide controls.
fn tag_visibility_probe(
    label: &str,
    src: &str,
    namespaces: &[(TagProbeScope, &str, bool)],
    moves: &[(&str, &str, TagProbeScope)],
    queries: &[(TagProbeScope, &str)],
) {
    let unit = parse(src);
    let new_ns: Vec<_> = namespaces
        .iter()
        .map(|&(parent, name, inline)| NewNs {
            parent: parent.resolve(&unit),
            name: unit.sym(name),
            inline,
        })
        .collect();
    let mut add = Vec::new();
    let mut remove = Vec::new();
    for &(from, name, to) in moves {
        let decl = unit.decl(from, name);
        remove.push((NsRef::Real(unit.ns(from)), decl));
        add.push((to.resolve(&unit), decl));
    }
    let cf = NsCounterfactual { new_ns: &new_ns, add: &add, remove: &remove, ..Default::default() };
    let live = matches!(
        label,
        "D1_dir_in_T"
            | "D2_dir_global"
            | "D4_dir_inline_child"
            | "D5_dir_transitive_later"
            | "E2_encl_dir_later"
            | "F1_friend_first"
            | "F3_friend_inline_child"
            | "M1_macro"
            | "M2_macro_newns"
            | "M3_macro_arg"
    );
    if live {
        let path = match moves[0].2 {
            TagProbeScope::R(path) => path.to_owned(),
            TagProbeScope::N(index) => {
                let (TagProbeScope::R(parent), name, _) = namespaces[index as usize] else {
                    panic!("{label}: this case needs one real parent");
                };
                format!("{parent}::{name}")
            }
        };
        let sources = moved_sources(&unit, &cf).expect("spellable probe");
        let early = &sources[0];
        let pasted = parse(early);
        let at = NsRef::Real(pasted.ns(&path));
        let found =
            lookup_in_namespace(&pasted.ast, at, pasted.id("Plain"), &NsCounterfactual::NONE)
                .expect("plain lookup");
        assert!(found.found.iter().any(|entry| entry.how == NsHow::Own), "{label}: {early}");
    }
    for &(scope, name) in queries {
        let namespace = scope.resolve(&unit);
        let id = unit.id(name);
        let require_refusal = live || label.starts_with('D') || label.starts_with('M');
        kiln_ast::ns_lookup::view_tally();
        let result = lookup_in_namespace(&unit.ast, namespace, id, &cf);
        let used = kiln_ast::ns_lookup::view_tally();
        if require_refusal {
            assert!(matches!(result, Err(NsViewError::Unanswerable(_))), "{label}: {result:?}");
            assert!(
                used.iter().any(|&(rule, _)| rule == "-layout:elaborated-tag"),
                "{label}: {used:?}"
            );
        }
        if matches!(
            label,
            "F2_friend_then_fwd_ctrl"
                | "I2_inline_parent_ctrl"
                | "N1_nested_ctrl"
                | "E1_encl_ctrl"
                | "L1_linkage_ctrl"
        ) {
            assert!(result.is_ok(), "{label}: {result:?}");
        }
        assert_view_matches_move(&unit, &cf, namespace, id);
    }
}

#[test]
#[allow(clippy::too_many_lines)] // The review cases form one table.
fn counterfactual_tag_visibility_placement_probes() {
    use TagProbeScope::*;
    let mv = |f: &'static str, t: &'static str| [(f, "f", R(t))];
    let tq = |t: &'static str| [(R(t), "Plain")];
    // Round-1 repros (should refuse now).
    tag_visibility_probe(
        "R1_plain",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    tag_visibility_probe(
        "R1_inline",
        "namespace P { inline namespace T { void k(); } }\nstruct Plain {};\nnamespace S { void f(struct Plain*); }\n",
        &[],
        &mv("S", "P::T"),
        &[(R("P"), "Plain"), (R("P::T"), "Plain")],
    );
    // 1. using-directive in a later opening of T makes U::Plain visible only at the end.
    tag_visibility_probe(
        "D1_dir_in_T",
        "namespace U { struct Plain {}; }\nnamespace T { void k(); }\nnamespace T { using namespace U; }\nnamespace S { using namespace U; void f(struct Plain*); }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 2. using-directive at global scope after T's first opening.
    tag_visibility_probe(
        "D2_dir_global",
        "namespace U { struct Plain {}; }\nnamespace T { void k(); }\nusing namespace U;\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 3. tag first declared as a hidden friend before T.
    tag_visibility_probe(
        "F1_friend_first",
        "struct Host { friend struct Plain; };\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 4. elaborated tag behind a macro.
    tag_visibility_probe(
        "M1_macro",
        "#define PL struct Plain\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(PL*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 5. default argument.
    tag_visibility_probe(
        "A1_default_arg",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(int = sizeof(struct Plain*)); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 6. return type.
    tag_visibility_probe(
        "A2_return",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { struct Plain* f(); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 6b. trailing return type.
    tag_visibility_probe(
        "A2b_trailing",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { auto f() -> struct Plain*; }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 7. template parameter default.
    tag_visibility_probe(
        "A3_tparam_default",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { template<class X = struct Plain> void f(); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 8. NTTP type.
    tag_visibility_probe(
        "A4_nttp",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { template<struct Plain* P> void f(); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 8b. noexcept / requires clause.
    tag_visibility_probe(
        "A5_requires",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { template<class X> requires (sizeof(struct Plain*) > 0) void f(); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    tag_visibility_probe(
        "A6_noexcept",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { void f() noexcept(sizeof(struct Plain*) > 0); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 9. inline parent destination: tag declared after P's first opening.
    tag_visibility_probe(
        "I1_inline_parent",
        "namespace P { void k(); inline namespace T { } }\nstruct Plain {};\nnamespace S { void f(struct Plain*); }\n",
        &[],
        &mv("S", "P"),
        &[(R("P"), "Plain"), (R("P::T"), "Plain")],
    );
    // 9b. inline parent, tag before P (control: should answer, no hazard).
    tag_visibility_probe(
        "I2_inline_parent_ctrl",
        "struct Plain {};\nnamespace P { void k(); inline namespace T { } }\nnamespace S { void f(struct Plain*); }\n",
        &[],
        &mv("S", "P"),
        &[(R("P"), "Plain"), (R("P::T"), "Plain")],
    );
    // 9c. inline child of P appears in a later opening and declares Plain.
    tag_visibility_probe(
        "I3_inline_later_tag",
        "struct Plain {};\nnamespace P { void k(); }\nnamespace P { inline namespace T { struct Plain; } }\nnamespace S { void f(struct Plain*); }\n",
        &[],
        &mv("S", "P"),
        &[(R("P"), "Plain")],
    );
    // 10. nested destination A::B, tag in A before B (control) and after B.
    tag_visibility_probe(
        "N1_nested_ctrl",
        "namespace A { void k0(); }\nnamespace A { struct Plain {}; namespace B { void k(); } namespace S { void f(struct Plain*); } }\n",
        &[],
        &mv("A::S", "A::B"),
        &tq("A::B"),
    );
    tag_visibility_probe(
        "N2_nested_after",
        "namespace A { namespace B { void k(); } struct Plain {}; namespace S { void f(struct Plain*); } namespace B { } }\n",
        &[],
        &mv("A::S", "A::B"),
        &[(R("A::B"), "Plain"), (R("A"), "Plain")],
    );
    // 11. enclosing namespace tag before T (control).
    tag_visibility_probe(
        "E1_encl_ctrl",
        "namespace E { struct Plain {}; namespace T { void k(); } namespace S { void f(struct Plain*); } }\n",
        &[],
        &mv("E::S", "E::T"),
        &tq("E::T"),
    );
    // 11b. enclosing tag before T, but E's using-directive to tag namespace is later
    tag_visibility_probe(
        "E2_encl_dir_later",
        "namespace U { struct Plain {}; }\nnamespace E { namespace T { void k(); } using namespace U; namespace S { void f(struct Plain*); } namespace T { } }\n",
        &[],
        &mv("E::S", "E::T"),
        &tq("E::T"),
    );
    // 12. carrier: Plain first introduced by a member of a class before T (control).
    tag_visibility_probe(
        "C1_carrier_ctrl",
        "struct Host { struct Plain* p; };\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 12b. carrier is a friend function parameter.
    tag_visibility_probe(
        "C2_friend_fn_param",
        "struct Host { friend void h(struct Plain*); };\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 12c. first declared by elaborated in a retained template param default before T.
    tag_visibility_probe(
        "C3_tparam_first",
        "template<class X = struct Plain> void g();\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 13. using-declaration brought in after T's first opening (refuse expected).
    tag_visibility_probe(
        "U1_usingdecl_later",
        "namespace U { struct Plain {}; }\nnamespace T { void k(); }\nusing U::Plain;\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 13b. using-declaration of Plain inside T, later opening.
    tag_visibility_probe(
        "U2_usingdecl_in_T",
        "namespace U { struct Plain {}; }\nnamespace T { void k(); }\nnamespace T { using U::Plain; }\nnamespace S { using U::Plain; void f(struct Plain*); }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 14. tag first declared before T, but only inside a linkage block (control).
    tag_visibility_probe(
        "L1_linkage_ctrl",
        "extern \"C++\" { struct Plain {}; }\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 15. TU destination.
    tag_visibility_probe(
        "TU1",
        "struct Plain {};\nnamespace S { void f(struct Plain*); }\n",
        &[],
        &[("S", "f", R(""))],
        &tq(""),
    );
    // 16. destination via nested-namespace-definition opening.
    tag_visibility_probe(
        "ND1",
        "namespace A::T { void k(); }\nnamespace A { struct Plain {}; namespace S { void f(struct Plain*); } }\n",
        &[],
        &mv("A::S", "A::T"),
        &[(R("A::T"), "Plain"), (R("A"), "Plain")],
    );
    // 17. inline-child destination with tag in parent declared after child's first opening but before... (P2)
    tag_visibility_probe(
        "I4_inline_child_parent_tag",
        "namespace P { inline namespace T { void k(); } struct Plain {}; namespace S { void f(struct Plain*); } }\n",
        &[],
        &mv("P::S", "P::T"),
        &[(R("P"), "Plain"), (R("P::T"), "Plain")],
    );
    // 18. moved class with member using elaborated tag, existing dest.
    tag_visibility_probe(
        "K1_class_member",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { struct C { struct Plain* p; }; }\nnamespace T { }\n",
        &[],
        &[("S", "C", R("T"))],
        &tq("T"),
    );
    // 19. Two tags: Plain is reached through an unnamed namespace declared after T.
    tag_visibility_probe(
        "Q1_unnamed_later",
        "namespace T { void k(); }\nnamespace { struct Plain {}; }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    tag_visibility_probe(
        "Q2_unnamed_before",
        "namespace { struct Plain {}; }\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 20. inline namespace of TU holding Plain, opened before T, extended after
    tag_visibility_probe(
        "Q3_inline_tu_before",
        "inline namespace V { struct Plain; }\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    // 21. Plain first declared in a namespace V that becomes reachable via a directive declared BEFORE T, but the namespace V opening that holds Plain comes after T.
    tag_visibility_probe(
        "Q4_dir_before_tag_after",
        "namespace V { }\nusing namespace V;\nnamespace T { void k(); }\nnamespace V { struct Plain {}; }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
}

#[test]
#[allow(clippy::too_many_lines)] // The review cases form one table.
fn counterfactual_tag_visibility_macro_and_friend_probes() {
    use TagProbeScope::*;
    let mv = |f: &'static str, t: &'static str| [(f, "f", R(t))];
    let tq = |t: &'static str| [(R(t), "Plain")];
    tag_visibility_probe(
        "M2_macro_newns",
        "#define PL struct Plain\nnamespace B { void k(); }\nstruct Plain {};\nnamespace S { void f(PL*); }\n",
        &[(R("B"), "Fresh", false)],
        &[("S", "f", N(0))],
        &[(N(0), "Plain")],
    );
    tag_visibility_probe(
        "M3_macro_arg",
        "#define ID(x) x\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(ID(struct Plain)*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    tag_visibility_probe(
        "M4_macro_whole",
        "#define DECL void f(struct Plain*)\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { DECL; }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    tag_visibility_probe(
        "F2_friend_then_fwd_ctrl",
        "struct Host { friend struct Plain; };\nstruct Plain;\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    tag_visibility_probe(
        "F3_friend_inline_child",
        "struct Host { friend struct Plain; };\nnamespace P { inline namespace T { void k(); } }\nstruct Plain {};\nnamespace S { void f(struct Plain*); }\n",
        &[],
        &mv("S", "P::T"),
        &[(R("P"), "Plain"), (R("P::T"), "Plain")],
    );
    tag_visibility_probe(
        "D3_dir_before_ctrl",
        "namespace U { struct Plain {}; }\nusing namespace U;\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
    tag_visibility_probe(
        "D4_dir_inline_child",
        "namespace U { struct Plain {}; }\nnamespace P { inline namespace T { void k(); } }\nusing namespace U;\nnamespace S { void f(struct Plain*); }\n",
        &[],
        &mv("S", "P::T"),
        &[(R("P"), "Plain"), (R("P::T"), "Plain")],
    );
    tag_visibility_probe(
        "D5_dir_transitive_later",
        "namespace U { struct Plain {}; }\nnamespace W { }\nusing namespace W;\nnamespace T { void k(); }\nnamespace W { using namespace U; }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        &[],
        &mv("S", "T"),
        &tq("T"),
    );
}

/// [namespace.unnamed]/1: an unnamed namespace's implicit using-directive
/// is its parent's, so re-homing it would move the directive too, which
/// the view does not model: refused (clang 19 on the moved source: `A`
/// has no member `x`, `B::x` is found), as is creating one.
#[test]
fn counterfactual_unnamed_namespace_layout() {
    let u = parse("namespace A { namespace { int x; } } namespace B {}");
    let anon = u.ns("A::");
    let b = NsRef::Real(u.ns("B"));
    let cf = NsCounterfactual { rehome_ns: &[(anon, b)], ..Default::default() };
    assert_eq!(u.qe("A", "x", &cf), NsViewError::Unanswerable(anon));
    assert_eq!(u.qe("B", "x", &cf), NsViewError::Unanswerable(anon));
    let new = [NewNs { parent: b, name: u.sym(""), inline: false }];
    let cf = NsCounterfactual { new_ns: &new, ..Default::default() };
    assert_eq!(u.qe("B", "x", &cf), NsViewError::Unanswerable(u.ns("B")));
}

/// The lookups of `names` in `A` and `B` after the declarations of `A`
/// named `moved` move to `B` (each rendered, or `!` when refused).
fn move_names(src: &str, moved: &[&str], names: &[&str]) -> Vec<String> {
    let u = parse(src);
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let ds: Vec<DeclId> = moved.iter().map(|n| u.decl("A", n)).collect();
    let add: Vec<_> = ds.iter().map(|&d| (b, d)).collect();
    let remove: Vec<_> = ds.iter().map(|&d| (a, d)).collect();
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let mut out = Vec::new();
    for ns in [a, b] {
        for &n in names {
            out.push(match u.view(ns, u.id(n), &cf) {
                Ok(r) => u.render(&r, &cf),
                Err(NsViewError::Unanswerable(_)) => "!".to_owned(),
                Err(e) => panic!("{src}: {e:?}"),
            });
        }
    }
    out
}

/// [basic.scope.pdecl]/7, [dcl.type.elab]/3: a class first named by an
/// elaborated-type-specifier in a declaration (a member's type, a
/// parameter, a variable, a friend's parameter, inside a class template)
/// is declared in the declaration's namespace and moves with the
/// declaration's text: the lookups of its name in both namespaces are
/// refused unless it moves too (clang 19 on the moved source finds
/// `B::Impl` and `B::E`, and not `A::Impl` or `A::E`). An
/// elaborated-type-specifier naming a class declared before it may name
/// nothing from the new place and declare a class there: refused in the
/// destination (clang 19 finds `B::Impl` and still `A::Impl`); one that
/// names a class of an enclosing namespace is answered.
#[test]
fn counterfactual_move_carries_elaborated_names() {
    let cls = "namespace A { struct C { struct Impl* p; void m(class E*); }; } namespace B {}";
    assert_eq!(move_names(cls, &["C"], &["Impl", "E", "C"]), ["!", "!", "", "!", "!", "C@1 own"]);
    assert_eq!(
        move_names(cls, &["C", "Impl", "E"], &["Impl", "E"]),
        ["", "", "Impl@1 own", "E@1 own"]
    );
    for (src, carrier) in [
        ("namespace A { void f(struct E*); } namespace B {}", "f"),
        ("namespace A { struct E* p; } namespace B {}", "p"),
        ("namespace A { struct S {} s; } namespace B {}", "s"),
        ("namespace A { typedef struct E* P; } namespace B {}", "P"),
        ("namespace A { struct C { friend void f(struct E*); }; } namespace B {}", "C"),
        ("namespace A { template <class T> struct C { struct E* p; }; } namespace B {}", "C"),
        ("namespace A { extern \"C++\" { struct C { struct E* p; }; } } namespace B {}", "C"),
    ] {
        let tag = if carrier == "s" { "S" } else { "E" };
        assert_eq!(move_names(src, &[carrier], &[tag]), ["!", "!"], "{src}");
        // The class moved alone, without what declares it.
        let mv = move_names(src, &[tag], &[tag]);
        assert_eq!(mv, ["!", "!"], "{src}");
        let both = move_names(src, &[carrier, tag], &[tag]);
        assert_eq!(both, [String::new(), format!("{tag}@1 own")], "{src}");
    }
    // The name is unstable for the whole view because the paste can
    // introduce B::Impl. Both namespace queries refuse it.
    let before = "namespace A { struct Impl; struct C { struct Impl* p; }; } namespace B {}";
    assert_eq!(move_names(before, &["C"], &["Impl", "C"]), ["!", "", "!", "C@1 own"]);
    // Inside a function body: a local class if anything, not `B`'s.
    let body = "namespace A { struct Impl; void f() { struct Impl* p; } } namespace B {}";
    assert_eq!(move_names(body, &["f"], &["Impl"]), ["Impl@1 own", ""]);
    // A class of an enclosing namespace is found from `B` too.
    let global = "struct G; namespace A { struct C { G* g; }; } namespace B {}";
    assert_eq!(move_names(global, &["C"], &["G"]), ["", ""]);
    // A keyword-free name cannot add a tag to B.
    let own = "namespace A { struct T; void f(T*); } namespace B {}";
    assert_eq!(move_names(own, &["f"], &["T", "f"]), ["T@1 own", "", "", "f@1 own"]);
}

/// [temp.expl.spec]/2, [temp.explicit]/3, [temp.deduct.guide]/3: an
/// explicit specialization or instantiation of a member of a class
/// template's specialization, and a deduction guide, written in the
/// namespace the template leaves, are left behind: a partial move (clang
/// 19 on the moved source: "no template named 'C'"). With the guide moved
/// along, the template is answered.
#[test]
fn counterfactual_move_class_template_member_declarations() {
    for src in [
        "namespace A { template <class T> struct C { void m(); };
                       template <> void C<int>::m() {} }
         namespace B {}",
        "namespace A { template <class T> struct C { struct D; };
                       template <> struct C<int>::D {}; }
         namespace B {}",
        "namespace A { template <class T> struct C { static int v; };
                       template <> int C<int>::v = 1; }
         namespace B {}",
        "namespace A { template <class T> struct C { void m() {} };
                       template void C<int>::m(); }
         namespace B {}",
        "namespace A { template <class T> struct C { template <class U> void g(U) {} };
                       template <> template <> void C<int>::g(int) {} }
         namespace B {}",
        "namespace A { template <class T> struct C { C(T); }; C(int) -> C<int>; }
         namespace B {}",
    ] {
        assert!(refused(&move_c(src, "C")), "{src}");
    }
    // The guide moved too: answered. (A member's explicit specialization
    // is a class member, which the view cannot move, like a member
    // defined outside its class.)
    let src = "namespace A { template <class T> struct C { C(T); }; C(int) -> C<int>; }
               namespace B {}";
    let u = parse(src);
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let (class, guide) = (u.decl("A", "C"), u.member("A", DeclKind::CXXDeductionGuide));
    let cf = NsCounterfactual {
        add: &[(b, class), (b, guide)],
        remove: &[(a, class), (a, guide)],
        ..Default::default()
    };
    assert_eq!(u.qc("B", "C", &cf), "C@1 own");
}

/// [dcl.meaning.general]/3.5, [basic.link]/7: a block-scope function or
/// `extern` variable declaration binds its name in the innermost
/// enclosing namespace, so a declaration moved there conflicts with it
/// (clang 19: "functions that differ only in their return type") or
/// redeclares it: refused. One of another name changes nothing.
#[test]
fn counterfactual_move_meets_block_scope_externs() {
    for src in [
        "namespace A { int f(int); } namespace B { void g() { extern void f(int); } }",
        "namespace A { int f(int); } namespace B { void g() { extern int f(int); } }",
        "namespace A { int f; } namespace B { void g() { extern int f; } }",
        "namespace A { int f(int); } namespace B { struct S { void g() { extern void f(int); } }; }",
    ] {
        assert_eq!(move_names(src, &["f"], &["f"]), ["", "!"], "{src}");
    }
    let other = "namespace A { int f(int); } namespace B { void g() { extern void h(int); } }";
    assert_eq!(move_names(other, &["f"], &["f"]), ["", "f@1 own"]);
}

/// [basic.scope.hiding]/2: a class or enumeration and a variable,
/// function, function template or enumerator of one name coexist (the
/// type hidden; clang 19 accepts the moved source), so such a move is
/// answered, both reported; against a typedef, another class, or (a
/// class template, a function template) any other kind it is refused
/// (clang 19: "redefinition of 'C' as different kind of symbol").
#[test]
fn counterfactual_move_class_beside_hiding_name() {
    for (src, moved, both) in [
        ("namespace A { struct C {}; }\nnamespace B { int C; }", "C", "C@2 own; C@1 own"),
        ("namespace A { struct C {}; }\nnamespace B { void C(); }", "C", "C@2 own; C@1 own"),
        ("namespace A { struct C {}; }\nnamespace B { enum { C }; }", "C", "C@2 own; C@1 own"),
        ("namespace A { int C; }\nnamespace B { struct C {}; }", "C", "C@2 own; C@1 own"),
    ] {
        assert_eq!(move_names(src, &[moved], &[moved]), ["", both], "{src}");
    }
    for src in [
        "namespace A { struct C {}; }\nnamespace B { typedef int C; }",
        "namespace A { struct C {}; }\nnamespace B { enum C {}; }",
        "namespace A { template <class T> struct C {}; }\nnamespace B { int C; }",
        "namespace A { template <class T> void C(T); }\nnamespace B { enum E { C }; }",
    ] {
        assert_eq!(move_names(src, &["C"], &["C"]), ["", "!"], "{src}");
    }
}

/// Deterministic work count (`kiln_ast::ns_lookup::view_steps`) and
/// informational wall time of `f()`, asserting `f() == n`.
fn measure_view_steps(f: &dyn Fn() -> usize, n: usize) -> (u64, std::time::Duration) {
    kiln_ast::ns_lookup::view_steps();
    let start = std::time::Instant::now();
    assert_eq!(f(), n);
    let elapsed = start.elapsed();
    (kiln_ast::ns_lookup::view_steps(), elapsed)
}

/// Best-of-three minimum wall time and deterministic `view_steps` of `f()`,
/// asserting `f() == n` and identical step counts across all three runs.
fn best_of_three_view_steps(f: &dyn Fn() -> usize, n: usize) -> (u64, std::time::Duration) {
    let mut best = std::time::Duration::MAX;
    let mut steps = None;
    for _ in 0..3 {
        let (s, d) = measure_view_steps(f, n);
        if let Some(prev) = steps {
            assert_eq!(s, prev, "view_steps must be deterministic across repeated runs");
        }
        steps = Some(s);
        best = best.min(d);
    }
    (steps.unwrap(), best)
}

/// A plain lookup through n using-directives (a star: one namespace
/// nominating n namespaces that each declare the name) or along a chain
/// of n costs work linear in n: each found declaration's directive comes
/// from one index of the namespace's directives by target, and each
/// path from a map of the walk's parents (both were linear scans, 1.2 s
/// for a star of 4,000 in a debug build). `ns_closure` along the chain
/// returns n paths of up to n namespaces: quadratic in n, its output's
/// size (it was cubic: 76 s for 4,000).
///
/// Primary guards use deterministic work units (`kiln_ast::ns_lookup::view_steps`),
/// catching superlinear regressions in the counted directive, closure, index,
/// and parent-chain loops regardless of runner load. A coarse best-of-three
/// wall-clock backstop (n=500 vs n=8000) catches uncounted quadratic/cubic
/// regressions (such as replacing a hash-map lookup with a linear scan) while
/// leaving wide headroom against shared-runner load.
#[test]
fn directive_lookup_cost_is_linear() {
    let star = |n: usize| {
        let mut s = String::new();
        for k in 0..n {
            let _ = writeln!(s, "namespace D{k} {{ int x; }}");
        }
        s += "namespace A {\n";
        for k in 0..n {
            let _ = writeln!(s, "using namespace ::D{k};");
        }
        s += "}\n";
        let u = parse(&s);
        let a = NsRef::Real(u.ns("A"));
        let f = || lookup_in_namespace(&u.ast, a, u.id("x"), &NsCounterfactual::NONE).unwrap();
        best_of_three_view_steps(&|| f().found.len(), n)
    };
    let chain = |n: usize, closure: bool| {
        let mut s = String::new();
        for k in 0..n {
            let _ = writeln!(s, "namespace D{k} {{}}");
        }
        for k in 0..n - 1 {
            let _ = writeln!(s, "namespace D{k} {{ using namespace ::D{}; }}", k + 1);
        }
        let _ = writeln!(s, "namespace D{} {{ int x; }}", n - 1);
        let u = parse(&s);
        let d0 = NsRef::Real(u.ns("D0"));
        let cf = NsCounterfactual::NONE;
        if closure {
            best_of_three_view_steps(&|| ns_closure(&u.ast, d0, &cf).unwrap().len(), n - 1)
        } else {
            let f = || {
                let r = lookup_in_namespace(&u.ast, d0, u.id("x"), &cf).unwrap();
                match &r.found[..] {
                    [NsFound { how: NsHow::Directive { path, .. }, .. }] => path.len(),
                    _ => 0,
                }
            };
            best_of_three_view_steps(&f, n - 1)
        }
    };
    let ((s0, st0), (s1, st1), (s2, st2), (s4, st4), (s8, st8)) =
        (star(500), star(1000), star(2000), star(4000), star(8000));
    eprintln!(
        "star: 500 in {s0} ({st0:?}); 1000 in {s1} ({st1:?}); 2000 in {s2} ({st2:?}); 4000 in {s4} ({st4:?}); 8000 in {s8} ({st8:?})"
    );
    assert!(s1 >= 1000, "star view_steps unexpectedly low for 1000: {s1}");
    assert!(
        s2 * 10 <= s1 * 25,
        "a star of directives is superlinear (2x): {s2} steps against {s1} steps"
    );
    assert!(
        s4 * 10 <= s1 * 50,
        "a star of directives is superlinear (4x): {s4} steps against {s1} steps"
    );
    // Coarse wall-clock backstop (16x input: linear ~16x, quadratic ~256x).
    assert!(
        st8 <= st0 * 64 + std::time::Duration::from_millis(10),
        "star wall-clock backstop tripped (500->8000): {st8:?} against {st0:?}"
    );

    let ((c0, ct0), (c1, ct1), (c2, ct2), (c4, ct4), (c8, ct8)) = (
        chain(500, false),
        chain(1000, false),
        chain(2000, false),
        chain(4000, false),
        chain(8000, false),
    );
    eprintln!(
        "chain: 500 in {c0} ({ct0:?}); 1000 in {c1} ({ct1:?}); 2000 in {c2} ({ct2:?}); 4000 in {c4} ({ct4:?}); 8000 in {c8} ({ct8:?})"
    );
    assert!(c1 >= 1000, "chain view_steps unexpectedly low for 1000: {c1}");
    assert!(
        c2 * 10 <= c1 * 25,
        "a chain of directives is superlinear (2x): {c2} steps against {c1} steps"
    );
    assert!(
        c4 * 10 <= c1 * 50,
        "a chain of directives is superlinear (4x): {c4} steps against {c1} steps"
    );
    // Coarse wall-clock backstop (16x input: linear ~16x, quadratic ~256x).
    assert!(
        ct8 <= ct0 * 64 + std::time::Duration::from_millis(10),
        "chain wall-clock backstop tripped (500->8000): {ct8:?} against {ct0:?}"
    );

    let ((k0, kt0), (k1, kt1), (k2, kt2), (k4, kt4)) =
        (chain(500, true), chain(1000, true), chain(2000, true), chain(4000, true));
    eprintln!(
        "ns_closure on a chain: 500 in {k0} ({kt0:?}); 1000 in {k1} ({kt1:?}); 2000 in {k2} ({kt2:?}); 4000 in {k4} ({kt4:?})"
    );
    assert!(k1 >= (1000 * 999 / 2) as u64, "ns_closure view_steps unexpectedly low for 1000: {k1}");
    // Output size is n*(n-1)/2: 2x input is ~4x work (cubic is ~8x),
    // 4x input is ~16x work (cubic is ~64x).
    assert!(
        k2 * 10 <= k1 * 45,
        "ns_closure on a chain is above quadratic (2x): {k2} steps against {k1} steps"
    );
    assert!(
        k4 * 10 <= k1 * 180,
        "ns_closure on a chain is above quadratic (4x): {k4} steps against {k1} steps"
    );
    // Coarse wall-clock backstop (8x input: quadratic ~64x, cubic ~512x).
    assert!(
        kt4 <= kt0 * 200 + std::time::Duration::from_millis(10),
        "ns_closure wall-clock backstop tripped (500->4000): {kt4:?} against {kt0:?}"
    );
}

/// [basic.lookup.unqual]: a moved function's declaration is read again at
/// its new place, so the unqualified names in its parameter types may
/// name other types there, and two functions of different
/// parameter-type-lists in the unit may be one function after the move
/// (clang 19 on the moved source: one `B::f`, or an ambiguous or
/// unknown name, in each refused case). The
/// conflict test compares the parameter types only when every name
/// written reads the same from the destination; otherwise the moved
/// function may conflict with any other entity of its name.
#[test]
fn counterfactual_move_rereads_parameter_types() {
    let b_f = |src: &str| move_names(src, &["f"], &["f"]).remove(1);
    for src in [
        "namespace A { struct S {}; void f(S); } namespace B { struct S {}; void f(S); }",
        "struct S {}; namespace A { void f(S); } namespace B { struct S {}; void f(S); }",
        "namespace A { using T = int; void f(T); } namespace B { using T = long; void f(long); }",
        "using T = int; namespace A { void f(T); } namespace B { using T = long; void f(long); }",
        "namespace A { struct S {}; void f(A::S); }
         namespace B { namespace A { struct S {}; } void f(A::S); }",
        "struct S {}; namespace D { struct S {}; } namespace A { void f(S); }
         namespace B { using namespace D; void f(long); }",
        "constexpr int N = 1; namespace A { void f(int (&)[N]); }
         namespace B { constexpr int N = 2; void f(int (&)[2]); }",
        // `S` stays in `A`, out of reach from `B` (a lookup of `S` there
        // is refused, so the conflict test is too).
        "namespace A { struct S {}; void f(S); } namespace B { void f(int); }",
        // A `decltype` operand is unverified (what it reads has no
        // written reference), even a parameter's.
        "struct S {}; namespace A { void f(S s, decltype(s) t); } namespace B { void f(int); }",
    ] {
        assert_eq!(b_f(src), "!", "{src}");
    }
    for src in [
        "struct S {}; namespace A { void f(S); } namespace B { void f(long); }",
        "namespace A { struct S {}; void f(::A::S); } namespace B { struct S {}; void f(S); }",
        "namespace A { struct S {}; void f(A::S); } namespace B { void f(int); }",
        "using T = int; namespace A { void f(T); } namespace B { void f(long); }",
    ] {
        let found = b_f(src);
        assert_eq!(found.split("; ").count(), 2, "{src}: {found}");
    }
    // The other declaration moved too: both read again.
    let both = "struct S {}; namespace A { struct S {}; void f(S); void f(::S); } namespace B {}";
    let u = parse(both);
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let fs: Vec<DeclId> = u.ast.lookup_local(u.ns("A"), u.id("f")).iter().collect();
    let add: Vec<_> = fs.iter().map(|&d| (b, d)).collect();
    let remove: Vec<_> = fs.iter().map(|&d| (a, d)).collect();
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    assert!(matches!(u.view(b, u.id("f"), &cf), Err(NsViewError::Unanswerable(_))));
    // A declaration of the destination is read again too: `S` moved into
    // `B` may come before `B::f(S)`, which then is `f(T)` (one function).
    let dest = "struct S {}; namespace A { struct S {}; using T = S; void f(T); }
                namespace B { void f(S); }";
    assert_eq!(move_names(dest, &["S", "T", "f"], &["f"]), ["", "!"]);
    // A friend a moved class carries reads its parameter types from the
    // class's new namespace too.
    let fr = "struct S {}; namespace A { struct C { friend void g(S); }; }
              namespace B { struct S {}; void g(S); }";
    assert_eq!(move_names(fr, &["C"], &["g"]), ["", "!"]);
    let fr_ok = "struct S {}; namespace A { struct C { friend void g(S); }; }
                 namespace B { void g(long); }";
    assert_eq!(move_names(fr_ok, &["C"], &["g"]), ["", "g@2 own"]);
}

/// A name a function's parameter types write may find the same typedef,
/// alias template or variable from the destination while that
/// declaration reads its own names differently in the view (it moves
/// too, or what it names does): clang 19 on each moved source accepts
/// `auto q = &B::f;`, one `B::f`, so the view answers one `B::f` or
/// refuses, never two (the differential harness checks an answer against
/// the moved program). A class keeps its identity; a default argument is
/// not part of the parameter-type-list ([dcl.fct]/5), and a class found
/// through a using-directive of an enclosing namespace is found from the
/// destination too: answered.
#[test]
fn counterfactual_move_rereads_what_parameter_names_find() {
    for (src, moved) in [
        (
            "using L = int; namespace A { using T = L; void f(T); }
             namespace B { using L = long; void f(long); }",
            &["T", "f"][..],
        ),
        (
            "struct S {}; namespace A { using U = S; void f(U); }
             namespace B { struct S {}; using V = S; void f(V); }",
            &["U", "f"],
        ),
        (
            "using L = int; namespace A { using T = L; using U = T; void f(U); }
             namespace B { using L = long; void f(long); }",
            &["T", "U", "f"],
        ),
        (
            "constexpr int N = 1; namespace A { constexpr int M = N; void f(int (&)[M]); }
             namespace B { constexpr int N = 2; void f(int (&)[2]); }",
            &["M", "f"],
        ),
        (
            "int x; namespace A { auto& y = x; void f(decltype(y)); }
             namespace B { long x; void f(long&); }",
            &["y", "f"],
        ),
        (
            "using L = int; namespace A { using FT = void(L); FT f; }
             namespace B { using L = long; void f(long); }",
            &["FT", "f"],
        ),
        (
            "template <class X> struct W {}; using L = int;
             namespace A { template <class X> using V = W<L>; void f(V<int>); }
             namespace B { using L = long; void f(W<long>); }",
            &["V", "f"],
        ),
        // The destination's `T` names `S`, which may be `A::S` once it is
        // in `B` (the view does not place it).
        (
            "struct S {}; namespace A { struct S {}; using U = S; void f(U); }
             namespace B { using T = S; void f(T); }",
            &["S", "U", "f"],
        ),
        // A qualified name finds the same typedef, which names `::L` once
        // `A::L` moves away.
        (
            "using L = long;
             namespace A { using L = int; namespace E { using T = L; } void f(A::E::T); }
             namespace B { void f(long); }",
            &["L", "f"],
        ),
    ] {
        let found = move_names(src, moved, &["f"]).remove(1);
        assert!(found == "!" || found.split("; ").count() == 1, "{src}: {found}");
    }
    for src in [
        "namespace D { struct S {}; } using namespace D;
         namespace A { void f(S); } namespace B { void f(long); }",
        "int g(int); namespace A { void f(int x = g(0)); } namespace B { void f(long); }",
        "using T = int; namespace A { void f(T); } namespace B { void f(long); }",
    ] {
        let found = move_names(src, &["f"], &["f"]).remove(1);
        assert_eq!(found.split("; ").count(), 2, "{src}: {found}");
    }
}

/// A block-scope function declaration binds its name in its innermost
/// enclosing namespace ([dcl.meaning.general]/3.5): moved with the
/// function around it, it may conflict with what the destination
/// declares, which the view does not check (refused); one in the
/// destination is not compared with what the view brings there
/// (refused).
#[test]
fn counterfactual_block_externs_refuse() {
    let moved = "namespace A { void g() { extern int f(long); } } namespace B { void f(long); }";
    assert_eq!(move_names(moved, &["g"], &["f", "g"]), ["!", "", "!", "g@1 own"]);
    let dest = "namespace A { void f(int); } namespace B { void h() { extern void f(long); } }";
    assert_eq!(move_names(dest, &["f"], &["f"])[1], "!");
}

/// [namespace.qual]/2 is ordinary lookup: `N`'s own variable `S` ends it
/// before the closure, so `N::S` is the variable alone (clang 19: `N::S`
/// in an expression is the `int`). The type-only lookup of
/// `struct N::S` ([basic.lookup.elab]), which would find `D::S`, is not
/// what this query answers.
#[test]
fn ordinary_lookup_stops_at_a_non_type() {
    let u = parse("namespace D { struct S {}; }\nnamespace N { int S; using namespace D; }");
    assert_eq!(u.qi("N", "S"), "S@2 own");
}

/// `SplitMix64`, the generator's fixed-seed source.
struct GenRng(u64);

impl GenRng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[self.below(v.len())]
    }
}

/// The generator's fixed prelude: the gadgets (each a meaning a move can
/// change) and the classes, templates and namespaces the carriers reach
/// them through (spec/ast.md §4.3.1 Tests). It precedes every edit
/// (unless a move goes to `Nk`), so its declarations are R0.
const GEN_PRELUDE: &str = "typedef char Arr[4];
struct S0 {};
struct B1 { typedef int Inner; struct Cls {}; enum E { e1 }; };
struct B2 { typedef char Inner; struct Cls {}; enum E { e2 }; };
typedef B1 Base;
template <int K> struct Wv { typedef int Inner; struct Cls {}; };
template <> struct Wv<8> { typedef char Inner; struct Cls {}; };
template <bool C, class X, class Y> struct Cond { typedef X type; };
template <class X, class Y> struct Cond<false, X, Y> { typedef Y type; };
template <class X, int K = sizeof(X)> struct Vs { typedef int type; };
template <class X> struct Vs<X, 8> { typedef char type; };
template <class X, class Y = typename Vs<X>::type> struct P2 {};
template <class X, class Y = X*> struct P1 {};
template <class X> struct Box {};
template <class X> struct Tm { typedef X In2; struct Cl {}; };
typedef Tm<int>::Cl PreCl;
int probe(...);
template <class X, class Y = decltype(probe(X()))> struct P3 {};
template <class X> using Al2 = typename Vs<X>::type;
struct Plain { struct In {}; enum En { en }; typedef int Td; };
struct Kid : Plain {};
struct UD : B1 { using B1::Inner; };
template <class D> struct Facade { int unrelated; };
template <class D> struct FacadeTag { typedef int Inner; };
template <class T> struct FacadeSpec { int unrelated; };
template <> struct FacadeSpec<int> { typedef int Inner; };
template <class T> struct OpenBase : T {};
struct OuterB { struct InnerBase {}; };
template <class X> struct W { W(X); };
void f(void*); void g(void*);
namespace D { struct S {}; void f(S*); void g(S*); }
namespace Nk { struct K {}; template <class X, class Y> struct Pr {}; }
";

/// Carriers whose names the prelude declares: each reaches a gadget
/// through one row of tables A–C (a terminal name, a namespace or class
/// qualifier, a typedef, a template argument or default, a value, an
/// operand, an elaborated-type-specifier, a member pointer), some
/// composed to depth 2.
const GEN_ANY: &[&str] = &[
    "int",
    "long",
    "S0*",
    "Plain",
    "Arr*",
    "Arr&",
    "Base*",
    "B1",
    "::S0",
    "::Base*",
    "Nk::K",
    "::Nk::K*",
    "Plain::In",
    "Plain::En",
    "Plain::Td",
    "Kid::In",
    "Base::Inner",
    "Base::Cls",
    "UD::Inner",
    "B1::E",
    "Box<S0>",
    "Box<Base>",
    "Box<Arr>",
    "P1<S0>",
    "P1<Plain::In>",
    "Box<P1<Base> >",
    "Tm<int>::Cl",
    "Tm<S0>::Cl",
    "Tm<Base>::In2",
    "PreCl",
    "P2<S0>",
    "P2<S0, char>",
    "P2<S0, int>",
    "P3<Nk::K>",
    "P3<Nk::K, char>",
    "Wv<8>::Inner",
    "Wv<4>::Cls",
    "char (&)[2]",
    "char (&)[sizeof(S0)]",
    "Cond<true, B1, B2>::type",
    "void (*)() noexcept(sizeof(Arr) == 8)",
    "void (*)() noexcept",
    "int Plain::*",
    "int S0::*",
    "struct S0*",
    "struct Plain*",
    "enum Plain::En",
    "class B1*",
    "struct B2*",
    "struct Kid*",
    "class UD&",
    "struct Nw*",
    "decltype(probe(Nk::K()))",
    "Al2<S0>",
    "W<int>",
    "decltype(W(0))",
];

/// Carriers that name a class `B` declares before its functions (the
/// second field): the content a move can change, after the front.
const GEN_IN_B: &[(&str, &str)] = &[
    ("Nk::Pr<int>", "Pr"),
    ("Nk::Pr<int, ::S0>", "Pr"),
    ("Nk::Pr<Base*>", "Pr"),
    ("Sz*", "Sz"),
    ("P2<Sz>", "Sz"),
    ("P2<Sz, char>", "Sz"),
    ("P2<Sz, int>", "Sz"),
    ("Box<Sz>", "Sz"),
    ("P1<Sz>", "Sz"),
    ("Al2<Sz>", "Sz"),
    ("Tm<Sz>::Cl", "Sz"),
    ("int Sz::*", "Sz"),
    ("struct Sz*", "Sz"),
    ("char (&)[sizeof(Sz)]", "Sz"),
    ("Wv<sizeof(Sz)>::Inner", "Sz"),
    ("Dz::Inner", "Dz"),
    ("Dz::Cls", "Dz"),
    ("Dz*", "Dz"),
    ("Box<Dz>", "Dz"),
    ("Dc::Inner", "Dc"),
    ("Q::In", "Q"),
    ("Q::En", "Q"),
    ("Box<Q::In>", "Q"),
    ("P1<Q::In>", "Q"),
    ("Q*", "Q"),
    ("Al", "Al"),
    ("Al*", "Al"),
    ("Box<Al>", "Al"),
];

/// Overload pairs a gadget may merge or split (the plain answer has two
/// entities; a move can make it one, or the other way).
const GEN_PAIRS: &[(&str, &str, &str)] = &[
    ("P2<Sz>", "P2<Sz, char>", "Sz"),
    ("P2<Sz>", "P2<Sz, int>", "Sz"),
    ("Dz::Inner", "char", "Dz"),
    ("Dz::Inner", "int", "Dz"),
    ("Dc::Inner", "char", "Dc"),
    ("Wv<sizeof(Sz)>::Inner", "char", "Sz"),
    ("Al2<Sz>", "char", "Sz"),
    ("char (&)[sizeof(Sz)]", "char (&)[8]", "Sz"),
    ("Base::Inner", "char", ""),
    ("Base*", "B2*", ""),
    ("Arr*", "char (*)[8]", ""),
    ("P2<S0>", "P2<S0, char>", ""),
    ("S0*", "::S0*", ""),
    ("Plain::In", "::Plain::In", ""),
    ("Q::In", "Q::In*", "Q"),
];

/// The generator's state: the source of choices and the comment token
/// counter.
struct Gen {
    r: GenRng,
    k: u32,
}

impl Gen {
    /// `/*kN*/`, a fresh token (its extent's text tells a declaration
    /// apart from one written the same way).
    fn tok(&mut self) -> String {
        self.k += 1;
        format!("/*k{}*/", self.k)
    }

    /// A carrier from the prelude's names, or from `in_b`'s classes too.
    fn carrier(&mut self, in_b: &[&str]) -> String {
        let local: Vec<&str> =
            GEN_IN_B.iter().filter(|(_, need)| in_b.contains(need)).map(|&(c, _)| c).collect();
        if !local.is_empty() && self.r.below(2) == 0 {
            return self.r.pick(&local).to_owned();
        }
        self.r.pick(GEN_ANY).to_owned()
    }

    /// A function declaration of `name` (one or two parameters), or
    /// sometimes a function template.
    fn func(&mut self, name: &str, in_b: &[&str]) -> String {
        let t = self.tok();
        let a = self.carrier(in_b);
        if self.r.below(10) == 0 {
            format!("template <class X> void {t} {name}(X, {a});")
        } else if self.r.below(4) == 0 {
            let b = self.carrier(in_b);
            format!("void {t} {name}({a}, {b});")
        } else {
            format!("void {t} {name}({a});")
        }
    }

    /// A merge-or-split pair of `f` overloads.
    fn pair(&mut self, in_b: &[&str]) -> Option<String> {
        let ok: Vec<(&str, &str)> = GEN_PAIRS
            .iter()
            .filter(|(_, _, need)| need.is_empty() || in_b.contains(need))
            .map(|&(a, b, _)| (a, b))
            .collect();
        if ok.is_empty() {
            return None;
        }
        let (a, b) = ok[self.r.below(ok.len())];
        let (t1, t2) = (self.tok(), self.tok());
        Some(format!("void {t1} f({a}); void {t2} f({b});"))
    }

    /// A structural declaration (using-declarations and directives, an
    /// inline namespace, an operator), each valid in any namespace.
    fn structural(&mut self, in_b: &[&str]) -> String {
        let t = self.tok();
        match self.r.below(6) {
            0 => format!("using {t} D::f;"),
            1 => format!("using {t} ::g;"),
            2 => format!("using {t} namespace D;"),
            3 => {
                let f = self.func("f", in_b);
                format!("inline namespace {t} I {{ {f} }}")
            }
            4 => {
                let c = self.carrier(in_b);
                format!("bool {t} operator==(S0, {c});")
            }
            _ => format!("using {t} ::f;"),
        }
    }

    /// `A`'s members: gadgets that shadow prelude names (moved into `B`,
    /// or `probe` into `Nk`, they change what `B`'s names find), classes
    /// carrying friends (with and without bases), functions and
    /// structural declarations, shuffled.
    fn block_a(&mut self) -> String {
        let mut items: Vec<String> = Vec::new();
        let shadows: [&str; 6] = [
            "typedef {t} char Arr[8];",
            "typedef {t} B2 Base;",
            "struct {t} S0 { int pad[2]; };",
            "struct {t} Plain { struct In {}; enum En { en2 }; typedef long Td; };",
            "char {t} probe(Nk::K);",
            "template <class X> struct {t} W { W(X); }; W({t2} int) -> W<long>;",
        ];
        for s in shadows {
            if self.r.below(3) == 0 {
                let (t, t2) = (self.tok(), self.tok());
                items.push(s.replace("{t}", &t).replace("{t2}", &t2));
            }
        }
        if self.r.below(2) == 0 {
            let (t, t2, t3, t4, t5) = (self.tok(), self.tok(), self.tok(), self.tok(), self.tok());
            let c = self.carrier(&[]);
            // Its own name inside is the injected-class-name (a type, a
            // qualifier); a hidden friend beside a namespace operator.
            let own = ["Fa*", "M&", "const Fa&", "Fa::M*"][self.r.below(4)];
            let mut body = format!(
                "struct {t2} M {{}}; friend {t3} void f(M*); friend {t4} void f({own}, {c});"
            );
            if self.r.below(2) == 0 {
                let _ = write!(body, " friend {t5} bool operator==(const Fa&, const Fa&);");
            }
            let mut fa = format!("struct {t} Fa {{ {body} }};");
            if self.r.below(4) == 0 {
                let _ = write!(fa, " bool {} operator==(const Fa&, int);", self.tok());
            }
            items.push(fa);
        }
        // Rule K′ carriers: closed/bound bases (+C:K-bases), base holding name
        // (-C:K-base-found), open base (-C:K-base-open), typedef/class-qual
        // base (-C:K-base-name), and in-class using-shadow (-C:K-using).
        match self.r.below(8) {
            0 => {
                let (t, t2) = (self.tok(), self.tok());
                let c = self.carrier(&[]);
                items.push(format!("struct {t} Fb : B1 {{ friend {t2} void f(Fb*, {c}); }};"));
            }
            1 => {
                let (t, t2, t3, t4, t5) =
                    (self.tok(), self.tok(), self.tok(), self.tok(), self.tok());
                items.push(format!(
                    "struct {t} Fc : Facade<Fc> {{ struct {t4} M {{}}; friend {t5} void f(M*); friend {t2} bool operator==(const Fc&, const Fc&); friend {t3} void f(Fc*, S0*); }};"
                ));
            }
            2 => {
                let (t, t2) = (self.tok(), self.tok());
                items.push(format!(
                    "struct {t} Fbf : FacadeTag<Fbf> {{ friend {t2} void f(Fbf*, Inner); }};"
                ));
            }
            3 => {
                let (t, t2) = (self.tok(), self.tok());
                items.push(format!(
                    "struct {t} Fbs : FacadeSpec<int> {{ friend {t2} void f(Fbs*, Inner); }};"
                ));
            }
            4 => {
                let (t, t2) = (self.tok(), self.tok());
                items.push(format!(
                    "struct {t} Fbo : OpenBase<B1> {{ friend {t2} void f(Fbo*, S0*); }};"
                ));
            }
            5 => {
                let (t, t2) = (self.tok(), self.tok());
                if self.r.below(2) == 0 {
                    items.push(format!(
                        "struct {t} Fbn : Base {{ friend {t2} void f(Fbn*, S0*); }};"
                    ));
                } else {
                    items.push(format!(
                        "struct {t} Fbn : OuterB::InnerBase {{ friend {t2} void f(Fbn*, S0*); }};"
                    ));
                }
            }
            6 => {
                let (t, t2) = (self.tok(), self.tok());
                items.push(format!(
                    "struct {t} Fbu : B1 {{ using B1::Inner; friend {t2} void f(Fbu*, Inner); }};"
                ));
            }
            _ => {}
        }
        if self.r.below(4) == 0 {
            let (t, t2, t3) = (self.tok(), self.tok(), self.tok());
            items.push(format!(
                "template <class T> struct {t} Fk {{}}; template <> struct {t2} Fk<int> {{ friend {t3} void f(Fk*, int); }};"
            ));
        }
        for _ in 0..=self.r.below(3) {
            let name = if self.r.below(4) == 0 { "g" } else { "f" };
            items.push(self.func(name, &[]));
        }
        if self.r.below(3) == 0 {
            items.push(self.structural(&[]));
        }
        for i in (1..items.len()).rev() {
            items.swap(i, self.r.below(i + 1));
        }
        items.join(" ")
    }

    /// One opening of `B`: classes whose content a move may change
    /// (first opening only), then functions, merge-or-split pairs and
    /// structural declarations.
    fn block_b(&mut self, classes: &mut Vec<&'static str>, first: bool) -> String {
        let mut out: Vec<String> = Vec::new();
        if first {
            if self.r.below(3) != 0 {
                out.push(format!("struct {} Sz {{ Arr x; }};", self.tok()));
                classes.push("Sz");
                if self.r.below(2) == 0 {
                    out.push(format!(
                        "struct {} Dc : Cond<sizeof(Sz) == 8, B2, B1>::type {{}};",
                        self.tok()
                    ));
                    classes.push("Dc");
                }
            }
            if self.r.below(2) == 0 {
                out.push(format!("struct {} Dz : Base {{}};", self.tok()));
                classes.push("Dz");
            }
            if self.r.below(3) != 0 {
                out.push(format!(
                    "struct {} Q {{ struct In {{}}; enum En {{ qn }}; }};",
                    self.tok()
                ));
                classes.push("Q");
            }
            if self.r.below(3) == 0 {
                let c = self.carrier(classes);
                out.push(format!("typedef {} {c} Al;", self.tok()));
                classes.push("Al");
            }
        }
        if self.r.below(2) == 0
            && let Some(p) = self.pair(classes)
        {
            out.push(p);
        }
        for _ in 0..self.r.below(3) {
            let name = if self.r.below(4) == 0 { "g" } else { "f" };
            out.push(self.func(name, classes));
        }
        if self.r.below(3) == 0 {
            out.push(self.structural(classes));
        }
        out.join(" ")
    }

    /// One generated unit: the prelude, `A`, a declaration at the
    /// translation unit, `B` (sometimes reopened).
    fn source(&mut self) -> String {
        self.k = 0;
        let mut src = String::from(GEN_PRELUDE);
        let _ = writeln!(src, "namespace A {{ {} }}", self.block_a());
        if self.r.below(3) == 0 {
            let f = self.func("g", &[]);
            let _ = writeln!(src, "{f}");
        }
        let mut classes = Vec::new();
        if self.r.below(2) == 0 {
            // A redeclaration after the front adds a default (rule T): a
            // `S0` moved into `Nk` and pasted first binds it there.
            let _ = writeln!(
                src,
                "namespace Nk {{ template <class X, class Y = S0> struct {} Pr; }}",
                self.tok()
            );
            classes.push("Pr");
        }
        let _ = writeln!(src, "namespace B {{ {} }}", self.block_b(&mut classes, true));
        if self.r.below(2) == 0 {
            let _ = writeln!(src, "namespace B {{ {} }}", self.block_b(&mut classes, false));
        }
        src
    }
}

/// A fixed-seed generator of units built from gadgets and carriers
/// ([`GEN_PRELUDE`], [`GEN_ANY`], [`GEN_IN_B`], [`GEN_PAIRS`]),
/// well-formed by construction, and moves of `A`'s members into `B` (or
/// `probe` and `S0` into `Nk`): every lookup of the vocabulary in `A`, `B`, `Nk`
/// and the translation unit goes through the differential harness
/// ([`assert_view_matches_move`]), at both placements. Some units also
/// move the same declarations to a new namespace. Prints the
/// rejection rate, the accept arms each matched answer used and the rule
/// of each refusal ([`kiln_ast::ns_lookup::view_tally`]). The arm
/// coverage gate: every gated refusal rule ([`GATED_RULES`]) at least
/// once, and every accept arm at least 10 times with a matched answer in
/// the default run (one seed, 1,000 units: the CI run, about 20 s in a
/// debug build), 50 times in the full run (`KILN_NSQ_GEN_FULL=1`, six
/// seeds of 2,500 units), which is the check before landing a change to
/// the stability test (spec/ast.md §4.3.1).
#[test]
fn counterfactual_generated_moves_match_the_moved_program() {
    // The full run (2,500 units for each of six seeds) behind
    // `KILN_NSQ_GEN_FULL=1`; `KILN_NSQ_SEED` (hexadecimal, `0x` optional)
    // runs that seed alone.
    let full = std::env::var_os("KILN_NSQ_GEN_FULL").is_some_and(|v| v == "1");
    let target = if full { 2500 } else { 1000 };
    let seeds: Vec<u64> = match std::env::var("KILN_NSQ_SEED") {
        Ok(v) => {
            let v = v.trim().trim_start_matches("0x").replace('_', "");
            vec![u64::from_str_radix(&v, 16).expect("KILN_NSQ_SEED: a hexadecimal seed")]
        }
        Err(_) if full => {
            vec![0x3848, 0xBEEF_1020, 0x1020_3848_5EED, 0xC0FF_EE15, 0x5EED_0006, 0x7AB1_E5A3]
        }
        Err(_) => vec![0x3848],
    };
    let (mut arms, mut rules) = (Tally::new(), Tally::new());
    for seed in seeds {
        let (a, r) = generated_moves(seed, target);
        merge_tally(&mut arms, &a);
        merge_tally(&mut rules, &r);
    }
    println!("accept arms over all seeds (matched answers): {}", show_tally(&arms));
    println!("refusal rules over all seeds: {}", show_tally(&rules));
    let need = if full { 50 } else { 10 };
    for &arm in kiln_ast::ns_lookup::STABLE_ARMS {
        let hits = arms.get(arm).copied().unwrap_or(0);
        assert!(hits >= need, "accept arm {arm} hit {hits} times with a match (need {need})");
    }
    for &rule in GATED_RULES {
        assert!(rules.contains_key(rule), "refusal rule {rule} never hit");
    }
}

/// The refusal rules the generator must reach in every run. The
/// others are not gated here:
/// - `-A:injected`: with rule K holding, an unqualified
///   injected-class-name in a signature is its own class's (accepted);
///   only a qualified spelling is refused (negative twin `injected`);
/// - `-A:E1`: an elaborated name whose class the move puts out of reach
///   needs a destination opened before the class; the generator moves
///   into `B`, opened after `A` (negative twin `E1`);
/// - `-no-table`, `-depth`: the harness parses with the table on, and
///   nests no deeper than 64;
/// - `-A:no-entity`, `-A:how`, `-A:qualifier`, `-A:role`: a written name
///   without an entity, found through a member access, by
///   argument-dependent lookup or after a `decltype`, or in an operand,
///   lives in a form table B refuses first (an operand, a value).
const GATED_RULES: &[&str] = &[
    "-not-signature",
    "-B:form",
    "-B:value",
    "-C:K",
    "-C:K-base-name",
    "-C:K-base-open",
    "-C:K-base-found",
    "-C:K-using",
    "-A:E2",
    "-A:delta",
    "-A:chain",
    "-A:content",
    "-A:kind",
    "-A:typedef",
    "-C:T",
    "-L1:inline-ancestor",
    "-layout:elaborated-tag",
    "-layout:plain-text",
    "-layout:macro-state",
    "-layout:position-builtin",
];

#[test]
#[ignore = "six-seed full soak (6 x 2,500 units); run with --ignored --nocapture"]
fn counterfactual_generated_moves_soak_six_seeds() {
    let seeds = [0x3848u64, 0xBEEF_1020, 0x1020_3848_5EED, 0xC0FF_EE15, 0x5EED_0006, 0x7AB1_E5A3];
    let target = 2500u32;
    let (mut arms, mut rules) = (Tally::new(), Tally::new());
    for seed in seeds {
        let (a, r) = generated_moves(seed, target);
        assert!(
            a.get("+C:K-bases").copied().unwrap_or(0) >= 50,
            "seed {seed:#x}: +C:K-bases under-covered: {:?}",
            a.get("+C:K-bases")
        );
        merge_tally(&mut arms, &a);
        merge_tally(&mut rules, &r);
    }
    println!("six-seed soak accept arms (matched answers): {}", show_tally(&arms));
    println!("six-seed soak refusal rules: {}", show_tally(&rules));
    for &arm in kiln_ast::ns_lookup::STABLE_ARMS {
        let hits = arms.get(arm).copied().unwrap_or(0);
        assert!(hits >= 50, "accept arm {arm} hit {hits} times with a match (need 50)");
    }
    for &rule in GATED_RULES {
        assert!(rules.contains_key(rule), "refusal rule {rule} never hit");
    }
}

/// Extra namespaces in every fourth generated source. Moving the marker
/// gives a stable lookup in a fresh destination even when the other
/// moved declarations need a type unavailable at the first placement.
const GEN_NEW_NS: &str = "
namespace Layout {
    inline namespace V1 { void moved_marker(int); }
    namespace Taken {}
    inline namespace V2 { namespace Sibling {} }
}
";

/// Cycle through both kinds of new child of A, B and the TU, a fresh
/// child of an inline namespace, nested new destinations, and overlaps
/// with an ancestor or another member of its inline namespace set.
fn generated_new_namespaces(u: &Unit, cf: &NsCounterfactual<'_>, case: u32) {
    let layout = NsRef::Real(u.ns("Layout"));
    let v1 = NsRef::Real(u.ns("Layout::V1"));
    let fresh = u.sym("Fresh");
    let mode = case % 10;
    let (parent, name, inline) = match mode {
        0..=5 => {
            let real = [u.ns("A"), u.ns("B"), u.ast.tu][(mode / 2) as usize];
            (NsRef::Real(real), fresh, mode % 2 == 1)
        }
        6 => (v1, fresh, false),
        7 => (v1, fresh, true),
        8 => (v1, u.sym("Taken"), false),
        _ => (v1, u.sym("Sibling"), false),
    };
    let mut new_ns = vec![NewNs { parent, name, inline }];
    let destination = if mode == 7 {
        new_ns.push(NewNs { parent: NsRef::New(0), name: u.sym("Nested"), inline: true });
        NsRef::New(1)
    } else {
        NsRef::New(0)
    };
    let b = NsRef::Real(u.ns("B"));
    let mut add: Vec<_> =
        cf.add.iter().map(|&(to, d)| (if to == b { destination } else { to }, d)).collect();
    let mut remove = cf.remove.to_vec();
    let marker = u.decl("Layout::V1", "moved_marker");
    remove.push((v1, marker));
    add.push((destination, marker));
    let view =
        NsCounterfactual { new_ns: &new_ns, add: &add, remove: &remove, ..Default::default() };
    for (i, n) in new_ns.iter().enumerate() {
        let ns = NsRef::New(u32::try_from(i).unwrap());
        let _ = u.view(n.parent, DeclName::ident(n.name), &view);
        for name in ["moved_marker", "f", "g", "S0", "Plain", "Arr", "Base", "W"] {
            let _ = u.view(ns, u.id(name), &view);
        }
    }
    if parent == v1 {
        let _ = u.view(layout, DeclName::ident(name), &view);
    }
    if inline {
        let _ = u.view(parent, u.id("moved_marker"), &view);
    }
}

/// Late directive, hidden-friend-first tag, and a macro-expanded tag
/// carrier. The generator interleaves them with the ordinary moves.
const GEN_TAG_HAZARDS: [&str; 8] = [
    "namespace GenTag {
        namespace U { struct Tag {}; }
        namespace T { void k(); }
        using namespace U;
        namespace S { void f(struct Tag*); }
        namespace T {}
    }",
    "namespace GenTag {
        struct Host { friend struct Tag; };
        namespace T { void k(); }
        struct Tag {};
        namespace S { void f(struct Tag*); }
        namespace T {}
    }",
    "
#define KILN_NSQ_TAG struct Tag
    namespace GenTag {
        namespace T { void k(); }
        struct Tag {};
        namespace S { void f(KILN_NSQ_TAG*); }
        namespace T {}
    }
",
    "namespace GenTag {
        void carrier(struct Tag*);
        namespace T { void k(); }
        namespace S { void f(struct Tag*); }
        namespace W {}
    }",
    "namespace GenTag {
        namespace T { void k(); }
        namespace S { void f(struct Tag*); }
        struct Tag {};
        namespace T {}
    }",
    "namespace GenTag {
        namespace S { struct Tag; }
        namespace T { using namespace S; void f(struct Tag*); }
        namespace W {}
    }",
    "namespace GenTag {
        namespace T {}
        namespace S { struct Tag; }
        namespace T { namespace N { void f(struct Tag*); } }
    }",
    "
#define KILN_NSQ_CHECK(x) static_assert(x)
    namespace GenTag {
        struct Tag {};
        namespace S { void f() { KILN_NSQ_CHECK(true); } }
        namespace T {}
    }",
];

fn generated_tag_hazard(unit: &Unit, shape: usize) {
    let s = NsRef::Real(unit.ns("GenTag::S"));
    let t = NsRef::Real(unit.ns("GenTag::T"));
    let mut add = Vec::new();
    let mut remove = Vec::new();
    let mut move_one = |from, to, d| {
        add.push((to, d));
        remove.push((from, d));
    };
    let at = match shape {
        5 => {
            let w = NsRef::Real(unit.ns("GenTag::W"));
            move_one(s, w, unit.decl("GenTag::S", "Tag"));
            t
        }
        6 => {
            move_one(s, t, unit.decl("GenTag::S", "Tag"));
            NsRef::Real(unit.ns("GenTag::T::N"))
        }
        _ => {
            move_one(s, t, unit.decl("GenTag::S", "f"));
            if shape == 3 {
                move_one(
                    NsRef::Real(unit.ns("GenTag")),
                    NsRef::Real(unit.ns("GenTag::W")),
                    unit.decl("GenTag", "carrier"),
                );
            } else if shape == 4 {
                move_one(s, t, unit.decl("GenTag::S", "Tag"));
            }
            t
        }
    };
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let answer = unit.view(at, unit.id("Tag"), &cf);
    if shape == 7 {
        assert!(answer.is_ok_and(|r| r.found.is_empty()), "unrelated tag");
    } else {
        assert!(
            matches!(answer, Err(NsViewError::Unanswerable(_))),
            "tag gadget {shape}: {answer:?}"
        );
    }
}

/// [`counterfactual_generated_moves_match_the_moved_program`] for one
/// seed: the accept arms of matched answers and the refusal rules.
/// Cycle through directives in an extent, visibility and identity changes
/// between openings, transitive expansion, and position-dependent literals.
const GEN_PP_HAZARDS: [(&str, &str, &str, &str); 11] = [
    ("namespace S { void f() {\n#include \"part.h\"\n} } namespace T {}", "return;\n", "", "plain"),
    ("namespace S { void f() {\n#if 1\nreturn;\n#endif\n} } namespace T {}", "", "", "plain"),
    ("namespace S { void f() {\n#pragma message \"view\"\n} } namespace T {}", "", "", "plain"),
    ("namespace S { void f(); }\n#define f g\nnamespace T {}", "", "f", "macro"),
    ("namespace T {}\n#define N f\nnamespace S { void N(); }", "", "N", "macro"),
    (
        "namespace S { void f(); }\n#include \"part.h\"\nnamespace T {}",
        "#define f g\n",
        "f",
        "macro",
    ),
    (
        "#define N f\nnamespace S { void N(); }\n#include \"part.h\"\nnamespace T {}",
        "#define N f\n",
        "",
        "ok",
    ),
    (
        "#define N f\nnamespace S { void N(); }\nnamespace T {\n#pragma push_macro(\"N\")\n#undef N\n#define N g\nint m;\n#pragma pop_macro(\"N\")\n}",
        "",
        "N",
        "macro",
    ),
    (
        "#define CAT(a,b) a##b\n#define WRAP CAT(f,)\nnamespace S { void WRAP(); }\n#define f g\nnamespace T {}",
        "",
        "f",
        "macro",
    ),
    ("namespace S { int f(int = __LINE__); } namespace T {}", "", "", "position"),
    ("namespace S { int f() { return __LINE__; } } namespace T {}", "", "", "ok"),
];

fn generated_pp_hazard(shape: usize) {
    let (src, header, name, result) = GEN_PP_HAZARDS[shape];
    let headers = [("part.h", header)];
    let unit = parse_checked_with_headers(src, true, &headers).unwrap();
    let (add, remove) = move_view(&unit, "S", "T", &["f"]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let t = NsRef::Real(unit.ns("T"));
    if result == "ok" && !header.is_empty() {
        // The generic differential harness has no header resolver.
        let answer = pp_move(&unit, "f").unwrap();
        let viewed = unit.canonical(&answer, &cf).unwrap();
        for src in moved_sources(&unit, &cf).unwrap() {
            let moved = parse_checked_with_headers(&src, true, &headers).unwrap();
            let plain = lookup_in_namespace(
                &moved.ast,
                NsRef::Real(moved.ns("T")),
                moved.id("f"),
                &NsCounterfactual::NONE,
            )
            .unwrap();
            assert_eq!(viewed, moved.canonical(&plain, &NsCounterfactual::NONE).unwrap());
        }
        return;
    }
    let answer = unit.view(t, unit.id("f"), &cf);
    match result {
        "ok" => assert_eq!(answer.unwrap().found.len(), 1, "PP gadget {shape}"),
        "plain" => {
            assert_eq!(answer, Err(NsViewError::NotPlainText(add[0].1)), "PP gadget {shape}");
        }
        "macro" => assert_eq!(
            answer,
            Err(NsViewError::MacroStateDiffers(unit.sym(name))),
            "PP gadget {shape}"
        ),
        "position" => assert_eq!(answer, Err(NsViewError::PositionBuiltin), "PP gadget {shape}"),
        _ => unreachable!(),
    }
}

fn generated_moves(seed: u64, target: u32) -> (Tally, Tally) {
    let mut g = Gen { r: GenRng(seed), k: 0 };
    let (mut cases, mut rejected) = (0u32, 0u32);
    let mut tag_hazards = [0; GEN_TAG_HAZARDS.len()];
    let mut pp_hazards = [0; GEN_PP_HAZARDS.len()];
    harness_take();
    tally_take();
    while cases < target {
        let mut src = g.source();
        let new_layout = cases.is_multiple_of(4);
        if new_layout {
            src.push_str(GEN_NEW_NS);
        }
        let tag_shape = match cases % 8 {
            0 => Some((cases as usize / 8) % 3),
            1 => Some(3 + (cases as usize / 8) % 5),
            _ => None,
        };
        if let Some(shape) = tag_shape {
            src.push('\n');
            src.push_str(GEN_TAG_HAZARDS[shape]);
        }
        let Ok(u) = parse_checked(&src, true) else {
            rejected += 1;
            if std::env::var_os("KILN_NSQ_SHOW_REJECTED").is_some() {
                println!("rejected:\n{src}\n{:?}", parse_checked(&src, true).err());
            }
            continue;
        };
        if cases.is_multiple_of(8) {
            let shape = (cases as usize / 8) % GEN_PP_HAZARDS.len();
            generated_pp_hazard(shape);
            pp_hazards[shape] += 1;
        }
        cases += 1;
        let (ns_a, ns_b, nk) = (u.ns("A"), u.ns("B"), u.ns("Nk"));
        let members: Vec<DeclId> = u
            .ast
            .members(ns_a)
            .filter(|&m| u.ast.decls.get(m).kind() != DeclKind::Namespace)
            .collect();
        if members.is_empty() {
            continue;
        }
        let (probe, s0) = (u.id("probe"), u.id("S0"));
        // Each member moved to B (`probe` sometimes to Nk), removed only
        // (a deduction guide, say), or left.
        let (mut add, mut remove) = (Vec::new(), Vec::new());
        for &m in &members {
            match g.r.below(6) {
                0..=2 => {
                    let name = u.ast.decls.get(m).name();
                    let to =
                        if (name == probe || name == s0) && g.r.below(2) == 0 { nk } else { ns_b };
                    add.push((NsRef::Real(to), m));
                    remove.push((NsRef::Real(ns_a), m));
                }
                3 => remove.push((NsRef::Real(ns_a), m)),
                _ => {}
            }
        }
        if add.is_empty() && remove.is_empty() {
            let m = members[g.r.below(members.len())];
            add.push((NsRef::Real(ns_b), m));
            remove.push((NsRef::Real(ns_a), m));
        }
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        let eq = DeclName::operator(OverloadedOperator::EqualEqual);
        for ns in [ns_a, ns_b, nk, u.ast.tu] {
            for n in ["f", "g", "S0", "Base", "Arr", "W", "Sz", "Dz", "probe", "Plain", "Al"] {
                let _ = u.view(NsRef::Real(ns), u.id(n), &cf);
            }
            let _ = u.view(NsRef::Real(ns), eq, &cf);
        }
        if new_layout {
            generated_new_namespaces(&u, &cf, (cases - 1) / 4);
        }
        if let Some(shape) = tag_shape {
            generated_tag_hazard(&u, shape);
            tag_hazards[shape] += 1;
        }
    }
    let counts = harness_take();
    let (arms, rules) = tally_take();
    let rate = f64::from(rejected) * 100.0 / f64::from(rejected + cases);
    println!(
        "generated (seed {seed:#x}): {cases} units, {rejected} sources rejected ({rate:.1}%); harness: {counts:?}"
    );
    println!("  accept arms (matched): {}", show_tally(&arms));
    println!("  refusal rules: {}", show_tally(&rules));
    println!(
        "  tag cases (directive, friend, macro, carrier, outer, kept find, kept declare, unrelated macro): {tag_hazards:?}"
    );
    println!("  preprocessing cases: {pp_hazards:?}");
    assert!(pp_hazards.into_iter().all(|count| count >= cases / 100), "{pp_hazards:?}");
    assert!(rate < 30.0, "rejection rate {rate:.1}% (seed {seed:#x})");
    assert!(counts.matched >= cases * 4, "too few answers compared: {counts:?}");
    assert!(tag_hazards.into_iter().all(|count| count >= cases / 40), "{tag_hazards:?}");
    assert!(
        counts.matched_new_ns_names >= cases / 4,
        "too few answers naming new namespaces compared: {counts:?}"
    );
    (arms, rules)
}

/// A parameter type written with `decltype` (or another operand) reads
/// lookups no written reference records (here class template argument
/// deduction's guides): such a function is unverified, so a function moved
/// next to it is refused rather than reported as another entity. A guide
/// added or removed puts its template's name in the names the view
/// changes.
#[test]
fn counterfactual_decltype_operands_are_unverified() {
    let guide = |u: &Unit, ns: &str| -> DeclId {
        let v: Vec<DeclId> = u
            .ast
            .members(u.ns(ns))
            .filter(|&m| u.ast.decls.get(m).kind() == DeclKind::CXXDeductionGuide)
            .collect();
        assert_eq!(v.len(), 1, "one guide in {ns}");
        v[0]
    };
    // `f` moved from C; in the moved program `decltype(A::W(0))` is
    // `W<int>`, the type of C's `f`: one entity.
    let u = parse(
        "namespace A { template<class T> struct W { W(T); }; W(int) -> W<long>; }
         namespace C { void f(A::W<int>); }
         namespace B { void f(decltype(A::W(0))); }",
    );
    let (a, b, c) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")), NsRef::Real(u.ns("C")));
    let (gd, moved) = (guide(&u, "A"), u.decl("C", "f"));
    let cf = NsCounterfactual {
        add: &[(b, moved)],
        remove: &[(a, gd), (c, moved)],
        ..Default::default()
    };
    let res = u.view(b, u.id("f"), &cf);
    assert!(res.as_ref().map_or(true, |x| x.found.len() == 1), "{res:?}");
    assert_eq!(u.qe("B", "f", &cf), NsViewError::Unanswerable(moved));
    // The same with `f` starting in A, its parameter `::A::W<int>`.
    let u = parse(
        "namespace A { template<class T> struct W { W(T); }; W(int) -> W<long>;
                       void f(::A::W<int>); }
         namespace B { void f(decltype(A::W(0))); }",
    );
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let (gd, moved) = (guide(&u, "A"), u.decl("A", "f"));
    let cf = NsCounterfactual {
        add: &[(b, moved)],
        remove: &[(a, gd), (a, moved)],
        ..Default::default()
    };
    let res = u.view(b, u.id("f"), &cf);
    assert!(res.as_ref().map_or(true, |x| x.found.len() == 1), "{res:?}");
    assert_eq!(u.qe("B", "f", &cf), NsViewError::Unanswerable(moved));
    // Without the guide removed, the types differ (`W<long>` against
    // `W<int>`) yet `decltype` still makes B's `f` unverified.
    let cf = NsCounterfactual { add: &[(b, moved)], remove: &[(a, moved)], ..Default::default() };
    assert_eq!(u.qe("B", "f", &cf), NsViewError::Unanswerable(moved));
}

/// Declarations the view leaves in place are regrouped into entities
/// under the view: two functions of `B` that redeclare one entity in the
/// unit (`W` is `::W`) are two once `A`'s `W` and its guide move before
/// them, so the lookup is refused (found by the generator).
#[test]
fn counterfactual_unmoved_redeclarations_regroup() {
    let u = parse(
        "template <class X> struct W { W(X); };
         namespace A { template <class X> struct W { W(X); }; W(int) -> W<long>; }
         namespace B { void f(W<int>); void f(decltype(W(0))); }
         namespace C { struct Z {}; }",
    );
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let moved: Vec<DeclId> = u.ast.members(u.ns("A")).collect();
    let add: Vec<(NsRef, DeclId)> = moved.iter().map(|&m| (b, m)).collect();
    let remove: Vec<(NsRef, DeclId)> = moved.iter().map(|&m| (a, m)).collect();
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    assert!(matches!(u.qe("B", "f", &cf), NsViewError::Unanswerable(_)));
    // Removing only the guide changes `W`'s meaning: refused too.
    // Removing `Z`, after them, changes nothing they read (R0): the
    // entity stays one.
    let pick = |k: DeclKind| -> Vec<(NsRef, DeclId)> {
        moved.iter().filter(|&&m| u.ast.decls.get(m).kind() == k).map(|&m| (a, m)).collect()
    };
    let guide = pick(DeclKind::CXXDeductionGuide);
    let cf = NsCounterfactual { remove: &guide, ..Default::default() };
    assert!(matches!(u.qe("B", "f", &cf), NsViewError::Unanswerable(_)));
    let gone: Vec<(NsRef, DeclId)> = vec![(NsRef::Real(u.ns("C")), u.decl("C", "Z"))];
    let cf = NsCounterfactual { remove: &gone, ..Default::default() };
    let res = u.view(b, u.id("f"), &cf).expect("answered");
    assert_eq!(res.found.len(), 1, "{res:?}");
}

/// Views the contract must answer (not refuse), each checked against the
/// moved program: parameters of library types declared before the edit
/// (a stand-in for `<string>` and `<vector>`: an inline namespace,
/// default template arguments, a typedef of a specialization), a class
/// moved with its functions, a class found through a using-directive of
/// the translation unit, and a lookup the move makes ambiguous (two
/// entities, through two using-directives).
#[test]
fn counterfactual_completeness_corpus() {
    let std_prefix = "namespace std {
           template <class C> struct char_traits {};
           template <class T> struct allocator {};
           inline namespace __cxx11 {
             template <class C, class Tr = char_traits<C>, class A = allocator<C>>
             class basic_string {};
           }
           typedef basic_string<char> string;
           template <class T, class A = allocator<T>> class vector {};
         }\n";
    let lib = format!(
        "{std_prefix}namespace A {{ void f(std::string); void f(const std::vector<int>&); }}
         namespace B {{ void f(long); void f(std::string, int); }}"
    );
    let u = parse(&lib);
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let fs: Vec<DeclId> = u.ast.lookup_local(u.ns("A"), u.id("f")).iter().collect();
    let add: Vec<_> = fs.iter().map(|&d| (b, d)).collect();
    let remove: Vec<_> = fs.iter().map(|&d| (a, d)).collect();
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    harness_take();
    let found = u.view(b, u.id("f"), &cf).expect("answered");
    assert_eq!(found.found.len(), 4);
    let with_class = "namespace A { struct S {}; void f(S); void g(const S&); }
                      namespace B { void f(int); void g(long); }";
    assert_eq!(
        move_names(with_class, &["S", "f", "g"], &["f", "g", "S"]),
        ["", "", "", "f@2 own; f@1 own", "g@2 own; g@1 own", "S@1 own"]
    );
    let dir = "namespace D { struct S {}; } using namespace D;
               namespace A { void f(S); } namespace B { void f(long); }";
    assert_eq!(move_names(dir, &["f"], &["f"]), ["", "f@2 own; f@2 own"]);
    let amb = "namespace C {} namespace D { int x; } namespace A { int x; }
               namespace N { using namespace C; using namespace D; }";
    let u = parse(amb);
    let (a, c) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("C")));
    let var = u.decl("A", "x");
    let cf = NsCounterfactual { add: &[(c, var)], remove: &[(a, var)], ..Default::default() };
    let found = u.view(NsRef::Real(u.ns("N")), u.id("x"), &cf).expect("answered");
    assert_eq!(found.found.len(), 2, "ambiguous: two entities");
    // A direct nested class named through its class, after the front
    // (CONTENT by C2).
    let nested = "namespace A { void f(int); } struct Outer { struct Inner {}; };
                  namespace B { void f(Outer::Inner); void f(long); }";
    assert_eq!(move_names(nested, &["f"], &["f"]), ["", "f@2 own; f@2 own; f@1 own"]);
    // An elaborated-type-specifier naming a class of the prefix (E1).
    let elab = "struct tm { int x; }; namespace A { void f(struct tm*); }
                namespace B { void f(long); }";
    assert_eq!(move_names(elab, &["f"], &["f"]), ["", "f@2 own; f@1 own"]);
    // A base-less class moved with its hidden friend and a namespace
    // `operator<<`.
    let u = parse(
        "struct Q {};
         namespace A { struct S { friend int operator<<(int, const S&); };
                       int operator<<(long, const S&); }
         namespace B { int operator<<(int, const Q&); }",
    );
    let (add, remove) = move_view(&u, "A", "B", &["#0", "#1"]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let shl = DeclName::operator(OverloadedOperator::LessLess);
    let found = u.view(NsRef::Real(u.ns("B")), shl, &cf).expect("answered");
    assert_eq!(found.found.len(), 2, "{found:?}");
    // Library templates whose defaults are identity-only (rule T), with
    // the class moved along.
    let lib = format!(
        "{std_prefix}namespace std {{
           template <class T> struct default_delete {{}};
           template <class T, class D = default_delete<T>> class unique_ptr {{}};
         }}
         namespace A {{ struct S {{}}; void f(std::vector<S>); void f(std::unique_ptr<S>); }}
         namespace B {{ void f(long); }}"
    );
    let u = parse(&lib);
    let (add, remove) = move_view(&u, "A", "B", &["#0", "#1", "#2"]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let found = u.view(b_of(&u), u.id("f"), &cf).expect("answered");
    assert_eq!(found.found.len(), 3, "{found:?}");
    let counts = harness_take();
    println!("corpus harness: {counts:?}");
    assert_eq!(counts.refused, 0, "{counts:?}");
    assert!(counts.matched >= 14, "{counts:?}");
}

/// Namespace `B` of `u`.
fn b_of(u: &Unit) -> NsRef {
    NsRef::Real(u.ns("B"))
}

/// An entity declared in `::` and also named by `::`'s own `using ::f;`
/// is reported as declared under a view too, where the using-declaration's
/// recomputed set is reported whole at its first shadow (found by the
/// generator).
#[test]
fn counterfactual_self_using_reports_the_declaration() {
    let u = parse(
        "void f(char); namespace D { void f(char); }
         using ::f; void f(long);
         namespace A { using namespace D; }
         using ::f;
         namespace B { }",
    );
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let dir = u.ast.members(u.ns("A")).next().expect("the directive");
    let cf = NsCounterfactual { add: &[(b, dir)], remove: &[(a, dir)], ..Default::default() };
    let tu = NsRef::Real(u.ast.tu);
    let r = lookup_in_namespace(&u.ast, tu, u.id("f"), &cf).expect("answered");
    assert_eq!(r.found.len(), 2, "{r:?}");
    assert!(r.found.iter().all(|x| x.how == NsHow::Own), "{r:?}");
    assert_view_matches_move(&u, &cf, tu, u.id("f"));
}

/// Two using-declarations of `::g` in `A`: the table keeps the later
/// one's shadow; moving it out leaves the earlier one (found by the
/// generator).
#[test]
fn counterfactual_duplicate_using_declaration_left() {
    let u = parse("void g(char); namespace A { using ::g; using ::g; } namespace B { }");
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let usings: Vec<DeclId> = u
        .ast
        .members(u.ns("A"))
        .filter(|&m| u.ast.decls.get(m).kind() == DeclKind::Using)
        .collect();
    for (i, &mv) in usings.iter().enumerate() {
        let cf = NsCounterfactual { add: &[(b, mv)], remove: &[(a, mv)], ..Default::default() };
        let r = lookup_in_namespace(&u.ast, a, u.id("g"), &cf).expect("answered");
        assert_eq!(r.found.len(), 1, "moving using {i}: {r:?}");
        let NsHow::UsingDecl(how) = &r.found[0].how else { panic!("{r:?}") };
        assert_eq!(how.using_decl, Some(usings[1 - i]), "{r:?}");
        assert_view_matches_move(&u, &cf, a, u.id("g"));
        assert_view_matches_move(&u, &cf, b, u.id("g"));
    }
}

/// A using-declaration moved to `B` names an entity by its latest
/// declaration before `B` (found by the generator), and one redeclared
/// between `B`'s openings has no single answer (refused, or the set
/// flagged as not recomputed).
#[test]
fn counterfactual_moved_using_reports_latest_before_destination() {
    for (src, answered) in [
        ("void f(int); namespace A { using ::f; } void f(int); namespace B { }", true),
        (
            "void f(int); namespace A { using ::f; } namespace B { } void f(int); namespace B { }",
            false,
        ),
    ] {
        let u = parse(src);
        let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
        let ud = u.ast.members(u.ns("A")).next().expect("the using-declaration");
        let cf = NsCounterfactual { add: &[(b, ud)], remove: &[(a, ud)], ..Default::default() };
        let res = lookup_in_namespace(&u.ast, b, u.id("f"), &cf);
        if answered {
            let res = res.expect("answered");
            let fs: Vec<DeclId> = u.ast.lookup_local(u.ast.tu, u.id("f")).to_vec();
            let latest = u.ast.redecls_of(fs[0]).max_by_key(|d| d.index()).expect("a decl");
            assert_eq!(res.found.len(), 1, "{res:?}");
            assert_eq!(res.found[0].decl, NsRef::Real(latest), "{res:?}");
            assert_view_matches_move(&u, &cf, b, u.id("f"));
        } else {
            // Refused, or flagged as not recomputed.
            let flagged = res.as_ref().is_ok_and(|r| {
                r.found.iter().all(
                    |x| matches!(&x.how, NsHow::UsingDecl(h) if h.set == NsUsingSet::NotRecomputed),
                )
            });
            assert!(flagged || matches!(res, Err(NsViewError::Unanswerable(_))), "{res:?}");
        }
    }
}

/// A value is read from the written type only: a non-type template
/// argument in a nested-name prefix (`W<sizeof(S)>::Inner`, a member of
/// a specialization, whose canonical type keeps no argument) makes the
/// signature unverified, so `B`'s two `f`, two entities in the unit and
/// one once `A`'s `T` moves before `S`, are refused.
#[test]
fn counterfactual_value_in_written_prefix() {
    for member in ["struct Inner {};", "enum Inner {};"] {
        let u = parse(&format!(
            "template <int N> struct W {{ {member} }};
             using T = char[4];
             namespace A {{ using T = char[8]; }}
             namespace B {{ struct S {{ T x; }}; void f(W<sizeof(S)>::Inner);
                            void f(W<8>::Inner); }}"
        ));
        let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
        let t = u.decl("A", "T");
        let cf = NsCounterfactual { add: &[(b, t)], remove: &[(a, t)], ..Default::default() };
        assert!(matches!(u.qe("B", "f", &cf), NsViewError::Unanswerable(_)), "{member}");
    }
}

/// Route uniqueness: an entity reached both through a kept edge and an
/// added one (a moved using-declaration or using-directive) has the
/// route the paste puts first, so the lookup is refused; an added route
/// that is the only one is answered.
#[test]
fn counterfactual_route_through_added_edge() {
    // A moved `using ::g;` beside `B`'s own (in `B`, in its inline
    // namespace, or reached through `C`'s directive).
    for (src, at) in [
        ("void g(char); namespace A { using ::g; } namespace B { using ::g; }", "B"),
        (
            "void g(char); namespace A { using ::g; }
             namespace B { inline namespace I { using ::g; } }",
            "B",
        ),
        (
            "void g(char); namespace A { using ::g; } namespace B { using ::g; }
             namespace C { using namespace B; }",
            "C",
        ),
    ] {
        let u = parse(src);
        let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
        let ud = u.ast.members(u.ns("A")).next().expect("the using-declaration");
        let cf = NsCounterfactual { add: &[(b, ud)], remove: &[(a, ud)], ..Default::default() };
        assert_eq!(u.qe(at, "g", &cf), NsViewError::Unanswerable(ud), "{src}");
    }
    // A moved directive reaching `E` beside `B`'s kept one; `F` only
    // through the moved one.
    let u = parse(
        "namespace E { int x; } namespace F { int y; }
         namespace C { using namespace E; }
         namespace D { using namespace E; using namespace F; }
         namespace A { using namespace D; }
         namespace B { using namespace C; }",
    );
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let dir = u.ast.members(u.ns("A")).next().expect("the directive");
    let cf = NsCounterfactual { add: &[(b, dir)], remove: &[(a, dir)], ..Default::default() };
    assert_eq!(u.qe("B", "x", &cf), NsViewError::Unanswerable(dir));
    assert_eq!(u.qc("B", "y", &cf), "y@1 dir[D,F]@4/own");
}

/// A view's `add` or `remove` list.
type Edits = Vec<(NsRef, DeclId)>;

fn pp_move(u: &Unit, name: &str) -> Result<NsLookup, NsViewError> {
    let (add, remove) = move_view(u, "S", "T", &[name]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    lookup_in_namespace(&u.ast, NsRef::Real(u.ns("T")), u.id(name), &cf)
}

#[test]
fn moved_declaration_macro_state_checks_all_points_in_an_opening() {
    let u = parse(
        "#define NAME f\n\
         namespace S { void NAME(); }\n\
         namespace T {\n\
         int before;\n\
         #pragma push_macro(\"NAME\")\n\
         #undef NAME\n\
         #define NAME g\n\
         int anchor;\n\
         #pragma pop_macro(\"NAME\")\n\
         int after;\n\
         }\n",
    );
    let moved =
        u.src.replace("void NAME();", "").replace("int anchor;", "void NAME(); int anchor;");
    let m = parse(&moved);
    assert_eq!(m.qi("T", "f"), "");
    assert!(m.qi("T", "g").ends_with(" own"));
    let state_at = |member| {
        let at = u.ast.decl_extent(u.decl("T", member)).unwrap().full.lo;
        u.ast.macro_state_at_checked(u.sym("NAME"), at).unwrap().unwrap()
    };
    assert_eq!(state_at("before"), state_at("after"));
    assert_ne!(state_at("before"), state_at("anchor"));
    assert_eq!(pp_move(&u, "f"), Err(NsViewError::MacroStateDiffers(u.sym("NAME"))));
}

#[test]
fn moved_declaration_macro_state_uses_definition_identity_and_include_order() {
    let src = "#define NAME f
namespace S { void NAME(); }
namespace T {
#include \"change.h\"
int after;
}
";
    for (header, expected) in [
        ("#define NAME f\n", true),
        ("#undef NAME\n#define NAME g\n", false),
        (
            "#pragma push_macro(\"NAME\")\n#undef NAME\n#define NAME g\n#pragma pop_macro(\"NAME\")\n",
            true,
        ),
    ] {
        let u = parse_checked_with_headers(src, true, &[("change.h", header)]).unwrap();
        let answer = pp_move(&u, "f");
        if expected {
            assert_eq!(answer.unwrap().found.len(), 1, "{header}");
        } else {
            assert_eq!(answer, Err(NsViewError::MacroStateDiffers(u.sym("NAME"))));
        }
    }
}

#[test]
fn moved_declaration_macro_state_includes_nested_expansions_and_pastes() {
    for (src, macro_name) in [
        (
            "#define OUTER INNER\n#define INNER f\nnamespace S { void OUTER(); }\n\
             #define f g\nnamespace T {}\n",
            "f",
        ),
        (
            "#define CAT(a,b) a##b\nnamespace S { void CAT(f,oo)(); }\n\
             #define foo g\nnamespace T {}\n",
            "foo",
        ),
    ] {
        let u = parse(src);
        let answer = pp_move(&u, macro_name);
        assert_eq!(answer, Err(NsViewError::MacroStateDiffers(u.sym(macro_name))));
    }
}

#[test]
fn moved_declaration_position_builtins_require_literal_uses_in_bodies() {
    for src in [
        "namespace S { int f(int = __LINE__); } namespace T {}",
        "namespace S { void f(const char* = __FILE__); } namespace T {}",
        "namespace S { int f() { return __COUNTER__; } } namespace T {}",
        "#define CAT0(a,b) a##b
#define CAT(a,b) CAT0(a,b)
int item4;
namespace S { int f() { return CAT(item,__LINE__); } }
namespace T {}",
    ] {
        let answer = pp_move(&parse(src), "f");
        assert_eq!(answer, Err(NsViewError::PositionBuiltin), "{src}");
    }
    for body in ["__LINE__", "ID(__LINE__)"] {
        let u = parse(&format!(
            "#define ID(x) x\nnamespace S {{ int f() {{ return {body}; }} }} namespace T {{}}"
        ));
        assert_eq!(pp_move(&u, "f").unwrap().found.len(), 1);
    }
}

#[test]
fn kept_position_expansions_can_change_after_a_paste() {
    for (src, name) in [
        (
            "#define CAT0(a,b) a##b\n#define CAT(a,b) CAT0(a,b)\nnamespace S { void moved(); }\nnamespace T {\nvoid CAT(f,__LINE__)();\n}",
            "f5",
        ),
        (
            "namespace S { void moved(); }\nnamespace T {\n#if __LINE__ == 3\nvoid kept();\n#endif\n}",
            "kept",
        ),
    ] {
        let unit = parse(src);
        let (add, remove) = move_view(&unit, "S", "T", &["moved"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        let moved = moved_sources(&unit, &cf).unwrap();
        let found = |u: &Unit| {
            lookup_in_namespace(&u.ast, NsRef::Real(u.ns("T")), u.id(name), &NsCounterfactual::NONE)
                .unwrap()
                .found
                .len()
        };
        assert_eq!(found(&unit), 1, "{src}");
        assert_eq!(found(&parse(&moved[0])), 0, "{src}");
        assert_eq!(found(&parse(moved.last().unwrap())), 1, "{src}");
        assert_eq!(unit.qe("T", name, &cf), NsViewError::PositionBuiltin, "{src}");
    }
    let control = parse(
        "#define CAT0(a,b) a##b\n#define CAT(a,b) CAT0(a,b)\nvoid CAT(f,__LINE__)();\nnamespace S { void f(); } namespace T {}",
    );
    assert_eq!(pp_move(&control, "f").unwrap().found.len(), 1);
}

#[test]
fn edits_in_repeated_headers_check_hazards_in_other_inclusions() {
    let includes = "#include \"h.h\"\n#define SECOND\n#include \"h.h\"\n";
    let found_kept = |u: &Unit| {
        lookup_in_namespace(&u.ast, NsRef::Real(u.ns("T")), u.id("kept"), &NsCounterfactual::NONE)
            .unwrap()
            .found
            .len()
    };
    let mut refusals = Vec::new();
    for moving in [true, false] {
        let decl = "void\nmoved();";
        let (src, header) = if moving {
            (
                format!("namespace S {{ {decl} }}\n{includes}"),
                "#ifndef SECOND\nnamespace T { }\n#endif\n#ifdef SECOND\n#if __LINE__ == 5\nnamespace T { void kept(); }\n#endif\n#endif\n".to_owned(),
            )
        } else {
            (
                includes.to_owned(),
                format!(
                    "#ifndef SECOND\nnamespace S {{ {decl} }}\n#endif\n#ifdef SECOND\n#if __LINE__ == 6\nnamespace T {{ void kept(); }}\n#endif\n#endif\n"
                ),
            )
        };
        for hazardous in [true, false] {
            let header = if hazardous {
                header.clone()
            } else {
                header.replace("__LINE__ == 5", "1").replace("__LINE__ == 6", "1")
            };
            let unit = parse_checked_with_headers(&src, true, &[("h.h", &header)]).unwrap();
            assert_eq!(found_kept(&unit), 1);
            let edited = if moving {
                header.replace("namespace T { }", &format!("namespace T {{ {decl} }}"))
            } else {
                header.replace(decl, "")
            };
            let edited_src = src.replace(decl, "");
            let moved = parse_checked_with_headers(&edited_src, true, &[("h.h", &edited)]).unwrap();
            // T disappears completely in the hazardous cut.
            let kept = moved.ast.lookup_local(moved.ast.tu, moved.id("T")).iter().next();
            assert_eq!(kept.map_or(0, |_| found_kept(&moved)), usize::from(!hazardous));

            let t = NsRef::Real(unit.ns("T"));
            let d = unit.decl("S", "moved");
            let add = [(t, d)];
            let cf = NsCounterfactual {
                add: if moving { &add } else { &[] },
                remove: &[(NsRef::Real(unit.ns("S")), d)],
                ..Default::default()
            };
            let answer = lookup_in_namespace(&unit.ast, t, unit.id("kept"), &cf);
            if hazardous {
                refusals.push(answer);
            } else {
                assert_eq!(answer.unwrap().found.len(), 1, "moving={moving}");
            }
        }
    }
    assert_eq!(refusals, [Err(NsViewError::PositionBuiltin), Err(NsViewError::PositionBuiltin)]);
}

#[test]
fn repeated_header_edits_can_shift_the_end_of_a_kept_expansion() {
    let wrapper = "#define G0(a,b) a##b
#define G(a,b) G0(a,b)
#define WRAP(...) namespace R { void G(kept, __LINE__)(); }
";
    let includes = "#include \"h.h\"\n#define TWO\n#include \"h.h\"\n";
    let prefix = "#undef BEGIN
#undef TAIL
#ifdef TWO
#define BEGIN WRAP(
#define TAIL
#else
#define BEGIN
#define TAIL void tail(
#endif
BEGIN
";
    let cut = "void\nmoved();";
    let plain_count = |u: &Unit, name| {
        lookup_in_namespace(&u.ast, NsRef::Real(u.ns("R")), u.id(name), &NsCounterfactual::NONE)
            .unwrap()
            .found
            .len()
    };
    let mut refusals = Vec::new();
    for pasting in [false, true] {
        let (src, header, changed, original, shifted) = if pasting {
            (
                format!("{wrapper}namespace S {{ {cut} }}\n{includes}"),
                format!("{prefix}namespace T {{ }}\nTAIL );\n"),
                format!("{prefix}namespace T {{\n{cut}\n}}\nTAIL );\n"),
                "kept12",
                "kept15",
            )
        } else {
            (
                format!("{wrapper}{includes}namespace T {{ }}\n"),
                format!("{prefix}namespace S {{ {cut} }}\nTAIL );\n"),
                format!("{prefix}namespace S {{ }}\nTAIL );\n"),
                "kept13",
                "kept12",
            )
        };
        let unit = parse_checked_with_headers(&src, true, &[("h.h", &header)]).unwrap();
        let edited =
            parse_checked_with_headers(&src.replace(cut, ""), true, &[("h.h", &changed)]).unwrap();
        assert_eq!(plain_count(&unit, original), 1, "pasting={pasting}");
        assert_eq!(plain_count(&edited, original), 0, "pasting={pasting}");
        assert_eq!(plain_count(&edited, shifted), 1, "pasting={pasting}");
        let from = NsRef::Real(unit.ns("S"));
        let to = NsRef::Real(unit.ns("T"));
        let d = unit.decl("S", "moved");
        let add = [(to, d)];
        let cf = NsCounterfactual {
            add: if pasting { &add } else { &[] },
            remove: &[(from, d)],
            ..Default::default()
        };
        refusals.push(lookup_in_namespace(
            &unit.ast,
            NsRef::Real(unit.ns("R")),
            unit.id(original),
            &cf,
        ));
    }
    assert_eq!(refusals, [Err(NsViewError::PositionBuiltin), Err(NsViewError::PositionBuiltin)]);
}

#[test]
fn a_cut_can_remove_a_counter_in_a_straddling_expansion() {
    let src = "#define WRAP(...) __VA_OPT__(constexpr int used = __COUNTER__;)
#include \"h.h\"
#define TWO
#include \"h.h\"
constexpr int observed = __COUNTER__;
static_assert(observed == 1);
";
    let header = "#undef BEGIN
#undef TAIL
#ifdef TWO
#define BEGIN WRAP(
#define TAIL
#else
#define BEGIN namespace S {
#define TAIL } void tail(
#endif
BEGIN
void
moved();
TAIL );
";
    let unit = parse_checked_with_headers(src, true, &[("h.h", header)]).unwrap();
    let edited = header.replace("void\nmoved();", "");
    parse_checked_with_headers(&src.replace("== 1", "== 0"), true, &[("h.h", &edited)]).unwrap();
    let cf = NsCounterfactual {
        remove: &[(NsRef::Real(unit.ns("S")), unit.decl("S", "moved"))],
        ..Default::default()
    };
    assert_eq!(
        lookup_in_namespace(&unit.ast, NsRef::Real(unit.ast.tu), unit.id("observed"), &cf),
        Err(NsViewError::PositionBuiltin)
    );
}

#[test]
fn a_position_sensitive_invocation_spanning_files_has_no_macro_history() {
    for (body, has_history) in [
        ("namespace R { void kept(); }", true),
        ("namespace R { void G(kept, __LINE__)(); }", false),
    ] {
        let src = format!(
            "#define G0(a,b) a##b
#define G(a,b) G0(a,b)
#define WRAP(...) {body}
namespace S {{ void moved(); }}
namespace T {{}}
#include \"open.h\"
)
"
        );
        let unit = parse_checked_with_headers(&src, true, &[("open.h", "WRAP(\n")]).unwrap();
        let d = unit.decl("S", "moved");
        let at = unit.ast.decl_extent(d).unwrap().full.lo;
        assert_eq!(
            unit.ast.macro_state_at_checked(unit.sym("WRAP"), at).unwrap().is_some(),
            has_history
        );
    }
}

#[test]
fn a_cut_cannot_delete_a_hazard_kept_in_another_inclusion() {
    let src = "#include \"h.h\"\n#define SECOND\n#include \"h.h\"\n";
    let header = "#ifndef SECOND
#define SIDE S
#define NAME moved
#else
#define SIDE R
#define GLUE0(a,b) a##b
#define GLUE(a,b) GLUE0(a,b)
#define NAME GLUE(kept,__LINE__)
#endif
namespace SIDE { void NAME(); }
";
    let unit = parse_checked_with_headers(src, true, &[("h.h", header)]).unwrap();
    let kept = unit.id("kept10");
    assert_eq!(unit.ast.lookup_local(unit.ns("R"), kept).iter().count(), 1);
    let edited_header = header.replace("void NAME();", "");
    let edited = parse_checked_with_headers(src, true, &[("h.h", &edited_header)]).unwrap();
    assert!(edited.ast.lookup_local(edited.ns("R"), edited.id("kept10")).is_empty());

    let removed = unit.decl("S", "moved");
    let cf =
        NsCounterfactual { remove: &[(NsRef::Real(unit.ns("S")), removed)], ..Default::default() };
    assert_eq!(
        lookup_in_namespace(&unit.ast, NsRef::Real(unit.ns("R")), kept, &cf),
        Err(NsViewError::PositionBuiltin)
    );
}

#[test]
fn a_hazard_earlier_in_a_repeated_header_does_not_refuse_a_paste() {
    let src =
        "namespace S { void\nmoved(); }\n#include \"h.h\"\n#define SECOND\n#include \"h.h\"\n";
    let header = "#ifdef SECOND
#if __LINE__ == 2
namespace T { void kept(); }
#endif
#else
namespace T { }
#endif
";
    let unit = parse_checked_with_headers(src, true, &[("h.h", header)]).unwrap();
    let edited = header.replace("namespace T { }", "namespace T { void\nmoved(); }");
    let edited_src = src.replace("void\nmoved();", "");
    let edited = parse_checked_with_headers(&edited_src, true, &[("h.h", &edited)]).unwrap();
    assert_eq!(edited.ast.lookup_local(edited.ns("T"), edited.id("kept")).iter().count(), 1);
    assert_eq!(pp_move(&unit, "moved").unwrap().found.len(), 1);
}

#[test]
fn a_cut_can_remove_a_counter_expanded_in_another_inclusion() {
    let src = "#include \"h.h\"\n#define SECOND\n#include \"h.h\"\nconstexpr int observed = __COUNTER__;\nstatic_assert(observed == 1);";
    let decl = "int moved() { return VALUE; }";
    let header = format!(
        "#ifndef SECOND
#define SIDE S
#define VALUE 0
namespace S {{ void earlier(); }}
#else
#define SIDE R
#define VALUE __COUNTER__
#endif
namespace SIDE {{ {decl} }}
"
    );
    let unit = parse_checked_with_headers(src, true, &[("h.h", &header)]).unwrap();
    let edited = header.replace(decl, "");
    parse_checked_with_headers(&src.replace("== 1", "== 0"), true, &[("h.h", &edited)]).unwrap();

    let query = |name| {
        let cf = NsCounterfactual {
            remove: &[(NsRef::Real(unit.ns("S")), unit.decl("S", name))],
            ..Default::default()
        };
        lookup_in_namespace(&unit.ast, NsRef::Real(unit.ast.tu), unit.id("observed"), &cf)
    };
    assert_eq!(query("earlier").unwrap().found.len(), 1);
    assert_eq!(query("moved"), Err(NsViewError::PositionBuiltin));
}

#[test]
fn counter_removal_would_shift_an_expansion_in_a_later_header() {
    let src = "namespace S { int f() { return __COUNTER__; } }\n#include \"counter.h\"\nstatic_assert(observed == 1);";
    let headers = [("counter.h", "constexpr int observed = __COUNTER__;")];
    let unit = parse_checked_with_headers(src, true, &headers).unwrap();
    let from = NsRef::Real(unit.ns("S"));
    let removed = unit.decl("S", "f");
    let cf = NsCounterfactual { remove: &[(from, removed)], ..Default::default() };
    assert_eq!(
        lookup_in_namespace(&unit.ast, NsRef::Real(unit.ast.tu), unit.id("observed"), &cf),
        Err(NsViewError::PositionBuiltin)
    );
    let moved = src.replace("int f() { return __COUNTER__; }", "").replace("== 1", "== 0");
    parse_checked_with_headers(&moved, true, &headers).unwrap();
}

#[test]
fn a_header_inside_a_namespace_is_not_a_translation_unit_destination() {
    for wrapped in [false, true] {
        let include = "#include \"toggle.h\"\n";
        let src = if wrapped {
            format!("namespace S {{ void f(); }}\nnamespace N {{\n{include}}}")
        } else {
            format!("namespace S {{ void f(); }}\n{include}")
        };
        let headers = [("toggle.h", "#define f g\nint anchor;\n#undef f\n")];
        let unit = parse_checked_with_headers(&src, true, &headers).unwrap();
        let from = NsRef::Real(unit.ns("S"));
        let f = unit.decl("S", "f");
        let to = NsRef::New(0);
        let cf = NsCounterfactual {
            add: &[(to, f)],
            remove: &[(from, f)],
            new_ns: &[NewNs {
                parent: NsRef::Real(unit.ast.tu),
                name: unit.sym("T"),
                inline: false,
            }],
            ..Default::default()
        };
        let result = lookup_in_namespace(&unit.ast, to, unit.id("f"), &cf);
        if wrapped {
            assert_eq!(result.unwrap().found.len(), 1);
        } else {
            assert_eq!(result, Err(NsViewError::MacroStateDiffers(unit.sym("f"))));
        }
    }
}

#[test]
fn a_generated_namespace_checks_its_opening_tokens() {
    for (directive, inline, name) in [
        ("#define Fresh Changed", false, "Fresh"),
        ("#define namespace namespace", false, "namespace"),
        ("#define inline", true, "inline"),
    ] {
        let src = format!("namespace S {{ void moved(); }}\nnamespace T {{\n{directive}\n}}");
        let unit = parse(&src);
        let parent = NsRef::Real(unit.ns("T"));
        let from = NsRef::Real(unit.ns("S"));
        let d = unit.decl("S", "moved");
        let cf = NsCounterfactual {
            add: &[(NsRef::New(0), d)],
            remove: &[(from, d)],
            new_ns: &[NewNs { parent, name: unit.sym("Fresh"), inline }],
            ..Default::default()
        };
        if name == "Fresh" {
            let placements = moved_sources(&unit, &cf).unwrap();
            assert!(parse(&placements[0]).qi("T", "Fresh").ends_with("own"));
            let late = parse(placements.last().unwrap());
            assert_eq!(late.qi("T", "Fresh"), "");
            assert!(late.qi("T::Changed", "moved").ends_with("own"));
        }
        assert_eq!(
            unit.view(parent, unit.id("Fresh"), &cf),
            Err(NsViewError::MacroStateDiffers(unit.sym(name))),
        );
    }
    let unit = parse("namespace T {}");
    let cf = NsCounterfactual {
        new_ns: &[NewNs {
            parent: NsRef::Real(unit.ns("T")),
            name: unit.sym("Fresh"),
            inline: false,
        }],
        ..Default::default()
    };
    assert_eq!(unit.view(NsRef::Real(unit.ns("T")), unit.id("Fresh"), &cf).unwrap().found.len(), 1);
}

/// `moved` (members of namespace `from` by name; `#i` is its `i`-th
/// member across its openings) moved to `to`, as a view.
fn move_view(u: &Unit, from: &str, to: &str, moved: &[&str]) -> (Edits, Edits) {
    let (a, b) = (NsRef::Real(u.ns(from)), NsRef::Real(u.ns(to)));
    let ds: Vec<DeclId> = moved
        .iter()
        .map(|n| match n.strip_prefix('#') {
            Some(i) => {
                let i: usize = i.parse().expect("a member ordinal");
                u.ast
                    .redecls_of(u.ns(from))
                    .flat_map(|r| u.ast.members(r).collect::<Vec<_>>())
                    .nth(i)
                    .expect("the member")
            }
            None => u.decl(from, n),
        })
        .collect();
    (ds.iter().map(|&d| (b, d)).collect(), ds.iter().map(|&d| (a, d)).collect())
}

/// The distinct types (canonical, in the unmoved program) of the
/// declarations of `q` that `at` holds under `cf`: the entities a view
/// would report if it took every written type at face value.
fn naive_count(u: &Unit, cf: &NsCounterfactual<'_>, at: &str, q: &str) -> usize {
    let ast = &u.ast;
    let ns = u.ns(at);
    let plain = lookup_in_namespace(ast, NsRef::Real(ns), u.id(q), &NsCounterfactual::NONE)
        .expect("a plain lookup");
    let mut decls: Vec<DeclId> = plain
        .found
        .iter()
        .filter_map(|f| match f.decl {
            NsRef::Real(d) => Some(d),
            NsRef::New(_) => None,
        })
        .filter(|&d| !cf.remove.iter().any(|&(_, r)| ast.first(r) == ast.first(d)))
        .collect();
    for &(to, d) in cf.add {
        if to == NsRef::Real(ns) && u.name(d) == q {
            decls.push(d);
        }
    }
    let mut keys: Vec<String> = Vec::new();
    for d in decls {
        let typed = match ast.decls.get(d).kind() {
            DeclKind::FunctionTemplate => ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d),
            _ => d,
        };
        let key = match ast.decls.get(typed).ty() {
            Some(t) => format!("{:?}", ast.types.canonical(t)),
            None => format!("{:?}", ast.first(d)),
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys.len()
}

/// One negative twin: the view of the move refuses the lookup of `q` in
/// `at` by `rule`, and (when `live`) its gadget really changes the
/// answer: the moved program, at one placement or the other, has a
/// different number of entities named `q` in `at` than the written types
/// of the unmoved program would give.
struct Twin {
    tag: &'static str,
    src: &'static str,
    from: &'static str,
    to: &'static str,
    moved: &'static [&'static str],
    at: &'static str,
    q: &'static str,
    rule: &'static str,
    live: bool,
}

fn check_twin(t: &Twin) {
    let u = parse(t.src);
    let (add, remove) = move_view(&u, t.from, t.to, t.moved);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let at = NsRef::Real(u.ns(t.at));
    kiln_ast::ns_lookup::view_tally();
    let r = lookup_in_namespace(&u.ast, at, u.id(t.q), &cf);
    let used = kiln_ast::ns_lookup::view_tally();
    let refused = match &r {
        Err(_) => true,
        Ok(r) => u.canonical(r, &cf).is_none(),
    };
    assert!(refused, "{}: the view answers {:?}", t.tag, r.map(|r| u.render(&r, &cf)));
    assert!(
        used.iter().any(|&(n, _)| n == t.rule),
        "{}: refused, but not by {} ({used:?})",
        t.tag,
        t.rule
    );
    // The harness agrees (a refusal is never checked further).
    let _ = u.view(at, u.id(t.q), &cf);
    if !t.live {
        return;
    }
    let naive = naive_count(&u, &cf, t.at, t.q);
    let sources = moved_sources(&u, &cf).expect("a spellable move");
    // A placement kiln rejects (the paste precedes a name it uses) shows
    // nothing.
    let counts: Vec<usize> = sources
        .iter()
        .filter_map(|s| parse_moved(s))
        .map(|m| {
            lookup_in_namespace(&m.ast, NsRef::Real(m.ns(t.at)), m.id(t.q), &NsCounterfactual::NONE)
                .expect("a plain lookup")
                .found
                .len()
        })
        .collect();
    assert!(
        counts.iter().any(|&c| c != naive),
        "{}: the gadget is dead (written types give {naive}, the moved program {counts:?})",
        t.tag
    );
}

/// spec/ast.md §4.3.1: a negative twin for every refusing rule of tables
/// A and C, and the predicted holes of round 15 (`T-*`): the view
/// refuses by that rule, and the gadget is live where it can be (a
/// difference the written types do not show). `K` and `injected` refuse
/// shapes whose difference the twin does not exhibit: only the refusal
/// is asserted.
#[test]
#[allow(clippy::too_many_lines)] // One table of cases.
fn counterfactual_negative_twins() {
    const W: &str = "typedef char T[4];
        template<int N> struct W { typedef int Inner; };
        template<> struct W<8> { typedef char Inner; };";
    let twins = [
        Twin {
            tag: "content-base",
            src: "struct B1 { typedef int Inner; }; struct B2 { typedef char Inner; }; typedef B1 Base;
                  namespace A { typedef B2 Base; }
                  namespace B { struct D : Base {}; void f(D::Inner); void f(char); }",
            from: "A", to: "B", moved: &["Base"], at: "B", q: "f", rule: "-A:content", live: true,
        },
        Twin {
            tag: "content-cond",
            src: "typedef char T[4];
                  template<bool C, class X, class Y> struct Cond { typedef X type; };
                  template<class X, class Y> struct Cond<false, X, Y> { typedef Y type; };
                  struct B1 { typedef int Inner; }; struct B2 { typedef char Inner; };
                  namespace A { typedef char T[8]; }
                  namespace B { struct S { T x; }; struct D : Cond<sizeof(S) == 8, B2, B1>::type {};
                                void f(D::Inner); void f(char); }",
            from: "A", to: "B", moved: &["T"], at: "B", q: "f", rule: "-A:content", live: true,
        },
        Twin {
            tag: "E2",
            src: "namespace A { void f(struct S*); } namespace B { void f(struct S*); }",
            from: "A", to: "B", moved: &["f"], at: "B", q: "f", rule: "-A:E2", live: true,
        },
        Twin {
            tag: "E1",
            src: "namespace A { namespace B {} struct S; void f(struct S*); namespace B { void f(A::S*); } }",
            from: "A", to: "A::B", moved: &["f"], at: "A::B", q: "f", rule: "-A:E1", live: true,
        },
        Twin {
            tag: "chain",
            src: "typedef int T; namespace A { void f(T); } namespace B { typedef char T; void f(char); }",
            from: "A", to: "B", moved: &["f"], at: "B", q: "f", rule: "-A:chain", live: true,
        },
        Twin {
            tag: "delta",
            src: "typedef int T; namespace A { typedef char T; } namespace B { void f(T); void f(char); }",
            from: "A", to: "B", moved: &["T"], at: "B", q: "f", rule: "-A:delta", live: true,
        },
        Twin {
            tag: "T-P2",
            src: "typedef char T[4];
                  template<class X, int N = sizeof(X)> struct V { typedef int type; };
                  template<class X> struct V<X, 8> { typedef char type; };
                  template<class X, class Y = typename V<X>::type> struct P2 {};
                  namespace A { typedef char T[8]; }
                  namespace B { struct S { T x; }; void f(P2<S>); void f(P2<S, char>); }",
            from: "A", to: "B", moved: &["T"], at: "B", q: "f", rule: "-C:T", live: true,
        },
        Twin {
            tag: "T-P3",
            src: "int probe(...); template<class X, class Y = decltype(probe(X()))> struct P3 {};
                  namespace N { struct K {}; } namespace A { char probe(N::K); }
                  namespace B { void f(P3<N::K>); void f(P3<N::K, char>); }",
            from: "A", to: "N", moved: &["probe"], at: "B", q: "f", rule: "-C:T", live: true,
        },
        Twin {
            tag: "value",
            src: const_format(W, "namespace A { typedef char T[8]; }
                  namespace B { struct S { T x; }; void f(W<sizeof(S)>::Inner); void f(char); }"),
            from: "A", to: "B", moved: &["T"], at: "B", q: "f", rule: "-B:value", live: true,
        },
        Twin {
            tag: "form",
            src: "int probe(...); namespace N { struct K {}; } namespace A { char probe(N::K); }
                  namespace B { void f(decltype(probe(N::K()))); void f(char); }",
            from: "A", to: "N", moved: &["probe"], at: "B", q: "f", rule: "-B:form", live: true,
        },
        Twin {
            tag: "kind",
            src: "typedef char T[4];
                  template<class X, int N = sizeof(X)> struct V { typedef int type; };
                  template<class X> struct V<X, 8> { typedef char type; };
                  template<class X> using Al = typename V<X>::type;
                  namespace A { typedef char T[8]; }
                  namespace B { struct S { T x; }; void f(Al<S>); void f(char); }",
            from: "A", to: "B", moved: &["T"], at: "B", q: "f", rule: "-A:kind", live: true,
        },
        Twin {
            tag: "typedef",
            src: const_format(W, "namespace A { typedef char T[8]; }
                  namespace B { struct S { T x; }; typedef W<sizeof(S)>::Inner I; void f(I); void f(char); }"),
            from: "A", to: "B", moved: &["T"], at: "B", q: "f", rule: "-A:typedef", live: true,
        },
        Twin {
            // A redeclaration after the front adds a default naming `S`:
            // with `S` moved into `M`'s inline namespace (pasted first),
            // it names `M::I::S` (round 16).
            tag: "T-redecl-default",
            src: "struct S {}; typedef S GS;
                  namespace M { template<class X, class Y> struct P {}; inline namespace I { } }
                  namespace A { struct S { char c; }; }
                  namespace M { template<class X, class Y = S> struct P; }
                  namespace B { void f(M::P<int>); void f(M::P<int, GS>); }",
            from: "A",
            to: "M::I",
            moved: &["S"],
            at: "B",
            q: "f",
            rule: "-C:T",
            live: true,
        },
        Twin {
            // Two declarations of one function moved together: one reads
            // `A`'s `Base`, so they split once moved away from it
            // (found by the generator, round 16).
            tag: "chain-moved-redecls",
            src: "struct B2 {}; struct B1 {}; typedef B1 Base;
                  namespace A { void g(struct B2*); typedef B2 Base; void g(Base*); }
                  namespace B { }",
            from: "A",
            to: "B",
            moved: &["#0", "#2"],
            at: "B",
            q: "g",
            rule: "-A:chain",
            live: true,
        },
        Twin {
            tag: "not-signature",
            src: "struct S {}; namespace A { typedef int S; }
                  namespace B { template<class X> void f(X, S); template<class X> void f(X, int); }",
            from: "A", to: "B", moved: &["S"], at: "B", q: "f", rule: "-not-signature", live: true,
        },
        Twin {
            tag: "K-base-found-member",
            src: "struct B1 { typedef int Inner; };
                  namespace A { struct C : B1 { friend void f(C*, Inner); }; }
                  namespace B { void f(int); void f(char); }",
            from: "A", to: "B", moved: &["C"], at: "B", q: "f", rule: "-C:K-base-found", live: false,
        },
        Twin {
            tag: "K-base-found-partial-spec",
            src: "typedef char Tag;
                  typedef double Arg;
                  template<class T> struct Facade { int unrelated; };
                  template<class T> struct Facade<T*> { typedef int Tag; };
                  namespace A { struct It : Facade<Arg> { friend void f(Tag); }; }
                  namespace B { typedef int* Arg; void f(char); void f(int); }",
            from: "A", to: "B", moved: &["It"], at: "B", q: "f", rule: "-C:K-base-found", live: false,
        },
        Twin {
            tag: "K-base-found-explicit-spec",
            src: "typedef char Tag;
                  typedef double Arg;
                  template<class T> struct Facade { int unrelated; };
                  template<> struct Facade<int> { typedef int Tag; };
                  namespace A { struct It : Facade<Arg> { friend void f(Tag); }; }
                  namespace B { typedef int Arg; void f(char); void f(int); }",
            from: "A", to: "B", moved: &["It"], at: "B", q: "f", rule: "-C:K-base-found", live: false,
        },
        Twin {
            tag: "K-base-found-injected",
            src: "struct Base {};
                  namespace A { struct D : Base { friend void f(Base); }; }
                  namespace B { void f(int); void f(char); }",
            from: "A", to: "B", moved: &["D"], at: "B", q: "f", rule: "-C:K-base-found", live: false,
        },
        Twin {
            tag: "K-base-open-tparam",
            src: "struct PlainBase {};
                  template<class T> struct OpenBase : T {};
                  namespace A { struct D : OpenBase<PlainBase> { friend void f(D*); }; }
                  namespace B { void f(int); }",
            from: "A", to: "B", moved: &["D"], at: "B", q: "f", rule: "-C:K-base-open", live: false,
        },
        Twin {
            tag: "K-base-open-dep-member",
            src: "struct OptBase { using node_base_type = struct NodeBase {}; };
                  template<class Opt> struct NodeImpl : Opt::node_base_type {};
                  namespace A { struct D : NodeImpl<OptBase> { friend void f(D*); }; }
                  namespace B { void f(int); }",
            from: "A", to: "B", moved: &["D"], at: "B", q: "f", rule: "-C:K-base-open", live: false,
        },
        Twin {
            tag: "K-base-open-dep-using",
            src: "template<class T> struct Holder { int x; };
                  template<class T> struct DepUsing : Holder<T> { using Holder<T>::x; };
                  namespace A { struct D : DepUsing<int> { friend void f(D*); }; }
                  namespace B { void f(int); }",
            from: "A", to: "B", moved: &["D"], at: "B", q: "f", rule: "-C:K-base-open", live: false,
        },
        Twin {
            tag: "K-base-name-rebind",
            src: "typedef char Tag;
                  struct Base { int x; };
                  namespace A { struct D : Base { friend void f(Tag); }; }
                  namespace B { struct Base { typedef int Tag; }; void f(char); void f(int); }",
            from: "A", to: "B", moved: &["D"], at: "B", q: "f", rule: "-C:K-base-name", live: false,
        },
        Twin {
            tag: "K-base-name-typedef",
            src: "typedef char Tag;
                  struct B1 { int x; };
                  struct B2 { typedef int Tag; };
                  typedef B1 AliasB;
                  namespace A { struct D : AliasB { friend void f(Tag); }; }
                  namespace B { typedef B2 AliasB; void f(char); void f(int); }",
            from: "A", to: "B", moved: &["D"], at: "B", q: "f", rule: "-C:K-base-name", live: false,
        },
        Twin {
            tag: "K-base-name-alias-tmpl",
            src: "template<class T> struct Facade { int x; };
                  template<class T> using AliasF = Facade<T>;
                  namespace A { struct D : AliasF<D> { friend void f(D*); }; }
                  namespace B { void f(int); }",
            from: "A", to: "B", moved: &["D"], at: "B", q: "f", rule: "-C:K-base-name", live: false,
        },
        Twin {
            tag: "K-base-name-class-qual",
            src: "struct Outer { struct InnerBase {}; };
                  namespace A { struct D : Outer::InnerBase { friend void f(D*); }; }
                  namespace B { void f(int); }",
            from: "A", to: "B", moved: &["D"], at: "B", q: "f", rule: "-C:K-base-name", live: false,
        },
        Twin {
            tag: "K-base-name-ancestor-rebind",
            src: "typedef char Tag;
                  struct GrandBase { int x; };
                  namespace A {
                      struct Mid : GrandBase {};
                      struct D : Mid { friend void f(Tag); };
                  }
                  namespace B {
                      struct GrandBase { typedef int Tag; };
                      void f(char);
                      void f(int);
                  }",
            from: "A", to: "B", moved: &["Mid", "D"], at: "B", q: "f", rule: "-C:K-base-name", live: false,
        },
        Twin {
            tag: "K-using",
            src: "struct B1 { typedef int Inner; };
                  namespace A { struct C : B1 { using B1::Inner; friend void f(C*, Inner); }; }
                  namespace B { void f(int); void f(char); }",
            from: "A", to: "B", moved: &["C"], at: "B", q: "f", rule: "-C:K-using", live: false,
        },
        Twin {
            tag: "K",
            src: "namespace A { template<class T> struct Box {}; template<> struct Box<int> { friend void f(Box*, int); }; }
                  namespace B { void f(int); void f(char); }",
            from: "A", to: "B", moved: &["#0", "#1"], at: "B", q: "f", rule: "-C:K", live: false,
        },
        Twin {
            tag: "injected",
            src: "namespace A { struct C { friend void f(struct C::C*); }; } namespace B { void f(int); }",
            from: "A", to: "B", moved: &["C"], at: "B", q: "f", rule: "-A:injected", live: false,
        },
    ];
    for t in &twins {
        check_twin(t);
    }
}

/// Rule K′ positive twins (`+C:K-bases`): CRTP facade, `injected-own`, and
/// two-level closed base hierarchies answer via `+C:K-bases` and match the
/// moved program at both paste placements.
#[test]
fn counterfactual_rule_k_prime_positive_twins() {
    // 1. CRTP facade positive twin.
    {
        let u = parse(
            "struct Other {};
             template<class D> struct Facade { int unrelated; };
             namespace A {
                 struct It : Facade<It> {
                     friend bool operator==(const It&, const It&);
                 };
             }
             namespace B { bool operator==(Other, Other); }",
        );
        let (add, remove) = move_view(&u, "A", "B", &["It"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        let eq = DeclName::operator(OverloadedOperator::EqualEqual);
        kiln_ast::ns_lookup::view_tally();
        let r = lookup_in_namespace(&u.ast, NsRef::Real(u.ns("B")), eq, &cf)
            .expect("answers via +C:K-bases");
        let used = kiln_ast::ns_lookup::view_tally();
        assert_eq!(r.found.len(), 1);
        assert!(used.iter().any(|&(k, _)| k == "+C:K-bases"), "tally: {used:?}");
        let _ = u.view(NsRef::Real(u.ns("B")), eq, &cf).expect("differential match");
    }

    // 2. `injected-own` preserved on a class with a closed, bound base.
    {
        let u = parse(
            "struct Base { int unrelated; };
             namespace A {
                 struct D : Base { friend void f(D); };
             }
             namespace B { void f(int); }",
        );
        let (add, remove) = move_view(&u, "A", "B", &["D"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        kiln_ast::ns_lookup::view_tally();
        let r = lookup_in_namespace(&u.ast, NsRef::Real(u.ns("B")), u.id("f"), &cf)
            .expect("answers via +C:K-bases");
        let used = kiln_ast::ns_lookup::view_tally();
        assert_eq!(r.found.len(), 1);
        assert!(used.iter().any(|&(k, _)| k == "+C:K-bases"), "tally: {used:?}");
        assert!(used.iter().any(|&(k, _)| k == "+A:injected-own"), "tally: {used:?}");
        let _ = u.view(NsRef::Real(u.ns("B")), u.id("f"), &cf).expect("differential match");
    }

    // 3. Two-level closed base hierarchy (`GrandBase -> Mid -> D`).
    {
        let u = parse(
            "struct GrandBase { int g; };
             struct Mid : GrandBase { int m; };
             struct S0 {};
             namespace A {
                 struct D : Mid { friend void f(S0); };
             }
             namespace B { void f(int); }",
        );
        let (add, remove) = move_view(&u, "A", "B", &["D"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        kiln_ast::ns_lookup::view_tally();
        let r = lookup_in_namespace(&u.ast, NsRef::Real(u.ns("B")), u.id("f"), &cf)
            .expect("answers via +C:K-bases");
        let used = kiln_ast::ns_lookup::view_tally();
        assert_eq!(r.found.len(), 1);
        assert!(used.iter().any(|&(k, _)| k == "+C:K-bases"), "tally: {used:?}");
        let _ = u.view(NsRef::Real(u.ns("B")), u.id("f"), &cf).expect("differential match");
    }
}

/// `a` then `b`, leaked: a twin's source built from a shared header.
fn const_format(a: &str, b: &str) -> &'static str {
    Box::leak(format!("{a}\n{b}").into_boxed_str())
}

/// One reduced repro of an earlier review round: the view of moving
/// `moved` from `from` to `to`, asked `q` in each of `nss`, matches the
/// moved program or refuses ([`Unit::view`]). `None` source errors fail.
fn repro(src: &str, from: &str, to: &str, moved: &[&str], nss: &[&str], q: &str) {
    let u = parse(src);
    let (add, remove) = move_view(&u, from, to, moved);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    for ns in nss {
        let _ = u.view(NsRef::Real(u.ns(ns)), u.id(q), &cf);
    }
}

/// A [`repro`]: the source, the namespaces moved from and to, the
/// members moved, the namespaces asked and the name.
type Repro = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
    &'static str,
);

/// The repros of review rounds 12 to 14: values behind specializations,
/// injected names, defaults, bases named through moved typedefs,
/// elaborated specifiers, routes through directives and inline
/// namespaces. Each must match the moved program or refuse.
#[test]
#[allow(clippy::too_many_lines)] // One table of cases.
fn counterfactual_review_repros() {
    const HDR: &str = "typedef char T[4];
        template<int N> struct W { typedef int Inner; struct Cls {}; enum E {}; };
        template<> struct W<8> { typedef char Inner; struct Cls {}; enum E {}; };
        template<class X, int N = sizeof(X)> struct V { typedef int type; };
        template<class X> struct V<X, 8> { typedef char type; };
        namespace A { typedef char T[8]; }
        ";
    const HDR2: &str = "typedef char T[4];
        template<int N> struct W { typedef int Inner; struct Cls {}; enum E {}; template<class> struct M {}; };
        template<> struct W<8> { typedef char Inner; struct Cls {}; enum E {}; template<class> struct M {}; };
        W<4> w4; W<8> w8;
        namespace A { typedef char T[8]; }
        ";
    for (hdr, body) in [
        (HDR, "void f(W<sizeof(S)>::Cls); void f(W<8>::Cls);"),
        (HDR, "struct D : W<sizeof(S)> {}; void f(D::Inner); void f(char);"),
        (HDR, "struct D : W<sizeof(S)> {}; struct D8 : W<8> {}; void f(D::Cls); void f(D8::Cls);"),
        (HDR, "struct D : W<sizeof(S)> {}; struct D8 : W<8> {}; void f(D::E); void f(D8::E);"),
        (HDR, "struct D : W<sizeof(S)> {}; struct D8 : W<8> {}; void f(D::W); void f(D8::W);"),
        (HDR, "void f(V<S>::type); void f(char);"),
        (HDR, "struct D : V<S> {}; struct D8 : V<S, 8> {}; void f(D::V); void f(D8::V);"),
        (
            HDR,
            "struct D : W<sizeof(S)> { using W<sizeof(S)>::Inner; }; void f(D::Inner); void f(char);",
        ),
        (HDR, "typedef W<sizeof(S)> WS; void f(WS::Inner); void f(char);"),
        (HDR, "template<class X> using AT = W<sizeof(X)>; void f(AT<S>::Cls); void f(W<8>::Cls);"),
        (
            HDR,
            "struct P { char a; T b; char c; }; void f(char(*)[__builtin_offsetof(P, c)]); void f(char(*)[9]);",
        ),
        (HDR, "template<class... X> struct Pk {}; void f(Pk<S>); void f(Pk<S, int>);"),
        (HDR, "struct D : W<sizeof(S)> {}; void f(int D::*); void f(int W<8>::*);"),
        (HDR, "void f(S*); void f(char);"),
        (HDR, "struct D : W<4> {}; void f(D::Inner); void f(char);"),
        (HDR2, "struct D : W<sizeof(S)> {}; void f(D::Inner); void f(char);"),
        (
            HDR2,
            "struct D : W<sizeof(S)> {}; struct D8 : W<8> {}; void f(D::M<int>); void f(D8::M<int>);",
        ),
        (HDR2, "struct D : W<sizeof(S)> {}; struct D8 : W<8> {}; void f(D::W); void f(D8::W);"),
        (HDR2, "struct D : W<sizeof(S)> {}; struct D8 : W<8> {}; void f(D::Cls); void f(D8::Cls);"),
        (
            HDR2,
            "struct D : W<sizeof(S)> { using typename W<sizeof(S)>::Inner; }; void f(D::Inner); void f(char);",
        ),
        (HDR2, "struct D : W<4> {}; void f(D::Inner); void f(char);"),
    ] {
        repro(
            &format!("{hdr}namespace B {{ struct S {{ T x; }}; {body} }}\n"),
            "A",
            "B",
            &["T"],
            &["B"],
            "f",
        );
    }
    let cases: &[Repro] = &[
        // Routes.
        ("void g(char); namespace A { using ::g; } namespace B { inline namespace I { using ::g; } inline namespace J {} }",
         "A", "B::J", &["#0"], &["B", "B::J", "B::I"], "g"),
        ("void g(char); namespace A { using ::g; } namespace B { inline namespace I { inline namespace J {} using ::g; } }",
         "A", "B::I::J", &["#0"], &["B", "B::I"], "g"),
        ("namespace E { int x; } namespace F { using namespace E; } namespace G { using namespace F; }
          namespace C { using namespace E; } namespace A { using namespace G; } namespace B { using namespace C; }",
         "A", "B", &["#0"], &["B"], "x"),
        ("namespace E { int x; } namespace F { using namespace E; }
          namespace C { using namespace E; } namespace A { using namespace F; } namespace B { using namespace C; }",
         "A", "B", &["#0"], &["B"], "x"),
        ("namespace C { inline namespace CI { int x; } } namespace A { using namespace C::CI; } namespace B { using namespace C; }",
         "A", "B", &["#0"], &["B"], "x"),
        ("void g(char); namespace B { inline namespace I { using ::g; } } void g(int); namespace A { using ::g; }",
         "A", "B", &["#0"], &["B"], "g"),
        ("void g(char); namespace B { inline namespace I { using ::g; } using ::g; } namespace A { }",
         "B", "A", &["#1"], &["B", "A"], "g"),
        ("namespace E { int x; } namespace C { using namespace E; } namespace B { using namespace C; using namespace E; } namespace A {}",
         "B", "A", &["#1"], &["B", "A"], "x"),
        ("namespace E { int x; } namespace C { namespace X = E; } namespace A { namespace X = E; }
          namespace B { using namespace C; } namespace Q { using namespace B; using namespace C; }",
         "A", "B", &["X"], &["B", "Q"], "X"),
        ("namespace E { int x; } namespace A { namespace X = E; } namespace B { } namespace Q { using namespace B; }",
         "A", "B", &["X"], &["B", "Q"], "X"),
        ("namespace E { int x; } namespace A { using namespace E; } namespace B { } namespace Q { using namespace B; }",
         "A", "B", &["#0"], &["Q", "B"], "x"),
        ("namespace E { int x; } namespace C { using namespace E; } namespace A { using namespace C; using namespace E; } namespace B { }",
         "A", "B", &["#0", "#1"], &["B"], "x"),
        ("namespace A { void g(char); } namespace C { using A::g; } namespace B { using namespace C; }",
         "A", "B", &["g"], &["B"], "g"),
        // Hiding, carriers, typedefs.
        ("namespace A { void /*a*/ f(int); } namespace B { void /*b*/ f(int); }", "A", "B", &["f"], &["B"], "f"),
        ("struct S {}; namespace A { void f(S); } namespace B { namespace D { struct S {}; } using namespace D; void f(D::S); }",
         "A", "B", &["f"], &["B"], "f"),
        ("struct S {}; namespace A { void f(S); } namespace B { void f(int); } namespace B { namespace D { struct S {}; } using namespace D; void f(D::S); }",
         "A", "B", &["f"], &["B"], "f"),
        ("struct S {}; namespace A { void f(S); } namespace B { void f(int); } namespace B { struct S {}; void f(B::S); }",
         "A", "B", &["f"], &["B"], "f"),
        ("namespace A { enum E { S }; } namespace B { struct S {}; void f(S*); void f(int*); }", "A", "B", &["E"], &["B"], "f"),
        ("struct S {}; namespace A { typedef int S; } namespace B { void f(S); void f(int); }", "A", "B", &["S"], &["B"], "f"),
        ("struct S {}; namespace C { typedef int S; } namespace A { using C::S; } namespace B { void f(S); void f(int); }",
         "A", "B", &["#0"], &["B"], "f"),
        ("struct S {}; namespace C { typedef int S; } namespace A { using namespace C; } namespace B { void f(S); void f(int); }",
         "A", "B", &["#0"], &["B"], "f"),
        ("struct S {}; namespace A { typedef int S; } namespace B { struct Q { void m(S); }; void f(int); void f(S); }",
         "A", "B", &["S"], &["B"], "f"),
        ("struct S {}; template<class X = S> struct P {}; namespace A { struct S {}; } namespace B { void f(P<>); void f(P<::S>); }",
         "A", "B", &["S"], &["B"], "f"),
        ("struct S {}; namespace A { typedef int S; } namespace B { template<class X> void f(X, S); template<class X> void f(X, int); }",
         "A", "B", &["S"], &["B"], "f"),
        ("struct S {}; namespace E { typedef int S; } namespace A { namespace C = E; } namespace C2 = E; namespace B { void f(C2::S); void f(int); }",
         "A", "B", &["C"], &["B"], "f"),
        ("namespace A { void f(int); } void f(int); namespace B { }", "A", "", &["f"], &["", "A"], "f"),
        // Elaborated specifiers.
        ("namespace A { void f(struct S*); } namespace B { void f(struct S*); }", "A", "B", &["f"], &["B", "A"], "S"),
        ("namespace A { void f(struct S*); } namespace B { void f(struct S*); }", "A", "B", &["f"], &["B", "A"], "f"),
        ("namespace C { struct S {}; typedef S X; } namespace A { void f(struct S*); } namespace B { using namespace C; void f(C::X*); }",
         "A", "B", &["f"], &["B"], "f"),
        ("namespace P { struct S {}; typedef S X; } namespace A { void f(struct S*); } namespace P { namespace B { void f(X*); } }",
         "A", "P::B", &["f"], &["P::B"], "f"),
        ("namespace A { void f(struct S*); } namespace B { void f(struct S*); void f(int); }", "A", "B", &["f"], &["B"], "f"),
        ("namespace A { struct S {}; } namespace B { void f(struct S*); } namespace B { void f(int); }", "A", "B", &["S"], &["B"], "f"),
        // Bases named through moved typedefs.
        ("struct B1 { typedef int Inner; }; struct B2 { typedef char Inner; }; typedef B1 Base;
          namespace A { typedef B2 Base; } namespace B { struct D : Base {}; void f(D::Inner); void f(char); }",
         "A", "B", &["Base"], &["B"], "f"),
        ("struct B1 { struct Inner {}; }; struct B2 { struct Inner {}; }; typedef B1 Base; typedef B2 Base2;
          namespace A { typedef B2 Base; } namespace B { struct D : Base {}; void f(D::Inner); void f(Base2::Inner); }",
         "A", "B", &["Base"], &["B"], "f"),
    ];
    for &(src, from, to, moved, nss, q) in cases {
        repro(src, from, to, moved, nss, q);
    }
}

/// spec/ast.md §4.3.1 under a view: [`ns_closure`] refuses a closure
/// whose routes the moved program orders differently (an added directive
/// reaching `E` through a chain beside a kept route), as the lookup does.
#[test]
fn counterfactual_closure_refuses_reordered_routes() {
    let u = parse(
        "namespace E { int x; } namespace F { using namespace E; }
         namespace C { using namespace E; } namespace A { using namespace F; }
         namespace B { using namespace C; }",
    );
    let (a, b) = (NsRef::Real(u.ns("A")), NsRef::Real(u.ns("B")));
    let dir = u.ast.members(u.ns("A")).next().expect("the directive");
    let cf = NsCounterfactual { add: &[(b, dir)], remove: &[(a, dir)], ..Default::default() };
    assert_eq!(ns_closure(&u.ast, b, &cf), Err(NsViewError::Unanswerable(dir)));
    // Without the move, the same closure is answered.
    assert!(ns_closure(&u.ast, b, &NsCounterfactual::NONE).is_ok());
}

/// Negative twins for the WP-4177 safe-body / safe-default-arg `__LINE__`
/// exemption (`is_safe_kept_hazard`, spec/ast.md §4.3.1): a non-constexpr
/// body or default argument can still instantiate templates, inject friends,
/// or affect `noexcept`, so a line-shifting cut before `g` changes whether
/// the two `f` declarations redeclare one entity or two in clang 19.
/// The exemption stays sound ONLY because lookup refuses named values in
/// signatures with `NsViewError::Unanswerable`; relaxing that refusal must
/// trip these tests.
#[test]
fn wp_4177_safe_kept_line_depends_on_signature_refusal() {
    let cases = [
        (
            "S1_body_friend_injection",
            "\
template<int N> struct reader { friend constexpr int flag(reader); };
template<int N> struct writer { friend constexpr int flag(reader<N>) { return N; } };
template<int N, int = flag(reader<N>{})> constexpr bool def(int) { return true; }
template<int N> constexpr bool def(...) { return false; }
namespace A { struct M {
}; }
void g() { (void)writer<__LINE__>{}; }
void f(char (*)[def<7>(0) + 1]);
void f(char (*)[2]);
namespace B { }
",
        ),
        (
            "S2_default_arg_friend_injection",
            "\
template<int N> struct reader { friend constexpr int flag(reader); };
template<int N> struct writer { friend constexpr int flag(reader<N>) { return N; } };
template<int N, int = flag(reader<N>{})> constexpr bool def(int) { return true; }
template<int N> constexpr bool def(...) { return false; }
namespace A { struct M {
}; }
void g(int = sizeof(writer<__LINE__>));
void f(char (*)[def<7>(0) + 1]);
void f(char (*)[2]);
namespace B { }
",
        ),
        (
            "D2_default_arg_noexcept",
            "\
template<int N> struct S { S() noexcept {} };
template<> struct S<5> { S() {} };
namespace A { struct M {
}; }
void g(int = (S<__LINE__>(), 0)) noexcept;
void f(char (*)[noexcept(g()) + 1]);
void f(char (*)[1]);
namespace B { }
",
        ),
    ];

    for (label, src) in cases {
        let u = parse(src);
        let a = u.ns("A");
        let b = u.ns("B");
        let m = u.ast.members(a).next().expect("struct M");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), m)],
            remove: &[(NsRef::Real(a), m)],
            ..Default::default()
        };
        let res = lookup_in_namespace(&u.ast, NsRef::Real(u.ast.tu), u.id("f"), &cf);
        assert!(
            matches!(res, Err(NsViewError::Unanswerable(_))),
            "{label}: expected NsViewError::Unanswerable (soundness dependency of safe-body/default-arg __LINE__ exemption), got {res:?}",
        );
    }
}
