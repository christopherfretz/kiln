//! Target queries used by `sizeof`/`alignof`, bit-field checks and the
//! constant folder (spec/sema.md §9). Layout is `kiln_abi`'s Itanium
//! implementation (spec/abi.md); this module only picks the target.

pub use kiln_abi::{Arch, Target};
use kiln_ast::types::{TargetTypes, TypeView};
use kiln_ast::{Ast, QualType};

/// The M2 default target triple (docs/ARCHITECTURE.md).
pub const DEFAULT_TRIPLE: &str = "aarch64-unknown-linux-gnu";

/// The M2 default target, aarch64-unknown-linux-gnu.
pub fn default_target() -> Target {
    Target::for_arch(Arch::AArch64)
}

/// The `kiln_abi` target whose builtin table `ast` was built with (for
/// callers that hold only an [`Ast`]): the two supported targets differ
/// in their `long double` format.
pub fn target_of(ast: &Ast) -> Target {
    target_for_types(ast.types.target())
}

/// The `kiln_abi` target with builtin table `types` (the two supported
/// targets differ in their `long double` format); its builtin table is
/// `types` itself.
pub fn target_for_types(types: &TargetTypes) -> Target {
    Target::for_types(types)
}

pub use crate::layout::size_align;

/// True if `ty` is a complete object type (its size is known).
pub fn is_complete_object(ast: &Ast, ty: QualType) -> bool {
    is_complete_view(ast, ast.types.canonical_view(ty))
}

/// [`is_complete_object`] of the type with canonical view `view`.
pub(crate) fn is_complete_view(ast: &Ast, view: TypeView) -> bool {
    let t = &ast.types;
    match view {
        TypeView::Builtin(b) => b.is_sizeless() || t.target().builtin_size_align(b).0 != 0,
        TypeView::LValueRef(r) | TypeView::RValueRef(r) => is_complete_object(ast, r),
        TypeView::ConstantArray(a) => is_complete_object(ast, a.elem),
        TypeView::Enum(d) => {
            let def = ast.definition(d).unwrap_or(d);
            ast.decls.enumeration(def).is_some_and(|e| e.int_type.is_some())
        }
        TypeView::Record(d) => ast.definition(d).is_some(),
        TypeView::QualifiedArray { base, .. } => is_complete_object(ast, QualType::unqual(base)),
        // Its size is its value type's.
        TypeView::Atomic(v) => is_complete_object(ast, v),
        TypeView::Pointer(_)
        | TypeView::MemberPointer { .. }
        | TypeView::BitInt { .. }
        | TypeView::Complex(_)
        | TypeView::Vector { .. } => true,
        _ => false,
    }
}
