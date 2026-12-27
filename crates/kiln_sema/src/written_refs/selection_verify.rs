//! Independent substitution of paired written parts (spec/ast.md §18.19).

use kiln_ast::types::TypeFlags;
use kiln_ast::written_refs::{
    AdlSetId, PatternPart, PatternRoot, REF_DEPENDENT, RouteSetId, SUBST_DEPENDENT,
    SelectionCoverage, SelectionCoverageIndex, SelectionPlace, SubstKeyId, SubstKind, SubstRef,
};
use kiln_ast::{ArgListId, DeclId};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;
use crate::templ::args::{LevelMode, MultiLevelArgs};
use crate::templ::stack::FrameKind;
use crate::templ::subst::{SubstFail, Substituter};
use crate::templ::written::{WrittenScope, WrittenSide};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Run {
    Specialization(DeclId),
    Key(SubstKeyId),
}

struct Replay {
    entity: DeclId,
    levels: MultiLevelArgs,
    pair_context: DeclId,
    shown: ArgListId,
    at: Loc,
}

#[derive(Clone, Copy)]
struct CopyPart {
    part: PatternPart,
    root: PatternRoot,
    first: Loc,
    last: Loc,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct SelectionBinding {
    offset: usize,
    entity: Option<DeclId>,
    found: Option<DeclId>,
    flags: u8,
    how: u8,
    udir: Option<DeclId>,
    naming_class: Option<DeclId>,
    routes: Option<RouteSetId>,
    adl: Option<AdlSetId>,
}

impl Sema<'_, '_> {
    pub(super) fn verify_selection_twins(&self, ix: &SelectionCoverageIndex) {
        let ast = &self.ast;
        let refs = &ast.written_refs;
        let mut runs = FxHashMap::<_, Vec<SubstRef>>::default();
        for (id, row) in refs.specs() {
            if refs.subst_spec_made_by(id).is_empty()
                && let Some(part) = refs.pattern_part_of(ix, row.entry)
            {
                runs.entry((Run::Specialization(row.spec), part))
                    .or_default()
                    .push(SubstRef::of_spec(row));
            }
        }
        for (key, _) in refs.subst_keys() {
            for row in refs.subst_rows(key) {
                if row.flags & SUBST_DEPENDENT == 0
                    && let Some(part) = refs.pattern_part_of(ix, row.entry)
                {
                    runs.entry((Run::Key(key), part)).or_default().push(*row);
                }
            }
        }
        let mut sweeps = Vec::new();
        for (&(run, part), rows) in &runs {
            let first = rows[0].entry;
            if refs.selection_coverage(ast, ix, first) != SelectionCoverage::Complete {
                continue;
            }
            let Ok(group) = refs.selection_group(ast, ix, first) else { continue };
            if group.parts.is_empty() {
                continue;
            }
            let Some(replay) = self.selection_replay(run, part) else { continue };
            let copy = |part: PatternPart| {
                let entries = refs.slice(part.span.lo as usize..part.span.hi as usize);
                let mut root = refs.pattern_part_root(ast, ix, &part)?;
                if part.span.part == kiln_ast::written_refs::RegionPart::ReturnType {
                    let fn_decl = ast
                        .template_info(part.decl)
                        .and_then(|info| info.pattern)
                        .unwrap_or(part.decl);
                    if let Some(&ret) = self.templ.conv_written_ret.get(&fn_decl) {
                        root = PatternRoot::Type(ret);
                    }
                }
                Some(CopyPart {
                    part,
                    root,
                    first: entries.first()?.range.lo,
                    last: entries.last()?.range.hi,
                })
            };
            let Some(source) = copy(part) else { continue };
            let twins: Vec<_> = group
                .parts
                .into_iter()
                // No substitution reads a repeated class head, and the AST
                // does not keep its list: the parser compared the heads.
                .filter(|p| !p.span.part.is_enclosing())
                .filter(|p| !runs.contains_key(&(run, *p)))
                .filter_map(copy)
                .collect();
            if !twins.is_empty() {
                sweeps.push((replay, source, twins, rows));
            }
        }
        if sweeps.is_empty() {
            return;
        }
        sweeps.sort_by_key(|(_, part, _, _)| (part.part.decl, part.part.span.lo));
        let check = self.with_verifier_copy(|shadow| {
            shadow.ast.written_refs.set_keys_on(false);
            let mut faults = Vec::new();
            for (run, source, twins, expected) in sweeps {
                let expected = shadow.selection_replay_bindings(source, expected.iter().copied());
                let original = shadow.replay_selection_part(&run, source);
                // A replay of the reached part must first reproduce the
                // recorded choices. A finished TU can have acquired
                // additional instantiations or lost a transient lookup scope.
                if original.1 != expected {
                    continue;
                }
                for twin in twins {
                    if shadow.replay_selection_part(&run, twin) != original {
                        faults.push(twin.first);
                    }
                }
            }
            faults
        });
        match check {
            Ok(faults) => {
                for at in faults {
                    self.diag(DiagId::drv_verify_written_refs, self.diags.sm().spelling_loc(at))
                        .arg(
                            "substitution of a paired selection part differs from its written twin",
                        )
                        .emit(self.diags);
                }
            }
            Err(why) => {
                self.diag(DiagId::drv_verify_written_refs, Loc::INVALID)
                    .arg(format!("cannot prepare selection verification: {why}"))
                    .emit(self.diags);
            }
        }
    }

    fn selection_replay(&self, run: Run, part: PatternPart) -> Option<Replay> {
        let ast = &self.ast;
        match run {
            Run::Specialization(entity) => {
                let owner =
                    self.spec_args(entity).map(|_| entity).or_else(|| self.inst_owner(entity))?;
                let (_, levels) = self.spec_args(owner)?;
                let info = ast.spec_info(owner)?.1;
                let at = ast
                    .member_spec_info(entity)
                    .map(|(_, info)| info.point_of_instantiation)
                    .filter(|at| at.is_valid())
                    .unwrap_or(info.point_of_instantiation);
                Some(Replay { entity, levels, pair_context: owner, shown: info.args, at })
            }
            Run::Key(id) => {
                if let Some(run) = self
                    .written_memos
                    .selection_satisfactions
                    .as_ref()
                    .and_then(|runs| runs.get(&ast.written_refs.subst_key(id).identity()))
                {
                    return Some(Replay {
                        entity: run.entity,
                        levels: run.levels.clone(),
                        pair_context: self.inst_lexical_class(run.entity),
                        shown: run.shown,
                        at: run.at,
                    });
                }
                let (entity, levels, shown) = self.selection_key_arguments(id, part)?;
                let at = self.selection_key_point(id).unwrap_or(Loc::INVALID);
                Some(Replay {
                    entity,
                    levels,
                    pair_context: self.inst_lexical_class(entity),
                    shown,
                    at,
                })
            }
        }
    }

    /// Follows a carried key's use chain to a written selection or to its
    /// owning specialization's point of instantiation.
    fn selection_key_point(&self, id: SubstKeyId) -> Option<Loc> {
        let ast = &self.ast;
        let refs = &ast.written_refs;
        let spec_point = |spec| {
            ast.member_spec_info(spec)
                .map(|(_, info)| info.point_of_instantiation)
                .filter(|at| at.is_valid())
                .or_else(|| ast.spec_info(spec).map(|(_, info)| info.point_of_instantiation))
                .filter(|at| at.is_valid())
        };
        let mut pending = vec![id];
        let mut seen = FxHashSet::default();
        while let Some(key) = pending.pop() {
            if !seen.insert(key) {
                continue;
            }
            for &place in refs.subst_attempt_places(key) {
                let at = match place {
                    SelectionPlace::Written(entry) => Some(refs.get(entry).range.lo),
                    SelectionPlace::Spec(row) => spec_point(refs.spec(row).spec),
                    SelectionPlace::SpecEntry { spec, .. } => spec_point(spec),
                    SelectionPlace::TokenLess(row) => {
                        let row = refs.token_less(row);
                        match row.spec {
                            Some(spec) => spec_point(spec),
                            None => Some(row.loc),
                        }
                    }
                    SelectionPlace::Subst(parent) => {
                        pending.push(parent);
                        None
                    }
                };
                if let Some(at) = at.filter(|at| at.is_valid()) {
                    return Some(at);
                }
            }
        }
        None
    }

    fn selection_key_arguments(
        &self,
        id: SubstKeyId,
        part: PatternPart,
    ) -> Option<(DeclId, MultiLevelArgs, ArgListId)> {
        let ast = &self.ast;
        let refs = &ast.written_refs;
        let key = refs.subst_key(id);
        let entity = refs.subst_region_decl_raw(id).unwrap_or(key.template);
        if let Some((_, partial)) = ast.partial_spec_info(entity) {
            let deduced = if key.kind == SubstKind::PartialMatch {
                ArgListId::try_new(key.extra)?
            } else {
                key.args
            };
            return Some((
                entity,
                self.partial_levels(partial.template, entity, deduced),
                key.args,
            ));
        }
        if ast.types.arg_list_flags(key.args).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            return None;
        }
        let template = ast.described_template(entity).unwrap_or(entity);
        let outer = self.inst.concepts.member_constraints.get(&template).map(|(_, a)| a.clone());
        let levels = if ast.template_info(template).is_some() {
            let mut levels = outer.unwrap_or_else(|| self.base_levels(template));
            levels.push(key.args, template, LevelMode::Substitute);
            levels
        } else {
            outer.or_else(|| {
                self.inst_owner(entity).and_then(|o| self.spec_args(o)).map(|(_, a)| a)
            })?
        };
        if part.span.part.is_constraint() && key.kind != SubstKind::Satisfaction {
            return None;
        }
        Some((entity, levels, key.args))
    }

    fn replay_selection_part(
        &mut self,
        run: &Replay,
        copy: CopyPart,
    ) -> (bool, Vec<SelectionBinding>) {
        let before = self.diags.error_count();
        let (ok, rows) = self.selection_replay_rows(|s| s.substitute_selection_part(run, copy));
        let ok = ok && self.diags.error_count() == before;
        let rows = self.selection_replay_bindings(copy, rows.iter().map(SubstRef::of_spec));
        (ok, rows)
    }

    fn substitute_selection_part(&mut self, run: &Replay, copy: CopyPart) -> bool {
        let at = if run.at.is_valid() { run.at } else { copy.first };
        if let PatternRoot::Expr(expr) = copy.root {
            return self.sweep_selection_constraint(
                run.entity,
                copy.part.decl,
                expr,
                &run.levels,
                run.shown,
                at,
            );
        }
        let ast = &self.ast;
        let body = ast
            .template_info(copy.part.decl)
            .and_then(|info| info.pattern)
            .unwrap_or(copy.part.decl);
        let context = ast.decls.get(run.entity).ctx().unwrap_or(ast.tu);
        let pairs = self.inst_context_pairs(run.pair_context);
        if !self.push_inst_frame(FrameKind::DeducedArgSubstitution, run.entity, body, at) {
            return false;
        }
        let spec_key =
            self.ast.written_refs.set_spec_key(Some((self.inst.stack.len() as u32, run.entity)));
        let sfinae = self.sfinae_errors();
        let ok = self.in_inst_context(context, |s| {
            let mut sub = Substituter::new(s, &run.levels);
            sub.map_contexts(&pairs);
            if let (Some(pattern), Some(instantiated)) =
                (sub.sema.ast.decls.function(body), sub.sema.ast.decls.function(run.entity))
            {
                let old = sub.sema.ast.lists.iter::<DeclId>(pattern.params).collect::<Vec<_>>();
                let new =
                    sub.sema.ast.lists.iter::<DeclId>(instantiated.params).collect::<Vec<_>>();
                sub.map_params(&old, &new);
            }
            let scope = WrittenScope {
                anchor: copy.first,
                side: WrittenSide::Expansion { include_end: true, or_nearest: false },
                bound: copy.first,
                limit: copy.last,
            };
            let result = match copy.root {
                PatternRoot::Arguments(_, args) => sub
                    .with_partial_written_scope(scope, |sub| sub.args(args, copy.first).map(drop)),
                _ => sub.with_written_scope(scope, |sub| match copy.root {
                    PatternRoot::Type(ty) => sub.ty(ty, copy.first).map(drop),
                    PatternRoot::Head(head) => sub.param_list(head).map(drop),
                    PatternRoot::Exception(exc) => {
                        sub.sweep_exc_spec(exc, copy.first, at).map(drop)
                    }
                    PatternRoot::Contract(stmt) => {
                        let function =
                            sub.sema.kind_of(run.entity).is_function().then_some(run.entity);
                        sub.contract_stmt(stmt, function).map(drop)
                    }
                    PatternRoot::Expr(_) | PatternRoot::Arguments(_, _) => Err(SubstFail),
                }),
            };
            result.is_ok()
        });
        self.ast.written_refs.set_spec_key(spec_key);
        self.pop_inst_frame();
        ok && self.sfinae_errors() == sfinae
    }

    fn selection_replay_bindings(
        &mut self,
        copy: CopyPart,
        rows: impl Iterator<Item = SubstRef>,
    ) -> Vec<SelectionBinding> {
        let span = copy.part.span;
        // The replay runs at the end of the unit, where argument-dependent
        // lookup can see more: the same associated set is what it compares.
        // With the candidates it would differ from the record, and the
        // check would be left out.
        let rows: Vec<SubstRef> = rows
            .map(|mut r| {
                r.adl = r.adl.map(|a| self.ast.written_refs.adl_without_candidates(a));
                r
            })
            .collect();
        let ast = &self.ast;
        let mut bindings: Vec<_> = rows
            .into_iter()
            .filter(|r| (span.lo as usize..span.hi as usize).contains(&r.entry.index()))
            .filter(|r| ast.written_refs.get(r.entry).flags & REF_DEPENDENT != 0)
            .map(|row| SelectionBinding {
                offset: row.entry.index() - span.lo as usize,
                entity: row.entity.map(|d| ast.first(d)),
                found: row.found.map(|d| ast.first(d)),
                flags: row.flags,
                how: row.how as u8,
                udir: row.udir,
                naming_class: row.naming_class,
                routes: row.routes,
                adl: row.adl,
            })
            .collect();
        bindings.sort_unstable();
        bindings.dedup();
        bindings
    }
}

#[cfg(test)]
mod tests {
    use kiln_ast::QualType;
    use kiln_ast::written_refs::{
        AdlSet, FoundDecl, PatternPart, PatternRoot, RefLookup, RegionPart, RegionSpan,
    };
    use kiln_source::Loc;

    use super::CopyPart;
    use crate::written_keys::tests::{entry, row, with_sema};

    /// A function declared after the recorded lookup is a candidate of the
    /// replay's: the two still compare equal (spec/ast.md §18.13.11), and
    /// two associated sets do not.
    #[test]
    fn a_replay_that_finds_more_candidates_agrees() {
        with_sema(|s| {
            let tu = s.ast.tu;
            let w = entry(s);
            let refs = &mut s.ast.written_refs;
            let one = [FoundDecl { decl: tu, found: tu }];
            let sets = [(vec![tu], &one[..]), (vec![tu], &[][..]), (vec![], &[][..])].map(
                |(namespaces, found)| {
                    let found = refs.intern_found(found, RefLookup::Adl, 0);
                    refs.intern_adl(AdlSet::new(&namespaces, &[], &[]).with_found(Some(found)))
                },
            );
            assert_ne!(sets[0], sets[1]);
            let lo = u32::try_from(w.index()).unwrap();
            let part = CopyPart {
                part: PatternPart {
                    decl: tu,
                    span: RegionSpan { lo, hi: lo + 1, part: RegionPart::ReturnType, index: 0 },
                    ordinal: 0,
                },
                root: PatternRoot::Type(QualType::INT),
                first: Loc::INVALID,
                last: Loc::INVALID,
            };
            let [recorded, later, other] = sets.map(|adl| {
                let mut r = row(w, tu);
                r.adl = Some(adl);
                s.selection_replay_bindings(part, [r].into_iter())
            });
            assert_eq!(recorded.len(), 1);
            assert!(recorded == later);
            assert!(recorded != other);
        });
    }
}
