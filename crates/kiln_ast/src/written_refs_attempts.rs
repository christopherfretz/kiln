//! One key for equal failed attempts (spec/ast.md §18.14.1, WP-5613).
//!
//! A deduction that fails on the signature of a function template can run
//! again with the same arguments: the failed specialization is retired and
//! the signature substituted once more, which leaves a second declaration
//! and second closures for the lambda-expressions written in it. A
//! substitution key names the program's entities, not the evaluation that
//! reached them, and a closure's identity there is the specialization it is
//! written in and its place in that signature. So the closures of a repeat
//! stand for those of the first attempt with these arguments: a key, a
//! delegation or a deduction pass that names one of the repeat is that of
//! the first, and the repeat's substitution is an ordinary repeat of a
//! committed identity.
//!
//! The map holds no state of its own: it is a function of the closures'
//! owners, so nothing of it is carried in a snapshot or a declaration
//! image, and the first use after a restore reads the restored closures.

use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use super::SubstKind;
use crate::Ast;
use crate::decl::DeclKind;
use crate::ids::{ArgListId, DeclId, LambdaId, QualType, RawId};
use crate::types::{ArgView, TemplateArg, TypeView};

/// The nesting followed through owners, arguments and types.
const MAX_DEPTH: u32 = 64;

/// The place of a closure in the substituted signatures of a function
/// template: the template, its canonical arguments (both of the first
/// attempt), the lambda-expression, and which of the closures the
/// signature makes from it.
type ClosurePlace = (DeclId, ArgListId, Loc, u32);

/// The closures of repeated attempts and the ones they stand for.
#[derive(Clone, Debug, Default)]
pub(super) struct AttemptClosures {
    /// The lambda-expression records read so far.
    read: u32,
    /// The first closure at each place.
    first: FxHashMap<ClosurePlace, DeclId>,
    /// How many closures of a lambda-expression a specialization has.
    counts: FxHashMap<(DeclId, Loc), u32>,
    /// A closure of a repeat, or a declaration found through one, and the
    /// first attempt's.
    decls: FxHashMap<DeclId, DeclId>,
    /// Argument lists naming a closure of a repeat and the first
    /// attempt's lists.
    args: FxHashMap<ArgListId, ArgListId>,
    /// The template that declares each parameter, for the templates read so
    /// far, and their count.
    parameters: FxHashMap<DeclId, DeclId>,
    templates: u32,
}

impl AttemptClosures {
    /// Forgets the declarations after `decls`, which a rollback drops. No
    /// compile gets here: only unit tests roll the table back
    /// ([`super::WrittenRefs::truncate`]).
    pub(super) fn truncate(&mut self, decls: u32) {
        let live = |d: DeclId| d.index() <= decls;
        self.first.retain(|k, d| live(k.0) && live(*d));
        self.counts.retain(|k, _| live(k.0));
        let n = self.decls.len();
        self.decls.retain(|&k, d| live(k) && live(*d));
        if self.decls.len() != n {
            self.args.clear();
        }
        self.parameters.clear();
        self.templates = 0;
    }

    /// The identity `(kind, template, args, extra)` with the first
    /// attempt's entities in place of a repeat's.
    pub(super) fn settle(
        &self,
        kind: SubstKind,
        template: DeclId,
        args: ArgListId,
        extra: u32,
    ) -> (DeclId, ArgListId, u32) {
        if self.decls.is_empty() {
            return (template, args, extra);
        }
        let decl = |d: DeclId| self.decls.get(&d).copied().unwrap_or(d);
        // A parameter of a closure's call operator. No test has such a key: a
        // deduction accounts for the operator's own default arguments.
        let extra = match kind {
            SubstKind::DefaultArg | SubstKind::NttpType => {
                DeclId::try_new(extra).map_or(extra, |p| decl(p).raw())
            }
            _ => extra,
        };
        (decl(template), self.args.get(&args).copied().unwrap_or(args), extra)
    }

    /// Whether some attempt was a repeat that made closures.
    #[inline]
    pub(super) fn any(&self) -> bool {
        !self.decls.is_empty()
    }
}

impl Ast {
    /// Reads the lambda-expressions made since the last call, the last one
    /// `closure`'s, made by substitution while the signature of `forming`
    /// (a specialization and its pattern) is substituted. A closure of a
    /// repeated attempt is mapped to the first attempt's. Nothing when
    /// keys are off.
    pub fn note_attempt_closure(&mut self, forming: Option<(DeclId, DeclId)>) {
        if !self.written_refs.subst_keys_on() {
            return;
        }
        let end = u32::try_from(self.exprs.lambdas.len()).unwrap_or(u32::MAX);
        let mut i = self.written_refs.subst.attempts.read.min(end.saturating_sub(1));
        while i < end {
            i += 1;
            let data = self.exprs.lambdas.get(LambdaId::new(i));
            let (closure, loc) = (data.closure, data.lbracket);
            // Only the last one's owner can still be the pattern.
            let forming = if i == end { forming } else { None };
            self.written_refs.subst.attempts.read = i;
            self.place_attempt_closure(closure, loc, forming);
        }
    }

    fn place_attempt_closure(
        &mut self,
        closure: DeclId,
        loc: Loc,
        forming: Option<(DeclId, DeclId)>,
    ) {
        let Some(spec) = self.closure_attempt(closure, forming) else { return };
        let Some((_, info)) = self.spec_info(spec) else { return };
        let (template, args) = (self.first(info.template), info.args);
        let args = self.types.canonical_args(args);
        // For an identity no key scope has asked for yet: the place must not
        // depend on that. No test needs it.
        self.map_attempt_identity(template, args, None);
        let attempts = &mut self.written_refs.subst.attempts;
        let (template, args, _) = attempts.settle(SubstKind::Deduction, template, args, 0);
        let n = attempts.counts.entry((spec, loc)).or_default();
        let place = (template, args, loc, *n);
        *n += 1;
        match attempts.first.entry(place) {
            std::collections::hash_map::Entry::Vacant(e) => {
                let _ = e.insert(closure);
            }
            std::collections::hash_map::Entry::Occupied(e) => {
                let _ = attempts.decls.insert(closure, *e.get());
            }
        }
    }

    /// The function template specialization whose substituted signature or
    /// body holds the lambda-expression of `closure`, through the lambdas
    /// it is nested in: `forming`'s specialization for one owned by its
    /// pattern, which the specialization claims when its signature ends.
    fn closure_attempt(
        &mut self,
        closure: DeclId,
        forming: Option<(DeclId, DeclId)>,
    ) -> Option<DeclId> {
        let mut o = self.closure_owner(closure)?;
        // The one of the signature being substituted that made `d`, whose
        // own function or template is made after it.
        let unfinished = |d: DeclId| forming.map(|f| f.0).filter(|s| s.index() < d.index());
        for _ in 0..MAX_DEPTH {
            let n = self.decls.get(o);
            match n.kind() {
                DeclKind::ParmVar => match n.ctx() {
                    Some(f) if self.decls.get(f).kind().is_function() => o = f,
                    // A closure in the attribute of a parameter of a
                    // lambda the signature is rebuilding.
                    _ => return unfinished(o),
                },
                DeclKind::TemplateTypeParm
                | DeclKind::NonTypeTemplateParm
                | DeclKind::TemplateTemplateParm => match self.indexed_template_of_parameter(o) {
                    Some(t) => o = t,
                    // The same in the head of such a lambda.
                    None => return unfinished(o),
                },
                DeclKind::FunctionTemplate => o = self.template_info(o)?.pattern?,
                k if k.is_function() => {
                    if let Some((spec, pattern)) = forming
                        && self.first(o) == self.first(pattern)
                    {
                        return Some(spec);
                    }
                    if self.spec_info(o).is_some() {
                        return Some(o);
                    }
                    o = self.closure_owner(n.ctx()?)?;
                }
                _ => return None,
            }
        }
        None
    }

    /// [`Self::template_of_parameter`] from an index, as every closure
    /// written in a template head asks. A template's list does not change.
    fn indexed_template_of_parameter(&mut self, parm: DeclId) -> Option<DeclId> {
        let Ast { templates, lists, written_refs, .. } = self;
        let attempts = &mut written_refs.subst.attempts;
        while let Some(t) = templates.info(attempts.templates) {
            attempts.templates += 1;
            for p in lists.iter::<DeclId>(templates.param_list(t.params).params) {
                let _ = attempts.parameters.entry(p).or_insert(t.decl);
            }
        }
        attempts.parameters.get(&parm).copied()
    }

    /// The template whose parameter list declares `parm`.
    pub(crate) fn template_of_parameter(&self, parm: DeclId) -> Option<DeclId> {
        (0..)
            .map_while(|i| self.templates.info(i))
            .find(|t| {
                self.lists
                    .iter::<DeclId>(self.templates.param_list(t.params).params)
                    .any(|p| p == parm)
            })
            .map(|t| t.decl)
    }

    /// Prepares the table to settle the identity made of `template`,
    /// `args` and `parameter`: what a repeated attempt made of its own
    /// closures (their members, specializations with them as arguments,
    /// types that name them) is mapped to the first attempt's.
    pub fn note_attempt_identity(
        &mut self,
        template: DeclId,
        args: ArgListId,
        parameter: Option<DeclId>,
    ) {
        // After a restore, before the unit makes a closure. No test needs it: a
        // unit that repeats an attempt of the PCH makes its closures first.
        let unread = self.written_refs.subst.attempts.read as usize != self.exprs.lambdas.len();
        if unread {
            self.note_attempt_closure(None);
        }
        self.map_attempt_identity(template, args, parameter);
    }

    fn map_attempt_identity(
        &mut self,
        template: DeclId,
        args: ArgListId,
        parameter: Option<DeclId>,
    ) {
        if !self.written_refs.subst.attempts.any() {
            return;
        }
        // The parameter: as in `AttemptClosures::settle`.
        for d in std::iter::once(template).chain(parameter) {
            let first = self.first_attempt_decl(d, 0);
            if first != d {
                let _ = self.written_refs.subst.attempts.decls.insert(d, first);
            }
        }
        let _ = self.first_attempt_args(args, 0);
    }

    /// The declaration of the first attempt that `d`, a declaration a
    /// repeat's row names, stands for: `d` itself outside a repeat.
    pub fn first_attempt_entity(&mut self, d: DeclId) -> DeclId {
        self.first_attempt_decl(d, 0)
    }

    fn first_attempt_decl(&mut self, d: DeclId, depth: u32) -> DeclId {
        if let Some(&x) = self.written_refs.subst.attempts.decls.get(&d) {
            return x;
        }
        if depth > MAX_DEPTH {
            return d;
        }
        let n = self.decls.get(d);
        let (kind, ctx) = (n.kind(), n.ctx());
        if let Some((_, info)) = self.spec_info(d) {
            // The template differs for a call operator, the arguments for a
            // template of the program.
            let (template, args) = (self.first(info.template), info.args);
            let args = self.types.canonical_args(args);
            let t = self.first_attempt_decl(template, depth + 1);
            let a = self.first_attempt_args(args, depth + 1);
            if (t, a) != (template, args)
                && let Some(x) = self.templates.find_spec(t, a)
            {
                return x;
            }
            return d;
        }
        if matches!(
            kind,
            DeclKind::TemplateTypeParm
                | DeclKind::NonTypeTemplateParm
                | DeclKind::TemplateTemplateParm
        ) {
            // Only for the parameter of an identity (`map_attempt_identity`).
            let Some(t) = self.indexed_template_of_parameter(d) else { return d };
            let first = self.first_attempt_decl(t, depth + 1);
            if first == t {
                return d;
            }
            let params = |t: DeclId| {
                let list = self.template_info(t).map(|i| self.templates.param_list(i.params));
                list.map(|l| self.lists.iter::<DeclId>(l.params))
            };
            let at = params(t).and_then(|mut ps| ps.position(|p| p == d));
            return at.and_then(|i| params(first)?.nth(i)).unwrap_or(d);
        }
        let Some(ctx) = ctx else { return d };
        if !matches!(
            self.decls.get(ctx).kind(),
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
        ) {
            return d;
        }
        let ctx = self.first(ctx);
        let first = self.first_attempt_decl(ctx, depth + 1);
        if first == ctx {
            return d;
        }
        // A class specialization can make its members in another order than
        // the first one. No test does.
        if let Some(pattern) = self.instantiated_from(d)
            && let Some(x) = self.templates.find_member(first, self.first(pattern))
        {
            return x;
        }
        // The call operator (its template in a generic lambda) is made first
        // of its kind. The static invoker and an implicit assignment operator
        // can be of the same kind, but are made after it.
        let same = |s: &Self, c: DeclId| -> Vec<DeclId> {
            s.members(c).filter(|&m| s.decls.get(m).kind() == kind).collect()
        };
        let at = same(self, ctx).iter().position(|&m| m == d);
        at.and_then(|i| same(self, first).get(i).copied()).unwrap_or(d)
    }

    fn first_attempt_args(&mut self, args: ArgListId, depth: u32) -> ArgListId {
        if let Some(&x) = self.written_refs.subst.attempts.args.get(&args) {
            return x;
        }
        if depth > MAX_DEPTH {
            return args;
        }
        let old = self.types.args(args).to_vec();
        let new: Vec<TemplateArg> = old
            .iter()
            .map(|&a| match a.view() {
                ArgView::Type(q) => {
                    let x = self.first_attempt_type(q, depth + 1);
                    if x == q { a } else { TemplateArg::ty(x) }
                }
                ArgView::Pack(l) => {
                    let x = self.first_attempt_args(l, depth + 1);
                    if x == l { a } else { TemplateArg::pack(x) }
                }
                // A value holds its type, so one over a closure of the repeat
                // is another value whatever type the argument has (WP-6011).
                _ => a,
            })
            .collect();
        let new = if new == old { args } else { self.types.arg_list(&new) };
        let _ = self.written_refs.subst.attempts.args.insert(args, new);
        new
    }

    /// The canonical type `q` over the first attempt's closures.
    fn first_attempt_type(&mut self, q: QualType, depth: u32) -> QualType {
        if depth > MAX_DEPTH {
            return q;
        }
        let depth = depth + 1;
        let same = QualType::new(q.ty(), 0);
        let new = match self.types.view(q.ty()) {
            TypeView::Record(d) => {
                let first = self.first(d);
                let x = self.first_attempt_decl(first, depth);
                if x == first {
                    return q;
                }
                self.types.record_type(x).into()
            }
            TypeView::Pointer(p) => {
                let x = self.first_attempt_type(p, depth);
                if x == p { same } else { self.types.pointer_to(x) }
            }
            TypeView::LValueRef(p) => {
                let x = self.first_attempt_type(p, depth);
                if x == p { same } else { self.types.lvalue_ref_to(x) }
            }
            TypeView::RValueRef(p) => {
                let x = self.first_attempt_type(p, depth);
                if x == p { same } else { self.types.rvalue_ref_to(x) }
            }
            TypeView::MemberPointer { pointee, class } => {
                let x = self.first_attempt_type(pointee, depth);
                let c: QualType = class.into();
                let y = self.first_attempt_type(c, depth);
                if x == pointee && y == c { same } else { self.types.member_pointer(x, y.ty()) }
            }
            TypeView::ConstantArray(a) => {
                let x = self.first_attempt_type(a.elem, depth);
                if x == a.elem { same } else { self.types.constant_array(x, a.size, None) }
            }
            TypeView::IncompleteArray(e) => {
                let x = self.first_attempt_type(e, depth);
                if x == e { same } else { self.types.incomplete_array(x) }
            }
            TypeView::Function(p) => {
                let params = self.types.params(&p).to_vec();
                let ret = self.first_attempt_type(p.ret(), depth);
                let new: Vec<QualType> =
                    params.iter().map(|&t| self.first_attempt_type(t, depth)).collect();
                if ret == p.ret() && new == params {
                    same
                } else {
                    let exc = self.types.exc_spec(&p);
                    self.types.function(ret, &new, p.info(), exc)
                }
            }
            _ => same,
        };
        QualType::new(new.ty(), new.quals_bits() | q.quals_bits())
    }
}
