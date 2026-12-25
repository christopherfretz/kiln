//! What a unit sees under the names a namespace-scope declaration is
//! written with (spec/modules.md §6 "Same text", WP-5893).
//!
//! Two units may write a declaration with the same tokens and mean two
//! entities by it: a name in it may find something else. So a declaration
//! is taken for another unit's only if both units see the same under each
//! of its names, in whatever namespace, and nothing else that the
//! declaration depends on differs.

use std::hash::{Hash, Hasher};

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits, ParamData};
use kiln_ast::names::{DeclName, DeclNameKind, DeclNameView};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::TypeView;
use kiln_source::fx::{FxHashMap, FxHasher};

use crate::Sema;

/// The declarations at namespace scope by name, and what the current unit
/// has been found to see of them.
#[derive(Debug, Default)]
pub(super) struct NamedDecls {
    /// Those before this one are listed.
    upto: u32,
    by_name: FxHashMap<DeclName, Vec<Named>>,
    /// The merges not yet listed: when (the next declaration then), into
    /// which unit, and what.
    merged: Vec<(u32, u16, DeclId, DeclId)>,
    /// The unit and the number of units it sees that `views` is for.
    unit: (u16, usize),
    views: FxHashMap<(DeclName, Part), View>,
    /// Whether a using-directive nominates a namespace, or one it is inline
    /// in; for this many using-directives.
    nominated: (usize, FxHashMap<DeclId, bool>),
}

/// A declaration, from when on it is there (its own number, or the next one
/// when it was merged into a unit), and that unit.
#[derive(Clone, Copy, Debug)]
struct Named {
    from: u32,
    into: Option<u16>,
    d: DeclId,
}

/// Which declarations a [`View`] is of: to compare with a header unit's
/// declaration, those of header units count up to it only.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Part {
    All,
    Header,
    Other,
}

/// What a unit sees under one name.
#[derive(Debug, Default)]
struct View {
    /// How many of the name's declarations are in.
    next: usize,
    /// Each fact once, with the declaration from which on it holds.
    facts: FxHashMap<u64, u32>,
    /// The sum of the hashes of the facts so far.
    sums: Vec<(u32, u64)>,
    /// The namespaces of the declarations.
    spaces: Vec<(u32, DeclId)>,
    /// From which declaration on what the name means hangs on more than
    /// its declarations: wherever it is written, or where an expression may
    /// stand ([`Sema::name_asks`]).
    asks: [Option<u32>; 2],
}

/// Where a name finds something whose use asks for more.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asks {
    Anywhere,
    InExpr,
}

impl View {
    /// The sum over the declarations before `before`.
    fn sum(&self, before: u32) -> u64 {
        let k = self.sums.partition_point(|&(from, _)| from < before);
        if k == 0 { 0 } else { self.sums[k - 1].1 }
    }
}

fn hash_of(x: impl Hash) -> u64 {
    let mut h = FxHasher::default();
    x.hash(&mut h);
    h.finish()
}

/// `fact` as a summand: well mixed, so that a sum tells sets apart.
fn summand(fact: u64) -> u64 {
    let x = (fact ^ (fact >> 32)).wrapping_mul(0xd6e8_feb8_6659_fd93);
    let x = (x ^ (x >> 32)).wrapping_mul(0xd6e8_feb8_6659_fd93);
    x ^ (x >> 32)
}

impl Sema<'_, '_> {
    /// The hash of what the current unit sees, of the declarations before
    /// `before`, under `names`, and of the state around a declaration made
    /// now; 0, which equals nothing, if part of either is not compared, or
    /// if the declaration asks for more than its names (an empty name says
    /// so). With each name: whether an expression may stand there. Sorts
    /// `names`. `of`: to compare with a declaration of another unit,
    /// `of`; what a header unit declares after it is not counted, as that
    /// unit did not see it there and all of a header unit is seen here.
    pub fn module_names_seen(
        &mut self,
        names: &mut Vec<(DeclName, bool)>,
        before: DeclId,
        of: Option<DeclId>,
    ) -> u64 {
        if names.iter().any(|&(n, _)| n == DeclName::EMPTY) {
            return 0;
        }
        let Some(state) = self.text_state() else { return 0 };
        self.list_named_decls();
        names.sort_unstable();
        names.dedup();
        let mut h = FxHasher::default();
        state.hash(&mut h);
        let header = of.filter(|&of| self.module_is_header(self.ast.modules.owner(of).unit));
        let before_i = before.index();
        let mut nominated = false;
        for &(name, in_expr) in names.iter() {
            if !self.modules.named.by_name.contains_key(&name) {
                continue;
            }
            let asks = |v: &View, before: u32| {
                let [any, expr] = v.asks.map(|from| from.is_some_and(|from| from < before));
                any || in_expr && expr
            };
            let sum = if let Some(of) = header.map(DeclId::index) {
                nominated |= self.view(name, Part::Header, of);
                nominated |= self.view(name, Part::Other, before_i);
                let views = &self.modules.named.views;
                let (head, own) = (&views[&(name, Part::Header)], &views[&(name, Part::Other)]);
                if asks(head, u32::MAX) || asks(own, before_i) {
                    return 0;
                }
                own.facts
                    .iter()
                    .filter(|&(f, &from)| {
                        from < before_i && head.facts.get(f).is_none_or(|&from| from >= of)
                    })
                    .fold(head.sum(of), |sum, (&f, _)| sum.wrapping_add(summand(f)))
            } else {
                nominated |= self.view(name, Part::All, before_i);
                let view = &self.modules.named.views[&(name, Part::All)];
                if asks(view, before_i) {
                    return 0;
                }
                view.sum(before_i)
            };
            if sum != 0 {
                (name.to_raw(), sum).hash(&mut h);
            }
        }
        if nominated {
            self.directives_seen(before).hash(&mut h);
        }
        h.finish().max(1)
    }

    /// Brings the view of `part` of the declarations of `name` up to those
    /// before `before`; whether a using-directive may bring one of them to
    /// other namespaces.
    fn view(&mut self, name: DeclName, part: Part, before: u32) -> bool {
        let mut view = self.modules.named.views.remove(&(name, part)).unwrap_or_default();
        let (cur, _) = self.modules.named.unit;
        let mut facts = Vec::new();
        while let Some(&n) = self.modules.named.by_name[&name].get(view.next) {
            if n.from >= before {
                break;
            }
            view.next += 1;
            let d = n.d;
            let s = self.module_scope_decl(d).unwrap_or(d);
            let owner = self.ast.modules.owner(s);
            let header = owner.unit != cur && self.module_is_header(owner.unit);
            let ma = &self.ambient().module_ambient;
            // Without what was merged: that is listed for itself.
            let seen = self.kind_of(d) == DeclKind::Namespace
                || owner.unit == cur
                || self.ast.module_visible_owner(s, owner, u16::MAX, &ma.visible, &ma.same);
            if n.into.map_or(!seen, |into| seen || into != cur)
                || part != Part::All && header != (part == Part::Header)
            {
                continue;
            }
            if let Some(asks) = self.name_asks(d) {
                view.asks[asks as usize].get_or_insert(n.from);
            }
            facts.clear();
            self.seen_facts(d, &mut facts);
            let mut sum = view.sums.last().map_or(0, |&(_, sum)| sum);
            for &f in &facts {
                view.facts.entry(f).or_insert_with(|| {
                    sum = sum.wrapping_add(summand(f));
                    n.from
                });
            }
            view.sums.push((n.from, sum));
            let ns = self.ast.innermost_namespace(s);
            if let Some(ns) = ns.map(|ns| self.ast.first(ns))
                && view.spaces.iter().all(|&(_, of)| of != ns)
            {
                view.spaces.push((n.from, ns));
            }
        }
        let nominated = !self.modules.directives.is_empty()
            && view.spaces.iter().any(|&(from, ns)| from < before && self.ns_nominated(ns));
        self.modules.named.views.insert((name, part), view);
        nominated
    }

    /// What else a declaration made now depends on: the pragmas in effect,
    /// and whether it is exported. `None`: a pragma that is not compared.
    fn text_state(&self) -> Option<u64> {
        let a = self.ambient();
        if !a.pragma_attrs.is_empty() || a.clang_sections != Default::default()
            || !a.weak_pending.is_empty()
            || !a.extname_pending.is_empty()
        {
            return None;
        }
        let pack = a.pack.current;
        let vis = a.vis_stack.last().map(|v| v.map(|(v, _)| v));
        Some(hash_of((
            (pack.mode as u8, pack.pack_attr, pack.n),
            a.ms_struct_pragma,
            a.fp_pragma.0,
            vis,
            a.optimize_off.is_some(),
            self.module_owner().exported,
        )))
    }

    /// Notes that `lo..hi` are visible in the current unit from now on.
    pub(super) fn note_merged_names(&mut self, lo: DeclId, hi: DeclId) {
        let now = self.ast.decls.next_id().index();
        let cur = self.ambient().module_ambient.cur();
        self.modules.named.merged.push((now, cur, lo, hi));
    }

    /// Lists the declarations made, and the merges, since the last call;
    /// starts anew for another unit or after an import.
    fn list_named_decls(&mut self) {
        let ma = &self.ambient().module_ambient;
        let unit = (ma.cur(), ma.visible.iter().filter(|&&v| v).count());
        if self.modules.named.unit != unit {
            self.modules.named.unit = unit;
            self.modules.named.views.clear();
        }
        let end = self.ast.decls.next_id().index();
        for (now, cur, lo, hi) in std::mem::take(&mut self.modules.named.merged) {
            self.list_until(now);
            for d in (lo.index()..hi.index()).map(DeclId::new) {
                self.list_named(d, now, Some(cur));
            }
        }
        self.list_until(end);
    }

    fn list_until(&mut self, end: u32) {
        let from = self.modules.named.upto.max(1);
        for i in from..end {
            self.list_named(DeclId::new(i), i, None);
        }
        self.modules.named.upto = end.max(from);
    }

    /// Lists `d` if it is at namespace scope and found by its name.
    fn list_named(&mut self, d: DeclId, from: u32, into: Option<u16>) {
        let n = self.ast.decls.get(d);
        let k = n.kind();
        if n.name().is_empty()
            || matches!(k, DeclKind::ParmVar | DeclKind::Using | DeclKind::UsingDirective)
            || n.has(DeclFlags::IMPLICIT)
                && !matches!(k, DeclKind::UsingShadow | DeclKind::IndirectField)
        {
            return;
        }
        // An unscoped enumerator is one of its enumeration's scope too.
        let at = match n.ctx() {
            Some(e) if k == DeclKind::EnumConstant => {
                if self.ast.is_scoped_enum(e) {
                    return;
                }
                e
            }
            _ => d,
        };
        if !self.at_scope(at) {
            return;
        }
        // A namespace is seen wherever it is declared.
        if k == DeclKind::Namespace && self.ast.first(d) != d {
            return;
        }
        if self.ast.spec_info(d).is_some_and(|(_, s)| {
            matches!(s.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
        }) {
            return;
        }
        // A deduction guide is found by its template's name.
        let name = match n.name().kind() {
            DeclNameKind::DeductionGuide => match self.ast.names.view(n.name()) {
                DeclNameView::DeductionGuide(t) => self.ast.decls.get(t).name(),
                _ => return,
            },
            _ => n.name(),
        };
        self.modules.named.by_name.entry(name).or_default().push(Named { from, into, d });
    }

    /// Whether the use of `d` may hang on more than on its declarations: a
    /// variable of class type may be converted, by a template that asks,
    /// and an argument becomes one of class type.
    fn name_asks(&self, d: DeclId) -> Option<Asks> {
        let ast = &self.ast;
        let of_class = |d: DeclId| {
            ast.decls.get(d).ty().is_some_and(|t| {
                let t = ast.types.canonical(t);
                // Of a reference; of a pointer it does no harm.
                let t = ast.types.pointee(t).unwrap_or(t);
                ast.types.as_record(t).is_some()
                    || matches!(
                        ast.types.view(t.ty()),
                        TypeView::DeducedTemplateSpecialization { .. }
                    )
            })
        };
        let d = ast.strip_shadow(d);
        if ast.decls.get(d).kind() == DeclKind::Var {
            return of_class(d).then_some(Asks::InExpr);
        }
        let params = ast.templates.param_list(ast.template_info(d)?.params).params;
        let mut params = ast.lists.iter::<DeclId>(params);
        params
            .any(|p| ast.decls.get(p).kind() == DeclKind::NonTypeTemplateParm && of_class(p))
            .then_some(Asks::Anywhere)
    }

    /// What declaration `d` says: its entity, and what one of several
    /// declarations of an entity may add. A typedef-name is its type.
    fn seen_facts(&self, d: DeclId, out: &mut Vec<u64>) {
        let ast = &self.ast;
        let n = ast.decls.get(d);
        let k = n.kind();
        let ns = ast.innermost_namespace(d).map(|c| ast.primary_context(c));
        let ty = |d: DeclId| ast.decls.get(d).ty().map(|t| ast.types.canonical(t).to_raw());
        let of = |x: u32, y: Option<u32>| hash_of((ns, k as u8, x, y));
        match k {
            DeclKind::NamespaceAlias => out.push(of(ast.resolve_alias(d).index(), None)),
            DeclKind::Typedef | DeclKind::TypeAlias => out.push(of(0, ty(d))),
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                let t = ast.strip_shadow(d);
                out.push(match ast.decls.get(t).kind() {
                    DeclKind::Typedef | DeclKind::TypeAlias => of(0, ty(t)),
                    _ => of(ast.first(t).index(), None),
                });
            }
            _ => {
                let first = ast.first(d).index();
                out.push(of(first, ty(d)));
                let defined = hash_of((first, "defined"));
                let default = |i: usize, value: u64| hash_of((first, "default", i, value));
                if let Some(v) = ast.decls.var(d) {
                    if v.init.is_some() {
                        out.push(defined);
                    }
                } else if let Some(r) = ast.decls.record(d) {
                    if r.defn.contains(DefinitionBits::COMPLETE) {
                        out.push(defined);
                    }
                } else if let Some(f) = ast.decls.function(d) {
                    if f.body.is_some() {
                        out.push(defined);
                    }
                    for (i, p) in ast.lists.iter::<DeclId>(f.params).enumerate() {
                        let Some(x) = ast.decls.param(p) else { continue };
                        if let Some(e) = x.default_arg {
                            out.push(default(i, u64::from(e.index())));
                        } else if x.flags & ParamData::DEFAULT_ARG_PENDING != 0 {
                            out.push(default(i, u64::MAX));
                        }
                    }
                } else if let Some(t) = ast.template_info(d) {
                    let params = ast.templates.param_list(t.params).params;
                    for (i, p) in ast.lists.iter::<DeclId>(params).enumerate() {
                        if let Some(&a) = ast.templates.defaults.get(p) {
                            out.push(default(i, hash_of(ast.types.canonical_arg(a))));
                        }
                    }
                }
            }
        }
    }

    /// Whether a using-directive nominates `ns` (its first declaration) or a
    /// namespace that `ns` is inline in.
    fn ns_nominated(&mut self, ns: DeclId) -> bool {
        let count = self.modules.directives.values().map(Vec::len).sum();
        if self.modules.named.nominated.0 != count {
            self.modules.named.nominated = (count, FxHashMap::default());
        }
        if let Some(&known) = self.modules.named.nominated.1.get(&ns) {
            return known;
        }
        let mut c = Some(ns);
        let mut found = false;
        while let Some(ns) = c.filter(|_| !found) {
            let first = self.ast.first(ns);
            found = self.modules.directives.values().flatten().any(|&(n, _)| n == first);
            let inline =
                self.ast.decls.namespace(ns).is_some_and(kiln_ast::decl::NamespaceData::is_inline);
            c = self.ast.decls.get(ns).ctx().filter(|_| inline);
        }
        self.modules.named.nominated.1.insert(ns, found);
        found
    }

    /// The using-directives before `before` that the current unit sees:
    /// where each stands and what it nominates.
    fn directives_seen(&self, before: DeclId) -> Vec<(DeclId, DeclId)> {
        let mut v: Vec<(DeclId, DeclId)> = self
            .modules
            .directives
            .iter()
            .flat_map(|(&c, of)| of.iter().map(move |&(n, d)| (c, n, d)))
            .filter(|&(_, _, d)| d < before && self.module_visible(d))
            .map(|(c, n, _)| (c, n))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}
