//! Functions and variables odr-used but never defined (clang
//! `UndefinedButUsed`, `getUndefinedButUsed` and `checkUndefinedButUsed`,
//! spec/sema.md "Undefined but used entities").
//!
//! [basic.def.odr]/11 requires a definition of every odr-used non-inline
//! function or variable somewhere in the program, and of an inline one in
//! every translation unit that odr-uses it. When no other translation unit
//! can supply it, the program is ill-formed. At the end of the translation
//! unit, after the pending instantiations and only when no error occurred,
//! each entity still undefined is diagnosed at its first declaration, in
//! the order of the first uses, each with a "used here" note at that use:
//! - one with external linkage whose type has no linkage or internal
//!   linkage ([basic.link]/8, a lambda, local or unnamed-namespace class in
//!   its signature) is an error (clang `err_undefined_internal_type`);
//! - one that is not externally visible (internal linkage, or a
//!   specialization or member taking internal linkage from a template
//!   argument or its class) is `-Wundefined-internal`;
//! - an inline function is `-Wundefined-inline`, an inline variable an
//!   error (clang `err_undefined_inline_var`).

use kiln_abi::mangle;
use kiln_ast::DeclId;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, Defaulted};
use kiln_diag::DiagId;
use kiln_source::Loc;

use crate::Sema;

/// What [`Sema::undefined_used_kind`] found to say about an entity.
enum Undefined {
    /// External linkage, a type without (external) linkage: an error.
    NoLinkageType,
    /// Not externally visible: `-Wundefined-internal`.
    Internal,
    /// An inline function: `-Wundefined-inline`.
    InlineFunction,
    /// An inline variable: an error.
    InlineVar,
}

impl Sema<'_, '_> {
    /// The odr-use of function or variable `d` at `loc` (clang
    /// `MarkFunctionReferenced` / `MarkVarDeclODRUsed`): its first use
    /// while it is undefined is remembered for the end of the translation
    /// unit. Whether it needs a diagnostic is decided there, so a later
    /// definition or instantiation is seen.
    pub(crate) fn note_undefined_use(&mut self, d: DeclId, loc: Loc) {
        if self.in_template() || self.in_unevaluated() {
            return;
        }
        let first = self.ast.first(d);
        if self.entity_defined(first) {
            return;
        }
        // A default argument is potentially evaluated only where a call
        // uses it (clang's `PotentiallyEvaluatedIfUsed` context): the use
        // is recorded with the argument and noted by
        // [`Sema::queue_default_arg_uses`].
        if self.defer_default_use(d, loc) {
            return;
        }
        if self.undefined_used_seen.insert(first) {
            self.undefined_used.push((first, loc));
        }
    }

    /// Whether function or variable `first` has a definition (a deleted
    /// or defaulted function counts, as in clang `FunctionDecl::isDefined`),
    /// or is a retired variable (spec/ast.md §5.1), which needs none: in a
    /// local class it would pass for a static data member.
    /// A builtin alias (`__clang_arm_builtin_alias`, WP-810) is a builtin:
    /// clang never notes its use (`getBuiltinID` is nonzero).
    fn entity_defined(&self, first: DeclId) -> bool {
        match self.ast.decls.get(first).kind() {
            DeclKind::Var => {
                self.ast.decls.var_is_retired(first)
                    || self.ast.redecls_of(first).any(|r| self.ast.is_var_definition(r))
            }
            k if k.is_function() => {
                self.ast.definition(first).is_some()
                    || self.inst.stack.frames.iter().any(|fr| {
                        matches!(
                            fr.kind,
                            crate::templ::stack::FrameKind::FunctionSpec
                                | crate::templ::stack::FrameKind::MemberFunction
                        ) && self.ast.first(fr.entity) == first
                    })
                    || self.ast.builtin_alias(first).is_some()
                    || self.ast.redecls_of(first).any(|r| {
                        self.ast.decls.function(r).is_some_and(|x| {
                            x.spec.defaulted() != Defaulted::No || x.spec.is_deleted()
                        })
                    })
            }
            _ => true,
        }
    }

    /// clang `checkUndefinedButUsed`, at the end of the translation unit.
    pub(crate) fn diagnose_undefined_used(&mut self) {
        let list = std::mem::take(&mut self.undefined_used);
        self.undefined_used_seen.clear();
        if list.is_empty() || self.diags.error_count() > 0 {
            return;
        }
        for (d, use_loc) in list {
            let Some(kind) = self.undefined_used_kind(d) else { continue };
            let n = *self.ast.decls.get(d);
            let is_var = u8::from(n.kind() == DeclKind::Var);
            let name = match self.ast.spec_info(d) {
                Some((_, i)) if n.kind().is_function() => {
                    self.function_spec_name(d, i.template, i.args)
                }
                Some((_, i)) => self.spec_decl_name(i.template, i.args),
                _ => self.qualified_decl_name(d),
            };
            let loc = if n.kind() == DeclKind::Var
                && self.ast.member_spec_info(d).is_some_and(|(_, m)| {
                    m.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
                }) {
                self.ast
                    .redecls_of(d)
                    .filter(|&r| !self.ast.is_in_class_static(r))
                    .last()
                    .map_or(n.loc(), |r| self.ast.decls.get(r).loc())
            } else {
                n.loc()
            };
            let msg = match kind {
                Undefined::NoLinkageType => {
                    self.diag(DiagId::sema_undefined_internal_type, loc).arg(is_var).arg(name)
                }
                Undefined::Internal => {
                    self.diag(DiagId::sema_undefined_internal, loc).arg(is_var).arg(name)
                }
                Undefined::InlineFunction if self.ast.templates.skipped_check(d).is_some() => {
                    continue;
                }
                Undefined::InlineFunction => {
                    self.diag(DiagId::sema_undefined_inline, loc).arg(name)
                }
                Undefined::InlineVar => self.diag(DiagId::sema_undefined_inline_var, loc).arg(name),
            };
            // Each specialization of one template is diagnosed at the
            // template's location.
            let msg = msg.allow_duplicate().with_note(self.diag(DiagId::note_used_here, use_loc));
            // The declaration and its first use as written (spec/diag.md
            // §10.6: the other uses are the rows whose entity is `d`).
            let msg = self.about(msg, kiln_diag::SubjectRole::Declaration, loc, Some(d));
            let msg = self.about_name(msg, kiln_diag::SubjectRole::Use, use_loc, Some(d), n.name());
            self.emit(msg);
        }
    }

    /// Whether `d` is declared in namespace `::std` or a namespace nested
    /// in it.
    fn in_std_tree(&self, d: DeclId) -> bool {
        let std = self.intern("std");
        let mut c = self.ast.decls.get(d).ctx();
        for _ in 0..64 {
            let Some(ns) = c.map(|x| self.ast.redecl_context(x)) else { return false };
            if self.kind_of(ns) == DeclKind::TranslationUnit {
                return false;
            }
            let parent = self.ast.decls.get(ns).ctx().map(|p| self.ast.redecl_context(p));
            if self.kind_of(ns) == DeclKind::Namespace
                && self.ast.decls.get(ns).name().as_ident() == Some(std)
                && parent.is_some_and(|p| self.kind_of(p) == DeclKind::TranslationUnit)
            {
                return true;
            }
            c = parent;
        }
        false
    }

    /// clang `getUndefinedButUsed` and the classification of
    /// `checkUndefinedButUsed` for first declaration `d`.
    fn undefined_used_kind(&self, d: DeclId) -> Option<Undefined> {
        let n = *self.ast.decls.get(d);
        let kind = n.kind();
        let is_var = kind == DeclKind::Var;
        if (!is_var && !kind.is_function()) || kind == DeclKind::CXXDeductionGuide {
            return None;
        }
        let redecls: Vec<DeclId> = self.ast.redecls_of(d).collect();
        if redecls.iter().any(|&r| {
            self.ast.decls.get(r).has(DeclFlags::INVALID)
                || self.find_attr(r, AttrKind::WEAKREF).is_some()
                || self.find_attr(r, AttrKind::ALIAS).is_some()
        }) || self.entity_defined(d)
        {
            return None;
        }
        // A static data member with an in-class initializer is used as a
        // constant without a definition (clang skips it at the use).
        if is_var
            && redecls.iter().any(|&r| self.ast.decls.var(r).is_some_and(|v| v.init.is_some()))
        {
            return None;
        }
        // A pure virtual function is odr-used only by a qualified call
        // ([basic.def.odr]/7); its virtual calls are not uses. kiln does
        // not tell them apart here, so it is never diagnosed.
        if !is_var
            && (self.ast.decls.builtin_id(d).is_some()
                || self.ast.decls.function(d).is_some_and(|x| x.spec.is_pure()))
        {
            return None;
        }
        // The evaluator supplies some library functions declared without
        // a definition (the `std::meta` metafunctions, a `constexpr`
        // `std::uncaught_exceptions`), so nothing in `std` is diagnosed.
        if self.in_std_tree(d) {
            return None;
        }
        self.undefined_used_classification(d)
    }

    /// Whether first declaration `first` is an entity whose undefined odr-use
    /// clang tracks in `UndefinedButUsed`: inline, external with a no-linkage
    /// type, or not externally visible (`mangle::is_internal_symbol`).
    pub(crate) fn undefined_use_tracked(&self, first: DeclId) -> bool {
        self.undefined_used_classification(first).is_some()
    }

    /// Classifies `d` by linkage and inline-ness (the tail of clang's
    /// `checkUndefinedButUsed` / `UndefinedButUsed` tracking).
    fn undefined_used_classification(&self, d: DeclId) -> Option<Undefined> {
        let n = *self.ast.decls.get(d);
        let is_var = n.kind() == DeclKind::Var;
        let inline = if is_var {
            self.ast
                .redecls_of(d)
                .any(|r| self.ast.decls.var(r).is_some_and(|v| v.spec.is_inline()))
        } else {
            self.ast.redecls_of(d).all(|r| self.find_attr(r, AttrKind::GNU_INLINE).is_none())
                && self.ast.redecls_of(d).any(|r| {
                    self.ast.decls.function(r).is_some_and(|x| {
                        x.spec.is_inline()
                            || x.spec.implicit_inline()
                            || x.spec.constexpr_kind() != ConstexprKind::None
                    })
                })
        };
        // clang `isExternalWithNoLinkageType`: external formal linkage, not
        // `extern "C"`, and a type without external linkage
        // ([basic.link]/15: a class template specialization has linkage
        // whatever its arguments, so `extern W<T> v;` instantiated with a
        // local `T` is not this error but `-Wundefined-internal` below).
        if !mangle::has_internal_linkage(&self.ast, d)
            && !mangle::is_extern_c(&self.ast, d)
            && n.ty().is_some_and(|t| !mangle::type_has_external_linkage(&self.ast, t))
        {
            return Some(Undefined::NoLinkageType);
        }
        if mangle::is_internal_symbol(&self.ast, d) {
            return Some(Undefined::Internal);
        }
        match (inline, is_var) {
            (true, false) => Some(Undefined::InlineFunction),
            (true, true) => Some(Undefined::InlineVar),
            _ => None,
        }
    }
}
