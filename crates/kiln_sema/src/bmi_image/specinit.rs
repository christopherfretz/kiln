//! In-class initializers of static data members of class template
//! patterns as expression sections (spec/modules.md §11.11, "Forms
//! carried by WP-1344").
//!
//! The importer instantiates a specialization the unit completed while
//! it builds the records ([`super::spec`]). An instantiation made then
//! may need the value of a static data member of another specialization
//! (`template <class T, bool = (A<T>::n > 2)> struct B;` named in a
//! member of the completed class): its pattern's in-class initializer
//! has to be there, so it is carried as an expression section
//! ([`super::exprs`]) built with the member's record, as the parser sets
//! it, rather than in the image's bodies. An initializer a section
//! cannot hold stays in the bodies.

use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, Defaulted};
use kiln_ast::dump::{Late, reaches_late};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::TypeView;
use kiln_ast::{Ast, DeclId, ExprId, QualType};
use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

use super::{Image, Payload, QRef, Res, W, Writer, bad, body};
use crate::Sema;

/// The `Var` record `spec` bit of an initializer that is an expression
/// section (the `VarSpec` bits stop at bit 15).
pub(super) const INIT_SECT: u32 = 1 << 31;

/// WP-5041: the refusal of a unit that instantiated a static data member
/// whose pattern's initializer is in the image's bodies, where the
/// importer would instantiate it while it builds the image.
pub(super) const SPEC_STATIC_INIT: &str = "a specialization of a class template with an instantiated static data member initializer the image carries in its bodies";

/// WP-5804: the refusal of a unit that instantiated a variable whose verdict
/// the importer, which instantiates it again, could decide differently.
const LATE_SPEC: &str =
    "an instantiated variable whose initializer reaches something defined after it or not at all";

/// WP-5804: the refusal of a `_Complex` or vector constant, whose value the
/// image does not hold, where the importer's evaluation could give another.
pub(super) const LATE_COMPLEX: &str = "a complex or vector constant whose initializer reaches something defined after it or not at all";

/// Nodes visited to find what [`MayChange`] asks for; more count as found.
const LATE_BUDGET: u32 = 10_000;

/// Finds an entity that an evaluation of the initializer of variable `at` made
/// later sees and the one at its declaration did not: one that was defined
/// after the variable, or has no definition and may get one in the importer.
struct MayChange<'a> {
    ast: &'a Ast,
    at: DeclId,
}

impl Late for MayChange<'_> {
    fn loc(&mut self, _: Loc) -> bool {
        false
    }

    fn decl(&mut self, x: DeclId) -> bool {
        let ast = self.ast;
        let first = ast.first(x);
        if x > self.at && first < self.at {
            return true;
        }
        // An instantiation is defined where it was declared, whenever that
        // happens: its pattern's definition has the place in the text.
        let pattern = kiln_ast::odr_uses::pattern_end(ast, first);
        if let Some(f) = ast.decls.function(x) {
            return f.spec.constexpr_kind() != ConstexprKind::None
                && f.spec.defaulted() == Defaulted::No
                && ast.definition(pattern).is_none_or(|p| pattern != first && p > self.at);
        }
        // The value of another variable is never constant.
        ast.decls.var(x).is_some()
            && ast.decls.get(x).ty().is_some_and(|t| {
                ast.types.is_reference(t) || ast.types.effective_quals(t).is_const()
            })
            && !ast.redecls_of(pattern).any(|r| {
                (pattern == first || r < self.at)
                    && ast.decls.var(r).is_some_and(|v| v.init.is_some())
            })
    }
}

impl Writer<'_, '_, '_> {
    /// Whether variable `d` has `_Complex` or vector type.
    pub(super) fn complex_or_vector(&self, d: DeclId) -> bool {
        let ast = &self.s.ast;
        ast.decls.get(d).ty().is_some_and(|t| {
            matches!(ast.types.canonical_view(t), TypeView::Complex(_) | TypeView::Vector { .. })
        })
    }

    /// Whether an evaluation of variable `d`'s initializer in an importer can
    /// give another verdict or value than the one at its declaration
    /// (spec/ast.md §25.5). In doubt true.
    pub(super) fn verdict_can_change(&self, d: DeclId) -> bool {
        let ast = &self.s.ast;
        ast.redecls_of(d)
            .find_map(|r| ast.decls.var(r).and_then(|v| v.init).map(|e| (r, e)))
            .is_some_and(|(at, e)| {
                reaches_late(ast, at, e, LATE_BUDGET, &mut MayChange { ast, at })
            })
    }

    /// WP-5804: refuses the unit when it instantiated a variable template or
    /// a static data member of a class template that the image carries, and
    /// the verdict on the instantiation could be another in the importer,
    /// which instantiates it again and sees what this unit defined since.
    pub(super) fn spec_verdicts(&mut self) -> W<()> {
        let ast = &self.s.ast;
        let mut hits = Vec::new();
        for d in ast.decls.ids() {
            if ast.decls.var(d).is_some()
                && ast.first(d) == d
                && let Some((_, i)) = ast.spec_info(d)
                && i.kind == SpecKind::ImplicitInstantiation
                && let Some(&rec) =
                    self.recs.get(&i.template).or_else(|| self.recs.get(&ast.first(i.template)))
                && self.verdict_can_change(d)
            {
                hits.push(rec);
            }
        }
        for (_, p, m) in ast.templates.member_insts() {
            if ast.decls.var(m).is_some()
                && let Some(&rec) = self.recs.get(&p).or_else(|| self.recs.get(&ast.first(p)))
                && self.verdict_can_change(m)
            {
                hits.push(rec);
            }
        }
        hits.sort_unstable();
        hits.dedup();
        for rec in hits {
            self.miss(rec, LATE_SPEC)?;
        }
        Ok(())
    }

    /// Whether `d` is a static data member of a carried class template
    /// pattern (a partial specialization's, or a class nested in one),
    /// not a variable template.
    pub(super) fn pattern_static_member(&self, d: DeclId) -> bool {
        let ast = &self.s.ast;
        ast.decls.get(d).ctx().is_some_and(|c| ast.decls.record(c).is_some())
            && self.dep_member(d)
            && !self.pattern_of(d, DeclKind::VarTemplate)
    }

    /// The expression section of initializer `e` of static data member
    /// `d` of a carried class template pattern; `None` for any other
    /// variable or an initializer a section cannot hold.
    pub(super) fn static_init_section(&mut self, d: DeclId, e: ExprId) -> Option<u32> {
        let ast = &self.s.ast;
        let member = ast.decls.get(d).ctx().is_some_and(|c| ast.decls.record(c).is_some());
        if !member || !self.dep_member(d) {
            return None;
        }
        self.texpr(e).ok()
    }

    /// WP-5041: refuses the unit when it instantiated a static data
    /// member whose pattern's initializer the image carries in its bodies
    /// (noted by `var_payload`) and the importer would have to
    /// instantiate that initializer while it builds the image, before the
    /// bodies are in or before it appends the unit's written references
    /// (spec/modules.md §11.11): the member's type is a placeholder (it
    /// cannot be declared without its initializer), or it may be usable
    /// in constant expressions and the unit instantiated its initializer
    /// or named it. Keyed on the instantiated members, so a
    /// specialization completed without a record of its own (a base, a
    /// nested class) counts too. Called once every record exists.
    pub(super) fn spec_static_inits(&mut self) -> W<()> {
        if self.pending_static_inits.is_empty() {
            return Ok(());
        }
        let s = self.s;
        let ast = &s.ast;
        let noted: FxHashMap<DeclId, u32> = std::mem::take(&mut self.pending_static_inits)
            .into_iter()
            .filter(|(d, rec)| self.recs.get(d) == Some(rec))
            .map(|(d, rec)| (ast.first(d), rec))
            .collect();
        if noted.is_empty() {
            return Ok(());
        }
        let mut hits: Vec<u32> = ast
            .templates
            .member_insts()
            .filter_map(|(_, p, m)| {
                let &rec = noted.get(&ast.first(p))?;
                let ty = ast.decls.get(p).ty()?;
                let placeholder = s.contains_placeholder(ty) || s.is_ctad_placeholder(ty);
                let n = ast.decls.get(m);
                let named = n.has(DeclFlags::USED) || n.has(DeclFlags::REFERENCED);
                let constant = ast
                    .decls
                    .var(m)
                    .is_some_and(|v| s.might_be_constant_var(m) && (v.init.is_some() || named));
                (placeholder || constant).then_some(rec)
            })
            .collect();
        hits.sort_unstable();
        hits.dedup();
        for rec in hits {
            self.miss(rec, SPEC_STATIC_INIT)?;
        }
        Ok(())
    }
}

/// Checks the section initializer of `Var` record `i` (`payload`): a
/// section whose records and types are all before the record.
pub(super) fn validate_init_section(
    img: &Image,
    i: usize,
    payload: &Payload,
    qref_at: &dyn Fn(QRef, usize) -> bool,
) -> Res<()> {
    let Payload::Var { spec, init, .. } = payload else { return Ok(()) };
    if spec & INIT_SECT == 0 {
        return Ok(());
    }
    let Some(b) = img.texprs.get(*init as usize) else {
        return bad("bad variable initializer");
    };
    if body::section_decl_bound(b) > i {
        return bad("bad variable initializer");
    }
    body::validate_section(img, b, 0, &|q| qref_at(q, i), true)
}

/// The importer's side.
impl Sema<'_, '_> {
    /// Gives variable `v` the initializer of section `i`, now.
    pub(super) fn image_init_section(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        v: DeclId,
        i: u32,
    ) {
        if let Some(e) = self.image_record_section(img, tys, ids, i) {
            let _ = self.builder().set_var_init(v, e);
        }
    }

    /// Builds section `i` while the records are built: the types it
    /// names first, in order, as a section cannot be built while another
    /// is (a type's own sections are built before the type).
    pub(super) fn image_record_section(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        i: u32,
    ) -> Option<ExprId> {
        let hi = std::cell::Cell::new(0u32);
        if let Some(b) = img.texprs.get(i as usize) {
            let _ = body::validate_section(
                img,
                b,
                0,
                &|q| {
                    hi.set(hi.get().max(q.ty));
                    true
                },
                true,
            );
        }
        if hi.get() > 0 {
            let _ = self.image_ty(img, tys, ids, QRef { ty: hi.get(), quals: 0 });
        }
        self.image_texpr_build(img, tys, ids, i)
    }
}
