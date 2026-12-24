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
//! in the levels have two names.
//!
//! Three forms that clang folds or resolves by the substitution are
//! followed: `sizeof` and `alignof` of a type that is known, a member of a
//! known class (`typename O::x`, `O::v`) and a reference to a reference.

use super::{Mangler, Sub, ValueContext};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprKind, TraitKind};
use kiln_ast::ids::{ArgListId, DeclId, ExprId, NnsId, QualType};
use kiln_ast::names::DeclName;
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

impl<'a> Mangler<'a, '_> {
    /// The frame of a copy with levels `id`, met in the current frame.
    pub(super) fn enter_levels(&mut self, id: ArgListId) -> u32 {
        let id = self.ast.types.canonical_args(id);
        let outer = self.levels.current;
        let frames = &mut self.levels.frames;
        let at = frames.iter().position(|f| f.id == id && f.outer == outer).unwrap_or_else(|| {
            frames.push(Frame { id, levels: self.ast.types.args(id), outer });
            frames.len() - 1
        });
        u32::try_from(at).unwrap_or(u32::MAX)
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
        let arg = match frame.levels.get(at).map(|a| a.view()) {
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
                let n = self.ast.decls.get(m);
                let t = match n.kind() {
                    DeclKind::Typedef | DeclKind::TypeAlias => {
                        self.ast.decls.typedef(m)?.underlying
                    }
                    DeclKind::CXXRecord | DeclKind::Enum => self.ast.tag_type(m),
                    _ => return None,
                };
                if types.flags(t.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
                    return None;
                }
                (t, None)
            }
            // [dcl.ref]/6.
            TypeView::LValueRef(p) => {
                let (r, frame) = self.copied_type(p)?;
                // `T &&` needs the type `T &`, which may not exist.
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

    /// In a copy, the class a qualifier `O::` is.
    fn copied_class(&self, nns: NnsId) -> Option<DeclId> {
        let types = &self.ast.types;
        let Nns::Type { prefix: None, ty, .. } = types.nns_view(nns) else { return None };
        types.as_record(self.copied_type(ty)?.0)
    }

    /// In a copy, the static data member or enumerator `O::name` is.
    pub(super) fn copied_static_member(&self, nns: NnsId, name: DeclName) -> Option<DeclId> {
        self.levels.current?;
        let m = self.member(self.copied_class(nns)?, name.as_ident()?)?;
        matches!(self.ast.decls.get(m).kind(), DeclKind::Var | DeclKind::EnumConstant).then_some(m)
    }

    /// The first member `name` of the complete class `d`, or else of its
    /// one base class that has it ([class.member.lookup]).
    fn member(&self, d: DeclId, name: Symbol) -> Option<DeclId> {
        let ast = self.ast;
        let def = ast.definition(d)?;
        if let Some(m) =
            ast.members(def).find(|&m| ast.decls.get(m).name().as_ident() == Some(name))
        {
            return Some(m);
        }
        let mut found = None;
        for b in ast.decls.bases(def, &ast.lists) {
            let m = ast.types.as_record(b.ty).and_then(|b| self.member(b, name));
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
        let operand = match ast.exprs.trait_type_arg(e) {
            Some(t) => t,
            None => {
                let sub = self.skip_transparent(ast.exprs.first_child(e, &ast.lists)?);
                if ast.exprs.get(sub).kind() != ExprKind::DeclRefExpr {
                    return None;
                }
                ast.decls.get(ast.exprs.decl(sub)).ty()?
            }
        };
        let mut t = match ast.types.canonical_view(operand) {
            // A pointer's size does not depend on what it points to.
            TypeView::Pointer(p) => self.copied_type(p).map(|_| operand)?,
            _ => self.copied_type(operand)?.0,
        };
        if let TypeView::LValueRef(r) | TypeView::RValueRef(r) = ast.types.canonical_view(t) {
            t = r;
        }
        if t != operand && ast.types.flags(t.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            return None;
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
