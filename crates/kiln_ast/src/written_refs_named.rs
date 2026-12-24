//! What two spellings of one substitution key name (spec/ast.md §18.14.13,
//! WP-5693).
//!
//! Two runs of a key can print one text and mean different things (`first<A,
//! t>` where each run's `t` is a typedef of its own namespace, `sizeof(h(A()))`
//! where the lookup sets of `h` differ, two expressions that both print
//! `...`). [`Named::of`] takes a record's arguments and root apart into words
//! that say all of it, and [`Named::same_as`] compares them, so "names the
//! same" is an equivalence relation: whether a key is order-dependent cannot
//! depend on which of its runs made the record.
//!
//! The walk is total. Each header, side record and view is taken apart
//! without `..`, each `match` names every variant, and each field is either
//! compared or named here with the reason why it is not. What has no rule is
//! a [limit](Walk::limit): it is equal to the very same node only, so that a
//! form nobody thought of counts as a difference. A form is left out where two
//! runs that differ in it have the same meaning now and an edit that parts
//! them changes something that is compared.
//!
//! The words of a node come before those of its parts and hold the number of
//! them, so equal words are equal trees.

use crate::Ast;
use crate::attr::AttrKind;
use crate::decl::{DeclFlags, DeclKind, ParamData, PayloadClass};
use crate::expr::{
    CastKind, CompoundAssignExtra, DeclRefExtra, Designator, ExprKind as K, ExprParts,
    InitListExtra, NewExtra, OffsetofComponent, OffsetofNode, OverloadedMember,
};
use crate::ids::{ArgListId, DeclId, ExprId, ListId, NnsId, QualType, RawId, TemplateNameId};
use crate::roles::{Role, expr_roles};
use crate::templates::{ExprTemplateParts, Requirement, TemplateParmInfo};
use crate::types::{
    ArgView, ConstArray, ExcSpec, ExprOperand, FuncProto, Nns, TemplateArg, TemplateName, TypeKind,
    TypeOfOperand, TypeView, VectorKind,
};

/// Nodes one record's walk visits before it gives up.
const MAX_NODES: u32 = 1 << 20;

/// The words that say what follows, where a type's or an expression's kind
/// does not: above every kind.
#[derive(Clone, Copy)]
#[repr(u32)]
enum Tag {
    /// A declaration: its first one.
    Decl = 0x1000,
    /// A typedef or alias.
    Alias,
    /// A function parameter.
    Parm,
    /// A template parameter: compared through [`Named::parms`].
    TemplateParm,
    /// A constant.
    Value,
    /// A form without a rule, or a walk that gave up.
    Limit,
    /// The other forms of an argument.
    NullArg,
    TypeArg,
    TemplateArg,
    TemplateExpansionArg,
    ExprArg,
    PackArg,
    /// The forms of a nested-name-specifier.
    Global,
    Namespace,
    TypeQualifier,
    NameQualifier,
    /// The forms of a template name.
    QualifiedTemplate,
    TemplateNamed,
}

enum Work {
    Expr(ExprId),
    Type(QualType),
    Args(ArgListId),
    Arg(TemplateArg),
    Nns(NnsId),
    Template(TemplateNameId),
}

/// A template parameter that a record names.
struct Parm {
    kind: DeclKind,
    /// Its depth, its index and whether it is a pack.
    at: (u32, u32, bool),
    /// Its declaration, unless only the canonical type is left.
    decl: Option<DeclId>,
}

/// What a record's arguments and root name.
pub(super) struct Named {
    words: Vec<u32>,
    parms: Vec<Parm>,
}

impl Named {
    /// What the argument list `args` and the type `root` name.
    pub(super) fn of(ast: &Ast, args: ArgListId, root: Option<QualType>) -> Named {
        let named = Named { words: Vec::new(), parms: Vec::new() };
        let mut w = Walk { ast, named, stack: Vec::new() };
        w.push(Work::Args(args));
        if let Some(q) = w.opt(root) {
            w.push(Work::Type(q));
        }
        let mut left = MAX_NODES;
        while let Some(x) = w.stack.pop() {
            if left == 0 {
                w.limit(args.raw());
                w.limit(root.map_or(0, QualType::to_raw));
                break;
            }
            left -= 1;
            match x {
                Work::Expr(e) => w.expr(e),
                Work::Type(q) => w.ty(q),
                Work::Args(l) => w.args(l),
                Work::Arg(a) => w.arg(a),
                Work::Nns(n) => w.nns(n),
                Work::Template(n) => w.template(n),
            }
        }
        w.named
    }

    /// Whether `other` names the same: equal words, and template parameters
    /// of one position or written at one place.
    pub(super) fn same_as(&self, ast: &Ast, other: &Named) -> bool {
        let same = |(p, q): (&Parm, &Parm)| {
            p.kind == q.kind
                && (p.at == q.at
                    || p.decl.zip(q.decl).is_some_and(|(p, q)| ast.same_written_parm(p, q)))
        };
        self.words == other.words
            && self.parms.len() == other.parms.len()
            && self.parms.iter().zip(&other.parms).all(same)
    }
}

struct Walk<'a> {
    ast: &'a Ast,
    named: Named,
    stack: Vec<Work>,
}

impl Walk<'_> {
    fn emit(&mut self, words: &[u32]) {
        self.named.words.extend_from_slice(words);
    }

    fn push(&mut self, w: Work) {
        self.stack.push(w);
    }

    /// Whether `x` is there; `x`.
    fn opt<T>(&mut self, x: Option<T>) -> Option<T> {
        self.emit(&[u32::from(x.is_some())]);
        x
    }

    /// A form without a rule: node `id` is equal to itself only.
    fn limit(&mut self, id: u32) {
        self.emit(&[Tag::Limit as u32, id]);
    }

    /// The canonical type of `q`.
    fn canon(&mut self, q: QualType) {
        self.emit(&[self.ast.types.canonical(q).to_raw()]);
    }

    /// Declaration `d`. Only the first declaration counts, so a
    /// redeclaration names the same one.
    fn decl(&mut self, d: DeclId) {
        let ast = self.ast;
        let first = ast.first(d);
        let n = ast.decls.get(first);
        match n.kind() {
            kind @ (DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm) => {
                let Some(p) = ast.template_parm(first) else { return self.limit(first.raw()) };
                let TemplateParmInfo {
                    depth,
                    index,
                    pack,
                    // `typename` and `class` mean the same.
                    typename_kw: _,
                    // Limits what the parameter can stand for: the argument
                    // list it stands in for is the key's, which is one.
                    constraint: _,
                    // Its defaults: `parm_defaults`. The forms and the kind
                    // limit what stands for it, as `constraint`.
                    params: _,
                    ttp_kind: _,
                } = *p;
                let at = (u32::from(depth), u32::from(index), pack);
                self.template_parm(kind, at, Some(first));
                if kind == DeclKind::NonTypeTemplateParm
                    && let Some(q) = n.ty()
                {
                    self.canon(q);
                }
            }
            // A typedef counts by its name and the type it denotes, wherever
            // it is declared (the flag says that two runs differ, not that an
            // edit cannot part them), and by its declaration when it can say
            // more than the canonical type (`plain_attrs`, `plain_sugar`).
            DeclKind::Typedef | DeclKind::TypeAlias if let Some(q) = n.ty() => {
                let name = n.name().as_ident().map_or(0, |s| s.index() + 1);
                self.emit(&[Tag::Alias as u32, name]);
                self.canon(q);
                let plain = self.plain_attrs(d) && self.plain_sugar(q);
                self.emit(&[if plain { 0 } else { first.raw() }]);
            }
            // A function parameter names its type; two of one position are the
            // same one, in a redeclaration and in an instantiation too, neither
            // of which knows the first declaration while its type is formed.
            DeclKind::ParmVar if let (Some(q), Some(p)) = (n.ty(), ast.decls.param(first)) => {
                // The type before its adjustment is lost to every use, a
                // default argument is a use's (`CXXDefaultArgExpr`).
                // Of `flags`, that it is a pack is in the type (an
                // expansion); the others limit a call, not the parameter.
                let ParamData { default_arg: _, original_ty: _, index, flags: _ } = *p;
                self.emit(&[Tag::Parm as u32]);
                self.canon(q);
                self.emit(&[p.scope_depth()]);
                self.emit(&[u32::from(index)]);
            }
            _ => self.emit(&[Tag::Decl as u32, first.raw()]),
        }
    }

    fn template_parm(&mut self, kind: DeclKind, at: (u32, u32, bool), decl: Option<DeclId>) {
        self.emit(&[Tag::TemplateParm as u32]);
        self.named.parms.push(Parm { kind, at, decl });
        if kind == DeclKind::TemplateTemplateParm {
            self.parm_defaults(decl);
        }
    }

    /// The default arguments in template template parameter `d`'s own list:
    /// `X<>` names them.
    fn parm_defaults(&mut self, d: Option<DeclId>) {
        let ast = self.ast;
        let tt = &ast.templates;
        let l = d.and_then(|d| ast.template_parm(d)).and_then(|p| p.params);
        let l = l.map_or(ListId::EMPTY, |l| tt.param_list(l).params);
        for p in ast.lists.iter::<DeclId>(l) {
            let owner = tt.inherited_defaults.get(p).copied().unwrap_or(p);
            if let Some(&a) = tt.defaults.get(owner) {
                let c = ast.types.canonical_arg(a);
                self.emit(&[c.kind as u32, c.a, c.b]);
            }
        }
        // Ends the list; no argument has this kind.
        self.emit(&[u32::MAX]);
    }

    /// Whether typedef `d` has no attribute that can change an answer. The
    /// list holds what is ignored (spec/ast.md §18.14.13), so an attribute
    /// that is not on it, a new one included, counts.
    fn plain_attrs(&self, d: DeclId) -> bool {
        let ast = self.ast;
        ast.self_and_prev(d).filter(|&r| ast.decls.get(r).has(DeclFlags::HAS_ATTRS)).all(|r| {
            ast.lists.iter::<crate::ids::AttrId>(ast.attrs.of_decl(r)).all(|a| {
                matches!(
                    ast.attrs.get(a).kind,
                    AttrKind::NODEBUG
                        | AttrKind::MAYBE_UNUSED
                        | AttrKind::UNUSED
                        | AttrKind::DEPRECATED
                )
            })
        })
    }

    /// Whether `q` says nothing that its canonical type does not: no part of
    /// it is written with such an attribute (`alignof` of what a pointer, a
    /// function or an array of the type gives reads it too), nor with an
    /// exception specification that the canonical type lacks. Every kind of
    /// type is named here, as in [`Walk::ty`].
    fn plain_sugar(&self, q: QualType) -> bool {
        let ast = self.ast;
        let types = &ast.types;
        if types.is_canonical(q.ty()) {
            return true;
        }
        let mut stack = vec![q];
        let mut left = 1 << 12;
        while let Some(x) = stack.pop() {
            // Written with nothing but itself.
            if types.is_canonical(x.ty()) {
                continue;
            }
            if left == 0 {
                return false;
            }
            left -= 1;
            match types.view(x.ty()) {
                TypeView::Typedef { decl, underlying } => {
                    if !self.plain_attrs(decl) {
                        return false;
                    }
                    stack.push(underlying);
                }
                TypeView::Attributed { .. } => return false,
                TypeView::Pointer(e)
                | TypeView::LValueRef(e)
                | TypeView::RValueRef(e)
                | TypeView::IncompleteArray(e)
                | TypeView::Complex(e)
                | TypeView::Atomic(e)
                | TypeView::Paren(e)
                | TypeView::ConstantArray(ConstArray { elem: e, size: _, size_expr: _ })
                | TypeView::VariableArray { elem: e, size: _ }
                | TypeView::DependentSizedArray { elem: e, size: _ }
                | TypeView::Vector { elem: e, count: _, kind: _, size_expr: _ }
                | TypeView::DependentVector { elem: e, size: _, kind: _ }
                | TypeView::ExtQual { base: e, word: _ }
                | TypeView::DependentAddrSpace { pointee: e, space: _ }
                | TypeView::Using { shadow: _, underlying: e }
                | TypeView::Elaborated { keyword: _, nns: _, named: e }
                | TypeView::InjectedClassName { pattern: _, injected: e }
                | TypeView::PackExpansion { pattern: e, num_expansions: _ }
                | TypeView::Decltype { expr: _, underlying: e } => stack.push(e),
                TypeView::QualifiedArray { quals: _, base } => stack.push(QualType::unqual(base)),
                TypeView::MemberPointer { pointee, class } => {
                    stack.extend([pointee, QualType::unqual(class)]);
                }
                TypeView::Function(p) => {
                    // Before C++17 no canonical type holds an exception
                    // specification, and `noexcept` of a call reads it.
                    let bare = |t: QualType| match types.view(t.ty()) {
                        TypeView::Function(p) => types.exc_spec(&p) == ExcSpec::None,
                        _ => false,
                    };
                    if !bare(x) && bare(types.canonical(x)) {
                        return false;
                    }
                    stack.push(p.ret);
                    stack.extend_from_slice(types.params(&p));
                }
                TypeView::Decayed { original, adjusted } => stack.extend([original, adjusted]),
                // Only an alias template's argument keeps what it is written
                // with; a class template's is its canonical type.
                TypeView::SubstTemplateTypeParm {
                    replacement,
                    associated,
                    index: _,
                    pack_index: _,
                } => {
                    if ast.subst_keeps_layout_sugar(associated) {
                        stack.push(replacement);
                    }
                }
                TypeView::TemplateSpecialization { name: _, args, underlying, alias } => {
                    stack.extend(underlying);
                    if alias {
                        self.type_args(args, &mut stack);
                    }
                }
                // Can turn out to be an alias template.
                TypeView::DependentTemplateSpecialization { keyword: _, nns: _, name: _, args }
                | TypeView::SubstTemplateTypeParmPack { associated: _, index: _, pack: args } => {
                    self.type_args(args, &mut stack);
                }
                TypeView::PackIndexing { pattern, index: _, selected } => {
                    stack.push(selected.unwrap_or(pattern));
                }
                TypeView::UnaryTransform { kind: _, base, result } => {
                    stack.push(result.unwrap_or(base));
                }
                TypeView::TypeOf { operand, underlying, unqual: _ } => {
                    stack.extend(underlying);
                    if let TypeOfOperand::Type(t) = operand {
                        stack.push(t);
                    }
                }
                TypeView::Auto { keyword: _, deduced: x, concept: _, args: _, pack: _ }
                | TypeView::DeducedTemplateSpecialization { name: _, deduced: x }
                | TypeView::Splice { operand: _, designated: x } => {
                    stack.extend(x.filter(|&x| x != QualType::DEPENDENT));
                }
                // These hold no type.
                TypeView::Invalid
                | TypeView::Builtin(_)
                | TypeView::BitInt { .. }
                | TypeView::DependentBitInt { .. }
                | TypeView::Record(_)
                | TypeView::Enum(_)
                | TypeView::UnresolvedUsing(_)
                | TypeView::TemplateTypeParm(_)
                | TypeView::CanonTemplateTypeParm { .. }
                | TypeView::DependentDecltype(_)
                // A member of a class: found by the class's canonical type.
                | TypeView::DependentName { .. } => {}
            }
        }
        true
    }

    /// Adds the types among the arguments `l` to `out`.
    fn type_args(&self, l: ArgListId, out: &mut Vec<QualType>) {
        for &a in self.ast.types.args(l) {
            match a.view() {
                ArgView::Type(q) => out.push(q),
                ArgView::Pack(l) => self.type_args(l, out),
                ArgView::Null
                | ArgView::Value { .. }
                | ArgView::Template(_)
                | ArgView::TemplateExpansion { .. }
                | ArgView::Expr { .. }
                | ArgView::Profile(_) => {}
            }
        }
    }

    /// The declarations a lookup found: a set, each by its first declaration
    /// and by the class whose using-declaration it came through, which can
    /// limit its access. A namespace's using-declaration says nothing more.
    fn found(&mut self, l: impl Iterator<Item = (DeclId, DeclId)>) {
        let ast = self.ast;
        let mut v: Vec<[u32; 2]> = l
            .map(|(d, found)| {
                let through = Some(found).filter(|&f| ast.strip_shadow(f) != f);
                let class = through
                    .and_then(|f| ast.decls.get(f).ctx())
                    .filter(|&c| ast.decls.get(c).kind().payload() == PayloadClass::Record);
                [ast.first(ast.strip_shadow(d)).raw(), class.map_or(0, |c| ast.first(c).raw() + 1)]
            })
            .collect();
        v.sort_unstable();
        v.dedup();
        self.emit(&[v.len() as u32]);
        self.emit(v.as_flattened());
    }

    fn args(&mut self, l: ArgListId) {
        let v = self.ast.types.args(l);
        self.emit(&[v.len() as u32]);
        for &a in v.iter().rev() {
            self.push(Work::Arg(a));
        }
    }

    fn arg(&mut self, a: TemplateArg) {
        match a.view() {
            ArgView::Null => self.emit(&[Tag::NullArg as u32]),
            ArgView::Type(q) => {
                self.emit(&[Tag::TypeArg as u32]);
                self.push(Work::Type(q));
            }
            ArgView::Value { ty, value } => {
                let c = self.ast.types.canonical(ty);
                match self.ast.consts.scalar(value) {
                    Some(crate::consts::Scalar::Int { bits, .. }) if bits.width() <= 64 => {
                        self.value(c, bits.words()[0]);
                    }
                    Some(crate::consts::Scalar::Bool { value, .. }) => {
                        self.value(c, u64::from(value));
                    }
                    // Values hold their type and are interned: the same one
                    // is the same value.
                    _ => self.limit(value.raw()),
                }
            }
            ArgView::Template(n) => {
                self.emit(&[Tag::TemplateArg as u32]);
                self.push(Work::Template(n));
            }
            ArgView::TemplateExpansion { name, num_expansions: None } => {
                self.emit(&[Tag::TemplateExpansionArg as u32]);
                self.push(Work::Template(name));
            }
            // A pattern of which only an outer pack is substituted.
            ArgView::TemplateExpansion { name, num_expansions: Some(n) } => {
                self.emit(&[n]);
                self.limit(name.raw());
            }
            // The profile is the canonical form of the expression.
            ArgView::Expr { expr, profile: _ } => {
                if !self.literal_arg(expr) {
                    self.emit(&[Tag::ExprArg as u32]);
                    self.push(Work::Expr(expr));
                }
            }
            ArgView::Profile(p) => self.limit(p.raw()),
            ArgView::Pack(l) => {
                self.emit(&[Tag::PackArg as u32]);
                self.push(Work::Args(l));
            }
        }
    }

    /// Constant `value` of type `to`. What a converted one was written as says
    /// nothing more: an argument that can still choose is not converted.
    fn value(&mut self, to: QualType, value: u64) {
        self.emit(&[Tag::Value as u32, value as u32, (value >> 32) as u32]);
        self.emit(&[to.to_raw()]);
    }

    /// Argument `e`, when it is a literal and nothing else: it says what its
    /// converted value does.
    fn literal_arg(&mut self, e: ExprId) -> bool {
        let ast = self.ast;
        let exprs = &ast.exprs;
        let to = ast.types.canonical(exprs.get(e).ty());
        let mut x = e;
        loop {
            let n = exprs.get(x);
            if !self.header_only(x) {
                return false;
            }
            x = match n.kind() {
                K::ConstantExpr => ExprId::new(n.a()),
                K::SubstNonTypeTemplateParmExpr => exprs.subst_replacement(x),
                K::ImplicitCastExpr if exprs.cast_kind(x) == CastKind::IntegralCast => {
                    ExprId::new(n.a())
                }
                K::IntegerLiteral | K::CXXBoolLiteralExpr | K::CharacterLiteral => {
                    let v = match n.kind() {
                        K::IntegerLiteral => exprs.int_value(x),
                        _ => Some(u64::from(n.a())),
                    };
                    let Some(v) = v else { return false };
                    self.value(to, v);
                    return true;
                }
                _ => return false,
            };
        }
    }

    fn operand(&mut self, o: ExprOperand) {
        match o {
            ExprOperand::Expr(e) => self.push(Work::Expr(e)),
            ExprOperand::Profile(p) => self.limit(p.raw()),
        }
    }

    fn nns(&mut self, n: NnsId) {
        let ast = self.ast;
        let prefix = match ast.types.nns_view(n) {
            Nns::Global => return self.emit(&[Tag::Global as u32]),
            Nns::Namespace { prefix, ns } => {
                self.emit(&[Tag::Namespace as u32, ast.first(ns).raw()]);
                prefix
            }
            // The namespace is the alias's.
            Nns::NamespaceAlias { prefix, alias, ns: _ } => {
                self.emit(&[Tag::Namespace as u32, ast.first(alias).raw()]);
                prefix
            }
            // `template` before a name that is one means nothing more.
            Nns::Type { prefix, ty, template_kw: _ } => {
                self.emit(&[Tag::TypeQualifier as u32]);
                self.push(Work::Type(ty));
                prefix
            }
            Nns::Identifier { prefix, name } => {
                self.emit(&[Tag::NameQualifier as u32, name.index()]);
                prefix
            }
            Nns::Splice(_) => return self.limit(n.raw()),
        };
        if let Some(p) = self.opt(prefix) {
            self.push(Work::Nns(p));
        }
    }

    fn template(&mut self, n: TemplateNameId) {
        let ast = self.ast;
        match ast.types.template_name_view(n) {
            TemplateName::Template(d) => self.decl(d),
            TemplateName::Qualified { nns, template_kw: _, underlying } => {
                self.emit(&[Tag::QualifiedTemplate as u32]);
                self.push(Work::Template(underlying));
                self.push(Work::Nns(nns));
            }
            TemplateName::DependentIdentifier { nns, name } => {
                self.emit(&[Tag::TemplateNamed as u32, name.index()]);
                self.push(Work::Nns(nns));
            }
            TemplateName::TemplateTemplateParm { decl, depth, index, pack } => {
                let at = (depth, index, pack);
                self.template_parm(DeclKind::TemplateTemplateParm, at, Some(decl));
            }
            // No rule: names are interned, as types are.
            TemplateName::DependentOperator { .. }
            | TemplateName::CanonTemplateTemplateParm { .. }
            | TemplateName::Using { .. }
            | TemplateName::Overloaded(_)
            | TemplateName::SubstTemplateTemplateParm { .. }
            | TemplateName::SubstTemplateTemplateParmPack { .. }
            | TemplateName::Splice { .. }
            | TemplateName::SpliceProfile(_) => self.limit(n.raw()),
        }
    }

    /// Whether `n` is a chain of namespaces: the declaration named after them
    /// says which they are.
    fn namespaces_only(&self, n: NnsId) -> bool {
        let mut n = Some(n);
        while let Some(x) = n {
            n = match self.ast.types.nns_view(x) {
                Nns::Global => None,
                Nns::Namespace { prefix, ns: _ } => prefix,
                _ => return false,
            };
        }
        true
    }

    /// The type `q` is written with, without the sugar that says nothing.
    fn written(&self, mut q: QualType) -> QualType {
        let ast = self.ast;
        let types = &ast.types;
        let mut cv = q.quals_bits();
        loop {
            q = match types.view(q.ty()) {
                // As the printer and the ABI: a dependent argument, and one
                // that keeps its alignment, as written, else its canonical
                // type. What it replaced is gone.
                TypeView::SubstTemplateTypeParm {
                    replacement: x,
                    associated,
                    index: _,
                    pack_index: _,
                } => {
                    let keeps = ast.subst_keeps_layout_sugar(associated) && !self.plain_sugar(x);
                    if keeps || types.is_dependent(x) { x } else { types.canonical(x) }
                }
                TypeView::Elaborated { keyword, nns, named }
                    if keyword == crate::types::TagKeyword::None
                        && nns.is_none_or(|n| self.namespaces_only(n)) =>
                {
                    named
                }
                TypeView::InjectedClassName { pattern: _, injected } => injected,
                TypeView::Paren(x) => x,
                // A parameter's type is the adjusted one.
                TypeView::Decayed { original: _, adjusted } => adjusted,
                _ => return QualType::new(q.ty(), cv),
            };
            cv |= q.quals_bits();
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per TypeView variant")]
    fn ty(&mut self, q: QualType) {
        let ast = self.ast;
        let types = &ast.types;
        let q = self.written(q);
        let kind = match types.kind(q.ty()) {
            // One specialization, and one parameter, written in two ways.
            TypeKind::Record => TypeKind::TemplateSpecialization,
            TypeKind::CanonTemplateTypeParm => TypeKind::TemplateTypeParm,
            k => k,
        };
        self.emit(&[kind as u32]);
        self.emit(&[u32::from(q.quals_bits())]);
        match types.view(q.ty()) {
            // The node says it all: these hold no name, or a canonical form.
            TypeView::Invalid | TypeView::Builtin(_) | TypeView::DependentDecltype(_) => {
                self.emit(&[q.ty().raw()]);
            }
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x) => self.push(Work::Type(x)),
            TypeView::MemberPointer { pointee, class } => {
                self.push(Work::Type(QualType::unqual(class)));
                self.push(Work::Type(pointee));
            }
            TypeView::ConstantArray(ConstArray { elem, size, size_expr }) => {
                self.emit(&[size as u32, (size >> 32) as u32]);
                // The number says what the bound does, unless an argument can
                // make it ill-formed.
                let bound = size_expr.filter(|&e| ast.exprs.get(e).is_instantiation_dependent());
                if let Some(e) = self.opt(bound) {
                    self.push(Work::Expr(e));
                }
                self.push(Work::Type(elem));
            }
            TypeView::DependentSizedArray { elem, size } => {
                self.push(Work::Type(elem));
                self.operand(size);
            }
            // The number says what the written size does.
            TypeView::Vector { elem, count, kind: VectorKind::Generic, size_expr: _ } => {
                self.emit(&[count]);
                self.push(Work::Type(elem));
            }
            TypeView::Function(p) => {
                // `info` holds the qualifiers, the calling convention and
                // every attribute of the type; `params`,
                // `n_params` and `exc` are read through their accessors.
                let FuncProto { ret, info, abis, params: _, n_params: _, exc: _ } = p;
                self.emit(&[info]);
                self.emit(&[u32::from(abis)]);
                let params = types.params(&p);
                self.emit(&[params.len() as u32]);
                for &x in params.iter().rev() {
                    self.push(Work::Type(x));
                }
                self.push(Work::Type(ret));
                self.exc_spec(types.exc_spec(&p), q);
            }
            // A class is named by its declaration, a specialization by its
            // template and the arguments it prints, as a template-id is.
            TypeView::Record(d) => match ast.spec_info(d) {
                Some((_, s)) => {
                    self.push(Work::Args(ast.templates.args_as_written(d).unwrap_or(s.print_args)));
                    self.decl(s.template);
                }
                None => self.decl(d),
            },
            TypeView::Enum(d) | TypeView::UnresolvedUsing(d) | TypeView::TemplateTypeParm(d) => {
                self.decl(d);
            }
            TypeView::Typedef { decl, underlying: _ } => self.decl(decl),
            // `struct k` and `k` are one class; a keyword that is there is in
            // the text.
            TypeView::Elaborated { keyword: _, nns, named } => {
                self.push(Work::Type(named));
                if let Some(n) = self.opt(nns) {
                    self.push(Work::Nns(n));
                }
            }
            TypeView::QualifiedArray { quals, base } => {
                self.emit(&[u32::from(quals.bits())]);
                self.push(Work::Type(QualType::unqual(base)));
            }
            TypeView::CanonTemplateTypeParm { depth, index, pack } => {
                self.template_parm(DeclKind::TemplateTypeParm, (depth, index, pack), None);
            }
            // The type an alias stands for follows from the template.
            TypeView::TemplateSpecialization { name, args, underlying: _, alias: _ } => {
                self.push(Work::Args(args));
                self.push(Work::Template(name));
            }
            TypeView::DependentName { keyword, nns, name } => {
                self.emit(&[keyword as u32]);
                self.emit(&[name.index()]);
                self.push(Work::Nns(nns));
            }
            TypeView::DependentTemplateSpecialization { keyword, nns, name, args } => {
                self.emit(&[keyword as u32]);
                self.emit(&[name.index()]);
                self.push(Work::Args(args));
                self.push(Work::Nns(nns));
            }
            TypeView::PackExpansion { pattern, num_expansions: None } => {
                self.push(Work::Type(pattern));
            }
            // The type selected follows from the pattern and the index.
            TypeView::PackIndexing { pattern, index, selected: _ } => {
                self.push(Work::Type(pattern));
                self.operand(index);
            }
            // The type follows from the expression.
            TypeView::Decltype { expr, underlying: _ } => self.push(Work::Expr(expr)),
            TypeView::TypeOf { operand, underlying: _, unqual } => {
                self.emit(&[u32::from(unqual)]);
                match operand {
                    TypeOfOperand::Expr(e) => self.push(Work::Expr(e)),
                    TypeOfOperand::Type(t) => self.push(Work::Type(t)),
                    TypeOfOperand::Profile(p) => self.limit(p.raw()),
                }
            }
            // The type follows from the operator and its operand.
            TypeView::UnaryTransform { kind, base, result: _ } => {
                self.emit(&[kind as u32]);
                self.push(Work::Type(base));
            }
            // The expression that it stands in has the deduced type.
            TypeView::DeducedTemplateSpecialization { name, deduced: _ } => {
                self.push(Work::Template(name));
            }
            TypeView::SubstTemplateTypeParm { .. }
            | TypeView::InjectedClassName { .. }
            | TypeView::Paren(_)
            | TypeView::Decayed { .. } => unreachable!("Walk::written sees through these"),
            // No rule: types are interned, so the same node is the same type,
            // made of the same declarations.
            TypeView::BitInt { .. }
            | TypeView::DependentBitInt { .. }
            | TypeView::Vector { .. }
            // An expansion of which only an outer pack is substituted.
            | TypeView::PackExpansion { .. }
            | TypeView::Using { .. }
            | TypeView::Auto { .. }
            | TypeView::VariableArray { .. }
            | TypeView::DependentVector { .. }
            | TypeView::ExtQual { .. }
            | TypeView::DependentAddrSpace { .. }
            | TypeView::SubstTemplateTypeParmPack { .. }
            | TypeView::Attributed { .. }
            | TypeView::Splice { .. } => self.limit(q.ty().raw()),
        }
    }

    /// Exception specification `x` of function type `of`.
    fn exc_spec(&mut self, x: ExcSpec, of: QualType) {
        match x {
            ExcSpec::None => self.emit(&[0]),
            ExcSpec::Nothrow => self.emit(&[1]),
            ExcSpec::DynamicNone => self.emit(&[2]),
            ExcSpec::NothrowAttr => self.emit(&[3]),
            ExcSpec::BasicNoexcept => self.emit(&[4]),
            // The value is the expression's.
            ExcSpec::NoexceptExpr { expr, value: _ } => {
                self.emit(&[5]);
                self.push(Work::Expr(expr));
            }
            // `throw(X)`, which C++17 removed, a canonical form, and one
            // that is not instantiated: no rule.
            ExcSpec::Dynamic(_) | ExcSpec::DependentNoexcept(_) | ExcSpec::Deferred(_) => {
                self.limit(of.ty().raw());
            }
        }
    }

    /// Operand word `raw` of an expression, which means `role`
    /// ([`crate::roles`]).
    fn word(&mut self, role: &Role, raw: u32) {
        let ast = self.ast;
        match *role {
            // Nothing, or where it is written.
            Role::Zero | Role::Loc => {}
            Role::Bool
            | Role::Enum { ty: _, max: _ }
            | Role::Value(_)
            | Role::Bits(_)
            // Interned: one word tells two apart.
            | Role::Symbol
            | Role::DeclName
            | Role::StringLit
            | Role::ConstValue => self.emit(&[raw]),
            Role::Expr => self.push(Work::Expr(ExprId::new(raw))),
            Role::Decl => self.decl(DeclId::new(raw)),
            Role::Type => match QualType::from_raw(raw) {
                Some(q) => self.push(Work::Type(q)),
                None => self.limit(raw),
            },
            Role::Nns => self.push(Work::Nns(NnsId::new(raw))),
            Role::ArgList => self.push(Work::Args(ArgListId::new(raw))),
            Role::Opt(r) => {
                self.emit(&[u32::from(raw != 0)]);
                if raw != 0 {
                    self.word(r, raw);
                }
            }
            Role::List(r) => {
                let l = ast.lists.get(ListId::new(raw));
                self.emit(&[l.len() as u32]);
                for &x in l.iter().rev() {
                    self.word(r, x);
                }
            }
            // A condition is resolved before; the others are in no word of a
            // kind that has a rule.
            Role::Cond { when: _, then: _, otherwise: _ }
            | Role::Stmt
            | Role::Attr
            | Role::TypeId
            | Role::Profile
            | Role::TemplateName
            | Role::Reflection
            | Role::Lambda
            | Role::Annotation
            | Role::Builtin
            | Role::Side(_)
            | Role::Record(_) => self.limit(raw),
        }
    }

    /// Whether nothing is stored for `e` beside its header.
    fn header_only(&self, e: ExprId) -> bool {
        self.ast.exprs.parts(e).header_only() && self.ast.templates.expr_parts(e).is_empty()
    }

    fn exprs(&mut self, l: impl DoubleEndedIterator<Item = ExprId> + ExactSizeIterator) {
        self.emit(&[l.len() as u32]);
        for e in l.rev() {
            self.push(Work::Expr(e));
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per ExprKind variant")]
    fn expr(&mut self, e: ExprId) {
        let ast = self.ast;
        let exprs = &ast.exprs;
        let node = exprs.get(e);
        // A wrapper that writes nothing: its operand says it all.
        match node.kind() {
            K::ConstantExpr if self.header_only(e) => {
                return self.push(Work::Expr(ExprId::new(node.a())));
            }
            K::SubstNonTypeTemplateParmExpr if self.header_only(e) => {
                let r = exprs.subst_replacement(e);
                let x = exprs.get(r);
                if ast.types.canonical(x.ty()) == ast.types.canonical(node.ty())
                    && x.value_category() == node.value_category()
                {
                    return self.push(Work::Expr(r));
                }
            }
            _ => {}
        }
        let ExprParts {
            kind,
            bits,
            aux,
            ty,
            a,
            b,
            name,
            overload,
            designators,
            syntactic,
            array_trait,
            at_use,
            union_field,
            written_type,
            destroyed_type,
            conversion_type,
            offsetof_pattern,
            offsetof_nodes,
            rewritten,
            fp_round,
            fp_env,
        } = exprs.parts(e);
        let ExprTemplateParts {
            args,
            qualifier,
            operators,
            pack_of_size,
            partial_pack,
            pack_element_of,
            pack_index,
            destroyed_name,
            destroyed_scope,
            template_kw,
            using_owner,
            member_found,
        } = ast.templates.expr_parts(e);
        // No rule: a value that belongs to the place of the use, a default
        // argument built anew for its use, an extended temporary, and an
        // implicit member of which only the class is known.
        let extended = kind == K::MaterializeTemporaryExpr && b != 0;
        let owner_only = using_owner.is_some() && member_found.is_none();
        if at_use || rewritten.is_some() || extended || owner_only || partial_pack.is_some() {
            return self.limit(e.raw());
        }

        let roles = expr_roles(kind);
        // ----- what every kind has
        self.emit(&[kind as u32]);
        // Not the bits that say how the declaration was found.
        self.emit(&[u32::from(bits & !roles.flag_roles.spelling_only)]);
        self.canon(ty);
        // What the type is written with, where that says more than the
        // canonical one: of a function parameter nothing else does.
        self.emit(&[if self.plain_sugar(ty) { 0 } else { ty.to_raw() }]);

        // ----- what a kind can carry
        if let Some(l) = self.opt(args) {
            self.push(Work::Args(l));
        }
        if let Some(n) = self.opt(qualifier) {
            self.push(Work::Nns(n));
        }
        if let Some(c) = self.opt(operators) {
            self.found(c.iter().map(|c| (c.decl, c.found)));
        }
        if let Some(d) = self.opt(pack_of_size) {
            self.decl(d);
        }
        if let Some(x) = self.opt(pack_element_of) {
            self.push(Work::Expr(x));
        }
        // The index is in the pack-index expression just walked.
        let _ = pack_index;
        self.emit(&[destroyed_name.map_or(0, |s| s.index() + 1)]);
        if let Some(q) = self.opt(destroyed_scope) {
            self.push(Work::Type(q));
        }
        self.emit(&[u32::from(template_kw)]);
        if let Some(l) = self.opt(member_found) {
            self.found(ast.lists.iter::<DeclId>(l).map(|d| (d, d)));
        }
        if let Some(&DeclRefExtra { qualifier, template_args, found_decl }) = self.opt(name) {
            if let Some(n) = self.opt(qualifier) {
                self.push(Work::Nns(n));
            }
            if let Some(l) = self.opt(template_args) {
                self.push(Work::Args(l));
            }
            // The using-declaration it was found through, by the place; what
            // it names is the declaration that this expression names.
            let through = found_decl.filter(|&d| ast.strip_shadow(d) != d);
            let ctx = through.and_then(|d| ast.decls.get(d).ctx());
            self.emit(&[ctx.map_or(0, |c| ast.first(c).raw())]);
        }
        // The naming class is the object's, or the qualifier's.
        if let Some(&OverloadedMember { qualifier, template_args, naming_class: _ }) =
            self.opt(overload)
        {
            if let Some(n) = self.opt(qualifier) {
                self.push(Work::Nns(n));
            }
            if let Some(l) = self.opt(template_args) {
                self.push(Work::Args(l));
            }
        }
        if let Some(x) = self.opt(syntactic) {
            self.push(Work::Expr(x));
        }
        // The value follows from the type and the dimension.
        if let Some(x) = self.opt(array_trait.and_then(|t| t.dim)) {
            self.push(Work::Expr(x));
        }
        // Always the first one: the only member of a union that parentheses
        // initialize.
        let _ = union_field;
        if let Some(q) = self.opt(destroyed_type) {
            self.push(Work::Type(q));
        }
        if let Some(q) = self.opt(conversion_type) {
            self.push(Work::Type(q));
        }
        self.emit(&[fp_round.map_or(0, |r| r as u32 + 1)]);
        self.emit(&[u32::from(fp_env)]);

        // ----- the kind's own words
        let words = crate::roles::Words { flags: bits, aux: u16::from(aux), a, b };
        let role_a = roles.a.resolve(words);
        let role_b = roles.b.resolve(words);
        let role_aux = roles.aux.resolve(words);
        match kind {
            // ----- what follows from the rest is not compared, here as below
            // The type says it all.
            K::CXXNullPtrLiteralExpr | K::GNUNullExpr | K::ImplicitValueInitExpr => {}
            // Of a literal, `aux` is the prefix, which the type and the value
            // show; of a name, whether the use is an odr-use, which the
            // expression around it says (`name` above is `b`); of a trait
            // with a dimension, the trait.
            K::CXXBoolLiteralExpr
            | K::FloatingLiteral
            | K::CharacterLiteral
            | K::StringLiteral
            | K::DeclRefExpr
            | K::ArrayTypeTraitExpr
            // `b` is the evaluated value or a place.
            | K::ConstantExpr
            | K::CXXTypeidExpr
            | K::ParenExpr
            // `b` is the operands and `aux` the operator, both of which are in
            // the comparison's own form, `a`.
            | K::CXXRewrittenBinaryOperator
            // The kind and the base path follow from the types and the value
            // categories, the destructor and a filler from the type (each of
            // them needs a complete class), a storage duration from the
            // expression around it.
            | K::ImplicitCastExpr
            | K::CXXBindTemporaryExpr
            | K::CXXParenListInitExpr
            | K::MaterializeTemporaryExpr
            // Nothing else is there.
            | K::ParenListExpr
            | K::CXXThrowExpr
            | K::SizeOfPackExpr
            | K::PackExpansionExpr => self.word(role_a, a),
            // `a` is the parameter that was replaced.
            K::SubstNonTypeTemplateParmExpr => self.word(role_b, b),
            // `aux` is the radix, whether the use is an odr-use, the
            // operator (the callee's name), or an answer kept when it was
            // computed.
            K::IntegerLiteral
            | K::MemberExpr
            | K::CXXOperatorCallExpr
            | K::ConceptSpecializationExpr
            | K::DependentScopeDeclRefExpr
            | K::ArraySubscriptExpr
            | K::CallExpr
            | K::CXXMemberCallExpr
            | K::PackIndexingExpr => {
                self.word(role_b, b);
                self.word(role_a, a);
            }
            // The answer, and the function that `delete` calls, are fixed at
            // the use, and a class can be completed after it. (`aux` of a
            // `delete` is what that function takes.)
            K::CXXNoexceptExpr | K::CXXDeleteExpr => {
                self.word(role_b, b);
                self.word(role_a, a);
            }
            K::TypeTraitExpr => {
                self.word(role_aux, u32::from(aux));
                self.word(role_b, b);
                self.word(role_a, a);
            }
            // `b` is the answer: the operand's value category.
            K::ExpressionTraitExpr
            | K::UnaryExprOrTypeTraitExpr
            | K::UnaryOperator
            | K::CXXThisExpr => {
                self.word(role_aux, u32::from(aux));
                self.word(role_a, a);
            }
            K::BinaryOperator
            | K::CXXDependentScopeMemberExpr
            | K::CXXPseudoDestructorExpr
            | K::CXXFoldExpr => {
                self.word(role_aux, u32::from(aux));
                self.word(role_b, b);
                self.word(role_a, a);
            }
            // The class, the arguments and the form of the initialization
            // choose the constructor, `a`.
            K::CXXConstructExpr => {
                self.word(role_aux, u32::from(aux));
                self.word(role_b, b);
            }
            K::CXXTemporaryObjectExpr => {
                self.word(role_aux, u32::from(aux));
                self.word(role_b, b);
                self.push(Work::Type(written_type.unwrap_or(ty)));
            }
            // The two operands between stand for the first.
            K::BinaryConditionalOperator => {
                let [common, _, _, els] = exprs.binary_conditional_operands(e, &ast.lists);
                self.push(Work::Expr(common));
                self.push(Work::Expr(els));
            }
            // Whether lookup by argument follows is said by what was found.
            K::UnresolvedLookupExpr => {
                self.word(role_a, a);
                self.found(ast.unresolved_found_pairs(e).map(|(d, f)| (d, f.unwrap_or(d))));
            }
            // These two can mean another cast once a class is complete.
            K::CStyleCastExpr | K::CXXFunctionalCastExpr => {
                self.word(role_aux, u32::from(aux));
                self.word(role_a, a);
                self.push(Work::Type(written_type.unwrap_or(ty)));
            }
            // `b` is a compound literal's own object, `aux` whether a braced
            // list is what `a` holds.
            K::CXXStaticCastExpr
            | K::CXXConstCastExpr
            | K::CXXReinterpretCastExpr
            | K::CXXDynamicCastExpr
            | K::BuiltinBitCastExpr
            | K::CXXScalarValueInitExpr
            | K::CXXUnresolvedConstructExpr
            | K::CompoundLiteralExpr => {
                self.word(role_a, a);
                self.push(Work::Type(written_type.unwrap_or(ty)));
            }
            K::ConditionalOperator => {
                self.word(role_a, a);
                self.exprs(exprs.cond_arms(e).into_iter());
            }
            K::CompoundAssignOperator => {
                // The types computed in follow from the operands'.
                let CompoundAssignExtra { rhs, lhs_ty: _, result_ty: _ } =
                    *exprs.compound_assign(e);
                self.word(role_aux, u32::from(aux));
                self.word(role_a, a);
                self.push(Work::Expr(rhs));
            }
            K::InitListExpr => {
                // The filler follows from the type.
                let InitListExtra { array_filler: _, union_field, rbrace: _ } =
                    *exprs.init_list(e);
                self.word(role_a, a);
                if let Some(d) = self.opt(union_field) {
                    self.decl(d);
                }
            }
            K::DesignatedInitExpr => {
                self.word(role_a, a);
                let l = designators.unwrap_or_default();
                self.emit(&[l.len() as u32]);
                for d in l {
                    match *d {
                        Designator::Field { name, loc: _ } => self.emit(&[0, name.index()]),
                        Designator::Index { index, loc: _ } => {
                            self.emit(&[1]);
                            self.push(Work::Expr(index));
                        }
                        Designator::Range { first, last, loc: _, ellipsis: _ } => {
                            self.emit(&[2]);
                            self.push(Work::Expr(first));
                            self.push(Work::Expr(last));
                        }
                    }
                }
            }
            // The parameter whose default it is: one of another declaration of
            // the function can have another default. `b` is the user.
            K::CXXDefaultArgExpr => self.emit(&[a]),
            K::CXXNewExpr => {
                let NewExtra {
                    allocated_ty,
                    array_size,
                    init,
                    placement,
                    operator_new,
                    operator_delete,
                    type_loc: _,
                } = *exprs.new_extra(e);
                // `aux`, the form of the initializer, is the initializer's.
                self.push(Work::Type(written_type.unwrap_or(allocated_ty)));
                if let Some(x) = self.opt(array_size) {
                    self.push(Work::Expr(x));
                }
                if let Some(x) = self.opt(init) {
                    self.push(Work::Expr(x));
                }
                self.word(&Role::List(&Role::Expr), placement.unwrap_or(ListId::EMPTY).raw());
                if let Some(d) = self.opt(operator_new) {
                    self.decl(d);
                }
                // At most one function deallocates for `operator_new`.
                self.emit(&[u32::from(operator_delete.is_some())]);
            }
            // The offset (`b`), and whether there is one (`aux`), follow.
            K::OffsetOfExpr => {
                self.word(role_a, a);
                if let Some((t, parts)) = self.opt(offsetof_pattern) {
                    self.push(Work::Type(*t));
                    self.offsetof_pattern(parts);
                }
                if let Some((t, nodes)) = self.opt(offsetof_nodes) {
                    self.push(Work::Type(*t));
                    self.offsetof_nodes(nodes);
                }
            }
            K::RequiresExpr => self.requires(e),

            // ----- no rule: equal to the very same expression only
            K::UserDefinedLiteral
            | K::ImaginaryLiteral
            | K::EmbedExpr
            | K::PredefinedExpr
            | K::SourceLocExpr
            | K::UnresolvedMemberExpr
            | K::SubstNonTypeTemplateParmPackExpr
            | K::FunctionParmPackExpr
            | K::CXXInheritedCtorInitExpr
            | K::CXXDefaultInitExpr
            | K::ArrayInitLoopExpr
            | K::ArrayInitIndexExpr
            | K::NoInitExpr
            | K::OpaqueValueExpr
            | K::ExprWithCleanups
            | K::CXXStdInitializerListExpr
            | K::DesignatedInitUpdateExpr
            | K::PseudoObjectExpr
            | K::LambdaExpr
            | K::StmtExpr
            | K::AddrLabelExpr
            | K::CoawaitExpr
            | K::DependentCoawaitExpr
            | K::CoyieldExpr
            | K::ChooseExpr
            | K::VAArgExpr
            | K::AtomicExpr
            | K::ShuffleVectorExpr
            | K::ConvertVectorExpr
            | K::ExtVectorElementExpr
            | K::GenericSelectionExpr
            | K::CXXReflectExpr
            | K::CXXSpliceExpr
            | K::RecoveryExpr
            | K::CXXExpansionSelectExpr
            | K::IntegerPackExpr => self.limit(e.raw()),
        }
    }

    /// The designator of a dependent `offsetof`, as written. The indices are
    /// the expression's operands.
    fn offsetof_pattern(&mut self, parts: &[OffsetofComponent]) {
        self.emit(&[parts.len() as u32]);
        for p in parts {
            let name = match *p {
                OffsetofComponent::Field { name, start: _, end: _ } => name.index() + 1,
                OffsetofComponent::Index { index: _, start: _, end: _ } => 0,
            };
            self.emit(&[name]);
        }
    }

    /// The members another `offsetof` names; the bases between follow.
    fn offsetof_nodes(&mut self, nodes: &[OffsetofNode]) {
        self.emit(&[nodes.len() as u32]);
        for n in nodes {
            match *n {
                OffsetofNode::Field { field, start: _, end: _ } => self.decl(field),
                OffsetofNode::Base { class: _ }
                | OffsetofNode::Index { position: _, start: _, end: _ } => self.emit(&[0]),
            }
        }
    }

    fn requires(&mut self, e: ExprId) {
        let ast = self.ast;
        // The body is a declaration of its own that holds the parameters.
        let Some(r) = ast.requires_of(e) else { return self.limit(e.raw()) };
        let reqs = ast.templates.requirements(r);
        self.emit(&[ast.lists.len(r.params) as u32]);
        for p in ast.lists.iter::<DeclId>(r.params) {
            if let Some(q) = self.opt(ast.decls.get(p).ty()) {
                self.push(Work::Type(q));
            }
        }
        self.emit(&[reqs.len() as u32]);
        // Substitution keeps the answer and drops the requirements: then the
        // answer and the place where they are written are what is left. (The
        // answer is not compared beside the requirements: it follows.)
        if reqs.is_empty() {
            self.emit(&[ast.exprs.satisfied(e).map_or(2, u32::from)]);
            self.emit(&[ast.begin_loc(e).to_raw()]);
        }
        for req in reqs {
            match *req {
                Requirement::Simple(x) => {
                    self.emit(&[0]);
                    self.push(Work::Expr(x));
                }
                Requirement::Nested(x) => {
                    self.emit(&[1]);
                    self.push(Work::Expr(x));
                }
                Requirement::Type(t, _) => {
                    self.emit(&[2]);
                    self.push(Work::Type(t));
                }
                Requirement::Compound { expr, noexcept, constraint } => {
                    self.emit(&[3, u32::from(noexcept.is_some())]);
                    self.push(Work::Expr(expr));
                    if let Some(c) = self.opt(constraint) {
                        self.push(Work::Expr(c));
                    }
                }
            }
        }
    }
}
