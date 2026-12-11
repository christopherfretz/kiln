# Rule T: facts read through an unproved declaration (WP-5105)

Status: design. Follows WP-5078 (part read scopes, tag heads, enum-bases) and
composes with the template-head holders of WP-5106
(`wp-5106-template-head-holders.md`). Spec home: `spec/ast.md` §18.14.11.

## 1. The problem

A substitution key reads complete only if every read that could change its
value is recorded or charged (§18.14.11). Three shapes escape that account
today, and they share one root.

**A. Typedef-names.** `using Q = IntOf<X(S{}).v>::type;` computes a type from a
class the account missed. `sizeof(Q)`, `struct H { char a; Q b; }`,
`struct alignas(Q) Z`, `__is_same(Q, int)` and `IC<Q, 0>` then read that type,
and the proof looks at the canonical type only: `int` has a fixed layout, so
the key reads complete while its value flips. The same holds when the miss is
in an attribute of the declaration (`aligned`, `vector_size`,
`ext_vector_type`), in an array bound, in a `_BitInt` width, or in a
`decltype`/`__typeof__` operand.

**B. An enumeration's underlying type.** WP-5078 charges `sizeof(E)` when the
enum-base of `E` read a missed class. Every other reader of the same fact
still trusts the canonical type: `__underlying_type(E)`, the promoted type of
an enumerator (`sizeof(+e)`, `sizeof(e + 0)`, `decltype(+e)`, overload
resolution on `e`), a second enumeration based on either, and a member whose
type is one of them.

**C. Written parts.** WP-5058 and WP-5078 gave each written part (default
argument, enumerator value, default member initializer, exception
specification, variable initializer, the body of a templated function) a read
scope that notes the *classes* it reads. A part also depends on substitution
results that are not class reads: a partial specialization selected without a
recorded row, an exception specification reached on demand. A holder sees
those; a read scope does not. WP-5078 gave the tag head and the enum-base an
extent for this reason, one shape at a time.

The root is the same in all three: **a fact is computed once, by the tokens of
a declaration, and read later without the computation**. The account must
attach the miss to the declaration and make every reader of the fact read it
there. Trusting the canonical type, or noting only classes, is what lets a
neighbour form escape each time one form is fixed.

## 2. The rule

> **Rule T.** Every declaration, and every written part of one, that fixes a
> fact later read through the declared entity is a *holder*: a read scope
> together with an extent, open over exactly the tokens that fix the fact.
> When the holder misses, the bit of the entity it declares is set. Taking the
> fact out of the entity is a *read of that bit*: it charges the innermost
> read scope and the innermost holder. No fact is proved from a canonical
> type alone.

A *fact* is: the type a typedef-name denotes; the underlying type of an
enumeration, and with it the promoted type of its enumerators; the alignment
and packing a tag head requests; the declared type of a variable or function;
the value of a written part.

Rule T adds no new kind of bit. Declarations use `extent_miss` (keyed by first
declaration); parts use the bits WP-5058 and WP-5078 defined (`extent_miss`
of the parameter, field, enumerator or variable; `body_miss`;
`exc_spec_miss`). What it adds is (a) holders where there were none or only a
read scope, and (b) readers where the canonical type was trusted.

## 3. Writers: where each holder opens and closes

| Declaration or part | Opens | Closes | Bit set on a miss |
|---|---|---|---|
| `typedef` declaration (namespace, class or block scope; `__extension__ typedef`) | before the decl-specifier-seq | after the last declarator is declared | every typedef-name it declares |
| alias-declaration | after the identifier, before its attributes and `=` | after the alias is declared | the alias |
| alias template | with the template head (the head holder of WP-5106) | at the end of the alias-declaration | the alias template and its pattern |
| enum-base, opaque or defining | at `:` | after the type-id | the enumeration (WP-5078; unchanged) |
| tag head attributes and `alignas`, leading or trailing | before the first attribute | after the last | the tag (WP-5078; unchanged) |
| declared type of a namespace-scope variable or function that is no template | before the decl-specifier-seq | when each declarator is declared, before its initializer or body | the variable or function |
| default argument, enumerator value, default member initializer, exception specification, variable or static data member initializer | as its read scope does today | as today | as today |
| function body, ctor-initializers included, of *any* function | at `:`, `try` or `{` | at the closing brace | `body_miss` of the function |

Notes.

- **Typedef-names in a template.** A typedef or alias written in a class
  template or in a templated function is a pattern. Its holder opens there
  too; what a non-dependent part of it misses sets the bit of the *pattern*
  declaration, and an instantiated typedef-name reads that bit along its
  `instantiated_from` chain, as `part_read_missed` already does for parts.
- **One holder per `typedef` declaration, not per declarator.** The
  decl-specifiers are shared and a declarator's own reads (an array bound) are
  rare; all names of the declaration share the miss.
- **Block scope.** A block-scope typedef sits inside its function's body
  holder; its miss also charges that holder, so the body bit covers readers
  that reach the function.
- **Members.** A member typedef's holder is nested in the class extent and
  charges it as well: the class keeps the bit it has today, and the typedef-name
  gains its own, so that `C::Q` charges while `C::other` does not have to.
- **Declared types.** A class member's declared type needs no holder of its
  own: the class extent holds it. A block-scope variable's is in the body
  holder. Only namespace scope has no holder today (this is the "extent that
  opens with every namespace-scope declaration" which WP-5106 names as the
  shared fix of its remaining gaps).
- **Function bodies.** Today only a templated function's body is a part. The
  body of a function that is no template is read by constant evaluation and by
  return type deduction (`auto f() { return +e; }`), so it is a part as well.

### 3.1 Layout attributes

Rule T is positional. An attribute needs no code of its own: its operand is
evaluated inside whichever holder covers the tokens it is written in.

| Written in | Holder | Attributes and specifiers that fix a layout or a type there |
|---|---|---|
| a typedef or alias declaration | the typedef-name's | `aligned`, `alignas`, `vector_size`, `ext_vector_type`, `matrix_type`, `neon_vector_type`, `neon_polyvector_type`, `arm_sve_vector_bits`, `riscv_rvv_vector_bits`, `address_space`, `mode`, `packed`, `may_alias`, `btf_type_tag`; array bounds, `_BitInt(N)`, `_Atomic(T)`, `decltype`, `__typeof__`, `__underlying_type` and the other transform traits |
| a tag head | the tag head's | `aligned`, `alignas`, `packed`, `ms_struct`, `gcc_struct`, `transparent_union`, `enum_extensibility`, `flag_enum`, `trivial_abi` |
| a member declaration | the class extent | all of the first row, plus `no_unique_address`, bit-field widths, `align_value` |
| a variable or function declaration | its declared-type holder | all of the first row |

Attributes without an operand (`packed`, `mode(DI)`, `ms_struct`) read
nothing themselves; they matter only because the type they modify may come
from an unproved typedef-name, which is a read like any other (§4).

## 4. Readers: how a read reaches the bit

### 4.1 Sugar chain or canonical side table

Canonical types are interned and shared. The `int` that an unproved alias
denotes is the same node as every other `int`; a side table keyed by canonical
type either taints every user of `int` (no precision at all) or has to
remember *which declaration* produced the type at each use, which is the sugar
chain under another name. A per-type flag on sugar nodes ("derived from an
unproved declaration", propagated by every type constructor) is precise, but
the bit of a typedef-name is known only when its holder closes, after its node
exists, and the flag would have to be carried through every type table of a
precompiled image. Both are rejected.

Rule T reads the bit **at the declaration**, in two ways:

- **Dynamic reads, where a name is resolved.** The sugar chain of a type
  starts at a written name. Reading the bit there costs one hash probe per
  written name, and nothing at all while no bit is set.
- **A bounded static walk, at the proof sites only.** The two predicates that
  prove a layout (`size_operand_has_fixed_layout`, `type_has_fixed_layout`)
  follow the sugar of the type as written before they canonicalize it.

Neither touches the type queries themselves (`canonical`, `size_of`,
`align_of`, conversions): those stay as hot as they are.

The dynamic reads are needed because the static walk cannot close the family
alone: an identity-only use (`IC<Q, 0>`, `__is_same(Q, int)`,
`Pick<c, Q, T>`) proves no layout; an expression operand (`sizeof(+e)`) has a
builtin type with no sugar; and a read made while a pattern is parsed happens
before the key that depends on it exists. The static walk is needed because a
key closes over types that were named outside it (the field types of a class
it measures).

### 4.2 The reads

- **R1, a name read.** A written name resolves to a typedef-name, an alias
  template, or (with declared-type holders) a variable or a function. If the
  bit of that declaration, or of a declaration it was instantiated from, is
  set, the read charges. One site serves every written name: the writer of
  written-reference rows. Declarator names of redeclarations and labels are
  not reads.
- **R2, an enumeration's underlying type.** The fact of enumeration `E` is
  missed when the bit of `E` is set, or `E` has no fixed underlying type and a
  written enumerator value missed (the existing `enum_values_read_missed`).
  It is read where the underlying or promoted type is taken: an implicit
  conversion whose source is `E`, `__underlying_type(E)`, a member declared
  with type `E` (arrays and `_Atomic` peeled), an operand of type `E` noted in
  a read scope, and the enumeration arm of the layout proof.
- **R3, the static walk.** From the type as written: a typedef-name or
  using-declared type reads its declaration's bit; a transform trait reads its
  operand; arrays, `_Atomic` and qualifiers descend; a top-level reference is
  peeled as `sizeof` does; pointers, references, member pointers and function
  types stop (their layout does not read the pointee); a type substituted for
  a template type parameter stops (the key's arguments are canonical); the
  canonical enumeration reads R2. The walk is skipped while `extent_miss` is
  empty.
- **R4, the specialization of an alias template whose bit is set** opens its
  key with a miss, and naming the alias template is an R1 read. With WP-5106
  this is its rule for linking a pattern's bit into the key; Rule T needs no
  rule of its own there.
- **R5, parts.** Their readers exist (`part_read_missed`, the body proofs,
  `reach_part`). Two additions: the body proofs consult `body_miss` for a
  function that is no template, and a function whose return type is deduced
  reads `body_miss` where a call takes its type from the callee.

A read charges three things: the innermost read scope (so a part or an
initializer that reads the fact takes its own bit), the innermost holder (so a
key, a class extent or a template head takes it), and the innermost
typedef-name holder (so `typedef Q R;` passes the miss on to `R`).

**Precision of R1.** R1 charges on naming, not on what is then done with the
type: `sizeof(Q *)` is charged although a pointer's size does not read `Q`.
This is deliberate. The identity of the type is what the name contributes, and
almost every use reads it (template argument identity, overload resolution,
conversions). Proving the exceptions would need the use-site reasoning this
rule exists to avoid.

### 4.3 The closed walk under a part's extent

A holder also turns on the closed root walk of constant evaluations (H5) and
the on-demand part reads (H4). For a part at namespace scope that is a change:
its read scope proved its evaluations through the classes they read, which is
more precise than the walk (`sizeof(IntOf<1>)` in an initializer is proved by
the class's own key; the walk charges it).

- A part's extent opened **under no holder, outside a template** does not take
  the closed walk. It takes what the read scope could not see: on-demand part
  reads and substitution misses. Its read scope keeps proving the rest.
- A part's extent **under a holder that walks** (a class extent, a key)
  inherits the walk, so the holder below is charged exactly as before.
- A part's extent **at a pattern** takes the walk. A non-dependent part of a
  pattern is resolved once and reaches nothing on demand when the entities it
  uses were instantiated earlier; the walk is then its only reader.

### 4.4 Reaching a keyed part from an extent

A key that reaches the body of a function template specialization, the
initializer of a variable template specialization or a default argument
*delegates*: its account names the key of that part, and the two are proved
together. An extent is one bit; it cannot carry a delegation, so today it
charges whenever a static proof does not cover the part. Class extents have
always had this limit. Rule T makes it matter, because parts and declared
types at namespace scope now have extents, and user code reaches library
function templates from them all the time (`constexpr int n = std::max(a, b);`).

Two things are needed, and they are one mechanism:

- **Settle at the close.** A holder that is an extent records each keyed part
  it reaches (kind, template, arguments) instead of charging. When it closes,
  every recorded part is settled against its committed key: a key with a
  complete account whose own delegations settle the same way proves the
  reach; a missing or incomplete key charges. By then a part instantiated
  under the holder has committed its key.
- **Reach at the name, not at the instantiation.** A part that names a
  function template specialization reaches its body whether or not the
  specialization was instantiated before; otherwise the second reader of a
  specialization sees nothing. The reach is made where the callee is bound.

This applies to every extent: Rule T's holders, class extents, and the head
holders of WP-5106. Its effect is not in the measurements of §8, which show
what it is worth.

## 5. Composition

**With WP-5078.** Rule T is the general form of what its extents do for the
enum-base and the tag head.

- The pair "read scope + extent of no entity" becomes the part holder itself:
  `begin_part_reads` and the variable-initializer scope open the extent, so the
  separate enum-base and tag-head open/close functions collapse into
  `begin_part_reads(TagHead)` / `end_part_reads`. `note_tag_head_read_miss`
  stays: it binds a miss to a tag that is declared after its head.
- The "no extent in a template" exception is removed (§4.3, third case).
- The body exception ("only a templated function's body is a part") is
  removed.
- `type_has_fixed_layout`: the enumeration arm becomes "the enumeration's fact
  is not missed" (R2), and the predicate starts with the static walk (R3).
  Nothing else in it changes; it keeps trusting the canonical type for what
  only the canonical type decides.
- `note_type_read` gains the enumeration arm (R2).

**With WP-5106 (Rule H).** The two rules meet in three places and do not
overlap elsewhere.

- An alias template's holder *is* its template head holder, extended to the
  end of the alias-declaration. Rule T does not open a second one.
- R1 and R2 are reads that charge whatever holder is open. Under a template
  head or in a pattern they charge the head holder, and Rule H's links carry
  the bit into every key of the template. A default template argument that
  names an unproved typedef-name (`template <class T, class U = Q>`) is closed
  this way and by no part of Rule T alone.
- Rule T's declared-type holder is the namespace-scope extent that WP-5106
  lists as the fix its remaining gaps share, and R1 is the "read at name
  lookup" it says does not exist yet.

**Landing order.** Rule T does not depend on Rule H. Without it, the rows that
need a head holder (the default template argument above; a member looked up,
while a pattern is parsed, through a class whose base clause read the fact)
stay open and are pinned as expected failures that Rule H flips.

## 6. Carry through PCH and BMI images

No new field. Every bit Rule T sets is an entry of `extent_miss`, `body_miss`
or `exc_spec_miss`, which precompiled headers and both module image paths
already carry as declaration words; typedef-names, aliases, variables and
functions are ordinary declarations there. Checked on typedef, attribute,
enum, alias-template, member-typedef, declared-type, default-argument,
initializer and body rows: the consumer charges the same keys from a header,
from a precompiled header, and from a module, in both image modes.

The image version is raised all the same. An image written before Rule T has
no bits for these declarations, and a consumer that trusted it would read
their facts as proved.

## 7. Cost

Rule T does no work in a type query. Its costs are:

- one holder (a read scope, an extent, a cell) per typedef or alias
  declaration, per namespace-scope declaration, and one extent more per
  written part;
- R1: one branch per written name while `extent_miss` and `body_miss` are
  empty; otherwise a kind test and a chain of at most 32 hash probes for names
  that resolve to a typedef-name, an alias template, a variable or a function;
- R2: the same per implicit conversion from an enumeration and per member of
  enumeration type;
- R3: a walk of the written type at layout proofs inside key closes, skipped
  while no bit is set.

Measured on `<bits/stdc++.h>` at C++20 (libstdc++ 14, debug build of the
compiler):

| | baseline | with Rule T |
|---|---|---|
| user time, three runs | 23.08 / 23.43 / 23.76 s | 23.46 / 23.72 / 24.62 s |
| peak RSS | 286.6 to 288.3 MB | 284.7 to 287.5 MB |
| holders opened for typedef-names and declared types | 0 | 6821 |
| R1 probes (names resolving to a readable declaration) / hits | 0 | 46289 / 231 |
| R2 probes / hits | 0 | 1187 / 0 |

The median moves by 1.2 % and the run-to-run spread is 1.5 %; memory does not
move.

## 8. Effect on the key census

Certified keys (unaccounted = 0) of the C++20 census, baseline and Rule T:

| Input | keys | certified, baseline | certified, Rule T |
|---|---|---|---|
| `<bits/stdc++.h>`, compat 22 | 8809 | 7029 | 7029 |
| `<bits/stdc++.h>`, compat 19 | 9694 | 7650 | 7650 |
| `<chrono>` | 6701 | 5373 | 5373 |
| `<type_traits>` | 81 | 81 | 81 |
| `<cstdint>` | 0 | 0 | 0 |
| typedef-heavy user code over the library (aliases of containers, clocks, variants, tuples; enums; functions and variables declared with them) | 10314 | 8232 | 8232 |
| 45 user keys that read library parts and typedef-names from a pattern | 9051 | 7217 | 7211 |

No key of the library census changes its account, per key, at either compat
level. Inside the library Rule T sets the bit of 200 typedef-name and
declared-type holders and of 847 parts; none of them is read by a certified
key of the header itself.

The six losses in the last row, each explained:

- `sizeof(std::chrono::system_clock::rep)`. The member typedef is declared as
  `duration::rep`, a member looked up in `duration<long, nano>`, whose class
  extent misses today (`sizeof(std::chrono::seconds)` is uncertified at the
  baseline for the same reason). A real dependency at the granularity the
  account has: the class bit. The member-level bits of WP-5106 prove it.
- `constexpr int c = std::max(3, 4);` read by a key, and
  `std::char_traits<char>::length("abc")` (a function that is no template
  whose body calls a member of a class template). Both are the limit of
  §4.4: an extent that reaches a keyed body charges where a key would
  delegate. Over-charges; §4.4 is their fix.
- `std::is_nothrow_move_constructible_v<Str>`, `std::ranges::range<M>` and
  `std::ratio_less<...>::value` written non-dependently in an alias template.
  These are lost only when the alias template's head holder is open, and for
  the same reason (§4.4): the head holder is an extent, and the variable
  template, the concept and the class it reaches while the pattern is parsed
  have keys it cannot delegate to. They are not losses of Rule T's own
  holders; they show that WP-5106's head holder needs §4.4 as well.

31 reads of a set bit in the library are made under no holder and no read
scope and charge nothing (§10, last item).

## 9. Test matrix

All rows are run at both compat levels (19 and 22) and in both worlds of the
flip; a row passes when the key is charged in every world in which its value
can flip, and a clean twin passes when it stays complete.

| Group | Rows | What it holds |
|---|---|---|
| Reported forms | 15 | the typedef and alias forms (`aligned`, `vector_size`, alias of a missed member type, `alignas(Q)`), the enumeration forms (`__underlying_type`, `+e`, `e + 0`, enum based on either, member of that type, `__is_same`), and four controls that already charge |
| Further typedef-name, enumeration and declared-type forms | 49 | typedef of a typedef; array typedef with a missed bound and a class holding it; `decltype` alias over an overload set; using-declaration of a typedef-name; member typedef of a class and of a class template named non-dependently; `ext_vector_type`; `_BitInt` width; unnamed struct typedef; alias template with a non-dependent target; identity-only readers (`__is_same`, template argument, member lookup through the alias, base class `IC<Q, 0>`); packed field; enum based on an alias; opaque enum; overload resolution and the conditional operator on an enumerator; class, array and nested class with an enumeration member, `alignas` over one; enumeration without a fixed type whose value missed; variables and functions declared with the alias, `auto` from `+e`, `aligned`/`alignas` on a variable, deduced return type; readers at instantiation |
| Layout attributes | 19 | `mode`, `packed`, `aligned` (GNU and `[[gnu::]]`, on typedef, alias, tag head, member, enum), `ext_vector_type`, `vector_size` and `aligned` with a `sizeof`/`alignof` of the alias as operand, `neon_vector_type`, bit-field width, `no_unique_address`, union member, `alignas(Q)` member, `__typeof__`, `_Atomic` |
| Parts | 29 | default argument (function, function template, member of a class template); enumerator value (plain, scoped, member of a class template, one that decides the underlying type); default member initializer (class, class template, nested class of a template, with a constructor); variable, array, static member and variable template initializer; body of a function, function template and member of a class template; exception specification; an initializer and a body that reach a function template; a class head and an array bound as controls |
| Order twins | 18 | the reader is a template written before the declaration and instantiated after; a class completed after the alias template that measures it; an opaque enum before its definition; a typedef redeclared; a member typedef before and after an explicit instantiation; variable template, static member and default template arguments over the fact |
| Clean twins | 39 + 29 | every shape above over fully keyed types, with neighbours declared right after a missed declaration |
| Carry | 14 x 4 | one row of each group compiled directly, through a precompiled header, and through a module in both image modes |

Result at both compat levels (the two levels agree on every row):

| | baseline | Rule T |
|---|---|---|
| Rows in the flipping groups | 130 | 130 |
| of these, charged by the rule although the value happens not to flip | 0 | 3 |
| of these, not failures (`P<Q>` with the alias as the key's own argument: the two worlds name two different keys, each correct) | 2 | 2 |
| complete while flipping | 99 | 3 |
| Clean twins complete | 66 of 68 | 60 of 68 |

The three rows left open, each with its closing rule:

- a default template *type* argument naming the alias
  (`template <class T, class U = Q>`): the template head holder of WP-5106;
- a function with a deduced return type read through a call
  (`auto f() { return +e; }`, `sizeof(f())`): the body bit is set; the read
  where a call takes its type from the callee is the R5 addition;
- a function that is no template whose body calls a function template, read
  by a key after that specialization was instantiated elsewhere: §4.4.

The six clean twins that become charged: four name the alias behind a pointer
or in a function type (`sizeof(Q *)`, §4.2); one is a static member of a
class at namespace scope whose initializer the closed walk does not prove
(§4.3; the class loses its bit for it at the baseline already); one is a
variable initialized by a function template call (§4.4).

## 10. Known limits

- **Naming charges.** R1 charges `sizeof(Q *)`, `void (*)(Q)` and a class with
  a `Q *` member (§4.2).
- **Static members and enumerators inside a class extent** keep the closed
  walk (§4.3). A class that already loses its bit to an initializer the walk
  cannot prove now also gives the member its own bit, so a key reading the
  member is charged where it was (wrongly) complete or (rightly) charged
  through the class.
- **Extents cannot delegate** until §4.4 is implemented. A namespace-scope
  `constexpr int n = f<int>(4);` sets the bit of `n`, and a part that names an
  already instantiated specialization does not reach it. §4.4 should follow
  Rule T directly: these are its main over-charge and one of its three open
  rows.
- **A default template argument naming an unproved typedef-name**, and **a
  member looked up through a class whose base clause read the fact while a
  pattern is parsed**, need the head holder of WP-5106 (§5).
- **Declared-type holder, several declarators.** The holder closes at each
  declarator; a later declarator's own array bound or attribute is read under
  a holder reopened for it.
- **Reads under no holder.** A read made by a namespace-scope expression that
  is in no declaration part (a `static_assert` condition, an explicit
  instantiation) charges nothing, as today; such an expression produces no
  fact a key reads.

## 11. Spec changes (`spec/ast.md` §18.14.11)

- Add a paragraph "Type-fixing declarations (Rule T)" after "Extents.": the
  rule of §2, the writers table of §3, the reads of §4.2 and the walk rule of
  §4.3.
- Rewrite the WP-5078 paragraphs on the tag head and the enum-base as
  instances of the part holder.
- Remove from the known gaps: "a type a key computes from such an
  enumeration's underlying type without reading its layout", and, for
  typedef-names, variables and functions, "reads made by a declaration at
  namespace scope". Keep the gap for expressions outside any declaration part,
  and add the limits of §10.
