//! Partial specialization selections in the declaration image (WP-1358,
//! WP-4650, spec/modules.md §11.11).
//!
//! The importer completes a specialization the unit completed while it
//! reads the records, before the constraints are patched in (they are
//! expressions of the bodies, [`super::constraints`]), and before the
//! bodies that substitution into even an unconstrained partial's arguments
//! can evaluate. The image keeps the selected partial specialization and
//! its deduced arguments, or the producer's choice of the primary template.
//! The importer uses that result without repeating partial matching.

use kiln_ast::templates::{SpecInfo, SpecKind};
use kiln_ast::{ArgListId, DeclId, QualType};
use kiln_source::fx::FxHashSet;

use super::{ArgRec, Image, NONE, Payload, QRef, Rd, Res, W, Wr, bad, classtempl};
use crate::Sema;

/// A selected partial and its deduced arguments. The primary template
/// uses [`NONE`] and an empty argument list.
#[derive(Clone, PartialEq, Eq, Debug)]
struct PartialSel {
    spec: u32,
    partial: u32,
    args: Vec<ArgRec>,
}

/// The selections in ascending specialization record order.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct PartialSels {
    sels: Vec<PartialSel>,
}

impl PartialSels {
    /// Drops the entries of records from `n` on (a census rollback).
    pub(super) fn truncate(&mut self, n: u32) {
        self.sels.retain(|r| r.spec < n);
    }

    /// The selection recorded for specialization reference `rec`.
    fn get(&self, rec: u32) -> Option<&PartialSel> {
        self.sels.binary_search_by_key(&rec, |r| r.spec).ok().map(|k| &self.sels[k])
    }
}

pub(super) fn encode_partial_sels(w: &mut Wr, s: &PartialSels) {
    w.len(s.sels.len());
    for row in &s.sels {
        w.u32(row.spec);
        w.u32(row.partial);
        w.args(&row.args);
    }
}

pub(super) fn decode_partial_sels(r: &mut Rd) -> Res<PartialSels> {
    let n = r.count(12)?;
    let mut sels = Vec::with_capacity(n);
    for _ in 0..n {
        sels.push(PartialSel { spec: r.u32()?, partial: r.u32()?, args: r.args()? });
    }
    Ok(PartialSels { sels })
}

/// Each entry names a completed class or declared variable specialization,
/// once, ascending. Its selected partial precedes it, belongs to the same
/// template and has parameters matching the encoded deduction result.
pub(super) fn validate_partial_sels(img: &Image, qref_at: &dyn Fn(QRef, usize) -> bool) -> Res<()> {
    let mut last = None;
    for row in &img.psels.sels {
        let (r, p) = (row.spec, row.partial);
        let ok = last.is_none_or(|l| l < r)
            && img.decls.get(r as usize).is_some_and(|d| match d.payload {
                // A class template's complete specialization, or a
                // variable template's.
                Payload::Spec { template, complete, .. } => {
                    matches!(
                        (img.decls.get(template as usize).map(|t| &t.payload), complete),
                        (Some(Payload::Template { kind: 1, .. }), true)
                            | (Some(Payload::Template { kind: 3, .. }), false)
                    ) && if p == NONE {
                        row.args.is_empty()
                    } else {
                        p < r
                            && classtempl::partial_of(img, p) == Some(template)
                            && classtempl::partial_params(img, p).is_some_and(|params| {
                                super::spec::spec_args_ok(
                                    img, params, &row.args, r as usize, qref_at,
                                )
                            })
                    }
                }
                _ => false,
            });
        if !ok {
            return bad("bad partial specialization selection");
        }
        last = Some(r);
    }
    let mut with_partials = FxHashSet::default();
    for (i, d) in img.decls.iter().enumerate() {
        if let Some(template) = classtempl::partial_of(img, i as u32) {
            with_partials.insert(template);
        }
        if let Payload::Spec { template, complete, .. } = d.payload
            && with_partials.contains(&template)
            && (complete
                || img
                    .decls
                    .get(template as usize)
                    .is_some_and(|t| matches!(t.payload, Payload::Template { kind: 3, .. })))
            && img.psels.get(i as u32).is_none()
        {
            return bad("missing partial specialization selection");
        }
    }
    Ok(())
}

impl super::Writer<'_, '_, '_> {
    /// Records the producer's result for specialization `spec`.
    pub(super) fn partial_sel_commit(&mut self, spec: u32, partial: u32, args: Vec<ArgRec>) {
        self.img.psels.sels.push(PartialSel { spec, partial, args });
    }

    /// A specialization built before bodies and constraints are loaded
    /// needs the producer's result of partial matching.
    pub(super) fn partial_sel(&mut self, si: &SpecInfo) -> W<Option<(u32, Vec<ArgRec>)>> {
        let ast = &self.s.ast;
        if ast.templates.partials_of(ast.first(si.template)).is_empty() {
            return Ok(None);
        }
        let Some(args) = si.from_args else { return Ok(Some((NONE, Vec::new()))) };
        match self.recs.get(&ast.first(si.from)) {
            Some(&p) if classtempl::partial_of(&self.img, p).is_some() => {
                Ok(Some((p, self.spec_arg_recs(args)?)))
            }
            _ => Err("a specialization of a partial specialization"),
        }
    }

    /// Whether specialization `si` (of a variable template when `var`)
    /// was instantiated from a carried partial specialization whose
    /// definition is recorded and complete (WP-1358: one declared before
    /// its definition, `iterator_concepts.h:75`, has its definition's
    /// record later).
    pub(super) fn instantiated_from_partial(&mut self, si: &SpecInfo, var: bool) -> bool {
        let ast = &self.s.ast;
        let def = if var { si.from } else { ast.definition(si.from).unwrap_or(si.from) };
        si.from_args.is_some()
            && ast.partial_spec_info(si.from).is_some()
            && self.recs.get(&def).is_some_and(|&p| classtempl::partial_of(&self.img, p).is_some())
            && self.class_rec(def).is_some_and(|p| {
                matches!(&self.img.decls[p as usize].payload,
                    Payload::Record { def: Some(df), .. } if df.end != NONE)
                    // A variable template's (WP-1358).
                    || var && matches!(self.img.decls[p as usize].payload, Payload::Var { .. })
            })
    }

    /// Writes, before the reference of complete class specialization
    /// `d`, the references of the classes its completion completes in
    /// turn (its bases and the classes of its non-static data members, at
    /// any depth) that need a selection. Each is completed first using
    /// the producer's selection and deduced arguments.
    pub(super) fn pre_record_sels(&mut self, d: DeclId) -> W<()> {
        let s = self.s;
        let ast = &s.ast;
        let mut stack = vec![d];
        let mut seen: FxHashSet<DeclId> = FxHashSet::default();
        let mut need = Vec::new();
        while let Some(c) = stack.pop() {
            if seen.len() > 4096 || !seen.insert(c) {
                continue;
            }
            let Some(def) = ast.definition(c) else { continue };
            let Some(r) = ast.decls.record(def) else { continue };
            let mut classes: Vec<DeclId> = ast
                .lists
                .get(r.bases)
                .iter()
                .filter_map(|&g| s.base_class(ast.decls.base_spec(g)))
                .collect();
            classes.extend(
                ast.members(def)
                    .filter(|&m| ast.decls.field(m).is_some())
                    .filter_map(|m| ast.decls.get(m).ty().and_then(|q| s.element_class(q))),
            );
            for x in classes.into_iter().rev() {
                let x = ast.first(x);
                if x == ast.first(d) || self.recs.contains_key(&x) {
                    continue;
                }
                if ast.spec_info(x).is_some_and(|(_, si)| {
                    matches!(si.kind, SpecKind::ImplicitInstantiation)
                        && !ast.templates.partials_of(ast.first(si.template)).is_empty()
                }) {
                    need.push(x);
                }
                stack.push(x);
            }
        }
        for x in need {
            if !self.recs.contains_key(&x) {
                self.spec_rec(x)?;
            }
        }
        Ok(())
    }
}

/// What a declaration image recorded a specialization was instantiated
/// from.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PartialChoice {
    /// The primary template.
    Primary,
    /// The partial specialization and its deduced arguments.
    Partial(DeclId, ArgListId),
}

/// The importer's side.
impl Sema<'_, '_> {
    /// Notes the producer's decision before completing a class or declaring
    /// a variable specialization. `owner` is the class specialization or
    /// variable template.
    pub(super) fn image_partial_sel(
        &mut self,
        img: &Image,
        tys: &mut Vec<QualType>,
        ids: &[DeclId],
        rec: u32,
        owner: DeclId,
    ) -> bool {
        let Some(row) = img.psels.get(rec) else { return false };
        let choice = if row.partial == NONE {
            PartialChoice::Primary
        } else {
            let Some(&partial) = ids.get(row.partial as usize) else { return false };
            let Some(args) = self.image_args_with_packs(img, tys, ids, &row.args, false) else {
                return false;
            };
            PartialChoice::Partial(partial, args)
        };
        self.image_texprs.partial_sels.insert(owner, choice);
        true
    }

    /// Drops the selection noted for the variable template `tmpl`.
    pub(super) fn image_var_sel_done(&mut self, tmpl: DeclId) {
        self.image_texprs.partial_sels.remove(&tmpl);
    }

    /// The selection a declaration image being built recorded for class
    /// specialization `spec` ([`PartialSels`]); `None` when it recorded
    /// none.
    pub(crate) fn image_partial_choice(&self, spec: DeclId) -> Option<PartialChoice> {
        self.image_texprs.partial_sels.get(&spec).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::class_template_sample;
    use super::super::{decode, encode};
    use super::*;

    /// spec/modules.md §11.11 "Forms carried by WP-1358": a selection of
    /// the primary template for a complete specialization reference
    /// round-trips; one naming no complete class specialization
    /// reference, a record that is no partial specialization of its
    /// template, or given twice, is an error.
    #[test]
    fn partial_selections_round_trip() {
        type Corrupt = (&'static str, fn(&mut Image));
        // Record 19 is `S<int>`, complete; 16 its template, 15 the pattern.
        let mut img = class_template_sample();
        img.psels.sels.push(PartialSel { spec: 19, partial: NONE, args: Vec::new() });
        assert_eq!(decode(&encode(&img)).as_ref(), Ok(&img));
        let corrupt: [Corrupt; 5] = [
            ("a member reference", |i| i.psels.sels[0].spec = 20),
            ("not a partial specialization", |i| i.psels.sels[0].partial = 15),
            ("a later record", |i| i.psels.sels[0].partial = 21),
            ("twice", |i| i.psels.sels.push(i.psels.sels[0].clone())),
            ("deduced arguments for the primary", |i| i.psels.sels[0].args.push(ArgRec::Pack(0))),
        ];
        for (what, f) in corrupt {
            let mut bad = img.clone();
            f(&mut bad);
            assert!(decode(&encode(&bad)).is_err(), "{what}");
        }
    }
}
