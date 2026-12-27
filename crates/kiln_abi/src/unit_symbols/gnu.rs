//! Which declarations `g++` names as kiln does.
//!
//! Kiln has clang's mangler only. g++ is answered for the forms a
//! differential test proves equal for g++ 13, 14 and 16: functions,
//! variables, structors and the static locals of functions, declared in
//! named namespaces and classes, with fundamental, class and enumeration
//! types, pointers and references in their signatures, and specializations
//! over such types. Forms known to differ answer
//! [`Reason::KnownDivergence`], any other [`Reason::NotModelled`].

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{DeclKind, TagKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ArgListId, DeclId, ExprId, NnsId, QualType};
use kiln_ast::names::DeclNameView;
use kiln_ast::types::{ArgView, BuiltinType, Nns, TypeFlags, TypeView};
use kiln_source::fx::FxHashSet;

use super::Reason;
use crate::layout::props;
use crate::mangle;

/// How deep a type is followed.
const DEPTH: u32 = 32;

/// Whether g++ `version` names `d` as kiln does. `apart` are the closure
/// types it is known to number otherwise.
pub(super) fn agrees(
    ast: &Ast,
    version: u32,
    apart: &FxHashSet<DeclId>,
    d: DeclId,
) -> Result<(), Reason> {
    let local = ast.is_static_local(d);
    if !ast.modules.units.is_empty() || (local && ast.lang_c) {
        return Err(Reason::NotModelled);
    }
    if mangle::asm_label_bytes(ast, d).is_some()
        || (!local && mangle::is_unmangled(ast, d) && !mangle::is_regcall_fn(ast, d))
    {
        return Ok(());
    }
    let mut form = Form { ast, version, apart, verdict: None };
    form.entity(d, DEPTH);
    // Entities other units cannot name: g++ 16 marks those of an unnamed
    // namespace. A static local is named after its function.
    let named_after = mangle::enclosing_function(ast, d).filter(|_| local).unwrap_or(d);
    if mangle::is_internal_symbol(ast, named_after) {
        form.fail(Reason::NotModelled);
    }
    form.verdict.map_or(Ok(()), Err)
}

/// Whether g++ derives the names of the guard and the TLS functions of
/// variable `d` from the name kiln does. It mangles a variable with C
/// language linkage for them, its namespace included; clang and kiln write
/// the plain name. The caller refuses an asm label and abi tags.
pub(super) fn derives(
    ast: &Ast,
    version: u32,
    apart: &FxHashSet<DeclId>,
    d: DeclId,
) -> Result<(), Reason> {
    let mut scope = mangle::effective_ctx(ast, d);
    while let Some(c) = scope
        && ast.decls.get(c).kind() == DeclKind::LinkageSpec
    {
        scope = ast.decls.get(c).ctx();
    }
    if mangle::is_extern_c(ast, d)
        && scope.is_none_or(|c| ast.decls.get(c).kind() != DeclKind::TranslationUnit)
    {
        return Err(Reason::KnownDivergence);
    }
    agrees(ast, version, apart, d)
}

/// Whether g++ names the tables and the type descriptor of class `d` as
/// kiln does.
pub(super) fn agrees_class(
    ast: &Ast,
    version: u32,
    apart: &FxHashSet<DeclId>,
    d: DeclId,
) -> Result<(), Reason> {
    if !ast.modules.units.is_empty() {
        return Err(Reason::NotModelled);
    }
    let mut form = Form { ast, version, apart, verdict: None };
    form.entity(d, DEPTH);
    if mangle::class_is_internal(ast, d) {
        form.fail(Reason::NotModelled);
    }
    form.verdict.map_or(Ok(()), Err)
}

/// Whether g++ names the type descriptor of type `q` as kiln does.
pub(super) fn agrees_type(
    ast: &Ast,
    version: u32,
    apart: &FxHashSet<DeclId>,
    q: QualType,
) -> Result<(), Reason> {
    if !ast.modules.units.is_empty() || !mangle::type_externally_visible(ast, q) {
        return Err(Reason::NotModelled);
    }
    let mut form = Form { ast, version, apart, verdict: None };
    form.ty(q, DEPTH);
    form.verdict.map_or(Ok(()), Err)
}

/// Whether g++ names a template parameter object of class type `ty` as
/// kiln does: a class without bases whose members are integers,
/// enumerators and such classes. g++ writes the value of a bit-field with a
/// type of its width (`La1E` for `int a : 3`).
pub(super) fn agrees_object(
    ast: &Ast,
    version: u32,
    apart: &FxHashSet<DeclId>,
    ty: QualType,
) -> Result<(), Reason> {
    let mut left = DEPTH;
    let mut stack = vec![ty];
    while let Some(q) = stack.pop() {
        left = left.checked_sub(1).ok_or(Reason::NotModelled)?;
        match ast.types.canonical_view(q) {
            TypeView::Builtin(b) if b.is_integral() && plain_builtin(b) => {}
            TypeView::Enum(d) => agrees_class(ast, version, apart, d)?,
            TypeView::Record(d) => {
                agrees_class(ast, version, apart, d)?;
                let def = ast.definition(d).ok_or(Reason::NotModelled)?;
                let is_union = ast.decls.record(def).is_none_or(|r| r.tag == TagKind::Union);
                if is_union || ast.decls.bases(def, &ast.lists).next().is_some() {
                    return Err(Reason::NotModelled);
                }
                for m in ast.decls.members(def) {
                    if ast.decls.get(m).kind() == DeclKind::Field {
                        let f = ast.decls.field(m).ok_or(Reason::NotModelled)?;
                        if f.bit_width.is_some() {
                            return Err(Reason::KnownDivergence);
                        }
                        // g++ leaves out an empty one before 16.
                        if props::attrs(ast, m).any(|a| a.kind == AttrKind::NO_UNIQUE_ADDRESS) {
                            return Err(Reason::NotModelled);
                        }
                        stack.push(ast.decls.get(m).ty().ok_or(Reason::NotModelled)?);
                    }
                }
            }
            _ => return Err(Reason::NotModelled),
        }
    }
    Ok(())
}

/// The walk of a declaration's name.
struct Form<'a> {
    ast: &'a Ast,
    version: u32,
    apart: &'a FxHashSet<DeclId>,
    verdict: Option<Reason>,
}

impl Form<'_> {
    /// Records that the name is not known to agree; that it is known to
    /// differ says more.
    fn fail(&mut self, r: Reason) {
        if self.verdict != Some(Reason::KnownDivergence) {
            self.verdict = Some(r);
        }
    }

    /// The name and the scopes of `d`.
    fn entity(&mut self, d: DeclId, depth: u32) {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return self.fail(Reason::NotModelled) };
        let first = ast.first(d);
        let kind = ast.decls.get(first).kind();
        if ast.closure_lambda(first).is_some() {
            return self.closure(first, depth);
        }
        let named = match ast.names.view(ast.decls.get(first).name()) {
            DeclNameView::Identifier(_) | DeclNameView::Destructor(_) => true,
            DeclNameView::Operator(_) => kind.is_function(),
            DeclNameView::Constructor(_) => ast.decls.inherited_ctor(first).is_none(),
            _ => false,
        };
        if !named || mangle::abi_tags(ast, first).is_some() {
            self.fail(Reason::NotModelled);
        }
        if let Some((_, s)) = ast.spec_info(first) {
            self.constrained(s.template);
            if mangle::template_pattern_is_internal(ast, s.template) {
                // clang marks the explicit specializations of an internal
                // template with `L` too, g++ does not.
                self.fail(Reason::KnownDivergence);
            }
            self.args(s.args, depth);
        }
        if mangle::is_function_kind(kind) {
            self.signature(first, depth);
        } else if let Some(t) = ast.decls.get(first).ty()
            && matches!(kind, DeclKind::Var | DeclKind::VarTemplateSpecialization)
        {
            self.unnamed_type(t, depth);
        }
        match mangle::effective_ctx(ast, first) {
            Some(c) => self.scope(first, c, depth),
            None => self.fail(Reason::NotModelled),
        }
    }

    /// Scope `c` of `d`.
    fn scope(&mut self, d: DeclId, c: DeclId, depth: u32) {
        let ast = self.ast;
        match ast.decls.get(c).kind() {
            DeclKind::TranslationUnit => {}
            DeclKind::LinkageSpec => match ast.decls.get(c).ctx() {
                Some(up) => self.scope(d, up, depth),
                None => self.fail(Reason::NotModelled),
            },
            DeclKind::Namespace | DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                self.entity(c, depth);
            }
            k if mangle::is_function_kind(k) => {
                // A static local of a constructor or destructor: g++ names
                // the function `C4`, clang `C1`.
                if matches!(k, DeclKind::CXXConstructor | DeclKind::CXXDestructor) {
                    self.fail(Reason::KnownDivergence);
                } else if !ast.is_static_local(d) {
                    self.fail(Reason::NotModelled);
                }
                self.entity(c, depth);
            }
            _ => self.fail(Reason::NotModelled),
        }
    }

    /// Closure type `d`.
    fn closure(&mut self, d: DeclId, depth: u32) {
        let ast = self.ast;
        self.fail(Reason::NotModelled);
        let Some(l) = ast.closure_lambda(d) else { return };
        let m = ast.exprs.lambdas.get(l).mangling;
        // `$_N` in clang; g++ numbers every closure type.
        let unnumbered = m.number == 0;
        // The member's name in front of the closure type of a default member
        // initializer of a class template.
        let member = m.context.is_none_or(|c| ast.decls.get(c).kind() == DeclKind::Field)
            && mangle::effective_ctx(ast, d).is_some_and(|c| {
                ast.decls.record(c).is_some()
                    && (ast.spec_info(c).is_some() || ast.instantiated_from(c).is_some())
            });
        if unnumbered || member || self.apart.contains(&d) {
            self.fail(Reason::KnownDivergence);
        }
        if let Some(c) = mangle::effective_ctx(ast, d) {
            self.scope(d, c, depth);
        }
    }

    /// Whether template `t` is constrained: g++ writes no constraint into
    /// a name before 14.
    fn constrained(&mut self, t: DeclId) {
        let ast = self.ast;
        if ast.template_info(t).is_none() {
            self.fail(Reason::NotModelled);
        } else if mangle::is_constrained_template(ast, t) {
            self.constraint();
        }
    }

    fn constraint(&mut self) {
        self.fail(if self.version < 14 { Reason::KnownDivergence } else { Reason::NotModelled });
    }

    /// The types in the name of function `f`: those of the template for a
    /// specialization, whose return type is written too.
    fn signature(&mut self, f: DeclId, depth: u32) {
        let ast = self.ast;
        let template = ast.spec_info(f).map(|(_, s)| s.template);
        let written = match template {
            Some(t) => ast.template_info(t).and_then(|i| i.pattern),
            None => Some(f),
        };
        let Some(written) = written else { return self.fail(Reason::NotModelled) };
        // A member template of a class template specialization.
        if template.is_some()
            && mangle::effective_ctx(ast, f).is_some_and(|c| ast.spec_info(c).is_some())
        {
            self.fail(Reason::NotModelled);
        }
        for d in [Some(f), Some(written), ast.instantiated_from(f)].into_iter().flatten() {
            if ast.redecls_of(d).any(|r| ast.templates.trailing_requires.contains(r)) {
                self.constraint();
            }
        }
        if ast.decls.function(written).is_none_or(|x| x.spec.has_explicit_object()) {
            self.fail(Reason::NotModelled);
        }
        // The types as written, as the mangler reads them: clang spells out
        // an alias that names a dependent type, g++ its canonical type.
        let Some(p) = ast
            .decls
            .get(written)
            .ty()
            .and_then(|t| ast.types.proto_of(ast.types.desugar_top(t).ty()))
            .copied()
        else {
            return self.fail(Reason::NotModelled);
        };
        for &q in ast.types.params(&p) {
            self.ty(q, depth);
        }
        if template.is_some() {
            self.ty(p.ret(), depth);
        } else {
            self.unnamed_type(p.ret(), depth);
        }
    }

    /// A type that is not written into the name, but whose abi tags are.
    fn unnamed_type(&mut self, mut q: QualType, depth: u32) {
        while self.ast.types.is_array(q)
            && let Some(e) = self.ast.types.element(q)
        {
            q = e;
        }
        let mut inner =
            Form { ast: self.ast, version: self.version, apart: self.apart, verdict: None };
        inner.ty(q, depth);
        if inner.verdict.is_some() {
            self.fail(Reason::NotModelled);
        }
    }

    fn args(&mut self, list: ArgListId, depth: u32) {
        for a in self.ast.types.args(list) {
            match a.view() {
                ArgView::Type(q) => self.ty(q, depth),
                _ => self.fail(Reason::NotModelled),
            }
        }
    }

    fn ty(&mut self, q: QualType, depth: u32) {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return self.fail(Reason::NotModelled) };
        let dependent = ast
            .types
            .flags(q.ty())
            .intersects(TypeFlags::DEPENDENT | TypeFlags::INSTANTIATION_DEPENDENT);
        let view = if dependent { ast.types.view(q.ty()) } else { ast.types.canonical_view(q) };
        match view {
            TypeView::Builtin(b) => {
                if !plain_builtin(b) {
                    self.fail(Reason::NotModelled);
                }
            }
            TypeView::Pointer(t) | TypeView::LValueRef(t) | TypeView::RValueRef(t) => {
                self.ty(t, depth);
            }
            TypeView::Record(d) | TypeView::Enum(d) => self.entity(d, depth),
            TypeView::TemplateTypeParm(p) => {
                if ast.template_parm(p).is_none_or(|x| x.pack) {
                    self.fail(Reason::NotModelled);
                }
            }
            TypeView::CanonTemplateTypeParm { pack: false, .. } => {}
            _ => {
                self.fail(Reason::NotModelled);
                if self.names_scoped_value(q, depth) {
                    self.fail(Reason::KnownDivergence);
                }
            }
        }
    }

    /// Whether dependent type `q` holds an expression that names a member
    /// of a class template in a namespace: g++ writes the namespace into
    /// `sr`, clang leaves it out.
    fn names_scoped_value(&self, q: QualType, depth: u32) -> bool {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return false };
        match ast.types.view(q.ty()) {
            TypeView::DependentName { nns, .. } => self.scope_names_value(nns, depth),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.scope_names_value(nns, depth) || self.args_name_value(args, depth)
            }
            TypeView::TemplateSpecialization { args, .. } => self.args_name_value(args, depth),
            TypeView::Elaborated { named: t, .. }
            | TypeView::Paren(t)
            | TypeView::Pointer(t)
            | TypeView::LValueRef(t)
            | TypeView::RValueRef(t) => self.names_scoped_value(t, depth),
            _ => false,
        }
    }

    fn scope_names_value(&self, n: NnsId, depth: u32) -> bool {
        match self.ast.types.nns_view(n) {
            Nns::Type { ty, .. } => self.names_scoped_value(ty, depth),
            _ => false,
        }
    }

    fn args_name_value(&self, list: ArgListId, depth: u32) -> bool {
        self.ast.types.args(list).iter().any(|a| match a.view() {
            ArgView::Type(t) => self.names_scoped_value(t, depth),
            ArgView::Expr { expr, .. } => self.is_scoped_value(expr),
            ArgView::Profile(p) => {
                self.ast.types.profile_expr(p).is_some_and(|e| self.is_scoped_value(e))
            }
            _ => false,
        })
    }

    fn is_scoped_value(&self, e: ExprId) -> bool {
        let ast = self.ast;
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            if ast.exprs.get(x).kind() == ExprKind::DependentScopeDeclRefExpr {
                return true;
            }
            ast.exprs.children_into(x, &ast.lists, &mut stack);
        }
        false
    }
}

/// The fundamental types both families have a letter for.
fn plain_builtin(b: BuiltinType) -> bool {
    use BuiltinType as B;
    matches!(
        b,
        B::Void
            | B::Bool
            | B::Char
            | B::SChar
            | B::UChar
            | B::WChar
            | B::Char8
            | B::Char16
            | B::Char32
            | B::Short
            | B::UShort
            | B::Int
            | B::UInt
            | B::Long
            | B::ULong
            | B::LongLong
            | B::ULongLong
            | B::Int128
            | B::UInt128
            | B::Float
            | B::Double
            | B::LongDouble
            | B::NullPtr
    )
}
