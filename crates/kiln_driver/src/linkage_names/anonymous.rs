//! Provider evidence for defaulted special members, independent of Sema's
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

type Key = (DeclId, Operation);

#[derive(Default)]
pub(super) struct Checks {
    uncertain: FxHashMap<Key, bool>,
}

enum Step {
    Visit(Key),
    Finish(Key),
}

impl Checks {
    pub fn uncertain(&mut self, ast: &Ast, d: DeclId) -> bool {
        // [dcl.fct.def.default]: defaulting on the first declaration is
        // not user-provided. An out-of-line default after a declaration is.
        let first = ast.first(d);
        let decl = ast.decls.get(first);
        if !decl.has(DeclFlags::IMPLICIT)
            && ast.decls.function(first).is_none_or(|f| f.spec.defaulted() == Defaulted::No)
        {
            return false;
        }
        let Some(op) = Operation::of(ast, first) else { return false };
        let Some(owner) = decl.ctx().and_then(|c| ast.definition(c)) else { return false };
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
