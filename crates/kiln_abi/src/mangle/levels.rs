//! A copy of a requires-expression that waits for its template argument
//! levels ([`kiln_ast::expr::RequiresLevels`], WP-5676).
//!
//! Its requirements are the pattern's, so a parameter in them has the
//! pattern's depth: for `h(typename M<Y>::template A<T> *)` with
//! `A = V<requires { requires sizeof(O) == 1; }>` the depth 0 is `M`'s,
//! not `h`'s. clang substitutes the enclosing levels when it forms the
//! type and mangles the result. Here a parameter of a substituted level is
//! mangled as its argument and one of a level that stays with the depth
//! it has once the others are gone. Two functions whose types differ only
//! in the levels have two names, unless the levels only change a size that
//! has the same value (`sizeof(O *)`): clang writes the value as well.
//!
//! Three forms that clang folds or resolves by the substitution are
//! followed: `sizeof` and `alignof` of a type that is known, a member of a
//! known class (`typename O::x`, `O::v`) and a reference to a reference.
//! The name must not depend on what else the translation unit instantiates,
//! so a class that is complete only if something asked for it is not read
//! ([`Mangler::known_definition`]).

use super::{Mangler, Sub, ValueContext};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprKind, TraitKind};
use kiln_ast::ids::{ArgListId, DeclId, ExprId, NnsId, QualType, TemplateParamListId};
use kiln_ast::names::DeclName;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{ArgView, Nns, TemplateArg, TypeFlags, TypeView};
use kiln_source::symbol::Symbol;

/// The levels met by one [`Mangler`].
#[derive(Default)]
pub(super) struct Levels<'a> {
    frames: Vec<Frame<'a>>,
    /// The frame the parameters being mangled belong to; `None`: those
    /// of the declaration itself.
    current: Option<u32>,
    /// The candidates of [`Sub::Framed`]: their frame and key.
    framed: Vec<(u32, Sub)>,
    /// Spellings without back-references ([`Mangler::spelling`]).
    spelled: Vec<(Sub, String)>,
    /// A spelling is being formed: no candidate is used or recorded.
    pub(super) expanding: bool,
}

/// The levels of one copy.
struct Frame<'a> {
    id: ArgListId,
    levels: &'a [TemplateArg],
    /// The class the requires-expression is written in, if any.
    home: Option<DeclId>,
    /// The frame its arguments belong to.
    outer: Option<u32>,
}

/// What a parameter named in a copy stands for.
pub(super) enum LevelParam {
    /// Its argument.
    Arg(TemplateArg),
    /// It stays a parameter, of this depth.
    Stays(u32),
}

impl Mangler<'_, '_> {
    /// The frame of a copy with levels `id` and the pattern's body `body`,
    /// met in the current frame.
    pub(super) fn enter_levels(&mut self, id: ArgListId, body: DeclId) -> u32 {
        let home = self.ast.decls.get(body).ctx().and_then(|c| self.enclosing_class(c));
        let id = self.ast.types.canonical_args(id);
        let outer = self.levels.current;
        let frames = &mut self.levels.frames;
        let at = frames
            .iter()
            .position(|f| f.id == id && f.outer == outer && f.home == home)
            .unwrap_or_else(|| {
                frames.push(Frame { id, levels: self.ast.types.args(id), home, outer });
                frames.len() - 1
            });
        u32::try_from(at).unwrap_or(u32::MAX)
    }

    /// The innermost class that is `d` or encloses it.
    fn enclosing_class(&self, d: DeclId) -> Option<DeclId> {
        let mut next = Some(d);
        while let Some(d) = next {
            if self.ast.decls.get(d).kind() == DeclKind::CXXRecord
                || self.ast.partial_spec_info(d).is_some()
            {
                return Some(self.ast.first(d));
            }
            next = self.ast.decls.get(d).ctx();
        }
        None
    }

    /// Whether the current copy is written in class `pattern`.
    fn written_in(&self, pattern: DeclId) -> bool {
        let pattern = self.ast.first(pattern);
        let mut home = self.levels.current.and_then(|f| self.levels.frames[f as usize].home);
        while let Some(c) = home {
            if c == pattern {
                return true;
            }
            home = self.ast.decls.get(c).ctx().and_then(|c| self.enclosing_class(c));
        }
        false
    }

    /// The definition of class or enumeration `d` when every translation
    /// unit that forms the current copy has it: one that is no implicit
    /// instantiation, a class the copy is written in, or an unscoped
    /// enumeration, which comes with its class ([temp.inst]/3). A
    /// requirement does not complete a class before those in front of it
    /// are satisfied ([expr.prim.req.general]/5), so `S<int>` and
    /// `M<Y>::L` can be complete in one unit only.
    fn known_definition(&self, d: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let instantiated = ast.instantiated_from(d).is_some()
            || ast.spec_info(d).is_some_and(|(_, i)| i.kind != SpecKind::ExplicitSpecialization);
        let unscoped = || ast.decls.enumeration(d).is_some_and(|e| !e.is_scoped());
        (!instantiated || unscoped() || self.copied_home(d)).then(|| ast.definition(d))?
    }

    /// Whether `d` is one of the classes the current copy is written in.
    fn copied_home(&self, d: DeclId) -> bool {
        let mut home = self.levels.current.and_then(|f| self.levels.frames[f as usize].home);
        while let Some(c) = home {
            if self.copied_class_of(c).is_some_and(|c| self.ast.first(c) == self.ast.first(d)) {
                return true;
            }
            home = self.ast.decls.get(c).ctx().and_then(|c| self.enclosing_class(c));
        }
        false
    }

    /// Runs `f` with the parameters of `frame`.
    pub(super) fn in_frame<R>(&mut self, frame: Option<u32>, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = std::mem::replace(&mut self.levels.current, frame);
        let r = f(self);
        self.levels.current = saved;
        r
    }

    /// In a copy, what the parameter `(depth, index)` stands for and the
    /// frame that is in; `None` outside a copy.
    pub(super) fn level_param(&self, depth: u32, index: u32) -> Option<(LevelParam, Option<u32>)> {
        let frame = &self.levels.frames[self.levels.current? as usize];
        let at = depth as usize;
        let gone = frame.levels.iter().take(at).filter(|a| is_level(a)).count();
        let stays = LevelParam::Stays(depth - u32::try_from(gone).unwrap_or(depth));
        let arg = match frame.levels.get(at).map(TemplateArg::view) {
            Some(ArgView::Pack(l)) => self.ast.types.args(l).get(index as usize).copied(),
            _ => None,
        };
        let p = match arg {
            Some(a) if !matches!(a.view(), ArgView::Null) => LevelParam::Arg(a),
            _ => stays,
        };
        Some((p, frame.outer))
    }

    /// The argument `a` in the place of a parameter.
    pub(super) fn level_arg(&mut self, a: TemplateArg) {
        let expr = match a.view() {
            ArgView::Type(t) => return self.ty(t),
            ArgView::Value { ty, value } => {
                return self.value_in_arg(ty, value, ValueContext::Subvalue);
            }
            ArgView::Template(n) => return self.template_name(n),
            ArgView::Expr { expr, .. } => Some(expr),
            ArgView::Profile(p) => self.ast.types.profile_expr(p),
            v => return self.template_arg(v),
        };
        // An expression without an encoding is noted in `failed`.
        if let Some(e) = expr {
            self.expression(e);
        }
    }

    /// In a copy, the type that `q` is once the levels are substituted,
    /// where that needs no new type, and its frame.
    pub(super) fn copied_type(&self, q: QualType) -> Option<(QualType, Option<u32>)> {
        self.levels.current?;
        let types = &self.ast.types;
        if !types.flags(q.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            return None;
        }
        let c = types.canonical(q);
        let (t, frame) = match types.canonical_view(c) {
            TypeView::CanonTemplateTypeParm { depth, index, .. } => {
                match self.level_param(depth, index)? {
                    (LevelParam::Arg(a), outer) => match a.view() {
                        ArgView::Type(t) => (t, outer),
                        _ => return None,
                    },
                    (LevelParam::Stays(_), _) => return None,
                }
            }
            TypeView::DependentName { nns, name, .. } => {
                let m = self.member(self.copied_class(nns)?, name)?;
                (self.member_type(m)?, None)
            }
            // A member class or enumeration of the enclosing class.
            TypeView::Record(d) | TypeView::Enum(d) => {
                (self.ast.tag_type(self.copied_decl(d)?), None)
            }
            // The enclosing class itself: `M` or `M<P...>` in `M`. Another
            // template's `S<O>` stays: which specializations of it exist
            // depends on the rest of the translation unit.
            TypeView::TemplateSpecialization { name, args, .. } => {
                let info = self.ast.template_info(types.template_decl(name)?)?;
                let unqualified = |a: &TemplateArg| match a.view() {
                    ArgView::Type(t) => types.canonical(t).quals_bits() == 0,
                    _ => true,
                };
                if !self.written_in(info.pattern?) || !types.args(args).iter().all(unqualified) {
                    return None;
                }
                let own = self.ast.templates.param_list(info.params).params;
                let own = self.ast.lists.iter::<DeclId>(own);
                let args = types.args(args);
                if own.len() != args.len()
                    || !own.zip(args).all(|(p, a)| self.is_own_param_arg(p, a.view()))
                {
                    return None;
                }
                (self.ast.tag_type(self.copied_class_of(info.pattern?)?), None)
            }
            // `using typename B<O>::t;`.
            TypeView::UnresolvedUsing(d) => {
                let class = self.copied_class_of(self.ast.decls.get(d).ctx()?)?;
                let m = self.member(class, self.ast.decls.get(d).name().as_ident()?)?;
                (self.member_type(m)?, None)
            }
            // [dcl.ref]/6.
            TypeView::LValueRef(p) => {
                let (r, frame) = self.copied_type(p)?;
                // `X & &` is `X &`; `X && &` needs a type that may not exist
                // ([`Mangler::compound`]).
                return matches!(types.canonical_view(r), TypeView::LValueRef(_))
                    .then_some((r, frame));
            }
            TypeView::RValueRef(p) => {
                let (r, frame) = self.copied_type(p)?;
                return matches!(
                    types.canonical_view(r),
                    TypeView::LValueRef(_) | TypeView::RValueRef(_)
                )
                .then_some((r, frame));
            }
            _ => return None,
        };
        let reference =
            matches!(types.canonical_view(t), TypeView::LValueRef(_) | TypeView::RValueRef(_));
        let quals = if reference { 0 } else { c.quals_bits() };
        Some((QualType::new(t.ty(), t.quals_bits() | quals), frame))
    }

    /// The type that member `m` of a known class names.
    fn member_type(&self, m: DeclId) -> Option<QualType> {
        let ast = self.ast;
        let t = match ast.decls.get(m).kind() {
            DeclKind::Typedef | DeclKind::TypeAlias => ast.decls.typedef(m)?.underlying,
            DeclKind::CXXRecord | DeclKind::Enum => ast.tag_type(m),
            _ => return None,
        };
        (!ast.types.flags(t.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION)).then_some(t)
    }

    /// In a copy, the class that `c` is: `c` is the pattern of a class
    /// template or partial specialization one of whose levels is known, or
    /// a member class of one.
    pub(super) fn copied_class_of(&self, c: DeclId) -> Option<DeclId> {
        let frame = &self.levels.frames[self.levels.current? as usize];
        let ast = self.ast;
        let first = ast.first(c);
        let level = |l: TemplateParamListId| {
            let depth = usize::from(ast.templates.param_list(l).depth);
            match frame.levels.get(depth)?.view() {
                ArgView::Pack(l) => Some(l),
                _ => None,
            }
        };
        if let Some((_, p)) = ast.partial_spec_info(first) {
            let args = level(p.params)?;
            let t = self.copied_decl(p.template).unwrap_or(p.template);
            return ast.templates.specs_of(ast.first(t)).iter().copied().find(|&s| {
                ast.spec_info(s).is_some_and(|(_, i)| {
                    ast.partial_spec_info(i.from).is_some_and(|(_, f)| f.partial == p.partial)
                        && i.from_args.is_some_and(|a| ast.types.canonical_args(a) == args)
                })
            });
        }
        if let Some(t) = ast.described_template(first) {
            let args = level(ast.template_info(t)?.params)?;
            let t = self.copied_decl(t).unwrap_or(t);
            return ast.templates.find_spec(ast.first(t), args);
        }
        self.copied_decl(c)
    }

    /// In a copy, the declaration of a known class that `d`, declared in
    /// the class template it is a specialization of, stands for: clang has
    /// that declaration in the substituted expression.
    pub(super) fn copied_decl(&self, d: DeclId) -> Option<DeclId> {
        self.levels.current?;
        let ast = self.ast;
        let ctx = ast.decls.get(d).ctx()?;
        if !matches!(ast.decls.get(ctx).kind(), DeclKind::CXXRecord | DeclKind::Enum)
            && ast.partial_spec_info(ctx).is_none()
        {
            return None;
        }
        ast.templates.find_member(self.copied_class_of(ctx)?, d)
    }

    /// In a copy, the declaration the expression `e` names.
    pub(super) fn copied_named(&self, e: ExprId) -> Option<DeclId> {
        self.levels.current?;
        let ast = self.ast;
        match ast.exprs.get(e).kind() {
            ExprKind::DeclRefExpr => {
                let d = ast.exprs.decl(e);
                Some(self.copied_decl(d).unwrap_or(d))
            }
            // A name from a dependent using-declaration of the class.
            ExprKind::CXXDependentScopeMemberExpr => {
                let owner = ast.templates.dependent_using_owner.get(e).copied()?;
                let class = self.copied_class_of(owner)?;
                self.member(class, ast.dependent_member_name(e).as_ident()?)
            }
            _ => None,
        }
    }

    /// In a copy, the known class whose member templates the unqualified
    /// name `e` finds.
    pub(super) fn copied_lookup_class(&self, e: ExprId) -> Option<DeclId> {
        self.levels.current?;
        let ast = self.ast;
        if ast.templates.expr_nns.contains(e) {
            return None;
        }
        let found = ast.strip_shadow(ast.unresolved_decls(e).first().copied()?);
        let ctx = ast.decls.get(found).ctx()?;
        (ast.decls.get(ctx).kind() == DeclKind::CXXRecord || ast.partial_spec_info(ctx).is_some())
            .then(|| self.copied_class_of(ctx))?
    }

    /// In a copy, whether `d` belongs to a class template whose level
    /// is one of the copy's.
    fn in_copied_pattern(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let mut next = Some(d);
        while let Some(d) = next {
            if ast.described_template(d).is_some() || ast.partial_spec_info(d).is_some() {
                return true;
            }
            next = ast.decls.get(d).ctx();
        }
        false
    }

    /// In a copy, the frame of the parameters in the encoding of the named
    /// entity `d`: an entity of no class template pattern has parameters of
    /// its own only.
    pub(super) fn entity_frame(&self, d: DeclId) -> Option<u32> {
        self.levels.current.filter(|_| self.in_copied_pattern(d))
    }

    /// In a copy, the class or enumeration a qualifier `O::` or `O::x::` is.
    pub(super) fn copied_class(&self, nns: NnsId) -> Option<DeclId> {
        let types = &self.ast.types;
        let ty = match types.nns_view(nns) {
            Nns::Type { ty, .. } => self.copied_type(ty)?.0,
            Nns::Identifier { prefix: Some(p), name } => {
                self.member_type(self.member(self.copied_class(p)?, name)?)?
            }
            _ => return None,
        };
        match types.canonical_view(ty) {
            TypeView::Record(d) | TypeView::Enum(d) => Some(d),
            _ => None,
        }
    }

    /// In a copy, the member class or enumeration of the enclosing class's
    /// pattern that `nns` names.
    fn pattern_class(&self, nns: NnsId) -> Option<DeclId> {
        self.levels.current?;
        let ast = self.ast;
        match ast.types.nns_view(nns) {
            Nns::Type { ty, .. } => match ast.types.canonical_view(ast.types.canonical(ty)) {
                TypeView::Record(d) | TypeView::Enum(d) if self.in_copied_pattern(d) => Some(d),
                _ => None,
            },
            // `L::D` with a member class `L`.
            Nns::Identifier { prefix: Some(p), name } => {
                ast.members(ast.definition(self.pattern_class(p)?)?).find(|&m| {
                    let m = ast.decls.get(m);
                    matches!(m.kind(), DeclKind::CXXRecord | DeclKind::Enum)
                        && m.name().as_ident() == Some(name)
                })
            }
            _ => None,
        }
    }

    /// In a copy, the class or enumeration that the qualifier `nns` is, and
    /// the frame its name is written in.
    pub(super) fn copied_qualifier(&self, nns: NnsId) -> Option<(QualType, Option<u32>)> {
        self.levels.current?;
        if let Some(class) = self.copied_class(nns) {
            return Some((self.ast.tag_type(class), None));
        }
        Some((self.ast.tag_type(self.pattern_class(nns)?), self.levels.current))
    }

    /// In a copy, the static data member or enumerator `O::name` is.
    pub(super) fn copied_static_member(&self, nns: NnsId, name: DeclName) -> Option<DeclId> {
        self.levels.current?;
        let name = name.as_ident()?;
        if let Some(m) = self.copied_class(nns).and_then(|c| self.member(c, name)) {
            let kind = self.ast.decls.get(m).kind();
            return matches!(kind, DeclKind::Var | DeclKind::EnumConstant).then_some(m);
        }
        // Of a member class of the enclosing class: the pattern's has the same
        // name in the current frame, whether or not that class is instantiated.
        let ast = self.ast;
        let pattern = ast.definition(self.pattern_class(nns)?)?;
        ast.members(pattern).find(|&m| {
            let m = ast.decls.get(m);
            m.kind() == DeclKind::Var && m.name().as_ident() == Some(name)
        })
    }

    /// The member `name` of the class or enumeration `d`, if its definition is
    /// known.
    fn member(&self, d: DeclId, name: Symbol) -> Option<DeclId> {
        self.member_in(self.known_definition(d)?, name)
    }

    /// The first member `name` of the defined class or enumeration `def`, or
    /// else of its one base class that has it ([class.member.lookup]).
    fn member_in(&self, def: DeclId, name: Symbol) -> Option<DeclId> {
        let ast = self.ast;
        let named =
            |c: DeclId| ast.members(c).find(|&m| ast.decls.get(m).name().as_ident() == Some(name));
        // The enumerators of an unscoped enumeration are members too.
        let enumerator = || {
            ast.members(def)
                .filter(|&m| ast.decls.enumeration(m).is_some_and(|e| !e.is_scoped()))
                .find_map(named)
        };
        if let Some(m) = named(def).or_else(enumerator) {
            // A using-declaration names what it introduces.
            if ast.decls.get(m).kind() != DeclKind::Using {
                return Some(ast.strip_shadow(m));
            }
            let mut shadows = ast.using_shadows(m);
            return shadows.next().filter(|_| shadows.len() == 0).map(|s| ast.strip_shadow(s));
        }
        let mut found = None;
        for b in ast.decls.bases(def, &ast.lists) {
            let m =
                ast.types.as_record(b.ty).and_then(|b| self.member_in(ast.definition(b)?, name));
            if found.is_some() && m.is_some() && m != found {
                return None;
            }
            found = found.or(m);
        }
        found
    }

    /// The value of the `sizeof` or `alignof` expression `e` in a copy
    /// when the levels settle its operand's type.
    pub(super) fn copied_trait_value(&self, e: ExprId) -> Option<u64> {
        self.levels.current?;
        let ast = self.ast;
        let kind = ast.exprs.trait_kind(e);
        if !matches!(kind, TraitKind::SizeOf | TraitKind::AlignOf | TraitKind::PreferredAlignOf) {
            return None;
        }
        let operand = if let Some(t) = ast.exprs.trait_type_arg(e) {
            t
        } else {
            let sub = self.skip_transparent(ast.exprs.first_child(e, &ast.lists)?);
            ast.decls.get(self.copied_named(sub)?).ty()?
        };
        let known =
            |t: QualType| !ast.types.flags(t.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION);
        let mut t = match ast.types.canonical_view(operand) {
            _ if known(operand) => ast.types.canonical(operand),
            // A pointer's size does not depend on what it points to.
            TypeView::Pointer(p) => self.copied_type(p).map(|_| operand)?,
            _ => self.copied_type(operand)?.0,
        };
        if let TypeView::LValueRef(r) | TypeView::RValueRef(r) = ast.types.canonical_view(t) {
            t = r;
        }
        if t != operand && !known(t) {
            return None;
        }
        if let Some(d) = crate::layout::props::base_element_record(ast, t) {
            self.known_definition(d)?;
        }
        let target = crate::Target::for_types(ast.types.target());
        let l = crate::layout::type_size_align(ast, t, &target);
        Some(if kind == TraitKind::SizeOf { l.size } else { l.align })
    }

    // ---- substitution candidates -----------------------------------------

    /// The key of candidate `s` in the current frame: one that depends on
    /// parameters belongs to the frame, whose parameters have numbers of
    /// their own.
    pub(super) fn framed_key(&mut self, s: Sub) -> Sub {
        let Some(frame) = self.levels.current else { return s };
        let dependent = match s {
            Sub::Type(q) => {
                self.ast.types.flags(q.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            }
            Sub::Nns(_) | Sub::DepTemplate(..) | Sub::DepBase(_) => true,
            Sub::Decl(d) | Sub::Template(d) | Sub::Injected(d) => self.in_copied_pattern(d),
            _ => false,
        };
        if !dependent {
            return s;
        }
        let framed = &mut self.levels.framed;
        let at = framed.iter().position(|&f| f == (frame, s)).unwrap_or_else(|| {
            framed.push((frame, s));
            framed.len() - 1
        });
        Sub::Framed(u32::try_from(at).unwrap_or(u32::MAX))
    }

    /// The candidate that is the type `s` when one of the two belongs to a
    /// copy: `T` at depth 1 in the copy and the function's `T` at depth 0
    /// are one type. Types of different frames are the same if they are
    /// spelled the same.
    pub(super) fn same_spelled_type(&mut self, s: Sub) -> Option<usize> {
        if self.levels.framed.is_empty() {
            return None;
        }
        let wanted = self.spelling(s)?;
        (0..self.subs.len()).find(|&k| {
            let x = self.subs[k];
            (matches!(s, Sub::Framed(_)) || matches!(x, Sub::Framed(_)))
                && self.spelling(x).as_ref() == Some(&wanted)
        })
    }

    /// The mangling of the type candidate `s` without back-references.
    fn spelling(&mut self, s: Sub) -> Option<String> {
        let (frame, q) = match s {
            Sub::Type(q) => (None, q),
            Sub::Framed(k) => match self.levels.framed[k as usize] {
                (f, Sub::Type(q)) => (Some(f), q),
                _ => return None,
            },
            _ => return None,
        };
        if let Some((_, t)) = self.levels.spelled.iter().find(|&&(x, _)| x == s) {
            return Some(t.clone());
        }
        let snap = self.snapshot();
        let expanding = std::mem::replace(&mut self.levels.expanding, true);
        self.in_frame(frame, |m| m.ty(q));
        self.levels.expanding = expanding;
        let text = self.out.split_off(snap.out);
        self.restore(&snap);
        self.levels.spelled.push((s, text.clone()));
        Some(text)
    }
}

/// Whether a level is substituted.
fn is_level(a: &TemplateArg) -> bool {
    matches!(a.view(), ArgView::Pack(_))
}
