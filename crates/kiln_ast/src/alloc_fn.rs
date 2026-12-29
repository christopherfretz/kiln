//! Global allocation and deallocation functions as clang classifies them
//! (`isReplaceableGlobalAllocationFunction`,
//! `isReservedGlobalPlacementOperator`; [new.delete]): shared by code
//! generation and the visibility query (spec/ast.md §29.3; WP-3851).

use crate::Ast;
use crate::decl::{DeclKind, builtin};
use crate::ids::{DeclId, ExprId, QualType, TypeId};
use crate::names::{DeclName, OverloadedOperator};
use crate::types::TypeView;

/// What clang knows about a global allocation or deallocation function.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent facts, as clang's predicates")]
pub struct GlobalAllocFn {
    /// `operator new` / `operator new[]`.
    pub is_new: bool,
    /// A replaceable global allocation or deallocation function
    /// ([new.delete.single], [new.delete.array]).
    pub replaceable: bool,
    /// The reserved placement form `(size_t, void*)` / `(void*, void*)`.
    pub reserved: bool,
    /// Replaceable, with a `const std::nothrow_t&` parameter.
    pub nothrow_t: bool,
    /// Replaceable, with a `std::align_val_t` parameter at this index.
    pub align_param: Option<usize>,
}

impl Ast {
    /// Whether context `c` is the translation unit, directly or through
    /// linkage specifications.
    fn is_tu_level_ctx(&self, mut c: DeclId) -> bool {
        loop {
            let n = self.decls.get(c);
            match n.kind() {
                DeclKind::TranslationUnit => return true,
                DeclKind::LinkageSpec => match n.ctx() {
                    Some(p) => c = p,
                    None => return false,
                },
                _ => return false,
            }
        }
    }

    /// Whether class `d` is `::__cxxabiv1::__fundamental_type_info`: it is
    /// named so, its context is a namespace `__cxxabiv1` and that
    /// namespace's context is the translation unit itself (clang 22's test:
    /// not through an inline namespace, a linkage specification or an
    /// export declaration). Where its vtable is defined, code generation
    /// defines the `type_info` objects of the fundamental types.
    pub fn is_cxxabi_fundamental_type_info(&self, d: DeclId) -> bool {
        let named = |x: DeclId, n: &str| {
            self.decls.get(x).name().as_ident().is_some_and(|s| self.symbols().as_str(s) == n)
        };
        named(d, "__fundamental_type_info")
            && self.decls.get(d).ctx().is_some_and(|ns| {
                self.decls.get(ns).kind() == DeclKind::Namespace
                    && named(ns, "__cxxabiv1")
                    && self
                        .decls
                        .get(ns)
                        .ctx()
                        .is_some_and(|tu| self.decls.get(tu).kind() == DeclKind::TranslationUnit)
            })
    }

    /// Whether `d` is named `name` and declared in namespace `std`
    /// (through inline namespaces), that namespace being declared at the
    /// translation unit directly or through linkage specifications (clang
    /// `isInStdNamespace`; unlike [`Ast::is_std_named`], not through
    /// `export`). Code generation's test.
    pub fn in_std_namespace(&self, d: DeclId, name: &str) -> bool {
        let named = |x: DeclId, n: &str| {
            self.decls.get(x).name().as_ident().is_some_and(|s| self.symbols().as_str(s) == n)
        };
        if !named(d, name) {
            return false;
        }
        let mut ns = self.decls.get(d).ctx();
        while let Some(n) = ns
            && self.decls.namespace(n).is_some_and(crate::decl::NamespaceData::is_inline)
        {
            ns = self.decls.get(n).ctx();
        }
        ns.is_some_and(|n| {
            self.decls.get(n).kind() == DeclKind::Namespace
                && named(n, "std")
                && self.decls.get(n).ctx().is_some_and(|c| self.is_tu_level_ctx(c))
        })
    }

    /// The function that `call`, a call of `__builtin_operator_new` or
    /// `__builtin_operator_delete`, calls: the global allocation or
    /// deallocation function of the type sema gave the callee. `None` for
    /// any other call, and when the unit declares no such function.
    pub fn builtin_allocation_function(&self, call: ExprId) -> Option<DeclId> {
        let op = match self.decls.builtin_id(crate::side_effects::callee_decl(self, call)?)? {
            builtin::OPERATOR_NEW => OverloadedOperator::New,
            builtin::OPERATOR_DELETE => OverloadedOperator::Delete,
            _ => return None,
        };
        let ty = self.exprs.get(self.exprs.callee(call)).ty();
        let ty = self.types.canonical(self.types.pointee(ty).unwrap_or(ty));
        self.lookup_local(self.tu, DeclName::operator(op)).iter().find(|&f| {
            let n = self.decls.get(f);
            n.kind() == DeclKind::Function && n.ty().is_some_and(|t| self.types.canonical(t) == ty)
        })
    }

    /// The allocation-function facts of `d`, if it is a global
    /// `operator new`/`new[]`/`delete`/`delete[]`.
    pub fn global_alloc_fn(&self, d: DeclId) -> Option<GlobalAllocFn> {
        let tys = &self.types;
        let node = self.decls.get(d);
        if node.kind() != DeclKind::Function {
            return None;
        }
        let is_new = match node.name().as_operator()? {
            OverloadedOperator::New | OverloadedOperator::ArrayNew => true,
            OverloadedOperator::Delete | OverloadedOperator::ArrayDelete => false,
            _ => return None,
        };
        if !node.ctx().is_some_and(|c| self.is_tu_level_ctx(c)) {
            return None;
        }
        let proto = *tys.proto(node.ty()?)?;
        let params = tys.params(&proto);
        let variadic = proto.variadic();
        let mut a = GlobalAllocFn { is_new, ..GlobalAllocFn::default() };
        a.reserved = params.len() == 2
            && !variadic
            && tys.canonical(params[1]).quals_bits() == 0
            && matches!(tys.canonical_view(params[1]),
                TypeView::Pointer(pq) if tys.canonical(pq) == QualType::unqual(TypeId::VOID));
        if variadic || params.is_empty() || params.len() > 4 {
            return Some(a);
        }
        if params.len() == 1 {
            a.replaceable = true;
            return Some(a);
        }
        let at = |i: usize| params.get(i).copied();
        let mut i = 1;
        let mut sized = false;
        let size_t = tys.canonical(QualType::unqual(tys.target().size_t));
        if !is_new && at(i).is_some_and(|q| tys.canonical(q) == size_t) {
            sized = true;
            i += 1;
        }
        if at(i).is_some_and(|q| {
            tys.as_enum(q).is_some_and(|e| self.in_std_namespace(e, "align_val_t"))
        }) {
            a.align_param = Some(i);
            i += 1;
        }
        if !sized
            && let Some(q) = at(i)
            && tys.is_reference(q)
        {
            let pt = tys.canonical(tys.pointee(q)?);
            if pt.quals_bits() != 1 {
                return Some(a);
            }
            if tys.as_record(pt).is_some_and(|r| self.in_std_namespace(r, "nothrow_t")) {
                a.nothrow_t = true;
                i += 1;
            }
        }
        if !sized
            && let Some(q) = at(i)
            && let Some(ed) = tys.as_enum(q)
            && self
                .decls
                .get(ed)
                .name()
                .as_ident()
                .is_some_and(|s| self.symbols().as_str(s) == "__hot_cold_t")
        {
            i += 1;
        }
        a.replaceable = i == params.len();
        if !a.replaceable {
            a.nothrow_t = false;
            a.align_param = None;
        }
        Some(a)
    }
}
