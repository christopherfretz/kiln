# Placement step 7 on observed configurations: diagnosis

This note diagnoses why `placement_admissible` refuses, or certifies only with
waived-arm receipts, member boundaries of `namespace llvm` in LLVM 19.1.7
headers, as seen by a refactoring client that runs one query per compile
command and closes the A6 receipts over all commands of a closed build
(reduced from real code). It classifies each cause:

- **(a)** kiln refuses where the current spec admits (a bug);
- **(b)** correct under the current per-command contract, but a sound answer
  exists when the claim is scoped to the asking unit's observed preprocessing,
  or to the configurations in which `at` is live; the exact fact that makes it
  sound is stated;
- **(c)** correct under either contract.

No case is (a). Nothing in kiln changes. The tests in
`crates/kiln_driver/tests/placement/wp5409.rs` pin the boundary of row 0
(below) at `-fclang-compat=19` and `=22`.

## Method

The probe ran `placement_hazards` (and `placement_hazards_in` with the
innermost same-file `namespace llvm` opening as `outer`) on the real sources of
LLVM 19.1.7 (aarch64, glibc 2.41, libstdc++ 14, kiln's own `resource/include`,
`-std=c++17 -fclang-compat=19`, with the build's `-D` flags). It queried every
position just before a namespace `}` in `llvm/include` headers, under five
option sets: off, A5 `DiscoverAll`, A6, A5 + A6, A5 + A6 + A7 `DiscoverAll`.
For every hazard it recorded the rule, the chain opener, the raising site, the
A5 name set and the A6 receipt (`AssumedObservedArms`). It also called
`external_macro_neutrality_with_options` and `paste_closure` for the names
involved. Units: `lib/IR/{Instruction,Attributes,Metadata,Verifier}.cpp`,
`lib/Support/{raw_ostream,StringRef,PrettyStackTrace}.cpp`,
`lib/Remarks/RemarkLinker.cpp`, and
`unittests/Support/{CommandLineTest,MemoryBufferTest,Path,FileOutputBufferTest}.cpp`.

## The cut `Instruction.h:37`

`llvm/IR/Instruction.h` opens `namespace llvm {` at line 29. The query is the
member boundary before `struct AAMDNodes;` (line 37). Between the opening and
the cut there are only forward declarations and no directive. Steps 1 to 6
pass. Step 7 refuses (`ConditionalArmChangesScope`), and `_in` with the
line-29 opening as `outer` refuses the same way: the floor of
`placement_hazards_in` is the start of the file, so the includes on lines
17 to 28 are inside the checked range.

- Options off: 28 blocking hazards. The first is `A5ExternalMacro` for the
  open operand `visibility` in the generated `llvm/Config/abi-breaking.h`
  (`__has_attribute(visibility)`). None of the hazards is in `Instruction.h`.
  All are in headers entered before the cut.
- A5 + A6, and A5 + A6 + A7: the A5 hazards are waived. Every remaining
  blocking hazard is `R2UnstableMacro` in the X-macro tables
  `llvm/IR/Value.def` and `llvm/IR/Metadata.def` (row 0). The first one is the
  mention `HANDLE_GLOBAL_VALUE(Function)` (`Value.def:76`) with chain opener
  `#ifndef HANDLE_GLOBAL_VALUE` (`Value.def:35`). The arm named is that
  chain's untaken implicit `#else`. There is no A5 name set and no A6 receipt.
- None of the nine arms below takes part in this refusal.
- The change on main that narrowed the R4 H3 gap mentions in non-live arms
  does not change it. The blocker is a live R2 mention, not an H3 gap.

Across `Instruction.cpp` under A5 + A6 + A7, 99 of 198 queried `}` positions
are first blocked by `Value.def:35`, 14 by an R1 inactive branch in
`llvm/IR/BasicBlock.h:716` and 6 by `llvm/IR/DebugInfoMetadata.h:270`.

## Row 0: X-macro tables in an enumerator list (`Value.def`, `Metadata.def`)

**Shape.** `Value.h` expands the table twice inside `enum ValueTy {`:

```c++
enum ValueTy {
#define HANDLE_VALUE(Name) Name##Val,
#include "llvm/IR/Value.def"
#define HANDLE_CONSTANT_MARKER(Marker, Constant) Marker = Constant##Val,
#include "llvm/IR/Value.def"
};
```

and the table supplies defaults that forward to the leaf:

```c++
#ifndef HANDLE_GLOBAL_VALUE
#define HANDLE_GLOBAL_VALUE(ValueName) HANDLE_CONSTANT(ValueName)
#endif
#ifndef HANDLE_CONSTANT
#define HANDLE_CONSTANT(ValueName) HANDLE_VALUE(ValueName)
#endif
...
HANDLE_GLOBAL_VALUE(Function)
```

**Rule.** Step 7, R2: every `HANDLE_*` name is *open* (its definedness is
tested by its own `#ifndef`). A5 can waive an open name only if every read
definition is head-neutral and paste-free, or its paste is closed under A7.
The read definition of `HANDLE_GLOBAL_VALUE` reaches `Name##Val` through
the parameters of `HANDLE_CONSTANT` and `HANDLE_VALUE`. The spec excludes
that from A7: "Forwarding a paste argument and calling through a bare alias
both fail". `paste_closure("HANDLE_VALUE")` reports each such site as
`Body { of: "HANDLE_CONSTANT" | ... }` with `Err(ArgumentForwarded)`, and the
same holds for `HANDLE_METADATA_LEAF` / `HANDLE_MDNODE_LEAF` in
`Metadata.def`. Direct calls such as `HANDLE_CONSTANT_MARKER(...)` in the
table close. The hazard therefore maps to `R2UnstableMacro`, not
`A5ExternalMacro`, and no option waives it.

**Minimal repro** (`wp5409.rs`):

```c++
// table.def
#ifndef HANDLE_GLOBAL
#define HANDLE_GLOBAL(N) HANDLE_VALUE(N)
#endif
#ifndef HANDLE_VALUE
#define HANDLE_VALUE(N)
#endif
HANDLE_GLOBAL(Function)
#undef HANDLE_GLOBAL
#undef HANDLE_VALUE
// value.h (guarded)
namespace llvm { class Value { enum ValueTy {
#define HANDLE_VALUE(Name) Name##Val,
#include "table.def"
}; }; }
// unit.cpp
#include "value.h"
namespace llvm { class A; struct AAMDNodes; }   // cut before struct AAMDNodes
```

| table / leaf | off | A5 + A6 | A5 + A6 + A7 |
|---|---|---|---|
| forwarded, `Name##Val,` | R2 refused | R2 refused | R2 refused (`ArgumentForwarded`) |
| direct `HANDLE_VALUE(Function)`, `Name##Val,` | refused | refused | admitted, A5 + A7, products `{FunctionVal}` |
| forwarded, `Name,` | `A5ExternalMacro` refused | admitted, A5 | admitted |

Negative twins, all refused under A5 + A6 + A7: a product that is a scope
keyword (`Name##space` forming `namespace`, `ProductScopeToken`), a product
with a definition in another configuration (`#ifdef ALT` /
`#define FunctionVal } namespace other {`, `ProductHasEntry`), and a pasted
operand with a definition in another configuration (`#define Function x`
under `#ifdef ALT`, `ArgumentIsMacro`).

**Class (b).** The code matches the spec. The forwarding exclusion is sound
and deliberate: an argument that is not an operand of `#` or `##` is fully
macro-replaced before substitution (`[cpp.subst]`). So in another
configuration a forwarded `Function` could expand to `}` before it reaches
the paste. A7 checks products, not forwarded operands.

The fact that makes an answer sound: **every identifier forwarded, through one
or more parameter substitutions, into a `##` operand is a single plain
identifier at the outermost call (the same conditions as a plain product: no
read definition, `#undef`, test, platform definition, `-D`/`-U`, macro-stack
operation, or possibly derived test site), and the caller certifies its
absence across the closed build together with the products.** Then every
expansion of each open `HANDLE_*` name, under its read definition (and under
external definitions, which A5 assumes head-neutral), yields only
`<plain identifier> ,` sequences inside the enumerator braces. That is, it
yields no scope tokens.

Unit-scoped alternative: in the asking unit, the observed expansion of every
table mention lies between the `enum ValueTy {` braces and yields
enumerators only (steps 1 to 6 already establish the brace structure of the
observed text).

## The nine refused arms

In each case below, the arm is **dead in the asking unit** and appears in that
unit's A6 receipt. It is **live in the command the client named as "first
blocking"**. That command either never enters the instance that holds the
cut, or does not certify the cut. So the client's closure, which requires
every command that takes the arm to certify the same edit, cannot close.

### 1. `resource/include/inttypes.h:101`, implicit `#else`

**Charged by:** definition-credit receipts (spec: "Observed table and
definition credit"). A live definition treated as unconditional requires all
non-live siblings of every enclosing non-guard chain. The line-9 condition
`#if !defined(__CLANG_INTTYPES_H) || !defined(_INTTYPES_H)` is not a
confirmed include guard (A4 recognises the single-macro form only), so its
untaken implicit `#else` is charged. Observed in the A6 part of A5 hazards for
open names in SupportTests units: `LLVM_ATTRIBUTE_NOINLINE` / `noinline` in
`CommandLineTest.cpp` and `GTEST_API_` / `visibility` in the gtest headers of
`MemoryBufferTest.cpp` (in 120 and 126 hazard receipts, respectively, across
the queried positions). Those hazards are
`A5Deps::Known(names, Some(arms))`: the A6 arms make the A5 name set
complete. With A5 alone, the same cut (for example `Allocator.h:440` in
`CommandLineTest.cpp`) is admitted, and the name set is reported as
`AssumedExternalMacros::Unknown`.

**Live in** (from the client's record, not re-run here): a command that
re-includes `<inttypes.h>` after both macros are defined
(`lib/Remarks/RemarkLinker.cpp`).

**Class (b).** Fact: the arm is dead in every configuration in which `at` is
live. Each command that takes it either never enters the instance holding
`at`, or certifies the cut itself. A narrower kiln-side fact would also remove
the charge: the compound condition is an include guard of the resource header
(both macros are defined only by the resource header and the system header it
wraps), and A4 is extended to that form.

### 2 to 6. `resource/include/stdarg.h:47,56,61,66,71`, skipped includes in `#ifdef __need_*` arms

**Charged by:** the whole-unit `SkippedInclude` receipt of external
neutrality under A6. In `CommandLineTest.cpp` the name `noinline` is open:
gtest tests it through `GTEST_HAVE_ATTRIBUTE_(noinline)`, which is lexed
after the cut, and A3' makes a test anywhere in the unit license an external
definition. LLVM's `LLVM_ATTRIBUTE_NOINLINE` mentions it before the cut.
`external_macro_neutrality_with_options("LLVM_ATTRIBUTE_NOINLINE", A6)`
returns `HeadNeutral` with 224 `SkippedInclude` and 25 `ConditionalArm`
receipts. Those include all five `__stdarg_*.h` sites, `cdefs.h:142` and
`inttypes.h:101`. The placement hazard (`A5ExternalMacro`, chain
`Compiler.h:246 #if __has_attribute(noinline)`, raised at `Allocator.h:179`)
carries the same set. By the spec, open names with no read definition, and
live user macros whose bodies reference one, "never take the A2' exemption
and retain their A6 `SkippedInclude` receipts". This holds even when the
skipped header resolves and is readable, as these resource headers are. The
receipt is built per command without regard to `at`, so it also lists sites
lexed after the mention.

Minimal shape:

```c++
#include <stdarg.h>                       // __need_* arms skipped
#if __has_attribute(noinline)
#define NOINL __attribute__((noinline))
#endif
namespace n { NOINL void f(); int x; }    // cut before int x
#ifdef noinline                           // later test opens the name
#endif
```

This shape alone is admitted under A5 without receipts. The receipt appears
when the name set can be closed only through A6, as in the real unit.

**Live in** (from the client's record, not re-run here): a command in which a
header defines `__need___va_list` or a similar macro before including
`<stdarg.h>` (`lib/Support/PrettyStackTrace.cpp`).

**Class (b).** Fact, either of:

- (i) the arm is dead in every configuration in which `at` is live, as in
  row 1;
- (ii) per unit: the skipped header's transitive include closure is readable
  and contains no `#define`, `#undef` or macro-stack operation of any name in
  the A5 set. This is the WP-5380 transitive-closure proof, today limited to
  the audited numeric-limit names. Extending it to open names with no read
  definition would remove these receipts, and would also drop sites that lie
  after the last mention in TU order.

### 7. Generated `llvm/IR/Attributes.inc:1`, `#ifdef GET_ATTR_NAMES`

**Charged by:** in `Instruction.cpp` and `Metadata.cpp`, an `R2UnstableMacro`
hazard at the `GET_ATTR_NAMES` chain (raised at its `#endif`, line 130),
waived by A6 alone with this single arm as receipt (in 79 and 85 hazard
receipts across the queried positions). The
instance is the one `Attributes.h:90` includes inside `enum AttrKind {` with
`GET_ATTR_ENUM` defined. If `GET_ATTR_NAMES` were defined there, the arm's
open `ATTRIBUTE_*` X-macro mentions would expand inside the enum. The waiver
is necessary for that instance.

**Live in:** `Attributes.cpp`, which defines `GET_ATTR_NAMES` and includes
`Attributes.inc` again at file scope, after all headers. That command reads
`Instruction.h`, but its own answers refuse: 74 queried positions give
`A6LiveConflict` on this arm, by the rule that an arm live in another
inclusion instance of the same command invalidates the waiver. Many also
refuse through row 0.

**Class (b).** Receipts and the live-conflict rule identify an arm by file and
chain (`WaivedArmTarget` has no instance), so they cannot say "dead in the
instance included at `Attributes.h:90`, live in a later one". Fact: **the
waived arm is dead in the instance included from `Attributes.h:90` in every
configuration in which `at` is live.** That needs instance-qualified receipts
(include-site path) on both sides: in the asking unit's receipt, and in the
live-conflict test of the command that takes the arm in another instance.

### 8. `llvm/Support/FileSystem.h:48`, `#include <sys/stat.h>` in `#ifdef HAVE_SYS_STAT_H`

**Charged by:** not reproduced at any `}` position under `llvm/include` in the
units swept. `CommandLineTest.cpp` includes `llvm/Config/config.h`, so the
include is live there. `MemoryBufferTest.cpp`, `Path.cpp`,
`FileOutputBufferTest.cpp` and the `lib/IR` units do not list it. The
expected route is the same as rows 2 to 6: a skipped `#include` in a user
header always keeps its `SkippedInclude` receipt in a neutrality proof that
needs A6. The client's record does not say which command charged it.

**Live in:** `CommandLineTest.cpp`, which does not enter the instances holding
`lib/IR` cuts.

**Class (b).** Fact (i) of rows 2 to 6. Fact (ii) applies only if
`<sys/stat.h>` is readable and its closure defines none of the A5 names.

### 9. `sys/cdefs.h:142` (glibc), `#else` of `#ifdef __cplusplus`

**Charged by:** definition-credit receipts, as in row 1. The arm is a non-live
sibling of the chain that encloses the live C++ definitions of
`__BEGIN_DECLS` / `__END_DECLS`. Seen in the `GTEST_API_` / `visibility`
hazards of the gtest headers (68 receipt entries per hazard; 126 hazards
across the queried positions of `MemoryBufferTest.cpp`), and in the `LLVM_ATTRIBUTE_NOINLINE` neutrality
receipt of `CommandLineTest.cpp`.

**Live in:** C commands only (`regcomp.c`). No C command enters a C++ header
instance that holds a cut in `namespace llvm`.

**Class (b).** Fact: no command that takes the arm has `at` live. In a C
command, `at` is never live.

## What the contract asks of the caller

Step 7 is defined over "every configuration `C'` where `at` is live". The A6
caller obligation reads: every listed waived arm is "either observed as live
in another compile command that certifies the same edit or confirmed dead
across the caller's target configurations". For rows 1, 2 to 6, 8 and 9, the
commands that take the arm never have `at` live. A command that never enters
the cut's instance is not one of the `C'`, so it cannot falsify the waiver.
Stating the obligation over the target configurations **in which `at` is
live** is enough for the step-7 proof. This would close those six arms on the
caller side with no change in kiln. Row 7 also needs instance-qualified
receipts, and row 0 needs the A7 forwarding extension or a unit-scoped
answer.

## Follow-up items (larger than a local fix)

1. **A6 obligation wording.** Quantify the caller obligation over the
   configurations in which `at` is live, matching step 7 (rows 1 to 6, 8
   and 9).
2. **A7 forwarding.** Close a paste site whose argument is forwarded through
   parameters when the outermost argument is a single plain identifier; add
   the forwarded identifiers to `assumed_paste_products` (row 0). Not checked
   yet: `Value.def` also has a skipped redefinition of
   `HANDLE_CONSTANT_EXCLUDE_LLVM_C_API` under `#if LLVM_C_API`, and a
   conditional definition stays unstable for H3, so it may become the next
   blocker.
3. **Instance-qualified A6 receipts and live-conflict test** (row 7).
4. **Readable-closure proof for open names with no read definition**, and
   bounding neutrality receipts to sites before the last mention in TU order
   (rows 2 to 6 and 8).
5. **Compound include guards** of the form
   `#if !defined(A) || !defined(B)` in A4 (row 1).
6. **Unit-scoped answer** from the asking unit's observed preprocessing
   (steps 1 to 6 only), which removes every row of this note for a caller
   that certifies each command separately.
