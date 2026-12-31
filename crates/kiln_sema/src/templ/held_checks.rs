//! A held assertion may be left uninstantiated only if nothing emitted
//! can name it. Read the final marks of its direct referrers. How a
//! referrer's body came to be instantiated does not enter the proof.

use kiln_abi::emission::{Emission, EmissionOpts, Emit, OnUse};
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::DeclFlags;
use kiln_ast::modules::UnitKind;
use kiln_ast::names::OverloadedOperator as Op;
use kiln_ast::templates::SkippedCheck;
use kiln_ast::{DeclId, QualType};
use kiln_source::{Loc, fx::FxHashMap};

use crate::Sema;
use crate::class::is_virtual;

impl Sema<'_, '_> {
    fn unused_referrers(&self, f: DeclId) -> Result<(), &'static str> {
        let ast = &self.ast;
        let h = self.inst.stack.held(f).ok_or("not held")?;
        if h.unconditional || h.referrers.is_empty() {
            return Err("unconditional request");
        }
        if ast.definition(f).is_some() {
            return Err("already defined");
        }
        if ast.modules.units.first().is_some_and(|u| u.kind != UnitKind::NonModule) {
            return Err("module");
        }
        // The arena keeps the set of attribute kinds as they are added.
        if ast.attrs.has_kind(AttrKind::ALIAS) || ast.attrs.has_kind(AttrKind::IFUNC) {
            return Err("alias or ifunc");
        }
        let opts = EmissionOpts { c: false, gnu89_inline: false, clang_compat: self.clang_compat };
        let emit = Emit::new(ast, opts);
        if is_virtual(ast, f) || emit.function(f) != Emission::OnUse(OnUse::ImplicitInstantiation) {
            return Err("leaf emission");
        }
        for &r in &h.referrers {
            if ast.redecls_of(r).any(|d| ast.decls.get(d).has(DeclFlags::USED)) {
                return Err("used referrer");
            }
            // The codegen audit (verify_use_marks) checks precisely
            // the on-use instantiations allowed as referrers here.
            // Virtual dispatch can request a symbol through a vtable.
            // Allocation and deallocation can be selected implicitly.
            if ast.instantiated_from(r).is_none()
                || is_virtual(ast, r)
                || matches!(
                    ast.decls.get(r).name().as_operator(),
                    Some(Op::New | Op::ArrayNew | Op::Delete | Op::ArrayDelete)
                )
                || !matches!(emit.function(r), Emission::OnUse(_))
            {
                return Err("referrer emission");
            }
        }
        Ok(())
    }

    pub(super) fn held_check_can_stay(&mut self, f: DeclId) -> Option<(Loc, QualType)> {
        match self
            .unused_referrers(f)
            .and_then(|()| self.incomplete_operand(f).ok_or("class complete"))
        {
            Ok(operand) => Some(operand),
            Err(reason) => {
                #[cfg(not(debug_assertions))]
                let _ = reason;
                #[cfg(debug_assertions)]
                self.trace_held_constexpr(f, &format!("kept {reason}"));
                None
            }
        }
    }

    /// Later instantiations can mark a formerly unused function. Put all
    /// newly required checks back in order and drain again before publishing.
    pub(super) fn finish_held_checks(&mut self) -> bool {
        if self.inst.held_back.is_empty() {
            return true;
        }
        let mut checks = FxHashMap::default();
        for p in std::mem::take(&mut self.inst.held_back) {
            let f = p.decl;
            if let Some((at, ty)) = self.held_check_can_stay(f) {
                self.inst.held_back.push(p);
                let h = self.inst.stack.held(f).unwrap();
                checks.insert(
                    self.ast.first(f),
                    SkippedCheck {
                        at,
                        ty: self.ty_arg(ty),
                        request: h.at,
                        referrers: h.referrers.clone(),
                    },
                );
            } else {
                self.inst.pending.push_back(p);
            }
        }
        if !self.inst.pending.is_empty() {
            return false;
        }
        #[cfg(debug_assertions)]
        if std::env::var_os("KILN_TRACE_HELD_CONSTEXPR").is_some() {
            for p in &self.inst.held_back {
                let names = checks[&self.ast.first(p.decl)]
                    .referrers
                    .iter()
                    .map(|&r| self.qualified_decl_name(r))
                    .collect::<Vec<_>>();
                self.trace_held_constexpr(p.decl, &format!("skipped {}", names.join(", ")));
            }
        }
        self.inst.held_back.clear();
        self.ast.templates.set_skipped_checks(checks);
        true
    }
}
