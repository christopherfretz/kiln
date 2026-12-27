# spec: kiln_abi — targets, type and record layout

Status: **implemented through WP-078b**: Itanium layout of classes with
non-virtual and virtual bases (empty-base optimization, tail-padding
reuse, `[[no_unique_address]]`, `#pragma pack`, `packed`/`aligned`, the
vptr, primary bases), the base-subobject table, the
`-fdump-record-layouts` dump of all of them (§8), and Itanium vtable
groups, construction vtables and VTTs with their
`-fdump-vtable-layouts` dump (§8.5).

Standard: [basic.fundamental], [basic.compound], [basic.align],
[intro.object]/9, [expr.sizeof], [expr.alignof], [class.mem]/26–29,
[class.bit], [class.union], [class.derived], [class.mi], [dcl.align],
[dcl.attr.nouniqueaddr],
[dcl.array], [dcl.enum]/7–8, [dcl.mptr].
ABI: Itanium C++ ABI §1.1 (definitions: *POD for the purpose of layout*,
*dsize*, *nvsize*, *nvalign*, *empty class*), §2.2 (POD data types),
§2.3 (member pointers), §2.4 (non-POD class layout); System V AMD64
psABI §3.1.2; AAPCS64 §5 and §10.1 (bit-fields).
Reference implementation: clang 19 (`ASTContext::getTypeInfo`,
`ItaniumRecordLayoutBuilder`, `EmptySubobjectMap`, `DumpRecordLayout`,
`ItaniumVTableBuilder`, `VTTBuilder`).
Where clang deviates from the ABI documents, **clang wins**: kiln must
produce objects that link with clang-compiled code.

## 1. Scope and interface
```rust
// target
pub enum Arch { X86_64, AArch64 }
pub struct Triple { pub arch: Arch }           // parse(), normalized(), Display
pub fn target(triple: &str) -> Result<Target, TripleError>;
pub struct Target { pub triple, pub types: TargetTypes, /* §2 facts */ }
impl Target { fn for_arch(Arch); fn builtin_size_align(BuiltinType) -> (u64, u64);
              fn bit_int_size_align_bits(u32) -> (u64, u64) }
// layout (sizes in bytes; RecordLayout per spec/types.md §11)
pub struct TypeLayout { pub size: u64, pub align: u64 }
pub fn type_size_align(&Ast, QualType, &Target) -> TypeLayout;
pub fn array_layout(&Ast, elem: QualType, count: u64, &Target) -> TypeLayout;
pub fn record_layout(&Ast, record: DeclId, &Target) -> RecordLayout;
pub fn ensure_layout<'a>(&'a mut Ast, DeclId, &Target) -> Option<&'a RecordLayout>; // None: incomplete
pub struct Layouter<'a>   // a session: memoizes records, answers is_pod / is_empty
pub struct LayoutCache;   // a finished session's records (Layouter::into_cache / with_cache;
                          // into_complete_cache drops the incomplete classes, §1)
pub fn subobjects(&Ast, record: DeclId, &Target) -> Vec<(Subobject, u64)>; // §8.3
pub const MAX_SUBOBJECTS: usize;              // 65536 (SubobjectId is u16)
impl Layouter { fn subobjects(&mut self, DeclId) -> Vec<(Subobject, u64)> }
pub fn padding_mask(&mut Layouter, QualType) -> Option<Vec<u8>>; // §3.3; None: over 16 MiB
pub const MAX_PADDING_MASK_BYTES: u64;
// dump (§6, §8.4)
pub struct DumpOptions<'a> { pub sources: Option<&'a SourceManager>, pub at_definition: bool }
pub fn dump_record_layout(&Ast, DeclId, &Target) -> String;
pub fn write_record_layout(&mut Layouter, DeclId, &mut String);
pub fn write_record_layout_with(&mut Layouter, DeclId, &DumpOptions, &mut String);
pub fn record_definitions(&Ast) -> Vec<DeclId>;             // -complete order
pub fn dump_all_record_layouts(&Ast, &Target, Option<&SourceManager>) -> String;
// vtable (§8.5); kiln_ast::class::{VTableLayout, VTableComponent, Thunk,
// VttComponent, Subobject, SubobjectId} re-exported
pub enum VTableError { NotDynamic, Incomplete, TooComplex }
pub fn vtable_layout(&Ast, record: DeclId, &Target) -> Result<VTableLayout, VTableError>;
pub fn ensure_vtable<'a>(&'a mut Ast, DeclId, &Target) -> Result<&'a VTableLayout, VTableError>;
pub fn construction_vtable(&Ast, most_derived: DeclId, base: SubobjectId, &Target)
    -> Result<VTableLayout, VTableError>;
pub fn vtt_vtables(&Ast, record: DeclId, &Target) -> Result<Vec<SubobjectId>, VTableError>;
pub fn vtt(&Ast, record: DeclId, &Target) -> Result<Vec<VttComponent>, VTableError>;
pub fn dump_vtable_layout(&Ast, DeclId, &Target) -> Result<String, VTableError>;
pub fn dump_construction_vtable(&Ast, most_derived: DeclId, base: SubobjectId, &Target)
    -> Result<String, VTableError>;
pub fn dump_vtable_group(&Ast, DeclId, &Target) -> Result<String, VTableError>;
pub fn dump_all_vtable_layouts(&Ast, &Target) -> String;
// dump_blocks (clang differentials: kiln_driver tests, `expect: layout|vtables`)
pub const RECORD_LAYOUT_MARKER: &str;       // "\n*** Dumping AST Record Layout\n"
pub const CLANG_BUILTIN_RECORDS: [&str; 3]; pub const VTABLE_BLOCK_HEADS: [&str; 5];
pub fn record_layout_blocks(&str) -> Vec<&str>;          // ordered, clang builtins dropped
pub fn vtable_blocks(&str) -> BTreeSet<String>;          // a set, `Original map` dropped
```
- **Total.** No input panics. Incomplete, dependent or recursive
  (`struct S { S s; }`, rejected by sema) types get the degenerate
  layout (size 0, align 1). A class sema flagged invalid
  (sema-class.md §2.3) has size, data size and every alignment 1, as
  clang's `getASTRecordLayout` gives it, with every field and base at
  offset 0. Arithmetic is in bits and saturating.
- **No recursion on the native stack.** Record dependencies are resolved
  by an explicit post-order stack, the empty-subobject walks and the
  dump use explicit stacks too, and the type printer is depth-capped.
  Arbitrarily nested input is safe.
- **Memoized.** A `Layouter` computes each class once, keyed by its first
  declaration. `ensure_layout` writes every class it computed into
  `Ast::layouts` (write-once, spec/types.md §11). Classes already there
  are reused, not recomputed. `Layouter::into_cache` detaches a
  session's records (`LayoutCache`) and `Layouter::with_cache` resumes
  them in a later session over the same AST; the caller guarantees that
  every class in the cache is still complete and unchanged (sema keeps one
  for the deallocation-function lookup of virtual destructors; WP-450).
  `Layouter::into_complete_cache` detaches them without the classes the
  session laid out while they were incomplete (no definition, or not yet
  at `}`): sema lays out a class still being defined over its cache and
  keeps only its complete bases and members (WP-428, sema-class.md §6.5).
- **Complete classes only.** `ensure_layout` returns `None` for a class
  that is incomplete ([basic.types.general]/5): it has no definition, or
  its definition has not reached `}` (`DefinitionBits::COMPLETE` is
  unset, e.g. `S` inside its own member-specification). Such a class has
  no layout yet, and a cached one would be write-once wrong after the
  class completes. Every caller handles `None`: sema already diagnoses
  `sizeof`/`alignof`/member access of an incomplete type before it asks
  for a layout, the Oven keeps the class an opaque provisional slot
  (spec/oven.md, type table) and rebuilds it once the class completes,
  and the remaining callers (packed and `__builtin_offsetof` checks,
  `std::source_location`, codegen folding) treat it as "no layout"
  rather than reading a bogus one. `record_layout` and `Layouter` still
  answer for any class; `ensure_layout` is the cached entry point (WP-471).
- **Pure.** The result depends only on the AST and the `Target`.
- Out of scope: MS layout, `-fpack-struct` and other triples.

## 2. Targets
`Triple::parse` accepts `{x86_64|amd64|x86_64h|aarch64|arm64}` +
`[-vendor]-linux-gnu`; anything else is a `TripleError`. The normalized
form is `<arch>-unknown-linux-gnu`.

| fact | x86_64 | aarch64 |
|---|---|---|
| `char`, `wchar_t` signed | yes | no |
| `long double` | x87 80-bit, 16/16 | IEEE quad, 16/16 |
| `__float128` | 16/16 | — |
| `__int128`, `_Float16`, `__bf16`, `__fp16` | 16/16, 2/2, 2/2, 2/2 | same |
| `_Float32`, `_Float64`, `_Float128` (P1467) | 4/4, 8/8, 16/16 | same |
| pointer, data member pointer | 8/8 | 8/8 |
| member function pointer | 16/8 | 16/8 |
| `max_align_t`, `aligned` (no argument) | 32/16, 16 | 32/16, 16 |
| `__STDCPP_DEFAULT_NEW_ALIGNMENT__` (`default_new_align`) | 16 | 16 |
| unnamed bit-fields affect class alignment | no | yes (AAPCS64 §10.1.8) |
| `_BitInt` max alignment | 8 | 16 |
| `_Atomic` promotion width | 16 bytes | 16 bytes |
| vector alignment cap | none | 16 |
| tail-padding rule | C++03 POD (Itanium) | C++03 POD (Itanium) |

`Target::types` is the `TargetTypes` stored in `TypeContext`.

`default_new_align` decides when a new- or delete-expression passes
`std::align_val_t` ([expr.new]/19, [expr.delete]/10: `alignof(T) >
16`) and the `align` attribute on an allocation call (spec/codegen.md
§3.1). Verified against clang 19's predefined macros on both triples
(`clang++-19 --target=<triple> -dM -E`).

**Operator-function names (WP-061a).** `kiln_abi::mangle` encodes an
operator function's <unqualified-name> as the Itanium
<operator-name> (`nw`, `na`, `dl`, `da`, `pl`, `ps`, `cl`, `ix`, ...;
unary and binary `+ - * &` are told apart by arity, counting the
implicit object parameter of a non-static member function). The
replaceable allocation functions mangle as clang's: `_Znwm`, `_Znam`,
`_ZdlPv`, `_ZdlPvm`, `_ZdlPvmSt11align_val_t`, `_ZnwmRKSt9nothrow_t`, ....

## 3. Type layout (clang `getTypeInfo`; sizes/alignments in bits)
| type | width | align |
|---|---|---|
| builtin | table §2 | table §2 |
| `_BitInt(N)` | `alignTo(N, A)` | `A = bit_ceil(clamp(N, 8, max))` |
| pointer, reference, `T C::*` | 64 | 64 |
| `R (C::*)(P...)` | 128 | 64 |
| `T[N]` | `N × width(T)` | `align(T)` |
| `T[]`, VLA, dependent array | 0 | `align(T)` |
| `_Complex T` | `2 × width(T)` | `align(T)` |
| `_Atomic(T)` | 0 → 8; ≤ 128 → `bit_ceil(width)` | promoted width when promoted, else `align(T)` |
| vector of N × T | `max(8, N × width(T))`, rounded to its power-of-two alignment | that width, capped per target |
| enum | underlying type ([dcl.enum]/7: fixed or computed; `int` if unknown) | idem |
| record | `RecordLayout::size × 8` | `RecordLayout::align × 8` |
| typedef / alias / `decltype` etc. | the underlying type | — |

A GCC `aligned` attribute on a typedef or an enum **replaces** the
alignment and may lower it. `typedef int A1 __attribute__((aligned(1)))`
has alignment 1. A fixed enumeration uses its underlying integer's size
and natural alignment before applying attributes on the enum declaration.
Alignment on a typedef naming the integer does not transfer to the enum
(WP-4170, [dcl.enum]).

**Typedef-carried alignment** (one rule, `kiln_ast` `layout_sugar.rs`,
WP-1567, WP-1547). Which sugar carries such an alignment is decided in
one place, `Ast::layout_desugar_once` and `Ast::layout_attributed_typedef`,
asked by this table's walk (`type_info`), by the Oven's `alignof`
(`typedef_attributed`: only when it holds does the Oven ask the ABI
instead of its canonical type table), by Sema's over-aligned array
element check and by codegen's known pointee alignment
(`typedef_align_attr`). The walk follows every sugar node and goes
through a cv-qualified array to its base and through an array to its
element (`alignof(const T)`, `alignof(T[2])` for an aligned array
typedef `T`). A type substituted for a template type parameter of a
function, variable or class template is read canonical: clang
instantiates them from the canonical converted arguments, so in
`f<D>()` with `typedef double D __attribute__((aligned(32)))`,
`alignof(U)`, a local `U` and a load through `U*` are 8-aligned, as in
clang 22 and GCC 16.1 (kiln keeps the first use's sugar in a function
specialization's arguments for diagnostics; without the rule the result
depended on that spelling). An alias template's substituted arguments
keep their sugar (`alignof(AL<D>)` is 32 with clang 22; canonical at
`-fclang-compat=19`, as clang 19 substitutes).

### 3.1 Alignment attributes on declarations (encoding)
An `ALIGNED` `AttrNode` stores its argument in two fields:
- `a` is the argument's `ExprId`; 0 means "no argument", i.e. the
  target's biggest alignment.
- `b` is a raw `QualType` for `alignas(type-id)`.

`DeclArena::cold.alignment` holds further `alignas` expressions.

**Which declarations (WP-2830).** The alignment a declaration requests
(`max_align_attr`, clang `Decl::getMaxAlignment`) is the strictest of
its own alignment attributes and those of the declarations before it
(`Ast::self_and_prev`; clang `mergeAlignedAttrs` copies the strictest
earlier request onto each redeclaration), never a later declaration's,
so no layout depends on when it is first computed. An explicit or
partial specialization of a class template has its definition's alone
(`Ast::attr_self_and_prev`; spec/sema-templates.md "Attributes of a
specialization", WP-5800). Each user asks one
declaration: a class's layout its definition (`struct
__attribute__((aligned(16))) C;` after a definition with `aligned(8)`
leaves `alignof(C) == 8`); an enumeration its definition, else its
first declaration (clang 19 `TagType::getDecl`); a typedef's sugar the
typedef declaration it names (a field declared with an 8-aligned `R`
stays 8-aligned after `typedef int R __attribute__((aligned(16)));`,
and a plain `typedef int R;` after the 8-aligned one names an 8-aligned
`R`; `Ast::layout_attributed_typedef` and codegen's
`typedef_align_attr` walk the same declarations); a variable's
`alignof` the declaration its name finds, and its global the definition
(else the latest declaration; codegen `entity_var_align`). Sema folds a
class or enumeration redeclaration after the complete definition into
the definition itself, so it attaches no alignment attribute of such a
redeclaration (it is checked, [dcl.align]/6 and
`checkNewAttributesAfterDef`, then dropped; clang keeps it on a
redeclaration layout never reads). Open: an enumeration's
redeclarations before its definition are folded into the first
declaration, so an `aligned` added by one applies to it (clang 19 reads
the first declaration only, clang 22 the declaration a use names;
WP-2840).

The maximum over all redeclarations wins. A value of 0 is ignored
([dcl.align]/4). Packing is `PACKED` (66); `[[no_unique_address]]` is
`FieldData::NO_UNIQUE_ADDRESS`.

### 3.2 Declaration alignment (`layout::decl_align`, WP-312)
`decl_align(ast, d, target, for_alignof)` is clang's
`ASTContext::getDeclAlign(d, ForAlignof)`, in bytes, at least 1:
- a variable with an alignment attribute: the attribute's alignment
  alone ([dcl.align]/5; a GNU `aligned` may lower it);
- otherwise its type's; a reference is its referee for `alignof`
  (`for_alignof`) and a pointer for storage; for storage an x86-64 array
  of at least 16 bytes is raised to 16 (`LargeArrayMinWidth`);
- a data member: the strictest of its attribute and type, capped by
  what its offset guarantees in the class (the class alignment, or the
  lowest set bit of a non-zero offset); in a packed class, or when
  packed itself, its attribute's alignment only.

No minimum global alignment applies on the M2 targets. Users: codegen
`var_align` (global, `alloca`, `catch` and static-local storage), the
Oven's `SemaBridge::decl_align` (`__builtin_assume_aligned`) and
`SemaBridge::alignof_decl` (`alignof` of an expression naming `d`).

### 3.3 Padding bits (`layout::padding`, WP-774)

`padding_mask(lay, T)` describes the object representation of a `T`. It
returns one byte per byte of `T`, and a set bit in it is a padding bit:
a bit that holds no part of `T`'s value ([basic.types.general]/4). The
rules are GCC's `__builtin_clear_padding` (`gimple-fold.cc`
`clear_padding_type`), the only consumer (spec/codegen.md "Clearing
padding"). A bit is a value bit when the value representation of some
scalar subobject covers it:
- every byte of a scalar is a value byte, `bool`, a `std::nullptr_t`
  that is not inside a class (the object itself, or an array of them),
  enumerations, pointers, member pointers, `__fp16`, `_Complex` and
  vectors included. The exceptions are x87 `long double` / `_Float64x`
  (80 value bits of 128) and `_BitInt(N)` (N value bits);
- a named bit-field's declared bits, capped at its type's width;
- the vtable pointer;
- each element of an array, and the first `sizeof(T)` bytes of an
  `_Atomic(T)`.
Everything else is padding:
- gaps between and after members, and the tail of a non-POD base that
  the derived class does not reuse. A base is its non-virtual part;
  virtual bases count only in a complete object;
- unnamed bit-fields;
- a `std::nullptr_t` member, or one in a member or base at any depth
  (GCC 16.1: its bytes hold no value, [conv.lval]/3.1 never reads them;
  `g++.dg/torture/builtin-clear-padding-2`, WP-1694);
- the byte of an empty class, and empty bases and empty
  `[[no_unique_address]]` members (a non-empty one is laid out as a base
  subobject);
- in a union, a bit that is padding in every member.
Bit-field bits number little-endian, the only byte order kiln targets.
An object over 16 MiB (`MAX_PADDING_MASK_BYTES`) gets `None`. Class
masks are memoized for each call.

### 3.4 Layout compatibility (`layout::compat`, WP-1472)

One computation of the common initial sequence ([class.mem.general]/23)
serves `__is_layout_compatible`, GCC's `__builtin_is_corresponding_member`
and `__builtin_is_pointer_interconvertible_with_class` (sema, the Oven
through `SemaBridge::member_layout`, codegen's folding bridge and its
run-time lowering). Callers lay the classes out first (`ensure_layout`).
- `layout_compatible(a, b)` ([basic.types.general]/11): the same type
  ignoring cv (array elements included); enums with the same underlying
  type; standard-layout unions whose members pair in any order (same
  type, same width, no `[[no_unique_address]]`); standard-layout structs
  whose common initial sequence covers every member of both.
- The sequence pairs the members of the class that declares the
  members (`base_with_fields`) in declaration order while both are
  layout-compatible, have the same bit-field width (or none), are both
  or neither `[[no_unique_address]]` (CWG2759), have the same alignment
  (`decl_max_align` raises a type's) and sit at the same offset (GCC
  16.1; the text alone continues past differently placed members of
  layout-compatible types of different alignment). An unnamed bit-field
  is a member and ends it on a mismatch. clang 19/22 exclude any
  `[[no_unique_address]]` member; kiln follows the text and GCC.
- `corresponding_member(s1, s2, m1, m2)` ([meta.member]/4): both classes
  standard-layout structs and `m1`/`m2` the same position in the
  sequence; a member of an anonymous struct (`IndirectField`) is looked
  up in the corresponding pair of anonymous structs (GCC). A member of
  an anonymous union is false (GCC 16.1 says "sorry").
- `pointer_interconvertible_member(s, m)` ([meta.member]/2,
  [basic.compound]/5): any member of a union; the first member (unnamed
  bit-fields skipped) of a standard-layout struct, a member of its base
  when that base declares the members; through anonymous members
  transitively.
- Run time (`corresponding_offsets`, `interconvertible_member_of_type`):
  codegen lowers pointer-interconvertible to `mp == 0` (Itanium data
  member pointers are byte offsets) when the class can have such a
  member of that type, else false; corresponding to `m1 == m2` and `m1`
  one of the sequence's offsets. Pointers to member functions are false.

## 4. Class properties
- **POD for the purpose of layout** (Itanium §1.1: the C++03 POD
  definition, clang `isPOD`). A class is *not* POD if any of these holds:
  - it has a base or is dynamic;
  - it has a private or protected non-static data member (a member of a
    `class` declared before any access specifier is private,
    [class.access]/3, also when sema records no access);
  - it has a default member initializer;
  - it has a reference, `_Atomic` or non-POD class member (arrays
    stripped);
  - it has a user-declared constructor, copy assignment or destructor,
    or a non-trivial special member.

  Unnamed bit-fields are ignored ([class.bit]/2).
- **Empty** (Itanium §1.1, clang `isEmpty`). A class is empty when it is
  not dynamic, has only empty non-virtual bases, and every field is
  either a zero-width unnamed bit-field or a `[[no_unique_address]]`
  member of empty class type. A non-zero unnamed bit-field makes the
  class non-empty, as it does in clang.

## 5. Record layout (Itanium §2.4; clang order)
State, all in bits: `size`, `data_size`, `align`, `unfilled_bits`,
`max_field_align` (§8.2; 0 = none), the base offsets and the field
offsets. Every alignment named "capped" below is `min(a,
max_field_align)` when `max_field_align` is not 0.

1. **Initialize.** `align = 8`, then raised to the class's maximum
   `aligned`/`alignas` value (§3.1); that value is not capped.
1a. **Non-virtual bases**, in declaration order (§8.1).
2. **Each field, in declaration order:**
   - **Non-bit-field** (`LayoutField`):
     - Its alignment is `align(T)`.
     - For a `packed` field, or in a `packed` class, the type's
       alignment is replaced by 8 bits. Exception: in a `packed` class,
       a field of non-POD class type that is not itself packed keeps
       its alignment (clang ≥ 15, `-Wpacked-non-pod`).
     - The field's own `aligned`/`alignas` then raises the alignment,
       even when packed. The result is capped.
     - The offset is `alignTo(data_size, field_align)`. In a union it
       is 0.
     - For class types and arrays of them, the empty-subobject map
       (`EmptySubobjectMap`, [intro.object]/9) bumps the offset by the
       field alignment until no two empty subobjects of the same type
       share an address.
   - **`[[no_unique_address]]` field of empty class type**
     ([dcl.attr.nouniqueaddr]/2): it occupies no data, and `data_size`
     is unchanged. It is first tried at offset 0. On a conflict it is
     tried at `alignTo(data_size, align)`, then in steps of its
     alignment. Only `size` grows to cover it.
   - **`[[no_unique_address]]` field of non-empty class type:** it uses
     the class's `dsize` instead of `sizeof`, so later fields may reuse
     its tail padding.
   - **Bit-field** (`LayoutBitField`, System V/AAPCS64 bit-field
     allocation):
     - The unit is `width(T)`. The field starts at `data_size` if it
       does not cross a unit boundary of `align(T)`; otherwise it starts
       at the next one.
     - A zero-width bit-field rounds up to its unit.
     - On x86-64, unnamed bit-fields contribute alignment 1. On AArch64
       they contribute `align(T)`.
     - A `packed` bit-field has alignment 1 bit.
     - Under `#pragma pack(N)`, for a non-zero width, the unit's
       alignment is capped. A `packed` bit-field then takes that capped
       unit alignment (not 1 bit); any other bit-field's alignment is
       capped (clang `LayoutBitField`).
     - Wider than its type (`LayoutWideBitField`, [class.bit]/1): the
       field is allocated as the widest of `unsigned char`…
       `unsigned long long` that fits in the width. The rest is padding.
3. **Flexible and zero-length arrays.** A trailing `T[]` and `T[0]` have
   width 0 and keep their element alignment, so `sizeof` may be 0.
4. **Finish.**
   - `nvsize = size` rounded up to bytes (clang takes `getSize()`,
     which an empty base or `[[no_unique_address]]` member may have
     grown past `data_size`). This is computed *before* the empty-class
     fix-up, so a non-POD empty class has `nvsize` 0.
   - An empty class gets `size = 8` bits.
   - `size = alignTo(size, align)`.
   - POD: `dsize = nvsize = size`. Otherwise `dsize = nvsize`.
   - `nvalign = align` and `preferred_align = align`.
5. **Unadjusted alignment** (clang `ASTRecordLayout::getUnadjustedAlignment`,
   WP-583). Two more values, in bytes, at least 1:
   `unadjusted_field_align` is the maximum `field_align` of step 2 (after
   `packed`, the field's own `alignas` and the cap; a field of class type
   contributes that class's *adjusted* alignment) over the ordinary and
   bit-fields, not the wide bit-fields and not the class's own
   `aligned`/`alignas` of step 1 (clang 19/20). `unadjusted_align` also
   counts each non-virtual base not placed as an empty base at offset 0,
   with its capped `nvalign` (clang 21+, llvm-project#135551).
   `Layouter::type_unadjusted_align(q, bases)` reads one of them for a
   record (looking through typedefs, so a typedef's `aligned` does not
   count) and the type's alignment for any other type. The AAPCS64
   classification uses it (spec/landed/abi/WP-583.md).

`RecordLayout.fields` holds the bit offset of each `Field` declaration,
in declaration order, unnamed bit-fields included. `RecordLayout.bases`
holds each direct non-virtual base (first declaration) with its byte
offset, in declaration order.

## 6. Dump format (`-fdump-record-layouts`)
Byte-identical to clang 19's `DumpRecordLayout` in non-simple mode:
```

*** Dumping AST Record Layout
         0 | struct S
         0 |   _Bool b
     1:0-2 |   unsigned int x
       4:- |   int 
         0 |   struct E e (empty)
         4 |   struct P p
         4 |     int i
         8 |   int (*)(void) fp
           | [sizeof=16, dsize=16, align=8,
           |  nvsize=16, nvalign=8]
```
- **Offset column.** `%10d | ` is followed by two spaces per nesting
  level. A bit-field's offset is `byte:first-last`, or `byte:-` when it
  has width 0, right-aligned in 10 columns.
- **Header.** `{tag} {scoped name}`, then ` {field name}` when nested
  (an unnamed member still prints the space), then ` (empty)` for an
  empty class.
- **Nested classes.** A field of class type is expanded in place, with
  offsets relative to the outermost object. Arrays and `_Atomic` are not
  expanded.
- **Type printing.** Types print in clang's *C* printing policy:
  - `_Bool`, `nullptr_t`, `(void)`;
  - the class of a member pointer prints as a bare tag
    (`int struct C::*`);
  - written class, enum and typedef names print unqualified, without a
    tag keyword;
  - a substituted template parameter prints its canonical replacement,
    whose classes and enumerations carry their keyword and scope
    (`enum E t`, `struct Q *p` in `P<E>`, `F<Q>`);
  - template closers are split (`P<P<int> > *`,
    `PrintOptions::split_closers`).
- **Specialization names** ([temp.names], WP-324). A class template
  specialization, in a header, a scope or a type, is named with its
  arguments as clang's `printTag` does under the C policy
  (`types::write_arg_list_c`): canonical arguments with their scope,
  tag types with their keyword, trailing default arguments omitted,
  values as template arguments (`struct S<int, 4>`,
  `struct P<struct P<char> >`, `struct N<true, 'a', 3>`,
  `struct ns::W<int *>`, `struct Outer<int>::In<char>`). An alias
  template specialization names the class it stands for. Test:
  `tests/conformance/temp.inst/layout-specialization-names.cpp`.
- **Unnamed classes and enums** print `(unnamed struct at F:L:C)` (the
  presumed location of the tag keyword) when `DumpOptions::sources` is
  given, and `(unnamed struct)` otherwise. An anonymous struct or union
  member prints `(anonymous struct at F:L:C)`.
- **Bases** print before the fields (§8.4).
- **Footer.** Printed only for the outermost class.

## 7. Tests (`crates/kiln_abi/tests/`)
- **`layout_rules.rs`.** One test per rule in §3–§6, each naming its
  standard or ABI section. Expected values are hard-coded. When
  `clang++-19` is installed, every model is also dumped by clang and
  compared byte for byte.
- **`layout_vs_clang.rs`.** Seeded random classes, 2000 per target in
  translation units of 40, for both targets. clang runs on at most 8 processes
  at once, and the test takes well under a second.
  - The generator covers:
    - every builtin, `_BitInt`, pointers, function pointers, member
      pointers, references, multi-dimensional and zero-length arrays,
      FAMs, `_Complex`, `_Atomic`, `decltype(nullptr)`, cv qualifiers,
      enums, aligned/under-aligned/vector typedefs, and nested classes
      and unions;
    - narrow, wide, zero-width and unnamed bit-fields;
    - `packed` and `aligned` on classes and fields, `alignas`,
      `[[no_unique_address]]` (empty and non-empty), access specifiers,
      and user constructors (non-POD).
  - Knobs: `KILN_ABI_DIFF_SEED`, `KILN_ABI_DIFF_RECORDS` and
    `KILN_ABI_DIFF_SHOW`.
  - Known divergences go in `XFAIL` with a reason. It is empty.
  - The test is skipped when clang is absent.
  - Since WP-066c it also generates 1–3 non-virtual bases per class
    (35 %; empty bases preferred 40 % of the time, so repeated empty
    types collide) and `#pragma pack(push, N)` (8 %, N ∈ {1, 2, 4, 8,
    16}) around a class.
  - Since WP-078b each base is virtual with p = 0.3 and a non-union
    class gets a virtual function with p = 0.2 (no FAM in a dynamic
    class), so the vptr, primary-base selection (including nearly-empty
    virtual bases and indirect primaries), repeated virtual bases and
    the `(virtual base)` / `(primary virtual base)` dump lines are
    covered. The default seed prints about 1200 virtual-base lines, 800
    primary-base lines and 2400 vptr lines across both targets.
- **`vtable_vs_clang.rs`** (WP-078b). Seeded random polymorphic
  hierarchies, 500 classes per target in translation units of 25: virtual
  and repeated bases (subobject graphs ≤ 48 nodes), overriding,
  covariant returns through non-virtual and virtual bases, pure, deleted
  and `consteval` virtual functions, virtual destructors. Every class has
  an out-of-line key function and a user constructor so clang emits (and
  dumps) its vtable. Each class's `dump_vtable_layout` and every
  `dump_construction_vtable` must equal clang's `-Xclang
  -fdump-vtable-layouts` blocks byte for byte, and `vtt` (with
  `vtt_vtables` and the address points) must name the same
  `getelementptr inbounds inrange(..) (.., ptr @_ZTV../_ZTC.., i32 0, i32
  K, i32 N)` entries as clang's `@_ZTT` initializer, read from the IR it
  writes. Knobs `KILN_VTABLE_DIFF_SEED`, `KILN_VTABLE_DIFF_CLASSES`;
  `XFAIL` is empty. The default seed checks about 4100 vtables and VTTs.
- **`vtable_rules.rs`** (WP-078b). Hand-built probes with values
  transcribed from clang 19 (and cross-checked against it when present):
  non-virtual `this` thunk, virtual `this` thunk with vbase offset
  offsets, the diamond's construction vtables and VTT, a covariant return
  thunk, destructor slots and method indices.
- **`layout_rules.rs`** gains dynamic-class probes (WP-078b): the vptr,
  primary base selection, nearly-empty virtual primary bases, and the
  `(primary virtual base)` label (§8.5).
- **`layout_bases.rs`.** Hand-written cases for §8 with the C++ in doc
  comments and expected `(sizeof, align, dsize, nvsize, base offsets,
  field offsets)` checked against clang 19: the same-type empty-base
  rule, `[[no_unique_address]]` after an empty base, tail-padding reuse
  of non-POD bases, `#pragma pack` capping base and field alignment,
  `alignas` bases, bit-fields after bases, and the subobject preorder.
- **`common/mod.rs`.** A small model that renders as C++ source and as a
  kiln AST built through `AstBuilder` (`RecDef::bases` and
  `RecDef::pack` included). It will be retired for parser-built ASTs
  once the parser accepts every construct it generates.
- **Corpus (`tests/layout/*.cpp`, `kiln_driver/tests/record_layouts.rs`).**
  At least 40 programs parsed by the real front end. `kiln++ -fsyntax-only
  -fdump-record-layouts` must equal `clang -Xclang
  -fdump-record-layouts-complete` byte for byte on both triples, block by
  block, after dropping clang's builtin records (`__NSConstantString_tag`,
  `__va_list_tag`, `std::__va_list`). Without clang the test only
  checks that kiln accepts each program. Base classes join the corpus
  once the parser accepts base clauses (WP-065).
- **`kiln_driver/tests/vtable_layouts.rs`** (WP-078b). Small programs
  run through the real front end. `kiln++ -fsyntax-only
  -fdump-vtable-layouts` must match clang's emission-time dump as a set
  of blocks, with `Original map` sections removed (spec/driver.md).

## 8. Bases, `#pragma pack`, subobjects (WP-066c)
Itanium §2.4 II.2 and clang `ItaniumRecordLayoutBuilder` for
non-virtual bases. The non-virtual part of the algorithm is final;
WP-078b *adds* the steps in §8.5 around it.

### 8.1 Non-virtual bases (clang `LayoutNonVirtualBases` / `LayoutBase`)
Each direct base-specifier that names a complete class and is not
`virtual` is placed in declaration order, before any field (§5 step 1a).
The base's own layout gives `nvsize`, `nvalign`, `size` and whether it
is empty.
- **Empty base.** It is tried at offset 0. If the empty-subobject map
  (§8.3) accepts it there, `size = max(size, base size)` and `data_size`
  is unchanged.
- **Otherwise** it goes at `alignTo(data_size, a)`, where `a` is the
  base's `nvalign` capped by `max_field_align` (§8.2) and at least 1
  byte. While the map rejects the offset, the offset advances by `a`.
  The loop terminates: past the last recorded empty subobject every
  offset fits.
  - A non-empty base sets `data_size = offset + nvsize` and
    `size = max(size, data_size)`. Fields that follow reuse the base's
    tail padding (its `nvsize` excludes it when the base is not POD for
    layout, §4).
  - An empty base placed away from 0 sets
    `size = max(size, offset + base size)` only.
- `align` is raised to the base's `nvalign`, uncapped for an empty base
  at 0 and capped otherwise. `__attribute__((packed))` on the derived
  class does not affect bases (clang ≥ 7 on Linux).
- A class with any base is not POD for layout (§4), so its own `dsize`
  and `nvsize` exclude its tail padding.

Probes (clang 19, both targets):
- `struct E {}; struct E2 : E {}; struct D : E, E2 { char c; };`: `E` at
  0, `E2` at 1 (its `E` would collide with `D`'s), `c` at 0, sizeof 2.
- `struct R : E { [[no_unique_address]] E e; int r; };`: base `E` at 0,
  `e` at 1, `r` at 0, sizeof 4.
- `struct P { int i; char c; P(); }; struct Q : P { char q; };`: `q` at
  5, sizeof 8, dsize 6.
- `struct S : alignas(16) A {}` follows `A`'s alignment: align 16.

### 8.2 `#pragma pack` (clang `MaxFieldAlignment`)
Sema keeps the pack state (spec/sema-class.md §6.1) and records the
value current at a class's `{` in `DeclArena::cold.record_pack:
DeclId → u16` (bytes; absent = none). `ClassDesc::max_field_align` is
that value in bits. A nonzero value caps:
- every field's alignment (after `packed` and `aligned`/`alignas`);
- the bit-field unit alignment and the bit-field alignment;
- the alignment of each non-empty base, and of an empty base not placed
  at 0.

The class's own `aligned`/`alignas` is not capped. `#pragma pack(N)`
does not make a class `packed`: a non-POD member keeps its alignment
up to N.

### 8.3 Empty-subobject map and subobject table
- **Map** (`layout/empty.rs`, clang `EmptySubobjectMap`). A class's
  subobjects are its non-virtual bases at their offsets and its fields
  of class or array-of-class type. `can_place_base` checks a base
  (`CanPlaceBaseAtOffset`) and `can_place_field` checks a field. On
  success, each records the empty subobjects it adds. Offsets at or
  above the class's *largest empty subobject* (the largest over bases
  and class-typed fields of the empty class's size, or of the member's
  own largest empty subobject) are not recorded, except while placing an
  empty base or an overlapping field. All walks use explicit stacks.
- **Subobject table** (`layout/subobject.rs`). `Layouter::subobjects(C)`
  and `kiln_abi::subobjects` return every base-class subobject of the
  most-derived class `C` as `(Subobject, byte offset)`, indexed by
  `SubobjectId` in preorder:
  - 0 is `C` itself (`parent = SubobjectId::COMPLETE`, `base_index`
    0);
  - then each direct non-virtual base's subtree in declaration order,
    with `parent` the subobject it is a direct base of and `base_index`
    its base-specifier's index.

  Repeated bases get one entry per occurrence. The table stops at
  `MAX_SUBOBJECTS` (65 536) entries, because a non-virtual hierarchy
  can have exponentially many subobjects. sema-class.md §3.5
  (`ClassVirtuals`) and codegen use these ids and offsets.

### 8.4 Dump of bases; `-complete`
- **Base lines.** After the class line, the non-virtual bases are
  printed, stably sorted by offset. Each is printed as
  `{off} |   {tag} {name} (base)`, or `(primary base)` (WP-078b), and is
  expanded recursively like a member, with no footer. The fields follow.
- **Footer.** It prints `dsize`/`nvsize`, which differ from `sizeof`
  for a non-POD class.
- **Driver.** `kiln++ -fsyntax-only -fdump-record-layouts[-complete]`
  (driver.md) calls `dump_all_record_layouts`. It dumps every class of
  `record_definitions(ast)`, the order clang 19's
  `-fdump-record-layouts-complete` uses:
  - The classes are the complete, valid, non-dependent definitions.
  - The order is the order the classes were completed
    (`DeclArena::completed_records`, spec/ast.md): a class follows the
    classes defined inside it, top-level classes are in source order,
    and a class inside a member function body follows the class (the
    body is parsed after the enclosing `}`). An implicit instantiation
    ([temp.inst]/2) comes where it was first required to be complete:
    before a class whose member required it (`struct H { S<char, 2> s;
    };` dumps `S<char, 2>` first), and a member class of a
    specialization after that specialization (WP-324).
  - Each class is named as at its closing brace
    (`DumpOptions::at_definition`). An unnamed class later given a
    typedef name for linkage still prints `(unnamed struct at …)`
    there.
  - Templates and invalid classes are skipped.
- **Deviation.** Plain `-fdump-record-layouts` behaves like `-complete`
  (open question A5). The dump is written even when the translation unit
  has errors.

### 8.5 Dynamic classes and vtables (WP-078b)
**Record layout.** `RecordLayout` (kiln_ast `types/layout.rs`) is
unchanged; WP-078b fills `vbases`, `vptr` and `primary_base`. The
algorithm ports clang's `ItaniumRecordLayoutBuilder`
(`layout/record.rs`, `layout/base_info.rs`):
1. **Dynamic** = polymorphic or with a virtual base (clang
   `isDynamicClass`).
2. **Primary base** (II.1, clang `DeterminePrimaryBase`): the first
   non-virtual dynamic base; else the first nearly-empty virtual base,
   in a preorder walk of the base-specifiers, that is not an indirect
   primary base; else the first nearly-empty virtual base that is one.
   Nearly empty = dynamic with `nvsize` of one pointer.
3. **vptr** at 0 (8 bytes, align 8) if the class is dynamic with no
   primary base; otherwise the primary base goes at 0 and §8.1 skips it.
4. **Non-virtual bases and fields** as in §8.1 and §5; then `nvsize`
   and `nvalign` are taken. For a dynamic class they are not
   POD-derived.
5. **Virtual bases** (III, clang `LayoutVirtualBases`), in
   inheritance-graph order (preorder over base-specifiers, each class
   expanded once), skipping each one that is the class's primary base or
   an indirect primary base. Each uses the §8.1 rule at offsets ≥
   `dsize`, and `size` grows to cover it. A virtual base claimed as the
   primary base of a base subobject (clang `BaseSubobjectInfo::Derived`)
   shares that subobject's offset (`AddPrimaryVirtualBaseOffsets`).
- **Base-subobject tree** (`base_info.rs`, clang `BaseSubobjectInfo`):
  one node per non-virtual path plus one per virtual base, built with an
  explicit stack and capped at 2^16 nodes (beyond the cap, nodes have no
  children).
- **Empty-subobject map.** It walks the tree: a base's non-virtual bases,
  the virtual primary base it claimed (at its own offset) and its
  class-typed fields. A field's own class contributes its virtual bases
  at their offsets too (clang `CanPlaceFieldSubobjectAtOffset`).
- **Subobject table** (§8.3). After the non-virtual subtree come the
  virtual bases, once each, in inheritance-graph order, each followed by
  its non-virtual subtree, with `is_virtual` set. A virtual base's
  `parent` is the first subobject whose class names it as a direct
  virtual base. This is the numbering of sema's `subobject_graph`.
- **Dump.**
  - The vptr prints as `{off} |   (C vtable pointer)` before the bases.
  - Non-virtual bases print in declaration order, stably sorted by
    offset.
  - Virtual bases print once, after the most-derived class's fields (and
    after those of a class-typed field's class), as `(virtual base)`.
  - A virtual base is labelled `(primary virtual base)` when its *class*
    is the primary base's class. clang compares classes, so a virtual
    base `P` is so labelled even when the primary base is a non-virtual
    `P` subobject. kiln matches this.

**Vtables** (`kiln_abi::vtable`, §1 signatures). These are ports of
clang 19's `ItaniumVTableBuilder`, `VCallAndVBaseOffsetBuilder`,
`FinalOverriders` and `VTTBuilder`, function by function, in
`vtable/{builder,overriders,classes,vtt,print}.rs`. Components, address
points, thunks and method indices are clang's.
- **Inputs:**
  - `crate::layout` (primary bases, base offsets, subobjects);
  - the override lists `ast.decls.cold.overrides`, written by sema
    (WP-078a);
  - the method kinds: destructors take two slots, and `consteval`
    virtual functions take none (clang `hasVtableSlot`).
- **Construction vtables and VTTs.**
  - `vtable_layout` returns the complete group.
  - `construction_vtable(most_derived, base)` returns the group used
    while subobject `base` is built. Its address points name subobjects
    of `most_derived`.
  - `vtt_vtables` lists the groups the VTT points into. Index 0 is
    `COMPLETE`, then the construction groups in VTT order.
  - `vtt` lists `VttComponent { vtable_index, base }`. The address
    point it holds is the group's `address_points` entry for `base`.
  - Both are empty for a class without virtual bases.
  - Codegen derives the IR form of an entry from these:
    - `K` is the vtable of the group whose range holds the address
      point (`vtable_starts`);
    - `N` is the address point minus that vtable's start;
    - the symbol is `_ZTV<class>` for group 0, else
      `_ZTC<class><offset>_<base>`.
- **`VTableLayout` fields** (kiln_ast `class.rs`; WP-078b adds
  `vtable_starts` and `method_thunks`, and `Thunk::{method, this_class}`):
  - `address_points` point at the slot after the RTTI. One may equal its
    vtable's end, for a vtable with no function slots.
  - `method_indices` count from the primary address point. They include
    the methods of the primary-base chain, and a destructor's entry is
    its complete-object slot. Construction groups carry them too, keyed
    to the base class.
  - `thunks` maps a slot to its adjustment.
  - `method_thunks` lists, for each overrider declared in the class, the
    thunks to emit (clang `Thunks`; empty for construction vtables).
  - `Thunk.this_class` is the class of `Thunk.method`.
- **Bounds.** Every walk is bounded. The following answer `TooComplex`
  and never panic:
  - a dynamic chain deeper than 4096 (`MAX_DYNAMIC_DEPTH`). The builders
    recurse once per level on the compiler worker's stack, as clang's do.
  - more than `MAX_SUBOBJECTS` base paths;
  - more than 2^26 builder steps in one query (a vtable group, a
    construction group or a VTT; `Classes::refuel`). Every recursive
    walk ticks once per call, and the final-overrider collection once
    per class visited and once per method an overrider replaces
    eagerly. The steps are linear in the depth of a single-inheritance
    chain (about 6 per level and class, WP-1503), so the budget bounds
    what multiplies: virtual-inheritance lattices, whose subobject and
    construction-group walks grow with the number of paths.
- **Per-class and per-method memos** (`Classes`, WP-1503; each a fact of
  its key alone, so the order of the queries changes no answer):
  - `all_overridden(m)`: the methods `m` overrides transitively (clang
    `ComputeAllOverriddenMethods`), deduplicated with a set;
  - `paths_to(derived, base)`: the `paths(derived)` entries of class
    `base`, through an index built once per class (the this- and
    return-adjustment searches no longer scan every subobject);
  - `find_nearest_overridden` answers from the first direct override when
    it is declared in the last primary base (the chain case) and from
    `all_overridden` otherwise; `add_methods` keeps its primary bases in a
    set beside the list.
  - The final-overrider map (`overriders.rs` `OvMap`) in which every
    method has one entry with one overrider (a single-inheritance chain,
    also below a virtual base merged into it; WP-1520) replaces only the
    entries of the methods an overrider directly overrides; an entry
    naming an overrider whose own entry was replaced later forwards to
    it, resolved once (`OvMap::materialize`) before a merge and before
    the map is read. With single entries this is what the eager walk
    writes. clang's eager walk over every transitively overridden method
    is quadratic in the depth; once a merge gives some method a second
    entry or overrider (`OvMap::multi`: a class reached along two paths)
    the map replaces eagerly.
  - Construction groups (`template.rs`, WP-1650). The construction
    group of class `B` laid out at `off` in layout class `L` depends on
    `L` only through `P = (off, L's offset of each virtual base of B)`:
    every layout-class offset the builders compute is `P[s] + c` for one
    symbol `s` (`Off`, which also carries its value; every decision and
    every hash key uses the value, so a build is unchanged). A
    construction build records the vcall, vbase and offset-to-top
    components and the address points as such forms, and each
    comparison between forms of two different symbols (a nearly empty
    virtual primary base at its derived class's offset or not, a
    `this` adjustment's base offset, an overrider at its slot's
    subobject) with its outcome. `Classes` keeps the last recorded group
    per class (at most one per class); a later construction group of
    the same class with the same virtual-ness whose `P` gives every
    recorded comparison the same outcome is that group with the forms
    evaluated at `P`, without final overriders or a walk. A form that
    names a virtual base outside `B`'s (not expected) disables the
    record. Complete groups record nothing. `check_depth` is answered
    once per class, and a class's subobject table is built once per
    session (`Classes::subobject_table`, which `VTableSession` shares).
    So a single-inheritance chain of depth n below a virtual base builds
    each class's group once (O(n) each) and evaluates the others: the
    cost of a construction group is its size, the j+1 address points
    of class `S_j`'s group (its primary chain shares one vptr; clang
    lists them all, and its builder is cubic over such a chain). The
    -O0 IR of the chain is O(n^2) by the ABI and is now what the time
    follows (a 300-deep chain with a virtual destructor, release: 7.2 s
    before, 0.85 s after; 92.9 G instructions before, 8.2 G after).
  None of this is stored on `ClassInfo`: a class without virtual
  functions has the same record as before.
  `Incomplete` covers a missing definition, a missing override-list
  entry, no unique final overrider, and an unknown subobject.
- **Dump** (`-fdump-vtable-layouts`; byte-identical to clang 19 for each
  block):
  - `dump_vtable_layout` prints `Vtable for`, `Thunks for`, `Virtual base
    offset offsets for` and `VTable indices for`.
  - `dump_construction_vtable` prints `Construction vtable for ('B', off)
    in 'D'`.
  - `dump_vtable_group` prints the class's dump followed by its VTT's
    construction vtables.
  - `dump_all_vtable_layouts` (driver `-fdump-vtable-layouts`,
    spec/driver.md) prints every group in `record_definitions` order.
  - Names: classes and scopes print as clang's `printQualifiedName`
    (a class template specialization in a scope with its canonical,
    scoped arguments: `O<n::X>::I`); methods as clang's
    `PredefinedExpr::ComputeName(PrettyFunctionNoVirtual)`, the
    function `kiln_ast::dump::pretty_function` that also spells
    `__PRETTY_FUNCTION__`: the pattern's parameter and return types as
    written and the `[T = int, N = 3]` list (`void A<int, 3>::f(T) [T =
    int, N = 3]`; conformance `class.virtual/vtable-template-member-names.cpp`,
    WP-1816).
  - Deviations from clang:
    - clang's `Original map` sections are not printed. They are
      debugging state that clang accumulates across classes.
    - Order and repetition: clang dumps in emission order and may repeat
      a construction vtable; kiln dumps each group once.
- **Coverage.** Implicit virtual destructors and implicitly declared
  members appear in the slots as sema declares them (WP-067a); explicit
  constructors and destructors work (conformance
  `class.cdtor/vbase-construction-vtables.cpp`), though the driver
  differential still uses key functions only. Conformance tests pin both
  dumps with `expect: layout` and `expect: vtables` (spec/harness.md
  "Layout and vtable tests", WP-084). They and
  `kiln_driver/tests/{record,vtable}_layouts.rs` split the dumps with
  `kiln_abi::dump_blocks`, which encodes the order and `Original map`
  deviations above.
- **`VTableSession`** (WP-414): a translation-unit session over the
  free functions above. One `Layouter` and `Classes` fact cache is shared
  by every query, and `vtable_layout`, `construction_vtable`, `vtt`
  (`VttLayout`: the VTT entries with the groups they name) and
  `subobjects` (`SubobjectTable`: each subobject with its offset and a
  `(class, offset)` → `SubobjectId` index) are cached per class. Each
  query is refuelled to the builders' full step budget (`Classes::refuel`),
  so a session returns exactly what the free functions return, each of
  which runs in a fresh session. Codegen holds one per module.

### 8.6 Landed (WP-079): class lowering, argument passing, mangling, member pointers
- **Record lowering** (`irtype.rs`, clang `CGRecordLowering`):
  - the vptr comes first, then non-virtual bases and fields, then
    virtual bases;
  - a class whose non-virtual size differs from its size also gets a
    `%struct.S.base` subobject type (`IrType::RecordBase`,
    `getBaseSubobjectLLVMType`);
  - a potentially-overlapping field (`[[no_unique_address]]` of
    non-empty class type) is stored as its class's base-subobject type,
    as the layout places it, so later fields may use its tail padding
    (WP-158);
  - a union whose non-virtual size (its data size) is short of its size
    also gets a `%union.U.base` type, lowered as the union padded to its
    data size (clang 19 `lowerUnion(isNonVirtualBaseType)`), which a
    potentially-overlapping member of that union type uses (WP-289);
  - `IrRecord::base_index` and `vbase_index` map each base to its
    element;
  - a `_BitInt(N)` member, array element or object is the integer of
    its ABI size (`i256` for `_BitInt(200)`), unless LLVM allocates that
    `iN` in a different number of bytes than the type's size, when it is
    the byte array `[size x i8]` (`_BitInt(129)`: `i129` allocates 32
    bytes, the type 24; clang `typeRequiresSplitIntoByteArray`); a value
    is loaded and stored as the integer of the size either way
    (`IrTypes::convert_load_store`, clang `convertTypeForLoadStore`),
    and a constant initializer of a byte-array slot is emitted as bytes
    (WP-465; `tests/codegen/bit_int_wide_record.cpp`);
  - padding (clang `insertPadding`) fills the gap before each member
    with storage. Those members are disjoint and sorted by offset: an
    empty `[[no_unique_address]]` member has no storage (several may
    share an offset, with each other and with the next member), a
    potentially-overlapping one is stored as its base-subobject type,
    and a bit-field run as its access units. That is an internal
    invariant (clang's `assert(Offset >= Size)`): the gap is a
    `checked_sub`, debug-asserted, and a violation drops the padding
    rather than wrapping. No diagnostic, since no input reaches it
    (WP-294; `tests/layout/nua_overlap_bitfields.cpp` and
    `tests/codegen/record_type_nua_bitfields.cpp` cover both shapes on
    both triples);
  - no member, element or value is ever `i0` (invalid IR): a builtin
    without a size (an error or dependent placeholder, which only an
    undiagnosed instantiation failure lets reach codegen) lowers to
    `i8`, like the other unrepresentable builtins (`IrTypes::builtin`;
    WP-582, spec/landed/codegen/WP-582.md);
  - LLVM `DataLayout` vector sizing (`IrTypes::size_align` and codegen's
    `Cg::ir_layout`, WP-3946): neither target specifies `v` alignments in
    its data layout, so `<N x T>` has both alloc size and ABI alignment
    equal to `next_power_of_two(ceil(elem_bits * N / 8))` with no 16-byte
    cap (`x86_fp80` lanes are 80 bits, matching `DataLayout::getTypeSizeInBits`).
    On AArch64 (where C++ vector alignment caps at 16 bytes), a record or
    union containing a >16-byte vector whose C++ size or field offset is
    not a multiple of the vector's LLVM ABI alignment lowers to a packed
    IR struct `<{ ... }>` in both type lowering and constant emission
    (`tests/codegen/vector_record_array_const.cpp`,
    `tests/conformance/ext.vector/vector-record-array-stride-run.cpp`).
- **Argument passing** (`call.rs`): `can_pass_in_registers` follows
  clang's `canPassInRegisters`. A class with a non-trivial copy or move
  constructor or destructor, or with all of them deleted, is passed
  indirectly and returned via `sret`.
- **Mangling** (`mangle.rs`): the Itanium mangler covers classes,
  templates, structor variants (C1/C2/D0/D1/D2), local entities and
  member pointer types. It is checked against clang by
  `kiln_codegen/tests/mangle_vs_clang.rs` over `tests/mangle/`. A GNU
  `__restrict` method qualifier is left out of a member function's
  nested-name (`int T::f() const __restrict` is `_ZNK1T1fEv`, as clang's
  `mangleNestedName` writes only `V` and `K`) but kept in a
  pointer-to-member function type (`M1TrKFivE`; WP-1091,
  `tests/mangle/restrict_method.cpp`).
- **Member pointers** (Itanium §2.3; clang `ItaniumCXXABI` with
  `UseARMMethodPtrABI` on AArch64):
  - A data member pointer is an `i64` byte offset. Null is `-1`.
  - A member function pointer is `{ i64 ptr, i64 adj }`. Null has
    `ptr == 0`.
  - On x86-64, `adj` is the `this` adjustment, and a virtual function's
    `ptr` is its vtable offset plus 1.
  - On AArch64, `adj` is `2 * adjustment + is_virtual`, and `ptr` is the
    plain vtable offset.
  - Conversion between base and derived scales the adjustment by 2 on
    AArch64.
  - Calling convention: an `i64`, or `{ i64, i64 }`. On x86-64 the pair
    is passed in two INTEGER eightbytes; on AArch64 it is coerced to
    `[2 x i64]`. Codegen is in spec/codegen.md §7.

### 8.7 Landed (WP-080): vtable and RTTI mangling and layout
- **Mangling** (`mangle.rs`): `_ZTV` (vtable), `_ZTI` / `_ZTS` (type_info
  and its name, for any type), `_ZTT` (VTT), `_ZTC<derived><offset>_<base>`
  (construction vtable), and thunks `_ZThn<off>_` (non-virtual `this`
  adjustment), `_ZTv<off>_<vcall>_` (virtual), `_ZTch...h...` /
  `_ZTcv...` (covariant). Destructor thunks mangle the D1/D0 target.
- **Vtable layout** (`kiln_abi::vtable`, Itanium §2.5): per group, vcall
  and vbase offsets, offset-to-top, RTTI, then the slots. A virtual
  destructor takes two slots (D1, D0). `vbase_offset_offsets` gives the
  (negative) byte offset of each vbase-offset word from the address
  point.
- **RTTI layout** (Itanium §2.9.5): every type_info starts
  `{ ptr vtable + 16, ptr name }`. `__si_class_type_info` adds the base
  pointer; `__vmi_class_type_info` adds `i32 flags, i32 base_count` and a
  `{ ptr, i64 offset_flags }` per direct base; `__pointer_type_info`
  adds `i32 flags, ptr pointee`. Enums, functions and arrays have no
  extra fields.
- **VTT** (Itanium §2.6, `kiln_abi::vtable::vtt`): the class's own
  primary vtable address point, then per non-virtual base with virtual
  bases its sub-VTT (construction vtable `_ZTC`), then the secondary
  virtual pointers, then the virtual bases' sub-VTTs. Codegen reads two
  indices from it: a base subobject's sub-VTT index (the first component
  pointing into its construction vtable) and a secondary vptr's index
  (the component for that subobject at address point 0 of the group).
  The base-object structor of a class with virtual bases takes the VTT
  as a second, implicit `ptr` parameter after `this`.
- **RTTI names of unit-local types** (WP-1651): under libstdc++ the
  `_ZTS` string of a type local to the unit starts with GCC's `*`, so the
  library compares its `type_info` by address; the rule, its exceptions
  and the switch are spec/landed/abi/WP-1651.md. This is a deliberate
  difference from clang (docs/status/deviations.md), re-checked per
  target by WP-1818: kiln's targets are aarch64 and x86-64 Linux, where
  clang 22 and 19 write no marker and use unique RTTI (no
  `classifyRTTIUniqueness` non-unique bit, which clang sets only for
  Apple arm64, not a kiln target); under libc++ (which compares name
  addresses) kiln's names are clang's on both targets
  (tests/codegen/rtti_local_names_libcxx.cpp,
  expr.typeid/unit-local-type-info-libcxx-run.cpp).
- **Member function pointers to virtual functions**: see 8.6 (x86-64
  `ptr = offset + 1`; AArch64 `adj = 2 * adj + 1`).

### 8.8 Landed (WP-107): `__int128`
- Layout 16/16 on both targets (§3); mangling `n` / `o`, also through the
  implicit `__int128_t` / `__uint128_t` typedefs (`tests/mangle/int128.cpp`).
- Calls: AArch64 passes and returns `i128` (an even general-register
  pair, AAPCS64 C.8); x86-64 coerces to `{ i64, i64 }`, two INTEGER
  eightbytes, on the stack when fewer than two registers remain.
  IR-exact on both triples (`tests/codegen/int128.cpp`,
  `tests/codegen/int128_ops.cpp`).

### 8.9 Landed (WP-075): closure types
- **Linkage** (`is_unnumbered_closure`, `has_internal_linkage`,
  `is_unique_external`, `type_externally_visible`): a closure type with
  a mangling number (spec/sema-lambda.md §3.5) takes its context's linkage; one without has
  no linkage, its members are internal, and a type built from it has no
  linkage. A namespace-scope variable whose type, or a function whose
  parameter types, have no linkage is unique-external (clang
  `getLVForNamespaceScopeDecl`): emitted `internal`, keeping its name.
  The context is the closure's owner (clang `getLVForClosureType`): a
  closure initializing a variable is externally visible only if that
  variable is, its template arguments included ([basic.link]/15: a
  lambda in `vt<(anonymous)::X>`'s or `VM::v<(anonymous)::X>`'s
  initializer is `internal`, not a `linkonce_odr` that two units would
  merge); one created in a member function's default argument takes the
  function's linkage whether or not the function is inline (an
  out-of-line `DA::f`'s `_ZZN2DA1fEiEd_NKUlvE_clEv` is `linkonce_odr`;
  WP-3942, `tests/codegen/lambda_linkage_templated_contexts.cpp`,
  `tests/codegen/lambda_linkage_default_arg_owner.cpp`,
  `basic.link/templated-closure-linkage-two-units-run.cpp`).
- **Mangling** (`mangle.rs`, Itanium §5.1.8): a numbered closure is
  `<closure-type-name> ::= Ul <lambda-sig> E [ <number> ] _` (`Ul..E_`
  for number 1, `Ul..E0_` for 2, ...), its signature the call operator's
  parameter types (`v` for none; a generic lambda's invented parameters
  as `T_`-style template parameters at the lambda's level). An unnumbered
  one mangles as an unnamed class, `$_N`, from the module's
  `AnonIds` table (clang `getAnonymousStructId`: per function for a
  class in a function, shared by its redeclarations, else one
  module-wide counter), numbered in
  first-mangled order: codegen names an internal-linkage definition when
  it is deferred, as clang `EmitGlobal` does, so a closure in a later
  template argument of an earlier internal function takes its `$_N`
  before the closures in that function's body (WP-802,
  `expr.prim.lambda.closure/internal-closure-name-numbering-run.cpp`).
  The module-wide counter counts all IDs assigned so far, including
  IDs assigned by per-function counters. Codegen reserves names for
  internal inline members of anonymous classes, including local
  classes, when it handles their definitions. A closure's own methods
  take their names at first reference. The Clang 19 comparison
  `tests/codegen/lambda_internal_emission_number.cpp` covers both target
  triples (WP-3954).
  Eager constexpr instantiations also reserve their internal names when
  their completed definitions reach codegen, including the names of
  closures in default arguments (WP-3984).
  A closure created in a default argument in a class definition
  mangles in that function's local scope with `d [<number>] _` (the
  parameter counted from the last, clang `mangleLocalName`). This includes
  a friend function template whose defining declaration is written in
  the class. In other instantiated defaults of inline functions,
  including constexpr functions, closures use the same numbering stream
  as the function body, including across redeclarations, and mangle
  without `d_` (WP-4050). If an explicit specialization's out-of-class
  default is first instantiated before its definition, the closure keeps
  an internal name so it cannot collide with the body closure from a
  translation unit that sees the definition first. One created in the initializer
  of a variable or data member has `<closure-prefix> ::= [ <prefix> ]
  <unqualified-name> M` (a substitution candidate), or `<template-prefix>
  <template-args> M` for a variable template specialization (clang
  `mangleClosurePrefix`; WP-182: `_ZNK2vtIiEMUliE_clEi`). A closure type
  whose context is a class inside a function (a local class, or the
  closure type of a lambda in the function: a generic lambda's default
  template argument, spec/sema-lambda.md §3.5) is no <local-name> but a
  <nested-name> whose prefix holds the function as a plain
  <unqualified-name> (clang's lambda exception to its local-class rule,
  from its 19 ABI on: `_Z2tkIN2a3UlTyvE_UlvE_EEiv`; inside that
  function's own local names the prefix is a back-reference, `NS_UlvE_E`;
  `in_local_class_closure`, WP-2628). The closure's members stay local
  names. `decltype(auto)` is
  `Dc`; an undeduced `auto` / `decltype(auto)` (`Da` / `Dc`) is not a
  substitution candidate (clang `isTypeSubstitutable`; WP-203: a nested
  generic lambda's return is `Da`, not a back-reference).
  `tests/codegen/lambda_names.cpp` and
  `tests/codegen/lambda_default_arg_template.cpp` check it IR-exact
  (symbols included) against clang.

### 8.10 Landed (WP-131): local entities of template instantiations
- **Linkage** (`fn_shares_local_linkage`): a local class, and hence its
  members, takes its function's linkage when that function is inline
  *or a template instantiation*. This covers a function template
  specialization (implicitly or explicitly instantiated) and a member of
  a class template specialization that is not explicitly specialized
  (clang `getLVForLocalDecl`: `isInlined() ||
  isTemplateInstantiation(TSK)`). Otherwise the local class has no
  linkage and its members are internal. The function's linkage counts
  its template arguments (WP-801): a local class or closure type of
  `f<(anonymous)::A>`, a unique-external specialization, is internal
  like `f<A>` itself, as are its members and static locals; they are
  never `linkonce_odr`, which would let the linker merge two
  translation units' distinct lambdas.
- **Discriminator** (`AnonIds::local_tag`): `Z <encoding> E <entity>
  [<discriminator>]`. A named class or enumeration declared directly in
  a function, after the first one of the same name there, gets `_0`,
  `_1`, ..., `__10_` (Itanium §5.1.6; clang's mangling number, counted
  per name in declaration order). A member of such a class carries its
  class's discriminator after the whole nested name
  (`_ZZ1fvEN1M1gE_0v`). The table is built in one pass over the
  declarations, on the first use. clang numbers *internal* local
  classes in first-mangle order instead; kiln uses declaration order
  for those too, which differs only when a later same-named class is
  mangled first. `tests/codegen/local_class_template.cpp` checks this.
- **Typedef- and alias-named unnamed tags** (WP-4122, WP-4237, WP-4263 Stages 1–3):
  namespace-scope, class-scope, class-template, and function-local
  unnamed classes, unions, and enumerations named by a `typedef` or
  alias-declaration (`using L = struct { ... };`, `using E = enum { ... };`,
  `[dcl.typedef]/9`) carry `typedef_for_anon` for linkage and mangling
  (including external/module linkage in named modules; no-linkage unnamed
  namespace-scope tags without `typedef_for_anon` omit `W<module>`).
  Function-local ones participate in the function's shared unnamed-tag
  numbering (`unnamed_tag_ctx`), so in externally visible functions a
  subsequent plain unnamed local tag gets `Ut0_` and a subsequent
  typedef/alias-named unnamed local tag gets the shared unnamed-tag
  discriminator `_<n>` (`tests/mangle/local_anon_multi.cpp`,
  `tests/mangle/local_anon_numbering.cpp`, `tests/mangle/alias_anon_tag.cpp`,
  `tests/conformance/temp.deduct/alias-anon-local-class-mangle-ir.cpp`).
  In non-externally-visible functions (non-inline, `static`, `static inline`,
  unnamed-namespace, or template specializations with internal arguments), plain
  unnamed tags use `$_N` without advancing the counter while typedef-named
  unnamed local tags still share the counter (`1A`, `1B_0`). At class scope,
  typedef-named unnamed member tags do not consume `Ut_` numbers.
  `TemplateTables::anon_window_tags` and `Mangler::suppressed` (preserved across
  nested partial manglers via `Mangler::sub_mangler`) suppress a tag to
  `Ut_` / `Ut<n>_` or `$_N` without a trailing local discriminator for
  `mangle_decl`, `mangle_structor`, `mangle_guard`, and `mangle_ref_temporary`,
  while keeping `1L` for late-named symbols: vtables, VTT, RTTI, thunks,
  `C5`/`D5` structor comdats (`tests/codegen/local_anon_structor_comdat.cpp`),
  `_ZTA`, `_ZTW`/`_ZTH`, and static locals (and their guards).
  Sema populates `anon_window_tags` via an order-independent request graph
  (`crates/kiln_sema/src/templ/anon_window.rs`, carried in PCH snapshots):
  `tags(E) = (seed(E) ∪ ⋃_{U → E} tags(U)) \ pins(E)`, least fixpoint, for
  eligible entities (instantiated user-provided functions excluding implicit,
  in-class-defaulted, deleted, and inheriting special members, lambda
  conversions/invokers, and non-generic lambda `operator()`; and instantiated
  variable template specializations / static data members). This matches clang
  19 and 22 across `tests/mangle/local_anon_window.cpp`, STL a14
  (`tests/conformance/mangle/local-anon-window-stl-run.cpp`), and two-TU ODR
  link-and-run tests (`crates/kiln_driver/tests/local_anon_mangle.rs`), while
  deliberately remaining ODR-safe and order-independent in the six clang
  departures D1–D6 (`tests/conformance/mangle/local-anon-window-d{1..6}-*-ir.cpp`,
  xfail) and PCH (D7). D1, D2, D4, D5 and D6 are permanent departures; D3
  (non-generic lambdas reached from a tagged dynamic initializer) is the
  optional Stage 4. Stage 3 (`crates/kiln_sema/src/bmi_image.rs`) collects
  `Scopes::anon_typedefs` after `walk_roots` so local unnamed classes and
  their `typedef` / `using` aliases inside function and template bodies retain
  `typedef_for_anon` across BMI declaration images (no `IMAGE_VERSION` bump),
  giving identical mangling across plain `#include`, PCH replay, PCH snapshot,
  header-unit BMI kind-1/2, named-module BMI kind-1/2 replay, and blanked-source
  BMI declaration images (`crates/kiln_driver/tests/local_anon_mangle.rs`).
  The `anon_window_tags` themselves need not be persisted in a BMI: the
  importer re-instantiates the templates and recomputes them.

### 8.11 Landed (WP-140): inline-asm target rules (`asm.rs`)
Per-target (aarch64, x86_64) data and checks behind clang's `TargetInfo`
asm hooks, shared by sema and codegen: `ConstraintInfo` and
`validate_output_constraint` / `validate_input_constraint` (alternatives,
`+`/`=`/`&`, tied numbers and `[name]`s, immediate classes),
`validate_constraint_modifier` (the aarch64 `w`/`x` width warning),
register and clobber names (`is_valid_register_name`, `is_valid_clobber`,
`normalized_register_name`), `global_register_size_mismatch` (clang's
`validateGlobalRegisterVariable` for GNU global register variables:
`None` when unsuitable, else whether the size differs; WP-327, spec/sema.md
[dcl.stc]), `machine_clobbers`, `simplify_constraint`
(clang's `SimplifyConstraint`), and the template parser
`analyze_asm_string` (pieces: text, operand with modifier; clang's
errors) with `generate_asm_string` producing LLVM's `$`-syntax as bytes.
x86-64 `f` (any x87 stack register) is refused in an `=` output; in a
`+` output it sets `ConstraintInfo::x87_stack`, which sema refuses from
`-fclang-compat=22` as clang 22 does (`invalid output constraint '+f' in
asm`, any alternative; clang 19 accepts it and llc may then abort; `t`
and `u` stay valid outputs, plain or read-write; WP-1543, tests
`dcl.asm/x87-*-x86_64.cpp`).
Not implemented: other targets, immediate range validation of operand
sizes.

### 8.12 Landed (WP-171): `va_arg` classification
`call::classify_va_arg(tys, q) -> VaArgInfo { kind, needed_int,
needed_sse }`: on aarch64 the parameter classification (`aarch64_arg`;
the register counts are unused), on x86_64 `x86_arg(q, 0, named =
false)` with its GPR/SSE counts (both zero means the argument is read
from memory; an unnamed vector wider than 128 bits always is, at every
AVX level, spec/landed/abi/WP-1418.md).
On aarch64 the register-offset and stack round-up of `va_arg` use the
unadjusted alignment, as the classification does (WP-583).

### 8.13 Landed (WP-176): register passing and call-order details
- *`can_pass_in_registers`* (`call.rs`, clang `canPassInRegisters` under
  the Itanium C++ ABI): a class is passed indirectly when any copy or
  move constructor or the destructor is non-trivial and not deleted, or
  when every copy/move constructor is deleted. There is no "a trivial
  copy constructor suffices" shortcut (that is the MSVC x64 rule), so a
  class with a trivial copy constructor and a user-provided move
  constructor goes in memory. Golden: `tests/codegen/class_nontrivial_move_abi.cpp`.
  Only eligible members count ([special]/6, WP-1109): a copy/move
  constructor that is deleted or `not_selected` (constraints unsatisfied,
  or less constrained than one of the same signature; spec/sema-class.md
  §4.7.2) is skipped, as clang skips `isDeleted() ||
  isIneligibleOrNotSelected()`, so `K(const K&) requires B = default;
  K(const K&) {}` goes in registers for `B` true. Golden:
  `tests/codegen/abi_matrix_eligible.cpp`.
- *Call IR order* (codegen): a call whose aggregate result is ignored
  gets no destination, so its `sret`/coerce temporary is made after the
  arguments' `agg.tmp`s (clang `AggExprEmitter::withReturnValueSlot`);
  a virtual call loads its callee from the vtable after the arguments
  are evaluated (`Callee::Virtual`, resolved in `call_vals_to`).
- *`typeid` constants*: a `const std::type_info*` or `&typeid(T)` in a
  constant initializer folds to `PtrBase::TypeInfo(T)` (oven `freeze`/
  `thaw`) and is emitted as the RTTI global `_ZTI...` (`consts.rs`).
  Golden: `tests/codegen/typeid_constant.cpp`.
- *Aggregate conditional*: `c ? a : b` of class type emits each arm
  into the destination slot (clang `AggExprEmitter::
  VisitAbstractConditionalOperator`; a constant condition emits one arm).
- *Reference members in aggregate init*: the initializer is bound
  (`emit_ref_binding`) and its address stored into the member's slot
  (`init_field_lvalue` uses `field_lvalue_init`, clang
  `EmitLValueForFieldInitialization`), never stored through the member.

### 8.14 Landed (WP-117): template mangling
- **Members of class template specializations** defined out of line
  mangle with the specialization's arguments (`N <template-prefix>
  <template-args> <name> E`). Templated definitions (patterns, partial
  specializations, dependent friends) are never emitted
  (`ModuleCx::is_templated`). Implicitly instantiated static data
  members are `linkonce_odr` in a comdat. `tests/mangle/out_of_line.cpp`.
- **Class-type and vector NTTPs**: `Xtl <type> <fields> E` (clang's trimming of
  trailing zero members), `Xtl <vec-type> <lanes> EE` for GNU/clang vector
  NTTPs including bit-packed `bool` ext vectors and x86-64 `x86_fp80`
  `long double` vectors (trailing `+0`/`false` lanes dropped, `-0.0` kept;
  WP-3896, WP-3913, `tests/codegen/nttp_vector.cpp`,
  `tests/mangle/nttp_vector_long_double.cpp`), `cv <type>` for whole-object
  array/pointer NTTPs with qualification or bound-dropping conversions
  (`lvalue_path` compares via `consts::designate` → `AstNames::same_unqualified`
  (`TypeContext::similar`), WP-3914, `tests/mangle/nttp_array_qual.cpp`), `so` subobject paths for pointers or
  references at an offset or subobject, `di` designators for unions, and
  `_ZTA` template parameter objects. `tests/mangle/class_nttp.cpp`. For
  class-type NTTP array members, kiln recursively strips cv-qualifiers from
  array element types (`A<N>_<T>`, e.g. `tl1AtlA2_iLi1ELi2EEE`), matching
  Clang 19 and Clang 22 (`mangleValueInTemplateArg`'s `getUnqualifiedType`;
  GCC 16.1 keeps `A<N>_K<T>`, while kiln follows clang, its oracle, for class
  NTTPs and preserves `A<N>_K<T>` for `_ZTA` frozen constant objects in all
  reflection-mangling modes; WP-4356, `tests/mangle/nttp_const_array_member.cpp`).
  Pointers and references to frozen constant objects (`PtrBase::Const`, e.g. P3491R3
  `reflect_constant_array` / `reflect_constant_string` / `define_static_*`
  results) mangle in GCC 16.1's length-prefixed source-name form
  `L _Z <len> _ZTA <value> E` (built in a fresh substitution table via
  `mangle_const_object`, WP-4293, WP-4418): array-to-pointer decay at offset 0
  (`define_static_string("ab")`, `define_static_array(a).data()`) omits `so`
  and writes `[X]adL_Z<len>_ZTA...E[E]`. A whole-array address retains `so`
  with the array referent type when its type is deduced or reflected.
  An explicitly typed argument or field keeps the GCC spelling. Named
  member and index subobjects use `dt`/`ix` around
  `L_Z<len>_ZTA...E`. An anonymous aggregate step uses its first named
  field, and a base step is omitted when the following field name uniquely
  identifies its subobject. A repeated base field uses GCC's cast to the
  base branch that contains it. A reflected `void*` uses a cast and `so`
  to preserve both its pointer type and the subobject it designates.
  GCC 16.1 can encode a complete array element and its secondary bases
  with the same name. Kiln uses that name for the first secondary base
  and keeps `so` for the other values.
  Inside `mangle_const_object`, arrays keep `const` element
  qualification (`const T[N]` → `A<N>_K<T>`, matching `[dcl.array]` and GCC
  16.1; non-array objects such as empty `reflect_constant_array`'s
  `std::array<T, 0>` drop top-level `const` as for `TemplateParamObject`).
  Codegen emits
  every mangleable `PtrBase::Const` object, including `define_static_array`
  and `define_static_string` storage, as a `@_ZTA<value>`
  template parameter object (`linkonce_odr` in its own comdat when externally
  visible, `internal` when TU-local via `Ast::const_object_linkage` and
  `mangle::const_object_externally_visible`, and never `unnamed_addr`,
  matching GCC 16.1; compiler-internal objects holding non-template-argument
  relocations such as `__builtin_source_location()`'s string-literal pointers
  stay private `.constant` globals). `define_static_string` and 1-byte
  character arrays (`char`, `signed char`, `unsigned char`, `char8_t` — both
  top-level and nested inside class/array/union members, NUL-terminated or not,
  `const`-qualified or not — WP-4355, WP-4398, WP-4417) therefore emit their own
  COMDAT `@_ZTA` global (with unsigned-byte literals using the element's
  qualified type — `LS_<u8>E` when `const`-qualified, `La<u8>E`/`Lc<u8>E`/
  `Lh<u8>E`/`LDu<u8>E` when unqualified — on both `-fsigned-char` and
  `-funsigned-char`, emitting GCC's inner `tl <array-type> ... E` wrapper for
  non-empty top-level non-NUL-terminated char arrays and non-empty direct union
  member char arrays, and narrowing bit-field literals whose width is strictly
  smaller than their declared type's width to the narrowest standard integer
  type of the same signedness. For example, `int:3` uses `a` and
  `unsigned:5` uses `h`. `bool` uses `b` at width one and `h` at wider
  widths, including padding (WP-4417). Scalar `signed char`/`char`
  members keep signed `Lan1E`/`Lcn1E`, and C++20 class-NTTP
  `TemplateParamObject`s via `mangle_param_object` continue to follow Clang
  19/22) rather than sharing `.str` storage with string literals: by `[meta.reflection.array]` and `[temp.param]/8`, equal
  template parameter objects across translation units denote the same object
  and must compare equal at both compile time and run time (`[expr.eq]/3`,
  `[expr.const]`), whereas string literals are potentially non-unique
  (`[intro.object]/9`) and `std::is_string_literal(define_static_string(...))`
  is `false`. A member pointer
  value converted along a base path is `mc <type> adL <member> E
  <offset> E`, `<offset>` being clang's `getMemberPointerPathAdjustment`
  from the record layouts; when a class on the path has no layout the
  mangler records the member and codegen reports
  `cg_member_pointer_no_layout`, an internal error, rather than mangle a
  `0` adjustment (WP-3903). A pointer formed through `.*` names the union
  members the member pointer's access path takes, as a member access
  would (spec/oven.md "Union member designators";
  `tests/mangle/nttp_member_pointer_union.cpp`).
- **`<template-param-decl>`** (clang 18+, cxx-abi #47): `Tn <type>` /
  `Tp` before the argument of an overloadable function template's
  non-type parameter whose type is dependent or undeduced. `Dc` is
  `decltype(auto)`. Variable template specializations are `_Z1vIiE`.
- **Dependent template-specialization types** in signatures
  (`dependent_spec`): the template's unscoped name (`St`-prefixed in
  `std`), or `N <template-prefix> <template-args> E` when it is nested,
  then the arguments, e.g. `St16initializer_listIT_E` and `N1N1WIT_EE`.
  A template template parameter is `T_` (a substitution candidate,
  `Sub::TemplateParm`, the same one used when it is a template argument)
  followed by its arguments. `tests/mangle/dependent_spec.cpp`.
- Constrained parameters, requires-clauses and `Dk` placeholders: §8.16.
- **Reflection arguments** (`std::meta::info` values): by default
  (`-fkiln-reflection-mangling=gcc`, WP-909) GCC 16.1's
  `L Dm <kind> <entity> E`, where the info type itself is `Dm`, the same
  in every TU with the reflectee's linkage and link-compatible with
  g++-16; under `-fkiln-reflection-mangling=kiln` the vendor literal
  `L u6__info <kind> <entity> E` (the same kind letters and entity
  encodings). The grammar, the per-kind table and the
  linkage rule are spec/reflection.md §8.3; `spec/landed/abi/WP-501.md`
  (superseding the TU-local `L u6__info <id> E` of WP-485).
- **Dependent reflected template-ids** (WP-1250). A reflect-expression of
  a template-id that is still dependent in a signature (a decltype return
  type, a parameter type through a dependent template argument, a
  requires-clause) writes, in both modes:
  - a function template-id (`^^g<T>`, `^^ns::operator== <T>`,
    `^^S<T>::template m<int>`) and a variable template-id (`^^vt<T>`,
    `^^ns::nv<T>`) as `de <unresolved-name>`, with its qualifier (`sr`)
    and its template arguments: `…KILDmde1gIS0_EEE`,
    `…KILDmdesr2nsEoneqIS0_EEE`, `…KILDmdesr2nsE2nvIS0_EEE`;
  - an alias template-id (`^^AT<T>`) as `ta <alias> <args> _ <aliased
    type>`, not as the aliased type (`ty`), which is a different
    reflection: before WP-1250 `p(T, K<^^AT<T>>)` and
    `p(T, K<^^TT<T*>>)` had one symbol.

  Declarations that differ only in the reflected template-id's arguments
  or qualifier are distinct ([temp.over.link]/5), and across TUs a
  `linkonce_odr` comdat folds equal symbols silently, so a lossy
  spelling is a miscompile, not a diagnostic. The rule: in gcc mode kiln
  writes g++-16's spelling where that spelling is injective, and keeps
  its own otherwise (each such case is a GCC 16.1 ABI bug, listed below);
  in kiln mode the arguments are always kept. g++-16 equals kiln for
  `^^vt<T>` (`de2vtIS0_E`) and for an alias whose parameters all appear,
  deducibly ([temp.deduct.type]/8), in its defining-type-id: gcc mode
  then writes the aliased class specialization's arguments as GCC does
  (`ta2ATIPS0_E_2TTIS2_E`), which determine the alias's
  (`mangle::reflect::alias_args_recoverable`); kiln mode writes the
  alias's own (`ta2ATIS0_E_2TTIPS0_E`). Deduced forms are the type
  parameter, compounds of deduced parts, a class template
  specialization's type, template and bare non-type arguments, an array
  bound (`template <class T, int N> using Arr = TT<T[N]>` matches GCC's
  `ta3ArrIA3_iE_2TTIS0_E`) and a recoverable alias; anything else is
  conservatively not deduced.

  A parameter that appears only in a non-deduced context
  ([temp.deduct.type]/5: a nested-name-specifier, a decltype operand)
  is still recoverable from one specialization's spelling when its
  argument there is dependent: the qualifier then stays a dependent name
  and is written structurally ([temp.dep.type]), carrying the argument
  (WP-1260). So gcc mode also writes GCC's form when every alias
  parameter is deduced or, with a dependent argument (a non-empty pack
  whose elements are all dependent, for a pack), appears in a dependent
  qualifier (`typename RC<T>::type`, `typename RN<N>::type`,
  `RC<T>::template X<U>`) or a decltype (`decltype(T{})`,
  `decltype(sizeof(T))`) of the defining-type-id, through nested aliases
  and class specialization arguments
  (`mangle::reflect::alias_args_preserved`). `^^D<T>`, `template <class
  T> using D = typename RC<T>::type`, is g++-16's `ta1D_N2RCIS0_E4typeE`;
  `^^D2<T, int>` (`typename RC2<T, U>::type`) `ta2D2_N3RC2IS0_iE4typeE`;
  `^^DP<T, int>` (`TT2<typename RC<T>::type, U>`)
  `ta2DPIN2RCIS0_E4typeEiE_3TT2IS4_iE`; nested `^^D<AT<T>>`
  `ta2N1_N2RCI2TTIPS0_EE4typeE`; `^^DT<T>` (`decltype(T{})`)
  `ta2DT_DTtlS0_EE`. This is decided per specialization, so the two forms
  mix within one alias: a dependent qualifier makes the aliased type
  dependent, a resolved one makes it the resolved type, and a kiln form
  always has an argument list (`I…E`) that differs from the aliased
  type's, so no gcc-form symbol equals a kiln-form one.

  Otherwise an alias with a parameter that is not deduced writes its own
  arguments in both modes, dependent or not: one that does not appear
  (`template <class T, class U> using F = TT<T>`, `ta1FIS0_iE_…`;
  `f<^^F<int, long>>` is `…ta1FIilE_2TTIiE…`; `template <class T> using
  ND = int`, `^^ND<T>` is `ta2NDIS0_E_i`), one in a non-deduced context
  whose argument is not dependent (`D = typename RC<T>::type`, a
  remove_const: `f<^^D<const int>>` is `…ta1DIKiE_i…`, g++-16's `ta1D_i`
  is also `D<int>`'s; `^^DP<const int, T>` is `ta2DPIKiS0_E_…`), or an
  alias of a non-class type that does not name it (`using V = void`).
  The symbols are `spec/landed/abi/WP-1250.md` and
  `spec/landed/abi/WP-1260.md`; the tests are
  `tests/conformance/expr.reflect/template-id-signature-*-run.cpp`,
  `template-id-nondeduced-*-run.cpp` and the driver's
  `gcc_dependent_template_id_link` and `gcc_nondeduced_alias_link` (a
  kiln object linked with a g++-16 one).
- **Known divergences from GCC 16.1.** Reflection-specific, where GCC's
  spelling gives distinct declarations one symbol and g++-16 fails to
  assemble a TU holding both ("symbol … is already defined";
  `expr.reflect/template-id-signature-collide-run.cpp`, `xfail(gcc)`);
  kiln keeps the information and so does not link with g++-16 for these
  (WP-1250):
  - a dependent function template-id is `ft <name>` without its
    arguments (`^^g<T>` and `^^g<T*>` are both `ft1g`,
    `^^ns::operator== <T>` is `ft2nseq`, `^^Q::m<T>` is `ft1Q1m`);
  - a dependent qualified variable template-id drops its qualifier
    (`^^ns::nv<T>` and `^^nv<T>` are both `de2nvIS0_E`);
  - an alias template-id is its aliased type's (class specialization)
    arguments even when they do not determine the alias's (`^^F<T, int>`
    and `^^F<T, long>` are both `ta1FIS0_E_2TTIS0_E`; `^^D<int>` and
    `^^D<const int>` are both `ta1D_i`; non-dependent too; `^^ND<T>` and
    `^^ND<T*>` with `ND = int` are both `ta2ND_i`; `^^DP<int, T>` and
    `^^DP<const int, T>` are both `ta2DPIiS0_E_…`, a qualifier with a
    non-dependent argument resolving;
    `expr.reflect/template-id-nondeduced-collide-run.cpp`);
  - g++-16 rejects `^^S<T>::template m<int>` and `^^T::template m<int>`
    at substitution ("'m' was not declared", a rejects-valid), so those
    have no GCC symbol; kiln writes `desr1SIS0_EE1mIiE`.

  Also, beside a constrained function template's symbol g++-16 emits an
  alias without the constraint (`_Z2q1IiEvT_` for `_Z2q1IiQ…EEvT_`, its
  ABI-compat name; not reflection-specific); kiln emits only the
  constrained one, which is what GCC's callers reference.

  Not reflection-specific, found by WP-501's `gcc_link_compat`; kiln
  follows clang here:
  - GCC writes `L` before the members of an anonymous namespace
    (`N12_GLOBAL__N_1L5anonvE`);
  - an empty non-type pack argument is `JE` in GCC but `TpTnDmJE`-style in
    clang and kiln (`_Z2pkIJEEiv` vs the clang form);
  - an `sr` whose qualifier is a template-id closes one `E` earlier in GCC
    and counts substitutions differently (`…EE1cfp_ES1_` vs `…EEE1cfp_ES0_`);
  - GCC gives template static data members `STB_GNU_UNIQUE` binding (`nm`
    letter `u`; kiln emits a weak `V`).

### 8.15 Landed (WP-172): abi tags and dependent signature types
**abi_tag.** `[[gnu::abi_tag("a","b")]]` / `__attribute__((abi_tag(...)))`
is an `AttrKind::ABI_TAG` node whose `a` is the interned symbol of the
sorted, de-duplicated tags joined by `,` (a non-string argument is
`parse_attribute_requires_string`). Without arguments (`b` = 1 until the
subject is known, clang `handleAbiTagAttr`) it tags a named inline
namespace with the namespace's name (`inline namespace __test1
__attribute__((abi_tag))` gives `_Z1fB7__test1v`,
`tests/mangle/abi_tag_namespace_no_args.cpp`); on any other declaration
it is `'abi_tag' attribute takes at least 1 argument` and dropped. On a
namespace that is not inline, or inline and anonymous, it is
`'abi_tag' attribute on {non-inline|anonymous} namespace ignored`,
non-inline checked first, with or without arguments (WP-3844).
`mangle::abi_tags(ast, d)` finds the tags of a declaration: any redecl
carrying the attribute, else the template pattern (`template_info`,
`spec_info` of the primary) or the instantiation source
(`instantiated_from`). For an instantiated *function* member of a class
template clang 19 looks only at the pattern's definition when one exists
(an out-of-line `template<class T> int Y<T>::f(){}` without a repeated
tag mangles untagged); static data members and member templates of
non-templates keep the declaration's tag. Since sema copies a pattern's
attributes onto its instantiations (WP-182), an instantiated function, a
non-explicit function specialization and the pattern of a member template
instantiated with its class never use their own attributes: their tags
come from the walk above (for the member template, from the original
member's definition: `X4<int>::X4<int>(int)` is untagged when the
out-of-line `template<class T> template<class U> X4<T>::X4(U){}` is). Tags mangle as `B<source-name>`
each, after the unqualified name (identifiers, `C2`/`D2`, operator codes),
and a tagged namespace-scope variable is mangled (`_Z1vB1x`) rather than
emitted under its plain name. Standard substitutions: §8.20; namespace tags and implicit tags
from return and variable types: §8.21.

**Dependent signature types** (`mangle/dep.rs`, clang `CXXNameMangler`):
a dependent template specialization is the unscoped template name plus
arguments at namespace scope or directly in `std`, else
`N <template-prefix> <args> E`; a template template parameter is `T_`
(candidate `Sub::TemplateTemplateParm`). `typename P::id` is
`[Ts|Tu|Te] N <prefix(P)> <id> E` and `P::template id<A>` is
`N <prefix(P)> <id> <args> E`, where the prefix of a nested-name-specifier
is nothing for `::`, the namespace prefix, the template prefix plus
arguments of a specialization (the specialization the candidate) or the
type, and for an identifier level `<prefix> <id>` (a candidate, clang
≥ 15); a dependent template name `P::template id` is itself a candidate.
A dependent unary transform is `u <spelling> I <base> E`
(`u20__remove_reference_tIT_E`). A value-dependent template argument
(an `Expr` or `Profile` argument, the profile's first expression) follows
`mangleExpression`: literals unwrapped (`Li1E`, `Lb1E`, `LDnE`), anything
else in `X ... E`; parentheses, implicit casts, `ConstantExpr` and
substituted parameters are transparent; a parameter reference is `T_`;
`DependentScopeDeclRefExpr` is an unresolved name (`sr` levels of the
qualifier as written, a template parameter or `decltype` level an
unresolved type with no closing `E`, a specialization level its source
name and its arguments as the qualifier writes them, without the
defaulted ones the canonical type adds, so `R<T>::value` for
`template <class, class = void> struct R` is `sr1RIT_EE5value` (WP-783),
else `E` after the levels); unary/binary operator,
`qu`, `st`/`sz`, `at`/`az`, `u11__alignof__` and `cv`/`sc`/`cc`/`rc`/`dc` encodings;
`sp <expr>` for a pack expansion, `sZ <param>` for `sizeof...`,
`u <trait> <type>* E` for a type trait, `cl <callee> <args> E` for a call
and an `UnresolvedLookupExpr` as an unresolved name (the parser records
the written qualifier of a qualified function template-id,
`set_template_id_qualifier`, so `std::declval<T>()` is
`clsr3stdE7declvalIT_EE`). A dependent `decltype(e)` is `Dt <expr> E` for
an id-expression or member access, else `DT <expr> E`. A builtin function a
dependent call names is `L_Z <source-name> E` (clang `mangleDeclRefExpr`;
WP-726: `DTclL_Z16__builtin_strlenEfp_EE`). An array whose bound is value-dependent
is `A <expr> _ <element>` (`const wchar_t (&)[N]` is `RAT__Kw`, `T[N + 1]`
is `AplT0_Li1E_T_`; WP-686, `tests/mangle/dependent_array.cpp`), never
the vendor placeholder, which would merge overloads on the element type. The arguments of
a dependent specialization of a known template group those of its
parameter pack into one `J ... E` (clang's converted list:
`NS_3tupIJDpT_EE`). A function parameter named in a `decltype` of the
signature is `fp [cv] [n-1] _` / `fL <L-1> p [cv] [n-1] _` (WP-298):
`Mangler::fn_depth` is clang's `FunctionTypeDepth`, one level for the
encoded function's bare function type and one per nested function type,
less one while that type's result is mangled, so `-> decltype(x + y)` is
`DTplfp_fp0_E`, `f(T x, decltype(x))` is `DtfL0p_E` and a parameter type
`void (*)(decltype(x))` gives `fL1p_` (`tests/mangle/decltype_function_param.cpp`).
The nesting `L` is that depth less the parameter's own function-scope
depth (WP-305; clang `mangleFunctionParam`: `FunctionTypeDepth -
getFunctionScopeDepth() - in-result`), so a parameter of a nested
function declarator named in that declarator's own `decltype`
(`void f(T a, auto (*p)(T b) -> decltype(a + b))`: `DTplfL0p_fp_E`) is
`fp`. The scope depth is the number of prototype scopes enclosing the
parameter's own ([basic.scope.param]), stored in the high byte of
`ParamData::flags` (`ParamData::scope_depth`, set by
`Sema::act_on_prototype_param` and `act_on_requires_param`, kept by
substitution) and part of the canonical profile of a parameter reference
in a `decltype` (`types/profile_expr.rs`), as clang profiles a
`ParmVarDecl` by depth and index: `decltype(a)` for an outer and an inner
`a` at the same index are different types. `fn_depth` is pushed, as
clang pushes `FunctionTypeDepth`:
- once around the encoded function's name (`Mangler::encoding`), so its
  template arguments, template-head requires-clause and a closure named
  in it see one additional level. The bare function type separately
  pushes the current depth (WP-4060). The function's own name encodes
  `-> decltype(v + 1)` as `DTplfp_Li1EE`. A local closure named in a
  function prototype includes its enclosing function's encoding at the
  additional level, where that result is `DTplfL0p_Li1EE`;
- once around a closure's `Ul <lambda-sig> E` parameters (a generic
  lambda's `decltype(x)` in an `operator()` name is `fL1p_`);
- for a trailing requires-clause, one level in its result (its
  parameters are the function's: depth 0 after re-entering its scope); a
  template-head clause uses the depth of its context;
- for a requires-expression with parameters, one level for `rQ <param
  types>` and one in result for its requirements; its parameters have
  scope depth = the enclosing prototype scopes plus enclosing
  requires-parameter clauses (`Sema::requires_param_scopes`, kept by
  `act_on_start_requires_params`/`act_on_end_requires_params`), and a
  requires-expression's body is no scope of its own.
A pattern parameter named in its own signature is substituted with the
signature (a nested declarator's parameter, in `Sema::unowned_params`,
or the function's own when only its type is substituted for deduction
against a target type): `Subst::nested_prototype_param` makes a fresh
parameter keeping index and scope depth, as clang's
`TransformFunctionTypeParams` does (`tests/mangle/function_param_depth.cpp`).
An expression clang has no encoding for either is clang's error at its
innermost unencodable subexpression, in a template argument, a `decltype`
operand, a dependent array bound (WP-593, `spec/landed/abi/WP-933.md`) and
a requires-clause (§8.16): `cannot yet mangle expression type <kind>`,
`?: operator with omitted middle operand cannot be mangled`, `cannot yet
mangle __datasizeof expression`; the placeholder kiln writes into the name
meanwhile (`XLi0EE`, `u7unknown`) is never emitted. Every other kind has
its encoding (WP-1736, "Every expression kind" below). WP-818's rules (§8.29) cover the cases the
standard-library sweep found: non-dependent `sizeof`, substituted
`sizeof...` and enumeration parameters, dependent CTAD, alias templates
and template template parameters in qualifiers, the injected-class-name
in constraints, and abi_tag ordering. The
template-parameter-declaration prefixes `Tn`/`Tp` are §8.14's (WP-117);
the dependent template-specialization types there are the ones above
(`dependent_tst`, with a pack's arguments grouped by `converted_args`).
**First spelling per canonical type (WP-790).** clang keeps, in each
canonical dependent node (template specialization type, dependent
template specialization, `DependentDecltypeType`,
`DependentSizedArrayType`, `DependentAddressSpaceType`), the expressions
of the spelling that first
created it, and mangles every later spelling of that canonical type
from them. kiln does the same: when `Canon` interns a new canonical
type of those kinds, `Types::note_arg_origin` records the written
`ArgListId` (only when it holds an expression argument) and
`Types::note_expr_origin` the written `ExprId`, keyed by the canonical
`TypeId`, first writer wins. The mangler reads them back
(`Types::arg_origin`, `Types::expr_origin`, falling back to the
profile's first expression) for the `compound` TST/DTST/decltype/array
cases and for `dep.rs`'s `type_prefix` and unresolved types. So the
choice is per enclosing canonical type, not per expression profile:
`R<T>::value` and `R<T, void>::value` profile alike, so
`EI<R<T>::value, T>` and `EI<R<T, void>::value, T>` are one canonical
type; if a signature writes the first, both mangle `RIT_EE`, while
`EI<R<T, void>::value, T *>` written first makes both `T *` forms
`RIT_vEE`, in the same TU, as clang 19 (kiln used to take the profile's
first expression in the TU for every enclosing type). Across
TUs the names agree whenever the TUs agree on the first spelling, which
is the same hazard clang has (`tests/codegen/dependent_expr_first_spelling.cpp`
for both orders in one TU, `tests/conformance/temp.over.link/dependent-expr-first-spelling-two-units-run.cpp`
for two linked TUs).
**Expression forms and member qualifiers (WP-1029).** `__extension__ e`
mangles as `e`, but makes a `decltype` operand `DT`. An imaginary literal
is `L <complex type> <zero real> _ <imaginary> E` (`LCd0000000000000000_4000000000000000E`).
A pack-index expression `p...[i]` writes nothing, and a pack-index type
is its pattern while dependent and its own substitution candidate. A
member access on an explicit object of dependent type keeps its
qualifier as spelled: the first level is its identifier with no
substitution (`t.T::f()` is `sr1TE1f`). Elsewhere a typedef level is its
own name (`sr1P4SelfE`), a namespace alias its alias name, a
substituted template parameter an unresolved type (`srS0_1m`) and a
class template specialization its template-id (`sr1BIiEE1f`). A
specialization the qualifier names without a written template-id (the
current instantiation, `C::` or `C<X>::` in a member of `C<int>`) is
clang's `Type::Record` case, the bare `sr1CE1f` (WP-1169,
`tests/mangle/current_instantiation_qualifier.cpp`). Inside an
uninstantiated expression (such as a `requires`-clause), a bare
injected-class-name qualifier `C::` (`TypeView::InjectedClassName`) is
clang's `Type::InjectedClassName` case, the bare class name `1C`
(`sr1CE5value`, `sr1C2InE1Q`, `sr1C1EE2e1`), whereas an explicit
template-id `C<T>::` (`TypeView::TemplateSpecialization`) keeps its
template arguments (`sr1CIT_EE5value`, `sr1CIT_E2InE1Q`); qualified
references through an unentered dependent member class or enumeration
mangle as unresolved names (`sr...`) rather than `L_Z...E`, and a
dependent template-template argument `C::template M` / `C<T>::template M`
naming the current instantiation mangles its canonical injected-class-name
qualifier `sr1CE1M` (WP-4303,
`tests/mangle/injected_class_name_qualifier.cpp`, identical in clang 19
and clang 22). The
expression profile keeps those spellings apart (spec/types.md §7.2).
Details, before/after names and the sweep: `spec/landed/abi/WP-1029.md`.
**Pack indexes, lambdas, unresolved qualifiers (WP-1060).** A
`pack...[i]` that template substitution resolved still writes nothing:
clang 19 and 22 keep a non-dependent `PackIndexingExpr` in the
signature, so `Y<1, 2>::g` with `decltype(u + I...[1])` is `DTplfp_E`
(`TemplateTables::pack_index_origin` maps the selected element to its
pack-index expression). A lambda-expression in a dependent signature is
`L <closure type> E` (clang `LambdaExprClass`): the closure of
`decltype([]{ return 12; }())` in a template parameter type is
unnumbered, `$_N`. A lambda in a default template argument is a new
closure type at each use ([temp.param]/10, as clang), numbered then per
<lambda-sig> in the template's namespace or class (clang
`getCurrentMangleNumberContext` in an instantiation): two uses of
`template<class T = decltype([]{})> int f()` call `f<UlvE_>` and
`f<UlvE0_>`; the closure has its namespace's or class's linkage, none at
file scope. Non-member unresolved names (`gs`, `sr`, `srN`) were audited
against clang for global-, nested- and template-qualified names and need
no change. Details: `spec/landed/abi/WP-1060.md`.
**Substituted packs, default arguments, new initializers (WP-1214).**
A pack substituted while a class template is instantiated, into a
member template's signature that still expands the member's own pack
(`R<S, I>` in `tup<R<C, I>...>` of a member of `conn<idx<I...>>`), has
no Itanium production; clang 19 and 22 write the vendor token
`_SUBSTPACK_`: a non-type pack (`SubstNonTypeTemplateParmPackExpr`) is
`X_SUBSTPACK_E` as a template argument and no substitution candidate, a
type pack (`SubstTemplateTypeParmPackType`) a bare `_SUBSTPACK_` and a
candidate like any type (`tl<T, U>...` in a member of `ty<T...>` is
`2tlIJ_SUBSTPACK_T_EE`). A template template parameter pack
(`SubstTemplateTemplateParmPack`, WP-1359) is the bare `_SUBSTPACK_` as
a template name, clang's `mangleType(TemplateName)` spelling (clang 19
and 22 crash before writing it): `TTs<Us>...` in a member of
`S<template<class> class... TTs>` is `Dp_SUBSTPACK_IT_E`, and
`W<TTs, Us>...` is
`Dp1WI_SUBSTPACK_T_E`. A default argument (`CXXDefaultArgExpr`) or
default member initializer (`CXXDefaultInitExpr`) in a non-dependent
subexpression of a dependent operand mangles as the expression it stands
for (`h()` is `clL_Z1hiELi3EE` for `int h(int = 3)`). A braced list
mangles its elements as written (clang `mangleInitListElements` on the
syntactic form): the value- and default-member-initialized members the
semantic form fills in are dropped, `A{}` is `tl1AE`. A designated
initializer in a template expression uses the preserved syntactic list.
It encodes each field (`di`), index (`dx`), or range (`dX`) in order
before the initializer. Written braces have their own `il … E` encoding,
so `.a.y = 3` and `.a = {.y = 3}` encode differently (WP-4552).
A new-expression with any initializer is `pi` (`il` when braced) with a constructor
call's arguments inlined, default arguments included, so a
default-initialized class with its implicit constructor call is `new B`
`nw_1BpiLi1ELi2EE` for `B(int = 1, int = 2)` and `new Q` `nw_1QpiE` for
an aggregate, while `new int` stays `nw_iE`; the expression profile
keeps the initialization style (`new B(3)` and `new B{3}` are not
equivalent). Tests: `tests/mangle/substituted_pack.cpp`,
`tests/mangle/default_arg_operand.cpp`,
`tests/codegen/mangle_substituted_pack.cpp`,
`tests/conformance/temp.over.link/substituted-pack-two-units-run.cpp`.
**`sizeof`, `alignof`, `__alignof__`, `__datasizeof` (WP-1226).** clang
19 and 22 (`mangleExpression`, `UnaryExprOrTypeTraitExprClass`) agree. A
non-instantiation-dependent operand is the result's integer literal,
typed as the integer type it is implicitly converted to, else `size_t`:
`alignof`/`__alignof__` of an expression naming a variable or data
member is that declaration's alignment (`decl_align`, `alignas`
included), `__datasizeof` a class's `dsize` (a POD's size), any other
type's size, and the preferred alignment is the ABI one on both
targets. A dependent `sizeof` is `st <type>` / `sz <expr>`, `alignof`
`at <type>` / `az <expr>`; GNU `__alignof__` is the vendor extended
expression `u11__alignof__ <type> E`, or `u11__alignof__ <template-arg>
E` for an expression (a non-primary one wrapped in `X ... E`), the form
since clang 12 (libstdc++'s `aligned_storage<sizeof(T)>::type` is
`N...15aligned_storageIXstT_EXu11__alignof__N...21__aligned_storage_msaIXstS1_EE6__typeEEEE4typeE`).
A dependent `__datasizeof` or `vec_step` has no encoding (clang's
"cannot yet mangle __datasizeof expression"; kiln's
`cg_cannot_mangle_trait`, at the operand as clang 22, where clang 19 gives
no location). Tests:
`tests/mangle/trait_operand.cpp`, `tests/codegen/mangle_alignof_operand.cpp`,
`tests/conformance/temp.over.link/alignof-operand-two-units-run.cpp`.
**Closures in function template signatures (WP-1077).** A lambda in
a function template's return type, parameter type or NTTP type is
substituted with the signature whenever deduction forms a
specialization (clang runs `DeduceTemplateArguments` in the pattern's
context): the closure is numbered per <lambda-sig> in the pattern,
shared across specializations, and mangles as the pattern's local
entity, `_ZZ3retT_ENKUlvE_clEv` for `ret<int>`, `UlvE0_` for the next
specialization. A repeat of an existing specialization numbers nothing.
A member's signature substituted while its class template is
instantiated is numbered in the class specialization
(`_ZNK1SIiEUlvE1_clEv`). Such a closure has its owner's linkage
(`closure_signature_fn`: the pattern's, through `tag_externally_visible`
and `has_internal_linkage`), so it and the specializations naming it are
`linkonce_odr`. The specialization's own name keeps the pattern's
unnumbered closure, `_Z3retIiEDTL3$_0EET_`, as clang. A call with a non-empty explicit
template argument list substitutes the signature, a trailing return type
included, once more in the explicit-argument step, so `ret2<int>`'s
closure is `UlvE0_` (WP-1086; the counting rule is spec/sema-lambda.md
§3.5). A member template's signature substituted during class
instantiation has a never-dependent closure (clang `LDK_NeverDependent`,
spec/sema-lambda.md §9, WP-1141): `decltype` of it is the closure type,
`_ZN1SIiE4mretIiEENS0_UlvE_ET_`, and a generic one's parameters keep
their depth, `NS0_UlTL0__E_E` (`tests/mangle/lambda_in_member_template_signature.cpp`).
One difference remains (xfail repro): clang resolves the address of an
explicit template-id more than once in some conversions and deduces
templates for an address that a non-template matches, which number more
closures than kiln (spec/sema-lambda.md §3.5). Details:
`spec/landed/abi/WP-1077.md`.

**Every expression kind (WP-1736).** `Mangler::expression_node` decides
each `ExprKind` (an exhaustive match; `docs/status/static-gaps.md`
GAP-041 lists the kinds that are errors). clang 22 is the oracle, and
clang 19 agrees on every form below:

- `sizeof...` of a function parameter pack is `sZ <function-param>`
  (`sZfp_`), of a template parameter pack `sZ <template-param>`, also
  when substitution has replaced it by its length
  (`Templates::size_of_pack_origin`). A pack bound to elements some of
  which are pack expansions (`Al<int, U...>` with `template <class... T>
  using Al = A<sizeof...(T)>`) is clang's partially substituted
  `SizeOfPackExpr`, `sP <template-arg>* E` (`XsPiDpT_EE`): substitution
  records the partial arguments on the expression it forms
  (`Templates::size_of_pack_partial`).
- A `decltype` or GNU `typeof` qualifier is an unresolved type even when
  it is not dependent, the type it denotes and no closing `E`:
  `&decltype(ll)::operator()<T>` is `adsrN2llMUlDpT_E_EonclIT_E`,
  `decltype(s)::g(t)` is `clsr1S1gfp_E` (a class there is its plain
  name, which LLVM's demangler does not read; GNU c++filt does).
- A rewritten comparison (`CXXRewrittenBinaryOperator`) is its written
  operator and operands, `X{} != X{}` is `netl1XEtlS0_E`, not the `!(a ==
  b)` it means.
- A designated initializer is `di <source-name>`, `dx <index>` or `dX
  <first> <last>` per designator, then the initializer
  (`ildi1afp_di1bLi2EE`).
- A function parameter pack of an enclosing class template expanded in a
  member template's pattern (`FunctionParmPackExpr`) is clang's vendor
  form `v110_SUBSTPACK <function-param>`.
- `co_await` / `co_yield` (never in a signature, [expr.await]/2) are
  clang's vendor forms `v18co_await` / `v18co_yield`, the unary
  `co_await` operator `aw`; `CXXStdInitializerListExpr` is its operand.
- References to non-dependent locals or parameters of a template
  (`int t`, `int n`) carry `ExprDeps::LOCAL` rather than
  `ExprDeps::INSTANTIATION` (`AstBuilder::decl_deps`, `spec/ast.md` §5.1),
  matching clang's `computeDependence(DeclRefExpr *)`: a `decltype` whose
  operand names only such locals (`decltype(t + 1)` of an `int t`) is not
  dependent (its type, `i`, not `DTplfp_Li1EE`), and `sizeof(n)` or
  `noexcept(h(n))` with a non-dependent parameter `n` folds in a template
  signature (`ILm4E`, `plfp0_Lm4E`, `ILm0E`;
  `tests/mangle/template_local_fold.cpp`) rather than mangling as an
  instantiation-dependent expression.
- Pack indexing writes nothing, as clang 22 (§ "Expression forms and
  member qualifiers"); the `sy` production GCC 16 uses is not clang's.
  An expression splice follows GCC 16.1, `DS <expression>
  [<template-args>] E`, and a reflection `L <info-type> <reflection> E`
  (clang 22 has no P2996 encoding).

The kinds clang reports as "cannot yet mangle expression type" (the
GNU and vendor builtins `__builtin_choose_expr`, `_Generic`,
`__builtin_offsetof`, `__func__`, `__builtin_LINE()` and the other
source locations, `__builtin_bit_cast`, `__array_rank`,
`__is_lvalue_expr`, `__builtin_shufflevector`,
`__builtin_convertvector`, vector element access, `__builtin_va_arg`,
the atomic builtins, statement expressions, compound literals, `#embed`)
are the same errors; the kinds that never reach a mangled operand
(initialization forms of a function body, recovery, transparent nodes)
are errors too, which clang asserts on. Tests:
`tests/mangle/expression_kinds.cpp` (with the `// demangles:` round
trip through llvm-cxxfilt / c++filt),
`tests/conformance/temp.over.link/expression-kinds-two-units-run.cpp`,
`crates/kiln_driver/tests/codegen.rs::unmangleable_kinds_are_clangs_errors`.

- **Dependent and instantiation-dependent `noexcept(...)`, alias-template
  substitutions, and canonical member-pointer function types** (WP-4211,
  WP-4238):
  - `Mangler::function_type` encodes both value-dependent
    `ExcSpec::DependentNoexcept` (via `expr_origin`) and dependent /
    instantiation-dependent `ExcSpec::NoexceptExpr` as `DO <expression> E` in
    **every** C++ standard mode (including C++11 and C++14, where non-dependent
    `noexcept` / `noexcept(true)` / `throw()` omit `Do` and
    `TypeContext::function_with_flags` marks dependent `noexcept(expr)` on a
    function type `INSTANTIATION_DEPENDENT` without `DEPENDENT` so canonical
    type identity still ignores the exception specification).
  - `Mangler::normalize_ty` checks `INSTANTIATION_DEPENDENT && !DEPENDENT`
    *before* peeling outer sugar (`desugar_for_mangle`), matching clang's
    `mangleType`:
    - `desugar_for_mangle` stops at any non-alias `TemplateSpecialization`
      (matching clang's `mangleType` desugar loop). An unqualified non-alias
      `TemplateSpecialization` whose canonical type is `Record(d)` (e.g.
      `Box<void() noexcept(N)>` in C++14 or `Two<char>` reached through
      `first<Two<char>, typename T::X>` under `-fclang-compat=22`) mangles its
      written arguments while keying its substitution by `Sub::Decl(first(d))`.
    - When peeling stops at a still instantiation-dependent non-dependent node
      (e.g. `void_t<typename T::X>*` in `TnPvLPv0E`, or `void(*)() noexcept(N)`
      in C++14), it skips canonicalization and pushes an unmatchable
      `Sub::Opaque` slot.
    - When outer instantiation-dependent sugar (such as an alias template
      `first<A, typename T::X>` or `always_mptr<typename T::X>`) peels to a
      non-instantiation-dependent type `top`, `top` is mangled un-canonicalized
      and keyed by `Sub::Type(top)`. Under `-fclang-compat=22` alias arguments
      keep their written sugar (`ParenType` around function types in
      `void(*)()` / `void(S::*)()`, `Elaborated` qualifier sugar on `S*` and
      `T S::*`, `Typedef` on `Int*`, and pre-C++17 exception specifications on
      alias template arguments), so `za(first<void(S::*)(), typename T::X>,
      void(S::*)())` mangles `M1SFvvEMS1_FvvE`; under `-fclang-compat=19` alias
      arguments are canonicalized at alias substitution, giving `M1SFvvES3_`.
  - `Mangler::bare_function_type` mangles the signature of the specific
    redeclaration recorded on `spec_info.from` when it is a redeclaration of
    the template's pattern (the latest valid non-friend declaration visible at
    the point of specialization), matching clang when pre-C++17 redeclarations
    differ in parameter/return exception specifications or alias sugar.
  - `Mangler::member_pointer` emits a directly-canonical `TypeView::Function`
    pointee without looking up substitutions and pushes `Sub::Opaque`, while a
    sugared pointee (such as `Paren(Function)` inside a non-canonical
    `MemberPointer`) falls through to `Mangler::ty`.
  Checked by `tests/mangle/noexcept_inst_dep.cpp`,
  `tests/conformance/except.spec/ir-dependent-noexcept-mangling-cxx{11,14,17,20}.cpp`,
  `tests/conformance/temp.alias/alias-inst-dep-mangle-ir.cpp`, and
  `mangle_vs_clang::wp4238_{noexcept_pre_cxx17,redeclared_pre_cxx17_noexcept,alias_subst}_compat`.
- **Out-of-line tag definitions of inline-namespace entities** (WP-4292):
  `effective_ctx` in `crates/kiln_abi/src/mangle.rs` and `qualified_name` in
  `crates/kiln_codegen/src/module.rs` resolve the semantic context of a
  non-template tag (`struct`/`union`/`enum`, excluding template patterns and
  specializations) through `ast.definition(d)` when a definition exists
  (matching clang's `TagType::getDecl()` returning the definition). Thus
  `namespace L { inline namespace v1 { struct C; } } struct L::C { ... };`
  mangles type references (`_Z9takeAfterRN1L1CE`), vtables (`_ZTVN1L1CE`),
  VTTs (`_ZTTN1L3MidE`), construction vtables (`_ZTC3Top0_N1L3MidE`), RTTI
  (`_ZTIN1L1CE`, `_ZTSN1L1CE`), thunks, pointer-to-member types, template
  arguments, ABI substitutions, and LLVM IR named types (`%"struct.L::C"`)
  under `L`, while forward-declared-only tags and class templates and their
  specializations (implicit, explicit, and partial) retain the inline
  namespace (`1L2v1`).
  - **Two-TU and module-unit mismatch (matching clang 19 and 22):** a TU
    seeing only the forward declaration (`namespace L { inline namespace v1 {
    struct C; } } void api(L::C*);`) mangles `api` with `v1`
    (`_Z3apiPN1L2v11CE`) and will not link against a TU that sees the
    out-of-line definition (`struct L::C {};`, which emits `_Z3apiPN1L1CE`).
    This applies identically to the **two-TU shape** (one TU sees only the
    forward declaration while another TU sees the out-of-line definition) and
    the **module shape** (a module interface unit has the forward declaration
    while an implementation unit has the out-of-line definition). Both kiln
    and clang 19/22 behave this way, whereas GCC uses `v1` on both sides.
  - **In-TU before-the-definition difference from clang:** clang mangles at
    first emission or use, so `void before_def(L::C*) {}` written before the
    out-of-line definition `struct L::C {};` in the same TU gets
    `_Z10before_defPN1L2v11CE` in clang (19 and 22) and
    `_Z10before_defPN1L1CE` in kiln (because kiln mangles after the whole TU
    is parsed).
  Checked by `tests/mangle/out_of_line_inline_ns_tag.cpp`,
  `tests/conformance/namespace.def/out-of-line-inline-ns-tag-ir.cpp`, and
  `crates/kiln_codegen/tests/mangle_vs_clang.rs`
  (`out_of_line_inline_ns_tag_two_tu_symbol_pair`,
  `out_of_line_inline_ns_tag_before_def_in_tu`).

### 8.16 Landed (WP-204): constrained templates (`mangle/constraint.rs`)
clang 19's mangling of C++20 constraints (cxx-abi #24, #47), checked by
`tests/mangle/constraints.cpp` (86 symbols, both triples):
- **`<template-param-decl>`** of an overloadable function template's
  parameter when clang's `needToMangleTemplateParam` says so: `Ty` is
  never written alone; a type-constrained type parameter is `Tk
  <type-constraint>`; a template template parameter whose head (mangled
  with depths ignored, `Mangler::head_only`) differs from the argument
  template's head is `Tt <param-decls> [Q <constraint>] E`; `Tp` prefixes
  a pack. `Tn` is as in §8.14.
- **`<type-constraint>`**: the concept's unscoped name (a substitution
  candidate; `St`-prefixed in `std`) followed by `I <args> E` when it has
  explicit arguments, or `N <prefix> <name> [I <args> E] E` when the
  concept is nested in a class or namespace other than `std`.
- **requires-clauses** `Q <constraint-expression>`: the template-head
  clause inside `I ... E` after the arguments, the trailing clause after
  the bare function type (from the pattern of a specialization, or from
  the uninstantiated member of an instantiated class template).
  Template parameters inside a constraint keep their depth
  (`TL<d-1>_<i-1>_`, `Mangler::real_depth`). That includes the clause of
  a template template parameter's head (`Tt ... Q <constraint> E`,
  `template_param_list`): the head's own parameters are one level below
  the template declaring the `Tt` parameter (`TL1__` for a member
  template of a class template), an earlier parameter of the declaring
  head and an enclosing class template's parameters keep their own
  depth (`TL0__T_`), and a `Tt` nested in that head goes one level
  deeper again; no depth is rebased to the encoding being mangled, as
  in clang (checked against clang 19 by `tests/mangle/tt_requires_depth.cpp`,
  WP-314). A generic lambda's explicit template-head is part of its
  closure name, `Ul <template-param-decl>* <lambda-sig> E`
  (`tests/mangle/lambda_signature.cpp`, WP-818).
- **Constraint expressions** (`dep.rs`): a concept-id is an unresolved
  name (`[sr <nns> E] <source-name> I <args> E`, packs flattened, the
  written qualifier kept by `Sema::set_template_id_qualifier`). An injected
  class name written as a template template argument mangles as its written
  type. In a trailing return type it can name the instantiated enclosing
  class. In a constraint Clang 22 keys the injected type by its record
  declaration, so it shares a substitution with the class prefix in a
  nested injected name whichever one is mangled first. Clang 19 uses
  separate candidates for the type and the prefix. An unresolved
  injected qualifier carries the class's ABI tags (WP-4405). Folds are
  `fl`/`fr`/`fL`/`fR` + operator code (a right fold iff the left operand
  holds the unexpanded pack); requires-expressions are `rQ <param-types>
  _ <requirements> E` / `rq <requirements> E` with `X <expr> [N] [R
  <type-constraint>]`, `T <type>` and `Q <expr>` requirements; parameter
  references are `fp [cv] [n-1] _` or `fL<nest-1>p...` (the nesting
  rule of §8.15: one level per enclosing `rQ`, less the parameter's
  scope depth). Member
  access (`dt`/`pt`), pseudo-destructors (`dn`), `ix`, `cv`/`tl`
  construction (`tl` also for `T{y}` that is `y` itself, `C{C{x}}`:
  `tl 1C tl 1C <x> E E`, spec/ast.md §21.2, WP-6087; not clang's name
  where `x` converts to `C` through a conversion function, `C{C{Conv{x}}}`:
  the inner braces are lost and the call of the conversion function is
  mangled, so the name and the signature are those of
  `C{C(Conv{x}.operator C())}`, WP-6320), `nw`/`na` new-expressions and the assignment operators
  (`aS`, `pL`, ...) are added for these. A reference to a lambda's own
  init-capture inside its call operator's requires-clause encodes as an
  implicit-object member access (`dtdefpT <source-name>`) rather than a
  local entity of `operator()` (kiln's own choice, because clang 19 and
  22 segfault on these inputs and GCC 16 rejects them; outside a
  requires-clause — e.g. a generic lambda's trailing return type —
  init-captures keep clang's local-entity encoding), and
  `Mangler::encoding` guards active encodings against cycles (failing
  closed as an unmangleable expression rather than overflowing the stack;
  WP-3926).
- **Dependent-base arguments** (WP-4413). A qualified name inherited
  through a class with a dependent base can make a call or template-id
  dependent for mangling. Calls preserve whether the original lookup used
  ADL, named an overload set or named a function template. When an argument's
  type becomes dependent, those callees use the unresolved name. A direct
  qualified singleton stays resolved. In either case, the call encodes
  the written arguments, omitting implicit conversions and default
  arguments. Template-ids use the arguments and qualifier as written.
  The qualifier of an inherited reference in a friend constraint can
  name the lexically enclosing partial specialization, as in
  `D<T*>::n` inside a friend of `D<T*>`. In both compatibility modes,
  this uses the written template-id in the unresolved `sr` encoding
  when the partial specialization has a dependent base (WP-4561).
  Semantic lookup and overload resolution still use the non-dependent
  bases found by standard lookup.
  `kiln_abi::call_spelling_uses_dependent_lookup` (WP-4544) and
  `kiln_abi::call_spelling_uses_dependent_lookup_in` (WP-4703) expose
  the mangler's decision for both `CallExpr::DEPENDENT_CALLEE_LOOKUP` and
  every unqualified call deferred to instantiation via
  `Ast::call_lookup_deferred_to_instantiation` (WP-4785, covering ordinary
  deferred template calls such as `f(t)` as well as dependent-base inherited
  member arguments, matching Clang's unresolved `cl1ffp_E` vs `clL_Z1fS1_Efp_E`
  mangling). A call uses dependent lookup spelling when
  `call_lookup_deferred_to_instantiation` is `true`, or when
  `DEPENDENT_CALLEE_LOOKUP` is set, the callee after transparent wrappers is a
  `DeclRefExpr`, and an argument other than a default argument is
  type-dependent through a dependent base.
  `CallSpellingContext` distinguishes three cases:
  - `Owner(decl)` (the `Some(decl)` case of
    `call_spelling_uses_dependent_lookup`): recorded declarations known
    to contribute no ABI signature bytes (`StaticAssert`,
    `ConstevalBlock`, `EnumConstant`, `Field`, `IndirectField`,
    `Binding`, `LifetimeExtendedTemporary`, plain non-template `Var`,
    and non-value declarative forms) return `false`; declarations that
    may contribute to a mangled signature — including closure call
    operators (such as a lambda inside a field or static-member
    initializer, or the synthesized closure of a `consteval` block) —
    return `true` for every call deferred to instantiation and otherwise
    run the mangler's exact decision using the owner's enclosing class
    scope and partial specializations.
  - `NonSignature`: returns `false` directly when the caller knows the
    occurrence contributes no ABI signature bytes (for example a
    `static_assert`, variable initializer, or a context whose innermost
    holder contributes no signature bytes).
  - `Unknown` (the `None` case of
    `call_spelling_uses_dependent_lookup`): returns `true` for every call
    deferred to instantiation and conservatively returns `true` for a
    flagged call with a `DeclRefExpr` callee after transparent wrappers.
  Verifiers hash this evidence for the conditional ABI bit
  (spec/ast.md §20.1). Calls with the same ordinary binding encode
  `f()` and `::f()` identically when the encoding uses the resolved
  callee in both forms.
  `kiln_abi::call_spelling_is_adl_open` (WP-4703) provides the paired
  semantic query: whether qualifying a `CallExpr` could change its
  candidate set through argument-dependent lookup
  (`[basic.lookup.argdep]`, `[temp.dep.candidate]`), whether at the
  point of definition or at instantiation. Callers must pass the
  template-definition (pattern) `CallExpr` to evaluate a source
  spelling across all instantiations; passing an instantiated
  `CallExpr` answers for that single instantiation only (for example,
  in `template<auto N> bool f() { return isPow2(N); }`, the pattern
  call returns `true` while the instantiated call in `f<8>()` returns
  `false`). It returns `false` only when kiln proves qualifying cannot
  change the candidate set through ADL — either ADL is already
  suppressed by exact AST evidence (member syntax, parenthesized
  callee, qualified callee, non-function / member / builtin callee, or
  an `UnresolvedLookupExpr` whose recorded ADL flag is clear), or no
  written argument is type-dependent (nor an unexpanded pack, braced
  initializer list, overload set, function or member-function
  template-id, or error) and no written argument type has associated
  namespaces, classes, or enumerations. Both type-dependent arguments
  and non-dependent arguments whose types or template-id arguments have
  associated namespaces/classes/enumerations (including class/enum
  types, `std::meta::info`, member pointers, compound types built from
  them, and function/method template-ids) return `true`, failing closed
  (`true`) when unsure. Non-`CallExpr` expressions return `false`.
- **Constrained placeholders** `Dk`/`DK <type-constraint>` (`C auto`,
  `C decltype(auto)`); never substitution candidates.
- **Member-like constrained friends** (a non-template friend with a
  trailing requires-clause, [temp.friend]/9) mangle in their lexical
  class with `F` before the name: `_ZN1XIiEF2frES0_Q1CIT_E`.
  Friend *templates* (clang `isMemberLikeConstrainedFriend`, WP-1146):
  - A friend template whose constraints name a parameter of the
    enclosing class template (sema's `friend_template_apart`, recorded
    as `TemplateTables::member_like_friend`, template → class
    specialization) gets `F` before its source name
    (`<unqualified-name> ::= F <source-name>`). From clang 20 on its
    template prefix is that class's (`_ZN1AIiEF2g2IiEEiT_PS0_Q1CIS2_E`);
    at `-fclang-compat=19` it has none (`_ZNF2g2IiEEiT_P1AIiEQ1CIS0_E`).
    Clang 22 also counts a qualified inherited member in the constraint
    when lookup crosses an enclosing class with a dependent base (WP-4553).
    This includes a type alias reached via the injected-class-name or a
    `Self` alias to the enclosing class.
    A direct member or a member introduced by a using-declaration retains
    its resolved lookup.
    Constrained only in its template-head, its specializations stay
    unscoped: `_ZF2g3IiQ1CIT_EEiS0_P1AIiE` under both.
  - A specialization instantiated from a friend declaration with a
    trailing requires-clause (the template's definition, else its latest
    declaration) takes a nested name even at namespace scope:
    `_ZN2n1IiEEiT_P1SQ1CIS0_E`, `_ZN2g1IiEEiT_P1AIiEQ1CITL0__E`. From
    clang 20 on the template's first declaration must be a friend too:
    `template<class U> int n3(U) requires C<U>;` at namespace scope,
    then defined as a friend, is `_Z2n3IiEiT_Q1CIS0_E` (clang 19:
    `_ZN2n3...`). `AnonIds::with_clang_compat` selects the version;
    `tests/conformance/temp.friend/p9-member-like-friend-template-mangling-*two-units-run.cpp`
    link against both releases' names, and `tests/mangle/constraints.cpp`
    checks clang 19's (the differential runs the mangler at 19).
- **Braced new-initializers (WP-231).** `new T{a, b}` is `nw _ <type>
  il <braced-expression>* E` (nested braced lists recurse as `il ... E`,
  packs as `sp`); an array new `new T[2]{...}` is `na _ <element type>
  il ... E` without the bound, as clang 19. A constraint expression kiln
  cannot mangle is the error `cg_cannot_mangle_expression` at the
  expression, and the TU produces no output (WP-818; it used to mangle
  as `Qu7unknown`, a name that differs from clang's).
  An expression splice (P2996) is GCC 16's `DS <expression>
  [<template-args>] E`.
- **Generic lambda template-heads.** A generic lambda's explicit
  template-head is in its closure type name as clang 22 writes it
  (`[]<class T>(){}` is `UlTyvE_`), and closures are numbered per
  signature (`tests/mangle/lambda_signature.cpp`, WP-818).
- **Anonymous unions at namespace scope (WP-204).** The unnamed variable
  of a namespace-scope anonymous union ([class.union.anon]/2) is mangled
  with the source name of the union's first named data member, found
  through nested anonymous records (clang `getFirstNamedDataMember`),
  and gets no internal-linkage `L` even though it is `static`:
  `static union { int ga; };` is `_Z2ga`. `tests/codegen/anon_union_global.cpp`.
- **Concept and variable template template parameters (P2841R7,
  WP-746).** Matched to clang 22 (no Itanium ABI wording yet; clang 22
  is the reference, compared exactly by
  `tests/conformance/temp.param/ir-concept-variable-ttp-mangling.cpp`):
  a concept or variable template argument is its template name like a
  class template argument (`_Z1fI3IntiEiT0_`, `_Z2pkIJ3IntS0_EEiv`); a
  use `C<T>` / `V<T>` in a signature or constraint is an unresolved name
  `<source-name> I <args> E` (`X1CIT0_EE`, `Q1CIT0_E`, folds
  `fraa2CsIT0_E`); a head that differs from the argument's is `Tt Tp Ty
  E` as for a type template template parameter (`_Z2fvITtTpTyE3IntEiv`).
  A type-constraint (`template <C T>`, `C auto`) naming a concept template
  parameter mangles as the nested name `N <owner> <parameter name> E`,
  the owner being the template whose head declares the parameter (the
  function template `TkN2ct1CEi`, the class template `TkN1X1CEi`, inside
  a namespace `TkNS_2ct1CEi`): `TemplateTables::ttp_owner` records each
  concept template parameter's templated declaration at
  `template_decl`, and `Mangler::parent` answers it. Forms clang 22
  rejects have no mangling choice beyond these rules and are not run.
### 8.17 Landed (WP-211): `_Complex` lowering and mangling
- **IR type.** `_Complex T` is `{ T, T }` (clang `ConvertType`). The layout
  is in §3: twice the size of `T`, aligned to `T`.
- **Argument passing.** The call classification follows clang, and
  `tests/codegen/complex_calls.cpp` checks it on both targets.
  - **AAPCS64:** a complex floating type is a homogeneous aggregate of
    two elements, passed as `[2 x T]` with `alignstack`. A complex
    integer type is coerced to integer registers like a two-member
    struct.
  - **x86-64 SysV:** `_Complex float` is `<2 x float>`; `_Complex double`
    is two SSE eightbytes. `_Complex long double` is `ComplexX87`: it is
    returned as `{ x86_fp80, x86_fp80 }` and passed in memory. Complex
    integers are classified as `Integer`.
- **Mangling** (Itanium `<type> ::= C <type>`): `Cf`, `Cd`, `Ce`, `Ci`,
  `Ch`, ..., including through pointers, references and template
  arguments. `tests/mangle/complex.cpp` checks it.
- **`va_arg`** (WP-237) reads `_Complex T` with the argument's
  classification: on AAPCS64 a complex floating type is an HFA of two
  (each part from its own 16-byte `v` register slot, copied into a
  contiguous temporary; 8 or 16 bytes on the stack), a complex integer
  one or two general-register slots; on x86-64 `_Complex float` is one
  SSE eightbyte, `_Complex double` two (reassembled from `fp_offset`
  slots 16 apart), `_Complex long double` comes from the overflow area
  and complex integers are INTEGER. `tests/codegen/va_arg_complex.cpp`.
- **Multiply and divide** follow clang's complex range (spec/codegen.md
  §7n): full (`__mul?c3` behind a NaN check, `__div?c3`; the library
  routines' names come from the element type: `s` float, `d` double,
  `x` x87, `t` binary128), basic (algebraic) or improved (Smith's
  division). Constant evaluation always computes the full-range result
  (spec/oven.md "Complex values"), as clang does.
- **Complex math builtins** (WP-237): `__builtin_cabs`, `__builtin_cexp`,
  ... (C23 7.3, the 57 `f`/plain/`l` forms libstdc++ `<complex>` calls)
  are declared with clang's types and lowered to a call of the library
  function under the same classification as any `_Complex` argument or
  result. A `const` one (`cproj`) whose argument or result is passed by
  address (x86-64 `_Complex long double`) is `memory(argmem: readwrite)`
  (clang `AddPotentialArgAccess`). `tests/codegen/complex_math_builtins.cpp`.
- **Promoted range** (WP-1795). `-fcomplex-arithmetic=promoted` (and
  clang 22's `-ffp-model=fast`) divides in the next wider type with twice
  the exponent range, and with Smith's algorithm when none exists
  (spec/codegen.md §7n "Promoted complex arithmetic").
- **Deviations.** `_Complex _Float16` is supported (`ext.complex/complex-half.cpp`).
  `_Complex __bf16` (spelled directly or through a type-name, as
  libstdc++ `<complex>` writes `__complex__ decltype(0.0bf16)` under
  `__STDCPP_BFLOAT16_T__`) is accepted as GCC 14 accepts it, where clang
  rejects it ("'_Complex type-name' is invalid"; WP-365): a pair of
  `__bf16` (`{ bfloat, bfloat }`, size 4, align 2), passed like
  `_Complex _Float16` (AArch64 an HFA of two `bfloat`, x86-64
  `<2 x bfloat>` in one SSE register), mangled `Cu6__bf16` / `CDF16b`.
  Its `+ - * /` and compound assignments, like `_Complex _Float16`'s on
  x86-64 (clang `EmitPromotedComplexBinaryOperator`, the element types
  `f16_excess` names), are computed in `_Complex float` (`__mulsc3`,
  `__divsc3`; nested operands stay in `float`) and truncated once, which
  is what GCC 14 emits for `_Complex __bf16`
  (`ext.complex/complex-bf16.cpp`, `libstdcxx-complex-bf16.cpp`).
  `_Complex` of `_Float32`, `_Float64` or `_Float128` (GCC 14 accepts
  them; clang 19 has no `_FloatN` in C++; WP-365) is laid out, passed,
  computed and mangled as its ABI twin's `_Complex float` / `double` /
  `__float128` (x86-64: `<2 x float>`, two SSE eightbytes, memory for the
  32-byte pair; AArch64: an HFA of two; `__mulsc3`/`__muldc3`/`__multc3`
  and the `__div?c3` forms) with the mangling `CDF32_`/`CDF64_`/`CDF128_`;
  constant evaluation is that of the element type, and conversions follow
  the extended types' ranks (`ext.complex/complex-floatn.cpp`,
  `complex-floatn-run.cpp`, whose calls go through asm labels naming the
  GCC symbols; on AArch64 kiln and g++ 14 objects were also linked
  against each other in both directions). `__float128` is not diagnosed on
  AArch64, where clang 19 rejects it ("__float128 is not supported on
  this target"; `Target::has_float128` is false there but unread): kiln
  accepts it as binary128.

### 8.18 Landed (WP-361): P1467 extended floating-point types (WP-361)
The C++23 extended floating-point types (spec/types.md §5.1) are
classified, passed and laid out as their ABI twin
(`BuiltinType::abi_twin`; `call.rs` `view`): `_Float32` as `float`,
`_Float64` as `double`, `_Float128` as `__float128` (x86-64 SSE+SSEUP;
AArch64 an IEEE quad in a Q register, the same as `long double`), while
`_Float16` (`half`) and `__bf16` (`bfloat`) were already classified SSE /
HFA members. Their LLVM types are `float`, `double`, `fp128`, `half`
and `bfloat`, on both targets; a homogeneous aggregate of them is an
AArch64 HFA as its twin's is.

| type | x86-64 class | AArch64 | mangling |
|---|---|---|---|
| `_Float16` | SSE (`half`) | V reg / HFA | `DF16_` |
| `__bf16` | SSE (`bfloat`) | V reg / HFA | `DF16b` (x86-64), `u6__bf16` (AArch64, not a substitution candidate, as clang) |
| `_Float32` | SSE (`float`) | V reg / HFA | `DF32_` |
| `_Float64` | SSE (`double`) | V reg / HFA | `DF64_` |
| `_Float128` | SSE+SSEUP (`fp128`) | Q reg / HFA | `DF128_` |
| `_Float32x` (GCC, WP-380) | as `double` | as `double` | `DF32x` |
| `_Float64x` (GCC, WP-380) | as `long double` (X87, `x86_fp80`) | as `long double` (Q reg, `fp128`) | `DF64x` |

On x86-64 an SSE+SSEUP pair is coerced as clang's `GetByteVectorType`
(WP-365, `call.rs` `byte_vector`): a record that wraps a single element
(`isSingleElementStruct`, `single_element`: through one-element arrays,
nested records and empty bases, with no padding beyond the element) is
passed and returned as that element's type when it is `fp128` or a
vector, so `struct Q { _Float128 x; }` is `fp128` and `struct V { v4 v; }`
`<4 x float>`; any other SSE+SSEUP type as `<N x double>`. Tests:
`tests/codegen/fp128_wrapper_abi.cpp`,
`tests/conformance/basic.extended.fp/f128-wrapper-args-run.cpp`, and
`tests/mangle/extended_fp.cpp`, `tests/codegen/bfloat16_arith.cpp`,
`tests/conformance/basic.extended.fp/p1467-run.cpp` (calls on both CI
targets).

**Backend defect workaround (x86-64, LLVM 19; WP-386):** `llc-19`
(kiln's LLVM 19 backend, and clang 19's) widens `bfloat` to `float` and,
in FastISel (`-O0`), takes a `bfloat` call result from a callee defined in
the same module, passed straight on as another call's argument (`g(f())`),
for the already widened value: it runs `__truncsfbf2` on the raw bf16 bits,
so the callee receives garbage. External callees and the optimizing
selector are unaffected; LLVM 22 compiles the same IR correctly. kiln
spills instead of diagnosing (a diagnostic would reject valid code that
works under LLVM 22): when the target is x86-64, `optimize` is off and
`CodegenOptions::llvm_major < 22`, every `bfloat` call result is stored to
an entry-block temporary and loaded back (`expr.rs`, end of `call_with`),
and the backend extends a loaded `bfloat` correctly. The IR at LLVM 22, or
when optimizing, is unchanged (clang's). clang 19 itself still miscompiles
such programs, so `bf16-call-result-x86_64-run.cpp` (`requires:
target-x86_64`, `clang>=22`, `oracle: none`) checks kiln's output against
a fixed `stdout:`.

### 8.19 Landed (WP-363): module names

`mangle.rs`, clang 22's `mangleModuleName`; the contract is
spec/modules.md §7. A namespace-scope entity with linkage attached to a
named module (`Ast::module_attachment`: in a purview and not in a linkage
specification) gets `W<len><component>` per dotted name component before
its unqualified name; namespaces, closures and internal-linkage entities
get none, and partitions never appear. Each module-name prefix is a
substitution candidate (`Sub::Module`). Module-attached variables are
always mangled (never the plain C name), and a `const` variable attached to
a named module has module linkage, not internal (P2788).
`mangle_module_initializer` gives `_ZGI<module-name>[WP<partition>]`
(not emitted yet). Tested differentially against clang by
`crates/kiln_codegen/tests/mangle_vs_clang.rs` over
`tests/mangle/modules.cpp` and `tests/mangle/module_partition.cpp`
(target-neutral; no `check-x86_64` golden is needed). Unique-external
entities whose own type mentions an anonymous-namespace or no-linkage
type (including functions and function/variable template patterns in
private module fragments, WP-4144), unnamed namespace-scope structs,
unions, and enums without a typedef name for linkage, anonymous-namespace
tags, and `internal_linkage` classes / class-template specializations
(WP-4239) also omit the module prefix, whereas typedef-named unnamed tags,
template-template arguments, and module-linkage templates instantiated
with unnamed or anonymous-namespace type arguments keep it; and in named
module units, dynamic global variable initializer functions
(`__cxx_global_var_init`) are deferred into `DeferredDeclsToEmit`
(`to_emit`) alongside deferred `static`/inline/template functions—in all
named module units under `-fclang-compat=22` (the default) and in module
implementation units under `-fclang-compat=19`—so interleaved `static`
functions with lambdas and global/static variable initializers produce
exact `$_N` ordinals matching clang 22 and clang 19, while interface and
partition units under `-fclang-compat=19` preserve declaration-order
emission matching clang 19 (`tests/mangle/module_unnamed_internal.cpp`,
`modules_bmi::wp4144_module_anon_param_and_internal_lambda_ordinals`,
`modules_bmi::wp4144_compat19_preserves_declaration_order_lambda_ordinals`,
`modules_bmi::wp4239_unnamed_internal_module_types`,
`modules_bmi::wp4239_static_fn_lambdas_module_ordinals`).

### 8.20 Landed (WP-373): standard abbreviations, tagged inline namespaces
- **Standard abbreviations** (Itanium `<substitution>`, clang
  `mangleStandardSubstitution`; `Mangler::std_abbrev`): for an entity
  whose parent is `::std` itself (not a nested or inline namespace),
  the template `allocator` is `Sa` and `basic_string` is `Sb`, and the
  specializations `basic_string<char, char_traits<char>,
  allocator<char>>` is `Ss`, `basic_istream<char, char_traits<char>>`
  `Si`, `basic_ostream<...>` `So` and `basic_iostream<...>` `Sd`. They
  are tried before the substitution table and before `St`, wherever a
  prefix, template prefix, unscoped template, template name or class
  type is mangled; they are never candidates themselves (the
  specialization `SaIcE` is). `std::__cxx11::basic_string` stays
  spelled out. A template attached to a named module (and a
  `char_traits` / `allocator` argument attached to one) gets no
  abbreviation (clang `getOwningModuleForLinkage`; WP-389,
  `tests/mangle/std_abbrev_module.cpp`,
  `tests/mangle/std_abbrev_module_global.cpp`).
- **Tagged inline namespaces**: a namespace's own `abi_tag` is not
  mangled (`St7__cxx11`, not `St7__cxx11B5cxx11`); its tags are
  implied by its name.
### 8.21 Landed (WP-384): implicit abi tags, namespace tags
Checked symbol for symbol against clang 19 and 22 (`tests/mangle/
std_substitutions.cpp`, `std_cxx11_abi_tag.cpp`, `std_libcxx_spelling.cpp`,
`abi_tag_implicit.cpp`) and by linking libstdc++ programs
(`tests/conformance/temp.explicit/libstdcxx-locale-name-run.cpp`).
- Standard abbreviations: §8.20 (libc++'s `std::__1` spelling, which
  none applies to, in
  `tests/mangle/std_libcxx_spelling.cpp`).
- **Namespace tags.** A namespace's `abi_tag` is never written: it marks
  the namespace's tags as already used (clang `AbiTagState`), so they are
  not repeated as implicit tags of names inside it. Only the first
  declaration of the namespace counts (clang reads the canonical decl).
  Sema accepts the attribute only on a named inline namespace; on a
  non-inline or anonymous one it is dropped with
  `sema_abi_tag_namespace` ("'abi_tag' attribute on {non-inline|anonymous}
  namespace ignored", `-Wignored-attributes`;
  `tests/conformance/namespace.def/abi-tag-non-inline-namespace.cpp`).
  Every entity declared directly in libstdc++'s `inline namespace
  __cxx11 __attribute__((abi_tag("cxx11")))` takes that tag from it:
  `_ZNSt7__cxx1112basic_stringIcSt11char_traitsIcESaIcEEC2Ev`, with no
  `B5cxx11` on the namespace or the class.
- **Implicit tags** (clang `makeFunctionReturnTypeTags`,
  `makeVariableTypeTags`): the mangler tracks the tags *used* (written,
  or a namespace's) and *emitted* while mangling a name. For a function
  whose return type (dependent or not; through pointers, references,
  template arguments, function types) mentions tagged entities, it
  mangles the name and bare function type once with derived tags off
  (`Mangler::trial_tags`, restoring output and substitutions afterwards),
  then writes the return type's tags missing from that trial's used set
  as extra `B` tags of the function's own name, merged with its explicit
  tags and sorted: `_ZNKSt6locale4nameB5cxx11Ev`, `_Z4wrapB1xv`,
  `_ZN1M3getB1xEv`, `_Z1fB1xI1AENT_4typeEv`, `_ZN1YB1y1mB1xEv`. A
  tag the parameters already carry is not repeated. Variables do the same
  with their type (`_Z2gsB5cxx11`), and a namespace-scope variable whose
  type has tags is mangled rather than emitted under its C name
  (`is_unmangled`, `var_type_has_tags`). The extra tags go to the
  function's unqualified name only, also when it is an unscoped template
  name, but not to a member template's name inside a nested template
  prefix (`_ZN1SI1AE1hIS0_EENT_4typeEv`). Inside a local name the used
  set restarts from the tags the enclosing encoding emitted
  (`_ZZ5localB5cxx11vE1sB5cxx11`). Constructors, destructors and
  conversion functions have no return-type tags.

### 8.22 Landed (WP-389): internal types in signatures
- **Unique-external functions** (`is_unique_external`,
  `fn_type_externally_visible`, `args_externally_visible`; clang
  `getLVForNamespaceScopeDecl` / `getLVForClassMember` /
  `getLVForTemplateArgumentList`): a namespace-scope function or a
  member function is emitted `internal`, keeping its name, when its
  return type or a parameter type is not externally visible (names a
  type in an unnamed namespace, a local or unnamed class, directly or
  through a typedef, pointer, reference, function type or template
  argument). Inline functions and function templates are included. The
  return type counts only as written: a deduced `auto` /
  `decltype(auto)` return (`FnSpec::return_deduced`, set when sema
  deduces a placeholder) does not make the function internal, a
  trailing return type does. A specialization (function, class or
  variable) is also internal when one of its template arguments is not
  externally visible: a type, a template whose template has internal
  linkage, or a pointer / member-pointer value naming an internal
  entity (packs recurse). A class-type value is walked at any depth
  (WP-397, `value_externally_visible`, clang `getLVForValue`): every
  pointer, reference and member-pointer subobject of its frozen
  `ByteImage` (its `relocs`, which cover nested members, array
  elements, base subobjects and a union's active member) must be
  externally visible. A pointer's base is visible when it is a
  declaration or function that is not internal, a lifetime-extended
  temporary whose extending declaration is not internal, the `type_info` of
  an externally visible type, or a frozen constant object (`PtrBase::Const`,
  WP-4293) whose type and embedded values are externally visible (matching
  `Ast::linkage` and `TuLocalWalk`); a string literal is not. A pointer to a
  template parameter object follows that object's linkage. A template parameter object
  (`_ZTAX...`) is itself internal when its type or its value is not
  externally visible (`param_object_externally_visible`); codegen then
  emits it `internal` (clang 19 keeps its comdat, clang 22 drops it).
  A class specialization that is internal this way makes its
  members, vtable and RTTI internal too. The mangled name is unchanged
  (no `L` prefix: that follows the storage class only). Tests:
  `tests/codegen/linkage_internal_types.cpp`,
  `tests/codegen/linkage_internal_nttp.cpp` (IR diff against clang 19
  and 22).
- **Cost** (WP-1076): one linkage query (`type_externally_visible` and
  the functions above, `Vis` in `mangle.rs`) memoizes each canonical
  class, enumeration, function and member-pointer type it visits, so a
  type is walked once per query, not once per path through a template
  argument DAG (`Fooob<A8, A8, …>` nested nine deep is 10^9 paths; clang
  caches the linkage in the type). Tests:
  `tests/stress/linkage-type-dag-10x10.cpp`,
  `tests/stress/linkage-pack-dag-36x17.cpp`.

### 8.23 Landed (WP-386): clang 20+ call lowering at `-fclang-compat=22`
`IrTypes::with_clang_compat` carries the codegen compat level (the
driver's `-fclang-compat`, default 22 as the driver) into classification. At 22,
`aarch64_arg` follows clang 20+ (`AArch64ABIInfo::classifyArgumentType`,
GCC's convention): an empty class (`[class.prop]`, no data members, size
1) is no longer ignored-or-`i8` but goes down the generic small-aggregate
path, so it is passed as `i64` (`trunc` to the `i8` slot in the callee);
a variadic empty argument likewise. A zero-size struct (the GNU
`int a[0]` member) is still ignored, and an empty class *returned* is
still `void` (clang 22 kept `classifyReturnType`). x86-64 is unchanged
(an empty class is `Ignore` there under both). `-fclang-abi-compat=19`
in clang 22 does not restore the old `i8`, so kiln keys on the compat
level only. Below 22 the clang 19 lowering (`i8` / ignored) is kept.
The alignment `aarch64_arg` classifies by (even-pair `i128`, HFA slot
alignment) is the unadjusted one, spec/landed/abi/WP-583.md.
The IR-level companions (the data layout, `dead_on_return`, GEP `nuw`)
are spec/codegen.md §6a. Tests: `tests/conformance/expr.call/
ir-clang22-argument-passing.cpp` (exact against clang 22) and the
oracle-22 `ir_vs_clang` corpus, whose former empty-class `Abi`
deviations now match.
The full classification audit against clang 19 and 22 (empty classes
and `[[no_unique_address]]`, unnamed bit-fields, AArch64 pointer
aggregates, x86-64 ABI offset 8, `va_arg` temporaries) and the
differential matrix that gates it are spec/landed/abi/WP-766.md.

### 8.24 Landed (WP-423): unnamed-type discriminators
- **Numbering** (`AnonIds::unnamed_tag`, Itanium §5.1.8
  `<unnamed-type-name> ::= Ut [<nonnegative number>] _`): an unnamed
  class, union or enumeration with no typedef name for linkage, declared
  in a class or a function, gets its context's next number, counted in
  declaration order over every such type of the context (anonymous
  unions included, nested blocks of a function included; lambdas and
  typedef-named classes excluded) — clang's per-context mangling number
  keyed by the empty name. The first mangles `Ut_`, the second `Ut0_`,
  the k-th `Ut{k-2}_` (`_ZN1AUt0_E`, `_ZZ1hvENUt0_1fEv`). The table is
  built in one pass over the declarations on first use.
- **Without linkage** (WP-1651): one that is not externally visible (at
  namespace scope, in an unnamed namespace, local to a function whose
  local entities have no linkage) has no mangling number and is clang's
  `$_N` (`AnonIds::id`), not `Ut_`.
- **Linkage** (`tag_externally_visible`): only a namespace-scope unnamed
  class without a typedef name lacks linkage outright (clang
  `getLVForNamespaceScopeDecl` `hasNameForLinkage`); a member one takes
  its class's linkage and a local one its function's (§8.10), so the
  members of an unnamed local class of an inline function are
  `linkonce_odr` in a comdat. `tests/mangle/unnamed_types.cpp`,
  `tests/codegen/tbaa_unnamed_o1.cpp`.

### 8.25 Landed (WP-458): x86-64 `i128` call lowering at `-fclang-compat=22`
clang 20+ (`X86_64ABIInfo`, LLVM 20 "Pass `__int128` as `i128`") passes
and returns a value whose two eightbytes are INTEGER as `i128` when
`GetINTEGERTypeAtOffset` finds an `i128` at offset 0 of its IR type
(descending through struct and array elements; `integer_at` in
`kiln_abi/src/call.rs`): `__int128`, `unsigned __int128`,
`_BitInt(128)`, an enum with such an underlying type, and a class or
union whose memory type starts with one (`struct { __int128 v; }`,
`struct { _BitInt(65) v; }`, a one-element array, a bit-field of
`__int128`, a union with an `__int128` member). It takes both integer
registers, as `{ i64, i64 }` did, but a stack-passed or `byval` copy
now has `i128`'s 16-byte alignment (data layout `i128:128`), so a kiln
TU calling a clang 20+ function with an `__int128` spilled to the
stack reads the same slot. A bare `_BitInt(65..127)` (IR type `iN`,
not `i128`), two `long`s and `_Complex long` stay `{ i64, i64 }`. An
argument that finds no two free registers is passed in memory as
before (clang 19 already passes a scalar `__int128` there as `i128`).
`va_arg` classifies through the same `x86_arg`; its IR is unchanged
(the register-save-area read does not depend on the coerced type).
Below 20 (`-fclang-compat=19`) the clang 19 lowering (`{ i64, i64 }`,
two `i64` arguments) is kept. AArch64 already passes `i128`. Tests:
`tests/codegen/int128_abi.cpp` (both triples, oracle 19 and 22),
`tests/conformance/expr.call/ir-clang22-int128-x86-64.cpp` (exact
against clang 22); the oracle-22 x86-64 `Abi` deviations of
`int128`, `int128_ops`, `abi_decls`, `bit_int_arith`,
`atomic_lv_libcall`, `atomic_wide`, `builtins_bits`, `va_arg` and
`new_placement_nothrow` now match, and `atomic_builtins` /
`builtins_overflow` differ only in instructions (`Structure`, as on
AArch64).
### 8.26 Landed (WP-460): `[[clang::trivial_abi]]` and trivial-for-call
- *Trivial for calls* (clang `hasTrivial*ForCall`): the class bits
  `TRIVIAL_ABI` (attribute in effect) and `COPY_CTOR_FOR_CALL`,
  `MOVE_CTOR_FOR_CALL`, `DTOR_FOR_CALL` (a declared member that is
  trivial for calls only because every subobject's is) are set by sema
  at the class's `}` (spec/sema.md "The `trivial_abi` attribute").
  `can_pass_in_registers` (§8.13) reads "trivial" as trivial-for-call:
  a member is trivial, or the class has `TRIVIAL_ABI`, or the member is
  not user-provided and its kind's `*_FOR_CALL` bit is set. The "all
  copy/move constructors deleted → indirect" rule is unchanged. Layout,
  mangling and the coerced register types are those of any class of the
  same layout passed in registers.
- *Destroyed in callee* (`is_destroyed_in_callee`, clang
  `isParamDestroyedInCallee` under Itanium): a class passed in
  registers whose destructor is not trivial. Codegen: spec/codegen.md
  §7ac.
- Tests: `tests/codegen/trivial_abi_subobjects.cpp` (signatures of
  dropped/propagated cases, both oracles, both targets),
  `tests/conformance/dcl.attr/trivial-abi-attribute.cpp`
  (`__can_pass_in_regs`).

### 8.27 Landed (WP-462): block-scope `extern` names, shared and structor asm labels
- **Block-scope `extern` declarations.** A function declaration or an
  `extern` variable declaration at block scope names the entity of its
  innermost enclosing namespace ([basic.link]/6), so it mangles there,
  as clang's `mangleNameWithAbiTags` walks a local container out to its
  namespace for an entity with linkage (`mangle::local_extern_ns`, used
  by the context walk): `void f() { extern void g(int); }` declares
  `_Z1gi`, and in an instantiation of `template<class T> void f() {
  extern void g(int); extern int ev; }` the names are `_Z1gi` and `ev`,
  not `_ZZ1fIiEvvE1gi` / `_ZZ1fIiEvvE2ev`. A block-scope variable
  without `extern` stays a local entity (§8.10).
- **One label, one symbol.** An asm label replaces the mangled name of
  the entity it is on (spec/sema.md "GNU asm labels"), so declarations
  of different types whose labels are equal name one symbol: codegen
  makes one function or global for them (spec/codegen.md §7z), never a
  suffixed `@lbl.1`.
- **Structors and conversion functions** take a label as other member
  functions do. Every structor variant (C1/C2, D0/D1/D2) mangles as the
  label, so the first variant defined is the definition and the
  complete-object alias (C1 → C2, D1 → D2) is not emitted; a virtual
  destructor's vtable names the label in both destructor slots, as
  clang does. A class with virtual bases: the complete-object variant
  replaces the base-object definition (WP-492, spec/codegen.md §7z).

### Landed sections after WP-488: `spec/landed/abi/`
From WP-488 on, a work package's Landed section is not appended here as
another `### 8.NN`: it is its own file, `spec/landed/abi/WP-NNN.md`
(title line `# WP-NNN — <title>`, the same content as a subsection
above), so open pull requests never conflict on this chapter
(spec/README.md "Landed sections"). They are as normative as this file;
read that directory after the last numbered subsection above.

### 8.28 Landed (WP-803): `pass_object_size` and `overloadable`
A function declared `overloadable` is mangled even with C language
linkage (clang `shouldMangleCXXName`). A `pass_object_size(t)` parameter
appends the vendor qualifier `U17pass_object_size<t>`
(`U25pass_dynamic_object_size<t>`) after the parameter's type in the
`<bare-function-type>` (clang `mangleBareFunctionType`; `mangle.rs`
`bare_function_type`), e.g. `_Z5namedPKcU17pass_object_size0i`. The
hidden `size_t` arguments are not part of the mangled type.

### 8.29 Landed (WP-818): standard-library mangling parity and the sweep
`scripts/mangle-sweep.sh` (docs/VALIDATION.md "Mangling sweep") compiles
each TU in `tests/mangle-sweep/` with kiln++ and clang++-19, against
libc++ and libstdc++, with `-std=c++26 -O0 -S -emit-llvm -fno-exceptions
-w -U__cpp_explicit_this_parameter` (clang 19 leaves that macro undefined,
kiln defines it as clang 22 does, and libstdc++ selects overloads on it).
Both IRs then go through `opt-19 -passes=always-inline`: clang runs the
always-inliner itself even at -O0 and kiln leaves it to LLVM, so without
the pass the `always_inline` functions that survive differ. Every `_Z`
symbol defined, declared or referenced must appear in both;
internal-linkage closure names `$_N` are compared without their number.

The rules the sweep found are listed in `spec/landed/abi/WP-818.md`:
non-dependent `sizeof`/`alignof` as literals, substituted `sizeof...` and
enumeration parameters, dependent CTAD names (untagged, with the
expression profile keyed on the template name), alias templates and
template template parameter specializations in qualifiers, the
injected-class-name as a substitution in constraints, `J...E` grouping of
a template template parameter's pack, abominable function types, closure
numbering in pack expansions, abi_tag ordering for out-of-line members,
and the inheritance of `always_inline`/`noinline` across redeclarations.

The sweep went from 988 mismatches (libc++ 840, libstdc++ 148) to
17 (libc++ 16, libstdc++ 1). What remains is clang-only: calls clang 19 emits that kiln does
not, none of them a different name for the same entity.

- libc++ `__introsort<..., false>` (`sort` with `greater<>` and a
  projection): clang emits the dead arm of `_UseBitSetPartition ?
  __bitset_partition(...) : __partition_with_equals_on_right(...)`, an
  aggregate-valued conditional it does not fold at -O0, and with it the
  `__bitset_partition` helpers (`__populate_left_bitset`,
  `__swap_bitmap_pos`, `__libcpp_ctz`, `ranges::iter_swap`, ...). kiln
  folds the constant condition.
- libstdc++ `std::visit`: kiln folds `__as(v).valueless_by_exception()`
  for a never-valueless variant to `false` (a constant expression under
  P2280, which clang 19 does not implement), so it does not call
  `__variant::__as`.

### 8.30 Landed (WP-1275): C names (`Ast::lang_c`)
A C translation unit (`Ast::lang_c`, set by the parser from
`ParseOptions::c`) has no mangling (clang `shouldMangleCXXName` is false
outside C++): every function and variable is its plain name, an
internal-linkage `static int s;` included (`s`, not `_ZL1s`); only an
`overloadable` function keeps its Itanium name. Every entity with external
linkage has C language linkage (`is_extern_c`; a local variable has none
unless it is a block-scope `extern`). A file-scope `const` object has
external linkage ([C17 6.2.2]/5; C++'s internal-`const` rule is off). A
static local is `<function's name>.<name>` (clang `getStaticDeclName`,
`main.n`), a repeated one uniqued by LLVM (`.1`). Tests:
`tests/c/linkage/symbol-names.c`, `tests/c/interop/`.

### 8.31 Landed (WP-1361): run-time `std::meta::info`
`std::meta::info` is classified, passed and laid out as `std::nullptr_t`,
its ABI twin (`BuiltinType::abi_twin` maps `MetaInfo` to `NullPtr`): size
8, alignment 8, LLVM type `ptr`, INTEGER class on x86-64 and a GPR on
AArch64, without `noundef`; a class holding one is classified as a class
holding a pointer. A run-time `info` always holds the null reflection
(spec/codegen.md "Run-time reflections").

### 8.32 Landed (WP-1739): AAPCS64 pure scalable types and SVE tuples
From `-fclang-compat=20` (`call::aarch64_pure_scalable`, clang 20+
`AArch64ABIInfo`):
- **Register counts.** Arguments are classified in order, counting the
  SIMD/FP registers (NSRN, at most 8) and SVE predicate registers (NPRN,
  at most 4) they take: a floating-point scalar, a vector, a
  fixed-length SVE data vector and a 64- or 128-bit illegal vector take
  one Z; an HFA/HVA takes one per member; `svbool_t`, `svcount_t` and a
  fixed-length predicate take one P; an SVE builtin takes its vector
  count. Arguments past the prototype's named ones are unnamed (clang
  `IsNamedArg`), as is every `va_arg` read.
- **Pure scalable type** (`pure_scalable`, `passAsPureScalableType`): a
  class (no union, passable in registers; empty bases and fields
  skipped) or nonempty array whose members are, at every depth,
  fixed-length SVE vectors and predicates, or an SVE tuple; at most 12
  parts; at least one. It is checked after the HFA/HVA rule, and a
  fixed-length SVE vector is no HFA/HVA base from clang 20.
- **Passing.** A named pure scalable argument whose Z and P counts both
  still fit goes as `ArgKind::CoerceAndExpand`: one IR argument per part,
  of its scalable type (`<vscale x 128/E x T>` for data, `<vscale x 16 x
  i1>` for a predicate); otherwise (unnamed, or out of registers) it is
  `Indirect` without `byval`. A return value is classified the same way
  with all registers free: one part is returned as itself, several as a
  packed literal struct of them, more than 8 Z or 4 P in memory (`sret`).
  An SVE tuple instead is `Direct` with its IR type, a struct of its
  vectors (`IrTypes::convert`; clang 19 used one wide scalable vector),
  flattened to one IR argument per vector.
- **Memory view.** The `coerce` struct is the class's IR type flattened
  (`flatten_ir`, clang `flattenType`: arrays expanded, `[N x i8]` padding
  kept whole and paired with no part). Codegen (spec/codegen.md §6)
  addresses each non-padding element with a struct GEP and converts with
  `llvm.vector.extract`/`insert` (a predicate through `<vscale x 2N x
  i8>`). Were the non-padding elements and the parts ever to differ in
  number, the class goes by reference.
- `-fclang-compat=19` keeps clang 19's lowering: such a class is an
  ordinary aggregate (an HVA when its vectors are 128-bit).
Tests: `tests/conformance/ext.arm.sve/ir-sve-pure-scalable-types.cpp`,
`ir-sve-tuples-by-value.cpp` (IR only, no SVE hardware on the test hosts),
`kiln_driver` `sve_pure_scalable_by_value`.

### 8.33 Landed (WP-1745): Swift calling conventions, x86 interrupt
`swiftcall` (`swiftcc`) and `swiftasynccall` (`swifttailcc`) bypass the
target ABI (clang `arrangeLLVMFunctionInfo` → `swiftcall::computeABIInfo`;
`kiln_abi` `swift.rs`), on both targets:
- **Classes.** One that cannot be passed in registers is `Indirect`
  without `byval` (the class's alignment). Otherwise it is lowered
  (`SwiftAggLowering`) into byte-range entries: the vptr, the
  non-virtual bases at their offsets and the fields (union members all
  at the start), down to scalars by `ConvertType` (`bool` stays `i1`);
  arrays per element, `_Complex` as its two parts, member pointers,
  bit-fields (the bytes they touch) and illegal integers (other than
  1, 8, 16, 32, 64, 128 bits) opaque, an `_Atomic` padding opaque. A
  vector is split into legal vectors (x86-64: more than 8 and at most 16
  bytes; AArch64: a power-of-2 element count in 8 bytes, or in 16 with
  more than one element), else elements; a value not at a multiple of
  its natural alignment (store size rounded to a power of 2) is opaque
  (a vector is split first). Overlapping entries merge (equal types
  stay, integer beats pointer, else opaque). Then entries meeting in one
  8-byte chunk merge when neither is floating-point or a vector, and
  each run of opaque bytes becomes, per chunk, the smallest aligned
  power-of-2 integer covering it.
- **Passing.** No entries: `Ignore`. More than four registers (a
  pointer one, an integer one per 64 bits, a float or vector one):
  `Indirect` without `byval` (an `sret` return). Otherwise
  `ArgKind::CoerceAndExpand`: the entries as separate IR values, each
  stored to or loaded from the object viewed as the entries' struct with
  `[N x i8]` padding; a return of several is a non-packed literal struct
  (an SVE pure scalable return stays packed, §8.32).
- **Others.** A vector is lowered as a class of its own (so a Swift
  `<8 x float>` is two `<4 x float>`, `noundef` as its elements; a
  scalar's temporary is aligned to the larger of the entries' struct and
  the IR type's preferred alignment, a result's made before the
  arguments'). `_Complex` is returned `Direct` and passed as its two
  values (clang `Expand`; written as a `CoerceAndExpand` of the parts).
  `void` is `Ignore`; everything else is `Direct` with its IR type and
  no extension attribute. `min-legal-vector-width` counts the expanded
  parts.
- **`swiftasynccall` tail calls** (clang `EmitReturnStmt`): in a
  `swiftasynccall` function, a return whose operand (after its
  full-expression cleanups) is itself a call of a `swiftasynccall`
  function type (direct, through a pointer or reference, or a member
  call; not a member-pointer call, whose callee has the bound member
  function type) emits that call `musttail` followed by `ret`.
- **Mangling**: `U9swiftcall` / `U14swiftasynccall` (vendor qualifiers
  on the function type).
- **Swift parameter ABIs** (spec/sema.md §4.5; clang
  `ConstructAttributeList`'s `ParameterABI` switch, on a declaration and
  a call site alike): `swift_context` adds `swiftself`,
  `swift_async_context` `swiftasync`, `swift_error_result` `swifterror`;
  `swift_indirect_result` adds `noalias`, `sret(<pointer type>)` on the
  first one when the function returns `void` and has no `sret` of its
  own, and `dereferenceable(sizeof)` / `align` of a complete,
  constant-size pointee (replacing a reference's own). A
  `swift_error_result` argument (clang `EmitCall`) is passed as an
  `alloca swifterror ptr` temporary (`swifterror.temp`) that holds the
  error value loaded from the argument, stored back to it right after
  the call (not after a `musttail` call); the callee (clang
  `EmitFunctionProlog`) copies the incoming error value to a
  `swifterror.temp` of its own, which the parameter then points to, and
  copies it back at the end of the function on the normal path
  (`Cleanup::CopyBackSwiftError`, clang `CopyBackSwiftError`). clang 19
  and 22 agree. Mangling (clang `mangleExtParameterInfo`): inside a
  function type, a non-ordinary parameter is preceded by
  `U13swift_context`, `U19swift_async_context`, `U18swift_error_result`
  or `U21swift_indirect_result` (not a substitution candidate); a
  function's own name does not mention them.
- **x86 `interrupt`** (spec/sema.md §4.5): a definition gets
  `x86_intrcc`, its first parameter `byval(T)` of the pointee type (`i8`
  for `void`, an opaque `type {}` for an incomplete class) and
  `"disable-tail-calls"="true"`.
Tests: `tests/conformance/dcl.attr.cconv/ir-swiftcall-{x86_64,aarch64}.cpp`,
`swiftasync-musttail-{x86_64,aarch64}.cpp`, `swiftcall-diags-x86_64.cpp`,
`x86-interrupt-ir-x86_64.cpp`.

## Emission query

`kiln_abi::emission` (`EmissionQuery` on `Ast`, `Emit`) answers, for a
function or a dynamic class's vtable, whether this translation unit
defines the symbol, defines it only when used, expects it elsewhere,
has no symbol for it, or cannot tell (a closed list). Code generation's
linkage decisions are the same code (`fn_def_linkage`,
`set_def_linkage`, `defined_elsewhere`, `discardable_fn`,
`vtable_linkage` match over `Emit`'s answers). Whether a definition is
emitted at all also depends on what the unit uses, which the query does
not see; that the answers agree with the emitted symbols, and with
their linkage, is enforced by a differential test over the corpus. The
answer type, the rule order, the
vtable mapping, the closed `Unknown` list, the USED contract for pure
virtual functions and the differential test are in
`spec/landed/abi/WP-3867.md`.

For an externally linked member class of an implicitly instantiated
class template, an explicit instantiation that first completes the class
sets its vtable emission kind (WP-4101). A definition gives the vtable,
emitted RTTI and typeinfo name `weak_odr` linkage. A declaration expects
the definitions elsewhere. If a prior use completed the class, its
vtable and RTTI keep their implicit `linkonce_odr` linkage. A later
explicit instantiation definition can request these tables even when the
prior use only needed a complete type. If an earlier
`extern template` completed it, its vtable remains external. In both
cases, a later explicit instantiation definition still instantiates its
members at that point.

## Unit symbols

`kiln_abi::unit_symbols::unit_symbols(ast, compiler)` (WP-6773) lists the
symbols a compiler makes for a finished unit, one row
`(subject, role, Result<name, Reason>)` for each: the name of a symbol
of a declaration or type, or why it is not given. A wrong name is worse
than none, so what the unit does not settle is a `Reason`, never a
guess.

- **Name.** The raw bytes in the object file. A leading `\01` of an asm
  label is LLVM's marker, not part of the symbol.
- **Meaning of `Ok`.** The name the symbol has in every object in which
  this compiler emits or references it. Whether this unit's object does
  is the emission query's answer. The comdat of a structor (`C5`, `D5`)
  names a section group.
- **Subject.** The first declaration, or the type of a type descriptor.
- **Compiler.** The family, the major version and the ABI flags of the
  command. Modelled are clang 19 and 22 without `-fabi-version` and with
  no `-fclang-abi-compat` below the version, and g++ 13, 14 and 16 with
  no `-fabi-version` but 0.
- **The unit** is parsed at the level asked for (`-fclang-compat=19` for
  clang 19), which the AST does not record, and with
  `static_init_facts`, without which a guard or a TLS initialization
  function is `NotComputed`.

Rows are in declaration order and cover the roles that apply to a
declaration, then come the type descriptors of the types that are not
defined classes: those a `typeid`, a `throw`, a handler or a dynamic
exception specification of the unit asks for, and the types these refer to
(the pointee of a pointer, the class and the pointee of a pointer to
member). An array stands without the qualifiers of its elements
(`_ZTIA2_1I` for `typeid(const I[2])`), but in clang's dynamic exception
specifications (`_ZTIA2_K1I`). In a handler or a dynamic exception
specification g++ takes a reference to an array or a function for the pointer
the type decays to: `catch (const I (&)[2])` has the rows of `I*` and `I`
(`_ZTIP1I`, `_ZTI1I`), a function type those of the pointer and its own. The
pointee of a pointer or pointer to member is the function type without
`noexcept` (`_ZTIFvvE` for `void (*)() noexcept`), in g++ also without the
qualifiers of a member function (`_ZTIFvvE` for `void (S::*)() const`,
`_ZTIKFvvE` in clang). A type that the unit does not hold is not made for its
row, and the type as written, whose descriptor no compiler defines, does not
stand for it: *Completeness* lists these descriptors. A deduction guide has no
row, and an automatic variable has one only when it is a `const` array or class
object with an initializer: a compiler may keep its value in a constant with a
symbol (`z.0` from g++, `_ZZ1fvE1z` from clang with `-fmerge-all-constants`),
which is listed as a static local, `NotComputed`.

**Completeness** (WP-6794). Every symbol the unit's own object defines has a
row, `Ok` or a `Reason`, but for the kinds listed here. A closure type has
rows for its call operator, conversion function and static invoker and their
specializations, wherever the lambda-expression stands. One row can stand for
several symbols: g++ makes some functions of a closure type, and some with a
closure type among their template arguments, twice, under two names
(`_ZNK1cMUlT_E_clIiEEDaS0_` and `…DaS_`, `_ZN1FIiE2goIN1OIiE1fMUlRKiE_EEEiT_S5_`
and `…S6_`). Without a row are:

- *The unit's own symbols*, which belong to the unit or to the compiler's
  runtime and not to a declaration: `unit_symbols` has no row for them.
  `is_the_units_own(symbol)` tells them by name:

  | Pattern | Made by | What it is |
  |---|---|---|
  | `_GLOBAL__*` (`_GLOBAL__sub_I_a`, `_GLOBAL__sub_I.00200_a`, `_GLOBAL__sub_D_a`, `_GLOBAL__I_000200`) | both | runs the initializers or destructors of the unit |
  | `_Z41__static_initialization_and_destruction_*` (`…_0v`, `…_1v`) | g++ | the same, one for each priority |
  | `__cxx_global_var_init`, `__cxx_global_var_init.N` | clang | initializes one variable |
  | `__cxx_global_array_dtor`, `__cxx_global_array_dtor.N`, `__dtor_*` | clang | destroys one variable |
  | `__tcf*` (`__tcf_0`; `__tcf_ZL2y5` from g++ 16) | g++ | destroys one array |
  | `_ZGIW*` (`_ZGIW3foo`), and its flag `_ZGIW*__in_chrg` in clang, `_ZZ<n>_ZGIW*E9__in_chrg` in g++ | both | initializes a module unit, once |
  | `__tls_init`, `__tls_guard` | both | initializes the `thread_local` variables of the unit |
  | `CSWTCH.N`, `C.N.M` | g++ | a table made of a `switch`, a constant made of an initializer |
  | `._anon_N`; `.compoundliteral`, `.compoundliteral.N` | g++; clang | the object of a compound literal |
  | `DW.ref.*`, `GCC_except_tableN`, `__clang_call_terminate` | both, clang, clang | exception handling |

- *Clones* the optimizer makes of a function, which have its name and a
  suffix: `.localalias`, `.cold`, `.isra.N`, `.part.N`, `.constprop.N`,
  `.lto_priv.N`. So have the versions of a function (`target_clones`):
  `.default`, `.avx2`, `.resolver`, `.ifunc` and the like. Labels of the
  assembler (`.L*`) are no symbols of the program, and what an `asm`
  declaration defines is not looked at.
- *The parts of a coroutine*: `.actor` and `.destroy` after g++'s name of the
  frame function, `.resume`, `.destroy`, `.cleanup` and
  `.__await_suspend_wrapper__*` after the coroutine's name in clang.
- *A specialization only the compiler makes*: g++ instantiates some variable
  templates while it resolves an overload, which clang and kiln do not
  declare.
- *The default constructor of a class that inherits a constructor template
  that can be called without arguments* and declares another constructor
  (`template <class... T> B(T...)`, `template <class T = int> B(...)`,
  `template <class T = int> B(T = 3)`): clang declares one (`_ZN1DC2Ev`),
  kiln does not.
- *The descriptor of a type the unit does not hold* (`_ZTI`, and `_ZTS` with
  each). It has its row when a declaration or an expression of the unit uses
  the type. These are:
  - the array without the qualifiers of its elements, where the unit has only
    the qualified array: below a pointer or pointer to member (`_ZTIA2_1I`
    for `const I (*)[2]`, `_ZTIA_1I` for `const I (*)[]`), and where a
    reference to it is asked for (clang's `_ZTIA3_PKc` for a handler of
    `const char* const (&)[3]`);
  - the pointer that a handler's reference to an array or function decays to
    in g++ (`_ZTIP1I` for `const I (&)[2]`, `_ZTIPF1IiE` for `I (&)(int)`),
    and so in a dynamic exception specification;
  - the function type without `noexcept`, below a pointer or pointer to member
    (`_ZTIFvvE` for `void (*)() noexcept`), or in g++ a handler's reference;
    in g++ also the function type without the qualifiers of a member function
    (`_ZTIFvvE` for `void (S::*)() const`).
- *The functions of a reference's temporary* in g++: `_ZTH<variable>N_`
  (`_ZTH2tr_`, `_ZTH2tr0_`) initializes the temporary that a `thread_local`
  variable extends, `_ZGV<variable>N_` (`_ZGV2ir_`) guards that of an inline
  variable or a specialization. The temporary itself (`_ZGR2tr_`) has its row.

| Role | clang 19, 22 | g++ 13, 14, 16 |
|---|---|---|
| declaration | computed | the forms below |
| structor variant, structor comdat | computed | the forms below |
| static local, guard | computed | the forms below |
| TLS wrapper, TLS init | computed | the forms below |
| vtable, VTT, construction vtable | computed | the forms below |
| typeinfo, typeinfo name | computed | the forms below |
| thunk, reference temporary | computed | the forms below |
| template parameter object | computed | classes of integers and enumerations |

**Tables, thunks and temporaries** (WP-6793). `Ok` says how the symbol is
named, as for every role, not that this object has it. A class whose key
function is defined elsewhere has a row with the name: an object that
builds one refers to the table (`U _ZTV1K`). Every class has the names of
its type descriptor, which an object writes only for a `typeid`, a `throw`,
a table or another descriptor that needs it, and with `-fno-rtti` for none
of the tables; the AST does not record that option.

- *Typeinfo, typeinfo name*: each class with a definition, then the types
  the unit names in `typeid`, `throw`, a handler or a dynamic exception
  specification, without reference and top-level cv-qualifiers, and what
  pointers and pointers to members among them point to. The descriptor of
  a pointer to a `noexcept` function points to that of the function type
  without `noexcept` (`_ZTIFvvE`). Its row requires that the unit hold the
  latter type. The fundamental types a unit writes only because it defines
  the runtime's `__cxxabiv1::__fundamental_type_info` have no row.
- *Vtable*: each dynamic class. *VTT*: each class with virtual bases.
- *Construction vtable*: one row for each table the VTT points into beside
  the class's own, in the order of the VTT. `base_path` lists the bases
  that lead to the subobject, a virtual base after the first class that
  names it. A class whose VTT points into no other table has one row with
  `base_path: None` and `NoSymbol`.
- *Thunk*: one row for each adjustment of a virtual function that some
  table of its class needs, `slot` counting from 0 in the order code
  generation defines them. A destructor has the thunks of the complete
  destructor, then those of the deleting one. A virtual function without
  thunks has one row with `slot: None` and `NoSymbol`. An override that
  adjusts `this` and a covariant result has in g++ one more thunk, which
  adjusts the result alone (`_ZTch0_h8_N1S1cEv` beside
  `_ZTchn16_h8_N1S1cEv`); it has the last places. A pure function with a
  covariant result has only those: g++ makes them where the function is
  defined, clang makes none. No table refers to them, so the accessor asks
  the layouts for them (`VTableSession::with_pure_results`) and code
  generation does not.
- *Reference temporary*: one row for each temporary a variable extends,
  with its number, given for three shapes of the initializer (see below).
  That of an automatic variable is on the stack: `NoSymbol`.
- *Template parameter object*: one row for each value.

Where a class has no layout, or a table is too large to lay out, the row
is `NotComputed`, with `slot` or `base_path` `None`.

The reasons, a closed list; a templated entity is `Dependent` for every
compiler, and a compiler that is not modelled is `NotModelled` for the
rest:

- `NotModelled`: the family, version or flags; for g++ also a form of
  declaration that no test proves equal.
- `KnownDivergence`: the compiler is known to name the form otherwise
  than kiln does.
- `Unmangleable`: an expression in the name has no encoding (§8.15).
- `NoSymbol`: the compiler makes no symbol in this role: an immediate or
  deleted function, the complete constructor of an abstract class
  (clang), the comdat of a structor of a class with virtual bases or of
  one that is neither `weak` nor `weak_odr`, the guard or TLS
  initialization of a variable that runs no code, the thunk of a function
  that needs none, the construction vtable of a class that has none, the
  temporary of an automatic variable.
- `Dependent`: a templated entity; its instantiations have rows.
- `NotComputed`: the unit does not settle the name, or a class has no
  layout.

**One path.** Every name comes from the function of `kiln_abi::mangle`
that code generation calls: `mangle_decl`, `mangle_structor`,
`mangle_structor_comdat`, `mangle_static_local`, `mangle_guard`,
`mangle_thread_local`, `mangle_class_special`, `mangle_ctor_vtable`,
`mangle_rtti`, `mangle_thunk`, `mangle_ref_temporary`,
`mangle_param_object`; the adjustments of the thunks and the construction
vtables come from the vtable layouts it lowers (§8.5). The discriminator of a static local comes from
`mangle::StaticLocalNumbers` in both: code generation hands in the static
locals as it emits them, the accessor as they are declared.

**Settled names.** These parts of a name depend on what is generated or
named, in which order:

- *The discriminator of a static local.* In a function other units can
  name clang counts the static locals of one name as declared, those in
  dead or discarded statements included; elsewhere as emitted. Kiln
  counts as emitted. A name is given when the variable is the only static
  local of its name in the function, or when it and those before it are
  declared in the statements that always run: before the first that is not
  a declaration, an expression that returns, or a block of these. The same
  must hold, with the same number, in each function that declares a static
  local at the same place: the pattern of an instantiated function, or of a
  lambda or local class in one. An anonymous union has the name of its
  first named member for the compilers and none for kiln: see the
  divergences.
- *The `$_N` of a closure type or unnamed class without a mangling
  number.* Clang hands them out as it first writes each into a name,
  which depends on the optimization level: `$_N` of two closures of one
  function can swap between `-O0` and `-O1`. A name is given to the only
  such class of a function, or of the unit; to several closure types of a
  function only when its statements run in order and each closure type is
  named by a call before the next lambda-expression is evaluated. A
  generic lambda, or a function with a deduced return type or a
  `constexpr` function specialized for a closure type, is instantiated
  and named while the caller is parsed: such a closure type settles
  nothing.
- *The discriminator of a local class* of a function that is internal, or
  neither inline nor instantiated. Clang counts the classes, enumerations
  and static locals of one name together, and those without a name (the
  classes a typedef names, the static structured bindings), as it first
  names each; the static anonymous unions are among those without a name.
  kiln counts each kind as declared. A name is given to the only one.
- *The discriminator of a static structured binding.* In any other
  function clang gives none (`_ZZ1fvEDC1c1dE` for the second), kiln
  counts them, together with the static anonymous unions. A name is given
  to the only one of a function that has no such union.
- *The namespace of a tag* declared in an inline namespace and defined
  outside it: clang writes the inline namespace until the definition,
  kiln never (§8.15).
- *A local class of an instantiation that a typedef names*: clang writes
  `Ut_` while it completes the class and the typedef's name afterwards
  (§8, D1 to D6).
- *A template-id that names a function and is not called*, in a signature
  (`decltype(&f<8>, x)`): clang leaves it unresolved beside a dependent
  operand (`ad1fILi8EE`), kiln writes the function (`adL_Z1fILi8EE…E`).
- *A `vectorcall` function*: LLVM appends the size of the arguments
  (`_Z1vdd@@16`) after the name is made.

**Divergences of kiln from the compilers** (clang at both levels, but as
noted) are `KnownDivergence`:

- for every family, g++ included: a static anonymous union of a function,
  its guard, and each static local of the function that has the name of a
  member of such a union, with its guard. The compilers name the union
  after its first named member and count it among the static locals of that
  name (`_ZZ1fvE1a`, then `_ZZ1fvE1a_0` for `static int a`); kiln counts the
  unnamed variables of a function by themselves. A union in a discarded
  statement of a template counts for clang;
- for every family: the closure types of a scope that holds a lambda in a
  requires-expression, and what is named through one (the call operator,
  its static locals and their guards, a specialization over it). A scope is
  a function body, the initializer of a variable or member, or a default
  argument, and for a member of a class template the class. Whether the
  lambda in the requires-expression is counted depends on the compiler, its
  version and the kind of scope, and kiln agrees with none of them
  everywhere;
- the guard and the TLS functions of a variable with an asm label (clang
  derives them from the mangled name, kiln from the label), and a label
  that is not UTF-8;
- the guard and the TLS functions of a variable with C language linkage
  that has abi tags, its own or of its type: the compilers write the tags
  (`_ZGV2tvB1x`), kiln derives them from the plain name;
- a member of an anonymous union or struct in an expression or argument
  (`f<&D::m>`): clang writes the unnamed type (`adL_ZN1DUt_1mEE`), kiln
  leaves it out;
- a signature that calls an overloaded or not yet resolved member of the
  implicit object (`decltype(f(x))`): clang writes the name alone
  (`cl1ffp_`), kiln and g++ the object too (`cldtdefpT1ffp_`);
- a closure type numbered after one of another block of its namespace:
  clang starts again in each block, and gives two types one name;
- the closure types of a function in which one stands in the trailing
  return type or requires-clause of another: clang gives that one no
  number;
- a local class of an inline or instantiated function whose name is
  declared more than once there (`struct L; struct L {};`): clang counts
  the declarations;
- the address of, or a reference to, an object or function whose type is
  not the one the parameter names (`const int&` to an `int`), as an
  argument of a class or variable template: kiln writes the conversion
  (`_ZN1HIXcvRKiL_Z2giEEE3getEv`), clang only for a function template
  or a deduced parameter type (`_ZN1HIL_Z2giEE3getEv`);
- a specialization of a function template instantiated in an `extern "C"`
  block, and what is named after it: kiln takes the C linkage of the
  block, clang and g++ mangle it;
- an explicit specialization of a function template that is written
  without a qualifier outside the template's inline namespace: clang
  names it where it is written (`_Z2pfIiEiT_`);
- an explicit specialization of a member function with a trailing
  requires-clause, whose constraint clang leaves out, and a constructor
  inherited from a constrained template, whose constraint kiln leaves
  out;
- an internal operator, conversion or literal operator function: clang
  marks identifiers only with `L`;
- an inherited constructor declared with `...`, of a template or not
  (`struct D : B { using B::B; };` with `B(int = 1, ...)`): clang calls the
  base's constructor in place and has no symbol `_ZN1DCI21BEiz`. Only the
  constructor of a virtual base has one, which a class derived from `D` calls
  (`_ZN1DCI21VEiz`); it answers the same;
- a specialization of an inherited constructor template that has no parameter
  (`struct D : B { using B::B; D(D&&) = default; };` with `template <class...
  T> B(T...)`): clang declares a default constructor (`_ZN1DC2Ev`), kiln uses
  the inherited one (`_ZN1DCI21BIJEEEDpT_`);
- at level 19, `C{x}` in the signature of a member template of a
  specialization: clang writes `cv`, kiln `tl`;
- the descriptor of an array with qualified elements in a dynamic exception
  specification. Clang keeps the qualifiers here (`_ZTIA2_K1I` for
  `throw(const I (&)[2])`). Kiln conservatively refuses this name;
- at level 19, a construction virtual table in whose name the base is
  written with a substitution from the class's own name. Clang 19 does not
  make one of the class itself, or for the base as a whole: for the base
  `Y` of `D<Y>` it writes `_ZTC1DI1YE0_1Y` and for the base `M<D>` of `D`
  `_ZTC1D0_1MI1DE`, clang 22 and kiln `_ZTC1DI1YE0_S0_` and
  `_ZTC1D0_1MIS_E`. The name is given only where the base's name mangled
  alone is the one in it, which also leaves out names clang 19 writes as
  kiln does (`_ZTCN1n1GE0_NS_1BE`);
- for every family, each temporary of a variable whose initializer has none
  of the three shapes below.

**Reference temporaries that are given.** The compilers do not extend the
same temporaries, and do not number them alike: clang extends nothing that
a class prvalue binds which initializes a member by value, and g++ nothing
in an operand of `?:`. None extends what parenthesized aggregate
initialization binds; kiln does (a fault of its front end, WP-6800). In a
default member initializer clang 19 extends nothing, and clang 22 can number
what it extends there first. Clang numbers the temporaries of a list with
designators as they are written, kiln as the members are declared. So the
accessor does not look for the forms that differ. It gives the temporaries
of a variable only if its whole initializer has a shape for which all five
compilers write the same symbols, each for the same temporary, and answers
`KnownDivergence` for all of them otherwise:

- a *reference* bound directly to one temporary: `const long& r = 2L;`,
  `const A& a = A{k};`;
- a *`std::initializer_list`*, or a reference to one, made from a braced
  list: its array is one temporary, and for the reference the list object
  is the other, numbered first;
- an object of a class without base classes, initialized by a *braced list*
  (`R r = { A{1}, 2, 3L };`, not `R r = R{…}`) that writes an element for
  each member, with its braces, in the order of the members, and does not
  come from a macro. Each element is a temporary bound directly to a
  reference member, or creates none. The order check compares source
  offsets. It does not guard against an out-of-order designated list
  whose designators or braces are in different files. Clang accepts this
  order as an extension and g++ rejects it. For clang the accessor may
  swap the names of the temporaries.

The type of such a temporary, of an element of the `std::initializer_list`
and of a member initialized by value holds no reference and no array of
classes, in its own members and bases neither. What initializes them is
made only of literals, names, members, unary and binary operators but the
comma, implicit conversions, constructor calls, braced lists and `T(…)` or
`T{…}` for a class `T`. Everything else is not proven: `?:`, a comma,
other written conversions, calls, default arguments and default member
initializers, a list that leaves out elements, parenthesized aggregate
initialization, a temporary bound to a reference to its base, and an array
of classes.

The accessor looks for these forms in the unit, or the mangler notes them
as it writes a name (`mangle::Doubts`), and only when the accessor asks:
code generation is not touched.

**g++.** Kiln has clang's mangler, with a mode for the forms g++ writes
otherwise. `Ok` is given for the forms the differential test proves
equal: functions, variables, constructors and destructors that other
units can name, and a static local that is the only one of its name in
such a function, declared in named namespaces and classes, whose
signature is made of fundamental, class and enumeration types, pointers
and references, and specializations over these types.

The tables and type descriptors, thunks, reference temporaries and
template parameter objects use only the forms common to the two manglers.
The extra spellings below for declarations do not extend to these roles.
An otherwise ordinary class local to a function or in an unnamed
namespace gives `NotModelled`.
The descriptor of another type is given for fundamental types, enumerations
and pointers to these forms. A template parameter object requires a class
without bases whose members are integers, enumerations or such classes,
none of them a bit-field or `[[no_unique_address]]`. A reference temporary
also requires one of the three initializer shapes above.

For these roles a form for which the mangler has g++'s own spelling
(`Mark::Own`) gives `KnownDivergence` unless an earlier check refuses
a local or internal type. In that case the answer is `NotModelled`.
For example, a static reference in a constructor or destructor gives
`KnownDivergence` for its temporary when it binds to an `int` literal,
but `NotModelled` when it binds to a value of a local enumeration or class.
For a class `D` local to a specialization of a `static` function template,
the type descriptor of `D` gives `KnownDivergence`, that of `D*` gives
`NotModelled`.

The following forms in a name or its enclosing scopes have g++'s own
spelling.

- A constructor or destructor enclosing a static local or a closure uses
  `C4` or `D4` in g++, even when the local's own row has a name.
- A closure that clang leaves unnumbered, or one in the default member
  initializer of a class template, uses g++'s numbering or member prefix.
- A specialization of a `static` function or variable template uses g++'s
  rule for the linkage marker `L`.
- A constrained template loses the constraint in g++ 13. A constraint
  alone remains `NotModelled` from 14 on.
- A call of a function template looked up again at instantiation can lose
  its namespace in g++.

These roles also refuse a member of a dependent type named in an
expression (`Mark::Named`). The rules below for where the scoped name is
written distinguish `KnownDivergence` from `NotModelled`. A type checked
only for ABI tags, such as the return type of a non-template function, gives
`NotModelled` if it fails the same checks.

One form written otherwise is the qualifier of a dependent name in an
expression of a signature (`X<T>::value`, WP-6761). g++ writes `sr` and
the type with its namespace, substituted, with no `E` after it; clang
writes the qualifier as spelled:

| Written in namespace `n` | g++ | clang |
|---|---|---|
| `X<T>::value`, `X` of `n` | `srNS_1XIT_EE5value` | `sr1XIT_EE5value` |
| `X<T>::value`, `X` global | `sr1XIT_E5value` | `sr1XIT_EE5value` |
| `std::X<T>::value` | `srSt1XIT_E5value` | `sr3std1XIT_EE5value` |
| the same type again | `srS5_5value` | as the first time |

The mode is a field of the mangler's table
(`mangle::AnonIds::with_gnu_qualifiers`) that only the accessor sets, and
only for g++: the names kiln emits are clang's. A signature with such a
name is given when all of it is made of the types above and of

- specializations of class templates of a namespace, their omitted default
  type arguments included, the arguments of a parameter pack in `J`...`E`
  (`srSt4and_IJT_S1_EE5value`; clang writes them as spelled), the member types
  and member templates of these and of template parameters, and alias
  templates of a namespace that name such a specialization, or a member of
  one, over each of their parameters (`std::enable_if_t`);
- the expressions `X<T>::value`, `!`, `&&`, `||`, `+` and `==` over these,
  `int` and `bool` literals, parentheses, a template parameter that is not a
  pack, a static data member that depends on no parameter, and a call whose
  callee and arguments are such expressions, `f<T>()` with explicit
  arguments or a specialization of a function template, as template
  arguments; and `decltype` of `X<T>::value` or of a call.

The function may be a member template of a class template specialization.
Four forms made of these are refused, because g++ writes them otherwise:

- A constant argument of a parameter whose type depends on the template's
  other parameters. The parameter's type decides. While it is dependent
  with the arguments given, g++ writes an expression, for a literal too
  (`template <class T, T V> struct C`: `C<T, 3>` is `1CIT_XLi3EE`, not
  `Li3E`); once it is known, the value converted to it
  (`template <class T, class U, U V> struct D`: `D<T, long, 1 + 2>` is
  `1DIT_lLl3EE`). `Ok` is given for a literal of exactly the known type
  (`D<T, int, 3>`), for a template parameter itself (`D<T, long, N>`)
  and for an argument with a name such as `X<T>::n`. A parameter passed
  on through a substitution (`C<T, N>` in `template <class T, char N>
  using A = C<T, N>;`) can already have undergone a conversion and is
  refused (`A<T, M>` with `int M`).
  An operator over literals with a still dependent parameter type is
  `Ok` only when that type is another parameter of the same list of the
  class template itself (`template <class T, T V> struct C` with
  `C<T, 1 + 2>`). Any other dependent type, such as `typename X<T>::type V`
  or `decltype(T{}) V`, gives `KnownDivergence`.
  Through an alias template with such a parameter
  (`template <class T, T V> using A = C<T, V>;`) the operator is refused
  (`A<T, 1 + 2>` is `KnownDivergence`): the alias can pass the argument on
  to a parameter of a known type, where g++ keeps the expression and the
  mangler has the constant. It is refused too where a default argument
  passes it on (`class Z = C<T, V>` or `class Z = C<T, (V)>`).
- `std::allocator<T>` as a qualifier, `T` the first parameter of its
  template. g++ may take it for the class template itself and write `Sa`
  without arguments and without a substitution (`srSa5value`,
  `NSa4typeE`); whether it does depends on the place in the declaration,
  on the version, and on the other declarations of the unit. As a type of
  its own it keeps its arguments (`SaIT_E`) and is given, as are
  `std::allocator` over any other type and the other abbreviations (`St`,
  `Sb`, `Ss`, `Si`, `So`, `Sd`).
- Two specializations that differ in parentheses only. Where these are
  redundant (`I<X<T>::n>` and `I<(X<T>::n)>`, `I<N>` and `I<(N)>`), g++ has one
  type and one substitution. The mangler has two. Where they group otherwise
  (`I<a && b || c>` and `I<a && (b || c)>`), the types are two for g++ as
  well; they are refused with the others, because the check compares the
  arguments without their parentheses.
- An argument that depends on a parameter and has an integer or enumeration
  type, for a parameter of type `bool` (`B<N>` with an `int N`, directly or
  through an alias template): g++ writes the conversion, `XneT_Li0EE`. It
  writes no other conversion of such an argument.

Which reason a refused signature has depends on where the scoped name is
written. It is `KnownDivergence` where the name stands in a template
argument of the return type or of a parameter's type, or of a type reached
from these through pointers, references, the arguments of specializations
and the type that directly qualifies a member type or member template
(`typename B<X<T>::value>::a*`): the qualifier diverges from clang's,
whatever stands beside it. An expression pack expansion in a template
argument (`I<X<T>::value...>`) is looked into and gives `KnownDivergence`.
The reason is `NotModelled` where the name stands only in these places:

- a function type or an array type (`void (*)(enable_if_t<X<T>::value, T>)`,
  `enable_if_t<X<T>::value, T> (&)[2]`);
- a pointer to member (`enable_if_t<X<T>::value, T> X<int>::*`);
- the qualifier of a member type two or more levels up
  (`typename B<X<T>::value>::a::b*`);
- the type an alias template stands for, and an omitted default argument
  (`H<T>`, where `H` or a default argument of it holds `X<T>::value`);
- an expansion of a type pack, the operand of `decltype`, and a type inside an
  expression (`sizeof(I<X<T>::value>)`).

This is about the reason only: `typename B<X<T>::value>::a::b*` is given
where all of the signature is of the forms above.
A dependent specialization or member type in a signature without such a
name is `NotModelled` too.

The other forms written otherwise (WP-6792; `mangle::gnu`), each compared
with g++ 13, 14 and 16:

| Form | g++ | clang |
|---|---|---|
| closure type in a function no other unit can name | `_ZZL1fvENKUlvE_clEv` | `_ZZL1fvENK3$_0clEv` |
| closure type in the initializer of a variable `v` | `_ZNK1vMUlvE_clEv` | `_ZNK3$_0clEv` |
| closure type in a default member initializer | `_ZNK1TIiE1fMUlvE_clEv` | `_ZNK1TIiEUlvE_clEv` |
| closure type or static local of a structor | `_ZZN1AC4EvE1s` | `_ZZN1AC1EvE1s` |
| specialization of a `static` template at global scope | `_Z1vIcE` | `_ZL1vIcE` |
| constrained template, g++ 13 | `_Z1cIiEiT_` | `_Z1cIiQgtstT_Li1EEiS0_` |
| call of a function template looked up again at each instantiation and named through a namespace (`std::declval<T>()`) | `cl7declvalIT_EE` | `clsr3stdE7declvalIT_EE` |

g++ numbers every closure type, those of one signature apart, in the
function body or the initializer that holds the lambda-expression, in the
order in which their declarators end. g++ 16 counts a lambda with a `static`
call operator among them; g++ 13 and 14 count it by its parameters without
the first one, so that `[](char, int) static` shares its numbers with
`[](int)`. That count is not written: for g++ before 16, a function body or
initializer that holds such a lambda answers `KnownDivergence` for all its
closure types and what is named after them. g++ 13 writes no constraint at
all; a constrained friend is a member of its namespace for it. Beside one of
these forms a name may also hold what is `NotModelled` alone: an entity no
other unit can name, an unnamed namespace (before g++ 16), a closure type
both compilers number alike, a dependent specialization or member type, a
member template of a class template specialization, an integer or enumerator
as a template argument (of a function template only when the type of the
parameter is neither dependent nor deduced, except for g++ 13), an argument
pack, and a function type without qualifiers, attributes or an exception
specification. The last four are answered beside a member of a dependent
type in an expression too.

The four forms refused above are refused beside a form of this table too:
`NotModelled` where the signature has no scoped name. So is a literal in an
argument pack whose type is still dependent (`S<T, 3>` of
`template <class T, T... V> struct S`).

**Pairing (g++).** `Ok(name)` says that g++ gives `name` to that entity,
not that some entity of the unit has it. The test for it pairs each row
with the symbol g++ defines at the line of the row's subject; that the
names of a unit and of its object are equal as sets proves nothing (WP-6824).
A guard or a TLS function has no line: its name must be the one that follows
from the symbol of the variable at the line (`_ZGV1vIiE` from `_Z1vIiE`,
`_ZGV1v` from `v`). An implicit member of a closure type must be a member of
the kind the row speaks of, in the closure type whose call operator is
paired, and be defined at that line unless g++ makes no such member. Three
rules leave out what is not proved, each by region:

- *Holders of closure types.* What holds a lambda-expression is a function
  body with its mem-initializers, the initializer of a variable, or a
  default member initializer. A closure type has a name only when its holder
  is settled. A walk from the holder follows a written list of statements and
  expressions (`unit_symbols/holders.rs`), each of which a generated program
  proves. It enters no type, template argument, default argument, signature,
  requires-expression or `case` label, and not a `new` of an array with both
  a size and an initializer. A closure type that no walk from its own holder
  reaches is a *stray*, for g++ may count it among those of a holder near it:
  `[](int q = [] { return 1; }()) { return q; }() + [] { return 2; }()` in
  the initializer of `v` gives `_ZNK1vMUlvE_clEv` to the default argument and
  `_ZNK1vMUlvE0_clEv` to the last. The chain of a stray is what it belongs
  to and what it is declared in, both, at every step up to the translation
  unit. A stray unsettles each function on its chain, and each variable and
  data member declared directly in a scope on it, the global scope included.
  When the chain ends anywhere else, no holder of the unit is settled. An
  instantiation is settled only when what it is instantiated from is. Nor is
  a holder settled that has a lambda-expression with an explicit object
  parameter, for any version: g++ 14 counts `[](this S)` with `[]`, and
  `[](this auto)` apart from the generic lambdas of its signature, g++ 16
  counts both by the whole signature.
- *Guards and TLS functions.* They are named for a variable defined here
  whose whole initializer, default arguments and default member initializers
  it uses included, is made of listed forms
  (`unit_symbols/gnu_initializers.rs`), and which g++ can not initialize
  statically: the variable has a destructor that runs, or its value is that of
  another variable that is not `const`, or its initializer is a
  `new`-expression, or the evaluation is sure to call a function that is not
  `constexpr`, `[[gnu::const]]`, `[[gnu::pure]]` or of C language linkage.
  g++ folds more than clang (`x * 0`, `x == x`, `x ? 3 : 3`, `sin(1.0)`), and
  then has no guard. A variable that extends the lifetime of a temporary is
  never in the list: g++ writes its guard `_ZGV1w_`, with or without
  `_ZGV1w` beside it. All of these are `NotModelled`.
- *Variable templates* (`unit_symbols/gnu_templates.rs`). A specialization
  of a variable template that is `const`, or whose partial or explicit
  specialization is, has no name for its guard and its TLS initialization
  function, for any version: g++ 13 and 14 make it internal and define
  neither, g++ 16 defines both. The argument of a template that is not
  `const` (`v<const int>`) does not matter. A specialization instantiated
  from a template, or a partial specialization, whose first declaration is
  `extern` has no name at all, nor has a closure type it holds: no g++
  defines it. These are `NotModelled`; the closure types answer as those of
  any holder that is not settled.

These keep a Reason: a constrained template for g++ 14 and later
(`NotModelled`: they write some constraints otherwise than clang); a
closure type in a default argument, in the initializer of a static data
member (g++ 13 and 14 count it in the class, 16 does not), in a type or a
signature, or beside one of these or a requires-expression in the same
function; the closure types of a function whose signatures name a closure
type, and those beside a `static` lambda before g++ 16; a closure type in the
initializer of a variable with an ABI tag (`NotModelled`); an explicit specialization of a `static` template of a namespace;
and a `static` or constant variable of an unnamed namespace.

The names are g++'s own. g++ also emits aliases with the names of older
versions (`-fabi-compat-version`); no row answers them.

The symbol of a variable or function with C language linkage or an asm
label is the name written. The symbols derived from a variable are not: g++
derives the guard and the TLS functions from the mangled name, namespaces
included (`_ZGVN1n1vE`, `_ZTWN1n1tE` for `extern "C"` variables of
namespace `n`), where clang and kiln write the plain name (`_ZGV1v`,
`_ZTW1t`). They are given for a variable with C language linkage at global
scope, where the two are equal, and are `KnownDivergence` in a namespace or
function and for an asm label. `KnownDivergence` for g++ alone:

- the guard and the TLS functions of a variable with C language linkage
  that is not declared at global scope;
- a closure type clang names `$_N`, or one of a structor or of a default
  member initializer of a class template, in one of the places that keep a
  Reason above;
- a signature that names a member of a dependent type in an expression
  beside a form that is not listed above, or in a form refused above,
  unless the name stands only in places that are not looked into;
- an explicit specialization of a `static` template of a namespace;
- a template parameter object of a class with a bit-field, whose value g++
  writes with a type of its width (`_ZTAXtl2BfLa1EEE` in g++,
  `_ZTAXtl2BfLi1EEE` in clang, for `struct Bf { int a : 3; }`);
- the thunks of a function with a covariant result whose class has that of
  an overridden function's result as a base more than once: in
  `struct D : L, R { D* c() override; }`, with `A* c()` in a base `A` of
  both, clang and kiln adjust the result to the first `A`
  (`_ZThn16_N1D1cEv`), g++ to that of `R` (`_ZTchn16_h16_N1D1cEv`). The
  function has one row with `slot: None`.
- the implicit default constructor of a class that inherits constructors and
  declares another one, for g++ 13, which uses the inherited constructor
  (`_ZN1DCI11BEv` for `struct D : B { using B::B; D(D&&) = default; };`,
  `_ZN1DC1Ev` in clang and later versions of g++).

Tests: `crates/kiln_codegen/tests/unit_symbols.rs` compares both ways
with the symbols `nm` lists for clang 19 and 22 and g++ 13, 14 and 16,
and with the module kiln makes, and asks for a row for every symbol its
objects define. For g++ its module `unit_symbols_pairing` pairs each row by
line, for generated programs (each holder of closure types with a second
lambda-expression in each position, some converted to a pointer to function;
each kind of variable with each initializer) and for written ones with their
answers beside them.
`KILN_REQUIRE_GNU="13 14 16"` makes a missing g++ a failure.
`emission_query.rs` asks for the symbols of every unit of the corpus and
compares them with the module.

## Translation-unit linkage names

For a verification parse, call `kiln_driver::linkage_names(fe, rename)`
inside the existing `run_front_end` callback (WP-5335). Set
`FrontEndOptions::static_init_facts` on both images to include the
initialization and destruction decisions used by object generation
(§25 of `spec/ast.md`). The query reads the finished AST. It performs no
lookup, instantiation, additional parse or object generation. A client
that makes no request constructs no linkage record.

The returned `TuLinkage` owns its evidence. Its entities follow the
first declaration in arena order. Each group carries the comparison
key, declaration family, diagnostic qualified name, language linkage,
external or module linkage, inline/ODR flag, source sites, provider and
module information. Physical locations pair a file spelling with a
zero-based byte offset, following macro expansion to the caller. Nested
symbol rows inherit the group's metadata, with their own ABI variant,
spelling and emission state. Internal declarations have no independent
group. Declarations without linkage normally belong to their enclosing
ABI group, with the template-default exception below. The ABI can give
an enclosing inline or instantiated entity externally visible names.
Collect those names using
the object generator's visibility rules and the semantic owner chain.
This includes closure call operators in inline variable initializers,
local class members, structors, virtual tables, RTTI, static locals and
guards. A nested entry has its own emission decision. A failure anywhere
in the chain invalidates the whole group. Template patterns contribute
through their named or instantiated specializations.

A shared lifetime-extended temporary (`_ZGR`) belongs to the extending
variable, or to its enclosing function for a local static. Exclude the
TU-private copy created for an ordinary non-inline reference. A template
parameter object (`_ZTA`) can be shared by value across specializations.
Each using specialization lists the on-use object once, including when
a pack contains the same value more than once.

A named module interface or partition has one `ModuleUnit` group for
its `_ZGIW` initializer. These groups follow the declaration groups,
first the current unit if applicable, then its direct named imports in
object generation order. Imported initializers are declarations supplied
by their units, including when the object generator can omit a call
because the imported unit has no work to run. The AST has no declaration
for the initializer. Its `decl` is the translation unit and its opaque
key extends the terminal TU identity with the module and partition name.
The key is the same in the provider and every importer. A member's module
attachment follows its enclosing type and a specialization's follows its
template, even when the declaration was built in an importer.

For a namespace split, call `linkage_names_after_move(fe, &movement)`
on the original image with the verification session's `DeclIdentityMove`.
Store that record with the original shard. Call `linkage_names(fe, None)`
on the edited image in the existing overlay callback. For a whole
namespace rename use the same `NamespaceRename` as `decl_identity_key`.
Projection changes only the identity keys (`LinkageEntity::key` and
`LinkageSymbol::member_key`). In particular, a declaration that stays
in place can acquire a different symbol when a parameter's type moves.
Compare groups by the opaque key, then compare `(member_key, variant)`
and spelling within each group. `LinkageSymbol::member_key` (`Option<Box<[u8]>>`,
WP-5388) is `None` for the enclosing entity's own direct symbols and
`Some(...)` for nested declarations (local classes, local-class members,
closures, unnamed aggregates) and distinct auxiliary members (thunks,
static locals, reference temporaries, construction vtables, pointer RTTI
descriptors, template parameter objects). Each `member_key` encodes
structural path, declaration-order discriminators, and move-normalized
referenced declaration keys rather than raw namespace spellings or
mangled names, so distinct members (such as overloaded local-class
constructors sharing `C1`/`C2`) never collide and pre- and post-move
records produce identical `(entity.key, member_key, variant)` keys.
Identical adjustment-thunk entries for the same `(method, this, return)`
adjustment (such as duplicate virtual-base destructor thunks produced
across vtable layout paths) are deduplicated before emission while
distinct adjustments and destructor variants remain separate, so every
`Ok` entity group guarantees unique `(member_key, variant)` pairs across
all rows. If a
nonempty nested or auxiliary member cannot be given a move-normalized
`member_key`, the group fails closed with `Err(LinkageUnknown::Identity)`
(retaining its potential names in the reverse index). A `DeclId` is local
to one parse. The file offset, diagnostic name and position in the vector
are not cross-image keys.

The symbol set is either complete or `Err(LinkageUnknown)`. Unsupported
attribute or mangling evidence, unavailable layout and undecided
initialization invalidate the entire group. A primary `NoSymbol`
contributes no primary name. Independent descriptor obligations, nested
names and template parameter objects still belong to its group. An empty
group needs no comparison key. Every nonempty group requires one.
Preserve unknown results when replaying a shard.
Treating an unknown set as empty can mask a missing provider.

Names come from `kiln_abi::mangle` with the command's compatibility
level, module ownership, language linkage, assembler labels and ABI tags.
Constructors use C1 and C2 where applicable. This ABI emits no allocating
C3 entry point. Destructors use D1 and D2 and a virtual destructor also
has D0. The vtable session supplies adjustment thunks, VTT and construction
tables. Class groups record key-function ownership and type descriptors,
including descriptor demands from exceptions and typeid expressions.
A pointer demand also includes each intermediate pointer descriptor and
type name, retaining pointee qualifiers. An enumeration with a descriptor
demand gets its own group. Composite signatures and pointer-to-member
descriptors that cannot be attributed to a single entity mark affected
groups unknown. Guards, static locals and thread-local objects use the
same mangling routines as object generation.

`Emission` has the meanings above. A body visible in the AST need not
provide a definition. In particular, an extern template, a GNU inline
body and a definition owned by an imported module can require another
object. `provider_unit` identifies the supplying main file or imported
unit when known. `OnUse` is conditional, including the entry points of
unused implicit members. The shared variable rules in `Emit` cover
discardability, instantiation kind and initializer side effects.
Side effects or `used` retain an implicitly instantiated variable only
where object generation gets its definition: a use instantiated it
([temp.inst]/3), or the walk of the translation unit finds it
(`Emit::walk_reaches_var`; WP-5909). The walk follows member lists. They
hold a variable template's instance and a static data member defined
outside its class, but no implicit specialization of a class template.
Imported non-discardable storage belongs to the defining module. A
discardable inline variable, static data member or implicit instantiation
can supply storage in the importer. The importer records its own
emission, guard and shared reference temporary as it would for a local
definition. Its `provider_unit` then identifies the current TU while
`module` still identifies the attachment. For a static member variable
template instantiated from an out-of-class definition, the record uses
the concrete specialization for emission and static initialization.
The definition and provider locations point to the selected written
pattern ([temp.inst]/7, spec/ast.md §29.1). Unavailable initializer
evidence invalidates the group.

TLS entry points are distinct from their storage. An initializer with
side effects can retain a discardable variable and guard even in a TU
that never calls its wrapper. In that TU neither the wrapper (`_ZTW`)
nor its initialization alias (`_ZTH`) is mandatory.

| Storage | Wrapper | Dynamic initialization entry |
| --- | --- | --- |
| Non-discardable definition | Always, `weak_odr` | Always, with the storage's linkage |
| Discardable definition | On use, `weak_odr` | On use, with the storage's `linkonce_odr` linkage |
| Supplied elsewhere, including an extern instantiation | On use, `linkonce_odr` | Supplied elsewhere, referenced weakly |

A non-discardable provider exports the wrapper even for a constant
initializer. A declaration with `constinit` still needs a wrapper if
destruction requires registration. A use while a template initializer
is pending can request a wrapper even if the initializer later folds,
in which case no initialization alias is needed. When weak or
`selectany` storage could acquire an alias through a different ordered
TLS initializer, report unknown for the group. For an implicit instantiation
the on-use initialization entry carries `OnUse::ImplicitInstantiation`.
An explicit instantiation definition supplies a `weak_odr` alias.
These distinctions follow object generation's decision to create each
alias while emitting the wrapper body.

### Source providers (WP-5359)

The group’s `provider`, `provider_unit`, `provider_kind` and
`defined_here` describe its primary entity. Read those fields on **each
symbol** to check the source of that entry point. The source is the
physical expansion location of the supplying declaration. An implicit
member uses its synthesized declaration location, including an anonymous
member’s own class site or a lambda’s source. A non-dynamic enclosing
class can therefore have no primary provider while its grouped children
each have one. A module initializer has a supplying unit and no
declaration location.

* `ProviderKind::Definition` identifies a specific provider, including
  an explicit instantiation definition even when its symbol is weak.
* `ProviderKind::Pattern` identifies reusable source. An eligible TU
  can supply the symbol by instantiating the pattern or emitting an
  inline definition ([basic.def.odr], [dcl.inline]). The recorded unit
  identifies that instance. Other eligible TUs can emit the same name.
* No provider kind means this query found no provider. A declaration,
  an extern template or a suppressed definition cannot establish one.

Instantiating a class need not instantiate its members ([temp.inst]/3).
An uninstantiated implicit member function with a usable body names
the body on its selected pattern’s redeclaration chain. It retains
`OnUse(ImplicitInstantiation)`. A passive static data member can likewise
name an out-of-class pattern while its concrete storage remains
`Elsewhere(NoDefinition)`. Both have `defined_here = false` and no
concrete definition. The pattern is never substituted for an explicit
specialization or an explicit instantiation declaration
([temp.expl.spec]/14, [temp.explicit]). A concrete implicit instantiation
can have both a pattern provider and `defined_here = true`. This flag
describes a concrete definition available in the TU. Both the primary
entity and each ABI entry have `defined_here = false` for their own
`Elsewhere` or `NoSymbol(Deleted)` emission, even if `definition` identifies
a visible suppressed body or a deleted definition. Conditional emission still depends
on use, including for special members.

For a special member declared implicitly or explicitly defaulted on
its first declaration, the record follows the corresponding operation
through bases and non-static data members, including array elements
([dcl.fct.def.default], [class.copy.ctor], [class.copy.assign], [class.dtor]).
A named field or a base can itself contain an anonymous struct or union.
Uncertainty propagates through these subobjects to the containing
operation. The record caches each class and operation separately.
A cyclic dependency cannot establish a provider.

Within an anonymous struct or union ([class.union.anon]), a non-trivial,
user-provided or deleted subobject operation makes the provider uncertain.
The check accounts for a copy selected in the absence of a move, const
or reference fields that can delete the operation, and volatile class
fields whose overload selection cannot be proved. A wrapper's triviality
alone cannot establish this proof. Trivial anonymous members retain their
own locations. A named sibling's non-triviality alone does not trigger
the rule. User-provided operations and explicit deletions on the owner
retain their own emission and provider rules.

A defaulted comparison uses the same walk whether defaulted in class
or out of line, including implicit equality, friends and instantiated
members. The compared operand identifies the class even when a friend
has an earlier namespace declaration. The walk uses a
separate cache entry for each comparison operator ([class.compare.default],
[class.compare.secondary]). Any reachable anonymous struct or union makes
its provider uncertain, even if all fields are scalar. A direct variant
member that already causes deletion retains `NoSymbol(Deleted)`. A named
subobject with no anonymous descendants does not trigger this rule.

An uncertain operation has `Emission::Unknown(AnonymousSubobject)`,
`defined_here = false`, and no provider, unit or provider kind. Its symbol
set has `Err(LinkageUnknown::Emission(AnonymousSubobject))`. An anonymous
child has no separate key, so an uncertain child makes the containing
symbol set uncertain, including the child's Itanium `Ut_` entries. The
primary class's emission still describes its own vtable group. Under attributed linkage queries (`attributed_linkage_names` and
`attributed_linkage_names_after_move`), these rows retain this uncertain
emission and symbol-set contract while supplying conservative potential
ABI spellings in `original_names` whenever the entire group mangles
cleanly and certified dependency bounds when every row in the group also
carries a complete, resolved `NameTrace` (see "Bounds for incomplete rows
(WP-5356, WP-5382)").
These answers withhold evidence where anonymous member deletion or move
selection can differ between implementations and compatibility levels.
They do not change overload resolution, diagnostics, ABI lowering or
object emission.

### Template specializations (WP-5342) and local-class members (WP-5388)

The record refines the general emission query after end-of-unit
instantiations. By `[class.local]/2`, a member function of a local class
(including a class nested inside a local class, but not a namespace-scope
`friend` declaration) cannot be defined outside its class definition. A
bodiless local-class member function whose raw emission is
`Elsewhere(NoDefinition)` therefore has no definition in any translation
unit: if it is never odr-used, not virtual (referenced by the class's
vtable), and not retained (`[[gnu::used]]` / constructor / destructor),
it produces `NoSymbol(DeclarationOnly)` and contributes no symbol; if it
is odr-used, virtual, or retained, it produces `Unknown(Invalid)` (failing
the enclosing group with `Err(LinkageUnknown::Emission(Unknown::Invalid))`)
rather than claiming `Elsewhere(NoDefinition)`. Deleted, implicitly
declared, and explicitly defaulted local-class members retain their
normal `NoSymbol(Deleted)` and `OnUse(NotUserProvided)` rules, and
undefined members of non-local classes remain `Elsewhere(NoDefinition)`.

A direct implicit function specialization with no
definition, odr-use, virtual obligation, retention or module ownership
may be a deduction candidate or exist only for an unevaluated operand.
For `OnUse(ImplicitInstantiation)` and `Elsewhere(NoDefinition)` this
case yields `NoSymbol(DeclarationOnly)`. An invalid candidate yields
`NoSymbol(FailedSubstitution)` only when each declaration is invalid
and records a trapped function-signature or explicit-specifier
substitution failure. An inherited deleted or defaulted marker does not
define a specialization that failed to form. An invalid flag alone proves
neither outcome.

A failed deduction and a subsequent successful deduction can have
separate first declarations in the arena. For a given specialization
key, keep the formed group's declaration, emission, provider, symbol
set and attribution in declaration order. Omit its proven-empty failed
attempts. If every attempt failed, keep one empty group at the first
attempt. An absent key cannot establish equality. Never discard an
unknown symbol set or independent nested names as a failed attempt.
The reverse index uses the resulting group positions.

For an expression-dependent signature with a known identity (WP-5357),
a constrained member can have a candidate linkage name even if no call
satisfies its constraints. Recording that name under
`OnUse(ImplicitInstantiation)` does not imply emission. An unsatisfied
constraint alone does not prove a failed substitution.

Explicit instantiation requests, definitions and variable templates
keep their usual provider, initialization and retention rules.

A specialization taking a numbered closure from a function's default
argument has its own group when externally visible (WP-5353,
spec/ast.md §29.4). This includes member functions, in-class friend
definitions and lambda call operators. The local name includes the
enclosing function and the default-argument discriminator. A reverse
query on the function or its enclosing class therefore includes the
specialization. An unavailable identity, including an unsupported
constraint expression, keeps the group explicitly undetermined.

A closure in a default template argument can have externally visible
members even when the template is an alias or its class emits no
symbols. A template parameter has no ABI group. This also applies to
a parameter of a template template parameter. Use the instantiated
closure's semantic context, which can be a namespace, a class
specialization or the function that instantiated an alias. A member
visible outside the object file gets its own group with that context's
external or module linkage ([basic.link], [temp.param]).

When following a closure's written owners yields no attributable group,
each externally visible member still needs a record. This includes an
instantiated lambda in the defining type of an alias template, even
without a default argument. A dependent pattern omitted from the record
cannot stand in for an emitted member. Give the member an explicit
`Identity` unknown so a reverse query cannot report a complete result
that silently omits it. This also applies when the template parameter
prevents identity encoding.

The code generator's visibility test excludes internal members. For
closure members recorded separately, an implicit member emitted only on
use contributes no group if every redeclaration lacks both a use and a
body. Apply that rule to each nested closure, including one in a call
operator's default argument. A direct call needs no conversion or static
invoker. A function-pointer conversion can require both helpers along
with the call operator ([expr.prim.lambda.closure]).

### Namespace identities (WP-5356)

Under [basic.link]/6, a block-scope function declaration or extern
variable can designate a namespace entity. Its canonical declaration
chain supplies the same verification identity and ABI name regardless
of declaration order. A hidden declaration still has block visibility.
For C++ linkage, the first namespace on the semantic context chain
determines the name, as in the mangler. The anchor is the outermost
declaration on that chain outside function bodies and lambdas. It is
a function or, for a closure at namespace or class scope, the owner
of the lambda-expression. The latter can be a variable, field, alias,
concept, enumeration or class, the function for its signature, or the
function of a parameter for a default argument.

A block declaration moves exactly when its anchor moves under the
ordinary placement rule (§18.12.9 of spec/ast.md). A specialization
inside a lambda or function body cannot override that decision. A
block declaration inside a retained specialization stays even if its
namespace moves. The reverse index and dependency bounds include the
selectable hosts of every block redeclaration, even if a namespace
declaration came first. These hosts are the namespace-level unit,
specializations and partial specializations on the anchor's placement
chain, and a friend together with its defining class.

Both walks must reach the mangler's namespace within one depth budget.
After looking through linkage and export declarations, each context
must be a function, class, closure or namespace. A nested closure's
owner must lie within the enclosing function or closure. At namespace
or class scope the owner must have a listed kind. Otherwise projection
fails with `Unkeyable`, attribution reports `Identity` and the bound is
uncertified. This includes a lambda in a default template argument,
a namespace-scope static assertion, a closure of an alias template
whose use and owner disagree, and chains past the depth limit. A block
declaration targeting a namespace outside the moved prefix cannot
affect the plan and does not prevent projection. A host edge has no written
signature occurrence (`Incomplete(NotWritten)`).

For C language linkage ([dcl.link]), the target namespace has no effect
on the symbol spelling. Omit the host edge from both attribution and
the bound. In both linkage modes, reject selections that split the
chain before projection (§18.12.9 of spec/ast.md). A split could separate
a C++ host from the declaration that supplies its C linkage.

### Iterative declaration identity encoding and builtin templates (WP-5387)

Cross-parse declaration identity keys (`decl_identity_key`,
`DeclIdentityMove::declaration_key`, and overload-signature projection)
use an explicit heap work stack with active-path cycle detection,
byte-exact subtree span memoization for context-independent
declarations and types, and fail-closed budgets of 32 KiB output bytes,
16,384 work steps, and 2,048 queued work items (with immediate exit on
output-byte overflow) rather than a fixed 48-level nesting depth
cutoff, keeping the encoded key byte representation unchanged below
those budgets. Deeply nested linear template instantiations (such as
30-, 60-, or 200-level wrapper nests) therefore produce certified
identities and exact attribution bounds rather than failing closed with
`LinkageUnknown::Identity` and `DependencyBound::Uncertified`, while
exponential-shape type or expression DAGs and cyclic declaration, type,
argument list, qualifier, expression, or constant-value graphs fail
closed with `None` in bounded linear work.

Builtin templates declared at translation-unit scope
(`__make_integer_seq`, `__type_pack_element`, `__builtin_common_type`)
are admitted into cross-parse identity keys only while encoding the
uninstantiated primary pattern of an instantiated member declaration
whose own substituted signature (the signature emitted by the ABI
mangler) is verified free of `DeclKind::BuiltinTemplate`. This allows
instantiated member function templates whose enclosing-class return or
parameter aliases expanded through `std::index_sequence_for<Args...>`
(such as `zippy::begin_impl` and `zippy::end_impl`) to certify their
identities and dependency bounds while keeping standalone builtin
templates, dependent `__integer_pack(...)` expressions, and function
templates whose emitted mangled signatures still reference a builtin
template (such as `std::index_sequence_for<Rs...>` or
`__type_pack_element<0, Ts...>`) refused (`LinkageUnknown::Identity`,
`DependencyBound::Uncertified`) alongside genuinely unkeyable entities
(local classes, internal linkage, unnamed non-linkage records) and
unresolved traces. BMI instantiation keys (`entity_key`, `decl_key`,
`value_bytes`, `subst_key`) retain their fixed BMI format limits.

A known compatibility difference concerns a block declaration inside
a lambda in an `extern "C++"` region nested in `extern "C"`. Kiln follows
the innermost language linkage ([dcl.link]/4) at both levels. Clang 22
agrees. Clang 19 can instead emit the unqualified C name, losing the
namespace distinction.

The identity of a retained function includes its parameter types, so
a selective move of a parameter type can change the projected key and
the spelling observed in the edited translation unit.

The namespace const rule in [basic.link]/3 excludes variable templates.
Consult the primary template's linkage before encoding its pattern and
canonical specialization arguments. A static template or one in an
unnamed namespace keeps its internal linkage. In C++20 both
`template<class T> constexpr int n = 1;` and the explicitly inline
form give an implicit instantiation on use. A constant-expression check
alone does not require storage. Taking the address of `n<int>` emits
a weak definition named `_Z1nIiE` at both compatibility levels.

An internal-linkage non-volatile `const` variable at named namespace or global
scope (`constexpr`, `const`, `static constexpr`, `static const`, or
`[[clang::internal_linkage]] constexpr`/`const`, [basic.link]/3.1,
[basic.link]/3.2, [basic.def.odr]) is also admitted into cross-parse
declaration identities (WP-5404) with a distinct linkage tag from external
variables (`inline`/`extern`), allowing external constrained templates and
dependent signatures referencing it (such as `template <class T> requires
(legacy::limit > 5) int take(T)`) to certify their identities, symbol sets,
and dependency attribution across moves. Builtin type traits (`TypeTraitExpr`)
in dependent signatures and `requires`-clauses are likewise encoded by trait
opcode and canonical argument types. Unnamed-namespace declarations,
non-`const` or `volatile` internal variables (`static int`,
`[[clang::internal_linkage]] int`, `static const volatile int`), internal
functions/types/variable templates, pointer/reflection NTTPs to internal
variables (including pointer-NTTP template-ids inside constraints such as
`Box<T, &legacy::limit>::v() > 0`), and the unencoded expression kinds listed
in `spec/ast.md` (including `CXXTypeidExpr`, `OffsetOfExpr` surfacing as
`LinkageUnknown::Mangling`, `LambdaExpr`, `CXXThrowExpr`,
`ArrayTypeTraitExpr`, `ExpressionTraitExpr`, `BuiltinBitCastExpr`,
`SourceLocExpr`, `PackIndexingExpr`, coroutine/reflection/GNU-extension
expressions) remain refused (`LinkageUnknown::Identity` or
`LinkageUnknown::Mangling`, `DependencyBound::Uncertified`).

For selective moves (WP-5390), `DeclIdentityMove::specializations_without_template`
is an input-order-independent query that walks every selected specialization
in `DeclId` order and reports every one whose placement owner stays behind
together with that staying owner as canonical `(specialization, owner)`
pairs, while preserving `DeclIdentityMoveError::SpecializationWithoutTemplate(DeclId)`
unchanged for existing callers. Its per-specialization owners and selection
validation errors (`InvalidNamespacePath`, `InvalidSelection`,
`InvalidRetainedSpecialization`, `ConflictingSelection`) match
`DeclIdentityMove::new` one-to-one. However, if any selected specialization's
placement walk exhausts the depth budget, `specializations_without_template`
returns `Err(DeclIdentityMoveError::Unkeyable(..))` (discarding any pairs
found), even when `DeclIdentityMove::new` would first report
`SpecializationWithoutTemplate` for an earlier failing specialization in
input order.

### Symbol dependencies (WP-5336)

For planning, retain `FrontEndOptions::written_refs` before parsing the
original image and call `attributed_linkage_names(fe, None)` in the same
callback. Use `static_init_facts` as for the verification record. Each
symbol gets its own attribution, independent of its emission state.
`attributed_linkage_names_after_move` projects the verification identities
just as `linkage_names_after_move` does. In both APIs, the keys inside
`LinkageDependency` are always `decl_identity_key(ast, sm, d, None)` on
the input AST. The plan can therefore use its original keys even for a
split move.

The Itanium mangler records declarations as it encodes the name. This
includes scope prefixes, the selected declaration, encoded parameter
and return types, template names and arguments, and the types searched
for derived ABI tags. An ordinary function result or a variable type
can acquire a tag when a declaration moves into a tagged namespace.
The attributed walk keeps these type visits even when the original TU
has no tags or the original variable has a plain global name. A key
reached only by such a visit has `LinkageDependency::tag_conditional`
set. The reverse query includes these keys. A direct visit to the same
key takes precedence and supplies the spelling sites. A trial for
attribution alone leaves ordinary mangling state unchanged.
Substitutions share a table within one symbol. A back-reference uses the
original candidate, whose constituent names have already been visited.
The standard short forms also record their implicit namespace and fixed
template arguments. A guard, thunk, TLS auxiliary or class descriptor
uses the visits of its own encoding. A fixed assembler label has no
declaration-derived spelling.

In the template head and signature of a bound function specialization,
a literal member identifier after a type qualifier (for example,
`Traits<T>::type` or `Traits<T>::value`) is part of the primary pattern.
The walker attributes the specialization, primary and encoded argument
and qualifier declarations. A dependent template-id may retain one
ordinary lookup candidate. The walker visits that template only if
the name agrees and argument-dependent lookup is disabled. It still
requires each key. An unresolved overload, an open lookup or an
unsupported qualifier remains undetermined. A numbered
closure contributes its own identity and the declarations in its encoded
signature.

In a concrete method or constructor instantiated directly from a class
template (WP-5357), the singleton lookup rule also covers a variable
template with explicit arguments. The declaring class pattern must match
both the primary and the specialization's selected origin. Walk the class,
primary, member pattern and the unique variable template. This rule does
not turn an unresolved function overload into a direct dependency.

For a zero-argument dot call in a bound function specialization, an
ordinary parameter of the function pattern can identify the concrete
object class. Match the parameter by declaration and slot, reject packs,
and require a unique direct method of the same name in the class and in
its selected primary pattern. Visit the class and primary, the method
pattern and the concrete method. A parameter introduced by a nested
requires-expression does not map to a function argument. Inherited,
overloaded, qualified and indirect access cannot use this rule. Any
remaining unresolved visit still prevents a dependency certificate.

A dependency groups the physical spelling starts of references to that
key within the contributing declaration, across its redeclarations and
the originating pattern where available. The walk distinguishes name
prefixes, template arguments, parameters, encoded results and tag trials.
Only spellings in a matching position contribute. For example, the
return type of a static member does not supply a class prefix site.
The parser's argument-list spans attach references in a declarator-id
to the specialization's template arguments. An argument of its class
qualifier belongs to the prefix. An ordinary conversion-type-id contributes to
the operator name. The operand of an explicit-specifier does not.
For a conversion template the concrete type can instead supply a
deduced template argument. A written parameter or result of an
explicit specialization can spell a substituted argument. A parameter
excludes its default argument. An explicit instantiation supplies
written and deduced template argument sites in its own signature
even when it inherits an earlier definition. When a specialization
encodes a dependent result such as `T::type`, its concrete return type
can enter only through the tag trial. Its site is the written return
type of the directive. A repeated spelling can
have several sites even when the ABI compresses later mentions into
substitutions.

`LinkageDependency::occurrences` holds only matching physical spellings.
The implementation never substitutes a referenced type's declaration
for a missing use. `sites` is `DependencySites::Exact` when every retained
visit has matching evidence. Otherwise it is `Incomplete(cause)`, and
the list can still contain independently proven sites. The first unmatched visit determines the
cause. A candidate for that target and signature position can share
a macro expansion point with a body, a default argument or an
initializer. When this prevents identifying its spelling, the cause is
`MacroExpansion`. The declaration's macro origin alone does not imply
that a spelling was lost. For a written explicit specialization or
explicit instantiation, an unmatched template argument supplied by
a conversion-type-id gives `ConversionTemplate`. An unmatched result
in such a signature gives `SpecializationResult`. Other missing
spellings, including implicit prefixes and unwritten arguments or
results of implicit instantiations, give `NotWritten`.
These locations are diagnostic.
The mangler determines dependency keys. Incomplete sites leave the
key, tag condition and reverse lookup unchanged.

`TuLinkage::symbols_depending_on(keys)` looks up a union of original
keys in the inverted index built with the record. The result contains
each matching (entity index, symbol index) once in record order.
`DependencyMatches::Complete` certifies the full result.
`DependencyMatches::Partial` supplies that same union over known rows
and references to the remaining undetermined rows. An unavailable
group occupies one row with its entity index and cause. Failure of
one spelling within a known group occupies a row with both indices.
Neither failure removes a match elsewhere. Plain `linkage_names`
leaves attribution at `NotRequested`.

#### Bounds for incomplete rows (WP-5356, WP-5382)

`TuLinkage::undetermined()` returns the full inventory before filtering.
Each row has `original_names` for the actual parsed ABI spelling or
complete group when known. A failed comparison key does not discard
a complete mangling. On an `Emission::Unknown(AnonymousSubobject)` entity
or group, `original_names` records the group's **potential ABI
spellings**—a conservative superset of what codegen emits (deleted
defaulted operations emit no symbol)—whenever the entire group mangles
cleanly. Certified dependency bounds additionally require every row in
the group to carry a complete, resolved `NameTrace`; an unresolved trace
or unattributed query preserves `original_names` while leaving both
bounds `Uncertified`. Any mangling failure, unsupported descriptor,
layout error, or other `Emission::Unknown` error in the group withholds
all evidence (`Uncertified` bounds and `original_names = None`, never a
partial group). A failed or partial mangling gives no name set.
`projected_names` holds verified target spellings when available. On
a normalized pre-edit parse the target spellings require a separate
post-edit parse. Projecting a key does not synthesize a changed name.

Each bound is explicitly `Certified(keys)` or `Uncertified`. Certification
requires a complete resolved mangler walk, including the signature,
template arguments, nested components and implicit ABI-tag trials.
In the bound signature or constraint of a concrete function template
specialization or a non-template member of a primary class template
instantiation, a dependent member identifier after a resolved type
qualifier (`Nns::Type`) encodes literally from the primary signature
after recording the qualifier's declarations and the concrete class,
primary template, and member pattern; any unresolved qualifier,
partial-specialization member, or unqualified lookup still marks the
trace unresolved.
Take the union over the group for an unavailable entity, add its owner,
and close transitively over enclosing declarations and namespaces,
primary templates, selecting partial specializations and their owners.
An unnamed non-closure, non-typedef anonymous subobject record inside a
named (or linkage-typedef-named) class—and any declaration or closure
nested inside it—has no standalone `decl_identity_key`, cannot be
selected independently in a `DeclIdentityMove`, and inherits its
placement wholly from that enclosing class; it does not block
certification provided that enclosing class is in the closed owner set
and itself encodes a key. Any other unresolved visit, missing trace,
unsupported parent or unavailable key in that image prevents a
certificate. A subset of the visited keys is never a certificate.

`original_keys` uses unnormalized declaration identities of the parsed
image. `projected_keys` uses that record's requested projection. Each
bound is evaluated separately. With no projection both use the parsed
image. In particular, compare pre-edit mover keys with `original_keys`
on the projected pre-edit parse and actual post-edit mover keys with
`original_keys` on the unprojected post-edit parse. The latter record's
two key spaces and two name sets coincide.

`symbols_depending_on` accepts original-image keys. It excludes an
undetermined row only when the original bound is certified and disjoint.
An intersection means possible dependence. An uncertified row always
remains in the partial result, including for an empty query.

## Definition hash (`odr_def`)
`kiln_abi::odr_def` (WP-1582, package K-3b) is the serializer of a
function definition for the link-time ODR checks: record kind 2 of
`.mason.meta` (spec/codegen.md "Link-time metadata"; mortar `spec/odr.md`
O-10..O-13). This section is its contract: a later kiln reproduces these
bytes, or changes `ODR_DEF_SCHEME`. Codegen's kind 2 rows call it
(WP-1583, K-3c; spec/codegen.md §5.5 "Kind 2").

**Scheme.** `ODR_DEF_SCHEME = "kiln-odr-3"`, separate from the layout
serialization's scheme. Bump rule (O-11): every change to what is
serialized or how changes the constant; the golden test
`crates/kiln_codegen/tests/mason_def_hash.golden` pins the bytes and says
so when it fails. History: `d0` (K-3a) the class and declared type only,
every row `PARTIAL`; `d1` (K-3b) the serializer core: declarators,
statements, names, literals, operators, calls, casts; `d2` (K-3c) the
init area (below), ctor-initializers, synthesized members, a
destructor's deallocation function, variable definitions, and
`visibility` taken off the attribute list; `d3` (K-3d) closures and the
rows of closure members, local classes and enumerations, the GNU,
vector, atomic and coroutine forms, `asm`, constraints (below); `d4`
(K-3e) function template specializations by entity (the signature
area), the listed attributes, the declaration's default arguments,
`USES_INTERNAL`, and names without abi tags (below); `d5` (WP-1608,
WP-1626) a deferred `noexcept` from its pattern, dependent
requires-expressions and parenthesized lists, a definition's own
dependent `noexcept` and trailing requires-clause by structure, the
narrower overload test of the short form, and `target_clones`' clone
list; and (WP-1636..1638, mortar's probe of 11-17) an empty attribute
area that no longer depends on the rest of the unit, the `noreturn`
type bit left to the attribute record, and no `USES_INTERNAL` for an
externally visible closure under a function type. `kiln-odr-1`
(WP-1586, K-3f): `d5`'s serialization frozen and renamed, not one byte
changed (the golden digests are those of `d5`). `kiln-odr-2` (WP-2360,
WP-2361; a tooling client's audit of 11-22): a local class's tag,
`#pragma pack` value and layout attributes and a local enumeration's
underlying type, a coroutine lambda's wrapped body, a tuple-like
binding's holding variable, a local's `cleanup(f)`, and `offsetof`'s
operand type and resolved designator (each below). `kiln-odr-3`
(WP-6087): `T{y}` with a prvalue `y` of the class `T` is a cast over `y`
with a mark for its braces ("Expressions" below); `kiln-odr-2` hashed `y`
alone, so `C{C{2}}` and `C{2}` had one digest. The digests of all other
definitions keep their bytes. Any later change to
what is serialized or how is `kiln-odr-4`. Objects written under an
older scheme (`kiln-odr-1.d0` .. `kiln-odr-1.d5`, `kiln-odr-1`,
`kiln-odr-2`) are incomparable with newer ones: the scheme names differ, so mortar treats
such a pair as incomparable (a miss, never a finding) even where the
bytes are equal.

**Digest.** `DefHasher::function(def) -> DefDigest { hash, partial, uses_internal }`:
`hash` is the FNV-1a 128 (offset `0x6c62272e07bb014262b821756295c58d`,
prime 2^88 + 0x13b; `kiln_abi::odr::fnv1a_128`) of the stream; `partial`
is O-15's flag (some construct the scheme covers was skipped);
`uses_internal` is O-16's (below).

**Stream.** Every node opens with a one-byte tag and has a fixed layout
after it; a list is a little-endian `u32` count then its items, a string
a `u32` length then its bytes, an absent optional `0xA0`. The stream is
self-delimiting, so two different trees never give the same bytes.

| tag | item | layout after the tag |
|---|---|---|
| `0x01 + StmtKind` | a statement | per kind, below |
| `0x21 + ExprKind` | an expression | per kind, below |
| `0xA0` | absent optional | — |
| `0xA1` | a local (parameter, variable, binding, label) | `u32` index |
| `0xA2` | an external entity | FNV-1a 128 of its mangled name (16 bytes) |
| `0xA3` | a type | FNV-1a 128 of its `<type>` encoding (16 bytes) |
| `0xA4` | per-TU placeholder (O-2) | — |
| `0xA5` | value placeholder (X17) | expression tag, kind byte |
| `0xA6` | skipped construct (`partial`) | class byte (`e` `s` `d` `i`), code byte |
| `0xA7` | an enumerator | enumeration (`0xA3`/`0xA4`), name, `i128` value |
| `0xA8` | a non-static data member | class (`0xA3`/`0xA4`), name |
| `0xA9` | a local declaration | index, type, specifier bits, bindings, initializer |
| `0xAA` | the declarator | below |
| `0xAB` | a variable definition | declaration kind, type, thread-local kind, initialization style and initializer, or `0xA0` |
| `0xAC` | a ctor-initializer | `CtorInitKind` byte, target (base: a type item; member: `0xA8` item; delegating: nothing), initializer |
| `0xAD` | a synthesized member | — (after the declarator) |
| `0xAE` | a deallocation function | an entity item |
| `0xB0` | a closure digest | FNV-1a 128 of the closure's serialization (16 bytes) |
| `0xB1` | a captured entity, inside its closure | `u32` capture position |
| `0xB2` | a local class, enumeration or closure type | shape count, (type-kind, qualifiers) per pointer or reference level, qualifiers, depth byte, `u32` index; a closure then its digest |
| `0xB3` | a member of a local class or closure | the class's depth and index, operator byte or name, declaration kind, type |
| `0xB4` | a local class or enumeration definition | index, kind, bases, members |
| `0xB5` | a closure member's row | closure digest, then `0` or (`1`, function type, template arguments) |
| `0xB6` | a local of an enclosing scope inside a closure | depth byte, `u32` index |
| `0xB7` | a dependent type (signature area) | qualifiers, type kind, then its layout |
| `0xB8` | a template parameter | kind byte, `u32` depth, `u32` index, pack byte |
| `0xB9` | a function parameter by position | `u32` index, pack byte, scope depth, type |
| `0xBA` | a template by entity | its kind, scope path, name |
| `0xBB` | a function template specialization | FNV-1a 128 of its item (16 bytes) |
| `0xBC` | a nested-name-specifier | its canonical form |
| `0xBD` | the listed attributes | record count, sorted records (kind, arguments), the `indeterminate` parameter bits |
| `0xBE` | the declaration's default arguments | `u32` count, per parameter `0` (none), `1` and the expression, or `2` (a dependent default of an instantiation) |

Both kind enums are numbered stably (spec/ast.md); a new kind takes a new
number and the exhaustive dispatch (no wildcard arm) does not compile
until it is given a rule.

**Declarator.** `0xAA`, the declaration kind, specifier bits (storage
class; `inline` written or implied; `constexpr` only when written: never
on implicit or defaulted members or closure call operators, N25;
`consteval`; `virtual`, pure, `override`, `final`, `explicit`, deleted,
defaulted, explicit object parameter), the return type, the parameter
types (count + types), the function-type bits other than "written
trailing" (variadic, ref-qualifier, `this` qualifiers, calling
convention; not the `noreturn` bit, which `[[gnu::noreturn]]` and
`__attribute__((noreturn))` set on the type and `[[noreturn]]` does not:
the listed-attribute record carries all three, WP-1637), the EFFECTIVE `noexcept` as one byte, the
trailing requires-clause (an expression) or `0xA0`. Then the body
statement. Parameters are locals 0..n-1; parameter names and the
function's own name are not hashed. An implicit or defaulted member
(synthesized) writes `0xAD` after the declarator and its effective
`noexcept` byte is the fixed `2` (sema computes it only when a unit needs
it; it follows from the class and the members it calls). Between the
declarator and the body: a constructor writes its ctor-initializers
(count, then `0xAC` items in initialization order as sema completed them:
virtual bases once, direct bases, members from their mem-initializer,
default member initializer or the implicit rule, or the delegating
call); a destructor writes `0xAE` and the `operator delete` its deleting
destructor calls (sema's `dtor_delete`, recorded with every virtual
destructor's definition), or `0xA0`. A synthesized member is hashed as
the ctor-initializers and body sema built for it: they are a function
of the class definition (whose layout kind 3 covers) and of the special
members overload resolution selected for each subobject (hashed by
name), so two units that agree on the class agree on it; it is built
whenever the member is defined, so no row depends on how a unit used it.

**Variables.** `DefHasher::variable` (inline variables, static data
members of class templates, variable template specializations): `0xAB`,
the declaration kind, the declared type, the thread-local kind, a
listed attributes (below), then the initialization style and the
INITIALIZER as an expression from the declaration that holds it (the
in-class one of a member defined out of line), or `0xA0`. Never the
evaluated value (K9): constant and dynamic initialization of one
expression hash alike; `inline`, `constexpr`, `constinit` and `static`
are not hashed (an out-of-line definition need not repeat them, N22).

**Names and types.** A referenced function or variable is its mangled
name, memoized per first declaration (a function template
specialization: the signature area below); a type is its canonical type's
`<type>` encoding, memoized per canonical type (a typedef equals the type
it names). Both pass the structural not-TU-local test first (O-17,
`NotTuLocal`; and, for a function template specialization, a scan of the
encoding); a name or type that may hold a per-TU component (unnamed
namespace, local entity, unnamed type, closure) is `0xA4`, which is a
miss, not `partial`. The hasher mangles with its own `AnonIds`, never the
module's, built `without_abi_tags`: a named entity, type, variable or
enumeration contributes no abi tag, its own, implicit, or from an
enclosing class or inline namespace, and a global-scope variable
mangled only for its tags is its plain name (O-10 applied to
references: a library built with its hiding macro empty names the
untagged symbol where its users name the tagged one). Visibility and
`exclude_from_explicit_instantiation` never reach a name. Codegen's own
symbol names are reused only in a module without an `abi_tag`
attribute. An enumerator is (enumeration, name, value), so an unnamed
enumeration's enumerator is (`0xA4`, name, value). A local is its index in
order of first appearance (a `goto` before its label numbers the label).

**Statements.** A block: count and statements, a contract assertion and a
declaration statement holding only typedefs, aliases, using-declarations
and -directives, `static_assert`s or block-scope function declarations
are left out (they change nothing the definition does). Each other kind:
its tag, then its operands in source order (`if`: the `if` kind byte
(`if`, `constexpr`, `consteval`, `!consteval`), init, condition variable,
condition, then, else; loops: init, condition variable, condition,
increment, body; range-`for`: init, range variable, begin and end
variables, condition, increment, loop variable, body, so it differs from
the iterator loop written out; `case`: low, high, statement; labels and
`goto`: the label as a local). An attributed statement is its statement,
preceded, when it carries `[[assume(e)]]`, by its tag, the count and the
assumption expressions (no other statement attribute is hashed).
A local variable: `0xA9`, its index, type, bits (storage class,
thread-local kind, initialization style, `constexpr`, `constinit`), its
listed attributes (below; a local's `cleanup(f)` among them), its
bindings or `0xA0`, its initializer or `0xA0`. The bindings are a count,
then per binding its index and `0`, or `1` and the type of its holding
variable (a tuple-like binding, [dcl.struct.bind]/4); after the
initializer, each holding variable's initializer in binding order (the
`get<i>` call, so which `get` a binding calls is hashed; `kiln-odr-2`).
An array or data-member binding follows from the type and the index.

**Expressions.** Transparent (their operand hashes in their place):
implicit conversions, `ConstantExpr` (never its cached value),
temporaries and cleanups, parentheses, a substituted template parameter
(its replacement), an opaque value (its source). Literals by value and
type, never by spelling: an integer as its type and value words, a
floating literal as its type and bits, a character as its type and code
point, a string as its kind, type, length and bytes, `true`/`false`,
`nullptr`. A literal token from a builtin macro (`__LINE__`, `__FILE__`,
`__COUNTER__`, ...) or from `#`/`##`, and any string literal concatenated
from pieces, is `0xA5`; so are `__func__`-like names and the
source-location builtins (X17, not `partial`). A name: its entity, local,
enumerator or member as above. A member access: a byte (`->`; qualified
name of a virtual member, which suppresses the virtual call), the member,
the object (an implicit `this` is `this`, so `m` and `this->m` are equal).
Operators: the operator byte and operands. Calls (`f(x)`, member calls,
overloaded operators): the operator byte, the callee subexpression (it
names the resolved function), the argument count and arguments. A
rewritten comparison: the written operator and the semantic form.
`sizeof`/`alignof`: the trait, then the type or the operand. A cast
written in the source: the cast kind sema chose, the value category, the
type, the operand. Bit 7 of the value category's byte is set for a `T{y}`
that is its element `y` itself (spec/ast.md §21.2, `kiln-odr-3`), so
`C{C{2}}` and `C(C{2})` differ.

**Init area** (`odr_def/init.rs`, K-3c). A construct expression: an
ELIDABLE copy or move (`Ast::elidable_copy_source`) is transparent, its
source in its place (`return T();` at C++14 equals C++17); else the
kind, the construction bits (complete, base, delegating or virtual base;
list; `std::initializer_list`; zeroing; never immediate-escalation), the
type, the constructor, the arguments. An inherited constructor call: the
construction kind, virtual bit, constructor. An initializer list and a
parenthesized aggregate initialization: the SEMANTIC form (type, the
union member initialized or `0xA0`, the elements in field order, so a
designated initializer is its resolved field and a skipped field its
value-initialization, the array filler). Value-initialization
(`ImplicitValueInitExpr`, `T()`): the type. `NoInitExpr`, the array
index: the tag. An array init loop, a designated-init update: both
operands. `std::initializer_list` construction and a compound literal:
the type and the operand. A default argument (`CXXDefaultArgExpr`) and a
default member initializer (`CXXDefaultInitExpr`): their expression
hashed AT THE USE (O-13 K1, K2). `new`: global and array bits, the
initialization style (`()`, `{}`, none), the allocated type, the
allocation and deallocation functions, the placement arguments (count or
`0xA0`), the array bound, the initializer. `delete`: global and array
bits, the deallocation function, the operand. `throw`: the operand or
`0xA0`. `noexcept(e)`: the operand only (its value reads exception
specifications computed lazily). `typeid`: type or expression form and
its operand. Type traits and expression traits: the trait, the value,
the types or operand; array traits: trait, type, value, dimension.

**Areas and states.** Every expression and statement kind is one of:

| area | state | kinds |
|---|---|---|
| transparent | hashed through | `ImplicitCastExpr` `ConstantExpr` `MaterializeTemporaryExpr` `CXXBindTemporaryExpr` `ExprWithCleanups` `ParenExpr` `SubstNonTypeTemplateParmExpr` `OpaqueValueExpr` `AttributedStmt` |
| stmt | hashed | `CompoundStmt` `DeclStmt` `ExprStmt` `NullStmt` `BreakStmt` `ContinueStmt` `IfStmt` `SwitchStmt` `CaseStmt` `DefaultStmt` `WhileStmt` `DoStmt` `ForStmt` `CXXForRangeStmt` `ReturnStmt` `LabelStmt` `GotoStmt` `IndirectGotoStmt` `CXXTryStmt` `CXXCatchStmt` |
| expr | hashed | `IntegerLiteral` `FloatingLiteral` `CharacterLiteral` `StringLiteral` `CXXBoolLiteralExpr` `CXXNullPtrLiteralExpr` `GNUNullExpr` `CXXThisExpr` `PredefinedExpr` `SourceLocExpr` `DeclRefExpr` `MemberExpr` `UnaryOperator` `BinaryOperator` `CompoundAssignOperator` `ConditionalOperator` `ArraySubscriptExpr` `CallExpr` `CXXMemberCallExpr` `CXXOperatorCallExpr` `CXXRewrittenBinaryOperator` `UnaryExprOrTypeTraitExpr` `CStyleCastExpr` `CXXFunctionalCastExpr` `CXXStaticCastExpr` `CXXConstCastExpr` `CXXReinterpretCastExpr` `CXXDynamicCastExpr` `BuiltinBitCastExpr` `CXXPseudoDestructorExpr` |
| excluded (X16) | not hashed, not `partial` | `ContractAssertStmt` |
| init (K-3c) | hashed | `InitListExpr` `ImplicitValueInitExpr` `CXXConstructExpr` `CXXTemporaryObjectExpr` `CXXInheritedCtorInitExpr` `CXXDefaultArgExpr` `CXXDefaultInitExpr` `CXXScalarValueInitExpr` `CXXParenListInitExpr` `ArrayInitLoopExpr` `ArrayInitIndexExpr` `CXXStdInitializerListExpr` `CompoundLiteralExpr` `NoInitExpr` `DesignatedInitUpdateExpr` `CXXNewExpr` `CXXDeleteExpr` `CXXThrowExpr` `CXXNoexceptExpr` `CXXTypeidExpr` `TypeTraitExpr` `ArrayTypeTraitExpr` `ExpressionTraitExpr`; constructors, destructors, implicit and defaulted members, variables |
| init (K-3c) | `partial` | an exception specification sema had not computed when the unit ended (not on synthesized members, whose `noexcept` is not hashed) |
| lambda (K-3d) | hashed | `LambdaExpr` `CoawaitExpr` `CoyieldExpr` `CoroutineBodyStmt` `CoreturnStmt`; local classes and enumerations; closure member rows |
| lambda (K-3d) | `partial` | a local class template, member template or alias template; a member of a local class the rule above does not name |
| misc (K-3d) | hashed | `ImaginaryLiteral` `BinaryConditionalOperator` `OffsetOfExpr` `StmtExpr` `AddrLabelExpr` `ChooseExpr` `VAArgExpr` `AtomicExpr` `ShuffleVectorExpr` `ConvertVectorExpr` `ExtVectorElementExpr` `PseudoObjectExpr` `GenericSelectionExpr` `GCCAsmStmt`; `RequiresExpr` `ConceptSpecializationExpr` outside a template |
| misc (K-3d) | `partial` | `UserDefinedLiteral` (sema builds calls: not met) `EmbedExpr` `SizeOfPackExpr` `PackIndexingExpr` `CXXReflectExpr` `CXXSpliceExpr` `RecoveryExpr` `CXXExpansionStmt`; a block under a floating-point `#pragma` |
| attrs (K-3e) | hashed | the listed attributes (below) on the function, a variable or a local; `[[assume]]`; the declaration's default arguments |
| attrs (K-3e) | `partial` | `target_clones` read from an AST that does not keep its clone list (none since `d5`) |
| signature (K-3e) | hashed | a function template specialization named in a definition; dependent types, template parameters, function parameters by position, nested-name-specifiers, dependent `noexcept` (a deferred one from its pattern, `d5`), the template's requires-clause, `RequiresExpr` and `ParenListExpr` (`d5`), inside a signature or a generic lambda's pattern; a definition's own dependent `noexcept` and trailing requires-clause (`d5`) |
| signature (K-3e) | `partial` | a specialization whose signature holds an uncovered node (a deferred `noexcept` with no pattern, an uncovered dependent kind) when its template has an overload that could share its short form (below; else the short form, not `partial`) |
| dependent (K-6) | `partial` | `UnresolvedLookupExpr` `UnresolvedMemberExpr` `DependentScopeDeclRefExpr` `CXXDependentScopeMemberExpr` `SubstNonTypeTemplateParmPackExpr` `FunctionParmPackExpr` `DesignatedInitExpr` `PackExpansionExpr` `CXXFoldExpr` `CXXUnresolvedConstructExpr` `DependentCoawaitExpr` `CXXExpansionSelectExpr` outside the signature area; a dependent `ChooseExpr`, `GenericSelectionExpr` or `CoyieldExpr` (in a generic lambda's pattern); a template's own definition |

**Signature area** (`odr_def/signature.rs`, K-3e; mortar's ruling of
11-17). A function template specialization named in a definition (a
callee, an address taken, a default argument, a member pointer) is
`0xBB` and the FNV-1a 128 of its item, memoized per specialization: the
item is `0xBB`, the declaration kind, the template (`0xBA`: kind, scope
path of namespaces by name and a non-templated class by its type item,
name), the canonical template arguments' `<template-args>` encoding
(non-dependent, so the spelling is the value's), then `1` and the
template's signature digest, or `0` (the short form). The signature
digest, memoized per template (first declaration, so a redeclaration
cannot change it), hashes the template parameter list (count; kind,
pack, a non-type parameter's type, the type-constraint; the
requires-clause), the pattern's canonical function type and its trailing
requires-clause, with every dependent type serialized by structure
(`0xB7`), template parameters by depth and index (`0xB8`), function
parameters by position (`0xB9`), nested-name-specifiers canonically
(`0xBC`), dependent expressions by their equivalence class's canonical
profile and a dependent `noexcept` by its expression: never a mangling,
whose dependent parts print the unit's first equivalent spelling. A
`noexcept` sema has not instantiated yet (`ExcSpec::Deferred(p)`, a
member template of a class template specialization) is hashed from
the pattern `p` it waits on (or, waiting on itself, the declaration it
is instantiated from): its dependent `noexcept(e)` as above, a known one
by value; the hasher instantiates nothing (`d5`). A dependent
requires-expression is its expression tag, its parameters' types, then per
requirement a byte (1 simple, 2 type, 3 compound, 4 nested), a
compound's `noexcept` bit, and its operands, parameters by position; a
dependent parenthesized list is its expressions (`d5`). A signature
holding a node the area does not cover (a deferred `noexcept` with no
pattern, a dependent kind the K-6 row lists) takes the short form; the
row is then `PARTIAL` only when the template's scope has another
function template of the same name that could share the short form
(`d5`; before, any of the same template parameter count): the same
template parameter kinds in order (type, constant by the class of its
type: integral or enumeration, floating, pointer or member pointer,
reference, class, or any for a dependent or placeholder type, which
matches every class; template), a pack on either side matching any
list, and a function parameter count range (fewest: the least over the
pattern's declarations, one less for a class member; most: unbounded
with a pack or `...`) that overlaps the callee's. Another kind sequence
gives other template arguments, so another short form; a range that
cannot take the call's argument count is never chosen for it. A
definition's own dependent `noexcept(e)` and trailing requires-clause
(a member of a class template specialization keeps its pattern's until
a unit needs them) are hashed the same way (`d5`). A member
function of a class template specialization and a variable template
specialization are named by their mangled names (their signature and
type are the instantiation's, with no dependent part); a member
template specialization takes the item, its scope path naming the
class specialization by its type item.

**Attributes** (`odr_def/attrs.rs`, K-3e). O-10's closed list
(scheme 1), as WRITTEN on the declaration chain (an instantiation: its
pattern's chain), never an implicit or inherited copy, as a set: each
record (kind, arguments) on its own, sorted and deduplicated; `0xA0`
when the chain has none, whatever the rest of the unit holds (before
WP-1636 a unit with a listed attribute anywhere wrote an empty record
list instead).

| attribute | hashed as | O-10 choice |
|---|---|---|
| `alignas(e)` / `aligned(e)` | `1`, the expression (dependent: by structure) | the spelling is not hashed: the argument decides |
| `alignas(T)` | `2`, the type | equal to `alignas(alignof(T))` only by value: differ (miss) |
| `aligned` (no argument) | `0` | the target's maximum, a token of its own |
| `noreturn` / `[[noreturn]]` | present | `[[noreturn]]` and `[[gnu::noreturn]]` equal |
| `target("s")`, `target_version("s")` | the string bytes | not normalized (`"avx2,sse4.2"` against `"sse4.2,avx2"`: differ) |
| `target_clones` | the clone list: the strings split at commas, trimmed, joined by `,` (`d5`) | `"a,b"` and `"a", "b"` equal; the order is hashed |
| `indeterminate` | a bit per parameter | any declaration of the chain writing it on the parameter |
| `[[assume(e)]]` | the expressions, at the statement | |
| `cleanup(f)` on a local (`kiln-odr-2`) | `1` and the function as an entity (a callee), or `2` and the argument expression of a pattern whose argument is dependent | what runs at scope exit. The attribute's `a` word is the function's `DeclId` once checked (`AttrNode::CHECKED`, which every attribute attached to a declaration has at the end of the unit), the argument's `ExprId` before (spec/ast.md §7) |
| everything else | not hashed | `visibility`, `exclude_from_explicit_instantiation`, `abi_tag`, `weak`, `section`, `deprecated`, `nodiscard`, `maybe_unused`, ... |

Legal differences: `[[nodiscard]]` and `[[deprecated]]` may differ
between declarations in different units ([dcl.attr.nodiscard],
[dcl.attr.deprecated] allow a redeclaration to add them) and are not
hashed; `[[noreturn]]` on the first declaration in one unit and not in
another is ill-formed, no diagnostic required ([dcl.attr.noreturn]), so it
is hashed, and a unit that adds it only on a later redeclaration differs
from one that never writes it (a miss mortar reports, not a false
match).

**Default arguments** (`odr_def/decl.rs`, K-3e). The rule: each
parameter hashes the default argument that a namespace- or class-scope
declaration of the function's redeclaration chain gives it, as
accumulated at the end of the unit, and for an instantiation the
pattern's default when it is not dependent (a dependent one is the
fixed token `2`: it is instantiated only where a unit uses it).
`0xA0` when no parameter has one, else `0xBE` (layout above). Hazards:
a default added by a later redeclaration is hashed (a unit that does not
see the redeclaration differs); a block-scope redeclaration's defaults
are skipped (they hold only in that block); default template arguments
are not hashed (they are part of the template's declaration, and a
callee's are in its template arguments); an uninstantiated default of a
class-template member is the token `2`, so a unit that used it equals
one that did not; a friend declaration's default (only on a definition,
[dcl.fct.default]) is hashed like any other.

**`USES_INTERNAL`** (`odr_def/internal.rs`, O-16, strict only). Set
during the walk when the definition odr-uses a function or variable
with internal linkage, or names a TU-local type (an unnamed-namespace
class or enumeration, a per-TU placeholder of a type whose TU-local
part the walk locates, or one it does not locate, such as a closure
under a function type, that is not externally visible:
`mangle::type_externally_visible`; a closure of an inline function is
the same entity in every unit, WP-1638), other than its own local
entities. Not set by a constant read by value (N17), an
unevaluated operand, or a discarded one (sema's non-odr-use mark). A
closure's memo carries the flag to every use. Inside a signature
digest nothing sets it (the signature names no definition's use). A
row with the flag still hashes its tokens: two units' rows may be
equal.

**Misses and exclusions** (WP-1586, K-3f; each row pinned by the test
named, so a change of behaviour fails it; the O-13 corpus case, when
there is one, is `tests/mason/corpus/<case>/`, spec/harness.md "The O-13
corpus"). A *split* is two equal definitions whose rows differ (a report
on equal meaning); a *pass* is two different definitions whose rows agree
(no report); *no row* means the symbol is not compared at all.

| # | what | effect | why | pinned by |
|---|---|---|---|---|
| 1 | an attribute (`noreturn`, `indeterminate`) written only on a later redeclaration the other unit does not see | split | hashed as written on the chain; `noreturn` missing from a first declaration in another unit is ill-formed, no diagnostic required | `mason_def_hash::mutations_move_the_digest` ("noreturn on a redeclaration", "indeterminate on a redeclaration") |
| 2 | a default argument added by a later redeclaration only one unit sees | split | the defaults accumulated at the end of the unit are hashed | `mason_def_hash::mutations_move_the_digest` ("default argument on a later redeclaration") |
| 3 | `alignas(T)` against `alignas(alignof(T))` | split | the type and the expression are hashed apart | `mason_def_hash::attribute_misses_split_equal_meaning` |
| 4 | `target` strings not normalized (`"avx2,sse4.2"`, `"sse4.2,avx2"`) | split | the string bytes are hashed | `mason_def_hash::attribute_misses_split_equal_meaning` |
| 5 | a short-form callee of a template with an overload that could share its short form | pass, the row `PARTIAL` | the callee is not fully named | `mason_def_hash::short_form_with_overloads_is_partial` |
| 6 | a dependent node of the K-6 kinds | pass, the row `PARTIAL` | a token per kind (mortar's ruling 2) | `mason_def_hash::partial_tokens_are_per_kind` |
| 7 | `noreturn` reaching a function only through a typedef'd function type | pass | no attribute record; the type bit is not hashed (WP-1637) | `mason_defs::noreturn_spellings_agree`; corpus `typedef-noreturn` |
| 8 | a synthesized member's effective exception specification (a `noexcept(false)` member destructor makes the implicit destructor potentially throwing) | pass | a synthesized member's declarator is the fixed byte `2`, and its callees are named by symbol only. WP-1586 remainder: hash a synthesized member's effective noexcept | corpus `effective-noexcept` |
| 9 | any string literal concatenated from pieces (`"ab" "c"` against `"ab" "d"`; `"at " __FILE__` against `"in " __FILE__`) | pass | the whole literal is the value placeholder (X17, mortar's ruling (b): must-equal across routes outranks detection). The node keeps only the first and last pieces' locations, so a builtin-macro or `#` piece in the middle cannot be told apart from a plain one without a bit per literal at parse time (WP-2361 decided against it) | corpus `file-provenance`; `mason_def_hash::golden_digests` ("placeholders"); `mason_def_hash::misses_pass` ("concatenated literal") |
| 10 | contract assertions | pass | not hashed (X16) | `mason_def_hash::must_equal_pairs` ("contract assertion (X16)") |
| 11 | a reference to the enclosing scope's captures from inside a generic lambda specialization's own body | pass | the placeholder | `mason_defs::closure_rows` |
| 12 | a TU-local component (unnamed namespace, internal entity) | `USES_INTERNAL`, its part the per-TU placeholder (O-2) | not comparable across units | `mason_defs::uses_internal_across_units`; `mason_tu_local::named_cases` |
| 13 | `alignas` or `packed` on a namespace-scope class | carried by kind 3 (the layout), not kind 2 | layout is kind 3's; a local class has no kind 3 row, its layout attributes are in the kind 2 row (`kiln-odr-2`) | corpus `alignas-changed`, `packed-changed` |
| 14 | a lambda in a declarator, a default argument or a trailing requires-clause (X15) | no row | the closure type has no stable name across units | `mason_defs::units_and_definitions_without_rows`; corpus `lambda-in-declarator` |
| 15 | a C unit (N21) | no row | kind 2 is C++ only | `mason_defs::units_and_definitions_without_rows` |
| 16 | internal linkage, `weak` (N5), `gnu_inline` / `available_externally` (N7), an ordinary strong definition | no row | not a vague definition a linker merges | `mason_defs::definition_rows_golden` |
| 17 | an `alias` or `ifunc` symbol (the aliasee has the row), a coroutine's outlined parts, an `always_inline` inline function | no row | decided forms (O-14) | `mason_defs::decided_forms` |
| 18 | a closure's static invoker and conversion function; a local class's members | no row | their definitions are the enclosing function's (O-14, ruling 1) | `mason_defs::closure_rows` |
| 19 | `[[clang::musttail]]` on a `return` (`[[clang::musttail]] return g(x);` against `return g(x);`) | pass | no statement attribute but `[[assume]]` is hashed; the values are the same, only the stack behaviour differs (WP-2361) | `mason_def_hash::misses_pass` ("musttail") |

A skipped construct writes `0xA6`, its class and its kind's code in place
of its subtree (one token per node kind, mortar's ruling 2), so equal
source still gives equal digests.

**Not hashed** (each would make equal definitions differ between units):
the value cached on a `ConstantExpr` and a variable's evaluated value
(computed only when a unit needs them); odr-use marks and the
`REFERENCED` bit (they depend on how the unit uses the entity); the
overload-candidate and ADL flags; immediate-escalation, triviality, NRVO
and return-deduction bits; which specializations a unit instantiated;
any hash-map order; source locations, comments, macro names and spelling;
the types and value categories of nodes other than literals and casts
(they follow from the operands and the resolved entities).

**Closures** (`odr_def/lambda.rs`, K-3d). A lambda-expression is its tag,
`1` and the closure type's index in the definition (a local entity,
numbered at its first appearance like a variable, so a type mention
before the lambda-expression numbers it) or `0` for a closure of another
context (a default member initializer's or default argument's, hashed at
the use), then `0xB0` and the closure's digest. Never a mangling number.
The digest is FNV-1a 128 of the closure's own serialization: `0xB0`; the
capture count, then per capture in sema's capture order (the closure's
member order: explicit captures as written, then implicit ones in order
of first odr-use) its kind byte (`this`, `*this`, by copy, by reference,
VLA bound), a flag byte (init-capture, pack) and the captured entity as
the ENCLOSING scope names it (a local by index, a capture of an
enclosing closure by position) or `0xA0` (`this`, `*this`, an
init-capture, a VLA bound); the capture members' initializers as
expressions of the enclosing scope (an init-capture's initializer, the
copy construction sema chose); then, in the closure's own scope (its
call operator's locals, captured entities `0xB1`), the call operator's
declarator (the rule above: `constexpr` never, `consteval`, `static` and
an explicit object parameter as written, the effective `noexcept`),
`mutable`, a generic lambda's template parameters (count; kind, pack, a
non-type parameter's type, the type-constraint) and requires-clause or
`0xA0`, and the body: the call operator's (`FunctionData::body`), which
for a coroutine lambda is the `CoroutineBodyStmt` sema wrapped the
written body in, so the promise, the suspends and the allocation are
hashed as for any coroutine (`kiln-odr-2`; before, `LambdaData::body`,
the written compound statement). The capture-default is not hashed (`[=]` and `[x]`
capturing only `x` are equal; `[&]` and `[=]` differ by the kinds). A
generic lambda's body is its pattern: its dependent nodes are the
dependent kinds below. The digest is memoized per closure (a closure
naming its own type meets a zero digest). A closure type named only as a
type (`decltype([]{})`) is `0xB2` followed by its digest. A local entity
of an enclosing scope named inside a closure without capture (an
unevaluated operand, a constant) is `0xB6`.

**Closure member rows** (O-14). The call operator's row, and each
emitted specialization of a generic call operator's, hash `0xB5`, the
closure's digest as its enclosing definition's walk computed it (the
outermost function enclosing it through call operators and local
classes is walked to fill the memo; a closure inside an instantiated
generic call operator's body: that specialization), then `0`, or `1`,
the specialization's function type and template arguments by encoding.
A closure outside any function (a namespace-scope variable's initializer,
a default member initializer, a default argument) is computed on its own:
its context is the closure itself (none of these can capture a local).
The static invoker and the conversion function have no row; a
reference to the enclosing scope's captures from inside a
specialization's own body is the placeholder (a miss).

**Local classes and enumerations** are hashed where they are declared:
`0xB4`, the index, the declaration kind; for a class (`kiln-odr-2`) a
byte `1` for a `union` (`class` and `struct` are equal), the
`#pragma pack` value (`u32`, 0 for none) and its layout attributes; for
an enumeration (`kiln-odr-2`) whether its underlying type is fixed and
the type, or `0xA0`; then the bases (count; type, virtual and access
bits) for a class, then the members in declaration order (implicit ones,
typedefs and access specifiers left out): a field as kind, name, type,
flags, its layout attributes, bit-width, default member initializer; an
enumerator as name and value; a member function as kind, operator or
name and its definition inline (declarator, ctor-initializers or
deallocation function, body; its parameters and locals share the
enclosing numbering); a nested class recursively; anything else
`partial`. A reference to a member is `0xB3`. Their member functions
have no rows (the symbols are the enclosing function's, O-14 and ruling
1). Static locals hash inside their function (above). The layout
attributes of a local class or field: the records (kind, arguments, as
for the listed attributes) of its `aligned`/`alignas`, `packed`,
`ms_struct`, `gcc_struct`, `no_unique_address` and `trivial_abi`
attributes over its redeclarations, written or implicit (a `#pragma`'s,
an instantiation's copies), sorted and deduplicated, then the further
`alignas` expressions sema keeps apart (count, expressions). A local
class has no kind 3 row (its type is TU-local, O-17), so its
definition's row carries what its layout depends on: with its members,
these are every input of kiln's layout (`kiln_abi::layout`), and no
layout row of its own is needed.

**X15** (`lambda_in_declarator`). A function definition gets no row when
its function type or its template arguments (on the definition or the
template it was instantiated from) hold a closure type declared in a
declarator (its mangling context is the definition or its template, or
it has no mangling context and no function encloses it), or when a
default argument or the trailing requires-clause holds a
lambda-expression. Decided on the AST: the same on every route.

**Misc area** (`odr_def/misc.rs`, K-3d). Statement expression: its block.
Label address and `asm goto` labels: the label as a local. `__builtin_choose_expr`:
the condition and the operand it selected. `_Generic`: the controlling
type (a type operand, or the controlling expression's type) and the
SELECTED association only (the others are never evaluated). GNU `?:`:
the common operand, the condition over it, the false arm. Atomic
builtins: the operation and the operands. `__builtin_shufflevector`: the
operands and index expressions; `__builtin_convertvector` and an
imaginary literal: the type and operand; an ext-vector element access:
the accessor string and base; `va_arg`: the type and operand;
`offsetof`: the type and the computed offset or its steps, then
(`kiln-odr-2`) `1`, the operand type and the resolved designator (count;
per node `0` and a base class's type item, `1` and the member item, or
`2` and the index position), or `0xA0` for a value-dependent one:
`offsetof(A, y)` and `offsetof(Bq, q)` at one offset name different
entities, and a name is its entity everywhere else in the hash (two
definitions spelled with different tokens are different definitions,
[basic.def.odr]/14). A constraint
outside a template (`ConceptSpecializationExpr`, `RequiresExpr`): its
satisfaction value. A pseudo-object: its semantic result. Coroutines:
`co_await`/`co_yield` the implicit bit, the suspend kind, the written
operand, the awaiter and the resolved `await_ready`, `await_suspend` and
`await_resume` calls; `co_return` its operand and the promise call; a
coroutine body the promise variable, the initial suspend point, the
written body, the final suspend point, `unhandled_exception`, the
implicit `co_return;`, the frame allocation and deallocation calls,
`get_return_object` and the allocation-failure return (the parameter
copies and the returned-object plumbing follow from these: not hashed).
`asm`: the flag bits, the output count, the template bytes, each operand
(name, constraint bytes, expression), the clobbers, the labels. A
file-scope `asm` is in no definition.

**Walk.** An explicit work stack, never recursion: no depth of expression
or statement nesting overflows the stack (a closure's digest recurses
once per nesting level of lambdas, not of expressions). No per-node allocation; the
hasher keeps one stream buffer, one stack and its memo maps per unit.

## 9. Open questions (with recommendation)
- **A1.** `preferred_align` is equal to `align` on both targets. i386
  `double` is where it differs; out of scope.
- **A2.** *Resolved (WP-066c):* `DumpOptions::sources` prints unnamed
  classes with their location.
- **A3.** *Resolved for `#pragma pack` (WP-066c, §8.2).* `-fpack-struct`
  remains open; recommendation: the driver sets a default
  `max_field_align` that `#pragma pack` overrides, as clang does.
- **A4.** `[[no_unique_address]]` arrays of empty classes walk every
  element in the empty-subobject map, as clang does. Arrays with
  millions of elements are linear-time. Recommendation: cap the walk at
  the class's largest-empty-subobject offset, as clang's
  `SizeOfLargestEmptySubobject` early-out does for offsets past it.
- **A5.** Plain `-fdump-record-layouts` dumps every complete class, like
  `-complete`. clang dumps only classes it lays out on demand (those
  whose size or offsets something asked for), in that order.
  Recommendation: keep the superset; it is deterministic and the
  differential compares against `-complete`.
