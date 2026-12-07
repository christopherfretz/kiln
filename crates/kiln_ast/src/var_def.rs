//! Whether a variable declaration is a definition ([basic.def]/2), on the
//! finished unit (spec/ast.md §29.1; WP-3851). Sema, the constant
//! evaluator's notes and tooling clients share this one implementation.

use crate::Ast;
use crate::decl::{DeclKind, VarStorage};
use crate::ids::DeclId;

impl Ast {
    /// Whether variable `v` is a static data member declared in its class
    /// (its semantic context is a class and its lexical context the same
    /// class), as opposed to an out-of-class redeclaration.
    pub fn is_in_class_static(&self, v: DeclId) -> bool {
        let Some(ctx) = self.decls.get(v).ctx() else { return false };
        self.decls.get(ctx).kind() == DeclKind::CXXRecord
            && self.decls.lexical_ctx(v).is_some_and(|l| self.first(l) == self.first(ctx))
    }

    /// Whether `v`, without an initializer and outside its class,
    /// redeclares a static data member whose in-class declaration is
    /// `inline` and `constexpr` ([depr.static.constexpr]).
    pub fn redundant_constexpr_member_redecl(&self, v: DeclId) -> bool {
        let first = self.first(v);
        first != v
            && self.decls.var(v).is_some_and(|x| x.init.is_none())
            && self.is_in_class_static(first)
            && self.decls.var(first).is_some_and(|x| x.spec.is_inline() && x.spec.is_constexpr())
    }

    /// Whether variable declaration `v` is a definition ([basic.def]/2;
    /// clang `VarDecl::isThisDeclarationADefinition`, a tentative
    /// definition counting as a definition). False for a declaration that
    /// is not a variable.
    ///
    /// - A static data member declared in its class is a definition only
    ///   when `inline` (`constexpr` implies `inline`; /2.4).
    /// - An out-of-class redeclaration without an initializer of a static
    ///   data member defined in its class with `constexpr` is not (/2.5,
    ///   [depr.static.constexpr]).
    /// - An explicit specialization of a static data member without an
    ///   initializer is not ([temp.expl.spec]/14).
    /// - `extern` (or the declaration directly in a braceless
    ///   `extern "C"`, [dcl.link]/8) without an initializer is not, unless
    ///   that declaration itself carries `selectany` (clang; WP-1745).
    /// - Every other variable declaration is, including a C file-scope
    ///   tentative definition (C [6.9.2]/2) and a block-scope variable.
    pub fn is_var_definition(&self, v: DeclId) -> bool {
        if self.is_in_class_static(v) {
            return self.decls.var(v).is_some_and(|x| x.spec.is_inline());
        }
        if self.redundant_constexpr_member_redecl(v) {
            return false;
        }
        if self.is_member_spec_declaration(v) {
            return false;
        }
        if self.decls.get(v).misc().expl_inst_directive() {
            return false;
        }
        let ext = |x: &crate::decl::VarData| {
            (x.spec.storage() == VarStorage::Extern || self.decls.is_single_line_linkage(v))
                && !self.has_own_selectany(v)
        };
        self.decls.var(v).is_some_and(|x| !ext(x) || x.init.is_some())
    }

    /// Whether local variable `d` has static or thread storage duration
    /// (a function-local `static` or `thread_local`; [basic.stc.thread]/1:
    /// block-scope `thread_local` without `extern` implies `static`).
    pub fn is_static_local(&self, d: DeclId) -> bool {
        self.is_function_local(d)
            && self.decls.var(d).is_some_and(|v| {
                v.spec.storage() == VarStorage::Static
                    || (v.spec.storage() == VarStorage::None
                        && v.spec.tls() != crate::decl::TlsKind::None)
            })
    }

    /// Whether `d` is declared in a function body: its semantic contexts
    /// reach a function before a namespace or the translation unit.
    pub fn is_function_local(&self, d: DeclId) -> bool {
        let mut c = self.decls.get(d).ctx();
        while let Some(x) = c {
            match self.decls.get(x).kind() {
                k if k.is_function() => return true,
                DeclKind::TranslationUnit | DeclKind::Namespace => return false,
                _ => c = self.decls.get(x).ctx(),
            }
        }
        false
    }
}
