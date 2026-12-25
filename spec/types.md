# spec: kiln_ast types — `TypeContext`, `QualType`, canonical types

Status: **implemented** (WP-042; design WP-040). Normative for the type
layer; sections marked *(M3+)* fix the representation now so later
milestones do not reshape it. Where the implementation differs from the
design text below, §18 records the deviation and is authoritative.
Companion: `spec/ast.md` (declarations, expressions, the dump format).

Standard: [basic.types], [basic.fundamental], [basic.compound],
[basic.type.qualifier], [basic.extended.fp], [conv.rank], [dcl.type],
[dcl.ptr], [dcl.ref], [dcl.mptr], [dcl.array], [dcl.fct], [dcl.spec.auto],
[dcl.type.decltype], [except.spec], [temp.type], [temp.dep.type],
[temp.over.link] (equivalence of dependent types), [meta.reflection]
(`std::meta::info`). clang 19 is the reference for extensions, for type
printing and for which types are distinct.

## 1. Goals and constraints
1. **O(1) language type equality.** `same_type(a, b)` is two array loads and
   one `u32` compare. No structural walk, ever, after construction.
2. **Sugar is kept** for diagnostics, the AST dump and reflection
   (`std::meta::dealias`, `display_string_of`), but costs nothing when not
   written: sugar nodes exist only for what the source actually spelled.
3. **Compact.** A type reference is 4 bytes. A type node is 12 bytes of
   header; larger payloads live in per-kind side arenas (§4). Every arena
   reports its bytes (§9).
4. **Immutable once built.** Types are hash-consed and never mutated;
   what changes (a deferred exception specification, a deduced `auto`) is
   expressed by building a new type and re-pointing the *declaration*.
5. **Safe Rust, plain data.** Nodes are `Copy` structs of `u32`s in `Vec`s:
   no `Rc`, no lifetimes, serializable by copying arrays (§10).

## 2. Ids and `QualType`
```rust
pub struct TypeId(NonZeroU32);   // index into TypeContext::nodes; 0 is reserved (niche)
pub struct QualType(NonZeroU32); // bits 0..=2: Quals; bits 3..=31: TypeId index
bitflags Quals: u8 { CONST = 1, VOLATILE = 2, RESTRICT = 4 }  // the "fast" qualifiers
```
- `QualType` is 4 bytes and `Option<QualType>` is 4 bytes. 29 index bits
  allow 2^29 − 1 types per TU (≈ 6 GB of nodes before the id space runs
  out; exhaustion is a fatal diagnostic, never a panic).
- `RESTRICT` is GNU `__restrict` (glibc headers declare `memcpy` with it).
- All other qualifiers (address spaces, `__ptrauth`, `__unaligned`) are
  *not* bits: they are an `ExtQual` node kind (§5), as clang's
  `ExtQuals`. Only address spaces are formed (WP-1803; `__ptrauth` and
  `__unaligned` are not). The canonical form is `cv ExtQual{base, word}`
  with `base` canonical and cv-unqualified: the cv bits stay on the
  `QualType` outside the node, as clang keeps the fast qualifiers outside
  `ExtQuals`, and the same space applied twice is idempotent. An array is
  never wrapped: the space goes on its element type, as cv does
  ([basic.type.qualifier]/3; `TypeContext::with_addr_space`).
  Classification (`canonical_node`, `canonical_kind`, `canonical_view`,
  `is_void` and the predicates built on them) looks through the node, so
  `__attribute__((address_space(1))) int` is integral and an `S` in a space
  is a record; identity (`canonical`, type equality) keeps it.
  `addr_space(q)` reads the space (of the element for an array),
  `without_addr_space(q)` and `canonical_unspaced(q)` drop the top-level
  one. The `AddrSpace` word is kiln's own numbering, independent of
  clang's `LangAS` (which moved between clang 19 and 22): `0` the default
  space, `1..=7` the OpenCL `global`, `local`, `constant`, `private`,
  `generic`, `global_device` and `global_host`, `0x20 + N` the target space
  `N` of `address_space(N)` (so `address_space(0)` is a type distinct
  from the default space, as in clang). Conversions between spaces are
  spec/sema.md "Address spaces".
- `QualType::ty()`, `quals()`, `without_quals()` are pure bit operations.
  **Adding** qualifiers is `TypeContext::qualify(q, quals)`, never a bit
  operation, because of the array rule below.

### 2.1 Arrays and qualifiers ([basic.type.qualifier]/3, [dcl.array]/6)
cv-qualifiers applied to an array type apply to its elements. Invariant:
**a `QualType` never carries `Quals` on a node whose canonical type is an
array.** `qualify(q, cv)` on such a type returns a `QualifiedArray` sugar
node (spelled `const A` when `A` is a typedef for `int[3]`) whose canonical
type is the array of `cv`-qualified elements (`const int[3]`, no bits on
the array). `qualify` on a type whose canonical form is a function or
reference type drops the qualifiers ([dcl.fct]/7, [dcl.ref]/1; sema warns).
`TypeContext::unqualified(q)` (clang's `getUnqualifiedArrayType`) strips
cv from arrays' elements as well; `effective_quals(q)` reports the
qualifiers of the element type for arrays.

## 3. Canonical and sugared types
- Every node has a canonical type: `canon: Vec<QualType>` parallel to
  `nodes`. For a canonical node `canon[t] == QualType(t, {})`; for sugar it
  is the fully desugared type, which **may carry qualifiers** (a typedef of
  `const int` has canonical `const int`).
- `canonical(q) = canon[q.ty()].with_bits(q.quals())`: one load and an OR.
  Correct because of §2.1 (a canonical array never receives bits).
- `same_type(a, b) = canonical(a) == canonical(b)`. `same_unqualified`
  compares after clearing bits (and through `unqualified` for arrays).
- `is_canonical(t)` is the `SUGAR` flag being clear (§6). `desugar_once(q)`
  removes one level of sugar (for "aka" and resugaring); `desugar(q)` is
  `canonical`, kept as a name for readability at call sites.
- Kind queries (`as_pointer`, `as_record`, `is_integral`, ...) look at the
  **canonical** node unless the function name says `sugared_`. They read
  the node and decode only the field they return; none builds a whole
  `TypeView` (WP-655, spec/landed/ast/WP-655.md).
- Each canonical node's children are canonical (structural induction), so
  canonical identity is structural identity and hash-consing (§7) makes it
  `u32` identity.

## 4. Storage layout
```rust
struct TypeNode {        // 8 bytes, align 4
    kind: TypeKind,      // u8 (§5)
    flags: TypeFlags,    // u8 (§6)
    aux: u16,            // small per-kind operand
    data: u32,           // inline operand (QualType / DeclId / u32) or side-arena index
}
pub struct TypeContext {
    nodes: Vec<TypeNode>,          // 8 B/type
    canon: Vec<QualType>,          // 4 B/type, hot path of same_type
    intern: InternTable,           // §7, ~5-6 B/interned type
    protos: Vec<FuncProto>,        // 16 B per function type
    type_lists: Vec<QualType>,     // function parameter lists (4 B per param)
    pairs: Vec<[u32; 2]>,          // two-operand payloads (member pointer, elaborated, ...)
    triples: Vec<[u32; 3]>,        // three-operand payloads (subst parm, attributed, ...)
    arrays: Vec<ConstArray>,       // { elem: QualType, size: u64, size_expr: Option<ExprId> } 16 B
    names: TemplateNameTable,      // §8.1
    nns: NnsTable,                 // §8.2
    args: TemplateArgTable,        // §8.3 (interned argument lists)
    profiles: ProfileTable,        // §7.2 (canonical expression fingerprints)
}
```
The **per-node budget is 12 bytes** of header (`TypeNode` + `canon`); with
the interning table, ≈18 bytes for every kind whose payload fits in `aux` +
`data` (builtins, pointers, references, records, enums, typedefs,
incomplete arrays, template type parameters, atomics). Kinds with larger
payloads add 8–16 bytes in a side arena. For comparison, clang 19's
`PointerType` is 32 bytes plus 8 of `FoldingSet` link, `FunctionProtoType`
≥ 48 + 8/param; kiln: 12 + 16 + 4/param (+ interning).

## 5. Type kinds
`k` = how the node is created: **I** interned (hash-consed on its operands),
**D** one per declaration (created with the declaration, never looked up),
**O** one per occurrence (not deduplicated). `c` = canonical-capable (C),
always sugar (S), or canonical exactly when dependent (S/C). Payload is
`aux`/`data`/side record. "dep" marks kinds that only occur in templates.

### 5.1 Builtins (pre-interned at fixed ids, `TypeId::INT` etc.)
Ids 1..=50 are created by `TypeContext::new(&TargetTypes)` in this order and
are stable (serialization, `const` comparisons). 51..=63 are reserved.

| id | kind | prints | id | kind | prints |
|---|---|---|---|---|---|
| 1 | Void | `void` | 18 | Int128 | `__int128` |
| 2 | Bool | `bool` | 19 | UInt128 | `unsigned __int128` |
| 3 | Char | `char` | 20 | Float16 | `_Float16` (= `std::float16_t`) |
| 4 | SChar | `signed char` | 21 | BFloat16 | `__bf16` (= `std::bfloat16_t`) |
| 5 | UChar | `unsigned char` | 22 | Float | `float` |
| 6 | WChar | `wchar_t` | 23 | Double | `double` |
| 7 | Char8 | `char8_t` | 24 | LongDouble | `long double` |
| 8 | Char16 | `char16_t` | 25 | Float128 | `__float128` (target-gated) |
| 9 | Char32 | `char32_t` | 26 | Half | `__fp16` (storage-only, ARM) |
| 10 | Short | `short` | 27 | NullPtr | `std::nullptr_t` |
| 11 | UShort | `unsigned short` | 28 | MetaInfo | `std::meta::info` (*M6*) |
| 12 | Int | `int` | 29 | Dependent | `<dependent type>` (placeholder for type-dependent exprs) |
| 13 | UInt | `unsigned int` | 30 | Overload | `<overloaded function type>` |
| 14 | Long | `long` | 31 | BoundMember | `<bound member function type>` |
| 15 | ULong | `unsigned long` | 32 | BuiltinFn | `<builtin fn type>` |
| 16 | LongLong | `long long` | 33 | Error | `<error type>` (recovery; suppresses cascades) |
| 17 | ULongLong | `unsigned long long` | | | |

Ids 48..=50 are the C++23 extended floating-point types of P1467
(WP-361): 48 Float32 `_Float32` (= `std::float32_t`), 49 Float64
`_Float64` (= `std::float64_t`), 50 StdFloat128 `_Float128`
(= `std::float128_t`). Ids 51 Float32x `_Float32x` and 52 Float64x
`_Float64x` are GCC's ISO/IEC TS 18661-3 types (WP-380, below).

`_Float16` and `__fp16` are keywords (kiln_parse `Kw::Float16`/`Kw::Fp16`,
`TypeSpecKind::Float16`/`Fp16`) on every target, as in clang 19; both are
IEEE binary16 with size and alignment 2 and lower to `half`. `_Complex
_Float16` is accepted, `_Complex __fp16` is an error
(`err_invalid_complex_spec`, spelled `'_Complex half'` as in clang).
`__fp16` is storage-only: the usual unary conversions promote it to `float`
(spec/sema-conv.md), and codegen converts it through `float`
(spec/codegen.md). On x86-64 (clang `allowHalfArgsAndReturns` is false)
an `__fp16` parameter or return type is an error,
`sema_parameters_retval_fp16` "{parameters cannot|function return value
cannot} have __fp16 type; did you forget * ?" (WP-302): in a declarator at
the parameter's (or the declarator's) name, without a fix-it, after which
the declarator's type is the error type (clang marks it invalid); in a
substituted function type (a template specialization's signature, an
alias template) at the declaration's begin with the `*` fix-it, a
substitution failure. AArch64 accepts both. The location of an abstract
type-id's function declarator (`using F = __fp16(int);`) is the `(`,
where clang uses the token after it.

Ids 34..=47 are the AArch64 SVE ACLE builtins (WP-155), in this order:
`__SVInt8_t`, `__SVInt16_t`, `__SVInt32_t`, `__SVInt64_t`, `__SVUint8_t`,
`__SVUint16_t`, `__SVUint32_t`, `__SVUint64_t`, `__SVFloat16_t`,
`__SVFloat32_t`, `__SVFloat64_t`, `__SVBfloat16_t`, `__SVBool_t`,
`__SVCount_t` (`BuiltinType::is_sizeless`, `TypeContext::is_sizeless`).
They exist in every context but are only *named* on AArch64 targets, where
sema declares them as implicit TU typedefs (`kiln_sema/src/sve.rs`), as
clang does. Like clang they are **complete but sizeless**: `size_align` is
`(0, 0)`, `sizeof`/`alignof`, array elements, fields and non-local
variables are errors; parameters, returns, pointers, references, template
arguments and traits work (trivially copyable/trivial/POD and object, but
not scalar, compound, standard-layout or literal). With the `sve` target
feature (`-march=armv8-a+sve`, `-mcpu=generic+sve`, `-target-feature
+sve`; spec/driver.md "Target features", WP-459; `Sema::sve`) SVE types
are usable and none of the following errors are issued. Without it, any
odr-use of a function or parameter
whose type involves an SVE type, an automatic SVE variable, or a function
definition with SVE types is diagnosed "cannot be used in a target without
sve", exactly as clang without `-target-feature +sve` (`checkTypeSupport`,
WP-162): inside a function and outside unevaluated operands, each operand
of a built-in binary operator (assignment and comma included, not `?:`) at
the operator; a member function named through `this` or `.`/`->` at its
name, before "must be called"; a chosen overloaded operator function at the
operator (a call to an object at its `(`), after return-type deduction; a
lambda call operator with an SVE parameter or (deduced) return type at the
lambda's `[`, at the end of its body (instantiated generic ones included).
A comma inside `(T)(a, b)` is at the `(` (the cast's operand is an
expression list, spec/sema.md). An automatic SVE variable so reported is
invalid: its uses build no operator diagnostics (clang's `RecoveryExpr`).
A namespace-scope `auto` variable deduced as an SVE type is checked as a
written one ("non-local variable with sizeless type").

**Per-function features** (WP-1417, `sve.rs` `sve_features_of`, clang
`checkTypeSupport` with `getFunctionFeatureMap`): "the `sve` target
feature" above means the features of the function the use is in, the
translation unit's (`Sema::sve`, `Sema::target_features`) with those of
its `target("...")` attribute applied, written on it or on an earlier
declaration or pushed by `#pragma clang attribute` (an instantiation
carries its pattern's; the string is parsed by the driver's parser, the
one codegen uses, so `+sve`, `sve2`, `arch=armv9-a` and SVE CPUs imply
`sve`). The function is the current context when it is one: a lambda's
call operator has only its own (pushed) attributes, so an SVE parameter,
local or captured variable used in its body is an error inside a
`target("sve")` function. A captured variable is checked at each use
(clang `DiagnoseUseOfDecl` checks every variable; kiln's local variables
without support are already invalid, so only captures report). A
function definition's own signature is checked against its own features
at the end of its body; a lambda's against the enclosing function's (the
context clang has popped back to), or its own at namespace scope. With
`sme` but no `sve` the error is clang's "SVE vector type T cannot be used
in a non-streaming function" (`sema_sve_type_non_streaming`), except in
a streaming function (`__arm_streaming` or `__arm_locally_streaming`,
§5.4; WP-1426). A by-copy capture of an SVE variable is "by-copy
capture of variable 'v' with sizeless type T" at the capture (clang
`captureInLambda`'s `RequireCompleteSizedType`), with or without `sve`.
An explicit capture `[v]` of an SVE variable is also checked against
the translation unit's features at the capture (clang checks it in the
call operator's context, which does not inherit `target`; WP-1426).

Operators (WP-435, `sve.rs` `sve_binary`, clang
`CheckSizelessVectorOperands`): `+ - * /` take two vectors of one type or
a vector and a scalar the vector's element type can hold without
truncation (splatted, as GNU vectors); `% & | ^` also need an integer
element (`svbool_t` counts); shifts an integer element and the same
element count (`svbool_t` is invalid); a different element count is
"vector operands do not have the same number of elements", a non-scalar
non-vector operand "cannot convert between vector and non-scalar values",
a truncating scalar "implicit conversion would cause truncation",
`svbool_t` under arithmetic "invalid operands". Comparisons yield
`svbool_t` for `svbool_t` operands, else the signed SVE vector of the
same element width and count; `<=>` is "three-way comparison between
vectors is not supported". `&&`/`||` report "value of type T is not
contextually convertible to 'bool'" at the first failing operand, then
"invalid operands". Unary `+`/`-` apply to any SVE vector, `~` to an
integer one (`svbool_t` counts); `!` and `++`/`--` are errors. A
subscript of, or arithmetic on, a pointer to a sizeless type is
"subscript of pointer to sizeless type" at the `[` / "arithmetic on a
pointer to sizeless type" at the operator.

`?:` with an SVE condition (WP-459, `sve.rs` `sve_conditional`, clang 22
`CheckSizelessVectorConditionalTypes`): a condition whose type is an SVE
vector with an integer element (`svbool_t` counts) selects element-wise;
any other SVE condition is contextually converted to `bool` and fails. A
`void` arm (a throw-expression included) is "GNU vector conditional operand
cannot be void" / "... a throw expression" at that arm. Two SVE arms must
have one type ("vector operands to the vector conditional must be the same
type"), which is the result; one SVE arm converts the other as the binary
operators do. Two scalar arms take their type if equal, else the usual
arithmetic conversions; an enumeration is "enumeration type 'E' is not
allowed in a vector conditional"; the result is the SVE vector of that
element type (integers by signedness and width, `char` by its target
signedness, `bool` as `svbool_t`, floating types by width) with the
condition's element count, else the tuple type of that element whose total
matches ("... and result type '__clang_svint64x2_t' do not have the same
number of elements"), else "scalar type T not supported with vector
condition type V" (clang 19 crashes on these, so their tests need clang
22). The result's element count must equal the condition's and its element
size the condition's ("vector condition type V and result type R do not
have the same number of elements" / "... element size"). Dependent arms
build a dependent conditional, checked at instantiation.

**SVE tuple types** (WP-810, ACLE "SVE tuple types"): ids 53..=90 are
`__clang_sv<T>x{2,3,4}_t` for the twelve SVE data types in the order
above (all `x2`, then `x3`, then `x4`), then `__clang_svboolx2_t` and
`__clang_svboolx4_t` (`BuiltinType::is_sve_tuple`, `sve_tuple_parts`).
`<arm_sve.h>` names them `sv<T>x<N>_t`. They are sizeless like their
element type; the ABI alignment is 16 (2 for the bool tuples); the IR type
is clang 19's wide scalable vector (`svint8x2_t` is `<vscale x 32 x i8>`);
they mangle as their `<arm_sve.h>` name (`10svint8x2_t`). Passing or
returning one by value at `-fclang-compat=22` is a codegen hard error
(spec/landed/codegen/WP-810.md "Builtin aliases").

**FP8 types** (WP-1791; ACLE "Modal 8-bit floating-point types", clang 22
`AArch64ACLETypes.def`): ids 91..=95 are `__SVMfloat8_t`,
`__clang_svmfloat8x{2,3,4}_t` and `__mfp8` (`BuiltinType::is_fp8`).
clang 19 has none of them: they are AArch64-only implicit typedefs (as the
SVE ones) declared only from `-fclang-compat=22` (`declare_fp8_typedefs`,
once the level is set), so at 19 the names are ordinary identifiers.
`<arm_vector_types.h>` names `__mfp8` `mfloat8_t`, `<arm_sve.h>` the SVE
ones `svmfloat8_t` / `svmfloat8x<N>_t` (clang 22's headers, spec/driver.md
"Toolchain", WP-1842).
- `__SVMfloat8_t` is an SVE data vector of 16 x 8 bits per granule: sizeless,
  needs `+sve` like the others, IR `<vscale x 16 x i8>`, mangled
  `u13__SVMfloat8_t`; its tuples mangle `13svmfloat8x2_t` (...x3, x4) and
  are IR structs of the vector. Its operators are the SVE integer vector
  ones restricted as clang 22's (`+ - * / %`, the comparisons, unary `-`/`+`,
  subscripts yielding `__mfp8`; signed: `/` is `sdiv`, a comparison yields
  `__SVInt8_t`); `& | ^ ~ << >> !` and `?:` are "invalid operands" /
  "invalid argument type" / "not contextually convertible", and a scalar
  or other vector operand is "cannot convert between ... truncation".
- `__mfp8` is an opaque byte: size and alignment 1, not sizeless, IR
  `<1 x i8>` (also in memory and as a member), passed and returned direct
  without `noundef` and outside the FP registers (a struct of four is an
  `i64`, not a homogeneous aggregate), mangled `u6__mfp8` and never a
  substitution candidate (clang mangles a vendor builtin anew each time).
  It has no arithmetic, comparison, increment or unary operator ("invalid
  operands" / "invalid argument type" / "cannot increment"), no
  conversion to or from any other type (casts "C-style cast ... is not
  allowed", initialization "cannot initialize ...", assignment
  "incompatible type", no contextual `bool`); only same-type copies and
  casts and `__builtin_bit_cast`. List-initialization (`{}`, `= {}`,
  `{x}`) is "illegal initializer type '__mfp8'"; value-initialization
  (`__mfp8()`) and aggregate members are fine. Traits: trivially
  copyable, constructible and destructible and an object type, but not
  trivial, POD, standard-layout, scalar, arithmetic, fundamental,
  compound or with unique object representations (clang 22's answers).
  RTTI `_ZTIu6__mfp8` is emitted `linkonce_odr` where used; debug info is
  `DIBasicType "__mfp8"`, 8 bits, `DW_ATE_unsigned_char`.
- `neon_vector_type(8)` / `(16)` of `__mfp8` (`mfloat8x8_t`,
  `mfloat8x16_t`) is a NEON vector of `<8 x i8>` / `<16 x i8>`, mangled
  `13__Mfloat8x8_t` / `14__Mfloat8x16_t`; it takes unary `-` and subscripts
  but no binary operator ("invalid operands").

**Fixed-length SVE types** (WP-810; ARM ACLE §3.7.3.3, clang AttrDocs
"arm_sve_vector_bits", clang `HandleArmSveVectorBitsTypeAttr`): with
`-msve-vector-bits=N` (128, 256, 512, 1024 or 2048) the type attribute
`arm_sve_vector_bits(N)` on a typedef of an SVE data type or `svbool_t`
makes a sized vector type, `VectorKind::SveFixedData` /
`SveFixedPredicate` (attribute kind 220):
- A data vector of element `T` has `N / bits(T)` lanes, size `N/8` and
  alignment 16; a predicate is a vector of `N/64` `unsigned char` lanes,
  size `N/64`, alignment 2. Both may be members, array elements, globals
  and template arguments, and print as `vector of K 'T' values`.
- Errors, clang's wording: without a fixed length ("is only supported when
  '-msve-vector-bits=<bits>' is specified ..."), without `+sve`, on a
  non-typedef ("only applies to typedefs"), on a non-SVE type or
  `svcount_t` ("applied to non-SVE type"), an argument count other than one,
  a non-integer or dependent argument ("requires an integer constant") and
  `N` other than the flag ("invalid SVE vector size").
- Conversions (clang `isValidSveBitcast` / `areLaxCompatibleSveTypes`): a
  fixed type converts implicitly to and from its sizeless type; under lax
  vector conversions (the default `-flax-vector-conversions=integer`) also
  to and from a GNU vector or another fixed-length type of the same size
  (`CK_BitCast`); a size mismatch, or a predicate against a data vector, is
  "cannot initialize ... with an lvalue of type ...".
- Operators are the GNU vector ones (`vector_ops.rs`), subscripts and
  brace initialization included; a comparison yields the GNU vector of the
  signed integer of the element width (a predicate's: `char`
  lanes). Mixing a fixed type with its sizeless type, or any SVE type with
  a GNU vector, in a binary operator is "cannot combine fixed-length and
  sizeless SVE vectors ..." / "cannot combine GNU and SVE vectors ...";
  `!` is "invalid argument type".
- Mangling: `9__SVE_VLSI<sizeless type mangling>Lj<N>EE` (clang
  `mangleAArch64FixedSveVectorType`).

A diagnostic difference: a use of an invalid SVE local where the parser
classifies the name (statement start, conditions, after a `(` that could
open a type-id, a comma's right operand) is reported again by clang, not
by kiln (WP-459 deferred it as diagnostic fidelity). An SVE subscript
`v[i]`, SVE constants (a scalar splat, `-v`, a vector `?:`) and SVE
locals' alignment (16; `svbool_t`: 2) are as clang's
(`ext.arm.sve/ir-scalable-constants.cpp`). Lowering is
`<vscale x N x T>` (`__SVCount_t`: `target("aarch64.svcount")`); mangling is
the vendor-extended `u<len><name>`, a substitution candidate.

Builtins are one `TypeKind::Builtin` with the id as `data`, so "is
builtin" is one compare and "which builtin" is the id. Sizes, alignments,
`char`/`wchar_t` signedness and the `long double` format come from
`TargetTypes` (filled by `kiln_abi` from the target triple; §11), not from
this table. `__builtin_va_list`, `__NSConstantString`, `__int128_t`,
`size_t`-like predefined typedefs are *implicit declarations* made by sema
at TU start, not builtins.

**Extended floating-point types (P1467R9, [basic.extended.fp]; WP-361).**
`_Float16`, `_Float32`, `_Float64`, `_Float128` and `__bf16` are the
C++23 extended floating-point types (`BuiltinType::is_std_extended_floating`):
keywords on every target and in every language mode (`_Float32`,
`_Float64`, `_Float128` are `Kw::Float32`/`Float64`/`StdFloat128`,
`__bf16` is `Kw::Bf16`), each a distinct type, IEEE binary32,
binary64 and binary128 (size and alignment 4, 8, 16) and bfloat16 (2/2),
lowering to `float`, `double`, `fp128` and `bfloat`. `std::float16_t` ...
`std::bfloat16_t` are libstdc++'s `<stdfloat>` aliases of these types,
declared when `__STDCPP_FLOAT16_T__` etc. are defined (spec/pp.md). The
vendor `__float128` (id 25) stays a separate type: same value set as
`_Float128` but lower subrank (spec/sema-conv.md §6), mangled `g`; it is
not diagnosed on AArch64 (spec/abi.md). clang 19 and clang 22 have none of
`_Float32`, `_Float64`, `_Float128` (`unknown type name`) nor the
`bf16`/`f32`/`f64`/`f128` suffixes, so the reference behaviour is GCC 14's
(checked with `clang++-22 -std=c++23 -fsyntax-only`, 2026-11-02).

**GCC's `_Float32x` and `_Float64x` (WP-380).** Keywords on every target
and in every mode (`Kw::Float32x`/`Float64x`), each a distinct type that
`is_std_extended_floating` counts, because GCC 13+ applies the P1467 rank
rules to them. `_Float32x` has `double`'s format, size and alignment;
`_Float64x` has `long double`'s: x87 extended on x86-64, binary128 on
AArch64 (GCC defines it on both). Their `abi_twin` is `double` /
`long double`: they lower, pass and lay out as the twin and mangle `DF32x`
/ `DF64x` (spec/abi.md §8.18). Their conversion ranks follow GCC 14:
equal value sets rank a standard type lowest, then `__float128`, then
`_FloatNx`, then `_FloatN` (`extended_subrank`, spec/sema-conv.md §6), so
`_Float32x + double` is `_Float32x` and `_Float32x + _Float64` is
`_Float64`. The literal suffixes `f32x`/`F32x`/`f64x`/`F64x` (lower-case
`x` only, as GCC) type a literal `_Float32x`/`_Float64x` in every mode
with GCC's pedantic `lit_float_suffix_gnu` ("non-standard suffix on
floating constant", off unless `-pedantic`). `_Complex _Float32x` and
`_Complex _Float64x` are accepted. The `__builtin_*f32x`/`*f64x` builtins
are not provided (glibc maps them to the `double`/`long double` builtins
when `__GNUC__` < 7, which kiln reports). Tests:
`tests/conformance/basic.extended.fp/float-nx*.cpp`.

glibc's `<bits/floatn.h>` and `<bits/floatn-common.h>` declare
`typedef float _Float32;`, `typedef double _Float64;` and
`typedef long double _Float128;` (and `typedef double _Float32x;`,
`typedef long double _Float64x;`) for C++ compilers that are not GCC >= 13
(kiln reports `__GNUC__` 4; the decision is in spec/pp.md "Predefined
macros"). In a system header, a `typedef` whose declarator-id is one of
the keywords `_Float32`, `_Float64`, `_Float128`, `_Float32x` or
`_Float64x` declares nothing: the parser consumes the declaration and the
built-in type stays (`kiln_parse/src/decl.rs`). The same declaration in
user code is the usual error.

On x86-64 glibc's `<bits/floatn.h>` declares `typedef __float128
_Float128;` instead. clang has no `_Float128` keyword, so there the
typedef makes the two one type and glibc's `*f128` functions (`logf128`,
`modff128`, ...) take and return `__float128`; code built for clang (LLVM's
`llvm/Support/float128.h` under `__clang__`) passes them to
`__float128 (*)(__float128)` parameters. kiln keeps the types distinct
(WP-1000 decision (B): libstdc++ declares separate `_Float128` and
`__float128` overloads), but once a system header has declared exactly
that typedef (`Sema::glibc_float128_alias`, for the rest of the TU), two
function types that differ only in `_Float128` against `__float128` in
their return or parameter types, at the top level or under pointers,
references and `_Complex`, with cv-qualifiers kept, are related by a
function pointer conversion ([conv.fctptr]; `conv::qual::is_function_conversion`,
in either direction, combinable with dropping `noexcept`): an exact match
in overload resolution, a direct reference binding, a no-op cast in the
IR (both lower and pass as `fp128`). The returned value keeps its
declared type (`decltype(logf128(0))` is `_Float128`, `__float128` in
clang). Without that typedef the conversion is an error, as in GCC 14
(WP-1058; tests `basic.extended.fp/float128-glibc-typedef-*.cpp`).

The builtin signature strings (`kiln_ast::decl::builtin`, clang's
`Builtins.def` letters) gain three kiln-private letters for the types
clang lacks: `k` `_Float32`, `K` `_Float64`, `y` `__bf16` (`x` is
`_Float16`, `LLd` clang's `__float128`). They type the `builtin::FLOATN`
table (ids from 2000; clang's ids end at 1392), which libstdc++'s
`<limits>` and `<cmath>` use: `__builtin_huge_valfN`, `__builtin_inffN`,
`__builtin_nanfN`, `__builtin_nansfN` for N = 16, 32, 64,
`__builtin_nansf16b` (constant, evaluated by their `float`/`double` twin
through `f128_twin`), and `__builtin_nextafterf16`/`f16b` (WP-365:
IEEE nextafter in binary16/bfloat16, constant-evaluated by the Oven's
P0533 path, spec/oven.md, and lowered to an inline select sequence on
the `i16` bits, as there is no libm entry point: a NaN operand gives it
quieted (x's first), x == y (or two zeros) gives y, zero steps to the
least subnormal with y's sign, otherwise the bits step by one away from
or toward zero, the direction from an integer compare of the
sign-magnitude keys; after one bitcast of each operand the sequence is
integer-only, because LLVM 19's x86-64 backend loses a `bfloat`'s sign
bit when its `bitcast` to `i16` shares an operand with an `fpext`/`fcmp`;
clang 19 lacks both builtins, GCC 14 calls an undefined
`nextafterf16`). The `*f128`
builtins stay clang's `__float128` ones; their result converts to
`_Float128` without a rank diagnostic (same value set). GCC's
`<complex.h>` forms `__builtin_c{abs,acos,acosh,arg,asin,asinh,atan,
atanh,cos,cosh,exp,log,pow,proj,sin,sinh,sqrt,tan,tanh}f128` (WP-365;
clang 19 has none) take and return `_Complex __float128` (`cabs`/`carg`
return `__float128`) and are calls of the glibc function they name;
libstdc++ 14's `<complex>` uses them where `_Float128` is not
`long double` (x86-64).

### 5.2 Structural kinds
| kind | k | c | payload | notes |
|---|---|---|---|---|
| `BitInt` | I | C | aux = signed bit, data = width | `_BitInt(N)`, `unsigned _BitInt(N)` (clang ext in C++) |
| `DependentBitInt` dep | I | S/C | aux = signed bit \| `AUX_PROFILE`, data = width `ExprId` / `ProfileId` | width is value-dependent; sugar keeps the written width expression, canonical is keyed by `ProfileId` (§7.2, WP-3736) |
| `Pointer` | I | C | data = pointee QualType | |
| `LValueRef` | I | C | data = referee QualType | reference collapsing ([dcl.ref]/7) is done by the constructor: the referee is never a reference |
| `RValueRef` | I | C | data = referee QualType | |
| `MemberPointer` | I | C | pairs [pointee QualType, class TypeId] | class stays sugared in sugar nodes |
| `ConstantArray` | I | C | data = arrays index | `size_expr` is sugar: canonical has `None`; the bound a declarator wrote, kept on every written constant bound (§7.2 "Written bounds"); only an instantiation-dependent one (§7.2 "Kept bounds") adds a flag |
| `IncompleteArray` | I | C | data = element QualType | `int[]` |
| `VariableArray` | O | C | pairs [element, size ExprId] | GNU VLA; never equal to another type (as clang) |
| `DependentSizedArray` dep | I | S/C | pairs [element, size ExprId] / [element, ProfileId] | §7.2 |
| `Function` | I | C | data = protos index | §5.4 |
| `Record` | D | C | data = first `DeclId` of the class | one per class, shared by its redeclarations; a specialization of a class template is its own `Record` |
| `Enum` | D | C | data = first `DeclId` of the enum | |
| `Complex` | I | C | data = element QualType | GNU `_Complex` (*M4*) |
| `Atomic` | I | C | data = value QualType | `_Atomic(T)` (WP-154); size is `T`'s rounded up to a power of two when it is at most 16 bytes, alignment is that size (clang's `getTypeInfo` of `AtomicType`); libc++ `<atomic>` uses it via `__c11_atomic_*`. `Sema::act_on_atomic_type` rejects an array, function, reference, atomic, cv-qualified or `_BitInt` operand (clang `BuildAtomicType`; tests `ext.c11.atomic/atomic-specifier.cpp`, `atomic-specifier-bitint.cpp`) |
| `Vector` | I | C | aux = `VectorKind` (Generic, Neon, NeonPoly, Ext), pairs [element, count] | `vector_size`, `ext_vector_type` (libc++ `simd_utils.h`); built by sema (spec/sema.md §4.5); `sizeof`/`alignof` follow clang 19 `getTypeInfo` (an Ext vector of `bool` is N bits, then: at least 8 bits, rounded up to a power of two, alignment = size capped at the target's max vector alignment); operations (WP-156, `kiln_sema/src/vector_ops.rs`): arithmetic, bitwise, shift and logical operators with scalar splats, comparisons yielding the signed integer vector of the same size (clang `GetSignedVectorType`), subscripts (an element lvalue that cannot be bound or have its address taken), list-initialization, lax casts between vectors and integers of the same total size, and between a GNU vector and an Ext vector of the same size (an integer scalar and an Ext vector convert only by a scalar splat), the implicit integer → `bool` Ext vector conversion of the same lane count at `-fclang-compat=22` (WP-453, spec/sema.md §5.28), `__builtin_convertvector` and `__builtin_reduce_*`; codegen and the AArch64/x86-64 calling conventions follow clang 19 (`kiln_abi/src/call.rs`); vector `?:` (GNU element-wise and scalar-condition forms) and brace elision of GNU vector members (WP-173; spec/sema.md §4.5), constant evaluation of vector values in the Oven (WP-173; spec/oven.md "Vectors"); `__builtin_shufflevector` (spec/oven.md "Vectors"), ext-vector element access (`.x`, `.xy`, `.s3`, `.hi`; WP-307/312, spec/sema.md §5.19, an `ExtVectorElementExpr`); `bool` ext-vector conditions select on their `<N x i1>` lanes (WP-187); `bool` Ext vectors are evaluated by the Oven (WP-450/453: lanes, comparisons, `__builtin_convertvector`, bit casts; spec/oven.md "Vectors") except the integer → `bool` vector conversion, which clang 22 does not evaluate either and kiln rejects (WP-466) |
| `DependentVector` dep | I | S/C | aux = kind, pairs [element, size ExprId / ProfileId] | the size operand as written: the element count for Ext, the byte size for Generic; substitution rebuilds through `Sema::build_vector_type` |
| `ExtQual` | I | C | pairs [base TypeId, ext-qual word] | an address space (§2; WP-1803) |
| `DependentAddrSpace` dep | I | S/C | pairs [pointee QualType, space ExprId / ProfileId] | clang `DependentAddressSpaceType`: `address_space(N)` of a value-dependent N (WP-1811); the pointee keeps its own cv, the node's qualifiers stay outside; substitution rebuilds through `Sema::subst_addr_space` |

### 5.3 Sugar and dependent kinds
| kind | k | c | payload | notes |
|---|---|---|---|---|
| `Typedef` | D | S | data = typedef/alias `DeclId` | `typedef`, `using X = ...`; canonical = canonical(underlying) |
| `Using` | I | S | pairs [UsingShadow `DeclId`, underlying QualType] | a type named through a using-declaration (*M3*) |
| `Elaborated` | I | S | aux = keyword (none/struct/class/union/enum/typename), pairs [NnsId or 0, named QualType] | created **only** when a keyword or a qualifier was written (§15 R4) |
| `QualifiedArray` | I | S | aux = Quals, data = base TypeId | §2.1 |
| `Paren` | I | S | data = inner QualType | declarator grouping parentheses (clang's `ParenType`, WP-191; `paren_type`), created only around a pointer, reference or member-pointer declarator (`int (*p)`, `int ((&r))`): never around the outermost type or a function or array type, which clang's printer shows no differently. Prints as `(inner)` in the declarator position; `PrintOptions::no_parens` prints the inner type instead (the `aka` check, clang's `desugarForDiagnostic` looking through it) |
| `Decayed` | I | S | pairs [original QualType, adjusted QualType] | clang's `DecayedType` (WP-2720; `decayed`), built only by sema's `adjust_param_type` for an array parameter whose outermost bound was written (a `DependentSizedArray`, or a `ConstantArray` with `size_expr`; WP-3101 extended it from instantiation-dependent bounds to every written one): the adjusted pointer lost that bound, which substitution must still check when it is instantiation-dependent (§7.2 "Kept bounds") and a client reads as written (§7.2 "Written bounds"). Canonical = canonical(adjusted); flags = adjusted's, plus `INSTANTIATION_DEPENDENT` (not `DEPENDENT`) and `UNEXPANDED_PACK` from `original`. Prints as the adjusted type (clang `printAdjustedBefore`). Appended last to `TypeKind` |
| `Adjusted` | — | — | — | **not represented** (§15 R6): other parameter types are stored adjusted; `ParmVar` keeps the written type if it differs |
| `TemplateTypeParm` | D | S | data = `TemplateTypeParm` `DeclId` | the name a template uses; canonical = the canonical parm below |
| `CanonTemplateTypeParm` dep | I | C | aux = depth (15 bits) \| pack bit, data = index | prints `type-parameter-D-I`; makes `template<class T> f(T)` and `template<class U> f(U)` the same type |

Reserved depths (spec/sema-templates.md Q15, 2026-10-28): `AUTO_DEPTH = 0x7FFD` (placeholder deduction) and `SYNTH_DEPTH = 0x7FFE` (partial-ordering synthesized types); user templates are limited to depth `< 0x7FF0` ("template nesting too deep" otherwise).
| `SubstTemplateTypeParm` | I | S | triples [replacement QualType, associated `DeclId`, index \| pack index] | "this `int` was `T`": diagnostics, warnings' template heuristics (*M3*; see open question in ast.md) |
| `SubstTemplateTypeParmPack` dep | I | C | triples [associated `DeclId`, index, pack `ArgListId`] | an argument pack substituted before its expansion |
| `TemplateSpecialization` | I | S or S/C | triples [TemplateNameId, ArgListId (as written), aliased QualType or 0] | `std::vector<int>` as written; canonical = the specialization's `Record` / the alias target; dependent (`vector<T>`) ⇒ canonical form has canonical name and args |
| `InjectedClassName` dep | D | S | data = class template pattern `DeclId` | `S` inside `template<..> struct S`; canonical = dependent `TemplateSpecialization` of `S` with its parameters as arguments (clang has a canonical node here; we do not need one) |
| `DependentName` dep | I | S/C | aux = keyword, pairs [NnsId, Symbol] | `typename T::type` |
| `DependentTemplateSpecialization` dep | I | S/C | triples [NnsId, Symbol, ArgListId] | `typename T::template X<U>` |
| `PackExpansion` | I | C | pairs [pattern QualType, num_expansions + 1 or 0] | `Ts...` |
| `PackIndexing` | O | S or S/C | triples [pattern, index ExprId, selected QualType or 0] | C++26 `Ts...[I]`; canonical = selected type once the index is known |
| `Decltype` | O | S or S/C | pairs [ExprId, underlying QualType] | canonical = underlying, unless the expression is **instantiation-dependent**: then `DependentDecltype` |
| `DependentDecltype` dep | I | C | data = ProfileId | §7.2 |
| `TypeOf` | O | S or S/C | aux = `TYPEOF_UNQUAL` \| `TYPEOF_TYPE` \| `AUX_PROFILE`, pairs [ExprId / QualType / ProfileId, underlying] | `__typeof__`, `typeof_unqual` (GNU/C23 ext); non-dependent `typeof_unqual` strips every top-level qualifier (cv, `restrict`, address spaces, `_Atomic`; on arrays, strips cv/`restrict`/address spaces from element types recursively while keeping `_Atomic` on elements, via `TypeContext::typeof_unqual_strip`, WP-3735); a dependent `typeof_unqual(T)` is its own canonical dependent `TypeOf` node over `canonical(T)`, distinct from `T`, collapsing to the stripped type only once non-dependent, while `typeof(T)` still canonicalizes to `T` (WP-3736). Tests: `ext.gnu.typeof/unqual-qualifiers.cpp`, `ext.gnu.typeof/c23-typeof-unqual.c`, `ext.gnu.typeof/dependent-unqual-canonical.cpp` |
| `UnaryTransform` | I | S or S/C | aux = transform, pairs [base, result or 0] | `__underlying_type`, `__remove_cvref`, `__decay`, `__make_signed`, ... (clang builtins libc++ 19 uses when `__has_builtin` says so) |
| `Auto` | I | S or C | aux = keyword (auto, decltype(auto), `__auto_type`) \| pack bit, triples [deduced or 0, concept `DeclId` or 0, ArgListId or 0] | undeduced ⇒ canonical (placeholder, flag `UNDEDUCED`), constraint included; deduced ⇒ sugar for the deduced type |
| `DeducedTemplateSpecialization` | I | S or C | pairs [TemplateNameId, deduced or 0] | CTAD placeholder; when `deduced` is `None` (undeduced, flag `UNDEDUCED`) or `Some(QualType::DEPENDENT)` (deduced as dependent, flags `DEPENDENT` \| `INSTANTIATION_DEPENDENT`, no `UNDEDUCED`, matching clang `DeducedType::isDeduced`), canonicalizes to the `DeducedTemplateSpecialization` of `canonical_template_name(name)` with the same `deduced` (clang `ASTContext::getDeducedTemplateSpecializationType`, WP-3710) rather than collapsing to `QualType::DEPENDENT`; when `deduced` is any other `Some(d)`, canonicalizes to `canonical(d)`; `desugar_once` stops at `None` and `Some(QualType::DEPENDENT)`. Tests: `types_core::dependent_dtst_canonicalizes_per_template`, `dependent_ctad_canonical.rs`, `dcl.type.class.deduct/dependent-ctad-overload-redecl-run.cpp`, `dcl.type.class.deduct/dependent-ctad-redecl-mismatch.cpp`, `tests/mangle/dependent_ctad_decltype.cpp` |
| `Attributed` | I | S | aux = attribute kind (plus optional payload in high byte), pairs [modified, equivalent] | type attributes (nullability, `noderef`, calling conventions, reflection-synthesized alignment `TypeAttrKind::Aligned` whose high aux byte stores `log2(align) + 1`, WP-4401/WP-4402); canonical = canonical(equivalent); `Aligned` sugar is read by layout (`Ast::layout_attributed_typedef` / `kiln_abi`) and preserved through template substitution, while keeping ordinary canonical identity, calling convention, and mangling |
| `Splice` dep | O | S or S/C | pairs [operand ExprId, designated QualType or 0] | P2996 `typename [: r :]` (*M6*); canonical = designated type, or a dependent node keyed by the operand's profile |
| `UnresolvedUsing` dep | D | C | data = `UnresolvedUsingTypename` `DeclId` | clang's `UnresolvedUsingType` (WP-179): the member type `x` of a dependent `using typename B<T>::x;`, one canonical node per declaration; prints as the declaration's name (scoped when desugared). The declaration's `ty` wraps it in keyword-less `Elaborated` sugar, as clang's type for the name as written |

Not represented (out of scope, rejected): `FunctionNoProto` (C only),
Objective-C, OpenCL pipes/samplers, matrices, HLSL, `BTFTagAttributed`,
`MacroQualified`, `CountAttributed`, SVE sizeless types (added as builtins
if `arm_sve.h` support is ever required).

### 5.4 Function types ([dcl.fct], [except.spec])
```rust
struct FuncProto {      // 20 bytes (field order: ret, params, info, exc, n_params, abis)
    ret: QualType,
    params: u32,        // start in type_lists (adjusted parameter types, [dcl.fct]/5)
    n_params: u16,
    info: FuncInfo,     // u32: variadic | ref_qual(2: none,&,&&) | this_quals(3: cvr)
                        //      | cc(4: default, preserve_most, vectorcall, ...) | noreturn | trailing_return
                        //      | no_caller_saved_registers (x86-64 only; clang ExtInfo bit)
                        // cc is canonical: a convention the target ignores (or that is the
                        // target default, e.g. sysv_abi/cdecl on Linux) is stored as default,
                        // so `void(*)()` and `void(*)() __attribute__((sysv_abi))` are one type
                        // (WP-808, spec/landed/codegen/WP-808.md).
                        //      | regparm(3: 0 = none, else N+1; x86-64 only)
                        //      | sme(9, bit 16: AArch64 SME attributes, WP-1426)
    exc: ExcSpec,       // u32: 3-bit tag + 29-bit operand
    abis: u16,          // the Swift parameter ABIs (WP-1745; in the padding, FuncInfo's
                        // second field): 0 = all ordinary, else 1 + an index into
                        // TypeContext::param_abis, one interned ParamAbi byte per
                        // parameter up to the last non-ordinary one (clang
                        // ExtParameterInfo). Part of the type's identity, so two
                        // types differing only in them are distinct, also canonically.
}
enum ExcSpec /* tag */ {
    None,                    // potentially throwing (no spec, noexcept(false), throw(T...) pre-17 canon)
    Nothrow,                 // canonical non-throwing
    NothrowAttr,             // GNU `__attribute__((nothrow))` (WP-186; Nothrow tag, operand 1; sugar, canonical Nothrow)
    DynamicNone,             // `throw()` as written   (sugar; canonical Nothrow from C++17, None before)
    BasicNoexcept,           // `noexcept` as written  (sugar; canonical Nothrow)
    NoexceptExpr(ExprId),    // `noexcept(e)`: sugar resolving to Nothrow/None, or dependent
    Dynamic(type list),      // `throw(A, B)` (C++98..14 only; not part of the type)
    DependentNoexcept(ProfileId), // canonical form of a value-dependent noexcept(e)
    Deferred(DeclId),        // Unevaluated (implicit/defaulted members) or Uninstantiated
                             // (specializations, [temp.inst]/14), told apart by the decl
}
```
- Calling conventions (WP-808, clang `SemaDeclAttr` / `SemaType`): a
  convention attribute applies to the function type, in declarator
  position or on the declaration (the declaration form rewrites the
  declared type). Overload resolution ignores the convention
  (`IsOverload`), so a redeclaration differing only in it is the same
  function: a different explicit convention is an error naming the first
  declaration's convention with the note at the first declaration; an
  implicit (default) later declaration inherits it. A convention is
  explicit when it is written, the target's default spelled out too
  (`sysv_abi` or `cdecl` on x86-64, `cdecl` on `AArch64`), and an
  ignored one (`stdcall` on x86-64) that warns and becomes the default
  (WP-1858, clang `getCallingConvAttributedType`): the written default
  is kept as `TypeView::Attributed` sugar of kind `CallingConv` around
  the function type (`TypeContext::attributed_cc`, the spelling's index
  into `CC_ATTR_SPELLINGS` in the node's upper aux byte), canonically
  the type without it, so `void () __attribute__((sysv_abi))` is the
  same type as `void ()` (overloading, `__is_same`, function-pointer
  identity, template arguments, mangling, the module image which
  exports the equivalent type) and prints as written.
  `Sema::merge_cc_noted` reads it (`Sema::cc_attributed`): `ms_abi`
  then `sysv_abi` is "function declared 'sysv_abi' here was previously
  declared 'ms_abi'", and a first explicit default is named rather than
  "without calling convention". A second, different convention on one
  declaration conflicts with a written default too. `regparm(N)` and
  `no_caller_saved_registers` merge the same way. A virtual override
  with a different convention is an error, also an implicitly declared
  one (WP-1103, spec/sema.md §4.7 *Implicit members*). Unsupported-on-target
  conventions warn (`-Wignored-attributes`) and are dropped. A
  variadic prototype cannot use `regcall`, `vectorcall`, `swiftcall` or
  `swiftasynccall` (clang `supportsVariadicCall`: "variadic function
  cannot use X calling convention", the attribute dropped; WP-1745).
  `swiftcall` / `swiftasynccall` lower as `swiftcc` / `swifttailcc` with
  the Swift argument lowering (spec/abi.md §8.33). Mangling follows
  clang: `ms_abi`, `swiftcall` and `swiftasynccall` are mangled
  (`U6ms_abi`, `U9swiftcall`, `U14swiftasynccall`); `regcall` prefixes
  the name with `__regcall3__`.
  `va_start` in an `ms_abi` function on a SysV target is an error
  (clang `checkVAStartABI`; `__builtin_ms_va_list` is not provided).
- `AArch64` SME keyword attributes (WP-1426, ACLE; clang
  `handleArmStateAttribute`, `kiln_sema/src/sme.rs`): `__arm_streaming`,
  `__arm_streaming_compatible`, `__arm_in`, `__arm_out`, `__arm_inout`,
  `__arm_preserves` (states `"za"`, `"zt0"`) and, at
  `-fclang-compat=20` and later, `__arm_agnostic("sme_za_state")` are
  keywords parsed wherever a C++11 attribute-specifier is; they apply to
  the function type only after a parameter clause (elsewhere: `cannot be
  applied to a declaration`, or `only applies to function types` on a
  non-function). `FuncInfo::sme` holds clang's `AAPCSBitmaskSME`: bit 0
  streaming, bit 1 streaming-compatible, bit 2 ZA-agnostic, ZA state at
  bit 3 and ZT0 state at bit 6 (1 in, 2 out, 3 inout, 4 preserves). The
  bits are part of type identity (no implicit conversion between
  `void()` and `void() __arm_streaming`); a redeclaration or an override
  with other bits is an error, checked before the calling convention. An
  explicit instantiation or specialization of a function template has
  the bits it writes in the type matched against the template's
  (WP-1792), as every function type attribute it writes
  (`AttrKind::is_fn_type_attr`; none is a declaration attribute there,
  WP-1843). The match adopts the template's calling convention and GNU
  `noreturn` only (clang `adjustCCAndNoReturn`): other
  `no_caller_saved_registers`, `regparm` or SME bits match no template.
  A specialization written with another convention is then merged as a
  redeclaration (`Sema::merge_cc_noted`: "function declared 'X' here was
  previously declared ...", noted at its own first declaration); so is an
  explicit specialization of a member function of a class template,
  matched with the member's convention; an explicit instantiation's
  written convention is ignored.
  Two streaming modes, or two states for ZA or ZT0, conflict. The
  declaration attributes `__arm_locally_streaming` and `__arm_new("za",
  "zt0")` apply to functions only (`cannot be applied to types` after a
  parameter clause); `__arm_new` of a state the type already has is an
  error. A definition that is streaming needs `sme`, ZA state `sme` and
  ZT0 state `sme2` (the function's features, `target` attribute
  included); a call to a streaming function needs `sme` in the caller, a
  call sharing ZA or ZT0 needs the caller to have that state, and a call
  sharing ZT0 but not ZA from a caller with ZA state is clang's
  not-yet-implemented spill error. In a streaming function with `sme` but
  not `sve`, SVE types are allowed. Mangling at `-fclang-compat=20` and
  later wraps the type as `11__SME_ATTRSI <function-type> Lj<bits>E E`;
  clang 19 does not mangle the bits. Codegen gives every definition,
  declaration and call the clang 19 string attributes
  (`"aarch64_pstate_sm_enabled"`, `"aarch64_pstate_sm_compatible"`,
  `"aarch64_pstate_sm_body"`, `"aarch64_{in,out,inout,preserves}_{za,zt0}"`,
  `"aarch64_za_state_agnostic"`), except `"aarch64_new_{za,zt0}"`, which
  only the definition of an `__arm_new` function carries (clang 19 and 22
  `SetLLVMFunctionAttributesForDefinition`; not its declarations nor the
  calls to it, WP-1826); kiln does not lower the mode switches itself,
  LLVM does. Off `AArch64` every keyword is `not supported on
  this target`.
- Canonicalization: params and return canonical; `trailing_return` cleared;
  `exc` canonical: from C++17 `Nothrow`/`None`/`DependentNoexcept`/
  `Deferred`; before C++17 the exception specification is not part of the
  type and the canonical form is `None` (clang's behavior).
- Before C++17 (`TypeOptions::noexcept_in_type` false; WP-751/756) a
  `Function` node built with a specification keeps it as written (it is
  sugar over the canonical, specification-free node) and the context
  records the hybrid prototype in `exc_protos`. `proto(q)` returns the
  prototype of the first function node in `q`'s sugar chain, so the
  declared entity's own type, a variable's declared pointer type and an
  `auto` copy of `&f` still say `noexcept`; `exc_pointee(q)` is the
  pointee of a pointer, reference or member pointer as written, which
  `noexcept(p())`, the call-can-throw analysis and codegen's `nounwind`
  on a call through `p` read. Everything that is type identity sees the
  canonical type: `is_same`, overloading (a second definition differing
  only in it is a redefinition), mangling (no `Do`: `PFvvE`), `typeid`
  and template arguments. A type template argument (explicit, deduced,
  or resugared from a call argument) is converted with
  `without_exc_sugar`, which yields the canonical type when the
  argument holds such a node, as clang's template arguments carry no
  specification. Redeclarations still compare the specifications
  ([except.spec]/5) through `exc_identity`, the C++17 canonical form in
  every mode.
- Before C++17 a conversion that initializes, assigns, passes or
  returns a pointer to function, reference to function or pointer to
  member function checks the specifications as written ([except.spec]/5
  in C++14; clang `CheckExceptionSpecCompatibility`; WP-769,
  `Sema::exc_spec_compat_error`, called from `conv::implicit_convert`
  after a standard conversion or reference binding in the contexts
  `Initialization`, `DirectInitialization`, `Assignment`, `Argument` and
  `Return`). The target's specification must allow every exception the
  source's allows: a target that may throw anything (not a `throw(...)`
  list), or a source that throws nothing, passes; a source that may
  throw anything, or a target that throws nothing, is the error "target
  exception specification is not superset of source"; for two
  `throw(...)` lists each source type (reference stripped) must be caught
  by a handler for some target type ([except.handle]/3: the same type, a
  public unambiguous base, a pointer converted by a derived-to-base or
  qualification conversion, or `void *`). Then a function type among the
  return and parameter types (or that one points or refers to) must have
  an equivalent specification on both sides (both non-throwing, both
  throw anything, or the same `throw(...)` set): "exception
  specifications of {return|argument} types differ". The error is at the
  start of the source expression; for an argument of a one-candidate
  call it is reported as such, not as "no matching function". Not
  checked: from C++17 (the specification is part of the type), under
  `-fno-exceptions`, for dependent or deferred specifications, for the
  second standard conversion of a user-defined conversion (a lambda's
  conversion function) and for casts.
- A specialization's `Deferred` specification is resolved when the
  specialization is named in any context, inside a template too, as
  long as its own type is not dependent (clang `ResolveExceptionSpec` on
  a `DeclRefExpr`): `decltype(&h<true>)` in a template body, template
  parameter type or default argument is `void (*)() noexcept`.
- `Deferred(D)` types are canonical and distinct per declaration. Sema
  resolves them (`resolve_exception_spec(D)`) before any comparison that
  depends on the specification and then re-points `D` and its
  redeclarations at a new, resolved type. Types are never patched in place
  (clang's `updateExceptionSpec` mutates; we cannot and need not).
- Calling conventions other than the target default only arise through
  attributes (`Attributed` sugar over a `Function` whose `cc` differs).
- `noreturn` is GNU `noreturn` (`__attribute__((noreturn))`,
  `[[gnu::noreturn]]`; not `[[noreturn]]` or `_Noreturn`), a function type
  attribute as in clang (WP-700): written on a declarator it sets the bit on
  the declared function type or on the function type a pointer, reference
  or member pointer designates, and on a lambda's call operator. That
  holds wherever the declarator carries it: after a `*`, after a grouping
  `(` (`void (__attribute__((noreturn)) *fp)(int)`), and in a type-id
  (`using F = void (*__attribute__((noreturn)))(int)`; WP-708).
  Redeclarations and explicit specializations/instantiations of a function
  merge it (clang `MergeFunctionDecl`, `adjustCCAndNoReturn`); a function
  pointer conversion may drop it but never add it (clang
  `IsFunctionConversion`); a call through a `noreturn` function type ends
  control flow. Mangling ignores it.
  Adding the bit is a pure addition (WP-748/749): the rebuilt type keeps
  the exception specification (a dependent `noexcept(B)` included), the
  cv and ref qualifiers and the ellipsis, and steps through sugar
  (typedefs, `Attributed`, `Paren`) one level at a time rather than
  through the canonical type, so a typedef'd function type keeps its
  written specification. Template instantiation keeps it (clang
  `TransformFunctionProtoType` keeps `ExtInfo`): a member function of a
  class template declared `noreturn` is `noreturn` in every
  specialization, its type and RTTI name (`PDoFvvE`) included.

## 6. Flags
`TypeFlags` (u8), computed at construction as the union over operands plus
the node's own contribution:

| bit | meaning |
|---|---|
| `DEPENDENT` | dependent type [temp.dep.type] |
| `INSTANTIATION_DEPENDENT` | mentions a template parameter somewhere (incl. inside a non-dependent `decltype`) |
| `VARIABLY_MODIFIED` | contains a VLA |
| `UNEXPANDED_PACK` | contains an unexpanded parameter pack |
| `CONTAINS_ERROR` | built from an `Error` type or a recovery expression |
| `UNDEDUCED` | contains an undeduced placeholder (`auto`, CTAD) |
| `SUGAR` | `canon[t] != t` |
| (reserved) | |

Canonical and sugar nodes for the same type have the same flags except
`SUGAR` and, for `Decltype`/`TypeOf`, `INSTANTIATION_DEPENDENT`.

## 7. Interning (hash-consing)
### 7.1 The table
Construction functions (`pointer_to`, `lvalue_ref_to`, `array_of`,
`function`, `elaborated`, ...) compute a structural key `(kind, aux, data,
side-record words)` over operands that are already ids, hash it (FxHash,
as `kiln_lex::Interner`), and probe `intern`. On a miss they push the node
(and side record), compute its canonical type by building the canonical
node from the canonical operands (which recursively interns), and insert.
A hit returns the existing id. Because operands are ids, keys are a few
words and hashing is O(1) per node; building a type of depth d costs d
probes in the worst case and 1 in the common case.

`InternTable` stores only `TypeId`s; keys are re-read from the arenas on
probe, so no key is stored twice. The natural implementation is
`hashbrown::HashTable<TypeId>` (≈ 5 B per entry at 7/8 load); the
std-only fallback is `HashMap<u64 /*hash*/, TypeId>` with collisions
chained through a `next_same_hash: Vec<TypeId>` (≈ 18–22 B per entry).
See open question T1.

The hash is FxHash with its high half folded into its low half
(`h ^ (h >> 32)`, `intern::fx_hash`). FxHash multiplies last, so low bit
`k` of the raw hash depends only on bits `0..=k` of the last word mixed
in; the table buckets by the low bits, and a two-`u32` payload hashed as
one 64-bit word (an elaborated type's `[nns, named]`) would otherwise put
every key that differs only in its second `u32` in one probe chain
(WP-313: libc++ `experimental/simd` spent most of its instantiation time
there). The table is never iterated, so the hash is not observable.

Kinds marked **D** and **O** in §5 never go through the table: the
declaration (or the occurrence) creates the node and keeps its id.

### 7.2 Dependent types and expressions ([temp.over.link])
Redeclaration matching of templates compares canonical types, so the
canonical form of a dependent type must identify *equivalent* types:
- template type parameters canonicalize to `CanonTemplateTypeParm(depth,
  index, pack)`; names and declarations are sugar;
- `DependentName`/`DependentTemplateSpecialization` canonicalize their
  nested-name-specifier (§8.2) and keep the `Symbol`; the `typename`
  keyword is sugar;
- dependent template specializations use the canonical `TemplateName`
  and the canonical argument list (§8);
- types containing an expression (`DependentSizedArray`, `DependentVector`,
  `DependentAddrSpace`,
  `DependentBitInt`, `DependentDecltype`, `noexcept(expr)`, `Splice`, and
  `PackIndexing` with a dependent index) canonicalize the expression to a
  **`ProfileId`**: the interned sequence of `u32` words produced by
  `profile_expr(&Ast, e)` (a pre-order walk emitting node kind, operator,
  canonical types of type operands, first `DeclId`s of non-dependent
  referenced declarations, `(depth, index)` of template parameters,
  literal values and unresolved names; `ImplicitCast` and `ConstantExpr`
  wrappers are skipped, parentheses are kept because [temp.over.link]/5
  is ODR-, i.e. token-based). A designated initializer list with a
  preserved syntactic form profiles its written clauses, including
  designators and explicit braces (WP-4552). Two expressions are
  equivalent iff their profiles are equal; functionally-equivalent-but-not-equivalent
  expressions are ill-formed NDR and are not diagnosed (as clang).
  The canonical node keeps the first expression seen for printing.
- a concept-id's or type-constraint's non-dependent expression for a
  non-type parameter (`requires C<T, 1>`, `C<1> T`, `void f(C<1> auto)`) is an
  `Expr` argument whose profile holds the constant it converts to
  (`TypeContext::converted_expr_arg`): it prints, mangles and substitutes
  as written, and `canonical_arg` gives the `Value`. So two heads that
  write `C<T, 1>` are equivalent, and so are `C<T, 1>` and `C<T, 2 - 1>`:
  by the letter of [temp.over.link]/6 those are functionally equivalent
  but not equivalent; clang and GCC compare the converted arguments, and
  kiln follows them. `C<T, 1>` and `C<T, 1L>` differ for an `auto`
  parameter. An argument whose parameter's type depends on a dependent
  argument before it (`C<T, T, 1>`) compares by its own profile, and a
  dependent argument always does (WP-6030;
  `temp.over.link/constant-concept-argument-*.cpp`).
  Limit (WP-6092): such a template declared with two spellings of one
  constant is ill-formed, no diagnostic required ([temp.over.link]), and
  its symbol follows the first declaration, where clang's follows the
  latest one at the first use. For `requires S<T, 1> int g(T);` defined
  with `requires S<T, 2 - 1>`, `g(0)` is
  `_Z1gIiQ1SIT_Li1EEEiS0_` in kiln and
  `_Z1gIiQ1SIT_XmiLi2ELi1EEEEiS0_` in clang, so an object from clang and
  one from kiln do not link for this pair;
- a placeholder type (`C<1> auto f(T)`, `C<1> auto v`, the type of the
  parameter in `template <C<1> auto V>`) keeps each expression of its
  type-constraint with the expression's own profile and no value
  (`Sema::placeholder_args_as_written`). `C<1> auto f(T)` is one template
  when it is written twice, and `C<1> auto f(T)` and `C<2 - 1> auto f(T)`
  are two, which their mangled names tell apart. Clang does the same; GCC
  takes them for one. The canonical type holds only the profile, so
  `Sema::placeholder_args_of` of its list gives the first expression of the
  unit that has it. A check therefore reads the list of the declared type
  itself (`Sema::written_placeholder_args`), which holds the expression this
  placeholder is written with, and converts it when the type is deduced:
  the errors and rows are at its position, and the `__builtin_LINE()` of
  `C<__builtin_LINE()> auto v` has the value of its own line (tests
  `temp.param/p4-type-constraint-argument-repeated*.cpp`,
  `written_refs/type-constraint-argument-repeated.cpp`;
  `a_placeholder_of_a_replayed_module_reads_its_own_line`). In a template-head, two
  parameters `C<1> auto V` and `C<2 - 1> auto V` are one: their types
  compare as `auto` (`TypeContext::same_auto_but_constraint`, clang's
  `getUnconstrainedType`), and the constraint that each adds to the head
  compares by value, as above. The constraint of `C<1> decltype(auto) V`,
  `C<1> auto *V` or `C<1> auto &V` is only in the type, so these compare
  by the expression; clang supports none of the three (WP-6030);
- After substitution in an instantiation, the same constructors run on
  the substituted operands and produce non-dependent canonical types; no
  separate "dependent to concrete" mapping exists.
- **Kept bounds (WP-2720).** An array bound whose value is known but
  whose expression is instantiation-dependent (`char[sizeof(sizeof(f(T())))]`:
  not value-dependent, but it names `T`) builds a `ConstantArray` that
  keeps the expression in `size_expr` (sema `kept_array_bound`, as
  clang's `getConstantArrayType` keeps a `SizeExpr` only when it is
  instantiation-dependent; any other bound builds `None`, at no cost).
  The node is `INSTANTIATION_DEPENDENT` (and `UNEXPANDED_PACK` when the
  bound names an unexpanded pack, recorded by `note_pack_bound`, so
  `char[sizeof(sizeof(Ts))]...` is a pack expansion), so substitution
  visits it: the expression is substituted and the array rebuilt, so an
  ill-formed bound is a deduction failure ([temp.deduct.general]/7) or,
  in an instantiation, a diagnosed error; its value is the original's.
  The expression, and through it the names and found sets recorded in
  it (spec/ast.md §18.12), stay reachable from the type.
  The canonical type is the plain `ConstantArray` of the value, without
  the expression, as in clang: two declarations whose bounds differ
  only in such an expression, or that write the value itself
  (`char(*)[8]`), declare the same template. [temp.over.link]/5 makes
  the expressions' equivalence decide, and two that are functionally
  equivalent but not equivalent are ill-formed, no diagnostic required
  ([temp.over.link]/7); kiln, like clang 19 and 22, does not diagnose
  them. Deviation: kiln substitutes the first declaration's bound,
  clang the latest one's (the declaration lookup found). A
  *value-dependent* bound stays a `DependentSizedArray` profiled as
  above, so `char[sizeof(f(T()))]` and `char[sizeof(g(T()))]` are two
  templates. An array parameter adjusted to a pointer keeps a
  kept or value-dependent outermost bound in `Decayed` sugar (§5.3).
- **Written bounds (WP-3015).** Every constant bound a declarator
  writes is kept in `size_expr` of the sugar node, also one that is
  not instantiation-dependent (`int arr[f(2)]`, `sizeof(int[f(13)])`,
  `int (&x)[f(19)]`, a member `int m[f(4)]`, the inner bound of
  `new int[n][f(3)]`): the declaration's written type, the type operand
  of `sizeof`, a cast or `new` hold it, so a walk from them reaches the
  expression and every call written in it, as clang's `TypeLoc` does
  (clang drops a non-dependent `SizeExpr` from `ConstantArrayType` and
  keeps it in `ArrayTypeLoc`; kiln has no type locations, and a sugar
  node is the one place every holder of a written type already
  reaches). The canonical type is unchanged, so `int[f(2)]` and
  `int[2]` are one type; the sugar node costs one interned type per
  written bound (the expression was already built). Only an
  instantiation-dependent bound is marked (`TypeContext::note_inst_bound`,
  carried in the PCH snapshot; `inst_bound(&a)` reads it): a bound that is
  not adds no flag, so substitution does not visit the type for it, and
  a module image writes it as a `WrittenArray` type record, the bound's
  expression section beside the value (WP-3102; the importer builds the
  section and keeps it as `size_expr`, never evaluating it; a bound no
  section can hold is written as the value alone, as before).
  Substitution keeps a written bound it does not change (`T a[f(5)]`
  instantiated keeps the pattern's `f(5)`, no new expression); a bound
  it substitutes, dependent (`T a[N]`, `T a[sizeof(T::s())]`) or kept
  as instantiation-dependent (`char a[sizeof(sizeof(T::s()))]`), keeps
  the substituted expression as `size_expr` (WP-3580; clang's
  instance `ArrayTypeLoc`): one interned sugar node per distinct
  substituted bound, no expression beyond the one substitution built.
  It holds for every declarator substitution rebuilds (a member, a
  variable, a parameter's declared type and its `Decayed` sugar, a
  type operand) and for the current-instantiation rebuild. A variable
  length array folded to a constant one (`check_vla_var`,
  `fold_vla_dims`) keeps its bound expression as `size_expr` too. An array
  parameter adjusted to a pointer keeps its written bound as `Decayed` sugar, whether the bound is
  instantiation-dependent or not, a call or a literal (`int a[f(2)]`,
  `int a[3]`; WP-3101, clang's `DecayedType`): the parameter's type and
  the function's type hold it, so `written_exprs` reaches it, while
  the canonical type is the pointer's (mangling, overloading and
  redeclaration are unchanged) and it prints as the pointer. An
  incomplete array has no bound to keep; a variable length array's
  bound is not kept on the adjusted type (the `ParmVar`'s original type
  has it, which is what C's evaluation of the bound at function entry
  reads; a variable length array is a distinct type at each writing,
  so the sugar would make every such function type distinct). The
  expressions written in a type are
  listed by
  `TypeContext::written_exprs` (§8.4).

**Landed (WP-116).** The profiler is `kiln_ast::types::profile_expr`
(`crates/kiln_ast/src/types/profile_expr.rs`), modelled on clang's
`StmtProfiler` with `Canonical = true`. API on `Ast`:
- `profile_expr(&mut self, e) -> ProfileId` interns `e`'s profile with
  the type flags of `e`'s dependence; `profile_expr_with(e, flags)` takes
  the flags explicitly; `expr_profile_words(&self, e) -> Vec<u32>` and
  `exprs_equivalent(&self, a, b) -> bool` compare without interning.
- `kiln_ast::types::deps_type_flags(ExprDeps) -> TypeFlags` is the single
  dependence-to-flags mapping (`DEPENDENT_INSTANTIATION` for type or value
  dependence, `INSTANTIATION_DEPENDENT`, `UNEXPANDED_PACK`).
- `Builder::template_arg_expr` and sema's `dependent_profile` now intern
  the real profile, not the old one-word `[expr id]` stub. Equivalent
  dependent template arguments, array bounds, `decltype` operands and
  `noexcept` operands therefore canonicalize alike.

Encoding (prefix-free, so equal word sequences mean equal trees):
- every node starts with a tag word `(kind + 1) | detail << 8`, where the
  detail is the operator, trait or cast kind. It is never 0, and the
  word `NONE = 0` marks an absent optional operand;
- each kind has a fixed operand layout, and lists carry a length prefix;
- types are canonical `QualType` words. NNS, argument lists and template
  names are their canonical ids, which already embed nested profiles;
- declaration references:
  - template parameters are `(depth, index, pack)`, plus the canonical
    type for a non-type parameter; a top-level placeholder's
    type-constraint is not part of it (`C auto V` profiles as `auto V`,
    [temp.over.link]/6.2, clang's `getUnconstrainedType`; WP-792);
  - `ParmVar` is `(index, pack, in-requires-body, canonical type)`, like
    the Itanium mangling. A requires-expression's parameters are a
    separate scope;
  - any other declaration is its first declaration;
  - a `DeclRefExpr`/`MemberExpr`'s written template arguments are
    profiled only when they are dependent or the referenced declaration
    is itself a function or variable template: a non-dependent list
    naming a specialization is implied by it (`mag<1>` in two spellings
    of a requires-clause is one specialization; WP-792);
- unresolved names (`UnresolvedLookup`, `CXXDependentScopeMemberExpr`,
  `DependentScopeDeclRef`) are `(qualifier, name, explicit args)`. The
  lookup result is not part of the profile. Explicit args are their
  canonical list word, except that a list holding a non-dependent
  expression argument (canonical only by identity) is profiled per
  argument, each expression by its own profile, so the two spellings of
  `C::template g<1>()` in a declaration and its out-of-line definition
  agree (`push_args`, WP-1169). A member access on an
  explicit object of dependent type profiles its qualifier as spelled,
  each level by name (`spelled_nns_words`; a template-id or splice level
  keeps its canonical word), as clang keeps an identifier
  nested-name-specifier there: `t.A::f()` with `using A = P`,
  `t.P::f()` and `t.ns::P::f()` are not equivalent (WP-1029, spec/abi.md
  §8.15);
- literals are their value plus canonical type;
- a reflect-expression (`^^x`) is its value (an interned reflection id)
  once known. A dependent one profiles its operand structurally, so
  `C<^^T*>` written in two templates is equivalent (WP-776 for `^^T`,
  WP-821 for the rest; GCC 16.1 agrees):
  - a dependent qualified name (`^^T::x`, `^^A<T>::x`) is that name's
    profile (an unresolved name, below);
  - a type is its canonical type, except that a top-level alias (a
    typedef-name or an alias template specialization, under
    elaboration, `using` and paren sugar only, with no qualifiers of
    its own) is the alias: its first declaration, or its canonical
    template name and canonical arguments. A type reflection keeps that
    alias ([meta.reflection], `Ast::reflection_type`), so `^^AT<T>` and
    `^^A<T>` stay distinct;
  - a template (`^^TT` of a template template parameter, a dependent
    template name) is its canonical template name plus the qualifier;
  - a declaration follows the declaration rules above, plus its written
    template arguments by the `DeclRefExpr` rule;
- a splice expression (`[: R :]`, `[: R :]<A...>`, `b.[: R :]`,
  `p->[: R :]`) is `(form, explicit args)` then the operand's profile,
  then the object expression's for a member splice; the form tells the
  plain, `.` and `->` spellings apart. So the same dependent splice
  written in two declarations or two atoms is equivalent (WP-869; GCC
  16.1 agrees on redeclarations and subsumption). A type splice
  (`typename [: R :]`) is a type canonicalized by its operand's profile
  (`splice_type`), so it needs no rule here;
- transparent nodes: `ImplicitCastExpr`, `ConstantExpr`,
  `MaterializeTemporaryExpr`, `CXXBindTemporaryExpr`, `ExprWithCleanups`.
  `SubstNonTypeTemplateParmExpr` profiles as its replacement. `ParenExpr`
  is kept;
- *unique* kinds are `[UNIQUE | kind, expr id]` and equal only
  themselves. They cover lambdas, statement-expressions, recovery
  expressions, coroutine operators, and any kind with no
  equivalence rule. The match is
  exhaustive, so a new `ExprKind` must choose a rule.

The walk runs on an explicit work stack with no recursion (tested at 200k
nesting). Its buffers live on `TypeContext` (`profile_scratch`), so
profiling allocates only while those buffers grow. Tests:
`crates/kiln_ast/tests/profile_expr.rs`.

## 8. Names inside types
### 8.1 `TemplateNameId(u32)`
Interned: `Template(DeclId)` (canonical: the first decl of the template),
`Qualified(NnsId, TemplateNameId, template_kw)` sugar,
`Dependent(NnsId, Symbol | OverloadedOperator)`,
`TemplateTemplateParm` (sugar = decl; canonical = `(depth, index, pack)`),
`SubstTemplateTemplateParm(param, replacement)` sugar,
`SubstTemplateTemplateParmPack(param, ArgListId)`, `Using(UsingShadow,
TemplateNameId)` sugar, `Overloaded(Vec<DeclId>)` (an unresolved set),
`Splice(ExprId)` (*M6*). Each entry stores its canonical name, so
`canonical_template_name` is O(1).

### 8.2 `NnsId(u32)` — nested-name-specifiers
Interned prefix chains: `Global` (`::`), `Namespace(prefix, DeclId)`,
`NamespaceAlias(prefix, DeclId)` (sugar), `Type(prefix, QualType)` (`T::`,
`vector<int>::`; the `template` keyword is a bit), `Identifier(prefix,
Symbol)` (dependent `T::x::`), `Splice(ExprId)` (*M6* `[: r :]::`).
Canonical: aliases resolved, types canonical, redundant prefixes of
non-dependent entities dropped (the entity determines the scope).

### 8.3 Template arguments and `ArgListId`
```rust
pub struct TemplateArg { kind: ArgKind /*u8*/, a: u32, b: u32 }  // 12 bytes
enum ArgKind {
    Type,            // a = QualType
    Value,           // a = parameter type QualType, b = ConstValueId  (all non-type args once evaluated:
                     //    integral, enum, pointer/reference to entity, nullptr, member pointer,
                     //    floating, class-type structural value, std::meta::info)
    Template,        // a = TemplateNameId
    TemplateExpansion, // a = TemplateNameId, b = num_expansions + 1 or 0
    Expr,            // a = ExprId: value-dependent or not-yet-converted argument (sugar/dependent)
    Pack,            // a = ArgListId (an expanded pack)
    Null,            // not yet deduced (deduction scratch only; never stored in a canonical list)
}
pub struct ArgListId(NonZeroU32);   // interned list of TemplateArg
```
- Clang's separate Integral/Declaration/NullPtr/StructuralValue kinds
  collapse into `Value` because `ConstValueId`s are interned (spec/ast.md
  §9): equal values have equal ids, so canonical argument equality is
  word equality.
- A canonical list has canonical types, canonical template names, `Value`
  instead of non-dependent `Expr`, and dependent `Expr`s replaced by
  `Expr` of the canonical *profile* (encoded as `a = ProfileId`, `b = 1`).
  `canonical_args(ArgListId)` is cached per list (side vector), so it is
  O(1) after the first call.
- The specialization key of every template is `(first DeclId of the
  template, canonical ArgListId)`: an 8-byte key into one global map
  (spec/ast.md §8).

### 8.4 Expressions written in a type (WP-3015)
`TypeContext::written_exprs(q, &mut out)` appends the root of every
expression written in type `q` (clang's `TypeLoc` children; kiln keeps
them in type sugar), in pre-order over the type's structure: a
constant array's written bound (§7.2 "Written bounds"), a dependent or
variable array's bound (not `[*]`'s shared one), a `_BitInt`'s written
width expression (`BitInt::width_expr`, WP-3784; `DependentBitInt`,
WP-3736), a vector's written size/count attribute argument
(`Vector::size_expr`, WP-3784; `DependentVector`), the operand of
`decltype(e)`, `typeof(e)` and a function type's `noexcept(e)`, a pack
index, a splice, a dependent address space, and every expression argument
of a template-id in it. It descends into the types
`q` is written of: elements, pointees, referees, a member pointer's
class, return and parameter types, qualifiers' types, template-id type
arguments and packs, a type-constraint's arguments, a pack expansion's
pattern, an attributed type's modified type, `typeof(type)`, an
adjusted parameter's declared array type (`Decayed`). It does not enter
what a name denotes (a typedef's, alias's or using-declaration's type,
a class, a deduced or substituted type: those were written elsewhere)
nor a canonical profile (§7.2: its expression is the first
declaration's). `written_arg_exprs(args, &mut out)` is the same over a
template argument list, for the arguments as written of a
specialization (spec/ast.md §8.3), and `written_nns_exprs(n, &mut out)`
walks nested-name-specifiers (WP-3784). Each expression's subexpressions are
`ExprArena::children`'s. The dump walks (`kiln_ast::dump::written_exprs`,
`for_each_written_expr`) stay clang's dump, which prints no `TypeLoc`
and no written template arguments: a client wanting every expression
of a declaration walks it through `Ast::decl_written_exprs(d, &mut out)`
(and an expression's type/qualifier/template-argument/destructor operands
through `Ast::expr_written_exprs(e, &mut out)`, spec/ast.md §5.11).

A variable whose type its initializer deduced from a placeholder
(`auto v = w;`, `decltype(auto)`, `auto &`, `const auto *`, a structured
binding declaration, an init-capture, a range-`for` variable;
[dcl.type.auto.deduct]) has a deduced type, not a written one: kiln
keeps no `auto` sugar over it (the type is the deduced type with the
sugar it came with, so it prints as clang's does), and records the
placeholder in its `VarSpec` instead (`VarSpec::placeholder() ->
VarPlaceholder`: `None`, `Auto`, `DecltypeAuto`, `GnuAutoType`; bits
14-15, 0 bytes; spec/ast.md §4 `VarData`; WP-3583). `decl_written_exprs`
stops there: it appends nothing for such a variable, nor for a
structured binding (`Binding`, whose type is its element's), where
`written_exprs` on the type alone would reach the expressions written
in the initializer's type (`w`'s `decltype(make(x))` for `auto v = w;`).
A class template placeholder (CTAD) is no kind: its
`DeducedTemplateSpecialization` sugar stays in the type. A pattern's
variable whose initializer is dependent has the kind too, its type the
dependent `auto` ([temp.dep.expr]/3); its instance deduces again. The
kind is set when the initializer is attached, so a placeholder-typed
variable read before that has `None`. Expressions written in the
declarator around a deduced placeholder (`auto (*p)[f(1)] = &a;`, a
type-constraint's arguments `C<f(1)> auto v = w;`, or a constrained
deduced return `C<f(1)> auto g() { return 0; }`) are kept on
`ColdDeclData::written_decl_type` (`DeclArena::written_decl_type(d) ->
Option<QualType>`, WP-3640, WP-4805) serves two holders: (1) placeholder-deduced
variables and functions (sugar and placeholder included), recorded only when the
deduced part contains at least one written expression (so plain `auto v = w;`
and `auto f()` cost zero bytes), and (2) dependent exception-declarations
(`VarSpec::is_exception_var()`) whose written type is an array or function type
before `[except.handle]/2` decay to pointer (WP-4805), so template substitution
re-checks the undecayed array/function type (`[dcl.array]/1`,
`[except.handle]/2`) and records written-ref occurrences on it.
`decl_written_exprs` walks `written_decl_type` for a deduced variable when
present, and for a function whose return type was deduced from a placeholder
(`FnSpec::return_deduced()`, WP-3641) walks its written return type first when
present, then its parameter types and `noexcept(e)` operand, never its deduced
return type. Template instantiations substitute `written_decl_type` along with
the declared type (and re-decay exception-declarations after substituting their
undecayed written type). PCH `FORMAT_VERSION` 188, `IMAGE_VERSION` 102 (the
image carries `written_decl_type` in its `written_decls` section; 187/101
carried `VarSpec::placeholder`). Tests:
`crates/kiln_parse/tests/written_bounds.rs`
`a_deduced_variable_writes_no_expression`,
`a_structured_binding_writes_no_expression`,
`an_instantiated_deduced_variable`,
`a_deduced_return_writes_no_expression`,
`a_deduced_return_keeps_parameter_and_noexcept_exprs`,
`a_written_trailing_return_keeps_its_expression`,
`a_lambda_deduced_return_keeps_parameter_exprs`,
`a_deduced_return_template_pattern_and_specialization`,
`a_deduced_declarator_bound_is_kept`,
`a_constrained_placeholder_var_keeps_its_arguments`,
`a_constrained_deduced_return_keeps_its_arguments`,
`a_deduced_placeholder_in_template_keeps_substituted_exprs`;
`crates/kiln_parse/tests/written_args_image.rs`
`written_arguments_and_bounds_survive_the_module_image`,
`written_arguments_and_bounds_survive_the_pch_snapshot`.

## 9. Memory accounting
`TypeContext::memory() -> MemReport` with one row per arena: element
count, `len * size_of`, and `capacity * size_of` (what is actually held),
plus the intern table's allocation. `MemReport` is the type shared by all
of kiln_ast (spec/ast.md §2.3). The bench records `types.bytes` and
`types.count` per TU; regressions are tracked like the Oven counters.

## 10. Serialization (sketch, *M4* modules/PCH)
All arenas are vectors of fixed-size little-endian `u32` words; a TU's
types serialize by writing them with a header of counts. Ids are
TU-local: importing a module either copies its types into the importer's
context through the constructors (re-interning; correct by construction)
or, later, maps id ranges (clang's per-module base offsets). Builtin ids
1..=63 are identical in every context, which makes most remaps trivial.
`Symbol`s and `DeclId`s inside payloads are remapped by the same pass.

## 11. Layout hooks
Layout is target knowledge and belongs to `kiln_abi`, which depends on
`kiln_ast`; the AST only stores results.
```rust
pub struct TargetTypes {   // filled by kiln_abi::target(triple); stored in TypeContext
    pub size_align: [(u16 /*bytes*/, u16 /*align*/); 48], // per builtin id 1..=47 (0 unused)
    pub char_signed: bool, pub wchar_signed: bool, pub long_double: FloatFormat,
    pub size_t: TypeId, pub ptrdiff_t: TypeId, pub intptr_t: TypeId, pub pointer_bytes: u8,
    pub max_atomic_inline_bytes: u8, pub bit_int_max_align_bits: u16,
}
pub struct RecordLayout {             // Itanium [class] layout, all offsets from the object start
    pub size: u64, pub align: u32, pub preferred_align: u32,
    pub data_size: u64,               // dsize: tail padding reusable by derived classes
    pub nv_size: u64, pub nv_align: u32,
    pub fields: Box<[u64]>,           // bit offset per FieldDecl, in declaration order
    pub bases: Box<[(DeclId, u64)]>,  // direct non-virtual bases, byte offsets
    pub vbases: Box<[(DeclId, u64)]>, // all virtual bases (complete-object offsets)
    pub vptr: Option<u64>, pub primary_base: Option<(DeclId, bool /*virtual*/)>,
}
pub struct LayoutCache { /* FxHashMap<DeclId /*first decl*/, Box<RecordLayout>> */ }
```
- `Ast::layouts` is a write-once cache keyed by the class's first
  declaration. Every consumer (sema for `sizeof`/`alignof`/offsets,
  `SemaBridge::ensure_layout`, codegen) goes through
  `kiln_abi::ensure_layout(&mut Ast, record, &Target) -> &RecordLayout`,
  which lays out the class and every class it contains by value the
  first time one is needed and inserts each layout not yet cached;
  `kiln_abi::record_layout(&Ast, record, &Target) -> RecordLayout`
  computes without caching (tests, the layout dump). Inserting twice is a
  `debug_assert!` failure. Vtable layouts follow the same pattern in
  `Ast::vtables` (`kiln_abi::vtable::ensure_vtable`, sema-class.md §3.5).
- `size_align(q)` for non-record types is computed (not cached) by kiln_abi
  from `TargetTypes` (arrays multiply, references are pointers, member
  pointers are 1 or 2 pointer words, etc.).
- kiln_sema therefore depends on kiln_abi (open question T4).

## 12. Printing
`TypePrinter` renders a `QualType` as clang 19's `QualType::getAsString`
does with the C++ `PrintingPolicy`, because diagnostics tests compare text
with clang's. Options (`PrintOptions`): `canonical` (print `canonical(q)`),
`desugar` (print `desugar_top(q)`, the AST dump's second string),
`full_scope` (qualify every name; default for canonical, off for sugar,
which prints as written), `suppress_tag` (omit written `struct`/`enum`
keywords), `c_policy` (clang's default C policy: `_Bool`, tag keywords),
`no_parens` (print `ParenType` as its inner type) and `split_closers`
(clang's `SplitTemplateClosers`: `P<P<int> >`; the layout dump).
`write_arg_list_c` prints a specialization's arguments under the C policy
(canonical, scoped, keywords, split closers) for the layout dump. Presets: `SUGARED`, `CANONICAL` (canonical + full scope),
`DESUGARED`. Declaration names, expressions and constant values come from
the caller through the `TypeNames` trait (implemented by `Ast`); `RawNames`
prints placeholders for AST-less use. Entry points: `print_type`,
`write_type`, `aka` (the ` (aka 'U')` string or `None`) and `dump_strings`
(the `'T'`/`'T':'U'` pair).

Algorithm (clang's `TypePrinter`, declarator inside-out): `print(q, inner)`
where `inner` is the declarator text so far (empty at the top):
- leaf kinds print `quals name` then `" " + inner` if `inner` is non-empty;
  qualifiers print in the order `const volatile __restrict`, **before** a
  leaf (`const int`) and **after** a `*`/`&` (`int *const`);
- `Pointer(p)`: `print(p, "*" + quals + inner)`, wrapping `( )` around the
  new inner when `p` is an array or function (`int (*)[3]`, `int (*)(int)`);
  a space separates the pointee from `*` (`int *`, `char **`);
- `LValueRef`/`RValueRef`: same with `&`/`&&`; `MemberPointer`: `C::*`;
- arrays: `print(elem, inner + "[N]")` (`int[3]`, `int[]`, `int[N]` when
  the size expression is printed, `char *[3]`);
- functions: `print(ret, inner + "(params)" + suffix)` where params are
  printed with `, ` (variadic adds `, ...`; no params is `()`), and suffix
  is ` const`, ` volatile`, ` &`/` &&`, then ` noexcept`, ` noexcept(expr)`,
  ` throw()`, ` throw(A)` as spelled; trailing return types print
  `auto (params) -> R`;
- names: records/enums/typedefs print their (optionally scoped) name, with
  template arguments `<int, 2>` (no space before `>>`; values printed per
  spec/ast.md §9.3; a written expression argument naming a declaration
  prints its qualifier as written, `H<ns::U1>`, `G<ns::e2::X>`, clang
  `VisitDeclRefExpr`, WP-186,
  `tests/conformance/temp.arg.nontype/enum-arg-printing-qualified.cpp`); unnamed classes print `(unnamed struct at F:L:C)`,
  anonymous `(anonymous struct at F:L:C)`, closures `(lambda at F:L:C)`,
  the anonymous namespace `(anonymous namespace)`, where `F` is the file
  name as the driver names it in diagnostics;
- `CanonTemplateTypeParm` prints `type-parameter-D-I`; sugar parameters
  print their name; `PackExpansion` appends `...`; `DependentName` prints
  `typename T::type` (keyword only if written; a substituted `T::`,
  `T = ns::S`, prints its canonical replacement: scope suppressed with
  clang 19, `typename S::type`, fully scoped with clang 22,
  `typename ns::S::type`, `(anonymous namespace)::A::`,
  `ns::W<ns::S>::`; `TypeNames::scoped_subst_qualifier`, WP-3402); `Decltype` prints
  `decltype(expr)` with the expression printer; `Auto` prints `auto` /
  `decltype(auto)` / `C auto` when undeduced and the deduced type when
  deduced; `Atomic` `_Atomic(T)`; `BitInt` `_BitInt(N)`; `Vector`
  `__attribute__((__vector_size__(N * sizeof(T)))) T` and ext vectors
  `T __attribute__((ext_vector_type(N)))`; `Elaborated` prints its keyword
  and qualifier as written; `QualifiedArray` prints `const A`.

Diagnostics print `'T'` and add ` (aka 'U')` when `U` differs
textually from `T`. `U` is the type desugared for diagnostics (clang's
`desugarForDiagnostic`, `print_diag_desugared`): sugar is stripped down
to the first non-alias class template specialization, at the top and
inside every compound and template argument, and the result is printed
with `full_scope`, except that a specialization prints its template
name unqualified, as clang prints a `TemplateSpecializationType`. So
`'O::J<SA>'` is `(aka 'J<ns::S>')`, `'ns::K<ns::K<SA>>'` is
`(aka 'K<K<ns::S>>')` and `'KA'` for `using KA = ns::K<SA>` is
`(aka 'K<ns::S>')`, while a plain record argument such as `SA` prints
`ns::S` (WP-291; deviations, if any, are recorded in spec/diag.md §11).
A specialization named `nns::template J<A>` with a non-dependent `nns`
keeps its template name as `Qualified(nns, J, template_kw)` sugar, and
the keyword prints wherever the name prints unqualified, as clang's
`TemplateName::print` does: `'O::template J<SA>' (aka 'template
J<ns::S>')`. A template template argument written `nns template J`
prints as written (`Q<O::template J>`, `Q< ::O::template J>`); one
written without the keyword prints fully qualified (`Q<O::J>`,
`Q<ns::T2>` for `T2` found by a using-directive) (WP-300;
`tests/conformance/temp.names/template-keyword-qualified-printing.cpp`).

An undeduced or dependent-deduced CTAD placeholder
(`DeducedTemplateSpecialization` with `deduced` `None` or
`Some(QualType::DEPENDENT)`) prints with the spelling of the **first**
placeholder formed for its template in the translation unit (`N::A`, `A`,
`::A`, or the bare name of a deduction guide's declarator), because clang
uniques these types on the canonical template declaration. `TypeTable`
records that spelling in `first_dtst_names` (keyed by the canonical template
name; `note_dtst_spelling`) and the printer asks `dtst_display_name`. The
node keeps its written name; a concretely deduced placeholder prints the
deduced type. Dependent names and names that resolve to no template are not
recorded (WP-320, WP-3710; `tests/conformance/dcl.type.class.deduct/placeholder-spelling*.cpp`,
`crates/kiln_parse/tests/dependent_ctad_canonical.rs`).
A dependent type whose canonical form would name
`type-parameter-D-I` gets no `aka` (clang's `Desugar` keeps the
parameter's name, which the canonical printer cannot). The `aka` is
also given only when desugaring meets sugar that asks for one
(`should_aka`, clang's `ShouldAKA`): a typedef, alias template,
`decltype`, `typeof` or similar, at the top or inside a pointer or
reference pointee, an array element, a function's return or parameter
type, or a class template specialization's type argument. Elaborated,
`using`, parenthesized, attributed and deduced types, template
parameter substitutions and a non-alias specialization's own name do
not count, so a nested class written unqualified inside its class
(`'plain'` for `view<int>::plain`) has no `aka` (WP-287). A
`SubstTemplateTypeParm` with a non-dependent replacement prints the
canonical replacement scoped, as clang prints the bare `RecordType` of
a canonical template argument: `'view<int>::iterator<false>'`, not
`'iterator<false>'`; a dependent replacement (partial substitution)
prints as is. A pair of class
template specializations in a `%diff` argument prints the template diff
instead (spec/diag.md §6.1). An implicitly instantiated class template
specialization (the `Record` behind the sugar) prints its canonical
arguments without trailing defaults, as clang prints a
`ClassTemplateSpecializationDecl`: `pr<int, typename id<int>::type>`
is `'pr<int, typename id<int>::type>' (aka 'pr<int, int>')`, and an
instantiation note names `'X<int>'` for `X<I>`. An omitted argument is
always dropped; a written type argument equal to its substituted default
only where clang's structural `isSubstitutedDefaultArgument` agrees:
not when the default has an array or function declarator (`U = T[3]`),
collapses a reference through a parameter (`R = T &`, `T = int &&`) or
qualifies a reference argument (`R = const T`, `T = int &`), so
`Y<int &&, int &>` and `X<long, long[3]>` keep their written arguments
(`Sema::suppress_default_args`, WP-437). Representative goldens (each a unit test, checked against clang 19):

| type | prints |
|---|---|
| pointer to const int | `const int *` |
| const pointer to int | `int *const` |
| pointer to array of 3 int | `int (*)[3]` |
| array of 3 pointer to char | `char *[3]` |
| pointer to function (int) returning int | `int (*)(int)` |
| function returning pointer to function | `void (*(int))(char)` |
| pointer to that | `void (*(*)(int))(char)` |
| reference to array | `int (&)[3]` |
| member function pointer | `void (S::*)(int) const &` |
| member data pointer | `int S::*` |
| noexcept function | `void () noexcept` |
| variadic | `int (const char *, ...)` |
| typedef to const array | `const Arr` (canonical `const int[3]`) |
| `std::nullptr_t` | `std::nullptr_t` |
| `_BitInt(13)` unsigned | `unsigned _BitInt(13)` |

### 12.1 Which printer is which; keys (WP-2477, WP-2545)

Three printers name types, and only one is a key:

- **The diagnostic printer** (`DiagNames`, `kiln_sema`'s names, the
  `aka`): clang's text at the `-fclang-compat` level, for diagnostics
  and anything compared with clang's output. It prints distinct types
  alike wherever clang does, and so is never a key:
  - A null pointer template argument prints `nullptr` without its type
    (clang `TemplateArgument::print` of a `NullPtr` argument), so the
    canonical `S<(int *)nullptr>` and `S<(char *)nullptr>` of `template
    <auto P> struct S` both print `S<nullptr>` (an instantiation note, a
    failed requirement, `-ast-print`). Written sugar keeps the written
    expression: `'S<(int *)nullptr>'` in "no viable conversion from".
  - A class or enumeration declared in a function prints without the
    function (clang `TypePrinter::AppendScope` stops there): `Local`
    of `f()` and of `g()` both print `store<Local>`, as do the `L` of
    `k<int>()` and of `k<long>()`; a closure type prints `(lambda at
    F:L:C)`, which is the same text for every instantiation of one
    lambda-expression.
  - In a scope, clang 19 prints nothing for an unnamed class (its own
    scope stays: `O::In` for `In` in `struct O { struct { struct In
    {}; } u; }`). clang 22 prints the scope's qualified name
    (`printQualifiedName`) when the enclosing class or enumeration is
    unnamed or declared in a function: `O::(unnamed struct)::In`,
    `n::f(int, ...)::Local::In`, `C::m()::L::In` (no qualifiers),
    `h(int)::L::In` for `h<int>` (no arguments),
    `g()::(lambda)::operator()()::LL::I`; the class directly in the
    function still prints alone (`store<Local>`). Kiln follows both, in
    diagnostics (`DiagNames`), a failed `static_assert` requirement and
    `__PRETTY_FUNCTION__` (`AstNames::local_scopes`). A failed
    requirement names a closure type with its location, as clang does
    (`sizeof((lambda at a.cpp:6:21))`).
  - Its thrown-type mode (`DiagNames::thrown_types`,
    `thrown_type_name`; WP-3408) names an uncaught exception's type in
    its note (spec/oven.md "Exceptions"): the canonical, cv-unqualified
    type with every specialization's canonical arguments, and a class or
    enumeration declared in a function (not a closure type) printed
    through the function, as clang 22 prints such a class as a scope,
    at every compatibility level and inside template arguments:
    `f()::error`, `box<f()::error>`, `q::g(int)::o::in`. Everything else
    is the diagnostic printer's text, so an inline namespace is left out
    only where redundant (`lib::error`, `m::v1::e`). It is not a key
    either (two local classes `L` of sibling blocks print alike), but no
    spelling of a type declared in a function equals a namespace-scope
    type's.
- **The dump printer** (`AstNames`): the AST dump's and debug
  information's text (spec/ast-dump.md, spec/codegen.md §5.1), clang's
  for those outputs; not a key either.
- **The key printer** (`AstNames::for_keys(ast, sm).type_key(q)`):
  kiln's own, for tooling clients that use a type's name as a key. Two
  different canonical types of one translation unit never print alike,
  and one type always prints the same, whichever use named it first.
  It prints the canonical type with every name fully scoped (`PrintOptions
  ::CANONICAL`), and departs from clang's text where clang's is
  ambiguous:
  - the scope goes through functions: `n::f(int)::Local`; a function
    template specialization with its arguments (`k<int>()::L`); a
    member function with its cv- and ref-qualifiers (`C::m() const
    &::L`); parameter types canonical; a closure type as a scope by its
    location (`g()::(lambda at a.cpp:3:12)::operator()()::LL`), as a
    type `f()::(lambda at a.cpp:3:12)`;
  - inline namespaces stay in the scope (`q::v::B`), since `q::B` can
    be another class;
  - a local class or enumeration after the first of its name in its
    function (in a sibling block) adds its ordinal: `f()::L`, `f()::L#2`
    (the mangling's discriminator, `_ZZ1fvE1L_0`);
  - a class template specialization prints all its converted arguments,
    canonical, never its first use's spelling or a `preferred_name`
    (`std::basic_string<char, std::char_traits<char>,
    std::allocator<char>>`);
  - a null pointer argument of a parameter with a deduced type prints
    as a cast, `S<(int *)nullptr>`, `S<(int X::*)nullptr>` (`nullptr` of
    `std::nullptr_t` stays `S<nullptr>`); a parameter with a written
    type fixes the pointer type, so `T<nullptr>` is already unique;
  - a pointer or reference argument names its object or function by
    its declaration key (below): `P<&f()::x>` for a static local `x`,
    `P<&f()::x#2>` for a second one of the name in a sibling block,
    `P<&ov(long)>` for one of two overloads `ov` (WP-3481).

  An unnamed class's or closure's key is its location `F:L:C` (the
  presumed location of its declaration): two unnamed classes declared
  by one token of one macro expansion (a macro argument expanded twice)
  print alike, the one known exception. The key is a printing of the
  translation unit's canonical types, not a cross-unit identity (the
  ODR digest, spec/abi.md, is). Tests: the key printer in
  `crates/kiln_parse/tests/type_keys.rs`; the diagnostic printer's scopes
  in `class.local/local-class-scope-printing.cpp` (clang 22) and
  `local-class-scope-printing-clang19.cpp`.

  **Declaration keys** (WP-3481): `AstNames::decl_key(d)` names a
  declaration by the same rule: its whole scope (as above) and its own
  component; a function with its signature as a scope prints it
  (`n::f(int)`, `k<int>()`, `C::m() const &`), never with an ordinal;
  a constructor or destructor uses the bare class name in its own
  component (`n::C::C()`, `n::C::~C()`);
  a static or `thread_local` variable declared in a function after the
  first of its name there adds its ordinal (`f()::x`, `f()::x#2`, the
  mangling's discriminator `_ZZ1fvE1x_0`); anything else its scoped
  name (`n::v`, `Mb::a`). Two distinct declarations (first
  declarations) never print alike, which the type key's pointer and
  reference arguments rely on. Evaluation sessions expose both keys to
  tooling clients as `Entity::key` (spec/eval-session.md §4.1 "Entity
  keys"): a type entity's is its `type_key`, a declaration entity's its
  `decl_key`.

## 13. Interface sketch
```rust
impl TypeContext {
    pub fn new(target: TargetTypes) -> Self;
    // queries (O(1))
    pub fn canonical(&self, q: QualType) -> QualType;
    pub fn same_type(&self, a: QualType, b: QualType) -> bool;
    pub fn kind(&self, t: TypeId) -> TypeKind;          // sugared node's own kind
    pub fn canonical_kind(&self, q: QualType) -> TypeKind;
    pub fn flags(&self, t: TypeId) -> TypeFlags;
    pub fn desugar_once(&self, q: QualType) -> QualType;
    pub fn pointee(&self, q: QualType) -> Option<QualType>;  // pointers, references, member ptrs (canonical)
    pub fn element(&self, q: QualType) -> Option<QualType>; // arrays, vectors, complex
    pub fn proto(&self, q: QualType) -> Option<&FuncProto>;  pub fn params(&self, &FuncProto) -> &[QualType];
    pub fn as_record(&self, q: QualType) -> Option<DeclId>; pub fn as_enum(&self, q: QualType) -> Option<DeclId>;
    pub fn is_error(&self, q: QualType) -> bool;          // canonical node is the error builtin
    pub fn canonical_node(&self, q: QualType) -> TypeNode; // the canonical node, undecoded
    pub fn view_if(&self, t: TypeId, kind: TypeKind) -> Option<TypeView>; // decoded only if `t` has `kind`
    // construction (interning)
    pub fn qualify(&mut self, q: QualType, cv: Quals) -> QualType;
    pub fn unqualified(&mut self, q: QualType) -> QualType;
    pub fn pointer_to(&mut self, q: QualType) -> QualType;
    pub fn lvalue_ref_to(&mut self, q: QualType) -> QualType;  // collapses
    pub fn rvalue_ref_to(&mut self, q: QualType) -> QualType;  // collapses
    pub fn member_pointer(&mut self, pointee: QualType, class: TypeId) -> QualType;
    pub fn constant_array(&mut self, elem: QualType, n: u64, size_expr: Option<ExprId>) -> QualType;
    pub fn incomplete_array(&mut self, elem: QualType) -> QualType;
    pub fn function(&mut self, ret: QualType, params: &[QualType], info: FuncInfo, exc: ExcSpec) -> QualType;
    pub fn record_type(&mut self, first_decl: DeclId) -> TypeId;   // called once per class by sema
    pub fn enum_type(&mut self, first_decl: DeclId) -> TypeId;
    pub fn typedef_type(&mut self, decl: DeclId, underlying: QualType) -> TypeId;
    pub fn elaborated(&mut self, kw: TagKeyword, nns: Option<NnsId>, named: QualType) -> QualType;
    // ... one constructor per kind in §5; dependent constructors take ProfileIds from Ast
    pub fn memory(&self) -> MemReport;
}
pub fn print_type(ctx: &TypeContext, names: &dyn TypeNames, q: QualType, opts: PrintOptions) -> String;
```
(The implemented signatures are in rustdoc; §18 lists where they differ.)
`TypeContext` lives in `Ast` (spec/ast.md §2) because printing and
profiling need declarations and expressions; the type layer itself only
stores ids.

## 14. Tests (`crates/kiln_ast/tests/types_*.rs`)
- Interning: constructing the same type twice yields the same id; sugar
  vs canonical ids; reference collapsing table ([dcl.ref]/7, all 4 cases);
  array-qualifier rule (§2.1) incl. multi-dimensional arrays.
- Canonical equality matrix over builtins, pointers, arrays, functions
  (param adjustment is sema's, but canonical params are tested), noexcept
  in C++14 vs C++17 ([except.spec]/13), `throw()` vs `noexcept`.
- Dependent equivalence ([temp.over.link]): `T` vs `U` at the same
  position, `typename T::type`, `T[N]` vs `T[M]` (different), `decltype`
  of equivalent expressions, `vector<T>` vs `vector<U>`.
- Flags propagation for each kind.
- Printing: the §12 table plus one row per kind, each verified against
  clang 19 (`-ast-dump` type strings).
- Memory: `size_of::<TypeNode>() == 8`, `size_of::<QualType>() == 4`,
  `size_of::<Option<QualType>>() == 4`, `size_of::<FuncProto>() == 16`,
  `size_of::<TemplateArg>() == 12` (static assertions).

## 15. Rejected alternatives
- **R1 `Vec<TypeKind>` with a Rust `enum` per kind.** Idiomatic, but the
  enum is as large as its largest variant (a function prototype or a
  template specialization: 24–32 bytes + tag) for *every* type, including
  the ~60% that are pointers, references and records. The tagged 8-byte
  node + side arenas costs one extra indexed load for large kinds only.
  Accessors return a typed view enum (`TypeView::Pointer(QualType)`, ...)
  so call sites still `match`.
- **R2 8-byte `QualType` (`u32` id + `u32` qualifiers, or a 64-bit word).**
  Room for address spaces inline, but doubles every type reference in
  every expression node (spec/ast.md §5: one `QualType` per expression)
  and in every side record. Three bits cover all of C++; the rare
  extended qualifiers become nodes (R2 is clang's `ExtQuals` trade-off,
  kept).
- **R3 Canonical-only types (no sugar).** Halves type count and makes
  equality trivially `==` on the stored id. Rejected: diagnostics must
  say `std::string`, not `std::basic_string<char, ...>`; reflection must
  distinguish `^^Alias` from `^^int` ([meta.reflection] `dealias`);
  the AST dump must match clang's `'Arr':'int[3]'` form. Our cost is the
  `canon` vector (4 B/type) and one extra load on comparison.
- **R4 Always-Elaborated sugar (clang 16+).** clang wraps every type name
  in `ElaboratedType`, even unqualified `S`; this cost measurable memory
  (D112374 review: +several % on large TUs) to simplify its printer.
  kiln creates `Elaborated` only for a written keyword or qualifier; the
  printer's `full_scope` rule (§12) yields the same strings. The dump
  prints the written form, which in the M2 subset coincides with clang's.
  An enumeration declared in a namespace or class prints as clang's
  `'N::E'` for an enumerator's type and a written qualified type `N::E`
  (WP-062's namespace goldens once showed `'E':'N::E'`; fixed since,
  `dcl.attr.annotation/enumerators-and-params.cpp.expected`).
  Comparison category types are made by sema, not written, and clang
  prints them as `'std::strong_ordering'`. kiln gives them `Elaborated`
  sugar with the enclosing non-inline namespaces as the qualifier
  (`scoped_class_type`, WP-082); a class nested in a class takes its
  enclosing class's scoped type as the qualifier (the object of a
  member access converted to a nested base, `'ns::Outer::B *'`,
  WP-1158). A type's scope and a
  declaration's own qualified name (`qualified_decl_name`) skip an
  inline namespace only when it is redundant for the name printed after
  it, as clang's `AppendScope` and `printNestedNameSpecifier` do
  (`SemaNames::redundant_inline`, clang
  `isRedundantInlineQualifierFor`): the enclosing non-transparent
  context's lookup table (`Ast::lookup_local`, where an inline
  namespace's names are also entered) has as many entries for that name
  as the inline namespace's own. The name starts as the declaration's
  and becomes each printed scope's name; an empty name (anonymous
  namespace, unnamed tag) never drops one. So `'std::S'` (the canonical
  `aka` is the same and is dropped), but `'c::d::X'` when `c::e::X`
  also exists. A class specialization in a printed scope shows its
  canonical arguments with their own scope (`write_arg_list_scoped`:
  `'std::Ptr<int *, std::alloc<int>>::g'`, not `alloc<int>`; WP-172).
- **R5 A thread-safe `&self` interner (sharded locks, as
  `kiln_lex::Interner`).** Sema is single-threaded per TU (spec/ast.md
  §13 Q8); parallelism is across TUs. A lock per type construction costs
  ~20 ns on the hottest path of template instantiation. `TypeContext`
  takes `&mut self` for construction and is `Send` but not shared.
- **R6 `TypeLoc` (clang's per-occurrence source-location tree),
  `Adjusted` nodes** (`Paren` is represented since WP-191, for
  AST dump parity; `Decayed` since WP-2720, only over an
  instantiation-dependent array bound, §7.2). TypeLoc roughly doubles type-related
  memory for declarations and exists for tooling (rewriters, IDE ranges)
  that kiln does not have. Diagnostics point at the declarator's
  location stored in the declaration. Parameter types are stored
  adjusted ([dcl.fct]/5); `ParmVarDecl` keeps its written type in its own
  `ty` slot. Revisit only if a conformance diagnostic needs a sub-type
  range (open question T5).
- **R7 Structural comparison without hash-consing.** Saves the intern
  table (~6 B/type) but makes `same_type` O(size), which is the inner loop
  of overload resolution and template argument deduction; and canonical
  ids would no longer be usable as hash keys (specialization map, §8.3).

## 16. Open questions (with recommendation)
- **T1 Dependency on `hashbrown`** for `HashTable<TypeId>` (keys stored
  only in arenas, §7.1). *Recommend yes*: pure safe API, already a
  transitive dependency of std; saves ~14 B/type over the std fallback,
  which stays implementable behind the same `InternTable` type if the
  dependency is refused. The same table type is reused for `ConstStore`
  and `ProfileTable`.
- **T2 `Symbol` in kiln_ast.** Dependent names and `DeclName`s store
  `kiln_lex::Symbol`. *Recommend* kiln_ast depends on kiln_lex (the
  interner is a leaf module), or move `Interner` into kiln_source; either
  is fine, the former is no code motion.
- **T3 `SubstTemplateTypeParm` sugar** costs one node per (parameter,
  argument, instantiation) and inflates heavily-instantiating TUs (the
  reflection-heavy case). *Recommend* keep it (diagnostics like clang's
  "with T = int" and the dump need it), interned so repeats are free, and
  measure on the M7 corpus; a driver flag `-fno-subst-sugar` may drop it
  (types then print as the replacement only).
- **T4 kiln_sema → kiln_abi dependency** for record layout (§11).
  *Recommend yes*; the alternative (layout in kiln_ast) puts target
  knowledge in the AST crate.
- **T5 TypeLoc deferral** (R6). *Recommend* defer indefinitely; spec the
  extension point as a side table keyed by declaration, never a change to
  `QualType`.
- **T6 `InjectedClassName` without a canonical node** (§5.3 deviation
  from clang). clang keeps a canonical `InjectedClassNameType` and
  compares it specially with the dependent specialization. *Recommend*
  canonicalizing to the dependent `TemplateSpecialization`, which makes
  `S` and `S<T>` inside the template the same type by construction.

## 17. Supervisor decisions (2026-10-28, binding)
- T1 **approved**: `hashbrown` (safe API only; `HashTable`) is an allowed
  dependency for kiln_ast; keep the std fallback compiling behind the same
  `InternTable` type.
- T2 **decided differently**: `Symbol`/`Interner` move to `kiln_source`
  (`kiln_source::symbol`), re-exported from `kiln_lex` for compatibility.
  kiln_ast must not depend on kiln_lex (layering: the AST is consumed by
  the Oven and codegen, which have no business linking a lexer).
- T3 approved (keep subst sugar, interned, measure in M7, `-fno-subst-sugar`).
- T4 approved. T5 approved (defer). T6 approved (canonicalize to the
  dependent specialization; keep an `InjectedClassName` *sugar* node so
  printing says `S`).

## 18. Implementation notes and deviations (WP-042)
Authoritative where it disagrees with §§2–14.

Representation and encodings:
- `Typedef`, `Using` and `InjectedClassName` payloads are `pairs`
  `[decl, underlying]` / `[pattern, injected]`. `DependentBitInt` stores
  `signed` in aux bit 0 and either the written width `ExprId` (sugar,
  `AUX_PROFILE` clear) or `ProfileId` (canonical, `AUX_PROFILE` set)
  inline in `data` (WP-3736). `Subst` aux = `pack_index + 1` (0 = none;
  indices ≥ 65535 are not recorded). `TemplateSpecialization` aux bit 0 =
  alias. `CanonTemplateTypeParm` aux = `depth | pack << 15`. `Auto` aux =
  `keyword | pack << 2`.
- `AUX_PROFILE` (aux bit `0x100`) marks the profile-keyed canonical form of
  `DependentBitInt`, `DependentSizedArray`, `DependentVector`,
  `DependentAddrSpace`, `PackIndexing`, `TypeOf` and
  `Splice`: the sugar node keys on the written expression, the canonical
  node on the `ProfileId`.
- Parameter counts are `u16` (65535 parameters); the `noexcept(expr)`
  operand and type ids are 29-bit; on any overflow the context sets
  `exhausted()` and returns `QualType::ERROR` (or sentinel id 1 for
  profiles, argument lists, nns and template names). No panics on
  user-derivable input.
- `ExtQual` takes a `QualType` base. `Record`/`Enum` have
  `record_type_dependent` / `enum_type_dependent` variants (members of the
  current instantiation).
- Constructors of declaration types (`record_type`, `enum_type`,
  `typedef_type`, `using_type`, `template_type_parm`,
  `canon_template_type_parm`, `injected_class_name`) return `TypeId`;
  every other constructor returns `QualType` (`From<TypeId> for QualType`).
- `TargetTypes` is a plain struct filled by `kiln_abi`; its `Default` is
  an unknown target (all sizes 0).
- `hashbrown` is a plain dependency of kiln_ast (the const store and
  string pool use it too); the `std-intern` feature selects the std
  fallback type `InternTable` instead (same API; built and tested with
  `--features std-intern`).

Canonical forms:
- The canonical keyword of `DependentName`/`DependentTemplateSpecialization`
  is `typename` (`None` → `Typename`), so `T::x` and `typename T::x` are the
  same type.
- `Decltype` with a profile canonicalizes to `DependentDecltype(profile)`.
- `VariableArray` nodes are never interned (one node per occurrence, as
  clang).
- `TemplateName::Overloaded` sets are not deduplicated.
- `Nns::Splice` is canonical as written.
- Template arguments: `ArgKind::Profile` is the canonical form of a
  dependent expression argument; `Expr` arguments store their profile in
  the second payload word. `TemplateName::Qualified` holds the underlying
  `TemplateNameId`; `Splice` / `SpliceProfile` names were added (P2996).

Printing:
- Defaulted template arguments are not tracked by the type layer:
  `TypeNames::specialization_args` must return the argument list with
  defaulted arguments already removed.
- `TypeNames::args_as_written` (clang `getTemplateArgsAsWritten`,
  `TypePrinter::printTag`): an explicit specialization or explicit
  instantiation of a class template prints the arguments written on it,
  unscoped as written, in place of `specialization_args` (not under
  canonical arguments). The diagnostic names (`DiagNames`, WP-1158;
  spec/codegen.md "Sanitizers") and the AST names (`AstNames`, the
  dump's desugared string: `'A<N::X>':'A<X>'`, WP-1816) supply them;
  debug-information names do not (clang names the `DICompositeType`
  with the converted arguments). A partial specialization, which also
  has a row (spec/ast.md §8.3, WP-3016), prints its converted
  arguments.
- Nesting deeper than 400 prints `...` (balanced) instead of recursing.
- `ExtQual` prints as clang's `Qualifiers::print` in C++: after the cv
  qualifiers, `__attribute__((address_space(N)))` for a target space and
  the OpenCL keyword (`__global`, `__local`, `__constant`, `__private`,
  `__generic`, `__global_device`, `__global_host`) for the OpenCL ones
  (`const __attribute__((address_space(1))) int`, `__global int *`).
  `DependentAddrSpace` prints as clang's `printDependentAddressSpace`:
  the pointee, then `__attribute__((address_space(N)))` with the
  expression as written, its qualifiers after the pointee
  (`int const __attribute__((address_space(N)))`), and after a `*` the
  attribute follows it (`int * __attribute__((address_space(N)))`).
- kiln creates no `Elaborated` node for a name written without keyword or
  qualifier (R4), so a written `S` is a bare `Record`: `dump_strings`
  omits the second string when it would repeat the first, where clang
  prints `'S':'S'`. The `-fdump-ast` normalizer (WP-046) treats `'X':'X'`
  as `'X'`.
- clang 19 prints a bare `RecordType` (what desugaring leaves) scoped:
  `DESUGARED` scopes the top-level record/enum, giving clang's
  `'S':'ns::S'`.

Measured cost (live bytes per new type including the intern table's
share, `types_mem` test, x86-64, both table implementations): record 16,
pointer 16, typedef 24, constant array 32, function with 2 parameters 40,
dependent sized array (with its profile) 76, `W<int, R>` (with its
argument list) 72.

## 19. Dump second-string rule (2026-10-28)
In AST dumps (`spec/ast-dump.md` §2) the second string of `'X':'Y'` is
clang's **top-level-only desugar** of the written type (`desugar_top`), not
the canonical type, and is omitted when equal. `print_type` with
`PrintOptions::CANONICAL` remains the canonical printer for diagnostics.

## 20. Landed (WP-107): `__int128` end to end
- `__int128` / `unsigned __int128` are builtins 18/19 (§5.1), rank 7,
  above `long long` (`kiln_sema/src/conv/rank.rs`), integral, with
  `__make_signed` / `__make_unsigned` rows.
- `__int128_t` / `__uint128_t` are implicit `Typedef` decls in the
  translation unit (`DeclFlags::IMPLICIT`, no location), made by
  `kiln_sema::builtins::declare_int128_typedefs` when `Sema` is created
  and the target's pointers are 64-bit (clang's `Sema::Initialize`,
  `TargetInfo::hasInt128Type`). As in clang they are ordinary typedefs:
  diagnostics print `'__int128_t'` (sugar kept), a program's
  `typedef __int128 __int128_t;` redeclares them, and `-fdump-ast`
  without `=implicit` does not show them.
- There is no 128-bit literal suffix (as clang 19): a literal over
  `unsigned long long` is "integer literal is too large to be
  represented in any integer type".
- Tests: `tests/conformance/basic.fundamental/int128-*.cpp`,
  `tests/codegen/int128_ops.cpp`, `tests/mangle/int128.cpp`.
- Gap (not `__int128`-specific): Oven notes print a typedef without its
  `(aka '...')`.

## 21. Landed (WP-404): `_BitInt(N)` end to end
- Parsing: `_BitInt ( constant-expression )` is a simple-type-specifier
  (`kiln_parse/src/decl.rs` `parse_bit_int_into`), combinable with
  `signed`/`unsigned`/cv. In C++ it is a clang extension:
  `-Wbit-int-extension` (pedantic) "'_BitInt' in C++ is a Clang
  extension" at the keyword. The old spelling `_ExtInt(N)` is accepted
  with `-Wdeprecated-type` "'_ExtInt' is deprecated; use '_BitInt'
  instead" (clang 19 and 22).
- Width (`kiln_sema/src/bit_int.rs`, clang `Sema::BuildBitIntType`): an
  integral constant expression (folding allowed); signed `N >= 2`,
  unsigned `N >= 1` ("{signed|unsigned} _BitInt must have a bit size of
  at least {2|1}"), `N <= BITINT_MAXWIDTH` ("... _BitInt of bit sizes
  greater than M not supported"). `BITINT_MAXWIDTH` is the target's
  (`kiln_abi::Target::bit_int_max_width`): 128 on AArch64, 8388608 on
  x86-64 (clang 22 and 19), predefined as `__BITINT_MAXWIDTH__`. Size
  errors are at the decl-specifier's start (clang), at the `_BitInt`
  keyword under instantiation — except that kiln reports a substituted
  `unsigned _BitInt(N)` at `unsigned` (the type keeps no keyword loc).
- A non-dependent `_BitInt(N)` keeps its written width expression in
  `TypeView::BitInt::width_expr` (`Shape::Pair`, constructed via
  `TypeContext::bit_int_written`, canonicalizing to `width_expr: None`,
  WP-3784; printing remains `_BitInt(N)`). A value-dependent width makes `DependentBitInt{signed, width}` whose
  sugar node keeps the written width `ExprId` (`ExprOperand::Expr`) and
  canonicalizes to the profile-keyed `ExprOperand::Profile` node
  (WP-3736; prints the written width and reports it via
  `written_exprs`, carried by PCH snapshots and BMI
  `IMAGE_VERSION` 109); the substituter rebuilds it through
  `build_bit_int_type` (spec/sema-templates.md §5.3), and deduction
  deduces the width from a `_BitInt` argument of the same signedness as
  a value of type `int` (`templ/deduce.rs` `deduce_bound`; a
  `template <auto N>` parameter gets `int`, as an array bound gives it
  `std::size_t`).
- Conversions (C23 6.3.1.1 as clang applies it in C++): a `_BitInt` is
  never promoted (`_BitInt(7) + _BitInt(7)` is `_BitInt(7)`, and its
  `-`/`++` overflow, hence `nsw`), its rank is below a standard integer
  type of the same width (`_BitInt(32) + int` is `int`,
  `unsigned _BitInt(64) + long` is `unsigned long` on LP64), and the
  usual arithmetic conversions apply otherwise. It is integral and
  arithmetic for every type trait (`__is_integral`, `__make_signed`,
  ...), converts to `bool`, narrows in braces by value range, and is not
  a valid enum underlying type ("'T' is an invalid underlying type").
  `-Wconstant-conversion` applies to a `_BitInt` target.
- Layout and ABI: `spec/abi.md` (size `alignTo(N, A)`); an
  `N > 128` value is returned in memory (sret) and passed `byval` on
  x86-64 (clang `X86_64ABIInfo::getIndirectReturnResult`). The value is
  `iN`, the memory form its slot integer (sext/zext on store, trunc on
  load), as clang.
- Constant evaluation: spec/oven.md "`_BitInt` — Landed (WP-404)".
- Tests: `tests/conformance/basic.fundamental/bit-int-*.cpp`,
  `temp.deduct.type/bit-int-templates.cpp`,
  `expr.const/bit-int-{expr,wide}.cpp`, `tests/codegen/bit_int_arith.cpp`,
  `ext.gnu.typeof/dependent-unqual-canonical.cpp`,
  `kiln_parse/tests/written_bounds.rs` (`dependent_bit_int_keeps_written_width_and_prints`),
  `kiln_driver/tests/front_end.rs` (`dependent_bit_int_and_typeof_unqual_{pch,bmi}_round_trip`).
- Deviations: `long _BitInt(8)` says "cannot combine with previous
  'long' declaration specifier" where clang says "'long _BitInt' is
  invalid" (the same pre-existing shape as `short float`,
  `kiln_sema/src/declspec.rs` `check_base_width`).
