//! Printing constant values (spec/ast.md §9.3): the `value=` fields of the
//! AST dump, diagnostics, and template arguments in type names.
//!
//! The store knows bytes, not types: an aggregate image is decoded through
//! a [`PrintEnv`], which describes each type's [`Shape`] (array element
//! stride, record member offsets, integer width/signedness/style) and names
//! declarations and types. The AST core implements it over `TypeContext`
//! and the record layouts; [`NoEnv`] is a context-free fallback (opaque
//! aggregates, `#d17`-style names).

use std::cell::Cell;
use std::fmt::Write as _;

use super::ConstStore;
use super::designate::Step;
use super::float::format_float;
use super::value::{ByteImage, ConstValue, FloatKind, IntBits, PtrBase, Scalar};
use crate::ids::{ConstValueId, DeclId, QualType, ReflectionId};
use crate::strings::{StringEncoding, StringPool, push_char_literal};

/// Which syntax values print in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PrintStyle {
    /// The AST dump's `value=` fields: integers in plain decimal, references
    /// like pointers (`&x`), aggregates as `{1, 2}`.
    #[default]
    Dump,
    /// Template arguments in type names, after clang's
    /// `TemplateArgument::print`: integer suffixes or casts, character
    /// literals, enumerators, references without `&`, class values as
    /// `S{1, 2}`.
    TemplateArg,
}

/// Print settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent print switches")]
pub struct PrintOptions {
    /// The syntax.
    pub style: PrintStyle,
    /// Aggregates nested deeper than this print as `{...}` (the top-level
    /// aggregate is depth 0, so 0 prints every aggregate as `{...}`).
    pub max_depth: u32,
    /// Arrays and records print at most this many elements, then `...`.
    pub max_elems: u32,
    /// [`PrintStyle::TemplateArg`]: whether an integer shows its type
    /// (suffix or cast; clang's `IncludeType`). False for the argument of
    /// a known non-`auto` parameter: a specialization's name prints
    /// `A<5, 'x'>`, not `A<5UL, (unsigned char)'x'>`.
    pub include_type: bool,
    /// [`PrintStyle::TemplateArg`] without [`Self::include_type`]: an
    /// enumeration value that names no enumerator still prints as a cast
    /// (`(E)5`, not `5`), so the spelling re-parses as a value of the
    /// enumeration (`display_string_of`; spec/reflection.md §3.9).
    pub enum_cast: bool,
    /// [`PrintStyle::TemplateArg`] as GCC 16.1's diagnostics print a
    /// constant (`dump_expr`; GCC-style `display_string_of`,
    /// spec/reflection.md §3.9): a `char` array as a string literal
    /// (`"ab"`), any other array with its type (`int [2]{1, 2}`), an empty
    /// class as `T()`, plain `char` with octal escapes (`'\000'`), other
    /// character types as integers, floating point in `%e` form with the
    /// type's `max_digits10` digits (`1.5e+0`), a null pointer as `0`.
    /// Implies [`Self::gcc_float`].
    pub gcc: bool,
    /// Floating point as GCC 16.1 prints it ([`super::format_float_gcc`]
    /// and the type's literal suffix from [`PrintEnv::float_suffix`]:
    /// `1.0e+0f`, `0.0`, `-Inf`), whatever the other options
    /// (`display_string_of`; spec/reflection.md §3.9).
    pub gcc_float: bool,
    /// [`PrintStyle::TemplateArg`]: print floating-point values losslessly
    /// with shortest round-trip digits and a distinct type suffix
    /// ([`super::format_float_exact`], WP-3883). Default `false` keeps
    /// clang's `APValue::printPretty` 6-digit `%e` spelling
    /// ([`super::format_float_clang`]) for clang-matching diagnostics,
    /// AST/vtable dumps, debug info, and `__PRETTY_FUNCTION__`; set only
    /// for tool-facing outputs (entity keys, written-reference dumps,
    /// declaration-extent dumps).
    pub exact_floats: bool,
    /// Preserve every template-argument-equivalence distinction (`[temp.type]/2`)
    /// in printed constant values for substitution-key headers: every base
    /// subobject step on pointers (`&d.(B).(A)`, `&d.(B).(A).x`) in qualified
    /// canonical form and member-pointer conversion paths
    /// (`&A::x[base:B->D]`). Default `false`.
    pub exact_keys: bool,
    /// No further element is printed once the whole output is longer than
    /// this (`usize::MAX`: no limit); no brace is closed then.
    pub max_length: usize,
}

impl PrintOptions {
    /// The default limits: depth 10, 32 elements.
    pub const DEFAULT: PrintOptions = PrintOptions {
        style: PrintStyle::Dump,
        max_depth: 10,
        max_elems: 32,
        include_type: true,
        enum_cast: false,
        gcc: false,
        gcc_float: false,
        exact_floats: false,
        exact_keys: false,
        max_length: usize::MAX,
    };

    /// The defaults in `style`.
    pub const fn with_style(style: PrintStyle) -> Self {
        PrintOptions { style, ..Self::DEFAULT }
    }
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How an integer prints in [`PrintStyle::TemplateArg`] (in
/// [`PrintStyle::Dump`] every integer is plain decimal).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IntStyle {
    /// Decimal with a literal suffix (`""` for `int`, `"U"`, `"L"`, `"UL"`,
    /// `"LL"`, `"ULL"`).
    Plain {
        /// The suffix.
        suffix: &'static str,
    },
    /// No literal form exists: `(short)5`.
    Cast,
    /// `signed char` / `unsigned char`: `(unsigned char)'a'`.
    SmallChar,
    /// A character type: `'a'` with the encoding's prefix.
    Char(StringEncoding),
    /// An enumeration: its enumerator ([`PrintEnv::enumerator`]) or `(E)7`.
    Enum,
}

/// A record member as the printer needs it: a direct base, a field, or a
/// virtual base of the record as a most derived object.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Member {
    /// The field name; for a base class subobject, the class's
    /// unqualified name (clang `printName`); empty for an unnamed
    /// bit-field or member.
    pub name: String,
    /// The member's type.
    pub ty: QualType,
    /// Offset from the start of the record, in bits (a multiple of 8
    /// except for bit-fields); a virtual base's is its offset in the
    /// record as a complete object.
    pub offset_bits: u64,
    /// Size in bytes (0 for bit-fields and empty members); a base with
    /// virtual bases occupies its non-virtual size.
    pub size: u64,
    /// Width of a bit-field.
    pub bit_width: Option<u32>,
    /// The `FieldDecl` (`None` for bases); matches
    /// [`UnionMember::field`](super::UnionMember::field).
    pub field: Option<DeclId>,
    /// The base class (its first declaration) of a base subobject.
    pub base_class: Option<DeclId>,
    /// A virtual base: listed after the fields, at its offset in the
    /// complete object, so present only in an object that is the most
    /// derived one (spec/ast.md §9.1 "Designators", C2). No constant
    /// value has one (a class with a virtual base is not a literal type),
    /// so image readers skip it.
    pub is_virtual: bool,
    /// A `mutable` field.
    pub mutable: bool,
}

/// What the printer needs to know about a type.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Shape {
    /// Unknown: an aggregate prints as `{...}`, an image scalar as `?`.
    Unknown,
    /// `bool` (one byte in images).
    Bool,
    /// An integer, character or enumeration type.
    Int {
        /// Value bits (`8 * sizeof` for ordinary integers; N for
        /// `_BitInt(N)`, whose remaining object bits are padding).
        width: u32,
        /// Signedness.
        signed: bool,
        /// Template-argument style.
        style: IntStyle,
    },
    /// A floating-point type (its significant bytes are
    /// [`FloatKind::value_bytes`]).
    Float(FloatKind),
    /// A pointer or reference.
    Pointer {
        /// The pointee type, when known (used to stop designator recovery:
        /// `&a` vs `&a[0]`).
        pointee: Option<QualType>,
        /// A reference (prints without `&` in template arguments).
        reference: bool,
    },
    /// A pointer to member.
    MemberPointer,
    /// `std::meta::info`.
    Reflection,
    /// `std::nullptr_t`.
    NullPtr,
    /// An array (also `_Complex` as `[2]`).
    Array {
        /// Element type.
        elem: QualType,
        /// Bytes between elements.
        stride: u64,
        /// Number of elements.
        len: u64,
    },
    /// A fixed-length GNU/clang vector (WP-3896): `bit_packed` is true for a
    /// `bool` ext vector (one bit per lane, little-endian bit order).
    Vector {
        /// Lane element type.
        elem: QualType,
        /// Bytes between lanes (0 when `bit_packed`).
        stride: u64,
        /// Number of lanes.
        len: u64,
        /// True when lanes are packed 1 bit per lane (`bool` ext vector).
        bit_packed: bool,
    },
    /// A class or union, members in declaration order with direct
    /// non-virtual bases first, then every virtual base
    /// ([`Member::is_virtual`]).
    Record {
        /// The members.
        members: Vec<Member>,
        /// A union.
        union: bool,
    },
}

/// The type and declaration knowledge printing needs; every method has a
/// context-free default.
pub trait PrintEnv {
    /// The shape of `ty`.
    fn shape(&self, ty: QualType) -> Shape {
        let _ = ty;
        Shape::Unknown
    }
    /// Appends a declaration's (qualified, as appropriate) name.
    fn decl_name(&self, decl: DeclId, out: &mut String) {
        let _ = write!(out, "#d{}", decl.index());
    }
    /// The declared type of a variable or temporary (for designators).
    fn decl_type(&self, decl: DeclId) -> Option<QualType> {
        let _ = decl;
        None
    }
    /// `sizeof(ty)`, if known (the designator of a past-the-end pointer
    /// starts at the end minus the pointee's size; spec/ast.md §9.1
    /// "Designators", C3).
    fn size_of(&self, ty: QualType) -> Option<u64> {
        let _ = ty;
        None
    }
    /// Appends a client's own spelling of the pointer-like value `value`
    /// (a pointer, a null pointer, a pointer to member), top-level or
    /// inside an aggregate, and returns true; false (the default) leaves
    /// it to the printer.
    fn write_pointer(&self, value: ConstValueId, out: &mut String) -> bool {
        let _ = (value, out);
        false
    }
    /// Whether [`Self::decl_name`] names temporary `decl` exactly: the
    /// object of a CWG 3135 holding variable, named as its structured
    /// binding ([`crate::Ast::holding_object`]).
    fn names_temporary(&self, decl: DeclId) -> bool {
        let _ = decl;
        false
    }
    /// Whether `a` and `b` are the same type, ignoring top-level
    /// qualifiers, including those of array elements.
    fn same_unqualified(&self, a: QualType, b: QualType) -> bool {
        a.without_quals() == b.without_quals()
    }
    /// Appends a type's name.
    fn type_name(&self, ty: QualType, out: &mut String) {
        let _ = write!(out, "#t{}", ty.ty().index());
    }
    /// Appends a template argument's integral type as its cast prints
    /// it (clang `printIntegral` with `IncludeType`): the canonical type,
    /// fully qualified (`(n::E)5`).
    fn arg_type_name(&self, ty: QualType, out: &mut String) {
        self.type_name(ty, out);
    }
    /// Appends the enumerator of enumeration `ty` with value `bits`
    /// (qualified, `E::X`); returns false if there is none.
    fn enumerator(&self, ty: QualType, bits: &IntBits<'_>, out: &mut String) -> bool {
        let _ = (ty, bits, out);
        false
    }
    /// Appends a reflection (`^^x`).
    fn reflection(&self, id: ReflectionId, out: &mut String) {
        let _ = write!(out, "^^#r{}", id.index());
    }
    /// The literal suffix GCC 16.1's `pp_c_floating_constant` appends to a
    /// floating constant of type `ty` (`f` for `float`, `l` for `long
    /// double`, `f32` for `_Float32`, none for `double`).
    fn float_suffix(&self, ty: QualType) -> &'static str {
        let _ = ty;
        ""
    }
    /// The lossless template-argument suffix for floating type `ty`
    /// (`f` for `float`, `""` for `double`, `L` for `long double`, `f16`
    /// for `_Float16`, `fp16` for `__fp16`, `bf16` for `__bf16`, `Q` for
    /// `__float128`, `f128` for `_Float128`, `f32`/`f64`/`f32x`/`f64x`
    /// for the extended types; `None` falls back to `FloatKind`).
    fn template_float_suffix(&self, ty: QualType) -> Option<&'static str> {
        let _ = ty;
        None
    }
}

/// The context-free [`PrintEnv`].
#[derive(Clone, Copy, Debug, Default)]
pub struct NoEnv;

impl PrintEnv for NoEnv {}

impl IntBits<'_> {
    /// Appends the value in decimal, as signed or unsigned.
    pub fn write_decimal(&self, signed: bool, out: &mut String) {
        if self.width() <= 128 {
            if signed {
                let _ = write!(out, "{}", self.to_i128().unwrap_or(0));
            } else {
                let _ = write!(out, "{}", self.to_u128().unwrap_or(0));
            }
            return;
        }
        let mut w: Vec<u64> = self.words().to_vec();
        if signed && self.sign_bit() {
            out.push('-');
            // Two's-complement negation; bits above `width` are discarded.
            let mut carry = true;
            for x in &mut w {
                let (v, c) = (!*x).overflowing_add(u64::from(carry));
                *x = v;
                carry = c;
            }
            let rem = self.width() % 64;
            if rem != 0 {
                let last = w.len() - 1;
                w[last] &= (1u64 << rem) - 1;
            }
        }
        let mut chunks = Vec::new();
        while w.iter().any(|&x| x != 0) {
            let mut r = 0u128;
            for x in w.iter_mut().rev() {
                let cur = (r << 64) | u128::from(*x);
                *x = (cur / 1_000_000_000) as u64;
                r = cur % 1_000_000_000;
            }
            chunks.push(r as u32);
        }
        match chunks.split_last() {
            None => out.push('0'),
            Some((top, rest)) => {
                let _ = write!(out, "{top}");
                for c in rest.iter().rev() {
                    let _ = write!(out, "{c:09}");
                }
            }
        }
    }
}

struct Printer<'a> {
    store: &'a ConstStore,
    strings: &'a StringPool,
    env: &'a dyn PrintEnv,
    opts: &'a PrintOptions,
    /// Set when a part printed as a placeholder rather than a source
    /// spelling ([`ConstStore::print_exact`]).
    lossy: Cell<bool>,
}

impl ConstStore {
    /// Appends value `id` to `out` (spec/ast.md §9.3).
    pub fn print(
        &self,
        id: ConstValueId,
        strings: &StringPool,
        env: &dyn PrintEnv,
        opts: &PrintOptions,
        out: &mut String,
    ) {
        Printer { store: self, strings, env, opts, lossy: Cell::new(false) }.value(id, 0, out);
    }

    /// [`ConstStore::print`], returning whether the text is exact: false
    /// when some part printed as a placeholder (`?`, `{...}`, a `...`
    /// truncation, `#c3`, a `+N` offset no designator recovers, a
    /// temporary), so it is no source spelling of the value.
    pub fn print_exact(
        &self,
        id: ConstValueId,
        strings: &StringPool,
        env: &dyn PrintEnv,
        opts: &PrintOptions,
        out: &mut String,
    ) -> bool {
        let p = Printer { store: self, strings, env, opts, lossy: Cell::new(false) };
        p.value(id, 0, out);
        !p.lossy.get()
    }

    /// Value `id` as a string ([`ConstStore::print`]).
    pub fn display(
        &self,
        id: ConstValueId,
        strings: &StringPool,
        env: &dyn PrintEnv,
        opts: &PrintOptions,
    ) -> String {
        let mut s = String::new();
        self.print(id, strings, env, opts, &mut s);
        s
    }
}

/// Reads `width` bits starting at bit `start` of `bytes` (little-endian)
/// as normalized words; bits past the end read as zero.
fn read_bits(bytes: &[u8], start: u64, width: u32) -> Vec<u64> {
    let mut w = vec![0u64; IntBits::words_for(width)];
    for i in 0..u64::from(width) {
        let b = start + i;
        let set = bytes.get((b / 8) as usize).is_some_and(|&x| x >> (b % 8) & 1 != 0);
        if set {
            w[(i / 64) as usize] |= 1 << (i % 64);
        }
    }
    w
}

fn read_le(bytes: &[u8], at: u64, n: u32) -> u128 {
    (0..u64::from(n.min(16))).rev().fold(0u128, |acc, i| {
        (acc << 8) | u128::from(bytes.get((at + i) as usize).copied().unwrap_or(0))
    })
}

impl Printer<'_> {
    fn template(&self) -> bool {
        self.opts.style == PrintStyle::TemplateArg
    }

    /// Notes that a placeholder was printed ([`ConstStore::print_exact`]).
    fn lost(&self) {
        self.lossy.set(true);
    }

    /// A floating-point value ([`format_float`] / [`super::format_float_exact`]);
    /// an infinity or NaN has no literal, so is no exact spelling.
    fn float(&self, ty: QualType, kind: FloatKind, bits: u128, out: &mut String) {
        if self.opts.gcc || self.opts.gcc_float {
            super::format_float_gcc(kind, bits, out);
            out.push_str(self.env.float_suffix(ty));
            return;
        }
        let at = out.len();
        if self.template() && self.opts.exact_floats {
            let env_suffix = self.env.template_float_suffix(ty);
            let suffix = env_suffix.unwrap_or_else(|| super::float::default_float_suffix(kind));
            let mut ty_buf = String::new();
            let type_name = if env_suffix.is_some()
                && !suffix.is_empty()
                && super::float::is_non_finite(kind, bits)
            {
                self.env.arg_type_name(ty.without_quals(), &mut ty_buf);
                Some(ty_buf.as_str())
            } else {
                None
            };
            if !super::format_float_exact(kind, bits, suffix, type_name, out) {
                self.lost();
            }
            return;
        }
        if self.template() {
            // Clang's `APValue::printPretty` (`1.000000e+00`, `INF`), the
            // default for clang-matching diagnostics, dumps, debug info,
            // and `__PRETTY_FUNCTION__`.
            super::format_float_clang(kind, bits, out);
            // Six digits of a `double`: exact only when they read back.
            let d = super::to_f64(kind, bits);
            let wide = matches!(kind, FloatKind::X87Extended | FloatKind::Quad);
            if wide || out[at..].parse::<f64>().ok() != Some(d) {
                self.lost();
            }
            if out[at..].ends_with("INF") || out[at..].ends_with("nan") {
                self.lost();
            }
            return;
        }
        format_float(kind, bits, out);
        if out[at..].ends_with("inf") || out[at..].ends_with("nan") {
            self.lost();
        }
    }

    fn value(&self, id: ConstValueId, depth: u32, out: &mut String) {
        match self.store.get(id) {
            ConstValue::Scalar(
                s @ (Scalar::Pointer { .. } | Scalar::Null { .. } | Scalar::MemberPtr { .. }),
            ) => {
                if !self.env.write_pointer(id, out) {
                    self.scalar(&s, out);
                }
            }
            ConstValue::Scalar(s) => self.scalar(&s, out),
            ConstValue::Aggregate(img) => self.object(&img, img.ty, 0, depth, out),
        }
    }

    fn scalar(&self, s: &Scalar<'_>, out: &mut String) {
        match *s {
            Scalar::Int { ty, signed, bits } => self.int(ty, signed, &bits, out),
            Scalar::Bool { value, .. } => out.push_str(if value { "true" } else { "false" }),
            Scalar::Float { ty, kind, bits } => self.float(ty, kind, bits, out),
            Scalar::Null { ty, .. } if self.opts.gcc && self.env.shape(ty) != Shape::NullPtr => {
                out.push('0');
            }
            Scalar::Null { .. } => out.push_str("nullptr"),
            Scalar::Pointer { ty, base, offset, designated, past, unions } => {
                let sel = self.store.union_path(unions);
                self.pointer(ty, base, (offset, past), designated, sel, out);
            }
            Scalar::MemberPtr { member, derived, path, .. } => {
                out.push('&');
                self.env.decl_name(member, out);
                if self.opts.exact_keys && !path.is_empty() {
                    out.push('[');
                    out.push_str(if derived { "derived:" } else { "base:" });
                    for (i, &cls) in path.iter().enumerate() {
                        if i > 0 {
                            out.push_str("->");
                        }
                        self.env.decl_name(cls, out);
                    }
                    out.push(']');
                }
            }
            Scalar::Reflection { id, .. } => self.env.reflection(id, out),
        }
    }

    fn int(&self, ty: QualType, signed: bool, bits: &IntBits<'_>, out: &mut String) {
        if !self.template() {
            bits.write_decimal(signed, out);
            return;
        }
        let style = match self.env.shape(ty) {
            Shape::Int { style, .. } => style,
            _ => IntStyle::Plain { suffix: "" },
        };
        let typed = self.opts.include_type;
        match style {
            IntStyle::Plain { suffix } => {
                bits.write_decimal(signed, out);
                if typed {
                    out.push_str(suffix);
                }
            }
            IntStyle::SmallChar | IntStyle::Char(_)
                if self.opts.gcc && style != IntStyle::Char(StringEncoding::Ordinary) =>
            {
                bits.write_decimal(signed, out);
            }
            IntStyle::Char(_) if self.opts.gcc => {
                out.push('\'');
                push_gcc_char(bits.to_u128().map_or(0, |v| v as u32 & 0xff), out);
                out.push('\'');
            }
            IntStyle::SmallChar => {
                if typed {
                    out.push_str(if signed { "(signed char)" } else { "(unsigned char)" });
                }
                out.push('\'');
                let u = bits.to_u128().map_or(0, |v| v as u32 & 0xff);
                push_char_literal(u, true, out);
                out.push('\'');
            }
            IntStyle::Char(enc) => {
                out.push_str(enc.prefix());
                out.push('\'');
                let u = bits.to_u128().map_or(0, |v| v as u32);
                push_char_literal(u, enc == StringEncoding::Ordinary, out);
                out.push('\'');
            }
            IntStyle::Enum if self.env.enumerator(ty, bits, out) => {}
            IntStyle::Enum if !typed && !self.opts.enum_cast => bits.write_decimal(signed, out),
            IntStyle::Cast if !typed => bits.write_decimal(signed, out),
            IntStyle::Enum | IntStyle::Cast => {
                out.push('(');
                self.env.arg_type_name(ty, out);
                out.push(')');
                bits.write_decimal(signed, out);
            }
        }
    }

    /// A `void *` prints the designator of the object it `designated`,
    /// and (as a template argument) an array variable's address as the
    /// array (`arr`; clang keys the argument by the declaration, ignoring
    /// the decay).
    fn pointer(
        &self,
        ty: QualType,
        base: PtrBase,
        (offset, past): (u64, bool),
        designated: Option<QualType>,
        sel: &[DeclId],
        out: &mut String,
    ) {
        let (pointee, reference) = match self.env.shape(ty) {
            Shape::Pointer { pointee, reference } => (pointee, reference),
            _ => (None, false),
        };
        let pointee = designated.or(pointee);
        let mut amp = !(reference && self.template());
        if let (PtrBase::Decl(d), Some(t)) = (base, designated)
            && offset == 0
            && self.template()
            && let Some(whole) = self.env.decl_type(d)
            && self.env.same_unqualified(whole, t)
            && matches!(self.env.shape(whole), Shape::Array { .. })
        {
            amp = false;
        }
        match base {
            PtrBase::StringLit { lit, .. } => {
                let unit = u64::from(self.strings.encoding(lit).unit_bytes());
                if offset == 0 {
                    self.strings.write_literal(lit, out);
                } else {
                    out.push('&');
                    self.strings.write_literal(lit, out);
                    if offset.is_multiple_of(unit) {
                        let _ = write!(out, "[{}]", offset / unit);
                    } else {
                        self.lost();
                        let _ = write!(out, "+{offset}");
                    }
                }
            }
            PtrBase::Function(f) => {
                if amp {
                    out.push('&');
                }
                self.env.decl_name(f, out);
            }
            PtrBase::TypeInfo(t) => {
                if amp {
                    out.push('&');
                }
                out.push_str("typeid(");
                self.env.type_name(t, out);
                out.push(')');
                if offset != 0 {
                    self.lost();
                    let _ = write!(out, "+{offset}");
                }
            }
            // clang prints an lvalue without a base as its offset cast
            // to the pointer type: `(void *)16`.
            PtrBase::Absolute => {
                self.lost();
                let _ = write!(out, "{offset}");
            }
            // clang prints an `AddrLabelExpr` base as the expression.
            PtrBase::Label { label, .. } => {
                self.lost();
                out.push_str("&&");
                self.env.decl_name(label, out);
                if offset != 0 {
                    let _ = write!(out, " + {offset}");
                }
            }
            // Only codegen reads one (a C static initializer's), so
            // the labels are not named.
            PtrBase::LabelDiff { .. } => {
                self.lost();
                out.push_str("&&<label> - &&<label>");
                if offset != 0 {
                    let _ = write!(out, " + {offset}");
                }
            }
            PtrBase::Decl(d) | PtrBase::Temporary(d) => {
                if matches!(base, PtrBase::Temporary(_)) && !self.env.names_temporary(d) {
                    self.lost();
                }
                if amp {
                    out.push('&');
                }
                self.env.decl_name(d, out);
                self.designator(self.env.decl_type(d), (offset, past), pointee, sel, out);
            }
            PtrBase::Const(c) => {
                self.lost();
                if amp {
                    out.push('&');
                }
                let _ = write!(out, "#c{}", c.index());
                self.designator(Some(self.store.ty(c)), (offset, past), pointee, sel, out);
            }
        }
    }

    /// Appends the designator (`[2].x`, `.B::x`, `.a + 1`) of the pointer
    /// at byte `offset` (`past`: its stored past-the-end bit) of an
    /// object of type `ty`, as clang's `APValue::printPretty` prints its
    /// lvalue path ([`super::designate::walk`], spec/ast.md §9.3), or
    /// `+offset` if it cannot be recovered.
    fn designator(
        &self,
        ty: Option<QualType>,
        (offset, past): (u64, bool),
        pointee: Option<QualType>,
        sel: &[DeclId],
        out: &mut String,
    ) {
        if let Some(ty) = ty {
            let w = super::designate::walk(self.env, ty, offset, pointee, past, sel, true);
            if w.complete() {
                if self.opts.exact_keys {
                    let last = w.steps.len().wrapping_sub(1);
                    for (i, (step, name)) in w.steps.iter().zip(&w.names).enumerate() {
                        match *step {
                            Step::Index(k) if w.past && i == last => {
                                let _ = write!(out, "[{}]", k + 1);
                            }
                            Step::Index(k) => {
                                let _ = write!(out, "[{k}]");
                            }
                            Step::Base { class, is_virtual } => {
                                out.push_str(if is_virtual { ".(virtual " } else { ".(" });
                                self.env.decl_name(class, out);
                                out.push(')');
                            }
                            Step::Field { union_index, .. } if name.is_empty() => {
                                if let Some(idx) = union_index {
                                    let _ = write!(out, ".<anon {idx}>");
                                }
                            }
                            Step::Field { .. } => {
                                out.push('.');
                                out.push_str(name);
                            }
                            Step::Opaque => {}
                        }
                    }
                    if w.past && !matches!(w.steps.last(), Some(Step::Index(_))) {
                        out.push_str(" + 1");
                    }
                    return;
                }
                // clang's `CastToBase`: every field after a base step
                // names the last base.
                let mut base: Option<&str> = None;
                let last = w.steps.len().wrapping_sub(1);
                for (i, (step, name)) in w.steps.iter().zip(&w.names).enumerate() {
                    match *step {
                        Step::Index(k) if w.past && i == last => {
                            let _ = write!(out, "[{}]", k + 1);
                        }
                        Step::Index(k) => {
                            let _ = write!(out, "[{k}]");
                        }
                        Step::Base { .. } => base = Some(name),
                        Step::Field { .. } if name.is_empty() => {}
                        Step::Field { .. } => {
                            out.push('.');
                            if let Some(b) = base {
                                out.push_str(b);
                                out.push_str("::");
                            }
                            out.push_str(name);
                        }
                        Step::Opaque => {}
                    }
                }
                if w.past && !matches!(w.steps.last(), Some(Step::Index(_))) {
                    out.push_str(" + 1");
                }
                return;
            }
        }
        if offset != 0 {
            self.lost();
            let _ = write!(out, "+{offset}");
        }
    }

    /// Prints the object of type `ty` at byte `at` of `img`.
    ///
    /// Uses an explicit heap cursor stack so deeply nested aggregates
    /// (`max_depth == u32::MAX` in substitution-key mode) never exhaust the
    /// Rust call stack.
    #[allow(clippy::too_many_lines, reason = "explicit-stack object printer")]
    fn object(&self, img: &ByteImage<'_>, ty: QualType, at: u64, depth: u32, out: &mut String) {
        enum Frame {
            Object {
                ty: QualType,
                at: u64,
                depth: u32,
            },
            Seq {
                elem: QualType,
                stride: u64,
                at: u64,
                depth: u32,
                next: u64,
                shown: u64,
                len: u64,
            },
            Record {
                members: Vec<Member>,
                at: u64,
                depth: u32,
                next: usize,
                emitted: usize,
            },
            CloseBrace,
        }

        let mut stack = vec![Frame::Object { ty, at, depth }];
        while let Some(frame) = stack.pop() {
            if out.len() > self.opts.max_length {
                self.lost();
                return;
            }
            match frame {
                Frame::CloseBrace => out.push('}'),
                Frame::Seq { elem, stride, at, depth, next, shown, len } => {
                    if next < shown {
                        if next > 0 {
                            out.push_str(", ");
                        }
                        stack.push(Frame::Seq {
                            elem,
                            stride,
                            at,
                            depth,
                            next: next + 1,
                            shown,
                            len,
                        });
                        stack.push(Frame::Object {
                            ty: elem,
                            at: at + next * stride,
                            depth: depth.saturating_add(1),
                        });
                    } else {
                        if shown < len {
                            self.lost();
                            out.push_str(if shown > 0 { ", ..." } else { "..." });
                        }
                        out.push('}');
                    }
                }
                Frame::Record { members, at, depth, mut next, mut emitted } => loop {
                    while next < members.len() {
                        let m = &members[next];
                        if !(m.is_virtual || (m.bit_width.is_some() && m.name.is_empty())) {
                            break;
                        }
                        next += 1;
                    }
                    if next >= members.len() {
                        out.push('}');
                        break;
                    }
                    if emitted == self.opts.max_elems as usize {
                        self.lost();
                        out.push_str(if emitted > 0 { ", ..." } else { "..." });
                        out.push('}');
                        break;
                    }
                    if emitted > 0 {
                        out.push_str(", ");
                    }
                    if let Some((m_ty, m_at)) = self.member_or_child(img, &members[next], at, out) {
                        stack.push(Frame::Record {
                            members,
                            at,
                            depth,
                            next: next + 1,
                            emitted: emitted + 1,
                        });
                        stack.push(Frame::Object {
                            ty: m_ty,
                            at: m_at,
                            depth: depth.saturating_add(1),
                        });
                        break;
                    }
                    next += 1;
                    emitted += 1;
                },
                Frame::Object { ty, at, depth } => {
                    if let Ok(i) = img.relocs.binary_search_by_key(&at, |r| u64::from(r.at)) {
                        // A pointer-like subobject (or an aggregate starting with one).
                        if !matches!(
                            self.env.shape(ty),
                            Shape::Array { .. } | Shape::Vector { .. } | Shape::Record { .. }
                        ) {
                            self.value(img.relocs[i].value, depth, out);
                            continue;
                        }
                    }
                    match self.env.shape(ty) {
                        Shape::Unknown => {
                            self.lost();
                            if depth == 0 && at == 0 && ty == img.ty {
                                out.push_str("{...}");
                            } else {
                                out.push('?');
                            }
                        }
                        Shape::Bool => {
                            out.push_str(if read_le(img.bytes, at, 1) != 0 {
                                "true"
                            } else {
                                "false"
                            });
                        }
                        Shape::Int { width, signed, .. } => {
                            let width = width.clamp(1, IntBits::MAX_WIDTH);
                            let w = read_bits(img.bytes, at * 8, width);
                            self.image_int(ty, signed, width, &w, out);
                        }
                        Shape::Float(kind) => {
                            self.float(ty, kind, read_le(img.bytes, at, kind.value_bytes()), out);
                        }
                        Shape::NullPtr => out.push_str("nullptr"),
                        Shape::Pointer { .. } | Shape::MemberPointer | Shape::Reflection => {
                            self.lost();
                            out.push('?');
                        }
                        Shape::Array { elem, stride, len } => {
                            if depth >= self.opts.max_depth {
                                self.lost();
                                out.push_str("{...}");
                                continue;
                            }
                            if self.opts.gcc {
                                let plain_char = matches!(
                                    self.env.shape(elem),
                                    Shape::Int {
                                        style: IntStyle::Char(StringEncoding::Ordinary),
                                        ..
                                    }
                                );
                                if plain_char && stride == 1 {
                                    // GCC keeps a `char` array constant as a string
                                    // literal, its trailing NULs not printed.
                                    let n = usize::try_from(len).unwrap_or(0);
                                    let start = usize::try_from(at).unwrap_or(0);
                                    let bytes = img.bytes.get(start..start + n).unwrap_or(&[]);
                                    let end =
                                        bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
                                    out.push('"');
                                    for &b in &bytes[..end] {
                                        push_gcc_char(u32::from(b), out);
                                    }
                                    out.push('"');
                                    continue;
                                }
                                self.env.type_name(ty, out);
                            }
                            out.push('{');
                            let shown = len.min(u64::from(self.opts.max_elems));
                            stack.push(Frame::Seq { elem, stride, at, depth, next: 0, shown, len });
                        }
                        Shape::Vector { elem, stride, len, bit_packed } => {
                            if depth >= self.opts.max_depth {
                                self.lost();
                                out.push_str("{...}");
                                continue;
                            }
                            out.push('{');
                            let shown = len.min(u64::from(self.opts.max_elems));
                            let elem_int = if bit_packed {
                                None
                            } else if let Shape::Int { width, signed, .. } = self.env.shape(elem) {
                                Some((width.clamp(1, IntBits::MAX_WIDTH), signed))
                            } else {
                                None
                            };
                            if bit_packed || elem_int.is_some() {
                                for i in 0..shown {
                                    if i > 0 {
                                        out.push_str(", ");
                                    }
                                    if bit_packed {
                                        let b = at * 8 + i;
                                        let set = img
                                            .bytes
                                            .get((b / 8) as usize)
                                            .is_some_and(|&x| (x >> (b % 8)) & 1 != 0);
                                        out.push_str(if set { "true" } else { "false" });
                                    } else if let Some((width, signed)) = elem_int {
                                        // clang's `APValue::printPretty` prints integer vector
                                        // lanes in plain decimal (no type cast, suffix, or
                                        // character quotes).
                                        let w = read_bits(img.bytes, (at + i * stride) * 8, width);
                                        if let Some(bits) = IntBits::from_words(width, &w) {
                                            bits.write_decimal(signed, out);
                                        } else {
                                            self.lost();
                                            out.push('?');
                                        }
                                    }
                                }
                                if shown < len {
                                    self.lost();
                                    out.push_str(if shown > 0 { ", ..." } else { "..." });
                                }
                                out.push('}');
                            } else {
                                stack.push(Frame::Seq {
                                    elem,
                                    stride,
                                    at,
                                    depth,
                                    next: 0,
                                    shown,
                                    len,
                                });
                            }
                        }
                        Shape::Record { members, union } => {
                            // clang's `TemplateArgument::print` names the class of the
                            // value only (`Out{{2}}`; `APValue::printPretty` prints a
                            // subobject, a base included, as a braced list), GCC every
                            // one (`Out{In{2}}`).
                            if self.template() && (depth == 0 || self.opts.gcc) {
                                self.env.type_name(ty, out);
                            }
                            if depth >= self.opts.max_depth {
                                self.lost();
                                out.push_str("{...}");
                                continue;
                            }
                            if union {
                                let active =
                                    img.unions.iter().filter(|u| u64::from(u.at) == at).find_map(
                                        |u| {
                                            members
                                                .iter()
                                                .enumerate()
                                                .find(|(_, m)| m.field == Some(u.field))
                                        },
                                    );
                                if self.opts.gcc {
                                    // GCC prints the active member's value without its
                                    // designator (`U{2.0e+0f}`), no member as `U()`.
                                    match active {
                                        Some((_, m)) => {
                                            out.push('{');
                                            if let Some((m_ty, m_at)) =
                                                self.member_or_child(img, m, at, out)
                                            {
                                                stack.push(Frame::CloseBrace);
                                                stack.push(Frame::Object {
                                                    ty: m_ty,
                                                    at: m_at,
                                                    depth: depth.saturating_add(1),
                                                });
                                            } else {
                                                out.push('}');
                                            }
                                        }
                                        None => out.push_str("()"),
                                    }
                                    continue;
                                }
                                out.push('{');
                                if let Some((idx, m)) = active {
                                    if m.name.is_empty() {
                                        let _ = write!(out, ".<anon {idx}> = ");
                                    } else {
                                        let _ = write!(out, ".{} = ", m.name);
                                    }
                                    if let Some((m_ty, m_at)) =
                                        self.member_or_child(img, m, at, out)
                                    {
                                        stack.push(Frame::CloseBrace);
                                        stack.push(Frame::Object {
                                            ty: m_ty,
                                            at: m_at,
                                            depth: depth.saturating_add(1),
                                        });
                                        continue;
                                    }
                                }
                                out.push('}');
                                continue;
                            }
                            let has_shown = members.iter().any(|m| {
                                !(m.is_virtual || (m.bit_width.is_some() && m.name.is_empty()))
                            });
                            if self.opts.gcc && !has_shown {
                                // GCC prints an empty CONSTRUCTOR as `T()`.
                                out.push_str("()");
                                continue;
                            }
                            out.push('{');
                            stack.push(Frame::Record { members, at, depth, next: 0, emitted: 0 });
                        }
                    }
                }
            }
        }
    }

    /// Prints a bit-field member directly (returning `None`), or returns the
    /// child `(ty, at)` to push onto the iterative object stack.
    fn member_or_child(
        &self,
        img: &ByteImage<'_>,
        m: &Member,
        at: u64,
        out: &mut String,
    ) -> Option<(QualType, u64)> {
        match m.bit_width {
            Some(width) if width > 0 => {
                let signed = matches!(self.env.shape(m.ty), Shape::Int { signed: true, .. });
                let w = read_bits(img.bytes, at * 8 + m.offset_bits, width);
                if matches!(self.env.shape(m.ty), Shape::Bool) {
                    out.push_str(if w[0] != 0 { "true" } else { "false" });
                } else {
                    self.image_int(m.ty, signed, width, &w, out);
                }
                None
            }
            Some(_) => {
                out.push('0');
                None
            }
            None => Some((m.ty, at + m.offset_bits / 8)),
        }
    }

    fn image_int(&self, ty: QualType, signed: bool, width: u32, words: &[u64], out: &mut String) {
        if let Some(bits) = IntBits::from_words(width, words) {
            self.int(ty, signed, &bits, out);
        } else {
            self.lost();
            out.push('?');
        }
    }
}

/// GCC's `pp_c_char`: a printable character as itself (`\\`, `\'` and
/// `\"` escaped), any other as a three-digit octal escape (`\012`).
fn push_gcc_char(c: u32, out: &mut String) {
    match char::from_u32(c) {
        Some('\\') => out.push_str("\\\\"),
        Some('\'') => out.push_str("\\'"),
        Some('"') => out.push_str("\\\""),
        Some(ch) if (0x20..0x7f).contains(&c) => out.push(ch),
        _ => {
            let _ = write!(out, "\\{c:03o}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::TypeId;

    struct DeepEnv;

    impl PrintEnv for DeepEnv {
        fn shape(&self, ty: QualType) -> Shape {
            let idx = ty.ty().index();
            if idx == 1 {
                Shape::Int { width: 32, signed: true, style: IntStyle::Plain { suffix: "" } }
            } else {
                Shape::Record {
                    members: vec![Member {
                        name: "inner".to_owned(),
                        ty: QualType::unqual(TypeId::new(idx - 1)),
                        offset_bits: 0,
                        size: 4,
                        bit_width: None,
                        field: None,
                        base_class: None,
                        is_virtual: false,
                        mutable: false,
                    }],
                    union: false,
                }
            }
        }
    }

    #[test]
    fn deep_nested_aggregate_prints_iteratively_without_stack_overflow() {
        const DEPTH: u32 = 5_000;
        let mut store = ConstStore::with_pointer_bytes(8);
        let strings = StringPool::new();
        let root_ty = QualType::unqual(TypeId::new(DEPTH + 1));
        let val = store
            .push_aggregate(ByteImage {
                ty: root_ty,
                bytes: &42_i32.to_le_bytes(),
                relocs: &[],
                padding: &[],
                unions: &[],
            })
            .expect("push_aggregate");
        let opts = PrintOptions {
            max_depth: u32::MAX,
            max_elems: u32::MAX,
            ..PrintOptions::with_style(PrintStyle::Dump)
        };
        let mut out = String::new();
        store.print(val, &strings, &DeepEnv, &opts, &mut out);
        assert_eq!(out.len(), (DEPTH as usize) * 2 + 2);
        assert!(out.starts_with(&"{".repeat(DEPTH as usize)));
        assert!(out.ends_with(&"}".repeat(DEPTH as usize)));
        assert!(out.contains("42"));
    }
}
