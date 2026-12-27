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
//! owners and of the specializations made so far, so nothing of it is
//! carried in a snapshot or a declaration image, and the first use after a
//! restore reads the restored closures.
//!
//! Two attempts are not the same to the program that can name both: it can
//! write `Pair<L2, L1>` for the closures `L1` and `L2` they made from one
//! lambda-expression, which gets the name of `Pair<L1, L1>`, or compare a
//! type with `L2`. So a name taken from another attempt gives one key where
//! two would have one header, and certifies nothing: the key is `diverged`
//! (WP-6333). The names that this misses are listed in §18.14.1 (WP-6754).

use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use super::SubstKind;
use crate::Ast;
use crate::decl::DeclKind;
use crate::ids::{ArgListId, DeclId, LambdaId, QualType, RawId};
use crate::types::{ArgView, TemplateArg, TypeView};

/// The nesting followed through owners, arguments and types. What is nested
/// deeper keeps its own name, a known fault (WP-6754).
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
    /// The closures of repeats that stand for each first closure.
    repeats: FxHashMap<DeclId, Vec<DeclId>>,
    /// The specializations made under each name: the template and the
    /// arguments, both of the first attempt.
    specs: FxHashMap<(DeclId, ArgListId), Vec<DeclId>>,
    /// The last specialization of each template that `specs` has.
    specs_read: FxHashMap<DeclId, DeclId>,
    /// What each specialization and class member asked for stands for. The
    /// first answer is kept, also a wrong one from past `MAX_DEPTH`
    /// (WP-6754).
    named: FxHashMap<DeclId, DeclId>,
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
        self.repeats.clear();
        for (&repeat, &first) in &self.decls {
            self.repeats.entry(first).or_default().push(repeat);
        }
        self.specs.clear();
        self.specs_read.clear();
        self.named.clear();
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
                attempts.repeats.entry(*e.get()).or_default().push(closure);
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
        let kind = self.decls.get(d).kind();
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
        if let Some(&x) = self.written_refs.subst.attempts.named.get(&d) {
            return x;
        }
        // The first one made, also when the first attempt made none
        // (WP-6333). A later one never comes before it. The answer is kept
        // although it can be wrong: past `MAX_DEPTH` the search ends and `d`
        // stands for itself, here and in `args` and `specs` (WP-6754).
        let first = self
            .named_alike(d, depth)
            .into_iter()
            .fold(d, |x, y| if y.index() < x.index() { y } else { x });
        let _ = self.written_refs.subst.attempts.named.insert(d, first);
        first
    }

    /// The declarations made so far that have one name when the closures of
    /// repeated attempts have the first attempt's, `d` with them: for a
    /// closure, a specialization or a member of a class.
    fn named_alike(&mut self, d: DeclId, depth: u32) -> Vec<DeclId> {
        if depth > MAX_DEPTH {
            return vec![d];
        }
        if let Some((_, info)) = self.spec_info(d) {
            // The template differs for a call operator, the arguments for a
            // template of the program.
            let (template, args) = (self.first(info.template), info.args);
            let args = self.types.canonical_args(args);
            let t = self.first_attempt_decl(template, depth + 1);
            let a = self.first_attempt_args(args, depth + 1);
            for x in self.named_alike(template, depth + 1) {
                self.read_specs(t, x, depth);
            }
            let made = self.written_refs.subst.attempts.specs.get(&(t, a));
            return made.cloned().unwrap_or_else(|| vec![d]);
        }
        let attempts = &self.written_refs.subst.attempts;
        let closure = attempts.decls.get(&d).copied().unwrap_or(d);
        if let Some(repeats) = attempts.repeats.get(&closure) {
            return std::iter::once(closure).chain(repeats.iter().copied()).collect();
        }
        let n = self.decls.get(d);
        let (kind, name) = (n.kind(), n.name());
        let Some(ctx) = n.ctx() else { return vec![d] };
        if !matches!(
            self.decls.get(ctx).kind(),
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
        ) {
            return vec![d];
        }
        let ctx = self.first(ctx);
        let classes = self.named_alike(ctx, depth + 1);
        if classes.len() < 2 {
            return vec![d];
        }
        // From the same pattern, or else the one at the same place among
        // those of its kind and name: classes with one name can come from
        // different partial specializations.
        let pattern = self.instantiated_from(d).map(|p| self.first(p));
        let same = |s: &Self, c: DeclId| -> Vec<DeclId> {
            let alike = |m: DeclId| {
                let n = s.decls.get(m);
                n.kind() == kind && n.name() == name
            };
            s.members(c).filter(|&m| alike(m)).collect()
        };
        let at = same(self, ctx).iter().position(|&m| m == d);
        let mut all = vec![d];
        for c in classes.into_iter().filter(|&c| c != ctx) {
            all.extend(
                pattern
                    .and_then(|p| self.templates.find_member(c, p))
                    .or_else(|| same(self, c).get(at?).copied()),
            );
        }
        all
    }

    /// Enters the specializations of `template` made since the last call
    /// under their names, whose template is `first`.
    fn read_specs(&mut self, first: DeclId, template: DeclId, depth: u32) {
        let read = self.written_refs.subst.attempts.specs_read.get(&template).copied();
        let mut new: Vec<DeclId> = self
            .templates
            .specs_of(template)
            .iter()
            .rev()
            .copied()
            .take_while(|&s| read.is_none_or(|r| s.index() > r.index()))
            .collect();
        if let Some(&last) = new.first() {
            let _ = self.written_refs.subst.attempts.specs_read.insert(template, last);
        }
        new.reverse();
        for s in new {
            let Some((_, info)) = self.spec_info(s) else { continue };
            let own = self.types.canonical_args(info.args);
            // A specialization its arguments name is older, so it is in
            // the map already.
            let a = self.first_attempt_args(own, depth + 1);
            self.written_refs.subst.attempts.specs.entry((first, a)).or_default().push(s);
        }
    }

    /// The spelling `args` of an identity that a repeat opened, under the
    /// name of the first attempt's: an argument that names a closure of the
    /// repeat is the first attempt's canonical one, any other keeps its
    /// sugar (§18.14.13, WP-6333).
    pub fn first_attempt_spelling(&mut self, args: ArgListId) -> ArgListId {
        if !self.written_refs.subst.attempts.any() {
            return args;
        }
        let canonical = self.types.canonical_args(args);
        if self.first_attempt_args(canonical, 0) == canonical {
            return args;
        }
        let new: Vec<TemplateArg> = self
            .types
            .args(args)
            .to_vec()
            .into_iter()
            .map(|a| match a.view() {
                ArgView::Type(q) => {
                    let c = self.types.canonical(q);
                    let x = self.first_attempt_type(c, 0);
                    if x == c { a } else { TemplateArg::ty(x) }
                }
                ArgView::Pack(l) => TemplateArg::pack(self.first_attempt_spelling(l)),
                _ => a,
            })
            .collect();
        self.types.arg_list(&new)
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
