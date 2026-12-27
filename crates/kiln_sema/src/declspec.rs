//! Declaration specifiers and declarators as the parser collects them
//! (clang's `DeclSpec`/`Declarator`, spec/sema.md §4).
//!
//! The parser records what was written; [`crate::Sema`] turns a
//! [`DeclSpec`] into a type ([dcl.type.simple]) and a [`Declarator`] into
//! a declaration.

use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::types::{ExcSpec, Quals, RefQual, TagKeyword, TypeAttrKind};
use kiln_ast::{AttrId, DeclId, ExprId, NnsId, QualType};
use kiln_diag::DiagId;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

/// A storage-class specifier ([dcl.stc]), or `typedef` (which clang
/// keeps in the same slot).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StorageSpec {
    /// `typedef`.
    Typedef,
    /// `static`.
    Static,
    /// `extern`.
    Extern,
    /// `register` (ill-formed in C++17).
    Register,
    /// `mutable`.
    Mutable,
    /// C `auto` (automatic storage duration; C89 3.5.1).
    Auto,
}

impl StorageSpec {
    /// The keyword.
    pub fn spelling(self) -> &'static str {
        match self {
            StorageSpec::Typedef => "typedef",
            StorageSpec::Static => "static",
            StorageSpec::Extern => "extern",
            StorageSpec::Register => "register",
            StorageSpec::Mutable => "mutable",
            StorageSpec::Auto => "auto",
        }
    }
}

/// `short`/`long`/`long long`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Width {
    /// None written.
    #[default]
    None,
    /// `short`.
    Short,
    /// `long`.
    Long,
    /// `long long`.
    LongLong,
}

/// `signed`/`unsigned`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Sign {
    /// None written.
    #[default]
    None,
    /// `signed`.
    Signed,
    /// `unsigned`.
    Unsigned,
}

/// The base type-specifier ([dcl.type.simple]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum TypeSpecKind {
    /// None written.
    #[default]
    None,
    /// `void`.
    Void,
    /// `bool`.
    Bool,
    /// `char`.
    Char,
    /// `wchar_t`.
    WChar,
    /// `char8_t`.
    Char8,
    /// `char16_t`.
    Char16,
    /// `char32_t`.
    Char32,
    /// `int`.
    Int,
    /// `__int128`.
    Int128,
    /// `_BitInt ( constant-expression )` (C23 bit-precise integer, a
    /// clang extension in C++; spec/types.md §21): the width is in
    /// [`DeclSpec::bit_int_width`].
    BitInt,
    /// `float`.
    Float,
    /// `double`.
    Double,
    /// `__float128`.
    Float128,
    /// `_Float16` (`std::float16_t`, an arithmetic type).
    Float16,
    /// `_Float32` (`std::float32_t`, P1467).
    Float32,
    /// `_Float64` (`std::float64_t`, P1467).
    Float64,
    /// `_Float128` (`std::float128_t`, P1467).
    StdFloat128,
    /// GCC's `_Float32x` (binary64; WP-380).
    Float32x,
    /// GCC's `_Float64x` (`long double`'s format; WP-380).
    Float64x,
    /// `__bf16` (`std::bfloat16_t`, P1467).
    BFloat16,
    /// `__fp16` (ARM half: arithmetic promotes it to `float`).
    Fp16,
    /// `_Decimal32` (C23 6.7.2; clang rejects the decimal floating
    /// types, "GNU decimal type extension not supported").
    Decimal32,
    /// `_Decimal64`.
    Decimal64,
    /// `_Decimal128`.
    Decimal128,
    /// `auto` (a placeholder deduced from the initializer, [dcl.spec.auto]).
    Auto,
    /// `decltype(auto)` ([dcl.type.auto.deduct]/5).
    DecltypeAuto,
    /// GNU `__auto_type` (a placeholder deduced as by `auto`, but never a
    /// deduced return type or an invented template parameter).
    GnuAutoType,
    /// A type-name, class/enum specifier or elaborated-type-specifier:
    /// the type is in [`DeclSpec::named`].
    Named,
}

impl TypeSpecKind {
    /// `auto`, `decltype(auto)` or GNU `__auto_type`.
    pub fn is_placeholder(self) -> bool {
        matches!(self, TypeSpecKind::Auto | TypeSpecKind::DecltypeAuto | TypeSpecKind::GnuAutoType)
    }

    /// The keyword (for "cannot combine" diagnostics).
    pub fn spelling(self) -> &'static str {
        match self {
            TypeSpecKind::None => "type name",
            // clang `DeclSpec::getSpecifierName(TST_typename)`.
            TypeSpecKind::Named => "type-name",
            TypeSpecKind::Void => "void",
            TypeSpecKind::Bool => "bool",
            TypeSpecKind::Char => "char",
            TypeSpecKind::WChar => "wchar_t",
            TypeSpecKind::Char8 => "char8_t",
            TypeSpecKind::Char16 => "char16_t",
            TypeSpecKind::Char32 => "char32_t",
            TypeSpecKind::Int => "int",
            TypeSpecKind::Int128 => "__int128",
            TypeSpecKind::BitInt => "_BitInt",
            TypeSpecKind::Float => "float",
            TypeSpecKind::Double => "double",
            TypeSpecKind::Float128 => "__float128",
            TypeSpecKind::Float16 => "_Float16",
            TypeSpecKind::Float32 => "_Float32",
            TypeSpecKind::Float64 => "_Float64",
            TypeSpecKind::StdFloat128 => "_Float128",
            TypeSpecKind::Float32x => "_Float32x",
            TypeSpecKind::Float64x => "_Float64x",
            TypeSpecKind::BFloat16 => "__bf16",
            TypeSpecKind::Fp16 => "__fp16",
            TypeSpecKind::Decimal32 => "_Decimal32",
            TypeSpecKind::Decimal64 => "_Decimal64",
            TypeSpecKind::Decimal128 => "_Decimal128",
            TypeSpecKind::Auto => "auto",
            TypeSpecKind::DecltypeAuto => "decltype(auto)",
            TypeSpecKind::GnuAutoType => "__auto_type",
        }
    }
}

/// A problem with a specifier sequence, for the parser to report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecError {
    /// The diagnostic.
    pub id: DiagId,
    /// Its arguments.
    pub args: Vec<String>,
}

impl SpecError {
    fn new(id: DiagId, args: &[&str]) -> Self {
        SpecError { id, args: args.iter().map(|s| (*s).to_owned()).collect() }
    }
}

/// A diagnostic clang issues when it processes an attribute, held back
/// to the end of its attribute-specifier-seq (WP-1854) or of its
/// decl-specifier-seq (WP-1882): "unknown attribute 'x' ignored", or an
/// argument count error (WP-1879). With where the attribute is and its
/// name as clang shows it (quoted).
#[derive(Clone, Debug)]
pub struct HeldAttrDiag {
    pub(crate) diag: kiln_diag::Diag,
    pub(crate) loc: Loc,
    pub(crate) shown: String,
}

/// The decl-specifier-seq of one declaration.
#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent facts of one decl-specifier-seq")]
pub struct DeclSpec {
    /// Set only by `kiln_parse` for a parsed decl-specifier-seq; `false` for
    /// every sema-synthesized `DeclSpec` (`Sema::assign_local_index`,
    /// spec/ast.md §4.2, WP-4833).
    pub from_parser: bool,
    /// Storage class (or `typedef`) and where it was written.
    pub storage: Option<(StorageSpec, Loc)>,
    /// `constexpr` written at.
    pub constexpr: Option<Loc>,
    /// `constinit` written at.
    pub constinit: Option<Loc>,
    /// `inline` written at.
    pub inline: Option<Loc>,
    /// `thread_local` (or `__thread` / `_Thread_local`) written at.
    pub thread_local: Option<Loc>,
    /// The thread storage kind `thread_local` stands for:
    /// [`TlsKind::Static`](kiln_ast::decl::TlsKind::Static) when spelled
    /// `__thread` or `_Thread_local` (clang `TSCS___thread` /
    /// `TSCS__Thread_local`: a constant initializer and a trivially
    /// destructible type), else `Dynamic` (unused while `thread_local`
    /// is `None`).
    pub thread_kind: kiln_ast::decl::TlsKind,
    /// `consteval` written at.
    pub consteval: Option<Loc>,
    /// `virtual` written at ([dcl.fct.spec]).
    pub virtual_: Option<Loc>,
    /// `explicit` or `explicit ( constant-expression )` written at
    /// ([dcl.fct.spec]/3); the operand is in `explicit_expr`.
    pub explicit: Option<Loc>,
    /// The operand of `explicit(bool)`, parsed in place.
    pub explicit_expr: Option<ExprId>,
    /// `friend` written at ([class.friend]).
    pub friend: Option<Loc>,
    /// The using-declaration selected when parsing a tagless friend type.
    pub friend_type_via: Option<DeclId>,
    /// Another decl-specifier came before `friend` (clang's
    /// `isFriendSpecifiedFirst` is false).
    pub friend_not_first: bool,
    /// C11 `_Noreturn` written at: a clang extension in C++, the
    /// `[[noreturn]]` of a function ([dcl.attr.noreturn]).
    pub noreturn: Option<Loc>,
    /// cv-qualifiers.
    pub cv: Quals,
    /// Where `const`, `volatile` and `restrict` were first written (in
    /// that order; [`DeclSpec::add_cv`]).
    pub cv_locs: [Option<Loc>; 3],
    /// The C11 `_Atomic` type qualifier (no parenthesis; a clang
    /// extension in C++) written at.
    pub atomic_qual: Option<Loc>,
    /// The clang nullability qualifiers (`_Nonnull`, ...) written among
    /// the decl-specifiers, in order (spec/sema.md §4.1.1).
    pub nullability: Vec<NullSpec>,
    /// The GNU `_Complex` specifier written at (or `_Imaginary`, when
    /// `imaginary` is set: clang's one `TypeSpecComplex` slot).
    pub complex: Option<Loc>,
    /// The `complex` slot holds C99 `_Imaginary` (clang `TSC_imaginary`).
    pub imaginary: bool,
    /// Where the base type-specifier (`ds.base`) was written (clang's
    /// `TSTLoc`).
    pub base_loc: Option<Loc>,
    /// `short`/`long`.
    pub width: Width,
    /// Where the first `short`/`long` was written (clang's
    /// `getTypeSpecWidthLoc`).
    pub width_loc: Option<Loc>,
    /// `signed`/`unsigned`.
    pub sign: Sign,
    /// The base type.
    pub base: TypeSpecKind,
    /// Where the first type-specifier was written.
    pub type_loc: Option<Loc>,
    /// The type of a [`TypeSpecKind::Named`] specifier.
    pub named: Option<QualType>,
    /// Written references from the base type specifier of a file-scope
    /// or member declaration.
    pub type_specifier_refs: std::ops::Range<usize>,
    /// The head written row and token location recorded when the type-specifier
    /// parser parsed this decl-specifier's type specifier (spec/ast.md
    /// §18.14.12). Carried on `DeclSpec` rather than ambient state.
    pub type_head: Option<crate::performer::TypeHead>,
    /// Written references recorded inside a conditional `explicit(...)`
    /// specifier when substitution keys are enabled (WP-4742).
    pub explicit_refs: Option<(u32, u32)>,
    /// The name of a dependent elaborated-type-specifier (`Member` in
    /// `class A<T>::Member`): where a [temp.friend]/5 friend is reported.
    pub dependent_tag_name: Option<Loc>,
    /// The written type name to attach to a type-only Friend declaration.
    pub friend_written_ref: Option<kiln_ast::written_refs::WrittenRefId>,
    /// The width operand of a [`TypeSpecKind::BitInt`] specifier and the
    /// `_BitInt` keyword's location.
    pub bit_int_width: Option<(ExprId, Loc)>,
    /// The class or enumeration declared or defined by this
    /// decl-specifier-seq (`struct S { }`, `enum E : int;`).
    pub tag: Option<DeclId>,
    /// The nested-name-specifier written on that tag's class-head or
    /// elaborated-type-specifier (`struct m::X<int>`), if any (WP-3690).
    pub tag_qual_nns: Option<NnsId>,
    /// Whether `tag` is a declaration of its own (`struct S;`,
    /// `struct S { }`) rather than a reference (`struct S *p;`).
    pub tag_declares: bool,
    /// The owner of the tag extent this declaration completes (spec/ast.md
    /// §19). A rejected explicit instantiation can name a specialization
    /// without declaring a tag.
    pub tag_extent: Option<DeclId>,
    /// Where this decl-specifier-seq appears, for the checks on a class
    /// or enumeration it defines ([`TagSite`]).
    pub tag_site: TagSite,
    /// `tag` is a definition that no "cannot be defined in" error
    /// invalidated when it was declared (clang's `hasTagDefinition` on a
    /// valid tag): a function declarator then defines it in its result
    /// type ([dcl.fct]/17).
    pub tag_defined: bool,
    /// A "cannot be defined in" error was reported for `tag`: a type-id
    /// of this decl-specifier-seq is the error type (clang marks the
    /// declarator invalid).
    pub tag_rejected: bool,
    /// The keyword of an elaborated or class specifier.
    pub keyword: TagKeyword,
    /// The end of `enum class` / `enum struct` (the scoped keyword's
    /// end): clang 22's insertion point for misplaced attributes.
    pub scoped_key_end: Option<Loc>,
    /// Attributes appertaining to the declared entities.
    pub attrs: Vec<AttrId>,
    /// The diagnostics of its GNU attributes clang issues only when it
    /// processes them ([`HeldAttrDiag`]), held to the end of the
    /// decl-specifier-seq: a declaration of a class or enumeration alone
    /// does not process them, and reports each as it does the others
    /// (`attribute 'x' is ignored, place it after "struct"`, WP-1882;
    /// [`Sema::release_held_attr_diags`]).
    pub held_attr_diags: Vec<HeldAttrDiag>,
    /// Where a leading C++11 attribute-specifier-seq (`[[...]]`,
    /// `alignas`) starts, when one was written ([dcl.pre]/5).
    pub lead_cxx11: Option<Loc>,
    /// Where the declaration starts.
    pub loc: Loc,
    /// First token after the decl-specifier-seq (invalid if unset; WP-4477).
    pub after: Loc,
    /// An error was already reported.
    pub invalid: bool,
    /// The type specifier named no type and was reported ("unknown type
    /// name", "no type named"): the type recovered to `int` (clang's
    /// `TST_error`), and declarators after the first are parsed but not
    /// declared (clang's `ParseDeclGroup`, WP-318).
    pub type_error: bool,
    /// The type-constraint `C<args>` of a placeholder `C auto`
    /// ([dcl.spec.auto.general]/1).
    pub auto_constraint: Option<(DeclId, Vec<kiln_ast::types::TemplateArg>)>,
    /// Where that type-constraint's concept name starts.
    pub constraint_loc: Loc,
    /// The written references of that type-constraint, `[lo, hi)`
    /// (substitution keys on only; spec/ast.md §18.14, WP-5645).
    pub constraint_refs: Option<(u32, u32)>,
    /// Where each of that type-constraint's written arguments is (empty
    /// when unknown): a list error found at a variable's deduction points
    /// at its argument, as clang's does at the definition (WP-1629).
    pub constraint_arg_locs: Vec<Loc>,
    /// Range `[from, to)` of attribute specifiers parsed inside this
    /// decl-specifier-seq (`ClauseExtents::attr_mark`, WP-3703).
    pub attr_mark: (u32, u32),
    /// An attribute specifier was parsed, including ignored attributes.
    pub had_attr_syntax: bool,
    /// An attribute other than `visibility` or `format` was parsed, including
    /// dropped or ignored attributes.
    pub had_other_attr_syntax: bool,
}

impl DeclSpec {
    /// An empty specifier sequence starting at `loc`.
    pub fn new(loc: Loc) -> Self {
        DeclSpec { loc, ..DeclSpec::default() }
    }

    /// True if any type-specifier was written.
    pub fn has_type_specifier(&self) -> bool {
        self.base != TypeSpecKind::None
            || self.width != Width::None
            || self.sign != Sign::None
            || self.complex.is_some()
    }

    /// True if anything at all was written.
    pub fn is_empty(&self) -> bool {
        !self.has_type_specifier()
            && self.storage.is_none()
            && self.constexpr.is_none()
            && self.constinit.is_none()
            && self.inline.is_none()
            && self.thread_local.is_none()
            && self.cv.is_empty()
            && self.atomic_qual.is_none()
            && self.nullability.is_empty()
            && self.consteval.is_none()
            && self.virtual_.is_none()
            && self.explicit.is_none()
            && self.friend.is_none()
            && self.noreturn.is_none()
    }

    /// True if this is a `typedef` declaration.
    pub fn is_typedef(&self) -> bool {
        matches!(self.storage, Some((StorageSpec::Typedef, _)))
    }

    /// Records a storage-class specifier.
    ///
    /// # Errors
    /// A duplicate or conflicting storage class.
    pub fn set_storage(&mut self, s: StorageSpec, loc: Loc) -> Result<(), SpecError> {
        match self.storage {
            Some((old, _)) if old == s => {
                Err(SpecError::new(DiagId::parse_duplicate_decl_spec, &[s.spelling()]))
            }
            Some((old, _)) => {
                Err(SpecError::new(DiagId::parse_invalid_decl_spec_combination, &[old.spelling()]))
            }
            None => {
                self.storage = Some((s, loc));
                Ok(())
            }
        }
    }

    /// Records a cv-qualifier written at `loc` (duplicates are an
    /// extension warning).
    ///
    /// # Errors
    /// A duplicate qualifier.
    pub fn add_cv(&mut self, q: Quals, spelling: &str, loc: Loc) -> Result<(), SpecError> {
        let dup = self.cv.contains(q);
        self.cv |= q;
        let slot = [Quals::CONST, Quals::VOLATILE, Quals::RESTRICT].iter().position(|&k| k == q);
        if let Some(i) = slot {
            self.cv_locs[i].get_or_insert(loc);
        }
        if dup {
            Err(SpecError::new(DiagId::parse_duplicate_decl_spec, &[spelling]))
        } else {
            Ok(())
        }
    }

    /// Records the GNU `_Complex` specifier.
    ///
    /// # Errors
    /// `_Complex _Complex`.
    pub fn set_complex(&mut self, loc: Loc) -> Result<(), SpecError> {
        self.set_complex_slot(false, loc)
    }

    /// Records C99 `_Imaginary` (clang `SetTypeSpecComplex(TSC_imaginary)`).
    ///
    /// # Errors
    /// A second `_Imaginary` or `_Complex`.
    pub fn set_imaginary(&mut self, loc: Loc) -> Result<(), SpecError> {
        self.set_complex_slot(true, loc)
    }

    /// clang's `TypeSpecComplex` slot, named `complex` / `imaginary` in
    /// its diagnostics (`DeclSpec::getSpecifierName(TSC)`); the first
    /// specifier written stays.
    fn set_complex_slot(&mut self, imaginary: bool, loc: Loc) -> Result<(), SpecError> {
        self.note_type(loc);
        if self.complex.is_some() {
            let prev = if self.imaginary { "imaginary" } else { "complex" };
            let id = if self.imaginary == imaginary {
                DiagId::parse_duplicate_decl_spec
            } else {
                DiagId::parse_invalid_decl_spec_combination
            };
            return Err(SpecError::new(id, &[prev]));
        }
        self.complex = Some(loc);
        self.imaginary = imaginary;
        Ok(())
    }

    fn note_type(&mut self, loc: Loc) {
        if self.type_loc.is_none() {
            self.type_loc = Some(loc);
        }
    }

    /// Records `short`/`long`.
    ///
    /// # Errors
    /// `long long long`, `short long`, ...
    pub fn set_width(&mut self, w: Width, loc: Loc) -> Result<(), SpecError> {
        self.note_type(loc);
        if self.type_error && self.base != TypeSpecKind::None {
            return Ok(()); // after an unknown type name, as `set_base`
        }
        let new = match (self.width, w) {
            (Width::None, w) => {
                self.width_loc = Some(loc);
                w
            }
            (Width::Long, Width::Long) => Width::LongLong,
            (Width::LongLong, Width::Long) => {
                return Err(SpecError::new(DiagId::parse_long_long_long, &[]));
            }
            (Width::Short, Width::Short) => {
                return Err(SpecError::new(DiagId::parse_duplicate_decl_spec, &["short"]));
            }
            (old, _w) => {
                let sp = |w: Width| match w {
                    Width::Short => "short",
                    Width::LongLong => "long long",
                    _ => "long",
                };
                return Err(SpecError::new(
                    DiagId::parse_invalid_decl_spec_combination,
                    &[sp(old)],
                ));
            }
        };
        self.width = new;
        self.check_base_width(false)
    }

    /// Records `signed`/`unsigned`.
    ///
    /// # Errors
    /// A duplicate or conflicting sign.
    pub fn set_sign(&mut self, s: Sign, loc: Loc) -> Result<(), SpecError> {
        self.note_type(loc);
        if self.type_error && self.base != TypeSpecKind::None {
            return Ok(()); // after an unknown type name, as `set_base`
        }
        let sp = |s: Sign| if s == Sign::Signed { "signed" } else { "unsigned" };
        match self.sign {
            Sign::None => {}
            old if old == s => {
                return Err(SpecError::new(DiagId::parse_duplicate_decl_spec, &[sp(s)]));
            }
            old => {
                return Err(SpecError::new(
                    DiagId::parse_invalid_decl_spec_combination,
                    &[sp(old)],
                ));
            }
        }
        self.sign = s;
        self.check_base_sign(false)
    }

    /// Records the base type.
    ///
    /// # Errors
    /// Two base types.
    pub fn set_base(
        &mut self,
        b: TypeSpecKind,
        named: Option<QualType>,
        loc: Loc,
    ) -> Result<(), SpecError> {
        self.note_type(loc);
        if self.type_error && self.base != TypeSpecKind::None {
            // clang's `SetTypeSpecType` after `TST_error`: a later type
            // specifier is dropped silently (`restrict int f();`).
            return Ok(());
        }
        if self.base != TypeSpecKind::None {
            return Err(SpecError::new(
                DiagId::parse_invalid_decl_spec_combination,
                &[self.base.spelling()],
            ));
        }
        self.base = b;
        self.base_loc = Some(loc);
        self.named = named;
        self.check_base_width(true)?;
        self.check_base_sign(true)
    }

    fn check_base_width(&self, new_is_base: bool) -> Result<(), SpecError> {
        let ok = matches!(
            (self.width, self.base),
            (Width::None, _)
                | (_, TypeSpecKind::None)
                | (Width::Short | Width::LongLong | Width::Long, TypeSpecKind::Int)
                | (Width::Long, TypeSpecKind::Double)
        );
        if ok {
            return Ok(());
        }
        let w = match self.width {
            Width::Short => "short",
            Width::LongLong => "long long",
            _ => "long",
        };
        let prev = if new_is_base { w } else { self.base.spelling() };
        Err(SpecError::new(DiagId::parse_invalid_decl_spec_combination, &[prev]))
    }

    fn check_base_sign(&self, new_is_base: bool) -> Result<(), SpecError> {
        let ok = matches!(
            self.base,
            TypeSpecKind::None
                | TypeSpecKind::Char
                | TypeSpecKind::Int
                | TypeSpecKind::Int128
                | TypeSpecKind::BitInt
        ) || self.sign == Sign::None;
        if ok {
            return Ok(());
        }
        let s = if self.sign == Sign::Signed { "signed" } else { "unsigned" };
        let prev = if new_is_base { s } else { self.base.spelling() };
        Err(SpecError::new(DiagId::parse_invalid_decl_spec_combination, &[prev]))
    }
}

/// Where a decl-specifier-seq appears, for the rules on the class or
/// enumeration definitions it may contain ([dcl.type.general]/3,
/// [dcl.fct]/17, [stmt.pre]/5, [temp.alias]/2; clang's `ActOnTag` and
/// `GetDeclSpecTypeForDeclarator` "cannot be defined in" checks; spec/sema.md
/// §4.4.1). The parser sets it for the next decl-specifier-seq only.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TagSite {
    /// As the [`DeclaratorContext`] says: allowed at namespace, class and
    /// block scope and in a for-init-statement; a parameter type, a
    /// condition; a type-id of [`DeclaratorContext::TypeName`] is a
    /// [`TagSite::TypeSpecifier`].
    #[default]
    Context,
    /// A type-specifier-seq rejected when the tag is declared (clang's
    /// `DSC_type_specifier` and template parameters): `typeid`, named
    /// casts, a conversion-type-id, a non-type template parameter, a
    /// template parameter default, a dynamic exception specification.
    TypeSpecifier,
    /// A type-id whose declarator rejects it ("type specifier" with the
    /// tag's type): `sizeof`, `alignof`, a C-style cast, a parenthesized
    /// new type-id, an exception-declaration.
    TypeId,
    /// The grammar admits no definition: a new-type-id, a trailing return
    /// type, a type-id template argument (the tag is a reference and the
    /// `{` is left to the caller).
    NoDefinition,
    /// The type-id of an alias-declaration (allowed).
    Alias,
    /// The type-id of an alias template.
    AliasTemplate,
}

/// Where a declarator appears ([dcl.decl], clang's `DeclaratorContext`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DeclaratorContext {
    /// Namespace scope.
    File,
    /// A member-declaration.
    Member,
    /// Block scope.
    Block,
    /// A parameter-declaration.
    Prototype,
    /// A type-id (casts, `sizeof(T)`, alias-declarations).
    TypeName,
    /// The condition of `if`/`while`/`switch`/`for`.
    Condition,
    /// The init-statement of a `for`.
    ForInit,
}

/// A parameter of a function declarator.
#[derive(Clone, Debug)]
pub struct ParamInfo {
    /// The name, when written.
    pub name: Option<(Symbol, Loc)>,
    /// The type after [dcl.fct]/5 adjustment (arrays and functions
    /// become pointers).
    pub ty: QualType,
    /// The type as declared, when [dcl.fct]/5 adjusted it: what a template
    /// substitution substitutes into ([temp.deduct.general]/11.1: `T[3]`
    /// with `T = void` fails although `void*` would not).
    pub original_ty: Option<QualType>,
    /// Where the parameter-declaration starts (unnamed parameters).
    pub loc: Loc,
    /// Attributes.
    pub attrs: Vec<AttrId>,
    /// An error was reported in the parameter.
    pub invalid: bool,
    /// The default argument, set by the parser after
    /// [`crate::Sema::act_on_param_declarator`] returns (a default parsed
    /// in place is already converted to the parameter's type by
    /// [`crate::Sema::act_on_param_default_init`]).
    pub default_arg: DefaultArg,
    /// The `=` of a default argument written in place (invalid when
    /// none is, or for a delayed one: [`DefaultArg::Unparsed`] holds it).
    pub default_loc: Loc,
    /// Where the parameter-declaration starts and ends (just past its
    /// last token, default argument included; the `-Wvexing-parse`
    /// fix-its, [dcl.ambig.res]).
    pub range: (Loc, Loc),
    /// Where the first type-specifier was written (`T` of `const T x`).
    pub type_loc: Loc,
    /// First token after the parameter's declarator, before any default
    /// argument `=` (invalid if unset; WP-4477).
    pub type_after: Loc,
    /// The outermost `&`/`&&` of the declarator when the declared type
    /// is a reference (invalid otherwise; [`crate::Sema::ref_locs`]).
    pub ref_loc: Loc,
    /// The innermost `*`/`[` of the declarator when it applies to the
    /// decl-specifiers (invalid otherwise; [`crate::Sema::inner_chunk_locs`]).
    pub chunk_loc: Loc,
    /// The parameter declaration created at its point of declaration
    /// ([basic.scope.pdecl]/1) by [`crate::Sema::act_on_prototype_param`],
    /// so that it is in scope in the rest of the declarator
    /// ([basic.scope.param]); the function adopts it.
    pub decl: Option<DeclId>,
    /// `this` before the parameter-declaration: an explicit object
    /// parameter ([dcl.fct]/6, P0847).
    pub explicit_object: Option<Loc>,
    /// C: `static` in the outermost `[ ]` (`int a[static 4]`;
    /// [`kiln_ast::decl::ParamData::STATIC_ARRAY`]).
    pub array_static: bool,
}

/// The default argument of a [`ParamInfo`] ([dcl.fct.default]).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DefaultArg {
    /// None written.
    #[default]
    None,
    /// `= e`, parsed in place and converted to the parameter's type
    /// ([`crate::Sema::act_on_param_default_init`]).
    Parsed(ExprId),
    /// `=` at the first location, the argument starting at the second,
    /// in a member function declared in a class being defined: the
    /// tokens are saved and replayed in the complete-class context
    /// (spec/sema-class.md §2.7); the parameter gets
    /// `ParamData::DEFAULT_ARG_PENDING`.
    Unparsed(Loc, Loc),
}

/// A clang nullability qualifier as written (`_Nonnull`, `_Nullable`,
/// `_Null_unspecified`, `_Nullable_result`; spec/sema.md §4.1.1).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NullSpec {
    /// Which one (a nullability [`TypeAttrKind`]).
    pub kind: TypeAttrKind,
    /// The keyword.
    pub loc: Loc,
}

/// One declarator operator ([dcl.meaning]), clang's `DeclaratorChunk`.
#[derive(Clone, Debug)]
pub enum Chunk {
    /// `* cv`.
    Pointer {
        /// The cv-qualifiers after the `*`.
        quals: Quals,
        /// The `*`.
        loc: Loc,
        /// The address-space attribute after the `*`, which qualifies
        /// this pointer (`int *__attribute__((address_space(1))) *p`).
        space: Option<AttrId>,
    },
    /// `nested-name-specifier * cv` ([dcl.mptr]): a pointer to a member
    /// of the class the qualifier names (checked by
    /// [`Sema::type_for_declarator`](crate::Sema::type_for_declarator)).
    MemberPointer {
        /// The nested-name-specifier as the parser resolved it; `None`
        /// after an error in it was reported (the declarator's type is
        /// then the error type).
        qual: Option<crate::using::Qualifier>,
        /// The start of the qualifier's last component.
        class_loc: Loc,
        /// The written qualifier's last component, if references are recorded.
        class_ref: Option<kiln_ast::written_refs::WrittenRefId>,
        /// The cv-qualifiers after the `*`.
        quals: Quals,
        /// Where the nested-name-specifier starts.
        loc: Loc,
        /// The `*` (where an instantiation's diagnostics point, clang's
        /// `MemberPointerTypeLoc::getStarLoc`).
        star: Loc,
    },
    /// `&`.
    LRef {
        /// The `&`.
        loc: Loc,
    },
    /// `&&`.
    RRef {
        /// The `&&`.
        loc: Loc,
    },
    /// `[ size ]`.
    Array {
        /// The bound, when written.
        size: Option<ExprId>,
        /// The `[`.
        loc: Loc,
    },
    /// `( params )`.
    Function {
        /// The parameters (`(void)` is none).
        params: Vec<ParamInfo>,
        /// `...` written.
        variadic: bool,
        /// The `(`.
        loc: Loc,
        /// The `)`.
        rparen: Loc,
        /// The exception specification ([except.spec]) as written, from
        /// [`Sema::act_on_noexcept_spec`](crate::Sema::act_on_noexcept_spec)
        /// and friends; `ExcSpec::None` when absent.
        exc: ExcSpec,
        /// cv-qualifier-seq after the parameter list ([dcl.fct]/1).
        quals: Quals,
        /// ref-qualifier after the parameter list.
        ref_qual: RefQual,
        /// The trailing return type ([dcl.fct]/2) and its `->`.
        trailing: Option<(QualType, Loc)>,
        /// The parentheses could also have been a direct initializer:
        /// the parameter clause was ambiguous and resolved as a
        /// declaration ([dcl.ambig.res]/1, clang's
        /// `hasAmbiguousFunctionDeclarator`; `-Wvexing-parse`).
        ambiguous: bool,
        /// C before C23: `()` or a K&R identifier list, a function
        /// declarator without a prototype (C17 6.7.6.3p14).
        no_proto: bool,
    },
}

/// The written-reference run of a class partial specialization's template
/// arguments in a nested-name-specifier (spec/ast.md §18.19).
#[derive(Clone, Copy, Debug)]
pub struct PartialArgsRefs {
    /// The partial specialization they name.
    pub partial: DeclId,
    /// The first entry.
    pub lo: u32,
    /// The end of the run.
    pub hi: u32,
}

/// A declarator: a name plus the operators applied to it.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent parser facts")]
pub struct Declarator {
    /// Where it appears.
    pub ctx: DeclaratorContext,
    /// The declarator-id, when there is one.
    pub name: Option<(Symbol, Loc)>,
    /// The context named by a nested-name-specifier on the declarator-id
    /// (`int N::x = 1;`).
    pub qualifier: Option<DeclId>,
    /// That nested-name-specifier as written (`A<T>::` of a
    /// [temp.friend]/5 friend `template<class T> friend void A<T>::f();`).
    pub qualifier_nns: Option<NnsId>,
    /// In a specialization of a class template, a friend whose pattern
    /// names a member of a class that depends on a template parameter
    /// (`friend int O<T>::I::m(T);`).
    pub dependent_friend_class: bool,
    /// The class partial specializations that it names (§18.19). Recorded
    /// with keys on.
    pub partial_args_refs: Vec<PartialArgsRefs>,
    /// That nested-name-specifier begins with the global `::`
    /// (`A (::N::x);`): clang's walk of its prefixes for a `Global`
    /// specifier.
    pub global_qualifier: bool,
    /// The template-id after the qualifier is introduced by `template`
    /// (`friend void Bq<8>::template t<1>();`, [temp.names]/4).
    pub template_kw: bool,
    /// Span of the `template` keyword when [`Self::template_kw`] is set.
    pub template_kw_span: Option<Span>,
    /// The operators, innermost (closest to the name) first; the type is
    /// built from the last.
    pub chunks: Vec<Chunk>,
    /// The written-reference ranges of declarator chunks in a leading
    /// return type, apart from its base type specifier.
    pub returned_type_refs: Vec<std::ops::Range<usize>>,
    /// The written-reference ranges of type-bearing chunks (member pointers,
    /// array bounds, nested function parameter lists) on a non-function
    /// declarator, recorded with keys on for `RegionPart::DeclType` (§18.19).
    pub declarator_type_refs: Vec<std::ops::Range<usize>>,
    /// The width of a bit-field member.
    pub bit_width: Option<ExprId>,
    /// Attributes appertaining to the declarator.
    pub attrs: Vec<AttrId>,
    /// Where the declarator starts.
    pub loc: Loc,
    /// First token after the declarator, before any initializer, default
    /// argument, or bit-field width (invalid if unset; WP-4477).
    pub after: Loc,
    /// The declarator-id's unqualified-id as written, `[first token,
    /// end of last token)` (`f`, `operator+`, `~T`, `S<int>`), and where
    /// its nested-name-specifier starts (invalid when unqualified): the
    /// declaration-extent table's name range (spec/ast.md §19). Set by
    /// the parser; invalid until then.
    pub id_span: Span,
    /// `id_span` as its written-reference entry records it, measured when
    /// the parser finished the declarator-id (spec/ast.md §18.2.1,
    /// WP-4973): the entry is made only with the declaration, after the
    /// parameters, trailing parts and body, when the parser's recent-token
    /// window no longer holds a long name. `None` when not recording.
    pub id_written: Option<crate::MeasuredName>,
    /// See `id_span`.
    pub id_qual: Loc,
    /// The name of the last component of the declarator-id's
    /// nested-name-specifier (`C` of `A<int>::C<U>::C`), invalid when
    /// unqualified: where clang 19 reports an incomplete class named
    /// there.
    pub qual_last: Loc,
    /// The written-reference link of the declarator-id's
    /// nested-name-specifier (its last component's entry; spec/ast.md
    /// §18.4): `NONE` when unqualified or not recording.
    pub id_link: kiln_ast::written_refs::RefQualifier,
    /// The class name after a destructor declarator-id's `~` (invalid
    /// otherwise; set by the parser).
    pub dtor_name: Loc,
    /// The parser recorded the declarator-id's written-reference entry
    /// already (a template-id's template name).
    pub id_recorded: bool,
    /// That entry (spec/ast.md §18.4): patched once the declaration says
    /// which template it names.
    pub id_ref: Option<kiln_ast::written_refs::WrittenRefId>,
    /// Token start location of `id_ref` (read from the token stream, never
    /// from the written-reference row).
    pub id_ref_loc: Loc,
    /// The start of its last token, counting a trailing requires-clause,
    /// an asm label, GNU attributes and the last virt-specifier but not
    /// trailing C++11 attributes (clang's `getEndLoc`); invalid unless
    /// the parser set it (member declarators only, for now). In a
    /// new-type-id: the end of the allocated element type (the token
    /// before the first `[`, or the last `]` of a later bound).
    pub end: Loc,
    /// An error was already reported.
    pub invalid: bool,
    /// A parameter needed the missing-`typename` recovery
    /// ([temp.res.general]/4): the function is declared, but a later
    /// qualified (out-of-line) declaration does not match it (clang marks
    /// it invalid). Set by the parser.
    pub missing_typename: bool,
    /// The initializer syntax that follows (the parser peeks at `=`, `(`
    /// or `{` before the declaration is created; [dcl.init]/1).
    pub init_style: Option<kiln_ast::decl::InitStyle>,
    /// A function declarator followed by `= default` (the parser peeks
    /// before the declaration is created): its consteval-only check
    /// waits for the defaulting (an immediate-escalating function).
    pub defaulted: bool,
    /// The declarator may be followed by a direct initializer `( ... )`
    /// (clang's `mayBeFollowedByCXXDirectInit`, less the grouping-paren
    /// and name checks): a variable declaration that is not a `typedef`
    /// or a block-scope `extern`. Set by the parser.
    pub direct_init: bool,
    /// Grouping parentheses were parsed (`int (x)`).
    pub grouping: bool,
    /// The GNU asm label (`asm("name")` after the declarator, [dcl.asm]
    /// extension): an ordinary, non-empty `StringLiteral` expression and
    /// the extent of its tokens.
    pub asm_label: Option<(ExprId, Span)>,
    /// A constructor, destructor, conversion-function or operator-function
    /// declarator-id and where it was written (`name` is `None` then).
    pub special: Option<(SpecialName, Loc)>,
    /// Where a conversion-function-id's type-specifier was written
    /// (`operator const auto *`: the `auto`), else invalid.
    pub conv_type_loc: Loc,
    /// The virt-specifier `override` ([class.virtual]/1).
    pub virt_override: Option<Loc>,
    /// The virt-specifier `final`.
    pub virt_final: Option<Loc>,
    /// The pure-specifier `= 0` ([class.abstract]/2): where the `0` is.
    pub pure: Option<Loc>,
    /// The function's own `noexcept ( constant-expression )`, saved for
    /// replay in a complete-class context ([class.mem]/7; spec/parse.md
    /// §2.4): where `noexcept` is. The `Chunk::Function`'s `exc` is
    /// `ExcSpec::None` meanwhile; sema makes it `ExcSpec::Deferred(f)`.
    pub late_noexcept: Option<Loc>,
    /// The first `this`, written (`false`) or implicit (`true`), in the
    /// trailing return type ([expr.prim.this]/3: an error when the
    /// function is static; [`Sema::check_this_in_static_declarator`]).
    pub this_use: Option<(Loc, bool)>,
    /// `this` before a parameter-declaration (an explicit object
    /// parameter, P0847 [dcl.fct]/6).
    pub explicit_object: Option<Loc>,
    /// C before C23: the `...` of each function declarator here that
    /// names no parameter before it (`void f(...)`), set by the parser
    /// for a declaration; [`crate::Sema::act_on_declarator`] reports them
    /// unless the declaration is `overloadable` (clang
    /// `GetFullTypeForDeclarator`, `err_ellipsis_first_param`; WP-1331).
    pub c_ellipsis_first: Vec<Loc>,
    /// Where the innermost function declarator's `const`, `volatile`,
    /// ref-qualifier and `__restrict` are ("explicit object member
    /// function cannot have '...' qualifier" points at the first and
    /// quotes them in order).
    pub fn_qual_locs: [Option<Loc>; 4],
    /// The first nullability keyword after the innermost function
    /// declarator's parameter list (`void f() _Nonnull`): parsed and
    /// dropped, it is a qualifier only to the "cannot have '' qualifier"
    /// checks (spec/sema.md §4.1.1).
    pub fn_nullability: Option<Loc>,
    /// The nullability qualifiers after a ptr-operator, with the index
    /// in `chunks` of the pointer, member-pointer or reference chunk
    /// they follow, in order (spec/sema.md §4.1.1).
    pub nullability: Vec<(usize, NullSpec)>,
    /// The declarator-id is an operator-function-id (`operator new`):
    /// `name` then holds the `operator` keyword and its location.
    pub op_name: Option<OverloadedOperator>,
    /// The declarator-id is a literal-operator-id (`operator""_x`,
    /// [over.literal]/1): its ud-suffix; `name` then holds the
    /// `operator` keyword and its location.
    pub lit_suffix: Option<Symbol>,
    /// `...` before the declarator-id: a function or template parameter
    /// pack ([dcl.fct]/16, [temp.variadic]/3).
    pub ellipsis: Option<Loc>,
    /// Where an abstract declarator's name would go: the token at its
    /// innermost position (clang `ParseDirectDeclarator`'s
    /// `SetIdentifier(nullptr, Tok.getLocation())`).
    pub abstract_at: Option<Loc>,
    /// The trailing requires-clause of a function declarator
    /// ([dcl.decl.general]/4, [temp.pre]/9).
    pub trailing_requires: Option<ExprId>,
    /// The written references recorded while parsing the trailing requires-clause.
    pub trailing_requires_refs: Option<(u32, u32)>,
    /// Written reference spans `(param_index, lo, hi)` for each parameter's
    /// declared type (excluding default arguments) when substitution keys are
    /// enabled (WP-4742).
    pub param_type_refs: Vec<(u16, u32, u32)>,
    /// Whether the function parameter list exceeded `u16::MAX` parameters so
    /// `param_type_refs` is incomplete and the region must be withheld
    /// (WP-4742).
    pub param_type_refs_overflow: bool,
    /// Written reference span `(lo, hi)` of an immediate exception
    /// specification (`noexcept(...)` / `throw(...)`) when substitution keys
    /// are enabled (WP-4742).
    pub noexcept_refs: Option<(u32, u32)>,
    /// The immediate exception specification read a missed class
    /// (spec/ast.md §18.14.11, WP-5078): the declared function records it
    /// ([`crate::Sema::note_exc_spec_read_miss`]).
    pub noexcept_read_missed: bool,
    /// Written reference span `(lo, hi)` of a trailing return type when
    /// substitution keys are enabled (WP-4742).
    pub trailing_return_refs: Option<(u32, u32)>,
    /// Written reference span `(lo, hi)` of a conversion-type-id
    /// (`operator T`) when substitution keys are enabled (WP-4742).
    pub conversion_type_refs: Option<(u32, u32)>,
    /// Location of the `<` of a specialization template-id declarator-id
    /// (`f<int>`, `v<int>`), for `ClauseExtents` (WP-3703).
    pub spec_langle: Loc,
    /// Range `[from, to)` of attribute specifiers parsed inside this
    /// declarator (`ClauseExtents::attr_mark`, WP-3703).
    pub attr_mark: (u32, u32),
    /// Attribute syntax on this declarator, including its parameters.
    pub had_attr_syntax: bool,
    /// An attribute other than `visibility` or `format` on this declarator,
    /// including dropped, ignored, or parameter attributes.
    pub had_other_attr_syntax: bool,
    /// The declarator was diagnosed and declares nothing (a function
    /// template partial specialization, or a specialization form that is
    /// WP-070a's; [`Sema::act_on_specialization_declarator_id`]).
    ///
    /// [`Sema::act_on_specialization_declarator_id`]: crate::Sema::act_on_specialization_declarator_id
    pub dropped: bool,
    /// The declarator-id is a template-id naming a variable template
    /// after a template head or `template<>`: a partial or explicit
    /// specialization ([temp.spec.partial], [temp.expl.spec];
    /// [`Sema::act_on_specialization_declarator_id`]).
    ///
    /// [`Sema::act_on_specialization_declarator_id`]: crate::Sema::act_on_specialization_declarator_id
    pub spec_id: Option<crate::templ::spec::SpecDeclaratorId>,
    /// A specialization template-id declarator written without a preceding
    /// `template<>` header (e.g., `int operator""_x<'1'>()`): diagnosed by
    /// Sema after qualified-declaration checks (`sema_template_spec_needs_header`).
    pub missing_spec_header: bool,
    /// A structured binding declaration's `[ identifier-list ]`
    /// ([dcl.struct.bind], [dcl.pre]/6): the declarator has no name then
    /// (a ref-qualifier is its only chunk).
    pub decomp: Option<Decomposition>,
    /// The declarator of a friend declaration ([class.friend]): its
    /// declarator-id may be a template-id naming a specialization of a
    /// function template without a template head ([temp.friend]/1.3).
    pub friend: bool,
    /// The declarator belongs to a `typedef` declaration (clang's
    /// `isFunctionDeclarationContext` is false then: its function
    /// declarator declares no function, [dcl.fct]/22). Set by the parser.
    pub typedef: bool,
    /// The decl-specifier-seq has a type specifier, so the declarator-id
    /// names no deduction guide (`auto mk() -> int` where `mk` is a class
    /// template; clang's `ParseDirectDeclarator` clears
    /// `AllowDeductionGuide`, [temp.deduct.guide]/1). Set by the parser.
    pub typed: bool,
    /// The type-constraint of a constrained placeholder in one of the
    /// declarator's trailing return types (`auto (*v)() -> C auto`,
    /// nested ones included), where its "does not satisfy" diagnostics
    /// point (clang's `AutoTypeLoc`); invalid when there is none. Set by
    /// the parser.
    pub trailing_constraint: Loc,
    /// The written references of that type-constraint, `[lo, hi)`
    /// (substitution keys on only; spec/ast.md §18.14, WP-5645).
    pub trailing_constraint_refs: Option<(u32, u32)>,
    /// What the declarator declares, beyond `ctx`, where that decides
    /// whether a placeholder for a deduced class type may appear
    /// ([dcl.type.class.deduct]/2; clang's finer `DeclaratorContext`s).
    pub site: DeclSite,
    /// A lambda's call operator declarator, whose return type is an
    /// implied `auto` rather than a written decl-specifier
    /// ([expr.prim.lambda.closure]/3).
    pub lambda: bool,
    /// C before C23: the identifier list of a K&R function declarator
    /// applied to the name (`f(a, b)`, C17 6.7.6.3p3), typed by the
    /// declaration list of its definition (6.9.1p6).
    pub knr_idents: Option<Vec<(Symbol, Loc)>>,
    /// The outermost grouping parentheses and the number of chunks inside
    /// them (`B (x)`: `(0, loc of '(')`; [dcl.type.class.deduct]/2).
    pub outer_paren: Option<(usize, Loc)>,
    /// Every pair of grouping parentheses, in the order they close: the
    /// number of chunks inside them and the locations of `(` and `)`
    /// (clang's `DeclaratorChunk::Paren`; `ParenType` sugar and
    /// `-Wvexing-parse`'s redundant-parentheses warning, WP-191).
    pub parens: Vec<(usize, Loc, Loc)>,
    /// The address space written after a grouping `(`
    /// (`void (__attribute__((address_space(1))) *fp)()`) and the number
    /// of chunks inside those parentheses: it qualifies the type at the
    /// parentheses (clang's `DeclaratorChunk::Paren` attributes), here
    /// the function type (WP-1812).
    pub paren_spaces: Vec<(usize, AttrId)>,
    /// Not the first declarator of its declaration (clang's
    /// `!isFirstDeclarator()`: a comma precedes it).
    pub after_comma: bool,
    /// C (C17 6.7.6.2p1, 6.7.6.3p7): the type qualifiers and `static`
    /// written inside the `[ ]` of a parameter's outermost array
    /// derivation (chunk 0), applied to the adjusted pointer
    /// (`int a[const restrict static 2]` is `int *const restrict`).
    pub array_param_quals: Quals,
    /// Where that `static` was written (the `[`), with its bound.
    pub array_param_static: Option<Loc>,
    /// C (C17 6.7.6.2p4): the `[*]` array chunks (a variable length
    /// array of unspecified size, only in a prototype that is not a
    /// definition), by chunk index, with the `*`.
    pub array_stars: Vec<(usize, Loc)>,
    /// Prototype parameters created while a qualified declarator scope
    /// (`Sema::act_on_enter_declarator_scope`) was active on this declarator,
    /// including nested function-type parameters; adopted by `declare_friend`
    /// if no function declaration adopts them (WP-4018).
    pub scope_params: Vec<DeclId>,
}

/// Where a declarator appears, refining [`DeclaratorContext`] for the
/// contexts clang distinguishes when a placeholder for a deduced class
/// type is not allowed (`err_auto_not_allowed`, `err_template_missing_args`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DeclSite {
    /// As `ctx` says (a type-id: a cast, `sizeof`, `typeid`, ...).
    #[default]
    Plain,
    /// A parameter of a lambda-declarator.
    LambdaParam,
    /// A parameter of a requires-expression.
    RequiresParam,
    /// A non-type template parameter (a placeholder is allowed: C++20
    /// [temp.param]/6).
    TemplateParam,
    /// A conversion-type-id.
    ConversionId,
    /// The type-id of a new-expression (a placeholder is allowed).
    New,
    /// A type-id template argument (a class template name alone is a
    /// template template argument, parsed apart).
    TemplateArg,
    /// A trailing return type: clang's parser forms no placeholder for a
    /// deduced class type there (the template name lacks its arguments);
    /// `auto` and `decltype(auto)` are allowed.
    NoDeduction,
    /// The type-id of an alias-declaration: as [`DeclSite::NoDeduction`]
    /// for a deduced class type; `auto` is "not allowed in type alias".
    Alias,
    /// The default argument of a type template parameter: as
    /// [`DeclSite::NoDeduction`] for a deduced class type; `auto` is "not
    /// allowed in template argument" (clang's `TemplateTypeArg`).
    TypeParamDefault,
    /// A declarator rebuilt by template substitution (already checked).
    Subst,
    /// The type-id operand of `^^` ([expr.reflect]): as
    /// [`DeclSite::Plain`], except that a cv- or ref-qualified function
    /// type may be reflected (it declares nothing: [dcl.fct]/6 restricts
    /// declarations; GCC 16.1 accepts `^^int() const`).
    Reflect,
}

/// The bracketed identifier list of a structured binding declaration
/// ([dcl.pre]/6: `attribute-specifier-seq(opt) decl-specifier-seq
/// ref-qualifier(opt) [ sb-identifier-list ] initializer ;`).
#[derive(Clone, Debug)]
pub struct Decomposition {
    /// Where `[` is.
    pub lbracket: Loc,
    /// Where `]` is.
    pub rbracket: Loc,
    /// The sb-identifiers in order.
    pub ids: Vec<BindingId>,
}

/// One sb-identifier ([dcl.pre]/6): `...(opt) identifier
/// attribute-specifier-seq(opt)`.
#[derive(Clone, Debug)]
pub struct BindingId {
    /// The identifier and where it is.
    pub name: Symbol,
    /// Its location.
    pub loc: Loc,
    /// A C++26 binding pack's `...` (P1061).
    pub ellipsis: Option<Loc>,
    /// The attributes after the identifier (P0609).
    pub attrs: Vec<AttrId>,
}

/// A declarator-id that is not an identifier ([dcl.decl]/4,
/// [class.ctor], [class.dtor], [class.conv.fct], [over.oper]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SpecialName {
    /// The injected-class-name of the class (`S(...)`, `S::S(...)`).
    Constructor(Symbol),
    /// `~S` (the class name as written).
    Destructor(Symbol),
    /// `operator conversion-type-id`.
    Conversion(QualType),
    /// `operator @`.
    Operator(OverloadedOperator),
    /// `operator "" X` / `operator ""X` ([over.literal]/1): the
    /// ud-suffix `X`.
    LiteralOperator(Symbol),
    /// The template-name of a deduction-guide ([temp.deduct.guide]):
    /// the class template it is for.
    DeductionGuide(DeclId),
}

impl Declarator {
    /// An empty declarator in `ctx` at `loc`.
    pub fn new(ctx: DeclaratorContext, loc: Loc) -> Self {
        Declarator {
            ctx,
            name: None,
            qualifier: None,
            qualifier_nns: None,
            dependent_friend_class: false,
            partial_args_refs: Vec::new(),
            chunks: Vec::new(),
            returned_type_refs: Vec::new(),
            declarator_type_refs: Vec::new(),
            bit_width: None,
            attrs: Vec::new(),
            loc,
            after: Loc::INVALID,
            id_span: Span::INVALID,
            id_written: None,
            id_qual: Loc::INVALID,
            qual_last: Loc::INVALID,
            id_link: kiln_ast::written_refs::RefQualifier::NONE,
            dtor_name: Loc::INVALID,
            id_recorded: false,
            id_ref: None,
            id_ref_loc: Loc::INVALID,
            end: Loc::INVALID,
            invalid: false,
            missing_typename: false,
            init_style: None,
            defaulted: false,
            direct_init: false,
            grouping: false,
            asm_label: None,
            special: None,
            conv_type_loc: Loc::INVALID,
            site: DeclSite::Plain,
            lambda: false,
            knr_idents: None,
            outer_paren: None,
            parens: Vec::new(),
            paren_spaces: Vec::new(),
            after_comma: false,
            array_param_quals: Quals::NONE,
            array_param_static: None,
            array_stars: Vec::new(),
            scope_params: Vec::new(),
            global_qualifier: false,
            template_kw: false,
            template_kw_span: None,
            virt_override: None,
            virt_final: None,
            pure: None,
            late_noexcept: None,
            this_use: None,
            explicit_object: None,
            c_ellipsis_first: Vec::new(),
            fn_qual_locs: [None; 4],
            fn_nullability: None,
            nullability: Vec::new(),
            op_name: None,
            lit_suffix: None,
            ellipsis: None,
            abstract_at: None,
            trailing_requires: None,
            trailing_requires_refs: None,
            param_type_refs: Vec::new(),
            param_type_refs_overflow: false,
            noexcept_refs: None,
            noexcept_read_missed: false,
            trailing_return_refs: None,
            conversion_type_refs: None,
            spec_langle: Loc::INVALID,
            attr_mark: (u32::MAX, 0),
            had_attr_syntax: false,
            had_other_attr_syntax: false,
            dropped: false,
            spec_id: None,
            missing_spec_header: false,
            decomp: None,
            friend: false,
            typedef: false,
            typed: false,
            trailing_constraint: Loc::INVALID,
            trailing_constraint_refs: None,
        }
    }

    /// Pushes the ptr-operator `chunk` with the nullability qualifiers
    /// written after it.
    pub fn push_chunk(&mut self, chunk: Chunk, nulls: Vec<NullSpec>) {
        let i = self.chunks.len();
        self.nullability.extend(nulls.into_iter().map(|n| (i, n)));
        self.chunks.push(chunk);
    }

    /// True if the declarator has a declarator-id (an identifier or a
    /// [`SpecialName`]).
    pub fn has_name(&self) -> bool {
        self.name.is_some() || self.special.is_some() || self.decomp.is_some()
    }

    /// The declaration name of a function declarator whose identifier
    /// (or `operator` keyword) is `name`: an operator-function-id, a
    /// literal-operator-id, or `name`.
    pub fn fn_decl_name(&self, name: Symbol) -> DeclName {
        match (self.op_name, self.lit_suffix) {
            (Some(op), _) => DeclName::operator(op),
            (None, Some(s)) => DeclName::literal_operator(s),
            (None, None) => DeclName::ident(name),
        }
    }

    /// The location of the name, or of the declarator.
    pub fn name_loc(&self) -> Loc {
        self.name
            .map(|n| n.1)
            .or(self.special.map(|s| s.1))
            .or(self.decomp.as_ref().map(|b| b.lbracket))
            .unwrap_or(self.loc)
    }

    /// True if the outermost operator applied to the name is a function
    /// declarator (`f(int)`, `(*g)(int)` is not).
    pub fn is_function_declarator(&self) -> bool {
        matches!(self.chunks.first(), Some(Chunk::Function { .. }))
    }

    /// True if the outermost operator applied to the name is an array
    /// declarator of unknown bound (`d[]`; clang `isArrayOfUnknownBound`).
    pub fn is_array_of_unknown_bound(&self) -> bool {
        matches!(self.chunks.first(), Some(Chunk::Array { size: None, .. }))
    }

    /// Check the spelling before sema filters attributes. In particular,
    /// `check_new_attrs_after_def` can drop an attribute Clang still honors.
    pub(crate) fn written_attrs(&self, ds: &DeclSpec) -> bool {
        ds.had_attr_syntax || self.had_attr_syntax || !ds.attrs.is_empty() || !self.attrs.is_empty()
    }

    /// True if any written attribute on this spelling (including dropped or
    /// ignored attributes) is outside `{visibility, format}`.
    pub(crate) fn other_written_attrs(
        &self,
        ds: &DeclSpec,
        attrs: &kiln_ast::attr::AttrArena,
    ) -> bool {
        let has_other = |list: &[AttrId]| {
            list.iter().any(|&id| {
                !matches!(
                    attrs.get(id).kind,
                    kiln_ast::attr::AttrKind::VISIBILITY | kiln_ast::attr::AttrKind::FORMAT
                )
            })
        };
        ds.had_other_attr_syntax
            || self.had_other_attr_syntax
            || has_other(&ds.attrs)
            || has_other(&self.attrs)
    }

    /// The parameters of a function declarator.
    pub fn function_params(&self) -> Option<&[ParamInfo]> {
        match self.chunks.first() {
            Some(Chunk::Function { params, .. }) => Some(params),
            _ => None,
        }
    }
}
