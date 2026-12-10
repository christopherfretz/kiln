//! Variable template specializations in the declaration image (WP-1352,
//! spec/modules.md §11.11 "Forms carried by WP-1352").
//!
//! An implicit specialization of a carried variable template (`e_v<double>`
//! in `inline constexpr double e = e_v<double>;`) is a specialization
//! reference record, as a function's or a class's: template kind 3 and
//! the converted arguments, never complete. The importer declares it
//! while it reads the records (its type substituted, as a use in source
//! does); the initializer comes with the bodies, so it is instantiated
//! afterwards, where `image_mark_specs` notes the reference the unit
//! made (a constant one at once, as replay's use did).
//!
//! Implicit function template specializations are written in declaration
//! order too, and so is an explicit instantiation declaration of one
//! (`extern template ostream& __ostream_insert(...)`): a reference record
//! listed in the `fexpl` section, whose kind the importer sets once it has
//! made the specialization, as `act_on_explicit_function_inst` does.

use kiln_ast::decl::{DeclKind, TemplLinkKind, VarPlaceholder};
use kiln_ast::templates::{MemberSpecInfo, SpecInfo, SpecKind};
use kiln_ast::types::TemplateArg;
use kiln_ast::{DeclId, QualType};
use kiln_source::Loc;

use super::{Image, NONE, Payload, Rd, Res, W, Wr, Writer, bad};
use crate::Sema;

/// The refusal of a variable template specialization the image cannot
/// name.
pub(super) const VAR_SPEC: &str = "a variable template specialization";

/// The refusal of a variable template specialization whose type is
/// deduced from its initializer, deduced already or not (WP-5051).
pub(super) const VAR_SPEC_PLACEHOLDER: &str =
    "a variable template specialization of a placeholder type";

/// The refusal of a variable template specialization whose type is a
/// deduced class type ([dcl.type.class.deduct]; WP-5051).
pub(super) const VAR_SPEC_CTAD: &str = "a variable template specialization of a deduced class type";

/// The refusal of an explicit instantiation definition of a function
/// template specialization (its definition is instantiated, and listed,
/// at the directive).
const FN_EXPL_DEF: &str = "a template specialization: an explicit instantiation definition";

/// The specialization reference records that are explicit instantiation
/// declarations, ascending.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct FnExplDecls {
    pub(super) recs: Vec<u32>,
}

impl FnExplDecls {
    pub(super) fn truncate(&mut self, n: u32) {
        self.recs.retain(|&r| r < n);
    }

    pub(super) fn contains(&self, r: u32) -> bool {
        self.recs.binary_search(&r).is_ok()
    }
}

pub(super) fn encode_fn_expl_decls(w: &mut Wr, s: &FnExplDecls) {
    w.len(s.recs.len());
    for &r in &s.recs {
        w.u32(r);
    }
}

pub(super) fn decode_fn_expl_decls(r: &mut Rd) -> Res<FnExplDecls> {
    let n = r.count(4)?;
    let mut recs = Vec::with_capacity(n);
    for _ in 0..n {
        recs.push(r.u32()?);
    }
    Ok(FnExplDecls { recs })
}

/// Each listed record is a specialization reference of a function
/// template, listed once, in ascending order.
pub(super) fn validate_fn_expl_decls(img: &Image) -> Res<()> {
    let mut last = None;
    for &r in &img.fexpl.recs {
        let ok = last.is_none_or(|l| l < r)
            && img.decls.get(r as usize).is_some_and(|d| match d.payload {
                // A member function's (WP-1352): the record has the
                // directive's location.
                Payload::Member { pattern, .. } => {
                    d.loc != NONE
                        && matches!(
                            img.decls.get(pattern as usize).map(|t| &t.payload),
                            Some(Payload::Function { .. })
                        )
                }
                Payload::Spec { template, complete: false, .. } => {
                    template != NONE
                        && matches!(
                            img.decls.get(template as usize).map(|t| &t.payload),
                            Some(Payload::Template { kind: 0, .. })
                        )
                }
                _ => false,
            });
        if !ok {
            return bad("bad explicit instantiation declaration");
        }
        last = Some(r);
    }
    Ok(())
}

impl Writer<'_, '_, '_> {
    /// Writes the reference record of implicit variable or function
    /// template specialization `d` where the unit made it, in declaration
    /// order: the importer then makes it where replay does, its place in
    /// its namespace's member list (after the declaration whose
    /// initializer first named it, before the next) or its template's
    /// specialization list, a losing overload candidate's included.
    /// `false` when `d` is no such specialization of a carried template
    /// at namespace scope.
    pub(super) fn var_spec_at(&mut self, d: DeclId) -> W<bool> {
        let ast = &self.s.ast;
        let func = ast.decls.function(d).is_some();
        if ast.decls.get(d).has(kiln_ast::decl::DeclFlags::INVALID) {
            return Ok(false);
        }
        if func && ast.first(d) != d {
            let first = ast.first(d);
            if let Some((_, si)) = ast.spec_info(first)
                && si.kind == SpecKind::ExplicitInstantiationDeclaration
                && self.recs.contains_key(&first)
                && ast.decls.lexical_ctx(d) == ast.decls.lexical_ctx(first)
                && ast.decls.written_ns(d) == ast.decls.written_ns(first)
            {
                return Ok(true);
            }
            return Ok(false);
        }
        if (ast.decls.var(d).is_none() && !func) || ast.first(d) != d {
            return Ok(false);
        }
        let Some((_, si)) = ast.spec_info(d) else { return Ok(false) };
        let explicit = func
            && ast.template_info(si.from).is_none()
            && ast.described_template(si.from).map(|t| ast.first(t))
                == Some(ast.first(si.template))
            && matches!(
                si.kind,
                SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            );
        if !(explicit || matches!(si.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared))
            || !self.recs.contains_key(&ast.first(si.template))
            || !ast.decls.get(d).ctx().is_some_and(|c| {
                matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::TranslationUnit
                        | DeclKind::Namespace
                        | DeclKind::Export
                        | DeclKind::LinkageSpec
                )
            })
        {
            return Ok(false);
        }
        if self.census_dead(d) {
            return Ok(explicit);
        }
        let before = self.marks();
        match self.spec_rec(d) {
            Ok(_) => {
                // An explicit instantiation counts as the unit's own
                // declaration.
                if explicit {
                    let root = self.census_root(d);
                    if let Some(c) = self.census.as_mut() {
                        let _ = c.seen.insert(root);
                    }
                }
                Ok(true)
            }
            // One the image cannot name is left to its users, as before
            // WP-1352: a carried body naming it is refused with the
            // reason.
            Err(_) if !explicit => {
                self.rollback(before);
                Ok(false)
            }
            // An explicit instantiation is a declaration of the unit.
            Err(why) if self.census.is_some() => {
                self.rollback(before);
                self.census_fail(d, why, true);
                Ok(true)
            }
            Err(why) => Err(why),
        }
    }

    /// The directive's location of member `d` (`m`) of an implicit class
    /// template specialization when it is a member function the unit
    /// explicitly instantiated alone with a declaration (WP-1352); `None`
    /// when it is no explicit instantiation; a definition is refused.
    pub(super) fn member_inst_loc(&self, d: DeclId, m: &MemberSpecInfo) -> W<Option<u32>> {
        if self.s.ast.decls.function(d).is_none() {
            return Ok(None);
        }
        match m.kind {
            SpecKind::ExplicitInstantiationDeclaration => {
                Ok(Some(self.loc(m.point_of_instantiation)?))
            }
            SpecKind::ExplicitInstantiationDefinition => Err(FN_EXPL_DEF),
            _ => Ok(None),
        }
    }

    /// Writes the member reference record of member function `d` of an
    /// implicit specialization of a carried class template when the unit
    /// explicitly instantiated it alone, used or not: the directive has
    /// no declaration of its own. `false` when `d` is no such member.
    pub(super) fn member_inst_at(&mut self, d: DeclId) -> W<bool> {
        let ast = &self.s.ast;
        let Some((TemplLinkKind::MemberOfSpecialization, i)) = ast.templ_link(d).get() else {
            return Ok(false);
        };
        let Some(m) = ast.templates.member_spec(i) else { return Ok(false) };
        let class = ast.decls.get(d).ctx();
        let carried = class.and_then(|c| ast.spec_info(ast.first(c))).is_some_and(|(_, s)| {
            s.kind != m.kind && self.recs.contains_key(&ast.first(s.template))
        });
        if !carried
            || ast.decls.function(d).is_none()
            || !matches!(
                m.kind,
                SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            )
            || self.recs.contains_key(&d)
        {
            return Ok(false);
        }
        let before = self.marks();
        match self.member_rec(d) {
            Ok(_) => Ok(true),
            Err(why) if self.census.is_some() => {
                self.rollback(before);
                self.census_fail(d, why, true);
                Ok(true)
            }
            Err(why) => Err(why),
        }
    }

    /// Whether function template specialization `d` (`si`), an explicit
    /// instantiation, is carried: a declaration (including repeated ones in
    /// the same lexical/written opening) is; a definition or a redeclaration
    /// in a different namespace opening is refused.
    pub(super) fn fn_explicit_inst(&self, d: DeclId, si: &SpecInfo) -> W<bool> {
        let ast = &self.s.ast;
        if ast.decls.function(d).is_none() {
            return Ok(false);
        }
        if si.kind == SpecKind::ExplicitInstantiationDefinition {
            return Err(FN_EXPL_DEF);
        }
        let lex = ast.decls.lexical_ctx(d);
        let wns = ast.decls.written_ns(d);
        if ast
            .redecls_of(d)
            .any(|r| r != d && (ast.decls.lexical_ctx(r) != lex || ast.decls.written_ns(r) != wns))
        {
            return Err("a redeclared explicit instantiation declaration in a reopened namespace");
        }
        Ok(true)
    }

    /// The replacement of substituted template parameter type `t` whose
    /// template the image does not carry (a variable or function template
    /// specialization's, an uncarried alias's), when unqualified: the
    /// type is written as its replacement, which is how it prints and
    /// what it is ([temp.alias]/2, [temp.inst]); `None` otherwise.
    pub(super) fn uncarried_subst(&self, t: kiln_ast::TypeId) -> Option<kiln_ast::TypeId> {
        let ast = &self.s.ast;
        let kiln_ast::types::TypeView::SubstTemplateTypeParm { replacement, associated, .. } =
            ast.types.view(t)
        else {
            return None;
        };
        if self.recs.contains_key(&ast.first(associated)) || replacement.quals_bits() != 0 {
            return None;
        }
        Some(replacement.ty())
    }

    /// Why implicit variable template specialization `d` (`si`) cannot be
    /// a reference record, `None` when it can.
    pub(super) fn var_spec_why(&self, d: DeclId, si: &SpecInfo) -> Option<&'static str> {
        let ast = &self.s.ast;
        // The importer matches the partial specializations while it reads
        // the records, before their constraints are in: the image keeps
        // the unit's selection (WP-1358, [`super::psel`]). A constrained
        // template's constraints, checked then too, held for the unit's
        // specialization ([temp.names]/7).
        //
        // A deduced type comes from the initializer, which comes with the
        // bodies ([dcl.spec.auto.general]/11), even one the pattern
        // already deduced (`auto v = sizeof(X);`, its canonical type no
        // placeholder): the importer's `get_var_spec` instantiates the
        // initializer of a specialization of placeholder type while it
        // reads the records, before the pattern's initializer is in
        // (WP-5051). The pattern decides: the selected partial
        // specialization's when one was (the image keeps the selection),
        // as the importer's specialization takes its specifiers and type
        // from it.
        let pty = ast.decls.get(si.from).ty().unwrap_or(QualType::ERROR);
        let deduced = |x: DeclId| {
            ast.decls.var(x).is_some_and(|v| v.spec.placeholder() != VarPlaceholder::None)
        };
        if deduced(si.from) || deduced(d) || self.s.contains_placeholder(pty) {
            return Some(VAR_SPEC_PLACEHOLDER);
        }
        // A class template placeholder is the declared type itself, cv
        // aside ([dcl.type.class.deduct]/1). One still to deduce, or
        // deduced as dependent (a type-dependent initializer), is deduced
        // by `get_var_spec` the same way; one the pattern deduced is its
        // class type, as a written one.
        if self.s.is_ctad_placeholder(pty)
            || (self.s.written_is_ctad(pty) && ast.types.is_dependent(pty))
        {
            return Some(VAR_SPEC_CTAD);
        }
        None
    }
}

impl Sema<'_, '_> {
    /// Declares the specialization of variable template `tmpl` for
    /// `written` at `loc`, as `get_var_spec` does, without its
    /// initializer (instantiated once the bodies are in).
    pub(super) fn image_var_template_spec(
        &mut self,
        tmpl: DeclId,
        written: &[TemplateArg],
        loc: Loc,
    ) -> Option<DeclId> {
        let locs = vec![loc; written.len()];
        let r = self.get_var_spec(tmpl, written, &locs, loc).ok();
        self.discard_resolved_nttp_exprs(written);
        r
    }

    /// Member `m` of member reference record `i`: an explicit
    /// instantiation declaration when the image lists it, at the record's
    /// location, as `act_on_explicit_member_inst` records it.
    pub(super) fn image_member_expl_decl(&mut self, img: &Image, i: u32, m: DeclId, loc: Loc) {
        if m == self.ast.tu || !img.fexpl.contains(i) {
            return;
        }
        let Some((k, _)) = self.ast.member_spec_info(m) else { return };
        self.ast.templates.update_member_spec(k, |x| {
            x.kind = SpecKind::ExplicitInstantiationDeclaration;
            x.point_of_instantiation = loc;
        });
    }

    /// Specialization `s` of reference record `i`: an explicit
    /// instantiation declaration when the image lists it there, its kind
    /// and point of instantiation the directive's (`loc`), and its lexical
    /// and written namespace openings restored as
    /// `act_on_explicit_function_inst` records them (WP-4738).
    pub(super) fn image_fn_expl_decl(
        &mut self,
        img: &Image,
        i: u32,
        s: DeclId,
        loc: Loc,
        lexical: Option<DeclId>,
    ) {
        if s == self.ast.tu || !img.fexpl.contains(i) {
            return;
        }
        let Some((k, _)) = self.ast.spec_info(s) else { return };
        self.ast.templates.update_spec(k, |x| {
            x.kind = SpecKind::ExplicitInstantiationDeclaration;
            x.point_of_instantiation = loc;
        });
        let s_ctx = self.ast.decls.get(s).ctx().unwrap_or(self.ast.tu);
        let lex = lexical.unwrap_or(s_ctx);
        if lex != s_ctx && !self.ast.decls.get(s).has(kiln_ast::decl::DeclFlags::HAS_LEXICAL_CTX) {
            let _ = self.ast.decls.set_lexical_ctx(s, lex);
        }
        let qualified =
            img.explicit_inst_qualifiers.binary_search_by_key(&i, |&(r, _)| r).ok().is_some_and(
                |idx| {
                    img.explicit_inst_qualifiers[idx]
                        .1
                        .first()
                        .is_some_and(|(_, steps)| !steps.is_empty())
                },
            );
        self.note_spec_written_ns(s, qualified.then_some(s_ctx), lex);
        let ty = self.ast.decls.get(s).ty().unwrap_or(QualType::ERROR);
        let fspec = self.ast.decls.function(s).map(|x| x.spec).unwrap_or_default();
        let redecl = self.builder().function_inst_redecl(s, lex, loc, ty, fspec);
        self.note_spec_written_ns(redecl, qualified.then_some(s_ctx), lex);
    }
}
