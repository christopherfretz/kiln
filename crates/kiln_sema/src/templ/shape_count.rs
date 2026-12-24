//! Count probe (not for merging). `KILN_SHAPE_COUNT=1` prints one
//! `kiln-shape-count:` line per translation unit to stderr at its end: how
//! often the shapes of WP-5863 (1), WP-5858 (2) and WP-5661 (3) occur, and
//! how many constrained declarations have one of three heads (4).

use std::cell::{Cell, RefCell};
use std::fmt::Write;
use std::sync::OnceLock;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ArgListId, NnsId};
use kiln_ast::linkage::Linkage;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::types::{Nns, TypeFlags, TypeView};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;

use super::args::{LevelMode, MultiLevelArgs};
use super::subst::Substituter;
use crate::Sema;
use crate::lookup::LookupKind;
use crate::scope::ScopeKind;

/// One resolved function template-id that instantiation shares.
struct Shared {
    list: ArgListId,
    loc: Loc,
    /// Locations of the parameters of the innermost template around it.
    params: Vec<Loc>,
    /// The depth of those parameters.
    depth: u16,
    in_body: bool,
    in_requires: bool,
    /// In a class body inside that template.
    in_class: bool,
}

/// A template whose arguments were deduced, matched or satisfied.
struct Formed {
    shared: usize,
    owner: DeclId,
    args: ArgListId,
    loc: Loc,
}

/// The first component of a member qualifier.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum First {
    /// Found where the template is defined.
    Outside(Symbol),
    /// A template parameter there.
    Param(Symbol),
    /// Found nowhere there.
    Unknown(Symbol),
    /// `::`, `decltype(e)::`: no lookup in the class.
    None,
}

/// What a member qualifier is applied to.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Object {
    Class(DeclId),
    /// `->` on an object of this class.
    Arrow(DeclId),
    NotClass,
}

#[derive(Default)]
struct Counts {
    alias_uses: Vec<Loc>,
    alias_seen: FxHashSet<Loc>,
    shared: Vec<Shared>,
    seen: FxHashSet<(Loc, ArgListId)>,
    formed: Vec<Formed>,
    formed_seen: FxHashSet<(usize, DeclId, ArgListId)>,
    address: Vec<Loc>,
    /// Place, first component, object, whether the pattern's object is the
    /// current instantiation.
    quals: Vec<(Loc, First, Object, bool)>,
    quals_seen: FxHashSet<(Loc, First, Object, bool)>,
    written: Vec<(Loc, First)>,
    plain_arrow: Vec<Loc>,
}

thread_local! {
    static COUNTS: RefCell<Counts> = RefCell::default();
    /// The trials at the end of the unit are not counted.
    static CLOSED: Cell<bool> = const { Cell::new(false) };
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KILN_SHAPE_COUNT").is_some()) && !CLOSED.get()
}

fn distinct(l: impl IntoIterator<Item = Loc>) -> Vec<Loc> {
    let mut seen = FxHashSet::default();
    l.into_iter().filter(|x| seen.insert(*x)).collect()
}

impl Sema<'_, '_> {
    /// Column 1: an alias template-id at `loc` was formed with `list`.
    pub(super) fn count_shape_alias(&self, list: ArgListId, loc: Loc) {
        if !on() || !kiln_ast::written_refs::shape_arg_list(&self.ast, list) {
            return;
        }
        COUNTS.with_borrow_mut(|c| {
            if c.alias_seen.insert(loc) {
                c.alias_uses.push(loc);
            }
        });
    }

    fn shape_list(&self, list: ArgListId) -> bool {
        let f = self.ast.types.arg_list_flags(list);
        f.contains(TypeFlags::INSTANTIATION_DEPENDENT) && !f.contains(TypeFlags::DEPENDENT)
    }

    /// Column 2: the function name at `loc` was resolved with the written
    /// arguments `list`; `e` is the reference when it exists already.
    pub(crate) fn count_shared_template_id(&self, list: ArgListId, loc: Loc, e: Option<ExprId>) {
        if !on() || !self.shape_list(list) || e.is_some_and(|e| self.expr_needs_template_rebuild(e))
        {
            return;
        }
        // The innermost template being parsed. None while a template is
        // instantiated: the scopes are then those of the use.
        let mut params = Vec::new();
        let mut depth = 0;
        let mut in_requires = false;
        let mut in_class = false;
        if self.inst.stack.frames.is_empty() {
            in_requires = self.scopes.iter().any(|s| s.kind == ScopeKind::RequiresExpr);
            if let Some(i) = self.scopes.iter().rposition(|s| s.kind == ScopeKind::TemplateParams) {
                for &(_, d, _) in &self.scopes[i].locals {
                    if let Some(p) = self.ast.template_parm(d) {
                        depth = p.depth;
                        params.push(self.ast.decls.get(d).loc());
                    }
                }
                in_class = self.scopes[i..].iter().any(|s| s.kind == ScopeKind::Record);
            }
        }
        let in_body = self.enclosing_function(self.ctx).is_some();
        COUNTS.with_borrow_mut(|c| {
            if c.seen.insert((loc, list)) {
                c.shared.push(Shared { list, loc, params, depth, in_body, in_requires, in_class });
            }
        });
    }

    /// Column 2: a template-id with no call and no target (`&f<...>`),
    /// which main leaves unresolved.
    pub(crate) fn count_unresolved_template_id(&self, list: ArgListId, loc: Loc) {
        if on() && self.shape_list(list) {
            COUNTS.with_borrow_mut(|c| c.address.push(loc));
        }
    }

    /// The signature of function template `owner`, the partial
    /// specialization or the template-id of `owner` was formed with `args`,
    /// or the concept `owner` is satisfied by them.
    pub(super) fn note_formed(&self, owner: DeclId, params: &[DeclId], args: ArgListId, loc: Loc) {
        if !on() || COUNTS.with_borrow(|c| c.shared.is_empty()) {
            return;
        }
        let dep = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        if self.ast.types.arg_list_flags(args).intersects(dep) {
            return;
        }
        COUNTS.with_borrow_mut(|c| {
            for i in 0..c.shared.len() {
                let s = &c.shared[i];
                if !s.in_body
                    && !s.in_class
                    && params.iter().any(|&p| s.params.contains(&self.ast.decls.get(p).loc()))
                    && c.formed_seen.insert((i, owner, args))
                {
                    c.formed.push(Formed { shared: i, owner, args, loc });
                }
            }
        });
    }

    /// [`Self::note_formed`] with the parameters of `owner` itself.
    pub(super) fn note_formed_owner(&self, owner: DeclId, args: ArgListId, loc: Loc) {
        if on() && COUNTS.with_borrow(|c| !c.shared.is_empty()) {
            let params = self.template_params(owner);
            self.note_formed(owner, &params, args, loc);
        }
    }

    /// The first component of the qualifier `n` as the definition found it.
    fn shape_first(&self, mut n: NnsId) -> First {
        for _ in 0..256 {
            let Some(p) = self.ast.types.nns_prefix(n) else { break };
            n = p;
        }
        let id = |d: DeclId| self.ast.decls.get(d).name().as_ident();
        match self.ast.types.nns_view(n) {
            Nns::Identifier { name, .. } => First::Unknown(name),
            Nns::Type { ty, .. } => self.shape_first_type(ty),
            Nns::Namespace { ns: d, .. } | Nns::NamespaceAlias { alias: d, .. } => {
                id(d).map_or(First::None, First::Outside)
            }
            _ => First::None,
        }
    }

    /// The same for a component that names type `ty`.
    pub(super) fn shape_first_type(&self, ty: QualType) -> First {
        let id = |d: DeclId| self.ast.decls.get(d).name().as_ident();
        let d = match self.ast.types.view(ty.ty()) {
            TypeView::TemplateTypeParm(d) => {
                return id(d).map_or(First::None, First::Param);
            }
            TypeView::DependentTemplateSpecialization { name, .. } => return First::Unknown(name),
            TypeView::TemplateSpecialization { name, .. } => {
                let Some(d) = self.ast.types.template_decl(name) else { return First::None };
                d
            }
            TypeView::Typedef { decl: d, .. }
            | TypeView::Using { shadow: d, .. }
            | TypeView::Record(d)
            | TypeView::Enum(d)
            | TypeView::InjectedClassName { pattern: d, .. } => d,
            _ => return First::None,
        };
        id(d).map_or(First::None, First::Outside)
    }

    /// Column 3: a member qualifier `n` was parsed after `.` or `->`.
    pub fn count_written_member_qualifier(
        &self,
        base: ExprId,
        arrow: bool,
        n: Option<NnsId>,
        loc: Loc,
    ) {
        let Some(n) = n else { return };
        if !on() || self.is_err_expr(base) {
            return;
        }
        let bt = self.ety(base);
        if self.is_dependent_member_object(base, arrow) {
            let f = self.shape_first(n);
            COUNTS.with_borrow_mut(|c| c.written.push((loc, f)));
        } else if arrow && self.ast.types.as_record(bt).is_some() {
            COUNTS.with_borrow_mut(|c| c.plain_arrow.push(loc));
        }
    }

    /// Column 3: `F::~Q` was parsed after `.` or `->`.
    pub fn count_written_destructor_first(&self, base: ExprId, arrow: bool, loc: Loc) {
        if on() && !self.is_err_expr(base) && self.is_dependent_member_object(base, arrow) {
            COUNTS.with_borrow_mut(|c| c.written.push((loc, First::None)));
        }
    }

    /// Column 3: the qualifier `n` of a member access is substituted;
    /// `pattern` is the object in the template, `base` the substituted one.
    pub(super) fn count_member_qualifier(
        &self,
        n: NnsId,
        pattern: ExprId,
        base: ExprId,
        arrow: bool,
        loc: Loc,
    ) {
        if on() {
            self.count_member_first(self.shape_first(n), pattern, base, arrow, loc);
        }
    }

    /// The same with the first component `first`.
    pub(super) fn count_member_first(
        &self,
        first: First,
        pattern: ExprId,
        base: ExprId,
        arrow: bool,
        loc: Loc,
    ) {
        if !on() || self.is_err_expr(base) || !self.is_dependent_member_object(pattern, arrow) {
            return;
        }
        // `B::f()` without an object: the name is not after `.` or `->`.
        let mut o = pattern;
        while self.ast.exprs.get(o).kind() == ExprKind::ImplicitCastExpr {
            o = self.ast.exprs.operand(o);
        }
        if self.ast.exprs.get(o).kind() == ExprKind::CXXThisExpr
            && self.ast.exprs.this_is_implicit(o)
        {
            return;
        }
        let t = &self.ast.types;
        let bt = self.ety(base);
        let object = if arrow && t.as_record(bt).is_some() {
            if t.is_dependent(bt) {
                return;
            }
            Object::Arrow(t.as_record(bt).unwrap_or(self.ast.tu))
        } else {
            let obj = if arrow { t.pointee(bt) } else { Some(bt) };
            // Counted by the instantiation that makes it a class.
            if t.is_dependent(obj.unwrap_or(bt)) {
                return;
            }
            obj.and_then(|o| t.as_record(o)).map_or(Object::NotClass, Object::Class)
        };
        let pt = self.ety(pattern);
        let po = if arrow { t.pointee(pt).unwrap_or(pt) } else { pt };
        // `X<T>` is the current instantiation only inside `X`: the object's
        // class then encloses the function being instantiated.
        let own = matches!(t.view(t.canonical(po).ty()),
            TypeView::TemplateSpecialization { name, args, .. }
                if t.template_decl(name).is_some_and(|d| self.names_own_args(d, args)))
            && matches!(object, Object::Class(r)
                if self.encloses(self.ast.definition(r).unwrap_or(r), self.ctx));
        let current = !matches!(object, Object::Arrow(_))
            && (own
                || t.as_record(po).is_some()
                || matches!(t.view(po.ty()), TypeView::InjectedClassName { .. }));
        let row = (loc, first, object, current);
        COUNTS.with_borrow_mut(|c| {
            if c.quals_seen.insert(row) {
                c.quals.push(row);
            }
        });
    }

    /// The class `->` on an object of class `d` ends at, by the declared
    /// return types of `operator->`; `None` when they are not one class.
    fn shape_arrow_class(&self, mut d: DeclId) -> Option<DeclId> {
        for _ in 0..32 {
            let def = self.ast.definition(d)?;
            let name = DeclName::operator(OverloadedOperator::Arrow);
            let found = self.lookup_in_class_dn(def, name, LookupKind::Ordinary);
            let mut next = None;
            for &f in &found.decls {
                let t = &self.ast.types;
                let TypeView::Function(p) = t.canonical_view(self.ast.decls.get(f).ty()?) else {
                    return None;
                };
                let ret = p.ret();
                let step = match t.pointee(ret).filter(|_| t.is_pointer(ret)) {
                    Some(p) => (true, t.as_record(p)?),
                    None => (false, t.as_record(t.pointee(ret).unwrap_or(ret))?),
                };
                if next.is_some_and(|n| n != step) {
                    return None;
                }
                next = Some(step);
            }
            let (last, r) = next?;
            if last {
                return Some(r);
            }
            d = r;
        }
        None
    }

    /// Prints the unit's line and clears the counts.
    #[allow(
        clippy::disallowed_methods,
        clippy::print_stderr,
        clippy::too_many_lines,
        reason = "count probe"
    )]
    pub fn print_shape_counts(&mut self) {
        if !on() {
            return;
        }
        let c = COUNTS.take();
        CLOSED.set(true);
        let errors = self.diags.error_count();
        let fatal = u8::from(self.diags.has_fatal());
        let mut s = format!(
            "kiln-shape-count: v2 level={} errors={errors} fatal={fatal}",
            self.clang_compat
        );
        let mut places = String::new();

        // Column 1.
        let mut shape: FxHashMap<DeclId, (usize, bool)> = FxHashMap::default();
        let (mut decl_at, mut plain_at) = (Vec::new(), Vec::new());
        // Column 4: constrained heads, by shape.
        let mut heads = [const { Vec::new() }; 3];
        let ids: Vec<DeclId> = self.ast.decls.ids().collect();
        for &d in &ids {
            if self.kind_of(d) != DeclKind::FunctionTemplate {
                continue;
            }
            let Some(p) = self.ast.template_info(d).and_then(|i| i.pattern) else { continue };
            if !self.associated_constraints(d).is_empty() {
                let l = self.ast.decls.get(p).loc();
                // A closure's conversion function and invoker repeat its head.
                let closure =
                    self.ast.decls.get(p).ctx().is_some_and(|c| {
                        self.ast.decls.record(c).is_some_and(|r| r.lambda.is_some())
                    });
                if closure {
                    if self.is_lambda_call_op(p) {
                        heads[1].push(l);
                    }
                } else if self.shape_has_auto_parameter(d) {
                    heads[0].push(l);
                }
                if self.kind_of(p) == DeclKind::CXXConstructor {
                    heads[2].push(l);
                }
            }
            let uses = kiln_ast::written_refs::shape_alias_uses(&self.ast, p);
            if uses.is_empty() {
                continue;
            }
            let loc = self.ast.decls.get(p).loc();
            decl_at.push(loc);
            let whole = uses.iter().any(|x| x.1);
            if whole {
                plain_at.push(loc);
            }
            let e = shape.entry(self.ast.first(d)).or_insert((0, false));
            e.0 += uses.len();
            e.1 |= whole;
        }
        let decl_at = distinct(decl_at);
        let plain_at = distinct(plain_at);
        let mut symbols = Vec::new();
        if !shape.is_empty() {
            for &d in &ids {
                if !self.kind_of(d).is_function() || self.ast.first(d) != d {
                    continue;
                }
                let Some((_, i)) = self.ast.spec_info(d) else { continue };
                if shape.contains_key(&self.ast.first(i.template))
                    && (self.ast.decls.get(d).has(DeclFlags::USED)
                        || i.kind == kiln_ast::templates::SpecKind::ExplicitInstantiationDefinition)
                    && self.ast.linkage(d) == Linkage::External
                {
                    symbols.push(d);
                }
            }
        }
        let _ = write!(
            s,
            " 1a={} 1b={} 1a-whole={} 1-alias-uses={}",
            decl_at.len(),
            symbols.len(),
            plain_at.len(),
            c.alias_uses.len()
        );
        self.shape_places(&mut places, "1a", &decl_at);
        for &d in symbols.iter().take(5) {
            let mut anon = kiln_abi::mangle::AnonIds::default();
            let m = kiln_abi::mangle::mangle_decl(&self.ast, &mut anon, d);
            let _ = write!(places, " | 1b {} {m}", self.shape_place(self.ast.decls.get(d).loc()));
        }
        self.shape_places(&mut places, "1-alias-uses", &c.alias_uses);

        // Column 2.
        let mut lost = Vec::new();
        for f in &c.formed {
            let x = &c.shared[f.shared];
            let mut levels: MultiLevelArgs = Self::outer_levels(f.owner, x.depth);
            levels.push(f.args, f.owner, LevelMode::Substitute);
            let r = self.in_constraint_trial(f.loc, |q| {
                q.in_template_context(f.owner, |q| {
                    Substituter::new(q, &levels).args(x.list, x.loc).is_ok()
                })
            });
            if !matches!(r, Some((true, Ok(())))) {
                lost.push(f);
            }
        }
        let sites = distinct(c.shared.iter().map(|x| x.loc));
        let n =
            |f: &dyn Fn(&&Shared) -> bool| distinct(c.shared.iter().filter(f).map(|x| x.loc)).len();
        let address = distinct(c.address.iter().copied());
        let _ = write!(
            s,
            " 2a={} 2b={} 2-tried={} 2-signature={} 2-body={} 2-body-requires={} 2-no-template={} \
             2-address={}",
            sites.len(),
            lost.len(),
            c.formed.len(),
            n(&|x| !x.in_body && !x.params.is_empty()),
            n(&|x| x.in_body),
            n(&|x| x.in_body && x.in_requires),
            n(&|x| !x.in_body && x.params.is_empty()),
            address.len(),
        );
        self.shape_places(&mut places, "2a", &sites);
        for f in lost.iter().take(5) {
            let args: Vec<String> =
                self.ast.types.args(f.args).iter().map(|&a| self.arg_str(a)).collect();
            let _ = write!(
                places,
                " | 2b {} {}<{}> used {}",
                self.shape_place(c.shared[f.shared].loc),
                self.decl_name(f.owner).as_str(),
                args.join(", "),
                self.shape_place(f.loc),
            );
        }
        self.shape_places(&mut places, "2-address", &address);

        // Column 3. The lookups run now, when every class the unit needed
        // is complete.
        let (mut missed, mut nowhere, mut own, mut param) = (vec![], vec![], vec![], vec![]);
        let (mut hit, mut undecided, mut arrow_hit, mut not_class, mut no_name) =
            (0, vec![], vec![], 0, 0);
        for &(loc, first, object, current) in &c.quals {
            let (name, unknown) = match first {
                First::Outside(x) | First::Param(x) => (x, false),
                First::Unknown(x) => (x, true),
                First::None => {
                    no_name += 1;
                    continue;
                }
            };
            let rec = match object {
                Object::NotClass => {
                    not_class += 1;
                    continue;
                }
                Object::Class(r) => Some(r),
                Object::Arrow(r) => self.shape_arrow_class(r),
            };
            let Some(def) = rec.and_then(|r| self.ast.definition(r)) else {
                undecided.push(loc);
                continue;
            };
            if !self.lookup_in_class(def, name, LookupKind::Nested).decls.is_empty() {
                hit += 1;
                if matches!(object, Object::Arrow(_)) {
                    arrow_hit.push(loc);
                }
            } else if unknown {
                nowhere.push(loc);
            } else if current {
                own.push(loc);
            } else if matches!(first, First::Param(_)) {
                param.push(loc);
            } else {
                missed.push(loc);
            }
        }
        let w = |f: &dyn Fn(&First) -> bool| c.written.iter().filter(|x| f(&x.1)).count();
        let _ = write!(
            s,
            " 3a={} 3b={} 3a-own-class={} 3a-parameter={} 3-in-class={hit} 3-arrow-in-class={} \
             3-undecided={} 3-not-class={not_class} 3-no-name={no_name} 3-written={} \
             3-written-unknown={} 3-plain-arrow={}",
            missed.len(),
            nowhere.len(),
            own.len(),
            param.len(),
            arrow_hit.len(),
            undecided.len(),
            c.written.len(),
            w(&|f| matches!(f, First::Unknown(_))),
            c.plain_arrow.len(),
        );
        self.shape_places(&mut places, "3a", &distinct(missed));
        self.shape_places(&mut places, "3b", &distinct(nowhere));
        self.shape_places(&mut places, "3a-own-class", &distinct(own));
        self.shape_places(&mut places, "3a-parameter", &distinct(param));
        self.shape_places(&mut places, "3-arrow-in-class", &distinct(arrow_hit));
        self.shape_places(&mut places, "3-undecided", &distinct(undecided));
        self.shape_places(&mut places, "3-written", &distinct(c.written.iter().map(|x| x.0)));
        self.shape_places(&mut places, "3-plain-arrow", &distinct(c.plain_arrow));

        // Column 4.
        for (what, at) in ["4-auto", "4-lambda", "4-constructor"].iter().zip(heads) {
            let mut by: [Vec<Loc>; 3] = Default::default();
            for l in distinct(at) {
                let sm = self.diags.sm();
                let k = if self.in_main_file(l) {
                    0
                } else if sm.is_in_system_header(sm.expansion_loc(l)) {
                    2
                } else {
                    1
                };
                by[k].push(l);
            }
            for (k, at) in ["main", "header", "library"].iter().zip(&by) {
                let _ = write!(s, " {what}-{k}={}", at.len());
                self.shape_places(&mut places, &format!("{what}-{k}"), at);
            }
        }
        CLOSED.set(false);
        eprintln!("{s}{}", places.replace('\n', " "));
    }

    /// Whether template `d` has a template parameter invented for `auto`.
    fn shape_has_auto_parameter(&self, d: DeclId) -> bool {
        self.ast.template_info(d).is_some_and(|i| {
            let l = self.ast.templates.param_list(i.params).params;
            self.ast.lists.iter::<DeclId>(l).any(|p| {
                self.kind_of(p) == DeclKind::TemplateTypeParm
                    && self.ast.decls.get(p).has(DeclFlags::IMPLICIT)
            })
        })
    }

    fn shape_places(&self, out: &mut String, what: &str, at: &[Loc]) {
        for &l in at.iter().take(5) {
            let _ = write!(out, " | {what} {}", self.shape_place(l));
        }
    }

    fn shape_place(&self, l: Loc) -> String {
        let sm = self.diags.sm();
        sm.presumed_line_col(sm.expansion_loc(l)).map_or_else(
            || "<no location>".to_owned(),
            |p| format!("{}:{}:{}", p.file_name, p.line, p.col),
        )
    }
}
