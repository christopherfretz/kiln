import re
def sub(p,a,b,n=1):
    s=open(p).read(); assert s.count(a)==n,(p,a[:60],s.count(a)); open(p,'w').write(s.replace(a,b))
S='crates/kiln_sema/src/'; A='crates/kiln_ast/src/'
# F1
sub(S+'static_init_facts.rs','''            || self.ast.decls.get(d).ty().is_none_or(|t| self.is_dependent_type(t))
        {
            return false;
        }
''','''            || self.ast.decls.get(d).ty().is_none_or(|t| self.is_dependent_type(t))
            || self.is_retired_static(d)
        {
            return false;
        }
''')
sub(S+'static_init_facts.rs','''    /// Records the fact of definition `d` on the declaration holding its
''','''    /// Whether `d`, a definition of static or thread storage duration, is
    /// retired (spec/ast.md §5.1): a reference that sema made and that has
    /// no initializer. The only such variables sema retires are the
    /// `static constexpr auto&&` of an abandoned destructuring and the
    /// references that hold its bindings. The type tells them from the
    /// object of an anonymous union, which sema makes too, which has no
    /// initializer when its default initialization does nothing, and which
    /// code generation emits; a reference that a statement declares always
    /// has one ([dcl.init.ref]/3).
    fn is_retired_static(&self, d: DeclId) -> bool {
        let decls = &self.ast.decls;
        decls.var(d).is_some_and(|v| v.init.is_none())
            && decls.get(d).ty().is_some_and(|t| self.ast.types.is_reference(t))
            && decls.var_is_synthesized(d)
    }

    /// Records the fact of definition `d` on the declaration holding its
''')
# F4 ast
sub(A+'odr_uses.rs','''    /// Records that the body of `unit` (a pattern function, as the
''','''    /// Forgets every record of `first`, a variable that sema made for a
    /// computation of its own and retires
    /// ([`crate::decl::DeclArena::retire_init`]): the query answers for it
    /// as for a variable nothing names.
    pub fn forget(&mut self, first: DeclId) {
        let Some(row) = self.rows.remove(&first) else { return };
        self.forget_derived();
        if row.pattern.is_some() {
            self.patterns.retain(|p| p.entity != first);
            self.pattern_seen.retain(|&(e, _)| e != first);
            self.implicit_sites.retain(|&(e, _)| e != first);
        }
    }

    /// The entities the records name, some more than once, in no fixed
    /// order: those with a record, a mark in a default member initializer
    /// or a declared-from edge, and the holders.
    pub(crate) fn named(&self) -> impl Iterator<Item = DeclId> + '_ {
        let holders = |r: &Row| {
            [r.witness, r.pattern].into_iter().flatten().filter_map(|w: OdrWitness| w.holder)
        };
        self.rows
            .iter()
            .flat_map(move |(&d, r)| std::iter::once(d).chain(holders(r)))
            .chain(self.dmi.iter().map(|m| m.entity))
            .chain(self.decl_edges.iter().flat_map(|&(i, p)| [i, p]))
    }

    /// Records that the body of `unit` (a pattern function, as the
''')
sub(A+'held.rs','''                faults.push(HeldVarFault::Recorded(d));
            }
        }
    }
''','''                faults.push(HeldVarFault::Recorded(d));
            }
        }
        let used: HashSet<DeclId> = self.odr_uses.named().filter(|&d| apart(d)).collect();
        faults.extend(used.into_iter().map(HeldVarFault::Recorded));
    }
''')
sub(A+'held.rs','''    /// by a constant or a written-reference record.
''','''    /// by a constant, a written-reference record or an odr-use record.
''')
# F4 sema
sub(S+'expansion.rs','''    /// Retires those of `vars`, variables sema made that no statement
    /// names, that still have an initializer
    /// ([`kiln_ast::decl::DeclArena::retire_init`]; spec/ast.md §5.1).
    pub(crate) fn retire_vars(&mut self, vars: &[DeclId]) {
        for &v in vars {
''','''    /// Retires `vars`, variables sema made that no statement names: those
    /// that still have an initializer lose it
    /// ([`kiln_ast::decl::DeclArena::retire_init`]; spec/ast.md §5.1), and
    /// the odr-use records of all of them go, with the uses that still
    /// wait for the end of a full-expression.
    pub(crate) fn retire_vars(&mut self, vars: &[DeclId]) {
        self.forget_odr_uses(vars);
        for &v in vars {
''')
sub(S+'odr_uses.rs','''    /// Records every variable pattern witness still queued (at the end
''','''    /// Forgets every odr-use of `vars`, local variables sema retires: the
    /// records made, and the uses queued for the end of a full-expression.
    /// An expression built to count an expansion statement's elements is no
    /// full-expression, so the uses in it are queued until the next one.
    pub(crate) fn forget_odr_uses(&mut self, vars: &[DeclId]) {
        let exprs = &self.ast.exprs;
        let (implicit, at_build) = (&mut self.odr_implicit_refs, &mut self.ref_odr_at_build);
        self.pending_odr.retain(|&r| {
            let keep = !vars.contains(&exprs.decl(r));
            if !keep {
                implicit.remove(&r);
                at_build.remove(&r);
            }
            keep
        });
        self.odr_pattern_vars.retain(|q| !vars.contains(&q.d));
        if self.ast.odr_uses.is_on() {
            for &v in vars {
                self.ast.odr_uses.forget(v);
            }
        }
    }

    /// Records every variable pattern witness still queued (at the end
''')
# idx split
sub(S+'expansion.rs','''        let idx_var = self.expansion_var("__idx", idx_ty, RangeBind::Runtime, colon);
        let idx_decl_ref''','''        let idx_var = self.expansion_var("__idx", idx_ty, RangeBind::Runtime, colon);
        let r = self.count_by_index(idx_var, (b_step, e_step), c0, diff, colon);
        self.retire_vars(&[idx_var]);
        r
    }

    /// The count from `i == 1` on with one test, `begin-expr + idx_var !=
    /// end-expr` (`ends`), evaluated for each value of `idx_var`; `c0` is
    /// the test of `i == 0`.
    fn count_by_index(
        &mut self,
        idx_var: DeclId,
        ends: (ExprId, ExprId),
        c0: ExprId,
        diff: QualType,
        colon: Loc,
    ) -> Option<Counted> {
        let counted = |n, probes| Counted { n, form: ExpansionCount::Compared, probes };
        let (b_step, e_step) = ends;
        let idx_ty = conv::strip_cv(self, diff);
        let idx_decl_ref''')
# note_eval_loops
sub(S+'meta/iterate.rs','''                debug_assert!(five.iter().all(Option::is_some), "a complete range-based for");
                es.extend(five.iter().flatten());
''','''                let [Some(begin), Some(end), Some(cond), Some(inc), Some(elem)] = five else {
                    debug_assert!(false, "a complete range-based for");
                    return;
                };
                es.extend([begin, end, cond, inc, elem]);
''')
# F6
