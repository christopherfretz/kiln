//! Which declarations `g++` names as kiln does.
//!
//! Kiln has clang's mangler only. A walk of the declaration's name collects
//! the forms it is made of ([`Shape`]). g++ is answered when a differential
//! test proves each of them equal in the version asked for; a form known to
//! differ answers [`Reason::KnownDivergence`], any other
//! [`Reason::NotModelled`].

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::consts::{ConstValue, FloatKind, PtrBase, Scalar};
use kiln_ast::decl::{DeclKind, FnStorage, VarStorage};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ArgListId, ConstValueId, DeclId, ExprId, NnsId, QualType, TemplateNameId};
use kiln_ast::names::DeclNameView;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{
    ArgView, AutoKeyword, BuiltinType, ExprOperand, FuncProto, Nns, TemplateName, TypeFlags,
    TypeView,
};
use kiln_source::fx::FxHashSet;

use super::Reason;
use super::locals::is_shared_function;
use crate::emission::Emit;
use crate::mangle;

/// How deep a type is followed.
const DEPTH: u32 = 32;

/// What a name holds beyond the plain forms (named functions, variables and
/// classes over fundamental, class and enumeration types, pointers and
/// references). A name is given when each of its shapes is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Shape {
    // ---- shapes a differential test covers -----------------------------
    /// An integral, `bool` or enumeration value as a template argument.
    IntValue,
    /// A null pointer value as a template argument.
    NullValue,
    /// The address of, or a reference to, an entity as a template argument.
    EntityValue,
    /// A pointer to member as a template argument.
    MemberValue,
    /// A floating-point value as a template argument.
    FloatValue,
    /// A non-type template parameter in a signature (`A<N>`).
    ParamValue,
    /// An abi tag in the name.
    Tag,
    /// An abi tag of a type that is not written into the name.
    ResultTag,
    /// A template argument pack.
    Pack,
    /// A member template of a class template specialization.
    MemberTemplate,
    /// A specialization over a template parameter in a signature.
    Specialization,
    /// A member of a dependent type in a signature (`typename A<T>::B`).
    DependentName,
    /// An alias template over a template parameter in a signature.
    Alias,
    /// A class or enumeration of a function.
    LocalClass,
    /// A numbered closure type.
    Closure,
    /// A template parameter pack or an expansion of one in a signature.
    Expansion,
    /// An unnamed class or enumeration.
    Unnamed,
    /// An entity other units cannot name.
    Internal,
    /// An unnamed namespace.
    UnnamedNamespace,
    /// A function or variable directly in an unnamed namespace, which g++ 16
    /// marks with `L`.
    UnnamedMember,
    /// A conversion function or a literal operator.
    Conversion,
    /// An inherited constructor.
    Inherited,
    /// A function type.
    FunctionType,
    /// An array type.
    ArrayType,
    /// A pointer to member type.
    MemberPointerType,
    /// `auto` or `decltype(auto)` in the return type of a function template.
    Placeholder,

    // ---- shapes no test covers -----------------------------------------
    /// A program with modules, or a static local of C.
    Program,
    /// A value of class or array type as a template argument.
    ObjectValue,
    /// A structured binding, a variable of anonymous union type, or an
    /// inherited constructor whose signature is not followed.
    Name,
    /// A value of no other shape, or one that depends on a parameter's type.
    OtherValue,
    /// An expression other than a template parameter in a signature.
    Expression,
    /// A template as a template argument.
    TemplateArgument,
    /// A type that depends on a parameter for its instantiation only, which
    /// is written as it stands in the source (`void_t<T>`).
    WrittenType,
    /// Any other type, a member function with an explicit object, or a type
    /// too deep to follow.
    Other,
    /// A constraint, which g++ writes from 14 on.
    Constraint,

    // ---- shapes known to differ ----------------------------------------
    /// A member of a class template that an expression of a signature names:
    /// g++ writes its namespace into `sr`, clang leaves it out.
    ScopedValue,
    /// A local entity of a constructor or destructor: g++ names the function
    /// `C4`, clang `C1`.
    StructorLocal,
    /// A closure type clang names `$_N`: g++ numbers each.
    UnnumberedClosure,
    /// A closure type in the default member initializer of a class template:
    /// g++ writes the member's name in front of it.
    MemberClosure,
    /// A closure type every family counts otherwise than kiln does.
    ApartClosure,
    /// A specialization of an internal template: clang marks the explicit
    /// ones with `L` too, g++ does not.
    InternalTemplate,
    /// A non-type template parameter of a function template whose type
    /// depends on another one or is deduced, or an empty pack of them: clang
    /// writes the parameter (`TnNSt9enable_ifI…E4typeE`) before the argument.
    ParameterType,
    /// The same for a parameter declared `auto`: g++ writes it from 14 on, but
    /// not everywhere.
    AutoParameter,
    /// An inherited constructor whose signature repeats a component: g++
    /// counts the base class among the substitutions, clang does not.
    InheritedShift,
    /// An abi tag of the type deduced for such a return type, in a name
    /// without scopes: clang writes it, g++ does not.
    DeducedTag,
    /// An `enable_if` or `pass_object_size` attribute, which only clang has
    /// and writes.
    ClangAttribute,
    /// The value `nullptr` of type `std::nullptr_t`: `LDnE` in g++, `LDn0E`
    /// in clang.
    NullptrValue,
    /// A `long double` value: g++ writes the padding of the x87 format too
    /// before 16.
    LongDoubleValue,
    /// The address of a part of an object or array: g++ writes the path
    /// (`dtL_Z1aE1b`, `ixL_Z1aELl1E`), clang the offset (`soiL_Z1aE4E`).
    PartValue,
    /// An address converted to the type of the parameter: clang writes the
    /// conversion into the name of a function, g++ does not.
    ConvertedValue,
    /// The abi tag of a template that is not a class template: clang writes
    /// it, g++ from 14 on.
    TemplateTag,
    /// The abi tag of the type of an entity other units cannot name: clang
    /// writes it, g++ does not.
    InternalTag,
    /// An abi tag of a type that is not written, in a function whose name has
    /// the same tag: g++ leaves out a tag of the function's return type, clang
    /// one of its parameters. As a template argument g++ writes a local type
    /// without the tag of its function's return type. In a function that is
    /// internal, or neither inline nor instantiated, g++ writes no such tag.
    LocalTag,
    /// A constant or a `static` entity in an unnamed namespace, which g++
    /// marks with `L`.
    UnnamedStatic,
    /// A closure type in the initializer of a variable template: clang writes
    /// `M` behind the variable, g++ does not.
    VariableClosure,
    /// A closure type in the initializer a static data member has in its
    /// class: before 16 g++ does not write the member.
    InClassClosure,
    /// A closure type in the initializer a static data member has outside
    /// its class: g++ does not write the member, unless its definition is
    /// instantiated.
    OutsideClosure,
    /// A member of an alias template specialization (`typename X<T>::type`):
    /// g++ names the alias, from 16 on not every one.
    AliasScope,
    /// An unnamed class an alias declaration names: only clang uses the name.
    AliasNamed,
    /// An unnamed class or enumeration without linkage: `$_0` in clang,
    /// `._anon_0` or `Ut_` in g++.
    Unnumbered,
}

/// The shapes of a name.
#[derive(Clone, Copy, Default)]
struct Shapes(u64);

impl Shapes {
    /// What the differential test proves equal in g++ 13, 14 and 16.
    const TESTED: Shapes = Shapes::of(&[
        Shape::IntValue,
        Shape::NullValue,
        Shape::EntityValue,
        Shape::MemberValue,
        Shape::FloatValue,
        Shape::ParamValue,
        Shape::Tag,
        Shape::ResultTag,
        Shape::Pack,
        Shape::MemberTemplate,
        Shape::Specialization,
        Shape::DependentName,
        Shape::Alias,
        Shape::LocalClass,
        Shape::Closure,
        Shape::Expansion,
        Shape::Unnamed,
        Shape::Internal,
        Shape::UnnamedNamespace,
        Shape::UnnamedMember,
        Shape::Conversion,
        Shape::Inherited,
        Shape::FunctionType,
        Shape::ArrayType,
        Shape::MemberPointerType,
        Shape::Placeholder,
    ]);

    /// What it proves different in each of them.
    const DIVERGE: Shapes = Shapes::of(&[
        Shape::ScopedValue,
        Shape::StructorLocal,
        Shape::UnnumberedClosure,
        Shape::MemberClosure,
        Shape::ApartClosure,
        Shape::InternalTemplate,
        Shape::ParameterType,
        Shape::ClangAttribute,
        Shape::DeducedTag,
        Shape::NullptrValue,
        Shape::InheritedShift,
        Shape::PartValue,
        Shape::ConvertedValue,
        Shape::InternalTag,
        Shape::LocalTag,
        Shape::UnnamedStatic,
        Shape::VariableClosure,
        Shape::OutsideClosure,
        Shape::AliasNamed,
        Shape::Unnumbered,
    ]);

    /// What differs in g++ 13 only.
    const BEFORE_14: Shapes =
        Shapes::of(&[Shape::Constraint, Shape::TemplateTag, Shape::AutoParameter]);

    /// What differs in g++ 13 and 14.
    const BEFORE_16: Shapes =
        Shapes::of(&[Shape::AliasScope, Shape::LongDoubleValue, Shape::InClassClosure]);

    const fn of(all: &[Shape]) -> Shapes {
        let mut bits = 0;
        let mut i = 0;
        while i < all.len() {
            bits |= 1 << all[i] as u8;
            i += 1;
        }
        Shapes(bits)
    }

    fn add(&mut self, s: Shape) {
        self.0 |= 1 << s as u8;
    }

    fn has(self, s: Shape) -> bool {
        self.0 & (1 << s as u8) != 0
    }

    /// The answer of g++ `version` for a name of these shapes.
    fn verdict(self, version: u32) -> Result<(), Reason> {
        let older = match version {
            13 => Self::BEFORE_14.0 | Self::BEFORE_16.0,
            14 => Self::BEFORE_16.0,
            16 => 1 << Shape::UnnamedMember as u8,
            _ => 0,
        };
        if self.0 & (Self::DIVERGE.0 | older) != 0 {
            return Err(Reason::KnownDivergence);
        }
        let tested = match version {
            13 => Self::TESTED.0,
            14 => Self::TESTED.0 | 1 << Shape::TemplateTag as u8,
            16 => {
                Self::TESTED.0
                    | 1 << Shape::TemplateTag as u8
                    | 1 << Shape::LongDoubleValue as u8
                    | 1 << Shape::InClassClosure as u8
            }
            _ => 0,
        };
        if self.0 & !tested != 0 { Err(Reason::NotModelled) } else { Ok(()) }
    }
}

/// Whether g++ `version` names `d` as kiln does. `apart` are the closure
/// types it is known to number otherwise.
pub(super) fn agrees(
    ast: &Ast,
    emit: &Emit<'_>,
    version: u32,
    apart: &FxHashSet<DeclId>,
    d: DeclId,
) -> Result<(), Reason> {
    shapes(ast, emit, apart, d).verdict(version)
}

/// The shapes of the name of `d`; none for a name that is not mangled.
fn shapes(ast: &Ast, emit: &Emit<'_>, apart: &FxHashSet<DeclId>, d: DeclId) -> Shapes {
    let mut form =
        Form { ast, emit, apart, shapes: Shapes::default(), tags: Vec::new(), nested: false };
    let local = ast.is_static_local(d);
    if !ast.modules.units.is_empty() || (local && ast.lang_c) {
        form.shapes.add(Shape::Program);
        return form.shapes;
    }
    if mangle::asm_label_bytes(ast, d).is_some()
        || (!local && mangle::is_unmangled(ast, d) && !mangle::is_regcall_fn(ast, d))
    {
        return form.shapes;
    }
    form.entity(d, DEPTH);
    // Entities other units cannot name: g++ 16 marks those of an unnamed
    // namespace. A static local is named after its function.
    let named_after = mangle::enclosing_function(ast, d).filter(|_| local).unwrap_or(d);
    if mangle::is_internal_symbol(ast, named_after) {
        form.shapes.add(Shape::Internal);
    }
    form.shapes
}

/// The components of the name of an inherited constructor that a later one
/// can refer to.
struct Components<'a> {
    ast: &'a Ast,
    base: DeclId,
    before: FxHashSet<Component>,
    after: FxHashSet<Component>,
    /// In the names before the base class.
    leading: bool,
    repeats: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Component {
    Decl(DeclId),
    Type(QualType),
}

impl<'a> Components<'a> {
    /// Whether the arguments and the signature of `of`, the constructor of
    /// class `base` that `d` inherits, refer to the base class or to a
    /// component first written in them. `None` when a type is not followed.
    fn of(ast: &'a Ast, d: DeclId, base: DeclId, of: DeclId) -> Option<bool> {
        let base = ast.first(base);
        let mut c = Components {
            ast,
            base,
            before: FxHashSet::default(),
            after: FxHashSet::default(),
            leading: true,
            repeats: false,
        };
        c.decl(mangle::effective_ctx(ast, d)?, DEPTH)?;
        c.parts(base, DEPTH)?;
        c.leading = false;
        let mut from = of;
        if let Some((_, s)) = ast.spec_info(of) {
            c.args(s.args, DEPTH)?;
            from = ast.template_info(s.template)?.pattern?;
        }
        let ty = ast.types.desugar_top(ast.decls.get(from).ty()?);
        let p = *ast.types.proto_of(ty.ty())?;
        for &q in ast.types.params(&p) {
            c.ty(q, DEPTH)?;
        }
        Some(c.repeats)
    }

    /// Notes `c`; whether its parts are written.
    fn note(&mut self, c: Component) -> bool {
        if self.leading {
            return self.before.insert(c);
        }
        if self.before.contains(&c) {
            return false;
        }
        let new = c != Component::Decl(self.base) && self.after.insert(c);
        self.repeats |= !new;
        new
    }

    fn decl(&mut self, d: DeclId, depth: u32) -> Option<()> {
        let d = self.ast.first(d);
        if self.note(Component::Decl(d)) {
            self.parts(d, depth)?;
        }
        Some(())
    }

    /// The template, the arguments and the scopes of `d`.
    fn parts(&mut self, d: DeclId, depth: u32) -> Option<()> {
        let ast = self.ast;
        let depth = depth.checked_sub(1)?;
        if ast.closure_lambda(d).is_some() {
            return None;
        }
        if let Some((_, s)) = ast.spec_info(d) {
            if self.note(Component::Decl(ast.first(s.template))) {
                self.scopes(d, depth)?;
            }
            return self.args(s.args, depth);
        }
        self.scopes(d, depth)
    }

    fn scopes(&mut self, d: DeclId, depth: u32) -> Option<()> {
        let ast = self.ast;
        let c = mangle::effective_ctx(ast, d)?;
        match ast.decls.get(c).kind() {
            DeclKind::TranslationUnit => Some(()),
            DeclKind::LinkageSpec => self.scopes(c, depth.checked_sub(1)?),
            DeclKind::Namespace | DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                self.decl(c, depth)
            }
            _ => None,
        }
    }

    fn args(&mut self, list: ArgListId, depth: u32) -> Option<()> {
        let depth = depth.checked_sub(1)?;
        for a in self.ast.types.args(list) {
            match a.view() {
                ArgView::Type(q) => self.ty(q, depth)?,
                ArgView::Value { ty, value } => match self.ast.consts.get(value) {
                    ConstValue::Scalar(Scalar::Int { .. } | Scalar::Bool { .. }) => {
                        self.ty(ty, depth)?;
                    }
                    _ => return None,
                },
                ArgView::Pack(l) => self.args(l, depth)?,
                _ => return None,
            }
        }
        Some(())
    }

    fn ty(&mut self, q: QualType, depth: u32) -> Option<()> {
        let ast = self.ast;
        let depth = depth.checked_sub(1)?;
        let q = ast.types.canonical(q);
        let bare = QualType::unqual(q.ty());
        if q != bare && !self.note(Component::Type(q)) {
            return Some(());
        }
        match ast.types.canonical_view(bare) {
            TypeView::Builtin(b) if plain_builtin(b) => Some(()),
            TypeView::Record(d) | TypeView::Enum(d) => self.decl(d, depth),
            TypeView::CanonTemplateTypeParm { .. } => {
                self.note(Component::Type(bare));
                Some(())
            }
            TypeView::Pointer(t)
            | TypeView::LValueRef(t)
            | TypeView::RValueRef(t)
            | TypeView::PackExpansion { pattern: t, .. } => {
                if self.note(Component::Type(bare)) {
                    self.ty(t, depth)
                } else {
                    Some(())
                }
            }
            _ => None,
        }
    }
}

/// Whether g++ derives the names of the guard and the TLS functions of
/// variable `d` from the name kiln does. It mangles a variable with C
/// language linkage for them, its namespace included; clang and kiln write
/// the plain name. The caller refuses an asm label and abi tags.
pub(super) fn derives(
    ast: &Ast,
    emit: &Emit<'_>,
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
    agrees(ast, emit, version, apart, d)
}

/// The walk of a declaration's name.
struct Form<'a> {
    ast: &'a Ast,
    emit: &'a Emit<'a>,
    apart: &'a FxHashSet<DeclId>,
    shapes: Shapes,
    /// The abi tags the name has.
    tags: Vec<&'a str>,
    /// The walk is in a type, not at the scopes of the entity itself.
    nested: bool,
}

impl<'a> Form<'a> {
    fn add(&mut self, s: Shape) {
        self.shapes.add(s);
    }

    /// The name and the scopes of `d`. Gives the abi tags of its type that
    /// are in the name for that alone.
    fn entity(&mut self, d: DeclId, depth: u32) -> Vec<&'a str> {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else {
            self.add(Shape::Other);
            return Vec::new();
        };
        let first = ast.first(d);
        let kind = ast.decls.get(first).kind();
        if ast.closure_lambda(first).is_some() {
            self.closure(first, depth);
            return Vec::new();
        }
        let outer = std::mem::take(&mut self.tags);
        self.own_name(first, kind);
        let mut names_class = true;
        if let Some((_, s)) = ast.spec_info(first) {
            self.constrained(s.template);
            if mangle::template_pattern_is_internal(ast, s.template) {
                self.add(Shape::InternalTemplate);
            }
            names_class = ast.decls.get(s.template).kind() == DeclKind::ClassTemplate;
            if ast.decls.get(s.template).kind() == DeclKind::FunctionTemplate {
                self.parameter_types(s.template, s.args);
            }
            self.args(Some(s.template), s.args, depth);
        }
        self.own_tags(first, if names_class { Shape::Tag } else { Shape::TemplateTag });
        let function = mangle::is_function_kind(kind);
        let variable = matches!(kind, DeclKind::Var | DeclKind::VarTemplateSpecialization);
        let mut own = Vec::new();
        if function {
            own = self.signature(first, depth);
        } else if let Some(t) = ast.decls.get(first).ty().filter(|_| variable) {
            own = self.unnamed_type(t, depth);
        }
        own.retain(|t| !self.tags.contains(t));
        let written = std::mem::take(&mut self.tags);
        match mangle::effective_ctx(ast, first) {
            Some(c) => self.scope(first, c, depth),
            None => self.add(Shape::Other),
        }
        if function || variable {
            self.linkage(first, variable, &own);
        }
        self.tags.extend(written);
        if !own.is_empty() {
            self.add(Shape::ResultTag);
            self.tags.extend(&own);
        }
        self.tags.extend(outer);
        own
    }

    /// The abi tags declared on `d`.
    fn own_tags(&mut self, d: DeclId, shape: Shape) {
        if let Some(tags) = mangle::abi_tags(self.ast, d) {
            self.add(shape);
            self.tags.extend(tags.split(','));
        }
    }

    /// What the linkage of function or variable `d` changes in its name.
    /// `own` are the abi tags of the type that is not written. The tags of
    /// the scopes have been collected.
    fn linkage(&mut self, d: DeclId, variable: bool, own: &[&str]) {
        let ast = self.ast;
        let local = std::iter::successors(mangle::effective_ctx(ast, d), |&c| {
            mangle::effective_ctx(ast, c)
        })
        .find(|&c| mangle::is_function_kind(ast.decls.get(c).kind()));
        if let Some(f) = local {
            if own.iter().any(|t| self.tags.contains(t))
                || (!own.is_empty()
                    && (mangle::is_internal_symbol(ast, f)
                        || !is_shared_function(ast, self.emit, f)))
            {
                self.add(Shape::LocalTag);
            }
            return;
        }
        if !own.is_empty() && mangle::is_internal_symbol(ast, d) {
            self.add(Shape::InternalTag);
        }
        self.unnamed_member(d, variable);
    }

    /// Function or variable `d` of an unnamed namespace.
    fn unnamed_member(&mut self, d: DeclId, variable: bool) {
        let ast = self.ast;
        if !self.in_unnamed_namespace(d) {
            return;
        }
        self.add(Shape::UnnamedMember);
        let internal = if variable {
            ast.decls.var(d).is_some_and(|v| {
                v.spec.storage() == VarStorage::Static
                    || (!v.spec.is_inline()
                        && ast.spec_info(d).is_none()
                        && ast.decls.get(d).ty().is_some_and(|t| {
                            let q = ast.types.effective_quals(t);
                            q.is_const() && !q.is_volatile()
                        }))
            })
        } else {
            ast.decls.function(d).is_some_and(|f| f.spec.storage() == FnStorage::Static)
        };
        if internal {
            self.add(Shape::UnnamedStatic);
        }
    }

    /// Whether `d` is a direct member of a namespace that is unnamed or in
    /// an unnamed one.
    fn in_unnamed_namespace(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let mut at = mangle::effective_ctx(ast, d);
        for _ in 0..256 {
            let Some(c) = at else { return false };
            match ast.decls.get(c).kind() {
                DeclKind::LinkageSpec => at = ast.decls.get(c).ctx(),
                DeclKind::Namespace => {
                    if matches!(ast.names.view(ast.decls.get(c).name()), DeclNameView::Empty) {
                        return true;
                    }
                    at = mangle::effective_ctx(ast, c);
                }
                _ => return false,
            }
        }
        false
    }

    /// The unqualified name of `d`.
    fn own_name(&mut self, d: DeclId, kind: DeclKind) {
        let ast = self.ast;
        let shape = match ast.names.view(ast.decls.get(d).name()) {
            DeclNameView::Identifier(_) | DeclNameView::Destructor(_) => return,
            DeclNameView::Operator(_) if kind.is_function() => return,
            DeclNameView::Constructor(_) if ast.decls.inherited_ctor(d).is_none() => return,
            DeclNameView::Constructor(_) => return self.inherited(d),
            DeclNameView::Conversion(_) | DeclNameView::LiteralOperator(_) => Shape::Conversion,
            DeclNameView::Empty if kind == DeclKind::Namespace => Shape::UnnamedNamespace,
            DeclNameView::Empty if matches!(kind, DeclKind::CXXRecord | DeclKind::Enum) => {
                match ast.decls.typedef_for_anon(d) {
                    Some(t) if ast.decls.get(t).kind() == DeclKind::TypeAlias => Shape::AliasNamed,
                    Some(_) => return,
                    None if mangle::tag_externally_visible(ast, d) => Shape::Unnamed,
                    None => Shape::Unnumbered,
                }
            }
            _ => Shape::Name,
        };
        self.add(shape);
    }

    /// Inherited constructor `d`, whose name has the base class, the template
    /// arguments of the base's constructor and its signature.
    fn inherited(&mut self, d: DeclId) {
        let ast = self.ast;
        let (Some(of), DeclNameView::Constructor(base)) =
            (ast.decls.inherited_ctor(d), ast.names.view(ast.decls.get(d).name()))
        else {
            return self.add(Shape::Name);
        };
        let TypeView::Record(base) = ast.types.canonical_view(QualType::unqual(base)) else {
            return self.add(Shape::Name);
        };
        self.entity(base, DEPTH);
        if let Some((_, s)) = ast.spec_info(of) {
            self.constrained(s.template);
            self.args(None, s.args, DEPTH);
        }
        self.signature(of, DEPTH);
        self.add(match Components::of(ast, d, base, of) {
            Some(true) => Shape::InheritedShift,
            Some(false) => Shape::Inherited,
            None => Shape::Name,
        });
    }

    /// Scope `c` of `d`.
    fn scope(&mut self, d: DeclId, c: DeclId, depth: u32) {
        let ast = self.ast;
        match ast.decls.get(c).kind() {
            DeclKind::TranslationUnit => {}
            DeclKind::LinkageSpec => match ast.decls.get(c).ctx() {
                Some(up) => self.scope(d, up, depth),
                None => self.add(Shape::Other),
            },
            DeclKind::Namespace | DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                self.entity(c, depth);
            }
            k if mangle::is_function_kind(k) => {
                if matches!(k, DeclKind::CXXConstructor | DeclKind::CXXDestructor) {
                    self.add(Shape::StructorLocal);
                } else if !ast.is_static_local(d) {
                    self.add(Shape::LocalClass);
                }
                let nested = std::mem::take(&mut self.nested);
                if !self.entity(c, depth).is_empty() && nested {
                    self.add(Shape::LocalTag);
                }
                self.nested = nested;
            }
            _ => self.add(Shape::Other),
        }
    }

    /// The initializer of variable `v`, which a closure type is in.
    fn member_initializer(&mut self, v: DeclId) {
        let ast = self.ast;
        if mangle::effective_ctx(ast, v).is_none_or(|c| ast.decls.record(c).is_none()) {
            return;
        }
        let mut written = v;
        for _ in 0..256 {
            match ast.instantiated_from(written) {
                Some(from) if from != written => written = from,
                _ => break,
            }
        }
        if ast.decls.var(ast.first(written)).is_some_and(|x| x.init.is_some()) {
            self.add(Shape::InClassClosure);
        } else if written == v
            || ast
                .member_spec_info(ast.first(v))
                .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization)
        {
            self.add(Shape::OutsideClosure);
        }
    }

    /// Closure type `d`.
    fn closure(&mut self, d: DeclId, depth: u32) {
        let ast = self.ast;
        self.add(Shape::Closure);
        let Some(l) = ast.closure_lambda(d) else { return };
        let data = ast.exprs.lambdas.get(l);
        let m = data.mangling;
        if m.number == 0 {
            self.add(Shape::UnnumberedClosure);
        }
        let member = m.context.is_none_or(|c| ast.decls.get(c).kind() == DeclKind::Field)
            && mangle::effective_ctx(ast, d).is_some_and(|c| {
                ast.decls.record(c).is_some()
                    && (ast.spec_info(c).is_some() || ast.instantiated_from(c).is_some())
            });
        if member {
            self.add(Shape::MemberClosure);
        }
        if self.apart.contains(&d) {
            self.add(Shape::ApartClosure);
        }
        // The variable whose initializer the closure type is in is written.
        if let Some(c) = m.context.filter(|_| m.number != 0) {
            let kind = ast.decls.get(c).kind();
            if matches!(kind, DeclKind::Var | DeclKind::VarTemplateSpecialization) {
                self.own_name(c, kind);
                self.unnamed_member(c, true);
                self.member_initializer(c);
                if ast.spec_info(c).is_some() {
                    self.add(Shape::VariableClosure);
                }
                if mangle::abi_tags(ast, c).is_some() {
                    self.add(Shape::Other);
                }
            }
        }
        // The parameters of the call operator are written.
        if let Some(op) = data.call_op {
            match ast.decls.get(op).ty().and_then(|t| ast.types.proto(t)).copied() {
                Some(p) => {
                    for &q in ast.types.params(&p) {
                        self.ty(q, depth);
                    }
                }
                None => self.add(Shape::Other),
            }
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
            self.add(Shape::Other);
        } else if mangle::is_constrained_template(ast, t) {
            self.add(Shape::Constraint);
        }
    }

    /// The non-type parameters of function template `t` for arguments
    /// `list`. clang writes none for the call operator of a closure type.
    fn parameter_types(&mut self, t: DeclId, list: ArgListId) {
        let ast = self.ast;
        let Some(info) = ast.template_info(t) else { return };
        if mangle::effective_ctx(ast, t).is_some_and(|c| ast.closure_lambda(c).is_some()) {
            return;
        }
        let written =
            TypeFlags::DEPENDENT | TypeFlags::INSTANTIATION_DEPENDENT | TypeFlags::UNDEDUCED;
        let params = ast.lists.iter::<DeclId>(ast.templates.param_list(info.params).params);
        for (i, p) in params.enumerate() {
            if ast.decls.get(p).kind() != DeclKind::NonTypeTemplateParm {
                continue;
            }
            let empty = ast.types.args(list).get(i).is_some_and(
                |a| matches!(a.view(), ArgView::Pack(l) if ast.types.args(l).is_empty()),
            );
            let typed =
                ast.decls.get(p).ty().is_some_and(|q| ast.types.flags(q.ty()).intersects(written));
            let auto = ast.decls.get(p).ty().is_some_and(|q| {
                let q = match ast.types.view(q.ty()) {
                    TypeView::PackExpansion { pattern, .. } => pattern,
                    _ => q,
                };
                ast.types.flags(q.ty()).contains(TypeFlags::UNDEDUCED)
                    && !ast.types.flags(q.ty()).contains(TypeFlags::DEPENDENT)
            });
            if empty || (typed && !auto) {
                self.add(Shape::ParameterType);
            } else if auto {
                self.add(Shape::AutoParameter);
            }
        }
    }

    /// The types in the name of function `f`: those of the template for a
    /// specialization, whose return type is written too. Gives the abi tags
    /// of a return type that is not.
    fn signature(&mut self, f: DeclId, depth: u32) -> Vec<&'a str> {
        let ast = self.ast;
        let template = ast.spec_info(f).map(|(_, s)| s.template);
        let written = match template {
            Some(t) => ast.template_info(t).and_then(|i| i.pattern),
            None => Some(f),
        };
        let Some(written) = written else {
            self.add(Shape::Other);
            return Vec::new();
        };
        if template.is_some()
            && mangle::effective_ctx(ast, f).is_some_and(|c| ast.spec_info(c).is_some())
        {
            self.add(Shape::MemberTemplate);
        }
        if [f, written].into_iter().any(|d| {
            ast.inherited_attr(d, AttrKind::ENABLE_IF).is_some()
                || !ast.pass_object_size_params(d).is_empty()
        }) {
            self.add(Shape::ClangAttribute);
        }
        for d in [Some(f), Some(written), ast.instantiated_from(f)].into_iter().flatten() {
            if ast.redecls_of(d).any(|r| ast.templates.trailing_requires.contains(r)) {
                self.add(Shape::Constraint);
            }
        }
        if ast.decls.function(written).is_none_or(|x| x.spec.has_explicit_object()) {
            self.add(Shape::Other);
        }
        let Some(p) = ast
            .decls
            .get(written)
            .ty()
            .and_then(|t| ast.types.proto_of(ast.types.desugar_top(t).ty()))
            .copied()
        else {
            self.add(Shape::Other);
            return Vec::new();
        };
        for &q in ast.types.params(&p) {
            self.ty(q, depth);
        }
        // The return type of a constructor template is not written, that of a
        // conversion function is its name.
        let kind = ast.decls.get(f).kind();
        let conversion =
            matches!(ast.names.view(ast.decls.get(f).name()), DeclNameView::Conversion(_));
        if conversion || (template.is_some() && kind != DeclKind::CXXConstructor) {
            self.ty(p.ret(), depth);
            if self.shapes.has(Shape::Placeholder)
                && self.is_unscoped(f)
                && let Some(t) = self.result(f)
                && self.unnamed_type(t, depth).iter().any(|t| !self.tags.contains(t))
            {
                self.add(Shape::DeducedTag);
            }
            Vec::new()
        } else {
            self.unnamed_type(p.ret(), depth)
        }
    }

    /// Whether the name of `d` has no scopes: a member of the global
    /// namespace or of `std`.
    fn is_unscoped(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let mut at = mangle::effective_ctx(ast, d);
        while let Some(c) = at {
            match ast.decls.get(c).kind() {
                DeclKind::LinkageSpec => at = ast.decls.get(c).ctx(),
                DeclKind::TranslationUnit => return true,
                DeclKind::Namespace if mangle::decl_name(ast, c) == "std" => {
                    at = mangle::effective_ctx(ast, c);
                }
                _ => return false,
            }
        }
        true
    }

    /// The type function `f` returns.
    fn result(&self, f: DeclId) -> Option<QualType> {
        let ast = self.ast;
        let t = ast.decls.get(f).ty()?;
        ast.types.proto_of(ast.types.desugar_top(t).ty()).map(FuncProto::ret)
    }

    /// A type that is not written into the name, but whose abi tags are.
    fn unnamed_type(&mut self, mut q: QualType, depth: u32) -> Vec<&'a str> {
        while self.ast.types.is_array(q)
            && let Some(e) = self.ast.types.element(q)
        {
            q = e;
        }
        let mut inner = Form {
            ast: self.ast,
            apart: self.apart,
            emit: self.emit,
            shapes: Shapes::default(),
            tags: Vec::new(),
            nested: true,
        };
        inner.ty(q, depth);
        // What the walk does not follow may hold a tag.
        for s in [
            Shape::Other,
            Shape::WrittenType,
            Shape::OtherValue,
            Shape::Expression,
            Shape::TemplateArgument,
        ] {
            if inner.shapes.has(s) {
                self.add(s);
            }
        }
        inner.tags
    }

    /// The arguments `list` of `template`, if it is known.
    fn args(&mut self, template: Option<DeclId>, list: ArgListId, depth: u32) {
        let ast = self.ast;
        // clang writes a conversion only where the parameter's type is not
        // settled by the template: in function templates, which overload,
        // and for `auto`.
        let settled = template.is_some_and(|t| {
            ast.decls.get(t).kind() == DeclKind::ClassTemplate
                && ast.template_info(t).is_some_and(|i| {
                    let params = ast.templates.param_list(i.params).params;
                    !ast.lists.iter::<DeclId>(params).any(|p| {
                        ast.decls.get(p).kind() == DeclKind::NonTypeTemplateParm
                            && ast.decls.get(p).ty().is_none_or(|q| {
                                ast.types.flags(q.ty()).contains(TypeFlags::UNDEDUCED)
                            })
                    })
                })
        });
        self.arg_list(settled, list, depth);
    }

    fn arg_list(&mut self, settled: bool, list: ArgListId, depth: u32) {
        let Some(depth) = depth.checked_sub(1) else { return self.add(Shape::Other) };
        for a in self.ast.types.args(list) {
            match a.view() {
                ArgView::Type(q) => self.ty(q, depth),
                ArgView::Value { ty, value } => self.value(settled, ty, value, depth),
                ArgView::Pack(l) => {
                    self.add(Shape::Pack);
                    self.arg_list(settled, l, depth);
                }
                ArgView::Expr { expr, .. } => self.expression(expr),
                ArgView::Profile(p) => match self.ast.types.profile_expr(p) {
                    Some(e) => self.expression(e),
                    None => self.add(Shape::Expression),
                },
                ArgView::Template(n) => {
                    self.add(Shape::TemplateArgument);
                    if let Some(t) = self.ast.types.template_decl(n) {
                        self.own_tags(t, Shape::Tag);
                    }
                }
                ArgView::TemplateExpansion { .. } => self.add(Shape::TemplateArgument),
                ArgView::Null => self.add(Shape::OtherValue),
            }
        }
    }

    /// Value `value` of type `ty` as a template argument.
    fn value(&mut self, settled: bool, ty: QualType, value: ConstValueId, depth: u32) {
        let ast = self.ast;
        let shape = match ast.consts.get(value) {
            ConstValue::Aggregate(_) => Shape::ObjectValue,
            ConstValue::Scalar(s) => match s {
                Scalar::Int { .. } | Scalar::Bool { .. } => Shape::IntValue,
                Scalar::Null { .. }
                    if matches!(
                        ast.types.canonical_view(ty),
                        TypeView::Builtin(BuiltinType::NullPtr)
                    ) =>
                {
                    Shape::NullptrValue
                }
                Scalar::Null { .. } => Shape::NullValue,
                Scalar::Float { kind: FloatKind::Single | FloatKind::Double, .. } => {
                    Shape::FloatValue
                }
                Scalar::Float { kind: FloatKind::X87Extended, .. } => Shape::LongDoubleValue,
                Scalar::Pointer {
                    base: PtrBase::Decl(d) | PtrBase::Function(d),
                    offset: 0,
                    past: false,
                    ..
                } => {
                    let nested = std::mem::replace(&mut self.nested, true);
                    self.entity(d, depth);
                    self.nested = nested;
                    self.address(settled, d, ty)
                }
                Scalar::Pointer { base: PtrBase::Decl(_), .. } => Shape::PartValue,
                Scalar::MemberPtr { member, path: [], .. } => {
                    let nested = std::mem::replace(&mut self.nested, true);
                    self.entity(member, depth);
                    self.nested = nested;
                    Shape::MemberValue
                }
                _ => Shape::OtherValue,
            },
        };
        self.add(shape);
        self.ty(ty, depth);
    }

    /// The address of `d` as an argument for a parameter of type `ty`.
    fn address(&self, settled: bool, d: DeclId, ty: QualType) -> Shape {
        let ast = self.ast;
        let (Some(from), Some(to)) = (ast.decls.get(d).ty(), ast.types.pointee(ty)) else {
            return Shape::OtherValue;
        };
        if ast.types.same_type(from, to) {
            Shape::EntityValue
        } else if ast.types.canonical(from).ty() == ast.types.canonical(to).ty()
            || ast.types.is_function(from)
        {
            if settled { Shape::EntityValue } else { Shape::ConvertedValue }
        } else {
            Shape::PartValue
        }
    }

    /// Expression `e` of a dependent signature.
    fn expression(&mut self, e: ExprId) {
        let ast = self.ast;
        if self.is_scoped_value(e) {
            self.add(Shape::ScopedValue);
        }
        let mut at = e;
        for _ in 0..16 {
            match ast.exprs.get(at).kind() {
                ExprKind::ImplicitCastExpr | ExprKind::ParenExpr | ExprKind::ConstantExpr => {
                    at = ast.exprs.operand(at);
                }
                ExprKind::PackExpansionExpr => {
                    self.add(Shape::Expansion);
                    at = ast.exprs.operand(at);
                }
                ExprKind::DeclRefExpr
                    if ast.decls.get(ast.exprs.decl(at)).kind()
                        == DeclKind::NonTypeTemplateParm =>
                {
                    return self.add(Shape::ParamValue);
                }
                _ => break,
            }
        }
        self.add(Shape::Expression);
    }

    fn ty(&mut self, q: QualType, depth: u32) {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return self.add(Shape::Other) };
        let flags = ast.types.flags(q.ty());
        let dependent = flags.contains(TypeFlags::DEPENDENT);
        if flags.contains(TypeFlags::INSTANTIATION_DEPENDENT) && !dependent {
            self.add(Shape::WrittenType);
            if self.names_scoped_value(q, depth) {
                self.add(Shape::ScopedValue);
            }
            return;
        }
        if dependent && self.names_alias(q, depth) {
            self.add(Shape::Alias);
        }
        if dependent && self.scoped_in_alias(q, depth) {
            self.add(Shape::AliasScope);
        }
        match ast.types.canonical_view(q) {
            TypeView::Builtin(b) => {
                if !plain_builtin(b) {
                    self.add(Shape::Other);
                }
            }
            TypeView::Pointer(t) | TypeView::LValueRef(t) | TypeView::RValueRef(t) => {
                self.ty(t, depth);
            }
            TypeView::Record(d) | TypeView::Enum(d) => {
                let nested = std::mem::replace(&mut self.nested, true);
                self.entity(d, depth);
                self.nested = nested;
            }
            TypeView::CanonTemplateTypeParm { pack, .. } => {
                if pack {
                    self.add(Shape::Expansion);
                }
            }
            TypeView::PackExpansion { pattern, .. } => {
                self.add(Shape::Expansion);
                self.ty(pattern, depth);
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.add(Shape::Specialization);
                self.template(name, depth);
                self.args(None, args, depth);
            }
            TypeView::InjectedClassName { injected, .. } => self.ty(injected, depth),
            TypeView::DependentName { nns, .. } => {
                self.add(Shape::DependentName);
                self.qualifier(nns, depth);
            }
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.add(Shape::DependentName);
                self.qualifier(nns, depth);
                self.args(None, args, depth);
            }
            TypeView::Function(p) => {
                self.add(Shape::FunctionType);
                for &t in ast.types.params(&p) {
                    self.ty(t, depth);
                }
                self.ty(p.ret(), depth);
            }
            TypeView::ConstantArray(a) => {
                self.add(Shape::ArrayType);
                self.ty(a.elem, depth);
            }
            TypeView::IncompleteArray(t) => {
                self.add(Shape::ArrayType);
                self.ty(t, depth);
            }
            TypeView::DependentSizedArray { elem, size } => {
                self.add(Shape::ArrayType);
                let size = match size {
                    ExprOperand::Expr(e) => Some(e),
                    ExprOperand::Profile(p) => ast.types.profile_expr(p),
                };
                match size {
                    Some(e) => self.expression(e),
                    None => self.add(Shape::Expression),
                }
                self.ty(elem, depth);
            }
            TypeView::MemberPointer { pointee, class } => {
                self.add(Shape::MemberPointerType);
                self.ty(pointee, depth);
                self.ty(QualType::new(class, 0), depth);
            }
            // Of a constrained one g++ and clang write the constraint.
            TypeView::Auto {
                keyword: AutoKeyword::Auto | AutoKeyword::DecltypeAuto,
                concept: None,
                ..
            } => self.add(Shape::Placeholder),
            _ => {
                self.add(Shape::Other);
                if self.names_scoped_value(q, depth) {
                    self.add(Shape::ScopedValue);
                }
            }
        }
    }

    /// The template a dependent specialization names.
    fn template(&mut self, n: TemplateNameId, depth: u32) {
        let ast = self.ast;
        let n = ast.types.canonical_template_name(n);
        let TemplateName::Template(t) = ast.types.template_name_view(n) else {
            return self.add(Shape::TemplateArgument);
        };
        if !matches!(ast.names.view(ast.decls.get(t).name()), DeclNameView::Identifier(_)) {
            self.add(Shape::Name);
        }
        self.own_tags(t, Shape::Tag);
        match mangle::effective_ctx(ast, t) {
            Some(c) => self.scope(t, c, depth),
            None => self.add(Shape::Other),
        }
    }

    /// The qualifier of a member of a dependent type.
    fn qualifier(&mut self, n: NnsId, depth: u32) {
        match self.ast.types.nns_view(n) {
            Nns::Type { ty, .. } => self.ty(ty, depth),
            Nns::Identifier { prefix: Some(p), .. } => match depth.checked_sub(1) {
                Some(depth) => self.qualifier(p, depth),
                None => self.add(Shape::Other),
            },
            _ => self.add(Shape::Other),
        }
    }

    /// Whether dependent type `q` is written with an alias template.
    fn names_alias(&self, q: QualType, depth: u32) -> bool {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return true };
        match ast.types.view(q.ty()) {
            TypeView::TemplateSpecialization { alias: true, .. } => true,
            TypeView::TemplateSpecialization { args, .. }
            | TypeView::DependentTemplateSpecialization { args, .. } => ast
                .types
                .args(args)
                .iter()
                .any(|a| matches!(a.view(), ArgView::Type(t) if self.names_alias(t, depth))),
            TypeView::Elaborated { named: t, .. }
            | TypeView::Paren(t)
            | TypeView::Typedef { underlying: t, .. }
            | TypeView::Using { underlying: t, .. }
            | TypeView::PackExpansion { pattern: t, .. }
            | TypeView::Pointer(t)
            | TypeView::LValueRef(t)
            | TypeView::RValueRef(t) => self.names_alias(t, depth),
            TypeView::DependentName { nns, .. } => match ast.types.nns_view(nns) {
                Nns::Type { ty, .. } => self.names_alias(ty, depth),
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether dependent type `q` is, or is made of, a member of an alias
    /// template specialization. As a template argument and through another
    /// alias g++ too writes what the alias stands for.
    fn scoped_in_alias(&self, q: QualType, depth: u32) -> bool {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return true };
        match ast.types.view(q.ty()) {
            TypeView::Elaborated { named: t, .. }
            | TypeView::Paren(t)
            | TypeView::Typedef { underlying: t, .. }
            | TypeView::Using { underlying: t, .. }
            | TypeView::PackExpansion { pattern: t, .. }
            | TypeView::Pointer(t)
            | TypeView::LValueRef(t)
            | TypeView::RValueRef(t)
            | TypeView::IncompleteArray(t)
            | TypeView::DependentSizedArray { elem: t, .. } => self.scoped_in_alias(t, depth),
            TypeView::ConstantArray(a) => self.scoped_in_alias(a.elem, depth),
            TypeView::MemberPointer { pointee, class } => {
                self.scoped_in_alias(pointee, depth)
                    || self.scoped_in_alias(QualType::unqual(class), depth)
            }
            TypeView::Function(p) => {
                self.scoped_in_alias(p.ret(), depth)
                    || ast.types.params(&p).iter().any(|&t| self.scoped_in_alias(t, depth))
            }
            TypeView::DependentName { nns, .. }
            | TypeView::DependentTemplateSpecialization { nns, .. } => {
                let mut at = Some(nns);
                while let Some(n) = at {
                    at = match ast.types.nns_view(n) {
                        Nns::Type { ty, .. } => {
                            return self.is_alias(ty) || self.scoped_in_alias(ty, depth);
                        }
                        Nns::Identifier { prefix, .. } => prefix,
                        _ => None,
                    };
                }
                false
            }
            _ => false,
        }
    }

    /// Whether `q` is written as an alias template specialization.
    fn is_alias(&self, mut q: QualType) -> bool {
        for _ in 0..DEPTH {
            q = match self.ast.types.view(q.ty()) {
                TypeView::TemplateSpecialization { alias, .. } => return alias,
                TypeView::Elaborated { named: t, .. }
                | TypeView::Paren(t)
                | TypeView::Typedef { underlying: t, .. }
                | TypeView::Using { underlying: t, .. } => t,
                _ => return false,
            };
        }
        true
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
            | B::Float128
            | B::Float16
            | B::BFloat16
            | B::Float32
            | B::Float64
            | B::StdFloat128
            | B::Float32x
            | B::Float64x
            | B::NullPtr
    )
}
