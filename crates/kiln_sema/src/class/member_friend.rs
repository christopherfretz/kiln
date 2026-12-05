//! Friends that are members of every specialization of a class template
//! ([temp.friend]/5; spec/sema-templates.md §4.8, WP-1072):
//! `template<class T> friend class A<T>::Member;` and
//! `template<class T> friend void A<T>::f();`.
//!
//! A member `Member` of a specialization `S` of `A` is a friend when the
//! friend's template parameters deduce from `A<T>` against `S`
//! ([temp.deduct.type]) and, for a function, the substituted type is
//! the member's. clang does not model the rule: it warns
//! (`-Wunsupported-friend`, emitted here at the same place with the same
//! text) and turns off access checking for the befriending class. kiln
//! grants only the members the rule names.

use kiln_ast::decl::{DeclKind, FriendTarget};
use kiln_ast::friend_form::{
    FriendBindingRule, FriendDeclSpecLocs, FriendForm, FriendFormFlags, FriendFormKind,
};
use kiln_ast::ids::{ArgListId, TemplateParamListId};
use kiln_ast::names::{DeclName, DeclNameKind, OverloadedOperator};
use kiln_ast::types::{Nns, TagKeyword, TemplateArg, TypeFlags, TypeView};
use kiln_ast::{DeclId, ExprId, NnsId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::fx::FxHashMap;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::declspec::{DeclSpec, Declarator, SpecialName};
use crate::templ::args::{LevelMode, MultiLevelArgs};
use crate::templ::deduce::{DeducedArgs, Tdk};
use crate::templ::stack::FrameKind;
use crate::templ::subst::Substituter;

/// One [temp.friend]/5 friend declaration: Sema's state for it. Its
/// written form (the qualifier, the befriended name, its own heads and
/// trailing requires-clause) is its row (spec/ast.md §23), its function
/// type the `FriendDecl`'s target ([`MfForm`]).
#[derive(Clone, Debug, kiln_snap::Snap)]
pub(crate) struct MemberFriend {
    /// The friend's own template parameters' depth and count (the
    /// outermost head; parameters retained by substitution).
    depth: u16,
    params: u16,
    /// A function's parameter declarations, which the row's `requires` names:
    /// mapped to the member's when the two trailing requires-clauses are
    /// compared ([temp.over.link]/5, WP-1146).
    fn_params: Vec<DeclId>,
    /// For a friend instantiated with its enclosing class template, that
    /// instantiation's arguments: the levels outside the friend's own
    /// head in `inner_list` and `requires`, which keep the pattern's
    /// parameters (WP-1130).
    enclosing: Option<MultiLevelArgs>,
    /// The class template the specifier names a specialization of (first
    /// declaration), that template-id's arguments, and the member class
    /// names after it (`X` of `A<T>::X::Y`), outermost first: derived
    /// from the row's qualifier when registered (a cache).
    template: DeclId,
    args: Vec<TemplateArg>,
    path: Vec<Symbol>,
}

/// Whether a member is befriended by a [`MemberFriend`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) enum Grant {
    No,
    Yes,
    /// The member of a class template's pattern or partial
    /// specialization: decided per instantiation (the access check is
    /// replayed, [`Sema::replay_dependent_access`]).
    Speculative,
}

/// The [temp.friend]/5 friends of the translation unit.
#[derive(Default, Debug, kiln_snap::Snap)]
pub(crate) struct MemberFriends {
    /// Keyed by their `FriendDecl`.
    pub(crate) by_friend: FxHashMap<DeclId, MemberFriend>,
    /// Their `FriendDecl`s, keyed by [`MemberFriend::template`].
    by_template: FxHashMap<DeclId, Vec<DeclId>>,
    /// The answers so far, keyed by `FriendDecl` and member.
    matches: FxHashMap<(DeclId, DeclId), Grant>,
}

impl MemberFriend {
    /// The depth of the friend's own template parameters.
    pub(crate) fn depth(&self) -> u16 {
        self.depth
    }

    /// The number of parameters in the friend's own outermost head.
    pub(crate) fn params(&self) -> u16 {
        self.params
    }
}

/// Declaration-time check outcome for a [temp.friend]/5 member friend class.
enum MemberFriendClassCheck {
    /// Ill-formed (diagnostic already emitted): invalidate and do not register.
    Invalid,
    /// Matched a pattern member class template at depth 0 with equivalent head
    /// (clang accepts without `-Wunsupported-friend`).
    MatchedTemplate(DeclId),
    /// Not checkable yet (forward-declared template, dependent enclosing class,
    /// non-pattern specialization, or non-template member class): emit
    /// `-Wunsupported-friend` and check at instantiation/access time.
    Deferred,
}

/// What a [temp.friend]/5 member friend class resolves to in a unique class
/// template pattern (primary or partial specialization) at instantiation time.
pub(crate) enum MemberFriendClassTarget {
    /// A member class template (when the friend's outer parameters match the
    /// pattern's in identity order).
    Template(DeclId),
    /// A non-template member declaration (e.g. a nested class) where a class
    /// template was expected.
    NonTemplate(DeclId),
    /// Target pattern or member cannot be determined statically (checked at
    /// access time).
    None,
}

/// The parts of a [`MemberFriend`]'s written form its matching reads,
/// from its row and target.
#[derive(Clone, Copy, Debug)]
struct MfForm {
    /// The befriended member's name.
    name: DeclName,
    /// A function's declared type.
    fn_ty: Option<QualType>,
    /// A member template is named (`template<class T> template<class U>
    /// friend void A<T>::g(U);`), with this head: matched against the
    /// member template's head and type ([temp.over.link]; WP-1098).
    inner_head: bool,
    inner_list: Option<TemplateParamListId>,
    /// The trailing requires-clause.
    requires: Option<ExprId>,
}

impl Sema<'_, '_> {
    /// The class template `nns` names a specialization of, that
    /// template-id's arguments, and the member class names written after
    /// it, outermost first: `A`, `[T]`, `[X]` for `A<T>::X::`.
    pub(crate) fn member_friend_shape(
        &self,
        nns: NnsId,
    ) -> Option<(DeclId, Vec<TemplateArg>, Vec<Symbol>)> {
        let t = &self.ast.types;
        let mut path = Vec::new();
        let mut cur = nns;
        for _ in 0..64 {
            let mut q = match t.nns_view(cur) {
                Nns::Identifier { prefix, name } => {
                    path.push(name);
                    cur = prefix?;
                    continue;
                }
                // `A<T>::X::` names the member `X` of the pattern.
                Nns::Type { prefix: Some(p), ty, .. }
                    if let TypeView::Record(r) = t.view(ty.ty())
                        && let Some(sym) = self.ast.decls.get(r).name().as_ident() =>
                {
                    path.push(sym);
                    cur = p;
                    continue;
                }
                Nns::Type { ty, .. } => ty,
                _ => return None,
            };
            let mut next = None;
            for _ in 0..16 {
                match t.view(q.ty()) {
                    TypeView::TemplateSpecialization { name, args, alias: false, .. } => {
                        let tmpl = t.template_decl(name)?;
                        if self.kind_of(tmpl) != DeclKind::ClassTemplate {
                            return None;
                        }
                        path.reverse();
                        return Some((self.ast.first(tmpl), t.args(args).to_vec(), path));
                    }
                    TypeView::DependentName { nns, name, .. } => {
                        path.push(name);
                        next = Some(nns);
                        break;
                    }
                    _ => {
                        let n = t.desugar_once(q);
                        if n == q {
                            return None;
                        }
                        q = n;
                    }
                }
            }
            cur = next?;
        }
        None
    }

    /// The friend's own head (its depth and parameter count) and whether
    /// a member template's head follows it, when the template-id's
    /// arguments `args` name the head's parameters: the declaration is a
    /// [temp.friend]/5 friend.
    fn member_friend_head(&self, args: &[TemplateArg]) -> Option<(u16, u16, bool)> {
        let heads = self.open_written_heads();
        let &(depth, n) = heads.first()?;
        self.friend_arguments_use_head(args, (depth, n)).then_some((depth, n, heads.len() > 1))
    }

    fn friend_arguments_use_head(&self, args: &[TemplateArg], (depth, n): (u16, u16)) -> bool {
        let mut used = vec![false; usize::from(n)];
        for &a in args {
            self.mark_used_arg(a, u32::from(depth), &mut used, 0);
        }
        used.contains(&true)
    }

    /// `template<class U> friend int B<T>::g(U);` in a class template:
    /// a dependent qualifier that names none of the innermost open head's
    /// parameters leaves that head to the befriended member template
    /// itself ([temp.friend]/1), not to the qualifier's class template
    /// (WP-1110). So does the invented head of an abbreviated friend
    /// with no written head (`friend int B<T>::g(auto);`, [dcl.fct]/22):
    /// no head is written for the qualifier's class template (WP-1145).
    pub(crate) fn friend_head_is_own(&self, d: &Declarator) -> bool {
        let Some(nns) = d.qualifier_nns else { return false };
        if !self.ast.types.nns_flags(nns).intersects(TypeFlags::DEPENDENT) {
            return false;
        }
        if self.open_written_heads().is_empty() {
            return self.open_invented_head_list().is_some();
        }
        self.member_friend_shape(nns)
            .is_some_and(|(_, args, _)| self.member_friend_head(&args).is_none())
    }

    /// `template<class T> friend class A<T>::Member;` in class `record`
    /// (`base` the dependent elaborated type): `None` when the
    /// declaration is not of that form.
    pub(crate) fn declare_member_friend_class(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        record: DeclId,
        loc: Loc,
    ) -> Option<DeclId> {
        if !self.has_pending_head() {
            return None;
        }
        let TypeView::DependentName { keyword, nns, name } = self.ast.types.view(base.ty()) else {
            return None;
        };
        let (template, args, path) = self.member_friend_shape(nns)?;
        let (depth, params, inner_head) = self.member_friend_head(&args)?;
        let mut heads = self.open_written_head_lists();
        if !inner_head {
            heads.truncate(1);
        }
        if self.inst.stack.is_empty() {
            for &head in &heads {
                self.reject_member_template_defaults(head);
            }
        }
        let inner_list = heads.get(1).copied();
        self.take_open_heads();
        let fd =
            self.builder().friend(record, loc, FriendTarget::Type { ty: base, owned_tag: None });
        self.record_friend_binding(fd, FriendBindingRule::Qualified, None, false);
        let name = DeclName::ident(name);
        let at = ds.dependent_tag_name.unwrap_or(loc);
        let mut row = FriendForm::new(FriendFormKind::Class, name, at);
        row.qualifier = Some(nns);
        row.qualifier_loc = loc;
        row.heads = self.friend_heads_list(&heads);
        row.flags |= FriendFormFlags::EVERY_SPEC | FriendFormFlags::DEPENDENT;
        let mf = MemberFriend {
            depth,
            params,
            fn_params: Vec::new(),
            enclosing: None,
            template,
            args,
            path,
        };
        let kw = if ds.keyword == TagKeyword::None { keyword } else { ds.keyword };
        match self.check_member_friend_class(&mf, kw, name, inner_list, at) {
            MemberFriendClassCheck::Invalid => {
                self.invalidate(fd);
                self.record_friend_form(fd, row, FriendDeclSpecLocs::NONE);
                return Some(fd);
            }
            MemberFriendClassCheck::MatchedTemplate(t) => {
                self.record_friend_binding(fd, FriendBindingRule::Qualified, Some(t), false);
            }
            MemberFriendClassCheck::Deferred => {
                self.warn_unsupported_friend(nns, record, at);
            }
        }
        self.record_friend_form(fd, row, FriendDeclSpecLocs::NONE);
        self.register_member_friend(fd, mf);
        Some(fd)
    }

    /// [temp.friend]/5, [temp.over.link]/6, [dcl.type.elab]/5: checks a member
    /// friend class declaration against the primary template / partial
    /// specialization pattern it names (when defined and uniquely matched at
    /// depth 0). Diagnoses kind mismatches, missing/extra inner template-heads,
    /// and inner template-head / requires-clause mismatches (WP-3744).
    fn check_member_friend_class(
        &mut self,
        mf: &MemberFriend,
        keyword: TagKeyword,
        name: DeclName,
        inner_list: Option<TemplateParamListId>,
        at: Loc,
    ) -> MemberFriendClassCheck {
        if mf.path.is_empty() && self.member_friend_kind_mismatch(mf.template, name, false, at) {
            return MemberFriendClassCheck::Invalid;
        }
        let Some((class, _, identity)) = self.member_friend_pattern_class(mf, at) else {
            return MemberFriendClassCheck::Deferred;
        };
        let found: Vec<DeclId> = self
            .ast
            .lookup_local(class, name)
            .iter_with_inline()
            .map(|(x, _)| self.ast.strip_shadow(x))
            .collect();
        if let Some(inner) = inner_list {
            if let Some(&t) = found.iter().find(|&&x| self.kind_of(x) == DeclKind::ClassTemplate) {
                if mf.depth > 0 || !identity {
                    return MemberFriendClassCheck::Deferred;
                }
                let latest = self.ast.latest(t);
                let Some(prev) = self.head_comparable_decl(latest) else {
                    return MemberFriendClassCheck::Deferred;
                };
                let Some(old) = self.ast.template_info(prev).map(|i| i.params) else {
                    return MemberFriendClassCheck::Deferred;
                };
                if self.ast.templates.param_list(inner).depth
                    != self.ast.templates.param_list(old).depth
                {
                    return MemberFriendClassCheck::Deferred;
                }
                return if self.check_template_heads_match(inner, old) {
                    MemberFriendClassCheck::MatchedTemplate(t)
                } else {
                    MemberFriendClassCheck::Invalid
                };
            }
            if mf.depth == 0
                && let Some(&first) = found.first()
                && found.iter().all(|&x| {
                    let k = self.kind_of(x);
                    k.is_function()
                        || matches!(
                            k,
                            DeclKind::CXXRecord
                                | DeclKind::FunctionTemplate
                                | DeclKind::Var
                                | DeclKind::Field
                                | DeclKind::VarTemplate
                        )
                })
            {
                let msg = self
                    .diag(DiagId::sema_redefinition_different_kind, at)
                    .arg(self.decl_name_str(name));
                let msg = self.note_prev(msg, first, true);
                self.emit(msg);
                return MemberFriendClassCheck::Invalid;
            }
            return MemberFriendClassCheck::Deferred;
        }
        if mf.depth == 0
            && let Some(&t) = found.iter().find(|&&x| self.kind_of(x) == DeclKind::ClassTemplate)
            && !found.iter().any(|&x| self.kind_of(x) == DeclKind::CXXRecord)
        {
            self.diagnose_member_friend_template_without_head(t, name, keyword, at);
            return MemberFriendClassCheck::Invalid;
        }
        MemberFriendClassCheck::Deferred
    }

    /// Diagnoses a [temp.friend]/5 class friend without an inner head naming a
    /// member class template (`template<class T> friend struct O<T>::In;`).
    pub(crate) fn diagnose_member_friend_template_without_head(
        &mut self,
        target: DeclId,
        name: DeclName,
        keyword: TagKeyword,
        at: Loc,
    ) {
        let kw = if keyword == TagKeyword::None { "class" } else { keyword.spelling() };
        let note = self.diag(DiagId::note_declared_at, self.ast.decls.get(target).loc());
        let msg = self
            .diag(DiagId::sema_tag_reference_non_tag, at)
            .arg(6u8)
            .arg(self.decl_name_str(name))
            .arg(kw)
            .with_note(note);
        self.emit(msg);
    }

    /// Resolves the target of an instantiated [temp.friend]/5 member friend
    /// class (at `depth == 0`) in its unique class template pattern so
    /// `Substituter` can check the inner head or template-vs-non-template kind.
    pub(crate) fn member_friend_class_inst_target(
        &mut self,
        nns: NnsId,
        params: u16,
        name: DeclName,
        loc: Loc,
    ) -> MemberFriendClassTarget {
        let Some((template, args, path)) = self.member_friend_shape(nns) else {
            return MemberFriendClassTarget::None;
        };
        let probe = MemberFriend {
            depth: 0,
            params,
            fn_params: Vec::new(),
            enclosing: None,
            template,
            args,
            path,
        };
        let Some((class, _, identity)) = self.member_friend_pattern_class(&probe, loc) else {
            return MemberFriendClassTarget::None;
        };
        let found: Vec<DeclId> = self
            .ast
            .lookup_local(class, name)
            .iter_with_inline()
            .map(|(x, _)| self.ast.strip_shadow(x))
            .collect();
        if let Some(&t) = found.iter().find(|&&x| self.kind_of(x) == DeclKind::ClassTemplate) {
            return if identity {
                MemberFriendClassTarget::Template(t)
            } else {
                MemberFriendClassTarget::None
            };
        }
        if let Some(&first) = found.first()
            && found.iter().all(|&x| {
                let k = self.kind_of(x);
                k.is_function()
                    || matches!(
                        k,
                        DeclKind::CXXRecord
                            | DeclKind::FunctionTemplate
                            | DeclKind::Var
                            | DeclKind::Field
                            | DeclKind::VarTemplate
                    )
            })
        {
            return MemberFriendClassTarget::NonTemplate(first);
        }
        MemberFriendClassTarget::None
    }

    /// `template<int M> friend struct Bq<sizeof(T)>::Z;` in a class
    /// template: a dependent qualifier naming none of the friend's own
    /// parameters leaves its head to the class named, a member template
    /// of a class the template definition cannot name. clang ignores the
    /// friend with `warn_template_qualified_friend_ignored` at the name
    /// (from `CheckClassTemplate`; clang 22 prints the specifier without
    /// its trailing `::`). Whether it was ignored (WP-3140).
    pub(crate) fn ignore_dependent_friend_class_template(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        record: DeclId,
        loc: Loc,
    ) -> bool {
        if !self.has_pending_head() || !self.inst.stack.is_empty() {
            return false;
        }
        let TypeView::DependentName { nns, name, .. } = self.ast.types.view(base.ty()) else {
            return false;
        };
        let shape = self.member_friend_shape(nns);
        if shape.as_ref().is_some_and(|(_, args, _)| self.member_friend_head(args).is_some()) {
            return false;
        }
        let member_heads = self.nested_friend_class_heads(nns);
        let heads = self.open_written_head_lists();
        let class_friend = member_heads != 0 && member_heads == heads.len();
        for (i, head) in heads.into_iter().enumerate() {
            if i < member_heads {
                self.reject_member_template_defaults(head);
            } else {
                self.check_friend_template_defaults(Some(head));
            }
        }
        let known_member = member_heads == 0
            && shape.is_some_and(|(template, _, path)| {
                self.known_dependent_friend_template(nns, template, &path, DeclName::ident(name))
            });
        self.take_open_heads();
        self.templ.cur = None;
        if known_member {
            return true;
        }
        let mut spec = self.nns_str(nns);
        if self.clang_compat >= 22 && spec.ends_with("::") {
            spec.truncate(spec.len() - 2);
        } else if member_heads != 0
            && let Nns::Type { prefix: Some(prefix), template_kw: true, .. } =
                self.ast.types.nns_view(nns)
        {
            // Clang 19 prints the qualifier's written and type keywords.
            let prefix_len = self.nns_str(prefix).len();
            if spec.get(prefix_len..).is_some_and(|rest| rest.starts_with("template ")) {
                spec.insert_str(prefix_len, "template ");
            }
        }
        let at = ds.dependent_tag_name.unwrap_or(loc);
        let e = if class_friend {
            self.diag(DiagId::sema_unsupported_friend, at).arg(spec).arg(self.decl_name(record))
        } else {
            self.diag(DiagId::sema_unsupported_friend_template, at).arg(spec)
        };
        self.emit(e);
        true
    }

    /// In `Host<T>::template Mid<U>::In`, the qualifier can consume more
    /// than one template head. Match them in the qualifier's written order.
    /// A remaining head belongs to the friend template itself.
    fn nested_friend_class_heads(&self, mut nns: NnsId) -> usize {
        let mut components = Vec::new();
        for _ in 0..64 {
            let Nns::Type { prefix, .. } = self.ast.types.nns_view(nns) else { break };
            if let Some((_, args, path)) = self.member_friend_shape(nns)
                && path.is_empty()
            {
                components.push(args);
            }
            let Some(prefix) = prefix else { break };
            nns = prefix;
        }
        if components.len() < 2 {
            return 0;
        }
        let mut heads = self.open_written_heads().into_iter().peekable();
        let mut consumed = 0;
        for args in components.iter().rev() {
            if heads.peek().is_some_and(|&head| self.friend_arguments_use_head(args, head)) {
                heads.next();
                consumed += 1;
            }
        }
        consumed
    }

    /// A qualified friend whose qualifier is the primary's injected
    /// specialization has a known declaration context, as in clang
    /// `computeDeclContext`: e.g. `Host<T>::Member` where the enclosing
    /// class supplies `T`. Warn for unresolved qualifiers such as
    /// `Host<T *>::`, which are not that injected specialization.
    fn known_dependent_friend_template(
        &mut self,
        nns: NnsId,
        template: DeclId,
        path: &[Symbol],
        name: DeclName,
    ) -> bool {
        let Nns::Type { ty, .. } = self.ast.types.nns_view(nns) else { return false };
        self.injected_type_of(template)
            .is_some_and(|injected| self.ast.types.same_type(ty, injected))
            && self.friend_primary_pattern_lookup(template, path, name).is_some_and(|found| {
                found.iter().any(|&d| self.kind_of(d) == DeclKind::ClassTemplate)
            })
    }

    /// `template<class T> friend void A<T>::f();` in class `record`:
    /// `None` when the declaration is not of that form.
    #[allow(clippy::too_many_lines, reason = "keep binding beside friend matching")]
    pub(crate) fn declare_member_friend_fn(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: &Declarator,
        record: DeclId,
    ) -> Option<DeclId> {
        let nns = d.qualifier_nns?;
        // An operator-function-id or literal-operator-id (`template<class
        // T> friend void* A<T>::operator new(std::size_t);`) is matched by
        // its name as any other member function is ([temp.friend]/5):
        // the declarator in its `op_name` form.
        if matches!(
            d.special,
            Some((SpecialName::Operator(_) | SpecialName::LiteralOperator(_), _))
        ) {
            let op = self.operator_declarator(d)?;
            return self.declare_member_friend_fn(ds, base, &op, record);
        }
        // A definition (ill-formed, [class.friend]/6) takes the ordinary
        // path. A constructor, destructor or conversion function
        // (`template<class U> friend X<U>::X(U);`) is matched by its kind
        // of name and its type (WP-1513).
        let special = match d.special {
            None => None,
            Some((
                s @ (SpecialName::Constructor(_)
                | SpecialName::Destructor(_)
                | SpecialName::Conversion(_)),
                _,
            )) => Some(s),
            Some(_) => return None,
        };
        if self.templ.fn_def_next {
            // clang warns for such a definition too, after its
            // `err_qualified_friend_def` (WP-3140).
            if special.is_none()
                && self.inst.stack.is_empty()
                && let Some((_, args, _)) = self.member_friend_shape(nns)
                && self.member_friend_head(&args).is_some()
            {
                self.warn_unsupported_friend(nns, record, d.name_loc());
            }
            return None;
        }
        let ident = if special.is_some() { None } else { Some(d.name?.0) };
        let (template, args, path) = self.member_friend_shape(nns)?;
        let (depth, params, written) = self.member_friend_head(&args)?;
        // `template<class T> friend void A<T>::f(C auto);`: the invented
        // head of an abbreviated member template is the inner one.
        let invented = self.open_invented_head_list();
        let mut heads = self.open_written_head_lists();
        if !written {
            heads.truncate(1);
        }
        heads.extend(invented);
        let head_loc = self.outermost_open_head_loc();
        self.take_open_heads();
        let ty = self.type_for_declarator_at(base, ds.type_loc.unwrap_or(ds.loc), d);
        self.templ.cur = None;
        if !self.ast.types.is_function(ty) {
            return None;
        }
        // A special member's type as the member's own (a constructor's
        // and destructor's return `void`), and a name of its kind: any
        // constructor of the specialization has that name.
        let (ty, name) = match (special, ident) {
            (Some(SpecialName::Conversion(t)), _) => {
                let c = self.ast.types.canonical(t);
                (self.rebuild_fn_type(ty, t, None, false), self.ast.names.conversion(c))
            }
            (Some(s), _) => {
                let p = self.pattern_of(template)?;
                let canon = self.ast.types.canonical(self.class_type(p)).ty();
                if matches!(s, SpecialName::Constructor(_)) {
                    let ty = self.rebuild_fn_type(ty, QualType::VOID, None, true);
                    (ty, self.ast.names.constructor(canon))
                } else {
                    let ty = self.rebuild_fn_type(ty, QualType::VOID, Some(&[]), true);
                    (ty, self.ast.names.destructor(canon))
                }
            }
            (None, Some(n)) => (ty, d.fn_decl_name(n)),
            (None, None) => return None,
        };
        let at = d.name_loc();
        self.check_friend_constinit(ds);
        let fd = self.builder().friend(record, at, FriendTarget::Type { ty, owned_tag: None });
        self.record_friend_binding(fd, FriendBindingRule::Qualified, None, false);
        let kind = match special {
            Some(SpecialName::Constructor(_)) => FriendFormKind::Constructor,
            Some(SpecialName::Destructor(_)) => FriendFormKind::Destructor,
            Some(_) => FriendFormKind::Conversion,
            None => FriendFormKind::Function,
        };
        let (mut row, spec_locs) = self.friend_form_of(kind, ds, d, name);
        row.heads = self.friend_heads_list(&heads);
        row.flags |= FriendFormFlags::EVERY_SPEC | FriendFormFlags::DEPENDENT;
        if path.is_empty() && self.member_friend_kind_mismatch(template, name, true, at) {
            self.invalidate(fd);
            self.record_friend_form(fd, row, spec_locs);
            return Some(fd);
        }
        if heads.len() < 2 && self.non_template_member_friend_requires(d, depth, head_loc) {
            // clang drops the declaration in a templated class before it
            // warns.
            if depth == 0 {
                self.warn_unsupported_friend(nns, record, at);
            }
            self.invalidate(fd);
            self.record_friend_form(fd, row, spec_locs);
            return Some(fd);
        }
        let fn_params =
            d.function_params().unwrap_or_default().iter().filter_map(|p| p.decl).collect();
        // clang rejects a special member here ("friends can only be
        // classes or functions"), so it has no warning to match.
        if special.is_none() {
            self.warn_unsupported_friend(nns, record, at);
            if let Some(found) = self.friend_primary_pattern_lookup(template, &path, name) {
                row.found = self.friend_function_found(&found);
                row.flags |= FriendFormFlags::FOUND_COMPLETE;
            }
        }
        let mf = MemberFriend { depth, params, fn_params, enclosing: None, template, args, path };
        self.record_friend_form(fd, row, spec_locs);
        self.register_member_friend(fd, mf);
        // What its name refers to: the pattern's member, a candidate
        // (spec/ast.md §23.3).
        let e = self.member_friend_pattern_member(fd);
        self.ast.decls.set_friend_form_entity(fd, e);
        self.record_friend_binding(fd, FriendBindingRule::Qualified, e, false);
        Some(fd)
    }

    /// [temp.friend]/5, [dcl.type.elab]/5, [class.friend]/10: the member
    /// a friend of every specialization of `template` names is a class
    /// (`function` false) or a function. When the template's primary
    /// pattern is defined and declares `name` as an entity of another
    /// kind only (a function or variable for a class friend; a class,
    /// variable or enumerator for a function friend), the friend is
    /// ill-formed: diagnosed at `at` as clang does for a member of the
    /// current instantiation, "redefinition of 'Member' as different
    /// kind of symbol" (g++ also rejects; clang accepts it with
    /// `-Wunsupported-friend`). Explicit and partial specializations are
    /// not consulted (WP-1099).
    fn member_friend_kind_mismatch(
        &mut self,
        template: DeclId,
        name: DeclName,
        function: bool,
        at: Loc,
    ) -> bool {
        let Some(p) = self.pattern_of(template) else { return false };
        let Some(p) = self.ast.definition(p) else { return false };
        let found: Vec<DeclId> = self
            .ast
            .lookup_local(p, name)
            .iter_with_inline()
            .map(|(x, _)| self.ast.strip_shadow(x))
            .collect();
        let is_class = |s: &Self, x: DeclId| {
            matches!(s.kind_of(x), DeclKind::CXXRecord | DeclKind::ClassTemplate)
        };
        let is_fn = |s: &Self, x: DeclId| {
            s.kind_of(x).is_function() || s.kind_of(x) == DeclKind::FunctionTemplate
        };
        let Some(&first) = found.first() else { return false };
        let ok = found.iter().any(|&x| if function { is_fn(self, x) } else { is_class(self, x) });
        // A typedef member is diagnosed elsewhere for a class friend (or
        // names a class); an alias template likewise.
        let other_kind = found.iter().all(|&x| {
            let k = self.kind_of(x);
            if function {
                !is_fn(self, x) && k != DeclKind::UsingShadow
            } else {
                is_fn(self, x)
                    || matches!(k, DeclKind::Var | DeclKind::Field | DeclKind::VarTemplate)
            }
        });
        if ok || !other_kind {
            return false;
        }
        let msg =
            self.diag(DiagId::sema_redefinition_different_kind, at).arg(self.decl_name_str(name));
        let msg = self.note_prev(msg, first, true);
        self.emit(msg);
        true
    }

    /// The friend `pattern` (its `FriendDecl` `pfd`) of a class template,
    /// instantiated in the class being defined (`record`) with the
    /// substituted specifier `nns`, target type `ty` and the friend's
    /// parameters' new `depth`; `outer` the instantiation's arguments. It
    /// is still matched per specialization: its row is the pattern's with
    /// the substituted qualifier.
    pub(crate) fn instantiate_member_friend(
        &mut self,
        (pfd, pattern): (DeclId, &MemberFriend),
        nns: NnsId,
        ty: QualType,
        (depth, outer): (u16, &MultiLevelArgs),
        valid: bool,
        loc: Loc,
    ) -> Option<DeclId> {
        let record = self.current_class()?.record;
        let (template, args, path) = self.member_friend_shape(nns)?;
        let fd = self.builder().friend(record, loc, FriendTarget::Type { ty, owned_tag: None });
        self.record_instantiated_friend_form(pfd, fd, Some(nns));
        if !valid {
            self.invalidate(fd);
            return Some(fd);
        }
        // The head and requires-clause keep the pattern's levels: the
        // arguments of every level outside the friend's own head, when
        // this instantiation substitutes them all (else the constraints
        // are not compared, `member_friend_constraints_match`).
        let enclosing = (pattern.enclosing.is_none()
            && outer.depth() == usize::from(pattern.depth)
            && outer.substituted() == outer.depth())
        .then(|| outer.clone());
        let mf = MemberFriend { depth, enclosing, template, args, path, ..pattern.clone() };
        self.register_member_friend(fd, mf);
        Some(fd)
    }

    /// [temp.friend]/9: `template<class T> friend int A<T>::w() requires
    /// C<T>;` befriends a non-template member, so it is a non-template
    /// friend declaration with a requires-clause, which must be a
    /// definition, and a qualified friend cannot be one ([class.friend]/6).
    /// As in clang 19 and 22: in a templated class (the friend's own head
    /// at `depth` > 0) `err_non_temp_friend_decl_with_requires_clause_
    /// must_be_def` at that head's `template` (`head_loc`); in a
    /// non-template class the friend's head does not make the function
    /// templated, so `err_constrained_non_templated_function` at the
    /// clause. Whether one was reported (WP-1146).
    fn non_template_member_friend_requires(
        &mut self,
        d: &Declarator,
        depth: u16,
        head_loc: Option<Loc>,
    ) -> bool {
        let Some(r) = d.trailing_requires.filter(|&r| !self.is_err_expr(r)) else { return false };
        if !self.inst.stack.is_empty() {
            return false;
        }
        let e = if depth == 0 {
            let at = self.begin_loc(r);
            self.diag(DiagId::sema_trailing_requires_non_template, at)
        } else {
            let at = head_loc.unwrap_or(d.loc);
            self.diag(DiagId::sema_non_temp_friend_decl_with_requires_clause_must_be_def, at)
        };
        self.emit(e);
        true
    }

    fn register_member_friend(&mut self, fd: DeclId, mf: MemberFriend) {
        let m = &mut self.member_friends;
        m.by_template.entry(mf.template).or_default().push(fd);
        m.by_friend.insert(fd, mf);
        self.push_friend(fd);
    }

    /// clang's `warn_template_qualified_friend_unsupported`, at the
    /// befriended name: clang 22 prints the specifier without its
    /// trailing `::`.
    fn warn_unsupported_friend(&mut self, nns: NnsId, record: DeclId, at: Loc) {
        let mut spec = self.nns_str(nns);
        if self.clang_compat >= 22 && spec.ends_with("::") {
            spec.truncate(spec.len() - 2);
        }
        let class = self.decl_name(record);
        let e = self.diag(DiagId::sema_unsupported_friend, at).arg(spec).arg(class);
        self.emit(e);
        // The friend is accepted: its row says so (spec/ast.md §23).
        self.pending_unsupported_friend = true;
    }

    /// The written form a [`MemberFriend`] `fd` is matched by.
    fn mf_form(&self, fd: DeclId) -> Option<MfForm> {
        let r = self.ast.decls.friend_form_row(fd)?;
        let heads: Vec<TemplateParamListId> =
            self.ast.lists.iter::<TemplateParamListId>(r.heads).collect();
        Some(MfForm {
            name: r.name,
            fn_ty: self.friend_fn_ty(fd),
            inner_head: heads.len() > 1,
            inner_list: heads.get(1).copied(),
            requires: r.requires,
        })
    }

    /// The [temp.friend]/5 friends (`FriendDecl`s) that befriend one of
    /// `members` (first declarations of classes and functions of an
    /// effective context), and whether each only might
    /// ([`Grant::Speculative`]).
    pub(crate) fn member_friend_grants(&mut self, members: &[DeclId]) -> Vec<(DeclId, bool)> {
        let mut out = Vec::new();
        if self.member_friends.by_template.is_empty() {
            return out;
        }
        for &e in members {
            self.member_friend_grants_for(e, &mut out);
        }
        out
    }

    fn member_friend_grants_for(&mut self, e: DeclId, out: &mut Vec<(DeclId, bool)>) {
        let mut path: Vec<Symbol> = Vec::new();
        let mut cur = e;
        for _ in 0..16 {
            let Some(p) = self.ast.decls.get(cur).ctx() else { return };
            if !matches!(
                self.kind_of(p),
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
            ) {
                return;
            }
            let fds = self
                .friend_template_of(p)
                .and_then(|t| self.member_friends.by_template.get(&t))
                .cloned()
                .unwrap_or_default();
            for fd in fds {
                match self.member_friend_match(fd, e, p, &path) {
                    Grant::Yes => out.push((fd, false)),
                    Grant::Speculative => out.push((fd, true)),
                    Grant::No => {}
                }
            }
            let Some(sym) = self.ast.decls.get(p).name().as_ident() else { return };
            path.push(sym);
            cur = p;
        }
    }

    /// Whether friend `fd` befriends `e`, a member of class `s` (through
    /// the member classes `path`, innermost first).
    fn member_friend_match(&mut self, fd: DeclId, e: DeclId, s: DeclId, path: &[Symbol]) -> Grant {
        if let Some(&g) = self.member_friends.matches.get(&(fd, e)) {
            return g;
        }
        let g = self.member_friend_match_uncached(fd, e, s, path);
        self.member_friends.matches.insert((fd, e), g);
        g
    }

    fn member_friend_match_uncached(
        &mut self,
        fd: DeclId,
        e: DeclId,
        s: DeclId,
        path: &[Symbol],
    ) -> Grant {
        let Some(mf) = self.member_friends.by_friend.get(&fd).cloned() else { return Grant::No };
        let Some(form) = self.mf_form(fd) else { return Grant::No };
        let n = self.ast.decls.get(e);
        // A constructor, destructor or conversion function friend names
        // the member of its kind; the type decides which.
        let special = matches!(
            form.name.kind(),
            DeclNameKind::Constructor | DeclNameKind::Destructor | DeclNameKind::Conversion
        );
        if form.fn_ty.is_some() != n.kind().is_function()
            || (n.name() != form.name && !(special && n.name().kind() == form.name.kind()))
            || !mf.path.iter().rev().eq(path.iter())
        {
            return Grant::No;
        }
        let e_ty = n.ty();
        // A member template (function or class) is befriended only by a friend
        // with a template head of its own, and the other way round
        // ([temp.over.link]/4; WP-1098, WP-3744).
        let e_tmpl = self.member_friend_template_of(e);
        if e_tmpl.is_some() != form.inner_head {
            return Grant::No;
        }
        // A member of the pattern or of a partial specialization: some
        // instantiation may be befriended.
        let Some((_, si)) = self.ast.spec_info(s) else { return Grant::Speculative };
        let as_ = self.ast.types.args(self.ast.types.canonical_args(si.args)).to_vec();
        let loc = self.ast.decls.get(fd).loc();
        let r = self.in_sfinae(FrameKind::DeducedArgSubstitution, mf.template, None, loc, |s| {
            let mut unknown = false;
            let mut d = DeducedArgs::new(mf.depth, usize::from(mf.params));
            if s.deduce_args(&mf.args, &as_, false, &mut d, loc) != Tdk::Success
                || d.first_undeduced().is_some()
            {
                return Grant::No;
            }
            if form.fn_ty.is_none() && e_tmpl.is_none() {
                return Grant::Yes;
            }
            let deduced = s.ast.types.arg_list(&d.args);
            let mut levels = Self::outer_levels(mf.template, mf.depth);
            levels.push(deduced, mf.template, LevelMode::Substitute);
            // The levels outside the friend's member template head as
            // written (an instantiated friend's keep its class's).
            let mut head_levels =
                mf.enclosing.clone().unwrap_or_else(|| Self::outer_levels(mf.template, mf.depth));
            head_levels.push(deduced, mf.template, LevelMode::Substitute);
            let mut e_ty = e_ty;
            if let Some(t) = e_tmpl {
                // The friend's own head names the member template's
                // parameters: equivalent heads, equivalent constraints, and
                // (for a function template) equivalent types with the friend's
                // parameters renamed to the member's.
                let Some((inner, own)) =
                    form.inner_list.zip(s.ast.template_info(t).map(|i| i.params))
                else {
                    return Grant::No;
                };
                let Some(renamed) = s.member_friend_heads_match(inner, own, &head_levels, loc)
                else {
                    return Grant::No;
                };
                match s.member_friend_constraints_match((&mf, form), Some(t), e, &head_levels) {
                    Some(true) => {}
                    Some(false) => return Grant::No,
                    None => unknown = true,
                }
                if form.fn_ty.is_none() {
                    return if unknown { Grant::Speculative } else { Grant::Yes };
                }
                levels.push(renamed, mf.template, LevelMode::Substitute);
                e_ty = s.pattern_of(t).and_then(|p| s.ast.decls.get(p).ty());
            } else {
                match s.member_friend_constraints_match((&mf, form), None, e, &head_levels) {
                    Some(true) => {}
                    Some(false) => return Grant::No,
                    None => unknown = true,
                }
            }
            let Some(fty) = form.fn_ty else {
                return if unknown { Grant::Speculative } else { Grant::Yes };
            };
            let Ok(t) = Substituter::new(s, &levels).ty(fty, loc) else { return Grant::No };
            // A special member's or a deallocation function's exception
            // specification may be implicit ([except.spec]/8, /9).
            let implicit_exc = special
                || matches!(
                    form.name.as_operator(),
                    Some(OverloadedOperator::Delete | OverloadedOperator::ArrayDelete)
                );
            if e_ty.is_none_or(|et| {
                s.ast.types.canonical(et) != s.ast.types.canonical(t)
                    && !(implicit_exc && s.same_ignoring_exc_spec(et, t))
            }) {
                return Grant::No;
            }
            // The constraints of a friend still in a class template's
            // pattern are decided per instantiation (WP-1146).
            if unknown { Grant::Speculative } else { Grant::Yes }
        });
        match r {
            Some((g, Ok(()))) => g,
            _ => Grant::No,
        }
    }
    /// The member of a class template pattern that the [temp.friend]/5
    /// friend function `fd` names as written, for the written-reference
    /// table (spec/ast.md §18.4): the class pattern its `A<args>` names,
    /// as an out-of-line member's qualifier names one
    /// ([temp.spec.partial.member]/1): the primary template's when `args`
    /// are the friend's own parameters, each once, else the partial
    /// specialization's whose own arguments `args` are with its
    /// parameters renamed ([`Self::member_friend_renames`]); then the
    /// member classes of the path; then the member named, of the friend's
    /// kind (a member function template when the friend has a template
    /// head of its own) and, among several, of its type. `None` when no
    /// single pattern or member is named: `A<T, int>`, a member not
    /// declared in the pattern, overloads the type does not tell apart.
    /// The unique defined class pattern (`A<args>::path...`) that `mf` names by
    /// renaming its outer parameters, together with the renamed parameter
    /// arguments and whether the renaming is the identity permutation.
    fn member_friend_pattern_class(
        &mut self,
        mf: &MemberFriend,
        loc: Loc,
    ) -> Option<(DeclId, Vec<TemplateArg>, bool)> {
        let t = mf.template;
        let mut cands: Vec<(DeclId, Vec<DeclId>, Vec<TemplateArg>)> = Vec::new();
        if let Some(p) = self.pattern_of(t) {
            let params = self.template_params(self.head_template(t));
            let args = params.iter().map(|&q| self.template_param_arg(q)).collect();
            cands.push((p, params, args));
        }
        for r in self.ast.templates.partials_of(self.ast.first(t)).to_vec() {
            let Some(pi) = self.ast.templates.partial(r).copied() else { continue };
            let list = *self.ast.templates.param_list(pi.params);
            let params: Vec<DeclId> = self.ast.lists.iter::<DeclId>(list.params).collect();
            cands.push((pi.partial, params, self.ast.types.args(pi.args).to_vec()));
        }
        let mut hit = None;
        for (pat, params, args) in cands {
            if let Some(renamed) = self.member_friend_renames(mf, &params, &args, loc) {
                if hit.is_some() {
                    return None;
                }
                let identity = renamed.len() == params.len()
                    && renamed.iter().zip(&params).all(|(&a, &p)| self.arg_names_param(p, a));
                hit = Some((pat, renamed, identity));
            }
        }
        let (pat, renamed, identity) = hit?;
        let mut class = self.ast.definition(pat)?;
        for &sym in &mf.path {
            let found = self.lookup_in(class, sym, crate::lookup::LookupKind::All).decls;
            let inner = found.into_iter().find(|&d| self.kind_of(d) == DeclKind::CXXRecord)?;
            class = self.ast.definition(inner)?;
        }
        Some((class, renamed, identity))
    }

    pub(crate) fn member_friend_pattern_member(&mut self, fd: DeclId) -> Option<DeclId> {
        let mf = self.member_friends.by_friend.get(&fd).cloned()?;
        let form = self.mf_form(fd)?;
        let fty = form.fn_ty?;
        let loc = self.ast.decls.get(fd).loc();
        let t = mf.template;
        let (class, renamed, _) = self.member_friend_pattern_class(&mf, loc)?;
        let members: Vec<DeclId> = self
            .lookup_in_dn(class, form.name, crate::lookup::LookupKind::All)
            .decls
            .into_iter()
            .filter(|&m| {
                let k = self.kind_of(m);
                if form.inner_head { k == DeclKind::FunctionTemplate } else { k.is_function() }
            })
            .collect();
        let m = match members.as_slice() {
            [] => return None,
            [one] => *one,
            _ if form.inner_head => return None,
            _ => {
                // The friend's type with its parameters renamed to the
                // pattern's: the member of that type.
                let list = self.ast.types.arg_list(&renamed);
                let r = self.in_sfinae(FrameKind::DeducedArgSubstitution, t, None, loc, |s| {
                    let mut levels = Self::outer_levels(t, mf.depth);
                    levels.push(list, t, LevelMode::Substitute);
                    let ty = Substituter::new(s, &levels).ty(fty, loc).ok()?;
                    let c = s.ast.types.canonical(ty);
                    let mut same = members.iter().copied().filter(|&m| {
                        s.ast.decls.get(m).ty().is_some_and(|mt| s.ast.types.canonical(mt) == c)
                    });
                    match (same.next(), same.next()) {
                        (Some(m), None) => Some(m),
                        _ => None,
                    }
                });
                match r {
                    Some((Some(m), Ok(()))) => m,
                    _ => return None,
                }
            }
        };
        Some(self.ast.first(m))
    }

    /// The friend's own parameters as arguments for a class pattern with
    /// parameters `params` and own arguments `args` (the primary's
    /// parameters, a partial specialization's arguments), when the
    /// friend's `A<args>` is that pattern's with the parameters renamed:
    /// deduced from `args`, each one of `params`, each parameter once.
    fn member_friend_renames(
        &mut self,
        mf: &MemberFriend,
        params: &[DeclId],
        args: &[TemplateArg],
        loc: Loc,
    ) -> Option<Vec<TemplateArg>> {
        if params.len() != usize::from(mf.params) || args.len() != mf.args.len() {
            return None;
        }
        let r = self.in_sfinae(FrameKind::DeducedArgSubstitution, mf.template, None, loc, |s| {
            let mut d = DeducedArgs::new(mf.depth, usize::from(mf.params));
            if s.deduce_args(&mf.args, args, false, &mut d, loc) != Tdk::Success
                || d.first_undeduced().is_some()
            {
                return None;
            }
            let mut seen = vec![false; params.len()];
            for &a in &d.args {
                let i = params.iter().position(|&p| s.arg_names_param(p, a))?;
                if std::mem::replace(&mut seen[i], true) {
                    return None;
                }
            }
            Some(d.args.clone())
        });
        match r {
            Some((Some(v), Ok(()))) => Some(v),
            _ => None,
        }
    }

    /// The member function or class template `e` (its pattern, the template,
    /// a partial specialization, or a specialization of it) belongs to.
    fn member_friend_template_of(&self, e: DeclId) -> Option<DeclId> {
        let t = if matches!(self.kind_of(e), DeclKind::FunctionTemplate | DeclKind::ClassTemplate) {
            Some(e)
        } else if let Some(t) = self.ast.described_template(self.ast.first(e)) {
            Some(t)
        } else if let Some((_, p)) = self.ast.partial_spec_info(e) {
            Some(p.template)
        } else {
            self.ast.spec_info(e).map(|(_, si)| si.template).filter(|&t| {
                matches!(self.kind_of(t), DeclKind::FunctionTemplate | DeclKind::ClassTemplate)
            })
        };
        t.map(|t| self.ast.first(t))
    }

    /// [temp.over.link]/6: the friend's member template head `inner`
    /// (its outer levels substituted by `levels`) and the member
    /// template's head `own` are equivalent in their length, kinds,
    /// packs, non-type parameter types and template template parameter
    /// heads. The member's parameters as arguments for `inner`'s level
    /// when they are. Type-constraints and requires-clauses are compared
    /// by [`Sema::member_friend_constraints_match`].
    fn member_friend_heads_match(
        &mut self,
        inner: TemplateParamListId,
        own: TemplateParamListId,
        levels: &MultiLevelArgs,
        loc: Loc,
    ) -> Option<ArgListId> {
        let (li, lo) = (*self.ast.templates.param_list(inner), *self.ast.templates.param_list(own));
        let pi: Vec<DeclId> = self.ast.lists.iter::<DeclId>(li.params).collect();
        let po: Vec<DeclId> = self.ast.lists.iter::<DeclId>(lo.params).collect();
        if pi.len() != po.len() {
            return None;
        }
        let mut args = Vec::with_capacity(po.len());
        for (&x, &y) in pi.iter().zip(&po) {
            let (kx, ky) = (self.kind_of(x), self.kind_of(y));
            let (ix, iy) = (self.ast.template_parm(x).copied(), self.ast.template_parm(y).copied());
            if kx != ky
                || self.ttp_kind(x) != self.ttp_kind(y)
                || ix.map(|i| i.pack) != iy.map(|i| i.pack)
            {
                return None;
            }
            match kx {
                DeclKind::NonTypeTemplateParm => {
                    let tx = self.ast.decls.get(x).ty()?;
                    let ty = self.ast.decls.get(y).ty()?;
                    let tx = Substituter::new(self, levels).ty(tx, loc).ok()?;
                    let tx = self.adjust_nttp_type(tx);
                    if !self.nttp_types_equivalent(tx, ty) {
                        return None;
                    }
                }
                DeclKind::TemplateTemplateParm => {
                    let (a, b) = (ix.and_then(|i| i.params), iy.and_then(|i| i.params));
                    match (a, b) {
                        (Some(a), Some(b))
                            if self.member_friend_heads_match(a, b, levels, loc).is_some() => {}
                        (None, None) => {}
                        _ => return None,
                    }
                }
                _ => {}
            }
            let a = self.template_param_arg(y);
            let pack = iy.is_some_and(|i| i.pack);
            args.push(if pack { TemplateArg::pack(self.ast.types.arg_list(&[a])) } else { a });
        }
        Some(self.ast.types.arg_list(&args))
    }
    /// [temp.over.link]/6-7, [basic.scope.scope]/4: the friend `mf`
    /// names member function `e` (of member template `t`, whose head
    /// matched the friend's inner one) only with equivalent constraints:
    /// each template parameter's type-constraint, the head's
    /// requires-clause and the trailing requires-clause (an overload set
    /// `f(U)`, `f(U) requires C<U>` has two members, WP-1130). Each side
    /// is compared substituted, as clang's `AreConstraintExpressionsEqual`
    /// does: the friend's with `levels` (the arguments the friend's head
    /// deduced, its member template level kept), the member's with its
    /// class's (`member_constraints`), so both name the member template's
    /// parameters at the same depth. A friend whose levels outside its
    /// head are not all known is still in a class template's pattern
    /// (`enclosing` is `None`): `None`, the friend only might befriend
    /// `e` ([`Grant::Speculative`], as clang leaves a dependent friend to
    /// its instantiations; WP-1146). Each instantiation of that class
    /// registers it again with every level known
    /// (`instantiate_member_friend`), and that friend is compared, so a
    /// friend of a member class template instantiated for two arguments
    /// is compared in each (WP-1145).
    fn member_friend_constraints_match(
        &mut self,
        mf: (&MemberFriend, MfForm),
        t: Option<DeclId>,
        e: DeclId,
        levels: &MultiLevelArgs,
    ) -> Option<bool> {
        if levels.substituted() != levels.depth() {
            return None;
        }
        Some(self.member_friend_constraints_equivalent(mf, t, e, levels))
    }

    fn member_friend_constraints_equivalent(
        &mut self,
        (mf, form): (&MemberFriend, MfForm),
        t: Option<DeclId>,
        e: DeclId,
        levels: &MultiLevelArgs,
    ) -> bool {
        // The friend's: type-constraints, requires-clause, trailing one.
        let mut ours: Vec<Option<ExprId>> = Vec::new();
        if t.is_some() {
            let Some(inner) = form.inner_list else { return false };
            let l = *self.ast.templates.param_list(inner);
            let ps: Vec<DeclId> = self.ast.lists.iter::<DeclId>(l.params).collect();
            ours.extend(ps.iter().map(|&p| self.ast.template_parm(p).and_then(|i| i.constraint)));
            ours.push(l.requires);
        }
        ours.push(form.requires);
        // The member's, from its pattern's declaration when its class is
        // a specialization (they stay the pattern's). Each side's
        // function parameters, which a trailing requires-clause may name,
        // become parameters with the substituted types
        // ([temp.over.link]/5: positions and types compare; WP-1146).
        let params = |s: &Self, f: Option<DeclId>| -> Vec<DeclId> {
            f.and_then(|f| s.ast.decls.function(f))
                .map(|x| s.ast.lists.iter::<DeclId>(x.params).collect())
                .unwrap_or_default()
        };
        let (theirs, outer) = if let Some(t) = t {
            let (src, map) = match self.inst.concepts.member_constraints.get(&t) {
                Some(&(pt, _)) if pt != t => (pt, self.member_cmp_constraints(t)),
                _ => (t, FxHashMap::default()),
            };
            let Some(info) = self.ast.template_info(src).copied() else { return false };
            let l = *self.ast.templates.param_list(info.params);
            let ps: Vec<DeclId> = self.ast.lists.iter::<DeclId>(l.params).collect();
            let mut v: Vec<Option<ExprId>> =
                ps.iter().map(|&p| self.ast.template_parm(p).and_then(|i| i.constraint)).collect();
            v.push(l.requires);
            let f = self.templated_function(src);
            v.push(f.and_then(|f| self.ast.templates.trailing_requires.get(f).copied()));
            let v = v.into_iter().map(|c| c.map(|c| map.get(&c).copied().unwrap_or(c))).collect();
            (v, None)
        } else {
            let r = self.ast.templates.trailing_requires.get(e).copied();
            let mc = self.inst.concepts.member_constraints.get(&e).cloned();
            let outer = mc.map(|(p, o)| (o, params(self, Some(p))));
            (vec![r], outer)
        };
        if ours.len() != theirs.len()
            || ours.iter().zip(&theirs).any(|(a, b)| a.is_some() != b.is_some())
        {
            return false;
        }
        let mut inner = levels.clone();
        if let Some(t) = t {
            inner.push(ArgListId::EMPTY, t, LevelMode::Retain);
        }
        let loc = self.ast.decls.get(e).loc();
        for (a, b) in ours.into_iter().zip(theirs) {
            let (Some(a), Some(mut b)) = (a, b) else { continue };
            let mut sub = Substituter::new(self, &inner);
            for &p in &mf.fn_params {
                let _ = sub.nested_prototype_param(p, loc);
            }
            let Ok(a) = sub.expr(a) else { return false };
            if let Some((o, ps)) = &outer {
                let mut sub = Substituter::new(self, o);
                for &p in ps {
                    let _ = sub.nested_prototype_param(p, loc);
                }
                let Ok(x) = sub.expr(b) else { return false };
                b = x;
            }
            if !self.exprs_equivalent(a, b) {
                return false;
            }
        }
        true
    }
}
