//! The expressions written in a type (spec/types.md §8.4, WP-3015): what a
//! tooling client walks to find every expression, and so every call,
//! written in a declaration's type, a `sizeof` or cast operand's type, or
//! a template argument (clang's `TypeLoc` children, which kiln keeps as
//! type sugar).

use super::args::{ArgView, TemplateArg};
use super::context::{ExprOperand, TypeContext, TypeOfOperand, TypeView};
use super::func::{ExcSpec, FuncProto};
use super::names::TemplateName;
use super::nns::Nns;
use crate::ids::{
    ArgListId, DeclId, ExprId, NnsId, QualType, TemplateNameId, TemplateParamListId, TypeId,
};
use kiln_source::fx::FxHashSet;

/// How deep [`TypeContext::written_exprs`] descends (a written type is
/// never this deep; the bound keeps a malformed one finite).
const MAX_DEPTH: u32 = 512;

struct ExprRoots<'a> {
    exprs: &'a mut Vec<ExprId>,
    signature_types: Option<&'a mut FxHashSet<TypeId>>,
    /// Whether a type walked is one that [`crate::Ast::pattern_reorders`]
    /// asks for.
    reorders: bool,
    /// Whether a type walked writes a part of its declarator in front of
    /// text that is substituted before it
    /// ([`TypeContext::ends_in_declarator`]).
    inside_out: bool,
}

impl<'a> ExprRoots<'a> {
    fn written(exprs: &'a mut Vec<ExprId>) -> Self {
        Self { exprs, signature_types: None, reorders: false, inside_out: false }
    }
}

impl TypeContext {
    /// Appends to `out` the root of every expression written in type `q`
    /// as written (spec/types.md §8.4), in pre-order over the type's
    /// structure: a constant array's written bound (§7.2 "Written
    /// bounds"), a dependent or variable array's bound, a dependent
    /// `_BitInt`'s width, the operand of `decltype(e)`, `typeof(e)`,
    /// `noexcept(e)` in a function type, a pack index, a splice, a
    /// dependent vector size or address space, and every expression
    /// argument of a template-id written in it. It descends into the
    /// types `q` is written of (elements, pointees, referees, a member
    /// pointer's class, return and parameter types, qualifiers' types,
    /// template-id type arguments, a pack expansion's pattern, an
    /// attributed type's modified type, an adjusted parameter's declared
    /// array type), never into what a name denotes (a typedef's, alias's
    /// or using-declaration's type, a class, a deduced or substituted
    /// type) nor into a canonical profile, whose expression belongs to
    /// another declaration. An expression's own subexpressions are
    /// `ExprArena::children`'s.
    pub fn written_exprs(&self, q: QualType, out: &mut Vec<ExprId>) {
        self.written_exprs_in(q, &mut ExprRoots::written(out), 0);
    }

    /// Adds the expression roots in a type used in a mangled signature.
    /// Alias specializations contribute the types they expand to, and
    /// exception specifications contribute only when part of the type.
    /// Pass the return and parameter types of a function separately. Share
    /// `seen` across a walk of this type context to follow each type once.
    pub fn signature_type_exprs(
        &self,
        q: QualType,
        out: &mut Vec<ExprId>,
        seen: &mut FxHashSet<TypeId>,
    ) {
        let signature_types = Some(seen);
        let mut out = ExprRoots { exprs: out, signature_types, reorders: false, inside_out: false };
        self.written_exprs_in(q, &mut out, 0);
    }

    /// True if [`Self::written_exprs`] appends at least one expression for
    /// `q`. Allocates nothing when `q` contains no written expression.
    pub fn has_written_exprs(&self, q: QualType) -> bool {
        let mut out = Vec::new();
        self.written_exprs(q, &mut out);
        !out.is_empty()
    }

    /// True when `a` and `b` represent the same sugared type once written-only
    /// expression sugar (`BitInt::width_expr`, `Vector::size_expr`,
    /// `ConstantArray::size_expr`) is ignored. Preserves typedef, alias,
    /// elaborated, and all other visible sugar (used by diagnostic same-type
    /// elision so two spellings of `vector_size(16)` or `_BitInt(8)` elide the
    /// duplicate detail as clang does while two distinct typedefs do not).
    pub fn same_ignoring_written_exprs(&self, a: QualType, b: QualType) -> bool {
        self.same_ignoring_written_exprs_at(a, b, 0)
    }

    #[allow(clippy::too_many_lines, reason = "one match arm per TypeView kind")]
    fn same_ignoring_written_exprs_at(&self, a: QualType, b: QualType, depth: u32) -> bool {
        if a == b {
            return true;
        }
        if a.quals_bits() != b.quals_bits() || depth > MAX_DEPTH {
            return false;
        }
        let d = depth + 1;
        match (self.view(a.ty()), self.view(b.ty())) {
            (
                TypeView::BitInt { signed: s1, width: w1, .. },
                TypeView::BitInt { signed: s2, width: w2, .. },
            ) => s1 == s2 && w1 == w2,
            (
                TypeView::Vector { elem: e1, count: c1, kind: k1, .. },
                TypeView::Vector { elem: e2, count: c2, kind: k2, .. },
            ) => c1 == c2 && k1 == k2 && self.same_ignoring_written_exprs_at(e1, e2, d),
            (TypeView::ConstantArray(x), TypeView::ConstantArray(y)) => {
                x.size == y.size && self.same_ignoring_written_exprs_at(x.elem, y.elem, d)
            }
            (TypeView::Pointer(x), TypeView::Pointer(y))
            | (TypeView::LValueRef(x), TypeView::LValueRef(y))
            | (TypeView::RValueRef(x), TypeView::RValueRef(y))
            | (TypeView::IncompleteArray(x), TypeView::IncompleteArray(y))
            | (TypeView::Paren(x), TypeView::Paren(y))
            | (TypeView::Complex(x), TypeView::Complex(y))
            | (TypeView::Atomic(x), TypeView::Atomic(y)) => {
                self.same_ignoring_written_exprs_at(x, y, d)
            }
            (TypeView::ExtQual { base: x, word: w1 }, TypeView::ExtQual { base: y, word: w2 }) => {
                w1 == w2 && self.same_ignoring_written_exprs_at(x, y, d)
            }
            (
                TypeView::MemberPointer { pointee: p1, class: c1 },
                TypeView::MemberPointer { pointee: p2, class: c2 },
            ) => {
                self.same_ignoring_written_exprs_at(p1, p2, d)
                    && self.same_ignoring_written_exprs_at(
                        QualType::unqual(c1),
                        QualType::unqual(c2),
                        d,
                    )
            }
            (
                TypeView::Attributed { kind: k1, modified: m1, equivalent: e1 },
                TypeView::Attributed { kind: k2, modified: m2, equivalent: e2 },
            ) => {
                k1 == k2
                    && self.same_ignoring_written_exprs_at(m1, m2, d)
                    && self.same_ignoring_written_exprs_at(e1, e2, d)
            }
            (
                TypeView::Decayed { original: o1, adjusted: a1 },
                TypeView::Decayed { original: o2, adjusted: a2 },
            ) => {
                self.same_ignoring_written_exprs_at(o1, o2, d)
                    && self.same_ignoring_written_exprs_at(a1, a2, d)
            }
            (
                TypeView::QualifiedArray { quals: q1, base: b1 },
                TypeView::QualifiedArray { quals: q2, base: b2 },
            ) => {
                q1 == q2
                    && self.same_ignoring_written_exprs_at(
                        QualType::unqual(b1),
                        QualType::unqual(b2),
                        d,
                    )
            }
            (TypeView::Function(p1), TypeView::Function(p2)) => {
                p1.info() == p2.info()
                    && self.exc_spec(&p1) == self.exc_spec(&p2)
                    && self.same_ignoring_written_exprs_at(p1.ret(), p2.ret(), d)
                    && self.params(&p1).len() == self.params(&p2).len()
                    && self
                        .params(&p1)
                        .iter()
                        .zip(self.params(&p2))
                        .all(|(&x, &y)| self.same_ignoring_written_exprs_at(x, y, d))
            }
            (
                TypeView::Elaborated { keyword: k1, nns: n1, named: t1 },
                TypeView::Elaborated { keyword: k2, nns: n2, named: t2 },
            ) => k1 == k2 && n1 == n2 && self.same_ignoring_written_exprs_at(t1, t2, d),
            (
                TypeView::PackExpansion { pattern: p1, num_expansions: n1 },
                TypeView::PackExpansion { pattern: p2, num_expansions: n2 },
            ) => n1 == n2 && self.same_ignoring_written_exprs_at(p1, p2, d),
            (
                TypeView::UnaryTransform { kind: k1, base: b1, result: r1 },
                TypeView::UnaryTransform { kind: k2, base: b2, result: r2 },
            ) => {
                k1 == k2
                    && self.same_ignoring_written_exprs_at(b1, b2, d)
                    && match (r1, r2) {
                        (Some(x), Some(y)) => self.same_ignoring_written_exprs_at(x, y, d),
                        (None, None) => true,
                        _ => false,
                    }
            }
            (
                TypeView::TypeOf { operand: TypeOfOperand::Type(t1), unqual: u1, .. },
                TypeView::TypeOf { operand: TypeOfOperand::Type(t2), unqual: u2, .. },
            ) => u1 == u2 && self.same_ignoring_written_exprs_at(t1, t2, d),
            _ => false,
        }
    }

    fn written_exprs_in(&self, q: QualType, out: &mut ExprRoots<'_>, depth: u32) {
        if depth > MAX_DEPTH
            || out.signature_types.as_mut().is_some_and(|seen| !seen.insert(q.ty()))
        {
            return;
        }
        let d = depth + 1;
        let operand = |o: ExprOperand, out: &mut ExprRoots<'_>| {
            if let ExprOperand::Expr(e) = o {
                out.exprs.push(e);
            }
        };
        match self.view(q.ty()) {
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::Decayed { original: x, .. }
            | TypeView::PackExpansion { pattern: x, .. }
            | TypeView::TypeOf { operand: TypeOfOperand::Type(x), .. }
            | TypeView::UnaryTransform { base: x, .. } => self.written_exprs_in(x, out, d),
            TypeView::IncompleteArray(x) => {
                out.reorders |= self.is_written_array(x);
                out.inside_out |= self.ends_in_declarator(x);
                self.written_exprs_in(x, out, d);
            }
            TypeView::BitInt { width_expr, .. } => out.exprs.extend(width_expr),
            TypeView::Vector { elem, size_expr, .. } => {
                out.exprs.extend(size_expr);
                self.written_exprs_in(elem, out, d);
            }
            TypeView::QualifiedArray { base, .. } => {
                self.written_exprs_in(QualType::unqual(base), out, d);
            }
            TypeView::MemberPointer { pointee, class } => {
                out.inside_out |= self.ends_in_declarator(pointee);
                self.written_exprs_in(pointee, out, d);
                self.written_exprs_in(QualType::unqual(class), out, d);
            }
            TypeView::ConstantArray(a) => {
                out.exprs.extend(a.size_expr);
                out.reorders |= self.is_written_array(a.elem);
                out.inside_out |= self.ends_in_declarator(a.elem);
                self.written_exprs_in(a.elem, out, d);
            }
            TypeView::VariableArray { elem, size } => {
                // `[*]`'s shared bound is no expression written there.
                if self.vla_star_bound != Some(size) {
                    out.exprs.push(size);
                }
                out.reorders |= self.is_written_array(elem);
                out.inside_out |= self.ends_in_declarator(elem);
                self.written_exprs_in(elem, out, d);
            }
            TypeView::DependentBitInt { width, .. } => operand(width, out),
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                operand(size, out);
                // The size of a vector can be written in front of its element.
                out.inside_out |=
                    !matches!(self.view(q.ty()), TypeView::DependentSizedArray { .. });
                out.reorders |= self.is_written_array(elem);
                out.inside_out |= self.ends_in_declarator(elem);
                self.written_exprs_in(elem, out, d);
            }
            TypeView::Function(p) => {
                out.reorders |= p.info().trailing_return();
                out.inside_out |= self.ends_in_declarator(p.ret());
                self.written_exprs_in(p.ret(), out, d);
                self.written_fn_params_exc(&p, out, d);
            }
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    self.written_nns_exprs_in(n, out, d);
                }
                self.written_exprs_in(named, out, d);
            }
            TypeView::DependentName { nns, .. } => self.written_nns_exprs_in(nns, out, d),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.written_nns_exprs_in(nns, out, d);
                self.written_args_in(args, out, d);
            }
            TypeView::TemplateSpecialization { args, alias, underlying, .. } => {
                self.written_args_in(args, out, d);
                if out.signature_types.is_some()
                    && alias
                    && let Some(underlying) = underlying
                {
                    self.written_exprs_in(underlying, out, d);
                }
            }
            TypeView::Auto { args: Some(args), .. } => self.written_args_in(args, out, d),
            TypeView::Typedef { underlying, .. } | TypeView::Using { underlying, .. }
                if out.signature_types.is_some() =>
            {
                self.written_exprs_in(underlying, out, d);
            }
            TypeView::PackIndexing { pattern, index, .. } => {
                self.written_exprs_in(pattern, out, d);
                operand(index, out);
            }
            TypeView::Decltype { expr: e, .. }
            | TypeView::TypeOf { operand: TypeOfOperand::Expr(e), .. } => out.exprs.push(e),
            TypeView::Splice { operand: o, .. } => operand(o, out),
            _ => {}
        }
    }

    /// Whether `q`, the element of an array type as written, is an array.
    fn is_written_array(&self, mut q: QualType) -> bool {
        loop {
            match self.view(q.ty()) {
                TypeView::Paren(x)
                | TypeView::ExtQual { base: x, .. }
                | TypeView::Attributed { modified: x, .. } => q = x,
                TypeView::ConstantArray(_)
                | TypeView::VariableArray { .. }
                | TypeView::IncompleteArray(_)
                | TypeView::DependentSizedArray { .. }
                | TypeView::QualifiedArray { .. } => return true,
                _ => return false,
            }
        }
    }

    /// Whether `q`, the pointee, element or return type of a type as
    /// written, has a parameter list or an array bound of its own. That text
    /// stands behind the declarator around it: in `int (C::*)(P)` the class
    /// `C` is written in front of `P`, and `int (P)` is substituted first.
    fn ends_in_declarator(&self, mut q: QualType) -> bool {
        loop {
            match self.view(q.ty()) {
                TypeView::Pointer(x)
                | TypeView::LValueRef(x)
                | TypeView::RValueRef(x)
                | TypeView::MemberPointer { pointee: x, .. }
                | TypeView::Paren(x)
                | TypeView::ExtQual { base: x, .. }
                | TypeView::Attributed { modified: x, .. } => q = x,
                TypeView::Function(_) => return true,
                _ => return self.is_written_array(q),
            }
        }
    }

    /// Appends to `out` the expressions written in template argument list
    /// `args` ([`Self::written_exprs`]): an expression argument's root,
    /// and those written in type arguments and packs. For the arguments
    /// as written of a specialization
    /// ([`crate::templates::TemplateTables::args_as_written`]).
    pub fn written_arg_exprs(&self, args: ArgListId, out: &mut Vec<ExprId>) {
        self.written_args_in(args, &mut ExprRoots::written(out), 0);
    }

    /// Appends to `out` the expressions written in a single template argument
    /// `a` (type, expression, pack, or a qualified/dependent template template
    /// argument's nested-name-specifier).
    pub fn written_arg_expr(&self, a: TemplateArg, out: &mut Vec<ExprId>) {
        self.written_arg_in(a, &mut ExprRoots::written(out), 0);
    }

    fn written_args_in(&self, args: ArgListId, out: &mut ExprRoots<'_>, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        for &a in self.args(args) {
            self.written_arg_in(a, out, depth);
        }
    }

    fn written_arg_in(&self, a: TemplateArg, out: &mut ExprRoots<'_>, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        match a.view() {
            ArgView::Type(t) => self.written_exprs_in(t, out, depth + 1),
            ArgView::Expr { expr, .. } => out.exprs.push(expr),
            ArgView::Pack(l) => self.written_args_in(l, out, depth + 1),
            ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                self.written_template_name_exprs(n, out, depth + 1);
            }
            _ => {}
        }
    }

    fn written_template_name_exprs(&self, n: TemplateNameId, out: &mut ExprRoots<'_>, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        match self.template_name_view(n) {
            TemplateName::Qualified { nns, underlying, .. } => {
                self.written_nns_exprs_in(nns, out, depth + 1);
                self.written_template_name_exprs(underlying, out, depth + 1);
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => {
                self.written_nns_exprs_in(nns, out, depth + 1);
            }
            TemplateName::Using { underlying, .. } => {
                self.written_template_name_exprs(underlying, out, depth + 1);
            }
            _ => {}
        }
    }

    /// Appends to `out` the expressions written in nested-name-specifier `n`
    /// ([`Self::written_exprs`]): each `Nns::Type` component's written
    /// expressions (such as template arguments in `X<f(1L)>::`) and any
    /// `Nns::Splice` operand, outermost prefix first (spec/types.md §8.4,
    /// WP-3784).
    pub fn written_nns_exprs(&self, n: NnsId, out: &mut Vec<ExprId>) {
        self.written_nns_exprs_in(n, &mut ExprRoots::written(out), 0);
    }

    fn written_nns_exprs_in(&self, n: NnsId, out: &mut ExprRoots<'_>, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        match self.nns_view(n) {
            Nns::Type { prefix, ty, .. } => {
                if let Some(p) = prefix {
                    self.written_nns_exprs_in(p, out, depth + 1);
                }
                self.written_exprs_in(ty, out, depth + 1);
            }
            Nns::Namespace { prefix: Some(p), .. }
            | Nns::NamespaceAlias { prefix: Some(p), .. }
            | Nns::Identifier { prefix: Some(p), .. } => {
                self.written_nns_exprs_in(p, out, depth + 1);
            }
            Nns::Splice(e) => out.exprs.push(e),
            _ => {}
        }
    }

    /// Whether [`Self::written_exprs`] already walks a top-level
    /// nested-name-specifier carried inside `q` (`Elaborated { nns: Some(_) }`,
    /// `DependentName`, or `DependentTemplateSpecialization`).
    pub(crate) fn carries_written_nns(&self, mut q: QualType) -> bool {
        for _ in 0..16 {
            match self.view(q.ty()) {
                TypeView::PackExpansion { pattern, .. }
                | TypeView::Elaborated { nns: None, named: pattern, .. } => q = pattern,
                TypeView::Elaborated { nns: Some(_), .. }
                | TypeView::DependentName { .. }
                | TypeView::DependentTemplateSpecialization { .. } => return true,
                _ => return false,
            }
        }
        false
    }

    fn written_fn_params_exc(&self, p: &FuncProto, out: &mut ExprRoots<'_>, depth: u32) {
        for &t in self.params(p) {
            self.written_exprs_in(t, out, depth);
        }
        if (out.signature_types.is_none() || self.options().noexcept_in_type)
            && let ExcSpec::NoexceptExpr { expr, .. } = self.exc_spec(p)
        {
            out.exprs.push(expr);
        }
    }

    /// Like [`Self::written_exprs`] for a function whose return type was
    /// deduced (spec/types.md §8.4, WP-3641): skips transparent top-level
    /// sugar (such as a calling-convention attribute) to the function type
    /// and appends only its parameter and `noexcept(e)` expressions, never
    /// its return type.
    fn written_exprs_without_return(&self, mut q: QualType, out: &mut Vec<ExprId>) {
        for depth in 0..=MAX_DEPTH {
            match self.view(q.ty()) {
                TypeView::Attributed { modified: x, .. }
                | TypeView::Paren(x)
                | TypeView::ExtQual { base: x, .. } => q = x,
                TypeView::Function(p) => {
                    self.written_fn_params_exc(&p, &mut ExprRoots::written(out), depth + 1);
                    return;
                }
                _ => return,
            }
        }
    }

    /// Appends only the expressions written in the return type of function
    /// type `q` (skipping transparent top-level sugar), for a deduced
    /// return type whose written form carries expressions around its
    /// placeholder (spec/types.md §8.4, WP-3640).
    fn written_return_exprs(&self, mut q: QualType, out: &mut Vec<ExprId>) {
        for depth in 0..=MAX_DEPTH {
            match self.view(q.ty()) {
                TypeView::Attributed { modified: x, .. }
                | TypeView::Paren(x)
                | TypeView::ExtQual { base: x, .. } => q = x,
                TypeView::Function(p) => {
                    self.written_exprs_in(p.ret(), &mut ExprRoots::written(out), depth + 1);
                    return;
                }
                _ => return,
            }
        }
    }
}

impl crate::Ast {
    /// Appends to `out` every expression written on declaration `d` outside
    /// its body, initializer, or template parameter list (spec/types.md §8.4,
    /// spec/ast.md §5.11, WP-3583, WP-3640, WP-3641, WP-3784):
    ///
    /// - its type via [`TypeContext::written_exprs`], except that a deduced
    ///   type is no written one (`Binding` appends nothing; a variable deduced
    ///   from a placeholder walks only [`crate::decl::DeclArena::written_decl_type`];
    ///   a function with a deduced return walks its written return placeholder
    ///   when present, then its parameter types and `noexcept(e)` operand, never
    ///   its deduced return type);
    /// - a `Typedef`/`TypeAlias`'s underlying type, an `Enum`'s fixed
    ///   underlying type, a `CXXRecord`'s base-specifier types, and a
    ///   `Friend`'s own template-heads (outermost first), contracts, written
    ///   type, `FriendTarget::Type`, and `FriendForm` (qualifier, template-id
    ///   arguments, trailing requires-clause);
    /// - `d`'s own declarator or `using` qualifier
    ///   ([`crate::decl::DeclArena::decl_qualifier`],
    ///   [`Self::using_qualifier`]);
    /// - `d`'s written template arguments
    ///   ([`crate::templates::TemplateTables::args_as_written`] and, on
    ///   `d == self.first(d)`, explicit instantiation entries in
    ///   [`Self::spec_written_args`], [`Self::explicit_inst_qualifiers`],
    ///   and [`Self::explicit_inst_written_types`]);
    /// - `alignas(expr)` (`ColdDeclData::alignment`) and `explicit(expr)`
    ///   (`ColdDeclData::explicit_expr`).
    #[allow(
        clippy::too_many_lines,
        reason = "walks every written-expression slot of a declaration"
    )]
    pub fn decl_written_exprs(&self, d: DeclId, out: &mut Vec<ExprId>) {
        use crate::decl::{DeclKind, VarPlaceholder};
        let n = self.decls.get(d);
        if n.kind() == DeclKind::Binding {
            for a in self.lists.iter::<crate::ids::AttrId>(self.attrs.of_decl(d)) {
                self.attr_written_exprs(a, out);
            }
            for a in self.lists.iter::<crate::annot::AnnId>(self.annots.of_decl(d)) {
                out.push(self.annots.get(a).expr);
            }
            return;
        }
        if n.kind() == DeclKind::Friend {
            self.friend_written_exprs(d, out);
            return;
        }
        // Own declarator / using qualifier (not template->pattern forwarding,
        // so the pattern owns its qualifier without duplicating it on the
        // template declaration).
        if let Some(q) = self.using_qualifier(d).or_else(|| self.decls.decl_qualifier(d)) {
            self.types.written_nns_exprs(q, out);
        }
        // Written template-id arguments and explicit-instantiation extras.
        let first = self.first(d);
        if d == first {
            if let Some(extra) = self.templates.spec_written_args_extra(d) {
                for &(loc, args) in extra {
                    let owned_by_other = self.redecls_of(d).any(|r| {
                        r != d
                            && self.decls.get(r).loc() == loc
                            && self.templates.args_as_written(r) == Some(args)
                    });
                    if !owned_by_other {
                        self.types.written_arg_exprs(args, out);
                    }
                }
            } else if let Some(args) = self.templates.args_as_written(d) {
                self.types.written_arg_exprs(args, out);
            }
            for (_, nns) in self.explicit_inst_qualifiers(d) {
                if let Some(q) = nns {
                    self.types.written_nns_exprs(q, out);
                }
            }
            for (_, ty) in self.explicit_inst_written_types(d) {
                self.types.written_exprs(ty, out);
            }
        } else if let Some(args) = self.templates.args_as_written(d) {
            self.types.written_arg_exprs(args, out);
        }
        if let Some(&e) = self.decls.cold.alignment.get(d) {
            out.push(e);
        }
        if let Some(&e) = self.decls.cold.explicit_expr.get(d) {
            out.push(e);
        }
        if self.decls.var(d).is_some_and(|v| v.spec.placeholder() != VarPlaceholder::None) {
            if let Some(w) = self.decls.written_decl_type(d) {
                self.types.written_exprs(w, out);
            }
        } else if let Some(t) = n.ty() {
            if self.decls.function(d).is_some()
                && self
                    .redecls_of(d)
                    .any(|r| self.decls.function(r).is_some_and(|f| f.spec.return_deduced()))
            {
                if let Some(w) = self
                    .decls
                    .written_decl_type(d)
                    .or_else(|| self.redecls_of(d).find_map(|r| self.decls.written_decl_type(r)))
                {
                    self.types.written_return_exprs(w, out);
                }
                self.types.written_exprs_without_return(t, out);
            } else {
                self.types.written_exprs(t, out);
            }
        }
        if let Some(&t) = self.decls.cold.conversion_spec_target.get(d) {
            self.types.written_exprs(t, out);
        }
        for ci in self.ctor_inits(d) {
            if matches!(
                ci.kind,
                crate::decl::CtorInitKind::Base | crate::decl::CtorInitKind::VirtualBase
            ) && let Some(t) = TypeId::try_new(ci.target)
            {
                self.types.written_exprs(QualType::unqual(t), out);
            }
        }
        if let Some(td) = self.decls.typedef(d) {
            self.types.written_exprs(td.underlying, out);
        }
        if let Some(ed) = self.decls.enumeration(d)
            && ed.is_fixed()
            && let Some(t) = ed.int_type
        {
            self.types.written_exprs(t, out);
        }
        if self.decls.record(d).is_some() {
            for (i, b) in self.decls.bases(d, &self.lists).enumerate() {
                self.types.written_exprs(b.ty, out);
                let annots = self.annots.of_base(d, i as u32);
                for a in self.lists.iter::<crate::annot::AnnId>(annots) {
                    out.push(self.annots.get(a).expr);
                }
            }
        }
        for a in self.lists.iter::<crate::ids::AttrId>(self.attrs.of_decl(d)) {
            self.attr_written_exprs(a, out);
        }
        for a in self.lists.iter::<crate::annot::AnnId>(self.annots.of_decl(d)) {
            out.push(self.annots.get(a).expr);
        }
    }

    /// Expressions written in a `Friend` declaration (spec/ast.md §23.4,
    /// spec/types.md §8.4; WP-3782, WP-3784): first its own template-heads
    /// outermost first (type-constraints, template template parameter heads,
    /// non-type parameter types, own written default arguments, and head
    /// requires-clauses), then any friend contracts, attributes/annotations,
    /// its target type (using `written_decl_type` when refined by a late-parsed
    /// exception specification) or `FriendForm` / `decl_qualifier` qualifier
    /// (without double-walking an NNS already carried by the target type),
    /// template arguments, and trailing requires-clause.
    fn friend_written_exprs(&self, d: DeclId, out: &mut Vec<ExprId>) {
        use crate::decl::FriendTarget;
        for h in self.friend_own_heads(d) {
            self.template_head_written_exprs(h, out, 0);
        }
        if let Some(&c) = self.decls.cold.contracts.get(d) {
            for s in self.lists.iter::<crate::ids::StmtId>(c) {
                out.push(self.stmts.contract_cond(s));
            }
        }
        for a in self.lists.iter::<crate::ids::AttrId>(self.attrs.of_decl(d)) {
            self.attr_written_exprs(a, out);
        }
        for a in self.lists.iter::<crate::annot::AnnId>(self.annots.of_decl(d)) {
            out.push(self.annots.get(a).expr);
        }
        let row = self.decls.friend_form_row(d).copied();
        let qual = row.and_then(|r| r.qualifier).or_else(|| self.decls.decl_qualifier(d));
        match self.decls.friend_target(d) {
            FriendTarget::Type { ty, .. } => {
                // `written_decl_type(d)`, when set (late-parsed exception
                // spec on a dependent friend function), refines `ty` and
                // already contains all of `ty`'s written expressions.
                let target_ty = self.decls.written_decl_type(d).unwrap_or(ty);
                // Walk `qual` only when `target_ty` does not already wrap it
                // (e.g. a function friend kept with its type only; for a class
                // friend, `Elaborated`/`DependentName` already wraps the NNS).
                if let Some(q) = qual
                    && !self.types.carries_written_nns(target_ty)
                {
                    self.types.written_nns_exprs(q, out);
                }
                self.types.written_exprs(target_ty, out);
            }
            FriendTarget::Decl(_) => {
                if let Some(w) = self.decls.written_decl_type(d) {
                    self.types.written_exprs(w, out);
                }
                if let Some(q) = qual {
                    self.types.written_nns_exprs(q, out);
                }
            }
        }
        if let Some(r) = row {
            if let Some(args) = r.args {
                self.types.written_arg_exprs(args, out);
            }
            if let Some(req) = r.requires {
                out.push(req);
            }
        }
    }

    /// Expressions written in template-head `h` in source order: per parameter
    /// its type-constraint, nested template-template parameter head, non-type
    /// parameter type, and own written default argument, then the head's
    /// requires-clause.
    fn template_head_written_exprs(
        &self,
        h: TemplateParamListId,
        out: &mut Vec<ExprId>,
        depth: u32,
    ) {
        use crate::decl::DeclKind;
        if depth > MAX_DEPTH {
            return;
        }
        let list = *self.templates.param_list(h);
        for p in self.lists.iter::<DeclId>(list.params) {
            if let Some(info) = self.template_parm(p).copied() {
                if let Some(c) = info.constraint {
                    out.push(c);
                }
                if let Some(inner) = info.params {
                    self.template_head_written_exprs(inner, out, depth + 1);
                }
            }
            if self.decls.get(p).kind() == DeclKind::NonTypeTemplateParm
                && let Some(ty) = self.decls.get(p).ty()
            {
                self.types.written_exprs(ty, out);
            }
            if let Some(&arg) = self.templates.defaults.get(p) {
                self.types.written_arg_expr(arg, out);
            }
        }
        if let Some(req) = list.requires {
            out.push(req);
        }
    }

    /// Appends to `out` every expression written in attribute `a`'s operands
    /// (spec/ast.md §5.11, WP-3784), including type operands (`alignas(T)`,
    /// `preferred_name(T)`, `gsl::Owner(T)`).
    pub fn attr_written_exprs(&self, a: crate::ids::AttrId, out: &mut Vec<ExprId>) {
        use crate::attr::{AttrKind as K, AttrNode};
        let n = self.attrs.get(a);
        match n.kind {
            K::ALIGNED => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.push(e);
                }
                if let Some(t) = QualType::from_raw(n.b) {
                    self.types.written_exprs(t, out);
                }
            }
            K::ASSUME
            | K::DEPRECATED
            | K::NODISCARD
            | K::UNAVAILABLE
            | K::ANNOTATION
            | K::VECTOR_SIZE
            | K::EXT_VECTOR_TYPE
            | K::NEON_VECTOR_TYPE
            | K::NEON_POLYVECTOR_TYPE
            | K::ARM_SVE_VECTOR_BITS
            | K::ALLOC_ALIGN
            | K::LOOP_HINT => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.push(e);
                }
            }
            K::ENABLE_IF | K::DIAGNOSE_IF | K::ALLOC_SIZE => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.push(e);
                }
                if let Some(e) = ExprId::try_new(n.b) {
                    out.push(e);
                }
            }
            K::PREFERRED_NAME => {
                if let Some(t) = QualType::from_raw(n.b) {
                    self.types.written_exprs(t, out);
                }
            }
            K::GSL_OWNER | K::GSL_POINTER if n.flags & AttrNode::GSL_HAS_TYPE != 0 => {
                if let Some(t) = QualType::from_raw(n.b) {
                    self.types.written_exprs(t, out);
                }
            }
            K::NONNULL => {
                if let Some(l) = crate::ids::ListId::try_new(n.a) {
                    out.extend(self.lists.iter::<ExprId>(l));
                }
            }
            K::ANNOTATE => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.push(e);
                }
                if let Some(l) = crate::ids::ListId::try_new(n.b) {
                    out.extend(self.lists.iter::<ExprId>(l));
                }
            }
            K::CONSTRUCTOR | K::DESTRUCTOR
                if n.flags & AttrNode::CHECKED != 0
                    && n.flags & AttrNode::PRIORITY_DEPENDENT != 0 =>
            {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.push(e);
                }
            }
            K::ALIGN_VALUE if n.flags & AttrNode::ALIGN_VALUE_DEPENDENT != 0 => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.push(e);
                }
            }
            _ => {}
        }
    }

    /// Appends to `out` every expression written inside expression `e`'s type
    /// operands, qualifiers, explicit template arguments, and cold written-type
    /// slots (spec/ast.md §5.11, WP-3784), excluding `e`'s direct expression
    /// children ([`crate::expr::ExprArena::children_into`]).
    pub fn expr_written_exprs(&self, e: ExprId, out: &mut Vec<ExprId>) {
        self.expr_written_exprs_in(e, &mut ExprRoots::written(out));
    }

    #[allow(clippy::too_many_lines, reason = "one arm per expression kind with type operands")]
    fn expr_written_exprs_in(&self, e: ExprId, out: &mut ExprRoots<'_>) {
        use crate::expr::{ExprKind, GenericControl, OffsetofComponent, TypeidOperand};
        use crate::templates::Requirement;

        let x = self.exprs.get(e);
        let k = x.kind();
        match k {
            ExprKind::CXXNewExpr => {
                self.types.written_exprs_in(self.exprs.new_extra(e).allocated_ty, out, 0);
                if let Some(t) = self.exprs.cast_written_type(e) {
                    self.types.written_exprs_in(t, out, 0);
                }
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                if let Some(t) = self.exprs.trait_type_arg(e) {
                    self.types.written_exprs_in(t, out, 0);
                }
            }
            ExprKind::CXXTypeidExpr => {
                if let TypeidOperand::Type(t) = self.exprs.typeid_operand(e) {
                    self.types.written_exprs_in(t, out, 0);
                }
            }
            ExprKind::TypeTraitExpr => {
                for t in self.lists.iter::<QualType>(self.exprs.type_trait_args(e)) {
                    self.types.written_exprs_in(t, out, 0);
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                self.types.written_exprs_in(self.exprs.array_trait_type(e), out, 0);
                if let Some(dim) = self.exprs.array_trait(e).dim {
                    out.exprs.push(dim);
                }
            }
            ExprKind::CompoundLiteralExpr => {
                self.types.written_exprs_in(self.exprs.compound_literal_written_type(e), out, 0);
            }
            ExprKind::CXXUnresolvedConstructExpr => {
                self.types.written_exprs_in(self.exprs.unresolved_construct_type(e), out, 0);
            }
            ExprKind::CStyleCastExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::VAArgExpr
            | ExprKind::ConvertVectorExpr
            | ExprKind::BuiltinBitCastExpr => {
                self.types.written_exprs_in(
                    self.exprs.cast_written_type(e).unwrap_or(x.ty()),
                    out,
                    0,
                );
            }
            ExprKind::OffsetOfExpr => {
                if let Some((ty, _)) = self.exprs.offsetof_designator(e) {
                    self.types.written_exprs_in(ty, out, 0);
                }
                if let Some((ty, comps)) = self.exprs.cold.offsetof_pattern.get(e) {
                    self.types.written_exprs_in(*ty, out, 0);
                    for c in comps {
                        if let OffsetofComponent::Index { index, .. } = *c {
                            out.exprs.push(index);
                        }
                    }
                }
                if let Some(steps) = self.exprs.offsetof_layout(e) {
                    for s in steps {
                        if let crate::expr::OffsetofStep::Index { index, .. } = *s {
                            out.exprs.push(index);
                        }
                    }
                }
            }
            ExprKind::PackIndexingExpr => {
                if let Some(a) = ExprId::try_new(x.a()) {
                    out.exprs.push(a);
                }
                if let Some(b) = ExprId::try_new(x.b()) {
                    out.exprs.push(b);
                }
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let (_, written) = self.exprs.rewritten_written(e);
                out.exprs.extend(self.lists.iter::<ExprId>(written));
            }
            ExprKind::OpaqueValueExpr => {
                if let Some(src) = self.exprs.opaque_source(e) {
                    out.exprs.push(src);
                }
            }
            ExprKind::CXXReflectExpr
                if x.aux() != crate::reflect::Reflectee::DEPENDENT_NAME_TAG =>
            {
                if let crate::reflect::Reflectee::Type(t) = self.reflect_operand(e) {
                    self.types.written_exprs_in(t, out, 0);
                }
            }
            ExprKind::GenericSelectionExpr => {
                if let GenericControl::Type(t, _) = self.exprs.generic_control(e, &self.lists) {
                    self.types.written_exprs_in(t, out, 0);
                }
                for a in self.exprs.generic_assocs(e, &self.lists) {
                    if let Some(t) = a.ty {
                        self.types.written_exprs_in(t, out, 0);
                    }
                    out.exprs.push(a.expr);
                }
            }
            ExprKind::CXXPseudoDestructorExpr => {
                let (_, _, dty) = self.exprs.pseudo_destructor(e);
                self.types.written_exprs_in(dty, out, 0);
                if let Some(&(first_ty, _)) = self.templates.pseudo_dtor_first.get(e) {
                    self.types.written_exprs_in(first_ty, out, 0);
                }
            }
            ExprKind::RequiresExpr => {
                if let Some(req) = self.requires_of(e) {
                    for r in self.templates.requirements(req) {
                        match *r {
                            Requirement::Type(ty, _) => self.types.written_exprs_in(ty, out, 0),
                            Requirement::Simple(expr) | Requirement::Nested(expr) => {
                                out.exprs.push(expr);
                            }
                            Requirement::Compound { expr, constraint, .. } => {
                                out.exprs.push(expr);
                                out.exprs.extend(constraint);
                            }
                        }
                    }
                }
            }
            ExprKind::MemberExpr => {
                if let Some(t) = self.exprs.dtor_written_type(e) {
                    self.types.written_exprs_in(t, out, 0);
                }
            }
            ExprKind::InitListExpr => {
                if let Some(syn) = self.exprs.syntactic_list(e) {
                    out.exprs.push(syn);
                }
            }
            k if k.is_cast() && k != ExprKind::ImplicitCastExpr => {
                self.types.written_exprs_in(
                    self.exprs.cast_written_type(e).unwrap_or(x.ty()),
                    out,
                    0,
                );
            }
            _ => {
                if let Some(t) = self.exprs.cast_written_type(e) {
                    self.types.written_exprs_in(t, out, 0);
                }
            }
        }
        if let Some(l) = match k {
            ExprKind::ConceptSpecializationExpr => self.exprs.concept_spec_args(e),
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => self
                .member_access_name(e)
                .and_then(|m| m.template_args)
                .or_else(|| self.exprs.decl_ref_extra(e).and_then(|x| x.template_args)),
            _ => self.templates.expr_targs.get(e).copied(),
        } {
            self.types.written_args_in(l, out, 0);
        }
        if let Some(&l) = self.exprs.cold.splice_args.get(e) {
            self.types.written_args_in(l, out, 0);
        }
        if let Some(t) = self.exprs.conv_written_type(e) {
            self.types.written_exprs_in(t, out, 0);
        }
        if let Some(&l) = self.templates.size_of_pack_partial.get(e) {
            self.types.written_args_in(l, out, 0);
        }
        if let Some(&orig) = self.templates.pack_index_origin.get(e) {
            out.exprs.push(orig);
        }
        if let Some(&w) = self.templates.pack_index_written.get(e) {
            out.exprs.push(w);
        }
        if let Some(q) = match k {
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => self
                .member_access_name(e)
                .and_then(|m| m.qualifier)
                .or_else(|| self.exprs.decl_ref_extra(e).and_then(|x| x.qualifier)),
            ExprKind::DependentScopeDeclRefExpr => NnsId::try_new(x.a()),
            _ => self.templates.expr_nns.get(e).copied(),
        } {
            self.types.written_nns_exprs_in(q, out, 0);
        }
    }

    /// Whether the pattern of template, partial specialization or template
    /// parameter `d` holds, anywhere in its parameters' types and default
    /// arguments, its parameter and return types, its specifiers, its
    /// aliased type, its arguments or its bases, a form whose parts are
    /// not substituted in the order they are written in (spec/ast.md
    /// §18.14.15): a function type with a trailing return type, an array
    /// of arrays, a fold with an initial value, `__builtin_convertvector`.
    /// A lambda is taken for one, since its own types are not walked, and
    /// so is a pattern whose kind is not known here. The trailing return
    /// type of `d` itself is none. The type and the initializer of a
    /// variable are not looked at.
    ///
    /// For a partial specialization of a variable template, and for nothing
    /// else, a declarator written inside out is such a form too
    /// (`int (C::*)(P)`), and so is a vector of dependent size. The other patterns lack it: §18.14.15, "Known false
    /// certificates", point 4.
    pub fn pattern_reorders(&self, d: DeclId) -> bool {
        use crate::decl::DeclKind;
        use crate::expr::ExprKind;
        let mut work: Vec<ExprId> = Vec::new();
        let mut out = ExprRoots::written(&mut work);
        let info = self.template_info(d);
        // A default argument can stand on any redeclaration.
        let heads = self.redecls_of(d).filter_map(|r| self.template_info(r)).map(|i| i.params);
        let own = |h| self.lists.iter::<DeclId>(self.templates.param_list(h).params);
        let mut params: Vec<DeclId> = heads.flat_map(own).collect();
        let is_param = self.template_parm(d).is_some();
        params.extend(is_param.then_some(d));
        while let Some(p) = params.pop() {
            params.extend(self.template_parm(p).and_then(|i| i.params).into_iter().flat_map(own));
            if self.decls.get(p).kind() == DeclKind::NonTypeTemplateParm
                && let Some(ty) = self.decls.get(p).ty()
            {
                self.types.written_exprs_in(ty, &mut out, 0);
            }
            if let Some(&arg) = self.templates.defaults.get(p) {
                self.types.written_arg_in(arg, &mut out, 0);
            }
        }
        let pattern = info.and_then(|i| i.pattern).unwrap_or(d);
        if let Some(f) = self.decls.function(pattern) {
            for p in self.lists.iter::<DeclId>(f.params) {
                if let Some(ty) = self.decls.get(p).ty() {
                    self.types.written_exprs_in(ty, &mut out, 0);
                }
            }
            let own = self
                .decls
                .written_decl_type(pattern)
                .into_iter()
                .chain(self.decls.get(pattern).ty());
            for proto in own.filter_map(|t| self.types.proto_of(self.types.desugar_top(t).ty())) {
                self.types.written_exprs_in(proto.ret(), &mut out, 0);
                self.types.written_fn_params_exc(proto, &mut out, 0);
            }
            out.exprs.extend(self.decls.cold.explicit_expr.get(pattern).copied());
        } else if let Some(alias) = self.decls.typedef(pattern) {
            self.types.written_exprs_in(alias.underlying, &mut out, 0);
        } else if self.decls.record(pattern).is_some() {
            for r in [d, pattern] {
                if let Some(args) = self.templates.args_as_written(r) {
                    self.types.written_args_in(args, &mut out, 0);
                }
            }
            for b in self.decls.bases(pattern, &self.lists) {
                self.types.written_exprs_in(b.ty, &mut out, 0);
            }
        } else if self.decls.var(pattern).is_some() {
            // The arguments of a partial specialization, as for a class. The
            // initializer is no part of a match or of a default argument.
            if self.partial_spec_info(d).is_some() {
                let Some(args) = self.templates.args_as_written(d) else { return true };
                self.types.written_args_in(args, &mut out, 0);
            }
        } else if !is_param {
            return true;
        }
        let is_var = self.decls.var(pattern).is_some();
        if out.reorders || is_var && out.inside_out {
            return true;
        }
        let mut seen: FxHashSet<ExprId> = FxHashSet::default();
        while let Some(e) = work.pop() {
            if !seen.insert(e) {
                continue;
            }
            let x = self.exprs.get(e);
            match x.kind() {
                ExprKind::LambdaExpr | ExprKind::StmtExpr | ExprKind::ConvertVectorExpr => {
                    return true;
                }
                ExprKind::CXXFoldExpr
                    if ExprId::try_new(x.a()).is_some() && ExprId::try_new(x.b()).is_some() =>
                {
                    return true;
                }
                _ => {}
            }
            self.exprs.children_into(e, &self.lists, &mut work);
            let mut out = ExprRoots::written(&mut work);
            self.expr_written_exprs_in(e, &mut out);
            if out.reorders || is_var && out.inside_out {
                return true;
            }
        }
        false
    }
}
