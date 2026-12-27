//! Which declarations `g++` names as kiln does.
//!
//! For names both compilers write alike, a walk of the declaration's name collects
//! the forms it is made of ([`Shape`]), the plain ones included. g++ is
//! answered only when each of them is on the list a differential test proves
//! ([`Shapes::TESTED`]); a form known to differ answers
//! [`Reason::KnownDivergence`], any other [`Reason::NotModelled`]. What the
//! walk does not know adds a shape that is on no list.

mod table;

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::consts::{ConstValue, FloatKind, PtrBase, Scalar};
use kiln_ast::decl::{DeclKind, FnStorage, VarStorage};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ArgListId, ConstValueId, DeclId, ExprId, NnsId, QualType, TemplateNameId};
use kiln_ast::names::DeclNameView;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{
    AddrSpace, ArgView, AutoKeyword, BuiltinType, ExcSpec, ExprOperand, FuncProto, Nns, Quals,
    RefQual, TemplateName, TypeFlags, TypeView,
};
use kiln_source::fx::FxHashSet;

use super::Reason;
use super::locals::is_shared_function;
use super::marks::{self, Marks};
use crate::emission::Emit;
use crate::mangle;

/// How deep a type is followed.
const DEPTH: u32 = 32;

/// What a name is made of. It is given when each of its shapes is on the
/// list of the tested ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Shape {
    // ---- shapes a differential test covers -----------------------------
    /// The name as it is written: a variable of the global namespace, `main`,
    /// or an entity with C language linkage.
    Plain,
    /// An asm label.
    Label,
    /// The name of a function that is an identifier.
    FunctionName,
    /// The name of a variable.
    VariableName,
    /// The name of a class.
    ClassName,
    /// The name of an enumeration.
    EnumName,
    /// The name of a namespace.
    NamespaceName,
    /// The name of a data member.
    FieldName,
    /// The name of an operator function.
    OperatorName,
    /// A constructor or destructor.
    Structor,
    /// An unnamed class or enumeration a `typedef` names.
    TypedefNamed,
    /// A linkage specification around an entity that is mangled.
    LinkageScope,
    /// A static local.
    StaticLocal,
    /// The arguments of a template.
    Arguments,
    /// A fundamental type.
    Fundamental,
    /// A pointer type.
    Pointer,
    /// An lvalue reference type.
    LValueRef,
    /// An rvalue reference type.
    RValueRef,
    /// A `const` or `volatile` type.
    Qualified,
    /// A `__restrict` pointer.
    Restrict,
    /// A template parameter in a signature.
    TypeParam,
    /// A function with an ellipsis.
    Variadic,
    /// A member function, or a function type, with cv-qualifiers.
    QualifiedFunction,
    /// The same with a ref-qualifier.
    RefQualifiedFunction,
    /// A `noexcept` function type.
    NothrowFunction,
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
    /// An abi tag of a namespace, which no name has itself.
    NamespaceTag,
    /// An abi tag of a class.
    ClassTag,
    /// An abi tag of a class template.
    ClassTemplateTag,
    /// An abi tag of a function that is not instantiated.
    FunctionTag,
    /// The same of a variable.
    VariableTag,
    /// An abi tag of the return type of a function that does not write it.
    ResultTag,
    /// An abi tag of the type of a variable.
    TypeTag,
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
    /// An attribute that is not known to leave the name alone, on the entity,
    /// a scope or a type.
    Attribute,
    /// A function or variable other units cannot name in an `extern "C"`
    /// block, which has no C language linkage: g++ writes the plain name of a
    /// function, and that of a variable from 16 on.
    InternalC,
    /// An abi tag of a member of a class template, or one the first
    /// declaration lacks: the compilers copy it at different times. One of
    /// an inherited constructor, which only g++ writes, from 14 on. Any the
    /// mangler does not see, as that of a variable template that is explicitly
    /// specialized.
    MemberTag,
    /// An abi tag of an enumeration, or of an entity whose name is not
    /// mangled.
    OtherTag,
    /// An abi tag that only a value template argument has: of its type, or
    /// of the entity it names. g++ leaves out one that is not written.
    ValueTag,
    /// A closure type whose lambda-expression is not found where g++ is
    /// proven to number it alike ([`super::places`]).
    UnplacedClosure,
    /// The conversion function of a closure type, which the GNU table alone
    /// answers.
    ClosureConversion,
    /// An abi tag in the signature of a closure type's call operator.
    ClosureTag,
    /// An abi tag of the type deduced for the return type of a function
    /// template, in a name with scopes.
    PlaceholderTag,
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
    /// A decltype or constrained placeholder the GNU table checks.
    TableType,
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
    /// The address of an entity with C language linkage that is not a member
    /// of the global namespace: g++ does not write its namespace, the
    /// mangler does.
    ScopedCValue,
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
    /// The function a closure type converts to: `__invoke` in clang, `_FUN`
    /// in g++.
    Invoker,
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
struct Shapes(u128);

impl Shapes {
    /// What the differential test proves equal in g++ 13, 14 and 16.
    const TESTED: Shapes = Shapes::of(&[
        Shape::Plain,
        Shape::Label,
        Shape::FunctionName,
        Shape::VariableName,
        Shape::ClassName,
        Shape::EnumName,
        Shape::NamespaceName,
        Shape::FieldName,
        Shape::OperatorName,
        Shape::Structor,
        Shape::TypedefNamed,
        Shape::LinkageScope,
        Shape::StaticLocal,
        Shape::Arguments,
        Shape::Fundamental,
        Shape::Pointer,
        Shape::LValueRef,
        Shape::RValueRef,
        Shape::Qualified,
        Shape::Restrict,
        Shape::TypeParam,
        Shape::Variadic,
        Shape::QualifiedFunction,
        Shape::RefQualifiedFunction,
        Shape::NothrowFunction,
        Shape::IntValue,
        Shape::NullValue,
        Shape::EntityValue,
        Shape::MemberValue,
        Shape::FloatValue,
        Shape::ParamValue,
        Shape::NamespaceTag,
        Shape::ClassTag,
        Shape::ClassTemplateTag,
        Shape::FunctionTag,
        Shape::VariableTag,
        Shape::ResultTag,
        Shape::TypeTag,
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

    /// The abi tags.
    const TAGS: Shapes = Shapes::of(&[
        Shape::NamespaceTag,
        Shape::ClassTag,
        Shape::ClassTemplateTag,
        Shape::FunctionTag,
        Shape::VariableTag,
        Shape::ResultTag,
        Shape::TypeTag,
    ]);

    /// The shapes it proves equal in one name with an abi tag, whose place
    /// depends on the rest of the name. A value that is an entity is not one:
    /// only g++ writes the tag of its type there.
    const TESTED_WITH_TAG: Shapes = Shapes::of(&[
        Shape::FunctionName,
        Shape::VariableName,
        Shape::ClassName,
        Shape::EnumName,
        Shape::NamespaceName,
        Shape::OperatorName,
        Shape::Structor,
        Shape::StaticLocal,
        Shape::Arguments,
        Shape::Fundamental,
        Shape::Pointer,
        Shape::LValueRef,
        Shape::RValueRef,
        Shape::Qualified,
        Shape::TypeParam,
        Shape::QualifiedFunction,
        Shape::IntValue,
        Shape::Pack,
        Shape::MemberTemplate,
        Shape::Specialization,
        Shape::DependentName,
        Shape::LocalClass,
        Shape::Closure,
        Shape::Expansion,
        Shape::Internal,
        Shape::UnnamedNamespace,
        Shape::UnnamedMember,
        Shape::Conversion,
        Shape::FunctionType,
        Shape::ArrayType,
        Shape::MemberPointerType,
        Shape::TypedefNamed,
        Shape::LinkageScope,
        Shape::Restrict,
        Shape::Variadic,
        Shape::RefQualifiedFunction,
        Shape::NothrowFunction,
        Shape::NullValue,
        Shape::FloatValue,
        Shape::ParamValue,
        Shape::Alias,
    ]);

    /// What it proves different in each of them.
    const DIVERGE: Shapes = Shapes::of(&[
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
        Shape::Invoker,
        Shape::VariableClosure,
        Shape::OutsideClosure,
        Shape::AliasNamed,
        Shape::Unnumbered,
    ]);

    /// The places and numbers of closure types, which a type that is not
    /// written does not show.
    const COUNTED: Shapes = Shapes::of(&[
        Shape::UnplacedClosure,
        Shape::UnnumberedClosure,
        Shape::MemberClosure,
        Shape::VariableClosure,
        Shape::StructorLocal,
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
            bits |= 1_u128 << all[i] as u8;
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

    /// The answer of g++ `version` for a name of these shapes: a Reason
    /// unless there is one and each is on the list.
    fn verdict(self, version: u32) -> Result<(), Reason> {
        let differs = match version {
            13 => Self::DIVERGE.0 | Self::BEFORE_14.0 | Self::BEFORE_16.0,
            14 => Self::DIVERGE.0 | Self::BEFORE_16.0,
            16 => Self::DIVERGE.0 | Self::of(&[Shape::UnnamedMember]).0,
            _ => return Err(Reason::NotModelled),
        };
        if self.0 & differs != 0 {
            return Err(Reason::KnownDivergence);
        }
        let tagged = self.0 & Self::TAGS.0 != 0;
        let beside = if tagged { Self::TAGS.0 | Self::TESTED_WITH_TAG.0 } else { u128::MAX };
        let tested = Self::TESTED.0 & beside;
        if self.0 == 0 || self.0 & !tested != 0 { Err(Reason::NotModelled) } else { Ok(()) }
    }
}

/// What the names of a unit are judged with.
#[derive(Clone, Copy)]
pub(super) struct Unit<'a> {
    pub(super) ast: &'a Ast,
    pub(super) emit: &'a Emit<'a>,
    /// The closure types g++ is known to number otherwise.
    pub(super) apart: &'a FxHashSet<DeclId>,
    pub(super) marks: &'a Marks,
    /// The closure types in a place g++ is proven to number alike.
    pub(super) placed: &'a FxHashSet<DeclId>,
    pub(super) anon: Option<&'a mangle::AnonIds>,
}

/// Which table the proof covers. The common proof uses clang's numbering
/// and substitutions. A GNU-specific answer needs its own complete walk.
#[derive(Clone, Copy)]
pub(super) enum Spelling {
    Common,
    Gnu,
}

/// The spelling proved for g++ `version`.
pub(super) fn agrees(unit: Unit<'_>, version: u32, d: DeclId) -> Result<Spelling, Reason> {
    // Only these parts can have a different proof in the GNU table.
    const GNU: Shapes = Shapes::of(&[
        Shape::ScopedValue,
        Shape::StructorLocal,
        Shape::UnnumberedClosure,
        Shape::MemberClosure,
        Shape::VariableClosure,
        Shape::UnplacedClosure,
        Shape::ClosureConversion,
        Shape::Invoker,
        Shape::InternalTemplate,
        Shape::ParameterType,
        Shape::AutoParameter,
        Shape::Constraint,
        Shape::Expression,
        Shape::WrittenType,
        Shape::TableType,
    ]);
    let forms = shapes(unit, d);
    let common = forms.verdict(version).and_then(|()| {
        // Clang's __invoke cannot stand for GNU's _FUN.
        if mangle::is_closure_invoker(unit.ast, d) {
            Err(Reason::NotModelled)
        } else {
            Ok(Spelling::Common)
        }
    });
    // What is known of a part in the GNU table says nothing beside a part
    // that no table has, nor beside an abi tag.
    let rest = Shapes(forms.0 & !GNU.0);
    if rest.0 & !Shapes::TESTED.0 != 0 || forms.0 & Shapes::TAGS.0 != 0 {
        return common.map_err(|_| rest.verdict(version).err().unwrap_or(Reason::NotModelled));
    }
    if (version == 16 && forms.has(Shape::UnnamedMember))
        || forms.has(Shape::Label)
        || forms.has(Shape::Plain)
    {
        return common;
    }
    let anon = unit.anon.ok_or(Reason::NotModelled)?;
    match table::check(unit.ast, version, anon, d) {
        None => common,
        Some(Ok(())) => Ok(Spelling::Gnu),
        Some(Err(reason)) => {
            // That a form is known to differ says more, but for those whose
            // difference the GNU table writes wherever they stand.
            const WRITTEN: Shapes = Shapes::of(&[Shape::ParameterType, Shape::InternalTemplate]);
            let known = Shapes(forms.0 & !WRITTEN.0);
            Err(match known.verdict(version) {
                Err(Reason::KnownDivergence) => Reason::KnownDivergence,
                _ => reason,
            })
        }
    }
}

/// Whether `d`, its type or a scope of it has an attribute that is not known
/// to leave the symbols of g++ alone.
pub(super) fn is_attributed(unit: Unit<'_>, d: DeclId) -> bool {
    let Unit { ast, marks, .. } = unit;
    let mut around =
        std::iter::successors(Some(d), |&c| mangle::effective_ctx(ast, c)).take(DEPTH as usize * 8);
    around.any(|c| marks.has_attribute(ast, c))
        || ast.decls.get(d).ty().is_some_and(|t| marks::is_attributed(ast, t))
}

/// The shapes of the name of `d`.
fn shapes(unit: Unit<'_>, d: DeclId) -> Shapes {
    let ast = unit.ast;
    let mut form = Form { unit, ast, shapes: Shapes::default(), tags: Vec::new(), nested: false };
    let local = ast.is_static_local(d);
    if !ast.modules.units.is_empty() || (local && ast.lang_c) {
        form.shapes.add(Shape::Program);
        return form.shapes;
    }
    if is_attributed(unit, d) {
        form.shapes.add(Shape::Attribute);
    }
    if mangle::asm_label_bytes(ast, d).is_some() {
        form.shapes.add(Shape::Label);
        return form.shapes;
    }
    if !local && mangle::is_unmangled(ast, d) && !mangle::is_regcall_fn(ast, d) {
        form.shapes.add(Shape::Plain);
        if unit.marks.has_tag(ast, d) {
            form.shapes.add(Shape::OtherTag);
        }
        return form.shapes;
    }
    form.entity(d, DEPTH);
    // Entities other units cannot name: g++ 16 marks those of an unnamed
    // namespace. A static local is named after its function.
    if local {
        form.shapes.add(Shape::StaticLocal);
    }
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
pub(super) fn derives(unit: Unit<'_>, version: u32, d: DeclId) -> Result<Spelling, Reason> {
    if is_scoped_c(unit.ast, d) {
        return Err(Reason::KnownDivergence);
    }
    agrees(unit, version, d)
}

/// Whether `d` has C language linkage and is not a member of the global
/// namespace.
fn is_scoped_c(ast: &Ast, d: DeclId) -> bool {
    let mut scope = mangle::effective_ctx(ast, d);
    while let Some(c) = scope
        && ast.decls.get(c).kind() == DeclKind::LinkageSpec
    {
        scope = ast.decls.get(c).ctx();
    }
    mangle::is_extern_c(ast, d)
        && scope.is_none_or(|c| ast.decls.get(c).kind() != DeclKind::TranslationUnit)
}

/// The walk of a declaration's name.
struct Form<'a> {
    unit: Unit<'a>,
    ast: &'a Ast,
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
        if self.unit.marks.has_attribute(ast, first) {
            self.add(Shape::Attribute);
        }
        let outer = std::mem::take(&mut self.tags);
        self.own_name(first, kind);
        let mut tag = match kind {
            DeclKind::Namespace => Shape::NamespaceTag,
            DeclKind::CXXRecord => Shape::ClassTag,
            k if mangle::is_function_kind(k) => Shape::FunctionTag,
            DeclKind::Var => Shape::VariableTag,
            _ => Shape::OtherTag,
        };
        if let Some((_, s)) = ast.spec_info(first) {
            self.constrained(s.template);
            if mangle::template_pattern_is_internal(ast, s.template) {
                self.add(Shape::InternalTemplate);
            }
            self.add(Shape::Arguments);
            tag = match ast.decls.get(s.template).kind() {
                DeclKind::ClassTemplate => Shape::ClassTemplateTag,
                _ => Shape::TemplateTag,
            };
            if ast.decls.get(s.template).kind() == DeclKind::FunctionTemplate {
                self.parameter_types(s.template, s.args);
            }
            self.args(Some(s.template), s.args, depth);
        }
        self.own_tags(first, tag);
        self.closure_member(first);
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
            if self.is_internal_c(first) {
                self.add(Shape::InternalC);
            }
            self.linkage(first, variable, &own);
        }
        self.tags.extend(written);
        if !own.is_empty() {
            self.add(if function { Shape::ResultTag } else { Shape::TypeTag });
            self.tags.extend(&own);
        }
        self.tags.extend(outer);
        own
    }

    /// Whether `d` is a member of a namespace, declared in an `extern "C"`
    /// block and without C language linkage.
    fn is_internal_c(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let scope = mangle::effective_ctx(ast, d).map(|c| ast.decls.get(c).kind());
        matches!(
            scope,
            None | Some(DeclKind::TranslationUnit | DeclKind::Namespace | DeclKind::LinkageSpec)
        ) && !mangle::is_extern_c(ast, d)
            && ast.redecls_of(d).any(|r| mangle::in_extern_c_context(ast, r))
    }

    /// The abi tags declared on `d`.
    fn own_tags(&mut self, d: DeclId, shape: Shape) {
        if self.unit.marks.has_doubtful_tag(self.ast, d) {
            self.add(Shape::MemberTag);
        }
        let tags = mangle::abi_tags(self.ast, d);
        if tags.is_none() && self.unit.marks.has_tag(self.ast, d) {
            self.add(Shape::MemberTag);
        }
        if let Some(tags) = tags {
            self.add(shape);
            self.tags.extend(tags.split(','));
        }
    }

    /// What `d` is as a member of a closure type.
    fn closure_member(&mut self, d: DeclId) {
        let ast = self.ast;
        let Some(c) = mangle::effective_ctx(ast, d).filter(|&c| ast.closure_lambda(c).is_some())
        else {
            return;
        };
        if matches!(ast.names.view(ast.decls.get(d).name()), DeclNameView::Conversion(_)) {
            self.add(Shape::ClosureConversion);
        }
        let from = ast.spec_info(d).map_or(d, |(_, s)| s.from);
        let pattern = ast.spec_info(d).and_then(|(_, s)| ast.template_info(s.template)?.pattern);
        if ast.closure_invoker(c).is_some_and(|i| {
            [Some(d), Some(from), pattern]
                .into_iter()
                .flatten()
                .any(|x| ast.first(x) == ast.first(i))
        }) {
            self.add(Shape::Invoker);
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
                        || !is_shared_function(ast, self.unit.emit, f)))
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
            DeclNameView::Identifier(_) => match kind {
                DeclKind::Var | DeclKind::VarTemplateSpecialization => Shape::VariableName,
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => Shape::ClassName,
                DeclKind::Enum => Shape::EnumName,
                DeclKind::Namespace => Shape::NamespaceName,
                DeclKind::Field => Shape::FieldName,
                k if mangle::is_function_kind(k) => Shape::FunctionName,
                _ => Shape::Name,
            },
            DeclNameView::Operator(_) if kind.is_function() => Shape::OperatorName,
            DeclNameView::Destructor(_) => Shape::Structor,
            DeclNameView::Constructor(_) if ast.decls.inherited_ctor(d).is_none() => {
                Shape::Structor
            }
            DeclNameView::Constructor(_) => return self.inherited(d),
            DeclNameView::Conversion(_) | DeclNameView::LiteralOperator(_) => Shape::Conversion,
            DeclNameView::Empty if kind == DeclKind::Namespace => Shape::UnnamedNamespace,
            DeclNameView::Empty if matches!(kind, DeclKind::CXXRecord | DeclKind::Enum) => {
                match ast.decls.typedef_for_anon(d) {
                    Some(t) if ast.decls.get(t).kind() == DeclKind::TypeAlias => Shape::AliasNamed,
                    Some(_) => Shape::TypedefNamed,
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
        // The constructor of a base's base is inherited through each.
        let tagged = std::iter::successors(Some(of), |&c| ast.decls.inherited_ctor(c))
            .take(DEPTH as usize)
            .any(|c| self.unit.marks.has_tag(ast, c));
        if tagged {
            self.add(Shape::MemberTag);
        }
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
            DeclKind::LinkageSpec => {
                self.add(Shape::LinkageScope);
                match ast.decls.get(c).ctx() {
                    Some(up) => self.scope(d, up, depth),
                    None => self.add(Shape::Other),
                }
            }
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
        if !self.unit.placed.contains(&ast.first(d)) {
            self.add(Shape::UnplacedClosure);
        }
        let member = m.context.is_none_or(|c| ast.decls.get(c).kind() == DeclKind::Field)
            && mangle::effective_ctx(ast, d).is_some_and(|c| {
                ast.decls.record(c).is_some()
                    && (ast.spec_info(c).is_some() || ast.instantiated_from(c).is_some())
            });
        if member {
            self.add(Shape::MemberClosure);
        }
        if self.unit.apart.contains(&d)
            || self.unit.anon.is_some_and(|a| a.is_counted_apart(ast, d))
        {
            self.add(Shape::ApartClosure);
        }
        // No table has the tag of a variable beside its closure types.
        if m.number == 0
            && ast.closure_owner(d).is_some_and(|o| {
                ast.decls.get(o).kind() == DeclKind::Var && mangle::abi_tags(ast, o).is_some()
            })
        {
            self.add(Shape::Other);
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
        // The parameters of the call operator are written, its return type is
        // not, but may have an abi tag.
        match data.call_op.map(|op| (op, ast.decls.get(op).ty().and_then(|t| ast.types.proto(t)))) {
            Some((op, Some(&p))) => {
                if is_attributed(self.unit, op) {
                    self.add(Shape::Attribute);
                }
                for &q in ast.types.params(&p) {
                    self.ty(q, depth);
                    self.closure_tags(q, depth);
                }
                if p.variadic() {
                    self.add(Shape::Variadic);
                }
                self.result_tags(op, p.ret(), depth);
            }
            _ => self.add(Shape::Other),
        }
        if let Some(c) = mangle::effective_ctx(ast, d) {
            self.scope(d, c, depth);
        }
    }

    /// The abi tags of type `q` in the signature of a closure type.
    fn closure_tags(&mut self, q: QualType, depth: u32) {
        if !self.unnamed_type(q, depth).is_empty() {
            self.add(Shape::ClosureTag);
        }
    }

    /// The abi tags of result `q` of call operator `op`. The scopes of a
    /// closure type of `op` itself lead back to `op`: only its signature is
    /// walked.
    fn result_tags(&mut self, op: DeclId, q: QualType, depth: u32) {
        let ast = self.ast;
        let own = match ast.types.canonical_view(q) {
            TypeView::Record(c) => mangle::effective_ctx(ast, c)
                .filter(|&f| ast.first(f) == ast.first(op))
                .and_then(|_| ast.closure_lambda(c)),
            _ => None,
        };
        let Some(l) = own else { return self.closure_tags(q, depth) };
        let inner = ast.exprs.lambdas.get(l).call_op;
        let proto = |f| ast.types.proto(ast.decls.get(f).ty()?).copied();
        let Some((depth, (inner, p))) =
            depth.checked_sub(1).zip(inner.and_then(|f| Some((f, proto(f)?))))
        else {
            return self.add(Shape::Other);
        };
        if is_attributed(self.unit, inner) {
            self.add(Shape::Attribute);
        }
        for &t in ast.types.params(&p) {
            self.closure_tags(t, depth);
        }
        self.result_tags(inner, p.ret(), depth);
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
        if marks::is_attributed(ast, ast.decls.get(f).ty().unwrap_or(p.ret())) {
            self.add(Shape::Attribute);
        }
        self.function_form(&p);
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
                && let Some(t) = self.result(f)
            {
                let tags = self.unnamed_type(t, depth);
                if self.is_unscoped(f) && tags.iter().any(|t| !self.tags.contains(t)) {
                    self.add(Shape::DeducedTag);
                } else if !tags.is_empty() {
                    self.add(Shape::PlaceholderTag);
                }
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
            unit: self.unit,
            ast: self.ast,
            shapes: Shapes::default(),
            tags: Vec::new(),
            nested: true,
        };
        inner.ty(q, depth);
        // Where g++ looks for a tag is proven for the forms it is proven to
        // name alike. How it counts closure types says nothing about a tag.
        let mut shapes = inner.shapes;
        if inner.tags.is_empty() {
            shapes.0 &= !Shapes::COUNTED.0;
        }
        self.shapes.0 |= shapes.0;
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
                        self.own_tags(t, Shape::ClassTemplateTag);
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
        let tags = self.tags.len();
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
        if self.tags.len() != tags {
            self.add(Shape::ValueTag);
        }
    }

    /// The address of `d` as an argument for a parameter of type `ty`.
    fn address(&self, settled: bool, d: DeclId, ty: QualType) -> Shape {
        let ast = self.ast;
        if is_scoped_c(ast, d) {
            return Shape::ScopedCValue;
        }
        if mangle::asm_label_bytes(ast, d).is_some() {
            return Shape::OtherValue;
        }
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
        self.qualifiers(q);
        match ast.types.canonical_view(q) {
            TypeView::Builtin(b) if plain_builtin(b) => self.add(Shape::Fundamental),
            TypeView::Pointer(t) => {
                self.add(Shape::Pointer);
                self.ty(t, depth);
            }
            TypeView::LValueRef(t) => {
                self.add(Shape::LValueRef);
                self.ty(t, depth);
            }
            TypeView::RValueRef(t) => {
                self.add(Shape::RValueRef);
                self.ty(t, depth);
            }
            TypeView::Record(d) | TypeView::Enum(d) => {
                let nested = std::mem::replace(&mut self.nested, true);
                self.entity(d, depth);
                self.nested = nested;
            }
            TypeView::CanonTemplateTypeParm { pack, .. } => {
                self.add(if pack { Shape::Expansion } else { Shape::TypeParam });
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
            TypeView::Function(p) => self.function_type(&p, depth),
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
                self.array_size(size);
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
            TypeView::Decltype { .. }
            | TypeView::DependentDecltype(_)
            | TypeView::Auto { concept: Some(_), .. } => {
                self.add(Shape::TableType);
                if self.names_scoped_value(q, depth) {
                    self.add(Shape::ScopedValue);
                }
            }
            _ => {
                self.add(Shape::Other);
                if self.names_scoped_value(q, depth) {
                    self.add(Shape::ScopedValue);
                }
            }
        }
    }

    fn function_type(&mut self, p: &FuncProto, depth: u32) {
        let ast = self.ast;
        self.add(Shape::FunctionType);
        if self.unit.marks.function_types || !marks::is_plain(p.info()) {
            self.add(Shape::Attribute);
        }
        self.function_form(p);
        match ast.types.exc_spec(p) {
            ExcSpec::None => {}
            ExcSpec::Nothrow => self.add(Shape::NothrowFunction),
            _ => self.add(Shape::Other),
        }
        for &t in ast.types.params(p) {
            self.ty(t, depth);
        }
        self.ty(p.ret(), depth);
    }

    /// The size of an array that depends on a parameter.
    fn array_size(&mut self, size: ExprOperand) {
        let size = match size {
            ExprOperand::Expr(e) => Some(e),
            ExprOperand::Profile(p) => self.ast.types.profile_expr(p),
        };
        match size {
            Some(e) => self.expression(e),
            None => self.add(Shape::Expression),
        }
    }

    /// The qualifiers of type `q`, and the attributes that are ones.
    fn qualifiers(&mut self, q: QualType) {
        let ast = self.ast;
        if self.unit.marks.types
            || ast.types.addr_space(q) != AddrSpace::DEFAULT
            || ast.types.is_dependent_addr_space(q)
        {
            self.add(Shape::Attribute);
        }
        let quals = ast.types.effective_quals(q);
        if quals.is_const() || quals.is_volatile() {
            self.add(Shape::Qualified);
        }
        if quals.contains(Quals::RESTRICT) {
            self.add(Shape::Restrict);
        }
    }

    /// What function type `p` has beside its parameters and result.
    fn function_form(&mut self, p: &FuncProto) {
        let info = p.info();
        if p.variadic() {
            self.add(Shape::Variadic);
        }
        if !info.this_quals().is_empty() {
            self.add(Shape::QualifiedFunction);
        }
        if info.this_quals().contains(Quals::RESTRICT) {
            self.add(Shape::Other);
        }
        if info.ref_qual() != RefQual::None {
            self.add(Shape::RefQualifiedFunction);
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
        if self.unit.marks.has_attribute(ast, t) {
            self.add(Shape::Attribute);
        }
        self.own_tags(t, Shape::ClassTemplateTag);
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

    /// Whether dependent type `q` is written with an alias template, or in a
    /// way that is not followed.
    fn names_alias(&self, q: QualType, depth: u32) -> bool {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return true };
        match ast.types.view(q.ty()) {
            TypeView::TemplateSpecialization { alias: true, .. } => true,
            TypeView::TemplateSpecialization { args, .. } => self.args_name_alias(args, depth),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.scope_names_alias(nns, depth) || self.args_name_alias(args, depth)
            }
            TypeView::DependentName { nns, .. } => self.scope_names_alias(nns, depth),
            TypeView::Function(p) => {
                self.names_alias(p.ret(), depth)
                    || ast.types.params(&p).iter().any(|&t| self.names_alias(t, depth))
            }
            TypeView::MemberPointer { pointee, class } => {
                self.names_alias(pointee, depth) || self.names_alias(QualType::unqual(class), depth)
            }
            TypeView::ConstantArray(a) => self.names_alias(a.elem, depth),
            v => match one_type(&v) {
                Some(t) => self.names_alias(t, depth),
                None => !is_leaf(&v),
            },
        }
    }

    fn scope_names_alias(&self, n: NnsId, depth: u32) -> bool {
        let Some(depth) = depth.checked_sub(1) else { return true };
        match self.ast.types.nns_view(n) {
            Nns::Type { ty, .. } => self.names_alias(ty, depth),
            Nns::Identifier { prefix, .. } => {
                prefix.is_some_and(|p| self.scope_names_alias(p, depth))
            }
            _ => false,
        }
    }

    fn args_name_alias(&self, list: ArgListId, depth: u32) -> bool {
        let Some(depth) = depth.checked_sub(1) else { return true };
        self.ast.types.args(list).iter().any(|a| match a.view() {
            ArgView::Type(t) => self.names_alias(t, depth),
            ArgView::Pack(l) => self.args_name_alias(l, depth),
            _ => false,
        })
    }

    /// Whether dependent type `q` is, or is made of, a member of an alias
    /// template specialization. As a template argument and through another
    /// alias g++ too writes what the alias stands for. A type that is not
    /// followed adds a shape.
    fn scoped_in_alias(&mut self, q: QualType, depth: u32) -> bool {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return true };
        match ast.types.view(q.ty()) {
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
            TypeView::TemplateSpecialization { .. } => false,
            TypeView::Decltype { .. } | TypeView::DependentDecltype(_) => {
                self.add(Shape::TableType);
                false
            }
            v => {
                if let Some(t) = one_type(&v) {
                    return self.scoped_in_alias(t, depth);
                }
                if !is_leaf(&v) {
                    self.add(Shape::Other);
                }
                false
            }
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

/// The one type `v` is written with, where there is no more to it.
fn one_type(v: &TypeView) -> Option<QualType> {
    match *v {
        TypeView::Elaborated { named: t, .. }
        | TypeView::Paren(t)
        | TypeView::Typedef { underlying: t, .. }
        | TypeView::Using { underlying: t, .. }
        | TypeView::PackExpansion { pattern: t, .. }
        | TypeView::Pointer(t)
        | TypeView::LValueRef(t)
        | TypeView::RValueRef(t)
        | TypeView::IncompleteArray(t)
        | TypeView::DependentSizedArray { elem: t, .. }
        | TypeView::Attributed { equivalent: t, .. }
        | TypeView::Decayed { original: t, .. } => Some(t),
        _ => None,
    }
}

/// Whether `v` has no type written in it that could be an alias.
fn is_leaf(v: &TypeView) -> bool {
    matches!(
        v,
        TypeView::Builtin(_)
            | TypeView::Record(_)
            | TypeView::Enum(_)
            | TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::SubstTemplateTypeParm { .. }
            | TypeView::InjectedClassName { .. }
            | TypeView::Auto { .. }
    )
}

/// The fundamental types the differential test proves both families write
/// alike. `__float128` is none: with `mode(TF)` g++ writes `DF128_` for it.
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
