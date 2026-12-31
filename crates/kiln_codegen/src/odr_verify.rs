//! The odr-use check against the module, V2 of `KILN_VERIFY_ODR_USES`
//! (spec/ast.md §29.6.10; `CodegenOptions::verify_odr_uses`).
//!
//! At the end of the module, every function created for a declaration
//! (including constructor and destructor variants) and every global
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
use kiln_ast::decl::DeclFlags;
use kiln_ast::names::OverloadedOperator as Op;
use kiln_ast::odr_uses::OdrUseState;
use kiln_diag::{Diag, DiagId};
use kiln_llvm::{Linkage, Value};
use kiln_source::Span;

use crate::module::Cg;

impl Cg<'_> {
    /// Check the premise of sema's held-check decision, independently
    /// of odr-use recording. A derived pattern witness can answer Used
    /// even when the instantiation never set the use mark. Exclude the
    /// same functions that cannot be referrers in `unused_referrers`.
    pub(crate) fn verify_use_marks(&mut self) {
        let ast = self.ast;
        let em = self.em();
        let functions = self.fns.keys().copied();
        let structors = self.sfns.keys().map(|&(d, _)| d);
        let mut missing = Vec::new();
        for first in functions.chain(structors) {
            if ast.instantiated_from(first).is_some()
                && !ast.decls.function(first).is_some_and(|x| x.spec.is_virtual())
                && !matches!(
                    ast.decls.get(first).name().as_operator(),
                    Some(Op::New | Op::ArrayNew | Op::Delete | Op::ArrayDelete)
                )
                && !ast.redecls_of(first).any(|d| ast.decls.get(d).has(DeclFlags::USED))
                && matches!(em.function(first), Emission::OnUse(_))
            {
                missing.push(first);
            }
        }
        missing.sort_unstable_by_key(|d| d.index());
        missing.dedup();
        for d in missing {
            let name = kiln_ast::dump::AstNames::new(ast).decl_key(d);
            let msg = format!("'{name}' has a function symbol but no use mark");
            let at = Span::empty(ast.decls.get(d).loc());
            self.diags.push(Diag::new(DiagId::drv_verify_odr_uses, at).arg(msg));
        }
    }

    /// Pushes one error `drv_verify_odr_uses` per fault (module comment),
    /// in declaration order.
    pub(crate) fn verify_odr_uses(&mut self) {
        let ast = self.ast;
        if !ast.odr_uses.is_on() {
            return;
        }
        let em = self.em();
        let not_used = |d: DeclId| ast.odr_use(d).is_some_and(|a| a.state == OdrUseState::NotUsed);
        let mut faults: Vec<(DeclId, &'static str)> = Vec::new();
        let functions = self.fns.iter().map(|(&first, &f)| (first, f));
        let structors = self.sfns.iter().filter_map(|(&(first, _), &(value, f))| {
            (value == Value::func(f)).then_some((first, f))
        });
        for (first, f) in functions.chain(structors) {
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
            let local =
                ast.decls.get(first).ctx().is_some_and(|c| ast.decls.get(c).kind().is_function());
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
        // Several ABI variants can report the same missing use.
        faults.dedup();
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_abi::mangle::Structor;
    use kiln_abi::{Arch, Target};
    use kiln_ast::QualType;
    use kiln_ast::decl::DeclKind;
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
    use kiln_source::SourceManager;
    use kiln_source::symbol::Interner;

    use super::Cg;
    use crate::{CodegenOptions, fold};

    /// Manufacture symbols for two unused members. The destructor has
    /// two ABI variants but only one missing mark. No odr-use records
    /// are needed for the independent check.
    #[test]
    fn use_marks_cover_functions_and_both_destructor_variants() {
        let sm = SourceManager::new();
        let src = "template<class T> struct A { ~A() {} static void f() {} };
                   static_assert(sizeof(A<int>) > 0);";
        let file = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let mut tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            target.clone(),
            &ParseOptions::default(),
            ConstexprLimits::default(),
        );
        assert!(sink.take().is_empty());
        let ast = &mut tu.ast;
        let folds = fold::prepass(ast, &mut tu.oven, &target, false);
        let void_ptr = ast.types.pointer_to(QualType::VOID);
        let member = |kind| {
            ast.decls
                .ids()
                .find(|&d| ast.decls.get(d).kind() == kind && ast.instantiated_from(d).is_some())
                .unwrap()
        };
        let dtor = member(DeclKind::CXXDestructor);
        let method = member(DeclKind::CXXMethod);
        for (verify_use_marks, verify_odr_uses) in [(true, false), (false, true), (false, false)] {
            let opts =
                CodegenOptions { verify_odr_uses, verify_use_marks, ..CodegenOptions::default() };
            let mut cg = Cg::new(ast, &folds, &target, &opts, void_ptr);
            cg.get_fn(method).unwrap();
            cg.declare_structor(dtor, Structor::Base).unwrap();
            cg.declare_structor(dtor, Structor::Complete).unwrap();
            let (module, diags, _, _) = cg.run_with_stats();
            module.unwrap();
            let faults: Vec<_> = diags.iter().map(kiln_diag::Diag::message).collect();
            if verify_use_marks || verify_odr_uses {
                assert_eq!(faults.len(), 2, "{faults:?}");
                assert!(faults[0].contains("~A") && faults[1].contains("::f"), "{faults:?}");
                assert!(faults.iter().all(|m| m.contains("no use mark")));
            } else {
                assert!(faults.is_empty(), "{faults:?}");
            }
        }
    }
}
