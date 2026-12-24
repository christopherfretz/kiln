//! The declarations two spellings of one substitution key name
//! (spec/ast.md §18.14.13, WP-5693).
//!
//! Two runs of a key can print one text and name different declarations
//! (`first<A, t>` where each run's `t` is a typedef of its own namespace).
//! [`named_decls`] lists what a record's arguments and root name, as words
//! that are equal exactly when the declarations are the same, so "names the
//! same" is an equivalence relation: whether a key is order-dependent cannot
//! depend on which of its runs made the record.
//!
//! Template parameters are not listed: the text holds them by position. Of
//! a type's sugar the walk reads what the printer prints and no more: two
//! spellings of one text do not differ in a name that neither shows. Where
//! the printer leaves something out, the walk lists it: the number that a
//! substituted `sizeof...(P)` stands for, the answer of a `requires { }`, the
//! type of a substituted `1`, the values and types in a `...`. For
//! `requires { }` and `...` it also lists the place where they are written.
//! Every `match` here names every kind. A kind added later does not compile
//! until it has a rule; one without a rule of its own is equal only to an
//! expression written at the same place.

use kiln_source::Loc;

use crate::Ast;
use crate::decl::DeclKind;
use crate::expr::{
    ExprFlags, ExprKind as K, GenericControl, OffsetofComponent, OffsetofNode, TypeidOperand,
};
use crate::ids::{ArgListId, DeclId, ExprId, ListId, NnsId, QualType, RawId, TemplateNameId};
use crate::reflect::Reflectee;
use crate::templates::Requirement;
use crate::types::{
    ArgView, ExcSpec, ExprOperand, Nns, TemplateArg, TemplateName, TypeOfOperand, TypeView,
};

/// Nodes one record's walk visits before it gives up.
const MAX_NODES: u32 = 1 << 20;

/// The tag words of [`named_decls`].
#[derive(Clone, Copy)]
#[repr(u32)]
enum Tag {
    /// A declaration: its first one.
    Decl = 1,
    /// A typedef or alias: its name and the type it denotes.
    Alias,
    /// A function parameter: its type and where it is written.
    Parm,
    /// The declarations an unresolved name's lookup found.
    Found,
    /// A using-declaration a name came through.
    Through,
    /// A constant value.
    Value,
    /// The canonical form of an expression.
    Profile,
    /// A default argument of a template template parameter's own list.
    Default,
    /// A member's name, where the text does not hold it.
    Member,
    /// An expression without a rule: where it is written.
    Place,
    /// The walk gave up: equal to nothing but the same record.
    GaveUp,
}

enum Work {
    Expr(ExprId),
    Type(QualType),
    Args(ArgListId),
    Arg(TemplateArg),
    Nns(NnsId),
    Template(TemplateNameId),
}

/// The words of the declarations named by argument list `args` and type
/// `root`.
pub(super) fn named_decls(ast: &Ast, args: ArgListId, root: Option<QualType>) -> Vec<u32> {
    let mut w = Walk { ast, out: Vec::new(), stack: Vec::new(), hidden: false };
    w.stack.push(Work::Args(args));
    w.stack.extend(root.map(Work::Type));
    let mut left = MAX_NODES;
    while let Some(x) = w.stack.pop() {
        if left == 0 {
            w.out.extend([Tag::GaveUp as u32, args.raw(), root.map_or(0, QualType::to_raw)]);
            break;
        }
        left -= 1;
        match x {
            Work::Expr(e) => w.expr(e),
            Work::Type(q) => {
                if w.hidden {
                    w.out.extend([Tag::Value as u32, ast.types.canonical(q).to_raw()]);
                }
                w.ty(q);
            }
            Work::Args(l) => w.stack.extend(ast.types.args(l).iter().rev().copied().map(Work::Arg)),
            Work::Arg(a) => w.arg(a),
            Work::Nns(n) => w.nns(n),
            Work::Template(n) => w.template(n),
        }
    }
    w.out
}

struct Walk<'a> {
    ast: &'a Ast,
    out: Vec<u32>,
    stack: Vec<Work>,
    /// The walk has met an expression whose parts the text does not hold.
    /// From there on it lists values and types too.
    hidden: bool,
}

impl Walk<'_> {
    fn exprs(&mut self, l: ListId) {
        self.stack.extend(self.ast.lists.iter::<ExprId>(l).map(Work::Expr));
    }

    fn loc(&mut self, l: Loc) {
        let raw = l.to_raw();
        self.out.push(raw);
    }

    /// Declaration `d`. Only the first declaration counts, so a
    /// redeclaration names the same one. A typedef or alias counts by its
    /// name and the type it denotes, wherever it is declared (the flag says
    /// that two runs differ, not that an edit cannot part them). A function
    /// parameter is the same in a pattern and in
    /// its instantiations when it has one type there.
    fn decl(&mut self, d: DeclId) {
        let ast = self.ast;
        let first = ast.first(d);
        let n = ast.decls.get(first);
        match n.kind() {
            DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm => {}
            DeclKind::TemplateTemplateParm => self.parm_defaults(first),
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                // No type name gets here: lookup through a using-declaration
                // gives the type of its target, and Sema makes no `Using`
                // type.
                let target = ast.strip_shadow(d);
                let ctx = ast.decls.get(d).ctx().map_or(0, |c| ast.first(c).raw());
                self.out.extend([Tag::Through as u32, ctx]);
                if target != d {
                    self.decl(target);
                }
            }
            DeclKind::Typedef | DeclKind::TypeAlias if let Some(q) = n.ty() => {
                let name = n.name().as_ident().map_or(0, |s| s.index() + 1);
                self.out.extend([Tag::Alias as u32, name, ast.types.canonical(q).to_raw()]);
            }
            DeclKind::ParmVar
                if n.loc().is_valid()
                    && let Some(q) = n.ty() =>
            {
                self.out.extend([Tag::Parm as u32, ast.types.canonical(q).to_raw()]);
                self.loc(n.loc());
            }
            _ => self.out.extend([Tag::Decl as u32, first.raw()]),
        }
    }

    /// The default arguments in template template parameter `d`'s own list:
    /// `X<>` names them.
    fn parm_defaults(&mut self, d: DeclId) {
        let ast = self.ast;
        let Some(l) = ast.template_parm(d).and_then(|p| p.params) else { return };
        let l = ast.templates.param_list(l).params;
        for p in ast.lists.iter::<DeclId>(l) {
            let tt = &ast.templates;
            let owner = tt.inherited_defaults.get(p).copied().unwrap_or(p);
            if let Some(&a) = tt.defaults.get(owner) {
                let c = ast.types.canonical_arg(a);
                self.out.extend([Tag::Default as u32, c.kind as u32, c.a, c.b]);
            }
        }
    }

    /// The declarations lookup found for an unresolved name: a set, each by
    /// its first declaration.
    fn found(&mut self, l: impl Iterator<Item = DeclId>) {
        let ast = self.ast;
        let mut v: Vec<u32> = l.map(|d| ast.first(ast.strip_shadow(d)).raw()).collect();
        v.sort_unstable();
        v.dedup();
        self.out.extend([Tag::Found as u32, v.len() as u32]);
        self.out.extend(v);
    }

    fn arg(&mut self, a: TemplateArg) {
        match a.view() {
            ArgView::Null => {}
            ArgView::Type(q) => self.stack.push(Work::Type(q)),
            ArgView::Value { ty, value } => self.value(ty, value.raw()),
            ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                self.stack.push(Work::Template(n));
            }
            ArgView::Expr { expr, .. } => self.stack.push(Work::Expr(expr)),
            ArgView::Profile(p) => self.out.extend([Tag::Profile as u32, p.raw()]),
            ArgView::Pack(l) => self.stack.push(Work::Args(l)),
        }
    }

    /// Values are interned, so one word tells two apart. A value whose type
    /// the text tells prints all there is of it.
    fn value(&mut self, ty: QualType, value: u32) {
        let c = self.ast.types.canonical(ty);
        if self.hidden || !self.shows_type(c) {
            self.out.extend([Tag::Value as u32, c.to_raw(), value]);
        }
    }

    fn operand(&mut self, o: ExprOperand) {
        match o {
            ExprOperand::Expr(e) => self.stack.push(Work::Expr(e)),
            ExprOperand::Profile(p) => self.out.extend([Tag::Profile as u32, p.raw()]),
        }
    }

    fn nns(&mut self, n: NnsId) {
        match self.ast.types.nns_view(n) {
            Nns::Global => {}
            // The name after it says which namespace.
            Nns::Namespace { prefix, .. } | Nns::Identifier { prefix, .. } => {
                self.stack.extend(prefix.map(Work::Nns));
            }
            Nns::NamespaceAlias { prefix, alias, .. } => {
                self.decl(alias);
                self.stack.extend(prefix.map(Work::Nns));
            }
            Nns::Type { prefix, ty, .. } => {
                self.stack.push(Work::Type(ty));
                self.stack.extend(prefix.map(Work::Nns));
            }
            Nns::Splice(e) => self.stack.push(Work::Expr(e)),
        }
    }

    fn template(&mut self, n: TemplateNameId) {
        let ast = self.ast;
        match ast.types.template_name_view(n) {
            TemplateName::Template(d) => self.decl(d),
            TemplateName::Qualified { nns, underlying, .. } => {
                self.stack.extend([Work::Template(underlying), Work::Nns(nns)]);
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => self.stack.push(Work::Nns(nns)),
            TemplateName::TemplateTemplateParm { decl, .. } => self.parm_defaults(decl),
            // The text holds their positions.
            TemplateName::CanonTemplateTemplateParm { .. }
            | TemplateName::SubstTemplateTemplateParmPack { .. } => {}
            TemplateName::SubstTemplateTemplateParm { replacement, .. } => {
                self.stack.push(Work::Template(replacement));
            }
            TemplateName::Using { shadow, .. } => self.decl(shadow),
            TemplateName::Overloaded(set) => {
                self.found(ast.types.name_decls(set).iter().copied());
            }
            TemplateName::Splice { expr, .. } => self.stack.push(Work::Expr(expr)),
            TemplateName::SpliceProfile(p) => self.out.extend([Tag::Profile as u32, p.raw()]),
        }
    }

    /// A class: a specialization is its template and the arguments it
    /// prints, as a template-id naming it is.
    fn record(&mut self, d: DeclId) {
        let ast = self.ast;
        let Some((template, args)) = ast.spec_info(d).map(|(_, s)| (s.template, s.print_args))
        else {
            return self.decl(d);
        };
        self.decl(template);
        self.stack.push(Work::Args(ast.templates.args_as_written(d).unwrap_or(args)));
    }

    #[allow(clippy::too_many_lines, reason = "one arm per TypeView variant")]
    fn ty(&mut self, q: QualType) {
        let ast = self.ast;
        let types = &ast.types;
        match types.view(q.ty()) {
            // Positions, which the text holds, and types that name nothing.
            // A width or an array's size prints as its number.
            TypeView::Invalid
            | TypeView::Builtin(_)
            | TypeView::BitInt { .. }
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::TemplateTypeParm(_)
            | TypeView::SubstTemplateTypeParmPack { .. } => {}
            TypeView::DependentBitInt { width, .. } => self.operand(width),
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::PackExpansion { pattern: x, .. }
            | TypeView::UnaryTransform { base: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::PackIndexing { selected: Some(x), .. }
            | TypeView::Decayed { adjusted: x, .. } => self.stack.push(Work::Type(x)),
            // As the printer: a dependent argument as written, else its
            // canonical type, whose names are what the text holds.
            TypeView::SubstTemplateTypeParm { replacement: x, .. } => {
                let x = if ast.types.is_dependent(x) { x } else { types.canonical(x) };
                self.stack.push(Work::Type(x));
            }
            TypeView::QualifiedArray { base, .. } => {
                self.stack.push(Work::Type(QualType::unqual(base)));
            }
            TypeView::MemberPointer { pointee, class } => {
                self.stack.extend([Work::Type(QualType::unqual(class)), Work::Type(pointee)]);
            }
            TypeView::ConstantArray(a) => self.stack.push(Work::Type(a.elem)),
            TypeView::VariableArray { elem, size } => {
                self.stack.extend([Work::Type(elem), Work::Expr(size)]);
            }
            TypeView::Vector { elem, .. } => self.stack.push(Work::Type(elem)),
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                self.stack.push(Work::Type(elem));
                self.operand(size);
            }
            TypeView::Function(p) => {
                match types.exc_spec(&p) {
                    ExcSpec::None
                    | ExcSpec::Nothrow
                    | ExcSpec::DynamicNone
                    | ExcSpec::NothrowAttr
                    | ExcSpec::BasicNoexcept => {}
                    ExcSpec::NoexceptExpr { expr, .. } => self.stack.push(Work::Expr(expr)),
                    ExcSpec::Dynamic(l) => {
                        self.stack
                            .extend(types.type_list_types(l).iter().rev().copied().map(Work::Type));
                    }
                    ExcSpec::DependentNoexcept(p) => {
                        self.out.extend([Tag::Profile as u32, p.raw()]);
                    }
                    ExcSpec::Deferred(d) => self.decl(d),
                }
                self.stack.extend(types.params(&p).iter().rev().copied().map(Work::Type));
                self.stack.push(Work::Type(p.ret()));
            }
            TypeView::Record(d) => self.record(d),
            TypeView::Enum(d) | TypeView::UnresolvedUsing(d) => self.decl(d),
            TypeView::Typedef { decl, .. } => self.decl(decl),
            TypeView::Using { shadow, .. } => self.decl(shadow),
            TypeView::Elaborated { nns, named, .. } => {
                self.stack.push(Work::Type(named));
                self.stack.extend(nns.map(Work::Nns));
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.stack.extend([Work::Args(args), Work::Template(name)]);
            }
            TypeView::InjectedClassName { injected, .. } => self.stack.push(Work::Type(injected)),
            TypeView::DependentName { nns, .. } => self.stack.push(Work::Nns(nns)),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.stack.extend([Work::Args(args), Work::Nns(nns)]);
            }
            TypeView::PackIndexing { pattern, index, .. } => {
                self.stack.push(Work::Type(pattern));
                self.operand(index);
            }
            TypeView::Decltype { expr, .. } => self.stack.push(Work::Expr(expr)),
            TypeView::DependentDecltype(p) => self.out.extend([Tag::Profile as u32, p.raw()]),
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.stack.push(Work::Expr(e)),
                TypeOfOperand::Type(t) => self.stack.push(Work::Type(t)),
                TypeOfOperand::Profile(p) => self.out.extend([Tag::Profile as u32, p.raw()]),
            },
            TypeView::Auto { deduced: Some(x), .. }
            | TypeView::DeducedTemplateSpecialization { deduced: Some(x), .. }
                if x != QualType::DEPENDENT =>
            {
                self.stack.push(Work::Type(x));
            }
            TypeView::Auto { concept, args, .. } => {
                self.stack.extend(args.map(Work::Args));
                if let Some(c) = concept {
                    self.decl(c);
                }
            }
            TypeView::DeducedTemplateSpecialization { name, .. } => {
                self.stack.push(Work::Template(name));
            }
            TypeView::Splice { operand, .. } => self.operand(operand),
        }
    }

    /// What every named use of a declaration can carry beside it: a
    /// qualifier, the written template arguments, the shadow it came through.
    fn name_extra(&mut self, e: ExprId) {
        let ast = self.ast;
        let x = ast.exprs.decl_ref_extra(e);
        let m = ast.member_access_name(e);
        let args = m.and_then(|m| m.template_args).or(x.and_then(|x| x.template_args));
        let nns = m.and_then(|m| m.qualifier).or(x.and_then(|x| x.qualifier));
        self.stack.extend(args.map(Work::Args));
        self.stack.extend(nns.map(Work::Nns));
        if let Some(f) = x.and_then(|x| x.found_decl)
            && ast.strip_shadow(f) != f
        {
            self.decl(f);
        }
    }

    fn children(&mut self, e: ExprId) {
        let c = self.ast.exprs.children(e, &self.ast.lists);
        self.stack.extend(c.into_iter().rev().map(Work::Expr));
    }

    /// Where `e` is written, with its parts hidden.
    fn hide_at(&mut self, e: ExprId) {
        self.out.push(Tag::Place as u32);
        self.loc(self.ast.begin_loc(e));
        self.hidden = true;
    }

    /// Whether the text of a constant tells its canonical type `c`: the
    /// printer has a suffix or prefix for these. It prints `1` for a `short`,
    /// `'\x01'` for a `signed char` and an `unsigned char`, `nullptr` for a
    /// null pointer of any type and `&x` for a `void *` made of it.
    fn shows_type(&self, c: QualType) -> bool {
        use crate::types::BuiltinType as B;
        matches!(
            self.ast.types.builtin(c),
            Some(
                B::Bool
                    | B::Char
                    | B::WChar
                    | B::Char8
                    | B::Char16
                    | B::Char32
                    | B::Int
                    | B::UInt
                    | B::Long
                    | B::ULong
                    | B::LongLong
                    | B::ULongLong
                    | B::Float
                    | B::Double
                    | B::LongDouble
                    | B::NullPtr
            )
        )
    }

    /// The value of a literal that the text does not hold.
    fn literal(&mut self, e: ExprId) {
        let exprs = &self.ast.exprs;
        let n = exprs.get(e);
        let ty = self.ast.types.canonical(n.ty()).to_raw();
        self.out.extend([Tag::Value as u32, ty, u32::from(n.aux()), n.a(), n.b()]);
    }

    /// An expression without a rule of its own: where it is written, and
    /// everything written in it.
    fn place(&mut self, e: ExprId) {
        self.hide_at(e);
        let mut v = Vec::new();
        self.ast.expr_written_exprs(e, &mut v);
        self.stack.extend(v.into_iter().rev().map(Work::Expr));
        self.children(e);
    }

    #[allow(clippy::too_many_lines, reason = "one arm per expression kind")]
    fn expr(&mut self, e: ExprId) {
        let ast = self.ast;
        let exprs = &ast.exprs;
        let node = *exprs.get(e);
        // `ts...[0]` is printed for the element it selected.
        if let Some(&orig) = ast.templates.pack_index_origin.get(e) {
            self.hidden = true;
            self.stack.push(Work::Expr(orig));
        }
        let written = |e| exprs.cast_written_type(e).unwrap_or(node.ty());
        // Printed as `...`, whatever is in them.
        if let K::BinaryConditionalOperator
        | K::ImplicitValueInitExpr
        | K::CXXParenListInitExpr
        | K::ArrayInitLoopExpr
        | K::CompoundLiteralExpr
        | K::DesignatedInitUpdateExpr
        | K::OpaqueValueExpr
        | K::CXXThrowExpr
        | K::CXXTypeidExpr
        | K::CXXReflectExpr
        | K::CXXSpliceExpr = node.kind()
        {
            self.hide_at(e);
        }
        match node.kind() {
            // ----- values that name nothing
            // `sizeof...(P)` is printed for the number of elements.
            K::IntegerLiteral
            | K::FloatingLiteral
            | K::CharacterLiteral
            | K::StringLiteral
            | K::CXXBoolLiteralExpr => {
                if self.hidden || ast.templates.size_of_pack_origin.contains(e) {
                    self.literal(e);
                }
            }
            K::CXXNullPtrLiteralExpr
            | K::GNUNullExpr
            | K::CXXThisExpr
            | K::ArrayInitIndexExpr
            | K::NoInitExpr => {}

            // ----- names
            K::DeclRefExpr | K::MemberExpr => {
                if node.kind() == K::MemberExpr {
                    self.children(e);
                    self.stack.extend(exprs.dtor_written_type(e).map(Work::Type));
                    self.stack.extend(exprs.conv_written_type(e).map(Work::Type));
                }
                self.decl(exprs.decl(e));
                self.name_extra(e);
            }
            K::UnresolvedLookupExpr => {
                self.found(ast.lists.iter::<DeclId>(ListId::new(node.b())));
                self.stack.extend(ast.templates.expr_targs.get(e).copied().map(Work::Args));
                self.stack.extend(ast.templates.expr_nns.get(e).copied().map(Work::Nns));
            }
            // Looked up when it is instantiated: only its qualifier and its
            // object name anything here (spec/ast.md §18.14.13).
            K::DependentScopeDeclRefExpr => {
                self.stack.extend(ast.templates.expr_targs.get(e).copied().map(Work::Args));
                self.stack.extend(NnsId::from_raw(node.a()).map(Work::Nns));
            }
            K::CXXDependentScopeMemberExpr => {
                self.stack.extend(ast.templates.expr_targs.get(e).copied().map(Work::Args));
                self.stack.extend(ast.templates.expr_nns.get(e).copied().map(Work::Nns));
                self.children(e);
            }
            K::SizeOfPackExpr => {
                if let Some(d) = DeclId::from_raw(node.a()) {
                    self.decl(d);
                }
                self.stack
                    .extend(ast.templates.size_of_pack_partial.get(e).copied().map(Work::Args));
            }
            K::ConceptSpecializationExpr => {
                if let Some(c) = DeclId::from_raw(node.a()) {
                    self.decl(c);
                }
                self.stack.extend(exprs.concept_spec_args(e).map(Work::Args));
            }
            K::AddrLabelExpr => self.decl(exprs.addr_label(e)),
            K::CXXDefaultArgExpr => self.decl(exprs.default_arg_param(e)),
            K::CXXDefaultInitExpr => self.decl(exprs.default_init_field(e)),

            // ----- operators and other nodes that are their operands
            K::UnaryExprOrTypeTraitExpr if node.has(ExprFlags::ARG_IS_TYPE) => {
                self.stack.extend(exprs.trait_type_arg(e).map(Work::Type));
            }
            // Printed as the constant alone.
            K::SubstNonTypeTemplateParmExpr => {
                let c = ast.types.canonical(node.ty());
                if !self.shows_type(c) {
                    self.out.extend([Tag::Value as u32, c.to_raw()]);
                }
                self.children(e);
            }
            K::UnaryExprOrTypeTraitExpr
            | K::CXXConstructExpr
            | K::UnaryOperator
            | K::BinaryOperator
            | K::CompoundAssignOperator
            | K::ConditionalOperator
            | K::BinaryConditionalOperator
            | K::ArraySubscriptExpr
            | K::ParenExpr
            | K::CallExpr
            | K::CXXMemberCallExpr
            | K::CXXOperatorCallExpr
            | K::ParenListExpr
            | K::ImplicitCastExpr
            | K::CXXStdInitializerListExpr
            | K::ArrayInitLoopExpr
            | K::DesignatedInitUpdateExpr
            | K::DesignatedInitExpr
            | K::MaterializeTemporaryExpr
            | K::CXXBindTemporaryExpr
            | K::ExprWithCleanups
            | K::ConstantExpr
            | K::CXXDeleteExpr
            | K::CXXThrowExpr
            | K::CXXNoexceptExpr
            | K::PackExpansionExpr
            | K::CXXFoldExpr
            | K::IntegerPackExpr => self.children(e),
            K::InitListExpr => match exprs.syntactic_list(e) {
                Some(s) => self.stack.push(Work::Expr(s)),
                None => self.children(e),
            },
            K::OpaqueValueExpr => self.stack.extend(exprs.opaque_source(e).map(Work::Expr)),
            K::PseudoObjectExpr => {
                self.stack.push(Work::Expr(exprs.pseudo_syntactic(e, &ast.lists)));
            }
            K::CXXRewrittenBinaryOperator => self.exprs(exprs.rewritten_written(e).1),
            K::PackIndexingExpr => {
                self.stack.extend(
                    [node.b(), node.a()].into_iter().filter_map(ExprId::from_raw).map(Work::Expr),
                );
            }

            // ----- with a type written in them
            K::CStyleCastExpr
            | K::CXXFunctionalCastExpr
            | K::CXXStaticCastExpr
            | K::CXXConstCastExpr
            | K::CXXReinterpretCastExpr
            | K::CXXDynamicCastExpr
            | K::BuiltinBitCastExpr
            | K::CXXTemporaryObjectExpr
            | K::CXXScalarValueInitExpr
            | K::ImplicitValueInitExpr
            | K::CXXParenListInitExpr => {
                self.children(e);
                self.stack.push(Work::Type(written(e)));
            }
            K::CXXUnresolvedConstructExpr => {
                self.children(e);
                self.stack.push(Work::Type(exprs.unresolved_construct_type(e)));
            }
            K::CompoundLiteralExpr => {
                self.children(e);
                self.stack.push(Work::Type(exprs.compound_literal_written_type(e)));
            }
            K::CXXNewExpr => {
                self.children(e);
                let t = exprs.cast_written_type(e).unwrap_or(exprs.new_extra(e).allocated_ty);
                self.stack.push(Work::Type(t));
            }
            K::CXXPseudoDestructorExpr => {
                let (base, _, destroyed) = exprs.pseudo_destructor(e);
                self.stack.extend([Work::Type(destroyed), Work::Expr(base)]);
            }
            K::CXXTypeidExpr => match exprs.typeid_operand(e) {
                TypeidOperand::Type(t) => self.stack.push(Work::Type(t)),
                TypeidOperand::Expr(o) => self.stack.push(Work::Expr(o)),
            },
            K::TypeTraitExpr => {
                self.stack
                    .extend(ast.lists.iter::<QualType>(exprs.type_trait_args(e)).map(Work::Type));
            }
            K::ArrayTypeTraitExpr => {
                self.stack.extend(exprs.array_trait(e).dim.map(Work::Expr));
                self.stack.push(Work::Type(exprs.array_trait_type(e)));
            }
            K::ExpressionTraitExpr => {
                self.stack.push(Work::Expr(exprs.expression_trait_operand(e)));
            }
            K::OffsetOfExpr => {
                self.hidden = true;
                self.children(e);
                if let Some((t, nodes)) = exprs.offsetof_designator(e) {
                    self.stack.push(Work::Type(t));
                    for n in nodes {
                        match *n {
                            OffsetofNode::Base { class } => self.decl(class),
                            OffsetofNode::Field { field, .. } => self.decl(field),
                            OffsetofNode::Index { .. } => self.hide_at(e),
                        }
                    }
                } else if let Some((t, parts)) = exprs.offsetof_pattern(e) {
                    // The text holds no member name (WP-5738).
                    self.stack.push(Work::Type(t));
                    for p in parts {
                        match *p {
                            OffsetofComponent::Field { name, .. } => {
                                self.out.extend([Tag::Member as u32, name.index()]);
                            }
                            OffsetofComponent::Index { index, .. } => {
                                self.hide_at(e);
                                self.stack.push(Work::Expr(index));
                            }
                        }
                    }
                }
            }
            K::RequiresExpr => {
                let Some(r) = ast.requires_of(e) else { return self.place(e) };
                // Substitution keeps the answer and drops the requirements, and
                // `requires { }` is printed for every one of them.
                if ast.templates.requirements(r).is_empty() {
                    let answer = exprs.satisfied(e).map_or(2, u32::from);
                    self.out.extend([Tag::Value as u32, answer]);
                    return self.place(e);
                }
                for p in ast.lists.iter::<DeclId>(r.params) {
                    self.stack.extend(ast.decls.get(p).ty().map(Work::Type));
                }
                for req in ast.templates.requirements(r) {
                    match *req {
                        Requirement::Simple(s) | Requirement::Nested(s) => {
                            self.stack.push(Work::Expr(s));
                        }
                        Requirement::Type(t, _) => self.stack.push(Work::Type(t)),
                        Requirement::Compound { expr, constraint, .. } => {
                            self.stack.push(Work::Expr(expr));
                            self.stack.extend(constraint.map(Work::Expr));
                        }
                    }
                }
            }
            K::CXXSpliceExpr => {
                self.stack.extend(exprs.splice_template_args(e).map(Work::Args));
                self.stack.push(Work::Expr(exprs.splice_operand(e)));
                self.stack.extend(exprs.splice_base(e).map(|(b, _)| Work::Expr(b)));
            }
            K::CXXReflectExpr => {
                if let Some(v) = exprs.reflect_value(e) {
                    self.out.extend([Tag::Value as u32, v.raw()]);
                }
                if let Some(name) = exprs.reflect_dependent_name(e) {
                    self.stack.push(Work::Expr(name));
                    return;
                }
                self.stack.extend(ast.templates.expr_targs.get(e).copied().map(Work::Args));
                self.stack.extend(ast.templates.expr_nns.get(e).copied().map(Work::Nns));
                match ast.reflect_operand(e) {
                    Reflectee::Type(t) => self.stack.push(Work::Type(t)),
                    Reflectee::Template(t) => self.stack.push(Work::Template(t)),
                    Reflectee::Decl(d) | Reflectee::Namespace(d) | Reflectee::NamespaceAlias(d) => {
                        self.decl(d);
                    }
                    Reflectee::Null
                    | Reflectee::Value(_)
                    | Reflectee::Object(_)
                    | Reflectee::BaseSpec(..)
                    | Reflectee::DataMemberSpec(_)
                    | Reflectee::Annotation(_)
                    | Reflectee::FnParam(..) => self.place(e),
                }
            }

            // ----- no rule: equal only at the same place
            K::GenericSelectionExpr => {
                if let GenericControl::Type(t, _) = exprs.generic_control(e, &ast.lists) {
                    self.stack.push(Work::Type(t));
                }
                for a in exprs.generic_assocs(e, &ast.lists) {
                    self.stack.extend(a.ty.map(Work::Type));
                }
                self.place(e);
            }
            K::LambdaExpr => {
                self.decl(exprs.lambdas.get(exprs.lambda_id(e)).closure);
                self.place(e);
            }
            // Its statements are not walked: each substitution builds its own.
            K::StmtExpr => {
                self.out.extend([Tag::Place as u32, exprs.stmt_expr_body(e).raw()]);
                self.place(e);
            }
            K::VAArgExpr | K::ConvertVectorExpr => {
                self.stack.push(Work::Type(written(e)));
                self.place(e);
            }
            K::UserDefinedLiteral
            | K::ImaginaryLiteral
            | K::EmbedExpr
            | K::PredefinedExpr
            | K::SourceLocExpr
            | K::UnresolvedMemberExpr
            | K::SubstNonTypeTemplateParmPackExpr
            | K::FunctionParmPackExpr
            | K::CXXInheritedCtorInitExpr
            | K::CoawaitExpr
            | K::DependentCoawaitExpr
            | K::CoyieldExpr
            | K::ChooseExpr
            | K::AtomicExpr
            | K::ShuffleVectorExpr
            | K::ExtVectorElementExpr
            | K::RecoveryExpr
            | K::CXXExpansionSelectExpr => self.place(e),
        }
    }
}
