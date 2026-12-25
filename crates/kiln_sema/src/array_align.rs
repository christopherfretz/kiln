//! An array whose element size is not a multiple of the element's
//! alignment ([dcl.array]/1 with [basic.align]/1, [expr.sizeof]/2: the
//! elements of an array are contiguous, so each must be aligned; clang
//! `BuildArrayType`'s `err_array_element_alignment`; spec/sema.md
//! "Arrays of over-aligned elements"; WP-1595).
//!
//! Every complete type's size is a multiple of its alignment except a
//! typedef (or alias) whose `__attribute__((aligned(N)))` raises the
//! alignment above the size: `typedef int I __attribute__((aligned(16)));`
//! is 4 bytes aligned to 16, and an enumeration with the attribute
//! (`enum __attribute__((aligned(8))) E : char` is 1 byte aligned to 8,
//! in clang and GCC; WP-1604). So the check runs only when the element
//! type is sugar (one bit) with a typedef carrying attributes
//! (`DeclFlags::HAS_ATTRS`) on its desugaring chain, or an enumeration
//! whose declaration carries attributes; any other canonical element type
//! costs a flag test. A template argument is canonical, so `T[2]`
//! with `T = I` is never checked (as in clang and GCC).

use kiln_ast::QualType;
use kiln_ast::decl::EnumData;
use kiln_ast::types::TypeView;
use kiln_diag::DiagId;
use kiln_source::Loc;

use crate::Sema;

impl Sema<'_, '_> {
    /// Reports `size of array element ... isn't a multiple of its
    /// alignment` at `loc` (the `[` of the bound) when an array of `elem`
    /// would place its elements off their alignment. Returns whether it
    /// did: the array type is then not formed (clang's `BuildArrayType`
    /// returns no type).
    pub(crate) fn check_array_element_alignment(&mut self, elem: QualType, loc: Loc) -> bool {
        let Some((size, align)) = self.array_element_layout(elem) else { return false };
        if align <= 1 || size % align == 0 {
            return false;
        }
        let msg = self
            .diag(DiagId::sema_array_element_alignment, loc)
            .arg(self.ty_arg(elem))
            .arg(size.to_string())
            .arg(align.to_string());
        self.emit(msg);
        true
    }

    /// The size and alignment [`Self::check_array_element_alignment`]
    /// compares; `None` if it makes no check of `elem` now.
    fn array_element_layout(&self, elem: QualType) -> Option<(u64, u64)> {
        let sugar = !self.ast.types.is_canonical(elem.ty()) && self.has_attributed_typedef(elem);
        if !sugar && !self.is_attributed_enum(elem) {
            return None;
        }
        if self.is_dependent_type(elem) || !self.is_complete(elem) {
            return None;
        }
        self.query_type_size_align_ref(elem)
    }

    /// Whether the check was already made for the element type `pattern` of
    /// an array in a template, where the array is written; an instantiation
    /// then does not make it again. The answer of a second check can differ:
    /// the definition of an enumeration may raise its alignment after the
    /// template (`enum E : char;`, `E[N]`, then `enum
    /// __attribute__((aligned(8))) E : char { X };`; WP-6345).
    ///
    /// Only an enumeration with a fixed underlying type changes its answer,
    /// and it is complete from its first declaration on ([dcl.enum]/3), so
    /// the check was made. It was not for a type without a layout: a
    /// dependent one, or a typedef of dependent alignment. A class may have
    /// been incomplete there (`typedef S AS __attribute__((aligned(16)));`
    /// of a class declared, or of a specialization not instantiated yet), so
    /// it is checked again; if it was complete, the answer is the same.
    pub(crate) fn array_element_was_checked(&self, pattern: QualType) -> bool {
        let mut elem = pattern;
        let fixed = loop {
            match self.ast.types.canonical_view(elem) {
                TypeView::ConstantArray(a) => elem = a.elem,
                TypeView::Enum(d) => {
                    let first = self.ast.first(d);
                    break self.ast.decls.enumeration(first).is_some_and(EnumData::is_fixed);
                }
                _ => break false,
            }
        };
        fixed && self.array_element_layout(pattern).is_some()
    }

    /// Whether `q` is an enumeration with attributes on a declaration
    /// (an `aligned` one raises its alignment above its size).
    fn is_attributed_enum(&self, q: QualType) -> bool {
        let TypeView::Enum(d) = self.ast.types.canonical_view(q) else { return false };
        self.ast.enum_has_attrs(d)
    }

    /// Whether the layout sugar of `q` names a typedef or alias that
    /// carries attributes (`Ast::layout_attributed_typedef`, the rule
    /// layout and the Oven share).
    fn has_attributed_typedef(&self, q: QualType) -> bool {
        self.ast.layout_attributed_typedef(q)
    }
}
