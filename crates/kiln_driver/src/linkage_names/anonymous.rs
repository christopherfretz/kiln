//! Provider evidence for implicit special members, independent of Sema's
//! compatibility-dependent anonymous-member deletion and ABI decisions.
use kiln_ast::decl::{DeclFlags, DeclKind, Defaulted, DefinitionBits as B};
use kiln_ast::names::{DeclNameView, OverloadedOperator};
use kiln_ast::types::TypeView;
use kiln_ast::{Ast, DeclId, QualType};
use kiln_source::fx::FxHashSet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    DefaultCtor,
    CopyCtor,
    MoveCtor,
    CopyAssign,
    MoveAssign,
    Dtor,
}

impl Operation {
    fn of(ast: &Ast, d: DeclId) -> Option<Self> {
        let decl = ast.decls.get(d);
        let ctor = match decl.kind() {
            DeclKind::CXXDestructor => return Some(Self::Dtor),
            DeclKind::CXXConstructor => true,
            DeclKind::CXXMethod
                if matches!(
                    ast.names.view(decl.name()),
                    DeclNameView::Operator(OverloadedOperator::Equal)
                ) =>
            {
                false
            }
            _ => return None,
        };
        let mut params = ast.lists.iter::<DeclId>(ast.decls.function(d)?.params);
        let Some(first) = params.next() else { return ctor.then_some(Self::DefaultCtor) };
        if ctor && ast.decls.param(first)?.default_arg.is_some() {
            return Some(Self::DefaultCtor);
        }
        let ty = ast.decls.get(first).ty()?;
        let (inner, moving) = match ast.types.canonical_view(ty) {
            TypeView::LValueRef(t) => (t, false),
            TypeView::RValueRef(t) => (t, true),
            _ if !ctor => (ty, false),
            _ => return None,
        };
        if ast.first(ast.types.as_record(inner)?) != ast.first(decl.ctx()?) {
            return None;
        }
        Some(match (ctor, moving) {
            (true, false) => Self::CopyCtor,
            (true, true) => Self::MoveCtor,
            (false, false) => Self::CopyAssign,
            (false, true) => Self::MoveAssign,
        })
    }

    // A user-declared copy, move or destructor suppresses an implicit
    // move. In that case the rvalue would need the copy operation
    // ([class.copy.ctor]/8, [class.copy.assign]/4). A TRIVIAL_MOVE_*
    // bit may describe a hypothetical move that was never declared.
    fn selected(self, bits: B, is_const: bool) -> Self {
        let suppressed = [
            B::USER_DECLARED_COPY_CTOR,
            B::USER_DECLARED_MOVE_CTOR,
            B::USER_DECLARED_COPY_ASSIGN,
            B::USER_DECLARED_MOVE_ASSIGN,
            B::USER_DECLARED_DTOR,
        ]
        .into_iter()
        .any(|flag| bits.contains(flag));
        match self {
            Self::MoveCtor
                if is_const || (suppressed && !bits.contains(B::USER_DECLARED_MOVE_CTOR)) =>
            {
                Self::CopyCtor
            }
            Self::MoveAssign if suppressed && !bits.contains(B::USER_DECLARED_MOVE_ASSIGN) => {
                Self::CopyAssign
            }
            _ => self,
        }
    }

    // A triviality bit alone does not exclude a second, non-trivial
    // overload or a deleted defaulted declaration ([special], [class.copy]).
    fn trivial(self, ast: &Ast, class: DeclId, bits: B) -> bool {
        let (yes, no) = match self {
            Self::DefaultCtor => (
                B::TRIVIAL_DEFAULT_CTOR,
                B::NONTRIVIAL_DEFAULT_CTOR.with(B::DEFAULTED_DEFAULT_CTOR_DELETED),
            ),
            Self::CopyCtor => {
                (B::TRIVIAL_COPY_CTOR, B::NONTRIVIAL_COPY_CTOR.with(B::DEFAULTED_COPY_CTOR_DELETED))
            }
            Self::MoveCtor => {
                (B::TRIVIAL_MOVE_CTOR, B::NONTRIVIAL_MOVE_CTOR.with(B::DEFAULTED_MOVE_CTOR_DELETED))
            }
            Self::CopyAssign => (B::TRIVIAL_COPY_ASSIGN, B::NONTRIVIAL_COPY_ASSIGN),
            Self::MoveAssign => (B::TRIVIAL_MOVE_ASSIGN, B::NONTRIVIAL_MOVE_ASSIGN),
            Self::Dtor => (B::TRIVIAL_DTOR, B::DEFAULTED_DTOR_DELETED),
        };
        bits.contains(yes)
            && bits.bits() & no.bits() == 0
            && !ast.members(class).any(|m| {
                Self::of(ast, m) == Some(self)
                    && ast.decls.function(m).is_some_and(|f| {
                        f.spec.is_deleted()
                            || (!ast.decls.get(m).has(DeclFlags::IMPLICIT)
                                && f.spec.defaulted() == Defaulted::No)
                    })
            })
    }

    fn sensitive_field(self, ast: &Ast, ty: QualType) -> bool {
        match self {
            Self::DefaultCtor | Self::CopyAssign | Self::MoveAssign => {
                ast.types.effective_quals(ty).is_const() || ast.types.is_reference(ty)
            }
            Self::CopyCtor => matches!(ast.types.canonical_view(ty), TypeView::RValueRef(_)),
            Self::MoveCtor | Self::Dtor => false,
        }
    }
}

pub(super) fn uncertain(ast: &Ast, d: DeclId) -> bool {
    let decl = ast.decls.get(d);
    if !decl.has(DeclFlags::IMPLICIT) {
        return false;
    }
    let Some(op) = Operation::of(ast, d) else { return false };
    let Some(owner) = decl.ctx().and_then(|c| ast.definition(c)) else { return false };
    // Only descend into anonymous fields of the owner. A named sibling,
    // even one with a user-provided operation, is outside this restriction.
    // Inspect the leaves even when a wrapper reports a trivial operation:
    // a deleted move may have fallen back to a trivial copy.
    let mut pending = vec![owner];
    let mut seen = FxHashSet::default();
    while let Some(class) = pending.pop() {
        if !seen.insert(class) {
            continue;
        }
        let anonymous = ast.decls.record(class).is_some_and(|r| r.defn.contains(B::ANONYMOUS));
        for m in ast.members(class) {
            let field = ast.decls.get(m);
            if field.kind() != DeclKind::Field {
                continue;
            }
            let Some(mut ty) = field.ty() else { return true };
            while ast.types.is_array(ty) {
                let Some(t) = ast.types.element(ty) else { return true };
                ty = t;
            }
            if anonymous && (op.sensitive_field(ast, ty) || ast.types.is_dependent(ty)) {
                return true;
            }
            let Some(rec) = ast.types.as_record(ty) else { continue };
            let Some(def) = ast.definition(rec) else { return true };
            let Some(r) = ast.decls.record(def) else { return true };
            if r.defn.contains(B::ANONYMOUS) {
                pending.push(def);
            } else if anonymous {
                let quals = ast.types.effective_quals(ty);
                // A const subobject can select a copy for an rvalue even
                // when a non-const move was declared. Volatile overload
                // resolution is outside this structural proof.
                if quals.is_volatile()
                    || !op.selected(r.defn, quals.is_const()).trivial(ast, def, r.defn)
                {
                    return true;
                }
            }
        }
    }
    false
}
