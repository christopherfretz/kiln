# Placement step 7 on observed configurations: diagnosis

This note diagnoses why `placement_admissible` refuses, or certifies only with
waived-arm receipts, member boundaries of `namespace llvm` in LLVM 19.1.7
headers, as seen by a refactoring client that runs one query per compile
command and closes the A6 receipts over all commands of a closed build
(reduced from real code). It classifies each cause:

- **(a)** kiln refuses where the current spec admits (a bug);
- **(b)** correct under the current per-command contract, but a sound answer
  exists when the caller obligation is scoped to the configurations in which
  `at` is live; the exact fact that makes it sound is stated;
- **(b-instance)** correct under the current contract, and the rewording in
  (b) is not enough: a command that has `at` live also takes the arm, but
  only in an inclusion instance of the arm's file entered after `at`. A
  sound answer needs receipts qualified by instance, or bounded to the sites
  lexed before `at`, on both sides of the A6 closure;
- **(c)** correct under either contract;
- **unclassified**: not reproduced.

No case is (a). Nothing in kiln's behaviour changes. The tests in
`crates/kiln_driver/tests/placement/wp5409.rs` pin row 0 and give a reduced
repro of rows 1 to 7 and 9, each at `-fclang-compat=19` and `=22`.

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

For each refused arm, the command that takes it was then re-run as
`clang++-19 -fsyntax-only -H` (`clang-19` for the C unit), with its
compile-command flags and kiln's resource directory, to find where it enters
the header holding the cut and where it takes the arm. "Row N" in an -H
reference below is the N-th header in that output. The trace with clang's own
resource directory lists the same headers.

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

Since WP-5434 the first row is admitted under A5 + A6 + A7 too: a call of a forwarder closes per
call, and the receipt is `{Function, FunctionVal}` (the forwarded identifier and the product). The
body site in `HANDLE_GLOBAL` still reports `ArgumentForwarded`.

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
blocking"**, so the client's closure cannot close: that closure requires every
command that takes the arm to certify the same edit. The question for each row
is whether that command has `at` live, and if it does, whether it takes the
arm before or after `at`.

Cuts used below:

- **cut A**: the member boundary before the `}` at `llvm/Support/Allocator.h:440`,
  asked by `CommandLineTest.cpp`. Its A6 receipt holds rows 1 to 6 and 9.
- **cut R**: member boundaries in `llvm/Support/raw_ostream.h` (for example
  line 46), asked by the same unit, with the same `noinline` receipt.
- **cut I**: the client's `Instruction.h:37`. No unit that takes rows 1 to 6,
  8 or 9 enters `Instruction.h`, according to the -H traces below.

| row | arm | cut | command that takes it | enters the cut's instance before the arm (-H rows) | r1 class | class now |
|---|---|---|---|---|---|---|
| 1 | resource `inttypes.h:101`, implicit `#else` | A | `RemarkLinker.cpp` | yes: `Allocator.h` at 411; arm taken at 450 | (b) | (b-instance) |
| 2-6 | resource `stdarg.h:47,56,61,66,71` | A | `PrettyStackTrace.cpp` | no: never enters `Allocator.h`; arms taken at 370 | (b) | (b) |
| 2-6 | same | R | `PrettyStackTrace.cpp` | yes: `raw_ostream.h` at 342; arms taken at 370 | (b) | (b-instance) |
| 7 | `Attributes.inc:1`, `#ifdef GET_ATTR_NAMES` | I | `Attributes.cpp` | yes: `Instruction.h` at 515; arm taken at 687 | (b) | (b-instance) |
| 8 | `FileSystem.h:48`, `#include <sys/stat.h>` | not reproduced | `CommandLineTest.cpp` | `Allocator.h` at 414; arm taken at 474, in the only instance | (b) | unclassified |
| 9 | glibc `sys/cdefs.h:142`, `#else` | A | `regcomp.c` (C) | no: never enters a header that contains `namespace` | (b) | (b) |

Every "Live in" line below was checked with -H on the client's compile command,
with LLVM paths substituted. The r1 note had taken them from the client's
record.

### 1. `resource/include/inttypes.h:101`, implicit `#else`

**Charged by:** definition-credit receipts (spec: "Observed table and
definition credit"). A live definition treated as unconditional requires all
non-live siblings of every enclosing non-guard chain, including implicit
alternatives and the includer path. The line-9 condition
`#if !defined(__CLANG_INTTYPES_H) || !defined(_INTTYPES_H)` is not a
confirmed include guard (A4 recognises the single-macro form only), so its
untaken implicit `#else` is charged. Observed in the A6 part of A5 hazards for
open names in SupportTests units: `LLVM_ATTRIBUTE_NOINLINE` / `noinline` in
`CommandLineTest.cpp` (cut A) and `GTEST_API_` / `visibility` in the gtest
headers of `MemoryBufferTest.cpp` (in 120 and 126 hazard receipts,
respectively, across the queried positions). Those hazards are
`A5Deps::Known(names, Some(arms))`: the A6 arms make the A5 name set
complete. With A5 alone, the same cut is admitted, and the name set is
reported as `AssumedExternalMacros::Unknown`.

**Live in** (-H verified): `lib/Remarks/RemarkLinker.cpp`. It enters
`Allocator.h` at row 411 (through `Remarks/RemarkStringTable.h`), so cut A
is live there. It enters `inttypes.h` twice. At row 7 (through
`llvm-c/DataTypes.h`) neither macro is defined yet and the arm is dead. At row
450 (through `Object/ObjectFile.h`, `Object/SymbolicFile.h` and libstdc++
`<cinttypes>`) both macros are defined and the implicit `#else` is taken.

**Class (b-instance).** The r1 claim that this command never has `at` live
was wrong. The command that takes the arm has cut A live and takes the arm in
a later instance of the same file. The spec says "A conflicting live arm in
another instance therefore invalidates this proof", and the receipt names
the arm by file and chain only, so rewording the obligation does not close
it. Fact: **the arm is dead in every instance of `inttypes.h` entered before
`at`, in every configuration in which `at` is live.** Two kiln-side changes
would carry that fact: instance-qualified receipts with a matching
live-conflict test (as for row 7), or receipts bounded to the sites before
`at`. A narrower change would remove the charge altogether: the compound
condition is an include guard of the resource header (both macros are
defined only by the resource header and the system header it wraps), and A4
could be extended to that form.

**Reduced repro:** `row1_compound_guard_implicit_else_is_charged_for_one_instance`.
A header guarded by `#if !defined(CT_A) || !defined(CT_B)` includes the header
that defines `NOINL` (selected by `__has_attribute(noinline)`), and a later
header opens `noinline`. Under A5 + A6 the receipt of the `A5ExternalMacro`
hazard and the evidence both cite `ct.h` "implicit #else". The twin enters
`ct.h` again after `at` with both macros defined. In that one command kiln
drops the whole definition-credit proof: A5 alone waives the hazard, the A5
name set is `AssumedExternalMacros::Unknown`, and no arm is cited. The client's closure,
which joins receipts across commands, has no such distinction.

### 2 to 6. `resource/include/stdarg.h:47,56,61,66,71`, skipped includes taken by a plain `<stdarg.h>`

**Which arms these are.** Line 47 is `#include <__stdarg_header_macro.h>` in
the `#if !defined(__need___va_list) && !defined(__need_va_list) && ...` arm
(line 32). Lines 56, 61, 66 and 71 include `__stdarg_va_list.h`,
`__stdarg_va_arg.h`, `__stdarg___va_copy.h` and `__stdarg_va_copy.h` in the
`#ifdef __need_va_list`, `__need_va_arg`, `__need___va_copy` and
`__need_va_copy` arms. A plain `<stdarg.h>` or `<cstdarg>`, with no
`__need_*` macro defined, takes all five: the line-32 arm defines every
`__need_*` macro (`__need_va_copy` for C++11 and later). glibc's `<wchar.h>`
and `<stdio.h>` define only `__need___va_list`, so they take the line-51 arm
(`__stdarg___gnuc_va_list.h`) and skip the five. The r1 note had this the
wrong way round: it said the arms were live where a header defines
`__need___va_list`.

**Charged by:** the whole-unit `SkippedInclude` receipt of external
neutrality under A6. In `CommandLineTest.cpp`, `<stdarg.h>` is entered only
through glibc (-H rows 184 and 228, both with `__need___va_list`), so the five
arms are skipped. The name `noinline` is open: gtest tests it through
`GTEST_HAVE_ATTRIBUTE_(noinline)`, which is lexed after the cut, and A3' makes
a test anywhere in the unit license an external definition. LLVM's
`LLVM_ATTRIBUTE_NOINLINE` mentions it before the cut.
`external_macro_neutrality_with_options("LLVM_ATTRIBUTE_NOINLINE", A6)`
returns `HeadNeutral` with 224 `SkippedInclude` and 25 `ConditionalArm`
receipts, including all five `__stdarg_*.h` sites, `cdefs.h:142` and
`inttypes.h:101`. The placement hazard (`A5ExternalMacro`, chain
`Compiler.h:246 #if __has_attribute(noinline)`, raised at `Allocator.h:179`)
carries the same set at cut A and at cut R. By the spec, open names with no
read definition, and live user macros whose bodies reference one, "never take
the A2' exemption and retain their A6 `SkippedInclude` receipts". This holds
even when the skipped header resolves and is readable, as these resource
headers are.

**Live in** (-H verified): `lib/Support/PrettyStackTrace.cpp`, through its own
`#include <cstdarg>` (source line 29, -H rows 369 and 370). Its earlier
`<stdarg.h>` instances (rows 208 and 283, from glibc) take only line 51. Before
row 370 it enters `Compiler.h` (row 3, no `namespace`) and `raw_ostream.h`
(row 342), but never `Allocator.h`. The gtest library unit `gtest-all.cc`
(from the LLVM build tree's compile commands; not checked whether the client's
run includes it) has the same pattern. It enters `raw_ostream.h` at row 355
and takes the arms through the plain `<stdarg.h>` of `gtest-death-test.cc`
(row 569), and it never enters `Allocator.h`. In LLVM 19.1.7's `include/`,
`lib/Support` and `unittests/Support`, no other file includes `<cstdarg>` or
`<stdarg.h>` plainly.

**Class: depends on the cut.**

- Cut A, and any cut in a header the arm-taking commands never enter:
  **(b)**. Fact: no command that takes the arms has `at` live. Rewording the
  obligation to the configurations in which `at` is live closes it.
- Cut R, and any cut in a header entered before the plain `<stdarg.h>`:
  **(b-instance)**. The command has `at` live and takes the arms only in a
  later `<stdarg.h>` instance. Fact: **the arms are dead in every
  `<stdarg.h>` instance entered before `at`, in every configuration in which
  `at` is live.** This needs instance-qualified or position-bounded receipts,
  as for row 1.
- A per-unit fact would remove these receipts at every cut: the skipped
  header's transitive include closure is readable and contains no
  `#define`, `#undef` or macro-stack operation of any name in the A5 set.
  This is the WP-5380 transitive-closure proof, today limited to the audited
  numeric-limit names.

**Reduced repro:** `rows2_6_plain_stdarg_includes_are_charged_for_an_open_name`.
The unit defines `__need___va_list`, includes `<stdarg.h>` (kiln's resource
header), mentions `NOINL` before `at`, and opens `noinline` after `at`. Under
A5 + A6 the `A5ExternalMacro` hazard is waived by A5 and A6. Its receipt, and
the evidence, cite lines 47, 56, 61, 66 and 71, and not the live line 51.
They also cite line 28, the never-taken `__MVS__` arm, whose include has the
same text as line 47; the test therefore keys entries by line, found from the
resource header's text. The twin adds a plain `<stdarg.h>` after `at`. That
command takes the five arms, and kiln then leaves them out of its own
receipt, while line 28 stays.

### 7. Generated `llvm/IR/Attributes.inc:1`, `#ifdef GET_ATTR_NAMES`

**Charged by:** in `Instruction.cpp` and `Metadata.cpp`, an `R2UnstableMacro`
hazard at the `GET_ATTR_NAMES` chain (raised at its `#endif`, line 130),
waived by A6 alone with this single arm as receipt (in 79 and 85 hazard
receipts across the queried positions). The
instance is the one `Attributes.h:90` includes inside `enum AttrKind {` with
`GET_ATTR_ENUM` defined. If `GET_ATTR_NAMES` were defined there, the arm's
open `ATTRIBUTE_*` X-macro mentions would expand inside the enum. The waiver
is necessary for that instance.

**Live in** (-H verified): `lib/IR/Attributes.cpp`. It enters `Attributes.inc`
at row 410 (from `Attributes.h`, inside the enum, arm dead) and `Instruction.h`
at row 515 (cut I is live). Then it includes `Attributes.inc` again from the
main file, after all headers (rows 687 to 693), with `GET_ATTR_NAMES` defined
at source lines 305, 314, 328 and 2373. That command's own answers refuse: 74
queried positions give `A6LiveConflict` on this arm, by the rule that an arm
live in another inclusion instance of the same command invalidates the
waiver. Many also refuse through row 0.

**Class (b-instance)**, unchanged in substance. Receipts and the live-conflict
rule identify an arm by file and chain (`WaivedArmTarget` has no instance), so
they cannot say "dead in the instance included at `Attributes.h:90`, live in
a later one". Fact: **the waived arm is dead in the instance included from
`Attributes.h:90` in every configuration in which `at` is live.** That needs
instance-qualified receipts (include-site path) on both sides: in the asking
unit's receipt, and in the live-conflict test of the command that takes the
arm in another instance.

**Reduced repro:** `row7_table_selector_taken_in_a_later_instance_is_a_live_conflict`.
A table file selected by `#ifdef GET_NAMES` / `#ifdef GET_ENUM` is included
once inside an enum. Under A6 alone the cut after the enum is admitted, and
the evidence cites `tbl.inc` "#ifdef GET_NAMES". The twin defines `GET_NAMES`
and includes the table again after `at`. The same cut is then refused with
`A6LiveConflict` at `tbl.inc`. (The reduced table raises `A5ExternalMacro`,
not `R2UnstableMacro`. The waiver and the conflict are the same.)

### 8. `llvm/Support/FileSystem.h:48`, `#include <sys/stat.h>` in `#ifdef HAVE_SYS_STAT_H`

**UNCLASSIFIED.** Not reproduced: no `}` position under `llvm/include` in the
units swept charges this arm. `MemoryBufferTest.cpp`, `Path.cpp`,
`FileOutputBufferTest.cpp` and the `lib/IR` units do not list it. The client's
record does not say which unit or cut charged it.

**Live in** (-H verified): `unittests/Support/CommandLineTest.cpp`, which
includes `llvm/Config/config.h`. It enters `Allocator.h` at row 414 and
`FileSystem.h` at row 431, and takes the include in that only instance
(`sys/stat.h` at row 474). So if the charging cut lies in a header that
`CommandLineTest.cpp` enters, that command has `at` live and the arm live in
the same instance. Neither rewording nor instance-qualified receipts would
help then. Only that command certifying the same edit closes it, which is
what the obligation already asks. Classifying this row needs the charging
unit and cut.

### 9. `sys/cdefs.h:142` (glibc), `#else` of `#ifdef __cplusplus`

**Charged by:** definition-credit receipts, as in row 1. The arm is a non-live
sibling of the chain that encloses the live C++ definitions of
`__BEGIN_DECLS` / `__END_DECLS`. Seen in the `GTEST_API_` / `visibility`
hazards of the gtest headers (68 receipt entries per hazard; 126 hazards
across the queried positions of `MemoryBufferTest.cpp`), and in the
`noinline` hazard of `CommandLineTest.cpp` at cut A.

**Live in** (-H verified): `lib/Support/regcomp.c`, a C unit. It reads
`cdefs.h` at row 7. The only LLVM headers it reads are `Support/Compiler.h`,
`Config/config.h`, `Config/llvm-config.h` and the `lib/Support` headers
`regex2.h`, `regex_impl.h` and `regutils.h`. None of them contains
`namespace`, so no namespace cut is live in it.

**Class (b)**, unchanged. Fact: no command that takes the arm has `at` live.

**Reduced repro:** `row9_cplusplus_else_is_charged_in_cpp`. A header with the
`cdefs.h` shape (`#ifdef __cplusplus` / `#define CD_BEGIN extern "C" {` /
`#else` / `#define CD_BEGIN`) wraps a `NOINL` declaration before a namespace
cut. Under A5 + A6, the `R1InactiveBranch` hazards of the `CD_BEGIN` and
`CD_END` mentions are waived by A6. Their receipts and the evidence cite the
`#else` and its skipped `CD_BEGIN` definition. In the LLVM unit, the same arm
comes in through the `noinline` A5 hazard's receipt rather than an R1 hazard.
The repro pins the arm shape and the fact that a C++ command cites it. A C
command takes it, but has no namespace cut.

## What the contract asks of the caller

Step 7 is defined over "every configuration `C'` where `at` is live". The A6
caller obligation reads: every listed waived arm is "either observed as live
in another compile command that certifies the same edit or confirmed dead
across the caller's target configurations". Stating the obligation over the
target configurations **in which `at` is live** closes only the cases where
the command that takes the arm never has `at` live:

- row 9, at every cut;
- rows 2 to 6, at cuts in headers the arm-taking commands never enter (cut A
  is one; the -H checks cover `PrettyStackTrace.cpp` and `gtest-all.cc`).

It does not close:

- row 1, any of rows 2 to 6 at cuts entered before the plain `<stdarg.h>`
  (cut R), or row 7. The command that takes the arm has `at` live and takes
  the arm in a later instance of the arm's file. These need receipts and a
  live-conflict test that are qualified by instance or bounded to the sites
  before `at`.
- row 8, which is unclassified.

The r1 note claimed that the rewording would close six of the nine arms. That
claim was wrong. With the -H evidence, the rewording closes one arm at every
cut (row 9) and five more at some cuts only (rows 2 to 6). Row 0 still needs
the A7 forwarding extension or a unit-scoped answer. The client's cut I is
affected only by rows 0 and 7: no command that takes rows 1 to 6, 8 or 9
enters `Instruction.h`.

## Follow-up items (larger than a local fix)

1. **A6 obligation wording.** Quantify the caller obligation over the
   configurations in which `at` is live, matching step 7 (row 9; rows 2 to 6
   at cuts their arm-taking commands never enter).
2. **A7 forwarding.** Close a paste site whose argument is forwarded through
   parameters when the outermost argument is a single plain identifier; add
   the forwarded identifiers to `assumed_paste_products` (row 0). Not checked
   yet: `Value.def` also has a skipped redefinition of
   `HANDLE_CONSTANT_EXCLUDE_LLVM_C_API` under `#if LLVM_C_API`, and a
   conditional definition stays unstable for H3, so it may become the next
   blocker.
3. **Instance-qualified or position-bounded A6 receipts and live-conflict
   test** (rows 1 and 7; rows 2 to 6 at cuts entered before the plain
   `<stdarg.h>`). Within one command kiln already handles a later instance
   that takes the arm, in two different ways. For rows 2 to 6 (the
   whole-unit `SkippedInclude` receipt) it leaves just those includes out of
   the receipt and still relies on A6. For row 1 (a definition credit) it
   drops the whole definition-credit proof: A5 alone waives the hazard, the
   A5 name set is `AssumedExternalMacros::Unknown`, and no arm is cited.
   Both are pinned by the twins. The closure across commands can do neither
   without the instance or position in the receipt.
4. **Readable-closure proof for open names with no read definition** (rows 2
   to 6 at every cut, possibly row 8).
5. **Compound include guards** of the form
   `#if !defined(A) || !defined(B)` in A4 (row 1, at every cut).
6. **Unit-scoped answer** from the asking unit's observed preprocessing
   (steps 1 to 6 only), which removes every row of this note for a caller
   that certifies each command separately.
7. **Row 8:** identify the unit and cut that charge it, from the client's
   per-unit evidence (not kept in its store).
