//! Provider evidence for defaulted operations, independent of Sema's
//! compatibility-dependent anonymous-member deletion and ABI decisions.
use kiln_ast::decl::{DeclFlags, DeclKind, Defaulted, DefinitionBits as B};
use kiln_ast::names::{DeclNameView, OverloadedOperator};
use kiln_ast::types::TypeView;
use kiln_ast::{Ast, DeclId, QualType};
use kiln_source::fx::FxHashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Operation {
    DefaultCtor,
    CopyCtor,
    MoveCtor,
    CopyAssign,
    MoveAssign,
    Dtor,
    Comparison(OverloadedOperator),
}

impl Operation {
    fn of(ast: &Ast, d: DeclId) -> Option<Self> {
        use OverloadedOperator as O;
        let decl = ast.decls.get(d);
        if let DeclNameView::Operator(
            op @ (O::EqualEqual
            | O::ExclaimEqual
            | O::Spaceship
            | O::Less
            | O::LessEqual
            | O::Greater
            | O::GreaterEqual),
        ) = ast.names.view(decl.name())
        {
            return Some(Self::Comparison(op));
        }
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
            Self::Comparison(_) => return false,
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
            Self::MoveCtor | Self::Dtor | Self::Comparison(_) => false,
        }
    }
}

type Key = (DeclId, Operation);

#[derive(Default)]
pub(super) struct Checks {
    uncertain: FxHashMap<Key, bool>,
}

enum Step {
    Visit(Key),
    Finish(Key),
}

fn defaulted_comparison(ast: &Ast, first: DeclId) -> bool {
    let defaulted = |d| {
        ast.redecls_of(d).any(|r| {
            ast.decls.function(r).is_some_and(|f| f.spec.defaulted() == Defaulted::Explicit)
        })
    };
    defaulted(first)
        || ast.member_spec_info(first).is_some_and(|(_, member)| {
            member.kind != super::SpecKind::ExplicitSpecialization
                && defaulted(member.instantiated_from)
        })
}

fn comparison_owner(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let param = ast.lists.iter::<DeclId>(ast.decls.function(d)?.params).next()?;
    let ty = ast.decls.get(param).ty()?;
    let class = match ast.types.canonical_view(ty) {
        TypeView::LValueRef(t) => t,
        _ => ty,
    };
    ast.definition(ast.types.as_record(class)?)
}

impl Checks {
    pub fn uncertain(&mut self, ast: &Ast, d: DeclId) -> bool {
        let first = ast.first(d);
        let decl = ast.decls.get(first);
        let Some(op) = Operation::of(ast, first) else { return false };
        // [dcl.fct.def.default]: an out-of-line default is user-provided.
        // For comparisons this still leaves the synthesized definition
        // dependent on every compared subobject ([class.compare.default]).
        if !decl.has(DeclFlags::IMPLICIT)
            && ast.decls.function(first).is_none_or(|f| f.spec.defaulted() == Defaulted::No)
            && !(matches!(op, Operation::Comparison(_)) && defaulted_comparison(ast, first))
        {
            return false;
        }
        let owner = if matches!(op, Operation::Comparison(_)) {
            // [class.compare.default] fixes the operand type to the compared
            // class or a reference to it. A friend may have an earlier
            // namespace declaration, so its first lexical context need not
            // be the class.
            let Some(owner) = comparison_owner(ast, first) else { return true };
            owner
        } else {
            let Some(owner) = decl.ctx().and_then(|c| ast.definition(c)) else { return false };
            owner
        };
        // A direct variant member already establishes deletion under
        // [class.compare.default]/2. Do not generalize this exception
        // to a comparison that reaches an anonymous nest indirectly.
        if matches!(op, Operation::Comparison(_))
            && ast.decls.function(first).is_some_and(|f| f.spec.is_deleted())
            && ast.decls.record(owner).is_some_and(|r| r.defn.contains(B::HAS_VARIANT_MEMBERS))
        {
            return false;
        }
        let root = (owner, op);
        if let Some(&answer) = self.uncertain.get(&root) {
            return answer;
        }

        // Depth-first postorder without using the call stack. A pending
        // ancestor stays uncertain until *all* its children are proved.
        // Thus a cycle, or an early exit on any child, fails closed for
        // exactly the active path. Unvisited siblings have no cache entry.
        let mut work = vec![Step::Visit(root)];
        while let Some(step) = work.pop() {
            match step {
                Step::Finish(key) => {
                    self.uncertain.insert(key, false);
                }
                Step::Visit(key) => {
                    if let Some(&answer) = self.uncertain.get(&key) {
                        if answer {
                            return true;
                        }
                        continue;
                    }
                    self.uncertain.insert(key, true);
                    work.push(Step::Finish(key));
                    if !inspect(ast, key, &mut work) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

// A named field or base need not itself be trivial. Follow it to find
// anonymous subobjects that could affect this operation. Within an
// anonymous record, additionally prove each leaf operation trivial.
fn inspect(ast: &Ast, (class, op): Key, work: &mut Vec<Step>) -> bool {
    let Some(record) = ast.decls.record(class) else { return false };
    let anonymous = record.defn.contains(B::ANONYMOUS);
    for base in ast.decls.bases(class, &ast.lists) {
        let Some(def) = ast.types.as_record(base.ty).and_then(|r| ast.definition(r)) else {
            return false;
        };
        let Some(r) = ast.decls.record(def) else { return false };
        work.push(Step::Visit((def, op.selected(r.defn, false))));
    }
    for m in ast.members(class) {
        let field = ast.decls.get(m);
        if field.kind() != DeclKind::Field {
            continue;
        }
        let Some(mut ty) = field.ty() else { return false };
        while ast.types.is_array(ty) {
            let Some(t) = ast.types.element(ty) else { return false };
            ty = t;
        }
        if anonymous && (op.sensitive_field(ast, ty) || ast.types.is_dependent(ty)) {
            return false;
        }
        let Some(rec) = ast.types.as_record(ty) else { continue };
        let Some(def) = ast.definition(rec) else { return false };
        let Some(r) = ast.decls.record(def) else { return false };
        if r.defn.contains(B::ANONYMOUS) {
            // [class.compare.default], [class.compare.secondary]. Variant
            // members can delete a comparison. Even a scalar-only anonymous
            // struct can disagree on whether a definition is emitted.
            if matches!(op, Operation::Comparison(_)) {
                return false;
            }
            // Do not rely on a wrapper's own triviality or move selection.
            work.push(Step::Visit((def, op)));
            continue;
        }
        let quals = ast.types.effective_quals(ty);
        let selected = op.selected(r.defn, quals.is_const());
        if anonymous && (quals.is_volatile() || !selected.trivial(ast, def, r.defn)) {
            return false;
        }
        work.push(Step::Visit((def, selected)));
    }
    true
}
