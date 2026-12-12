//! The odr-use check against the module, V2 of `KILN_VERIFY_ODR_USES`
//! (spec/ast.md §29.6.10; `CodegenOptions::verify_odr_uses`).
//!
//! At the end of the module, every function that [`Cg::get_fn`] created
//! for a declaration and every global variable it created for a
//! variable is checked when the module only declares it (the object file
//! refers to the symbol), or defines it because the unit used it: a
//! function whose emission is `OnUse` (spec/abi.md "Emission query"),
//! a variable with discardable linkage (`linkonce_odr`,
//! `available_externally`). Such an entity must not answer `NotUsed`.
//!
//! Exempt by construction: builtins and library builtins, runtime
//! functions and the ABI's own objects (guard variables, vtables, type
//! information, thunks), which have no declaration of the unit, and
//! definitions emitted whether used or not (`Always`, `retained`, a
//! variable with GNU `used` or `retain`, a variable clang
//! `DeclMustBeEmitted` keeps for its initialization or destruction, a
//! symbol an `alias` or `ifunc` names), and variables usable in constant
//! expressions ([expr.const]/4 by form: `constexpr`, a `const`
//! non-volatile integral or enumeration, a reference), whose named uses
//! that are not odr-uses code generation still emits as references to
//! the variable, as clang does (`vt<int>.v`, `S<T>::r[1]`). Not
//! checked: variables with internal linkage and block-scope statics,
//! whose definitions code generation emits with their initialization
//! whether or not anything names them.

use kiln_abi::emission::Emission;
use kiln_ast::DeclId;
use kiln_ast::odr_uses::OdrUseState;
use kiln_diag::{Diag, DiagId};
use kiln_llvm::{Linkage, Value};
use kiln_source::Span;

use crate::module::Cg;

impl Cg<'_> {
    /// Pushes one error `drv_verify_odr_uses` per fault (module comment),
    /// in declaration order.
    pub(crate) fn verify_odr_uses(&mut self) {
        let ast = self.ast;
        if !ast.odr_uses.is_on() {
            return;
        }
        let em = self.em();
        let not_used =
            |d: DeclId| ast.odr_use(d).is_some_and(|a| a.state == OdrUseState::NotUsed);
        let mut faults: Vec<(DeclId, &'static str)> = Vec::new();
        for (&first, &f) in &self.fns {
            if self.m.resolve(Value::func(f)) != Value::func(f)
                || ast.decls.builtin_id(first).is_some()
                || ast.decls.lib_builtin(first).is_some()
                || !not_used(first)
            {
                continue;
            }
            if self.alias.named.contains(self.m.func(f).name()) {
                continue;
            }
            if self.m.func(f).is_declaration() {
                faults.push((first, "declared by the module"));
            } else if matches!(em.function(first), Emission::OnUse(_)) && !em.retained(first) {
                faults.push((first, "defined by the module on use"));
            }
        }
        for (&first, &g) in &self.gvars {
            if self.m.resolve(Value::global(g)) != Value::global(g) || !not_used(first) {
                continue;
            }
            let local = ast
                .decls
                .get(first)
                .ctx()
                .is_some_and(|c| ast.decls.get(c).kind().is_function());
            if self.m.is_declaration_value(Value::global(g)) {
                faults.push((first, "declared by the module"));
            } else if !local
                && !self.alias.named.contains(self.m.global(g).name())
                && !self.constant_usable_form(first)
                && !self.var_must_emit(first)
                && !em.has_fn_attr(first, kiln_ast::attr::AttrKind::USED)
                && !em.has_fn_attr(first, kiln_ast::attr::AttrKind::RETAIN)
                && matches!(
                    self.m.global(g).linkage,
                    Linkage::LinkOnceOdr | Linkage::AvailableExternally
                )
            {
                faults.push((first, "defined by the module on use"));
            }
        }
        faults.sort_unstable_by_key(|&(d, _)| d.index());
        for (d, how) in faults {
            let msg = format!("V2: '{}' is {how} but answers not-used", self.qualified_name(d));
            let at = Span::empty(ast.decls.get(d).loc());
            self.diags.push(Diag::new(DiagId::drv_verify_odr_uses, at).arg(msg));
        }
    }

    /// Whether variable `first` has the form of a variable usable in
    /// constant expressions ([expr.const]/4): `constexpr` on a
    /// declaration, a `const` non-volatile integral or enumeration type,
    /// or a reference (module comment).
    fn constant_usable_form(&self, first: DeclId) -> bool {
        let ast = self.ast;
        if ast.redecls_of(first).any(|r| ast.decls.var(r).is_some_and(|v| v.spec.is_constexpr())) {
            return true;
        }
        let Some(ty) = ast.decls.get(first).ty() else { return false };
        let quals = ast.types.effective_quals(ty);
        ast.types.is_reference(ty)
            || (quals.is_const()
                && !quals.is_volatile()
                && (ast.types.is_integral(ty)
                    || matches!(ast.types.canonical_view(ty), kiln_ast::types::TypeView::Enum(_))))
    }
}
