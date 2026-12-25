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

use kiln_ast::decl::EnumData;
use kiln_ast::types::TypeView;
use kiln_ast::{DeclId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;

/// The enumerations of which an instantiation formed an array that is
/// accepted only because its element was checked where the array is written
/// ([`Sema::array_element_was_checked`]): their definition raised the
/// alignment above the size later. The array itself has the size of its
/// elements, as in clang and GCC, but the layout of a class counts with the
/// alignment of the definition (`struct { E a[3]; }` would have 8 bytes, not
/// 3). So a class member, a lambda's copy of a variable and an argument of a
/// class template of such an array type are errors
/// ([`Sema::check_cured_array`]): an error is better than a wrong size.
///
/// The mark is on the enumeration, not on the array type: another bound, or
/// an array completed from `E a[]`, has the same wrong layout.
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub(crate) struct ArrayCures {
    /// The marked enumerations (their first declarations).
    pub(crate) enums: FxHashSet<DeclId>,
    /// Those an imported module marked: its image names them.
    pub(crate) imported: FxHashSet<DeclId>,
    /// The enumerations a function template specialization marks at its first
    /// use: its signature was substituted in a SFINAE context, and it may not
    /// be chosen.
    pub(crate) specs: FxHashMap<DeclId, Vec<DeclId>>,
    /// How many marks a SFINAE context held so far: a substitution that made
    /// one is not cached, so that the next one makes it too.
    pub(crate) trapped: u32,
}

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

    /// Whether to accept an array of `elem` without a check because the check
    /// was made where the array is written (`checked`,
    /// [`Self::array_element_was_checked`]). If it would fail now, the
    /// enumeration is marked ([`ArrayCures`]).
    pub(crate) fn array_element_check_done(&mut self, checked: bool, elem: QualType) -> bool {
        if checked
            && let TypeView::Enum(d) = self.ast.types.canonical_view(elem)
            && self.array_element_layout(elem).is_some_and(|(size, align)| size % align.max(1) != 0)
        {
            self.note_array_cure(self.ast.first(d));
        }
        checked
    }

    /// Marks enumeration `d` ([`ArrayCures`]): in the innermost SFINAE
    /// context, which drops the mark at its end (a failed substitution leaves
    /// no trace, [temp.deduct.general]/8), or else for good.
    fn note_array_cure(&mut self, d: DeclId) {
        if self.sfinae_traps()
            && let Some(st) = self.inst.sfinae.borrow_mut().last_mut()
        {
            if !st.cures.contains(&d) {
                st.cures.push(d);
            }
            self.templ.array_cures.trapped += 1;
            return;
        }
        let _ = self.templ.array_cures.enums.insert(d);
    }

    /// The marks the innermost SFINAE context holds after the first `from`.
    pub(crate) fn sfinae_array_cures(&self, from: usize) -> Vec<DeclId> {
        let st = self.inst.sfinae.borrow();
        st.last().and_then(|s| s.cures.get(from..)).map(<[_]>::to_vec).unwrap_or_default()
    }

    /// The number of marks the innermost SFINAE context holds.
    pub(crate) fn sfinae_array_cure_count(&self) -> usize {
        self.inst.sfinae.borrow().last().map_or(0, |s| s.cures.len())
    }

    /// Keeps the marks `cures` that forming function template specialization
    /// `spec` made, for its first use.
    pub(crate) fn keep_spec_array_cures(&mut self, spec: DeclId, cures: Vec<DeclId>) {
        if cures.is_empty() {
            return;
        }
        let kept = self.templ.array_cures.specs.entry(spec).or_default();
        for d in cures {
            if !kept.contains(&d) {
                kept.push(d);
            }
        }
    }

    /// Makes the marks kept with specialization `spec`, which is used now.
    /// They stay with it: a use in a SFINAE context may be dropped.
    pub(crate) fn use_spec_array_cures(&mut self, spec: DeclId) {
        if self.templ.array_cures.specs.is_empty() {
            return;
        }
        let Some(kept) = self.templ.array_cures.specs.get(&spec) else { return };
        for d in kept.clone() {
            self.note_array_cure(d);
        }
    }

    /// Reports at `loc` the type `ty` of a class member, of a lambda's copy of
    /// a variable or of an argument of a class template, if it is an array of
    /// a marked enumeration ([`ArrayCures`]). Returns whether it did.
    pub(crate) fn check_cured_array(&mut self, ty: QualType, loc: Loc) -> bool {
        if self.templ.array_cures.enums.is_empty() && self.templ.array_cures.trapped == 0 {
            return false;
        }
        let types = &self.ast.types;
        let mut elem = ty;
        while let TypeView::ConstantArray(a) = types.canonical_view(elem) {
            elem = a.elem;
        }
        let TypeView::Enum(d) = types.canonical_view(elem) else { return false };
        let d = self.ast.first(d);
        if elem == ty
            || !(self.templ.array_cures.enums.contains(&d)
                || self.inst.sfinae.borrow().iter().any(|s| s.cures.contains(&d)))
        {
            return false;
        }
        // The alignment of the type itself: a typedef may lower it.
        let (Some((size, _)), Some((_, align))) =
            (self.query_type_size_align_ref(elem), self.query_type_size_align_ref(ty))
        else {
            return false;
        };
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
