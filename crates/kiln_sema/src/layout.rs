//! Sealed layout query and cache funnel (`R-layout`, spec/ast.md §4.3.3,
//! WP-3994 r7).
//!
//! [`SealedLayoutCache`] encapsulates `Sema::layout_cache` privately to this
//! module so no code elsewhere in `kiln_sema` can read the cache directly.
//! Every layout query (`ensure_layout`, `type_size_align`,
//! `complete_class_align`, `decl_align`, `decl_max_align`,
//! `layout_compatible`, `member_layout_compat`, `record_layout`) flows through
//! this module and folds `(size, alignment, digest of field and base offsets)`
//! into the current reader's 128-bit `layout_digest` on **every call, hit or
//! miss**.

use kiln_abi::Target;
use kiln_ast::exact_map::DeclAnswers;
use kiln_ast::types::{RecordLayout, TypeView};
use kiln_ast::{Ast, DeclId, QualType};
use kiln_snap::{Reader, Schema, Snap, SnapError, Writer};

use crate::Sema;

/// `(sizeof, alignof)` of `ty` in bytes, or `None` for incomplete,
/// function, `void` and dependent types (which `sizeof` rejects before
/// asking).
///
/// Defined inside the sealed layout funnel module and re-exported as
/// `kiln_sema::target::size_align` for external callers; inside `kiln_sema`
/// itself, every semantic layout query MUST flow through
/// [`Sema::query_type_size_align`] / [`Sema::query_type_size_align_ref`]
/// (enforced by `xtask/src/layout_lint.rs`).
pub fn size_align(ast: &Ast, ty: QualType, target: &Target) -> Option<(u64, u64)> {
    if !crate::target::is_complete_object(ast, ty) {
        return None;
    }
    let l = kiln_abi::type_size_align(ast, ty, target);
    Some((l.size, l.align))
}

/// Read-only lookup of an already-computed [`RecordLayout`] for post-run
/// evaluation-session value decoding (`crates/kiln_sema/src/session_value.rs`,
/// outside semantic analysis). Kept inside the sealed layout module so no
/// other file in `kiln_sema` reads `Ast::layouts` directly.
pub(crate) fn cached_record_layout_for_decode(ast: &Ast, def: DeclId) -> Option<&RecordLayout> {
    ast.layouts.get(ast.first(def))
}

/// The alignments that types of a finished unit have as they are written
/// (`crate::outcome`): what code generation asks of
/// [`kiln_abi::layout::Layouter`]. No semantic answer depends on one, so
/// there is no reader to fold it into. Kept inside the sealed layout module
/// so no other file in `kiln_sema` lays out a type.
#[derive(Debug)]
pub(crate) struct WrittenLayouts<'a>(kiln_abi::layout::Layouter<'a>);

impl<'a> WrittenLayouts<'a> {
    pub(crate) fn new(ast: &'a Ast, target: &'a Target) -> Self {
        Self(kiln_abi::layout::Layouter::new(ast, target))
    }

    /// The alignment of `q`.
    pub(crate) fn align(&mut self, q: QualType) -> u64 {
        self.0.type_layout(q).align
    }

    /// The alignment that the typedef-names of `q` ask for, also when the
    /// type has it anyway.
    pub(crate) fn typedef_align(&mut self, q: QualType) -> Option<u64> {
        self.0.typedef_align_attr(q)
    }
}

/// Private wrapper around [`kiln_abi::LayoutCache`] so only this module can
/// access the cached layouts.
///
/// Transparent to [`Snap`]: delegates `SCHEMA_HASH`, `SHAPE_HASH`, `put`,
/// `get`, and `schema` directly to [`kiln_abi::LayoutCache`] so the PCH
/// snapshot schema is unchanged.
#[derive(Debug, Default)]
pub(crate) struct SealedLayoutCache(kiln_abi::LayoutCache);

impl SealedLayoutCache {
    /// Clears all cached layouts (used after BMI alignment fixups).
    pub(crate) fn reset(&mut self) {
        self.0 = kiln_abi::LayoutCache::default();
    }
}

impl Snap for SealedLayoutCache {
    const SCHEMA_HASH: u64 = <kiln_abi::LayoutCache as Snap>::SCHEMA_HASH;
    const SHAPE_HASH: u64 = <kiln_abi::LayoutCache as Snap>::SHAPE_HASH;

    fn put(&self, w: &mut Writer) {
        self.0.put(w);
    }

    fn get(r: &mut Reader<'_>) -> Result<Self, SnapError> {
        Ok(Self(<kiln_abi::LayoutCache as Snap>::get(r)?))
    }

    fn schema(s: &mut Schema) {
        <kiln_abi::LayoutCache as Snap>::schema(s);
    }
}

/// Mixes a complete [`RecordLayout`] (size, alignment, dsize, non-virtual
/// size/align, and every field/base/vbase offset — never any `DeclId`) into
/// `out.layout_digest`.
fn mix_record_layout(out: &mut DeclAnswers, rl: &RecordLayout) {
    out.mix_layout_tag(0x41);
    out.mix_layout_u64(rl.size);
    out.mix_layout_u64(u64::from(rl.align));
    out.mix_layout_u64(u64::from(rl.preferred_align));
    out.mix_layout_u64(rl.data_size);
    out.mix_layout_u64(rl.nv_size);
    out.mix_layout_u64(u64::from(rl.nv_align));
    out.mix_layout_u64(rl.fields.len() as u64);
    for &off in &rl.fields {
        out.mix_layout_u64(off);
    }
    out.mix_layout_u64(rl.bases.len() as u64);
    for &(_, off) in &rl.bases {
        out.mix_layout_u64(off);
    }
    out.mix_layout_u64(rl.vbases.len() as u64);
    for &(_, off) in &rl.vbases {
        out.mix_layout_u64(off);
    }
    match rl.vptr {
        Some(off) => {
            out.mix_layout_tag(1);
            out.mix_layout_u64(off);
        }
        None => out.mix_layout_tag(0),
    }
    match rl.primary_base {
        Some((_, is_virt)) => out.mix_layout_tag(if is_virt { 2 } else { 1 }),
        None => out.mix_layout_tag(0),
    }
}

impl Sema<'_, '_> {
    /// Peels references and arrays ONLY (never pointers) to find a complete
    /// record definition underlying `ty`, if any.
    fn peel_record_for_layout(&self, mut ty: QualType) -> Option<DeclId> {
        for _ in 0..64 {
            ty = self.ast.types.canonical(ty);
            if self.ast.types.is_reference(ty) {
                ty = self.ast.types.pointee(ty)?;
                continue;
            }
            if self.ast.types.is_array(ty) {
                ty = self.ast.types.element(ty)?;
                continue;
            }
            break;
        }
        let r = self.ast.types.as_record(ty)?;
        self.ast.definition(r)
    }

    /// Computes or retrieves the cached [`RecordLayout`] for `record` and
    /// records `(size, align, field/base/vbase offsets)` into the current
    /// reader's `layout_digest` on EVERY call (hit or miss).
    pub(crate) fn query_ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        let def = self.ast.definition(record).unwrap_or(record);
        if self.opaque_enum_uses.is_new(self.ast.first(def))
            && kiln_abi::ensure_layout(&mut self.ast, record, &self.abi).is_some()
        {
            let ty = self.tag_type(def);
            self.note_opaque_enum_use(ty);
        }
        self.query_layout_behind_pointer(record)
    }

    /// [`Self::query_ensure_layout`] for the evaluator's entry of a class
    /// only named behind a pointer: not a use of the alignment of an opaque
    /// enumeration that the class holds (`-Wenum-alignment-changed`).
    pub(crate) fn query_layout_behind_pointer(&mut self, record: DeclId) -> Option<&RecordLayout> {
        let def = self.ast.definition(record).unwrap_or(record);
        let has_layout = kiln_abi::ensure_layout(&mut self.ast, record, &self.abi).is_some();
        if self.ast.decl_extents.is_on() {
            if has_layout {
                let first = self.ast.first(record);
                if let Some(rl) = self.ast.layouts.get(first) {
                    self.record_answer("layout(ensure)", |out| mix_record_layout(out, rl));
                }
            } else {
                self.record_answer("layout(ensure)", |out| out.mix_layout_tag(0x40));
            }
            self.note_attribution_hint(def);
        }
        if has_layout {
            let first = self.ast.first(record);
            self.ast.layouts.get(first)
        } else {
            None
        }
    }

    /// Records an enum fact used by an object layout. Arrays and atomics
    /// read the representation of their element or value type; references
    /// and pointers have their own layout.
    fn note_enum_layout_read(&mut self, mut ty: QualType) {
        if self.no_extent_bits() {
            return;
        }
        loop {
            match self.ast.types.canonical_view(ty) {
                TypeView::Enum(_) => {
                    self.note_enum_fact_read(ty);
                    return;
                }
                TypeView::ConstantArray(a) => ty = a.elem,
                TypeView::IncompleteArray(elem)
                | TypeView::VariableArray { elem, .. }
                | TypeView::Atomic(elem)
                | TypeView::Complex(elem)
                | TypeView::Vector { elem, .. } => ty = elem,
                TypeView::QualifiedArray { base, .. } => ty = QualType::unqual(base),
                TypeView::ExtQual { base, .. } => ty = base,
                _ => return,
            }
        }
    }

    /// Computes `(sizeof, alignof)` of `ty` in bytes (mutating `Ast::layouts`
    /// if `ty` names a complete record) and records the answer into the
    /// current reader's `layout_digest` on EVERY call (hit or miss).
    /// A successful enum layout read also accounts for its representation
    /// in the current written-reference key or declaration extent.
    pub(crate) fn query_type_size_align(&mut self, ty: QualType) -> Option<(u64, u64)> {
        self.query_size_align(ty, true)
    }

    /// Maintains the layout cache and digest during a sizeof/alignof operand
    /// check. Validity alone does not observe the representation of a complete enum.
    pub(crate) fn record_trait_operand_layout(&mut self, ty: QualType) {
        self.query_size_align(ty, false);
    }

    fn query_size_align(&mut self, ty: QualType, reads_enum_layout: bool) -> Option<(u64, u64)> {
        let res = size_align(&self.ast, ty, &self.abi);
        if reads_enum_layout && res.is_some() {
            self.note_enum_layout_read(ty);
        }
        if self.ast.decl_extents.is_on() {
            let rec_def = self.peel_record_for_layout(ty);
            if let Some(def) = rec_def {
                let _ = kiln_abi::ensure_layout(&mut self.ast, def, &self.abi);
            }
            self.record_answer("layout(size_align)", |out| {
                match res {
                    Some((size, align)) => {
                        out.mix_layout_tag(0x43);
                        out.mix_layout_u64(size);
                        out.mix_layout_u64(align);
                    }
                    None => out.mix_layout_tag(0x42),
                }
                if let Some(def) = rec_def
                    && let Some(rl) = self.ast.layouts.get(self.ast.first(def))
                {
                    mix_record_layout(out, rl);
                }
            });
            if let Some(def) = rec_def {
                self.note_attribution_hint(def);
            }
        }
        res
    }

    /// The alignment of `ty`, an array of unknown or variable bound, of any
    /// depth, over a type that has one: the element type's, or that of a
    /// typedef with `aligned` in `ty`'s sugar
    /// (`typedef int V[] __attribute__((aligned(32)));`).
    /// [`Self::query_type_size_align`] answers `None` for it, as it has no
    /// size. Records the element's layout and the answer.
    pub(crate) fn query_unbounded_array_align(&mut self, ty: QualType) -> Option<u64> {
        let elem = match self.ast.types.canonical_view(ty) {
            TypeView::IncompleteArray(elem) | TypeView::VariableArray { elem, .. } => elem,
            TypeView::ConstantArray(a) => a.elem,
            _ => return None,
        };
        if self.query_type_size_align(elem).is_none() {
            // `T[][n]`, `T[2][n]`: the element has a variable bound itself.
            self.query_unbounded_array_align(elem)?;
        }
        let align = kiln_abi::type_size_align(&self.ast, ty, &self.abi).align;
        self.record_answer("layout(array_align)", |out| {
            out.mix_layout_tag(0x43);
            out.mix_layout_u64(0);
            out.mix_layout_u64(align);
        });
        Some(align)
    }

    /// The alignment of enumeration `ty` as its declarations give it now, for
    /// `-Wenum-alignment-changed` alone. Not a layout query: nothing but the
    /// warning depends on the answer, so no reader records it.
    pub(crate) fn enum_align_for_warning(&self, ty: QualType) -> u64 {
        kiln_abi::type_size_align(&self.ast, ty, &self.abi).align
    }

    /// Immutable-receiver counterpart of [`Self::query_type_size_align`] for
    /// `&self` callers: records the exact same `(size, align)` + record layout
    /// digest into the current reader's `layout_digest` on EVERY call.
    /// Use the mutable query for a semantic enum layout read that can
    /// affect a written-reference key.
    pub(crate) fn query_type_size_align_ref(&self, ty: QualType) -> Option<(u64, u64)> {
        let res = size_align(&self.ast, ty, &self.abi);
        if self.ast.decl_extents.is_on() {
            let rec_def = self.peel_record_for_layout(ty);
            let computed = rec_def.and_then(|def| {
                if self.ast.layouts.get(self.ast.first(def)).is_some() {
                    None
                } else {
                    Some(kiln_abi::record_layout(&self.ast, def, &self.abi))
                }
            });
            self.record_answer("layout(size_align_ref)", |out| {
                match res {
                    Some((size, align)) => {
                        out.mix_layout_tag(0x43);
                        out.mix_layout_u64(size);
                        out.mix_layout_u64(align);
                    }
                    None => out.mix_layout_tag(0x42),
                }
                if let Some(def) = rec_def {
                    if let Some(rl) = self.ast.layouts.get(self.ast.first(def)) {
                        mix_record_layout(out, rl);
                    } else if let Some(ref rl) = computed {
                        mix_record_layout(out, rl);
                    }
                }
            });
            if let Some(def) = rec_def {
                self.note_attribution_hint(def);
            }
        }
        res
    }

    /// `alignof` of class type `ty` through the sealed per-Sema
    /// [`SealedLayoutCache`]: records the class's `(size, align, offsets)`
    /// into `layout_digest` on EVERY call (hit or miss).
    pub(crate) fn query_complete_class_align(&mut self, ty: QualType) -> u64 {
        let cache = std::mem::take(&mut self.layout_cache.0);
        let mut lay = kiln_abi::Layouter::with_cache(&self.ast, &self.abi, cache);
        let tl = lay.type_layout(ty);
        let rec_def = self.ast.types.as_record(ty).and_then(|r| self.ast.definition(r));
        let rl = if self.ast.decl_extents.is_on() {
            rec_def.map(|def| lay.record(def).clone())
        } else {
            None
        };
        self.layout_cache.0 = lay.into_complete_cache();
        if self.ast.decl_extents.is_on() {
            self.record_answer("layout(complete_class_align)", |out| {
                out.mix_layout_tag(0x44);
                out.mix_layout_u64(tl.size);
                out.mix_layout_u64(tl.align);
                if let Some(ref rl) = rl {
                    mix_record_layout(out, rl);
                }
            });
            if let Some(def) = rec_def {
                self.note_attribution_hint(def);
            }
        }
        tl.align
    }

    /// Computes a [`RecordLayout`] directly without mutating `Ast::layouts`
    /// and records its full layout digest on EVERY call.
    pub(crate) fn query_record_layout_direct(&self, def: DeclId) -> RecordLayout {
        let first = self.ast.first(def);
        let rl = self
            .ast
            .layouts
            .get(first)
            .cloned()
            .unwrap_or_else(|| kiln_abi::record_layout(&self.ast, def, &self.abi));
        if self.ast.decl_extents.is_on() {
            self.record_answer("layout(record_direct)", |out| mix_record_layout(out, &rl));
            self.note_attribution_hint(def);
        }
        rl
    }

    /// `kiln_abi::layout::decl_align` funnelled through `R-layout`.
    pub(crate) fn query_decl_align(&self, d: DeclId, for_alignof: bool) -> u64 {
        let align = kiln_abi::layout::decl_align(&self.ast, d, &self.abi, for_alignof);
        if self.ast.decl_extents.is_on() {
            self.record_answer("layout(decl_align)", |out| {
                out.mix_layout_tag(if for_alignof { 0x46 } else { 0x45 });
                out.mix_layout_u64(align);
            });
            self.note_attribution_hint(d);
        }
        align
    }

    /// `kiln_abi::layout::decl_max_align` funnelled through `R-layout`.
    pub(crate) fn query_decl_max_align(&self, d: DeclId) -> u64 {
        let align = kiln_abi::layout::decl_max_align(&self.ast, d, &self.abi);
        if self.ast.decl_extents.is_on() {
            self.record_answer("layout(decl_max_align)", |out| {
                out.mix_layout_tag(0x47);
                out.mix_layout_u64(align);
            });
            self.note_attribution_hint(d);
        }
        align
    }

    /// `kiln_abi::layout::compat::layout_compatible` funnelled through
    /// `R-layout`.
    pub(crate) fn query_layout_compatible(&mut self, a: QualType, b: QualType) -> bool {
        let ok = kiln_abi::layout::compat::layout_compatible(&self.ast, &self.abi, a, b);
        if self.ast.decl_extents.is_on() {
            self.record_answer("layout(compat)", |out| {
                out.mix_layout_tag(if ok { 0x49 } else { 0x48 });
            });
            if let Some(d) = self.peel_record_for_layout(a) {
                self.note_attribution_hint(d);
            }
            if let Some(d) = self.peel_record_for_layout(b) {
                self.note_attribution_hint(d);
            }
        }
        ok
    }

    /// `corresponding_member` / `pointer_interconvertible_member` funnelled
    /// through `R-layout`.
    pub(crate) fn query_member_layout_compat(
        &self,
        s1: QualType,
        s2: QualType,
        m1: DeclId,
        m2: Option<DeclId>,
    ) -> bool {
        let ok = match m2 {
            Some(m2) => {
                kiln_abi::layout::compat::corresponding_member(&self.ast, &self.abi, s1, s2, m1, m2)
            }
            None => kiln_abi::layout::compat::pointer_interconvertible_member(
                &self.ast, &self.abi, s1, m1,
            ),
        };
        if self.ast.decl_extents.is_on() {
            self.record_answer("layout(member_compat)", |out| {
                out.mix_layout_tag(if ok { 0x4b } else { 0x4a });
            });
            if let Some(d) = self.peel_record_for_layout(s1) {
                self.note_attribution_hint(d);
            }
            if let Some(d) = self.peel_record_for_layout(s2) {
                self.note_attribution_hint(d);
            }
        }
        ok
    }

    /// Records a folded `__builtin_offsetof` result into `layout_digest`.
    pub(crate) fn record_offsetof_answer(&self, ty: QualType, total: Option<u64>) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        self.record_answer("layout(offsetof)", |out| match total {
            Some(v) => {
                out.mix_layout_tag(0x4d);
                out.mix_layout_u64(v);
            }
            None => out.mix_layout_tag(0x4c),
        });
        if let Some(def) = self.peel_record_for_layout(ty) {
            self.note_attribution_hint(def);
        }
    }

    /// Records a type-trait / array-trait / expression-trait answer into
    /// `layout_digest` (R-layout single trait funnel).
    pub(crate) fn record_trait_answer(&self, tag: u16, value: Option<u64>, args: &[QualType]) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        // A digest of the answer, not a read (spec/ast.md §18.14.11 audit).
        let _quiet = kiln_ast::ast::audit_quiet();
        self.record_answer("layout(trait)", |out| {
            out.mix_layout_tag(0x50);
            out.mix_layout_u64(u64::from(tag));
            match value {
                Some(v) => {
                    out.mix_layout_tag(1);
                    out.mix_layout_u64(v);
                }
                None => out.mix_layout_tag(0),
            }
        });
        for &q in args {
            if let Some(def) = self.peel_record_for_layout(q) {
                self.note_attribution_hint(def);
            }
        }
    }
}
