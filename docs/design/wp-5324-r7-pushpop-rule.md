# WP-5324 external macro neutrality: design review R7 (push/pop pragma rule)

Read-only review at kiln `ae8433ac44e3`. Nothing was built and kiln was not run: every
statement about kiln's behaviour comes from reading the code and the spec, and every
statement about C++ behaviour was checked with `clang++-19` and `clang++-22 -std=c++17 -E`

## Verdict

1. **The proposed R7 rule is not sound as stated**, with or without the "every `##` macro
   joins C" clause. Five independent holes, each confirmed in clang (section 1).
2. **The blanket `##` clause cannot be narrowed on the definition side.** The dangerous
   paste macros are exactly the fully open ones (`a ## b`), and those are the standard
   helpers (`__CONCAT`, `_GLIBCXX_CONCAT`, `GTEST_CONCAT_TOKEN_`). Any sound bound has to
   look at the tokens available where a macro is invoked.
3. **Recommended replacement: key the rule to the operation name, not to wrappers.** A
   push or pop needs the token `push_macro` or `pop_macro`. That token is either spelled
   in read text or assembled from two or more identifier fragments, and the fragments can
   only come from replacement lists or from the tokens of one call site. This needs no
   W0, no closure C, no `##` clause and no per-argument analysis. It closes all round-6
   survivors and all five new holes.
4. **Measured cost of the replacement: zero added receipts and zero refusals** on the
   LLVM 19 YAMLIOTest TU, a libstdc++ `<bits/stdc++.h>` + `<execution>` TU and a 30-header
   glibc C TU. The proposed rule without the `##` clause adds 11, 16 and 1 receipted arms
   on the same three TUs, none of which is needed for soundness.
5. **One known precision loss:** a unit with a live paren-unbalanced macro body falls back
   to a per-file test. glibc, libstdc++, LLVM and googletest have none (0 of 17,719
   `#define`s); Boost has them in `boost/config/workaround.hpp`, so Boost units are
   likely to answer Unknown. Decision for you in section 3.6.

## 1. Soundness of the proposed rule (question 1)

### 1.1 The cases you listed

| Case | Proposed rule | Why |
|---|---|---|
| Object-like macro ending in a C member, `(` from following tokens (`#define OPEN PRAG`, `OPEN (..)`) | sound | `OPEN` names `PRAG`, so it is in C; the arm names `OPEN` |
| `OPEN (` across lines | sound | same; Fact F only stops at a directive line |
| C member passed as an argument through another macro (`APPLY(PRAG, x)`) | sound | the arm text names `PRAG` |
| `__VA_ARGS__` forwarding | sound | the forwarded name is spelled in the arm |
| Wrapper defined after the arm | sound only if C is computed order-free over every read definition | state this in the rule |
| `_Pragma` with a constant operand in a macro body | sound, needs no C membership | the literal is handled by where it is written |
| `#pragma` directly in a skipped arm | sound | existing literal receipt |
| `#include` in a skipped arm, target never read | sound | `SkippedInclude` receipt |
| `#include` in a skipped arm, target already entered elsewhere | **hole** | see H5 below |
| Paste-formed wrapper name (`CATP(PR,AG)(..)`, e5b) | hole without the `##` clause | arm names only `CATP` |

### 1.2 Holes

All five were reproduced: the default configuration leaves `M` alone, `-DFOO` rebinds it,
both with zero diagnostics.

- **H1. Latent live text.** The rule looks only at skipped arms. Live text can carry the
  whole pragma and stay inert in this run.
  - `cl/t12.cpp`: live `d(PRAG(CATP(push,_macro)("M")))`, with `#ifndef FOO` /
    `#define d(x) 0` / `#endif`. There is no skipped arm at all. With `-DFOO` the
    definition of `d` drops out and the argument runs.
  - `cl/t11.cpp`: live `PRAG(push_macro(TARGET))`; the arm only does `#undef TARGET` /
    `#define TARGET "M"` and names no C member.
  - `cl2/e6.cpp`, `cl2/e6b.cpp`: wrapper empty in this run, real in the `FOO` arm, invoked
    live. The arm names no C member (it defines one, so "defines a C member" catches this
    pair, but not t12 or t11).
  - `cl2/tA.cpp`: a skipped arm that lies inside the parentheses of a live `ID( ... )`.
- **H2. The operation name formed without `##`.** `cl/t1.cpp`:
  `PRAG(ID(push_)macro("M"))`. Stringification joins adjacent tokens that have no
  whitespace between them. No paste, no spelled `push_macro`.
- **H3. Directive lines are expansion contexts.** `_Pragma` runs inside `#if` and `#elif`
  expressions (`cl/t2.cpp`, `cl/t2b.cpp`), inside a computed `#include` line
  (`cl2/tR.cpp`) and inside another pragma's line (`cl2/tQ.cpp`,
  `#pragma message(PRAG(..) "hi")`). An `#elif` this run never evaluated lies in no
  skipped arm (`cl2/t2c.cpp`, `cl2/t2d.cpp`), so no arm receipt can cover it.
- **H4. Spellings the literal scan misses.**
  - Line splices inside the string: `"pu\<newline>sh_ma\<newline>cro(\"M\")"`
    (`cl/t5.cpp`), and the same in a raw string (`cl/t6.cpp`). In
    `classify_pragma_string_target` the prefilter is
    `raw.contains("macro") || ...`; the spliced text contains neither `macro` nor `push`,
    so it returns `None`. From reading the code only: this looks like a fail-open in R6
    today. Please have the implementer run t5 and t6 first.
  - A universal character name: `PRAG(push_macro("M"))` pushes `M` (`cl/t7.cpp`).
  - `scan_skipped_directive_pragmas` handles only `pragma` and `define` lines, so
    spelled operations on `#if`, `#elif`, `#include` and `#line` lines in a skipped arm
    are not scanned (from reading the code).
- **H5. Re-entry of a read file.** `cl2/tI.cpp`: `h.def` contains
  `OPX(push_macro("M"))`. It is entered live while `OPX` is empty. Later live text
  defines `OPX(x) PRAG(x)`, and a skipped arm holds only `#include "h.def"`. The arm
  names nothing, and the include is not an unread `SkippedInclude` because the file was
  read. With `-DFOO` the push runs.
- **H6. Paren-unbalanced bodies** (`cl2/tB2.cpp`): `#define OPENPC PRAG(CATP(` makes a
  macro swallow source tokens that sit in a group headed by `sizeof`. Any rule that
  reasons about "the argument of an invocation" needs every read replacement list to be
  paren-balanced, or a fallback.

Not holes: `#define PM push_macro` + `#pragma PM("M")` does not push (`cl/t3.cpp`, the
pragma name is not expanded); adjacent string literals are not joined for `_Pragma`
(`cl/t4.cpp`); `_Pragma("push_macro")` without a target and a string whose first token is
not the operation are errors or no-ops (`cl2/tT.cpp`, `cl2/tV.cpp`, `cl2/tX.cpp`); an
escape in the target string (`"\x4d"`) does not name `M` (`cl2/tN.cpp`, `cl2/tN2.cpp`).

## 2. Precision on real Linux TUs (question 2)

Three TUs, all `aarch64`, clang 19:

| TU | headers | `#define`s | W0 | C, naming only | arms the proposed rule receipts (no `##` clause) |
|---|---|---|---|---|---|
| LLVM 19 `YAMLIOTest.cpp`, `-std=c++17` | 474 | 6,908 | 3 | 23 | 11 |
| `<bits/stdc++.h>` + `<execution>`, `-std=c++17` | 477 | 5,691 | 2 | 20 | 16 |
| 30 glibc headers, `-std=c17`, `_GNU_SOURCE` | 211 | 5,120 | 1 | 3 | 1 |

W0 matches your numbers (`GMOCK_INTERNAL_WARNING_CLANG`, `_PSTL_PRAGMA`,
`__glibc_macro_warning1`). Arm liveness comes from `clang -E -dD`.

**The receipted arms** (outermost skipped arm that names, defines or undefines a C
member):

- `sys/cdefs.h:810-812`, the `#else` of
  `#if __GNUC_PREREQ (4,8) || __glibc_clang_prereq (3,5)`:
  `# define __glibc_macro_warning(msg)`. In every Linux TU, C and C++.
- `pstl/pstl_config.h`, 10 arms, in every libstdc++ C++17 TU: lines 33-35 (`_MSC_VER`),
  69-73 and 73-77 (the `#elif` and `#else` of the SIMD block), 79-81, 85-90, 135-137,
  141-144, 159-161, 166-168 (`__INTEL_COMPILER`, `_PSTL_EARLYEXIT_PRESENT`,
  `_PSTL_MONOTONIC_PRESENT`, `PSTL_USE_NONTEMPORAL_STORES`), 180-183
  (`_PSTL_USAGE_WARNINGS`).
- With `<execution>`: `pstl/parallel_backend.h:31-33` and four
  `_PSTL_EARLYEXIT_PRESENT` arms in `pstl/unseq_backend_simd.h` (64, 104, 164, 386).

**Are W0 members invoked in skipped arms in the YAML TU? No.** All 11 hits are
definitions (`#define` of a C member, or a body naming one). No skipped arm has a C
member in running text. The gmock wrapper is defined empty at line 99 and redefined
under `#if defined(__clang__)`, which is live. The five running-text invocations only
appear once `<execution>` is included, and they pass constants
(`_PSTL_PRAGMA_MESSAGE("...")`, `_PSTL_PRAGMA_SIMD_EARLYEXIT`).

**`__glibc_macro_warning` callers** in `/usr/include`: 10, all of the shape
`__glibc_macro_warning ("X is deprecated")` inside a `#define` body (`signal.h:169`,
`netdb.h` x4, `resolv.h` x5). None passes anything but a string.
**`__CONCAT` / `__STRING`**: defined at `sys/cdefs.h:131-132`; they are the fully open
helpers behind the explosion you measured (612 macros).

All 11 to 16 arms are compiler-keyed and should close across clang and gcc commands, but
they are pure cost: under the replacement rule none of them is receipted, because none
spells or can assemble an operation name.

## 3. The narrow sound replacement (question 3)

### 3.1 Why not narrow the `##` clause per macro

"A paste matters only if its result can spell a C member, `_Pragma` or an operation
name, bounded by its literal operand fragments" fails on `#define CATP(a,b) a##b`: both
operands are parameters, so the paste is open, so every user of every open paste helper
joins C. That is the same explosion. The information that bounds an open paste is at the
call: which tokens are handed to it.

Your second suggestion (an open paste must be invoked with a capable argument) is the
right direction. Taken to its end it no longer needs the paste macro, the wrapper or C
at all.

### 3.2 The lemma

A push or pop of any macro needs the pragma-name token `push_macro` or `pop_macro`.
clang does not macro-expand the pragma name (t3). So in any configuration that token is

- **spelled**: an identifier token, or inside one string literal that becomes the whole
  `_Pragma` operand (literals cannot be joined, t4), or
- **formed** from two or more identifier tokens, each a proper substring of the name,
  joined by `##` or by whitespace-free adjacency under `#` (t1). Every fragment is a
  token somebody wrote: in a replacement list, or in the argument tokens of the
  top-level expansion that does the joining.

A fragment cannot come from a pp-number (the names have no digits), from a string
(stringifying keeps the quotes), or from a parameter name (it is replaced by its
argument). Characters outside this model are named in rule O1(c) and in the boundaries.

Which source tokens can be arguments of one expansion? With paren-balanced replacement
lists, only the tokens inside a raw parenthesis group whose head is a possible macro
name, plus groups chained directly after it (`F(a)(b)`, `GETP()(..)`). That is the head
notion Rule S already computes. Tokens outside such groups can never be arguments.

### 3.3 The rule in words

- **Spelled operation names** are handled by where they are written. In a skipped arm:
  receipt (as today, extended to all directive lines). In a live body, on the command
  line, or inside a live call site in non-strict form: refuse. Live text that is not
  inside any call site cannot be an argument and is ignored.
- **Formed operation names**: collect the operation-name fragments of all replacement
  lists (`B`) and of each call site (`P_S`). If `B ∪ P_S` can be segmented into an
  operation name, the site is a hazard: receipt its skipped arm, or Unknown if it is
  live.

Round-6 survivors under this rule: e1, e1b, e2b (fragment `_macro` in the live body,
`push` at the skipped site) receipt the arm. e5b, e5c (chained groups) receipt. e3, e5d,
e8, e8b receipt. e6 is a live site, so Unknown.

### 3.4 Measurements

Simulated with `scripts/sites2.py` (all read text, live and skipped, macro-capable heads
= every name with a `#define` or mentioned in a conditional):

| TU | call sites | directive sites | fragments in bodies (`B*`) | `B*` alone forms a name | hazard sites |
|---|---|---|---|---|---|
| YAML | 6,575 | 5,695 | `_ h m u pop push` | no | 0 |
| libstdc++ | 6,320 | 5,930 | `h m u` | no | 0 |
| glibc C | 1,353 | 1,298 | `u` | no | 0 |

- Wider scan (`scripts/sites3.py`, googletest fragment set as the worst case): 11,953
  files of LLVM, Clang, lld, libc++ and compiler-rt, 246,714 sites: 0 hazards.
- Upper bound treating every identifier-headed group as a site: 12,967 files,
  1,942,048 groups: 5 hits, all of them raw-string test snippets or an `if (`, none a
  macro call.
- The site scan is needed for few files. A file can host a hazard only if `B*` plus the
  fragments among its own identifiers form a name: 3 of 475 files in the YAML TU, 0 in
  the other two. That per-file fragment mask does not depend on the unit and can be
  cached.

A global gate ("the unit never spells the fragments") does not work: with single-letter
identifiers the whole unit can always be segmented. The gate has to be per site.

### 3.5 Where it can refuse

A live call site refuses when its tokens plus the live body fragments form a name. With
the googletest set (`_` from gmock, `m u h` from libstdc++ and glibc) that needs `push`
or `pop` plus `macro` or `a c r o` in one macro call. `push` and `pop` exist only in the
`_MSC_VER` arm of `gtest-port.h`, which is why rule O2 separates live body fragments
from skipped ones: such a site costs a receipt of that arm, not an Unknown. Without that
split, a gmock test with `EXPECT_EQ(macro, x)` would answer Unknown for every macro.

### 3.6 Decision for you: paren-unbalanced bodies

The site model needs paren-balanced replacement lists (H6). Options when a **live**
definition is unbalanced:

- **(a) Per-file fallback (in the rule text below).** The whole file is one site. Sound,
  simple. Boost units will mostly answer Unknown, because
  `boost/config/workaround.hpp` defines `BOOST_OPEN_PAREN (` and Boost bodies carry
  `_ a c m o p s push pop`.
- **(b) Scope the fallback to files that name an unbalanced macro or its naming
  closure.** More precise, but paste-formed names of such macros then need their own
  bound. I would not put this in R7.

I recommend (a) now and (b) only if a unit you care about hits it. An unbalanced
definition in a skipped arm is cheap either way: receipt that arm.

### 3.7 Alternative if you want to keep the closure

Keep W0 and the naming closure C, drop the `##` clause, and add: a call site whose
tokens plus body fragments can form a C member name, `_Pragma` or `__pragma` is treated
as naming C; live sites that name or can form a C member refuse unless their recorded
expansion is the only possible one; directive lines are sites. This is sound only with
H1 to H6 fixed as well, needs general fragment sets instead of two fixed targets, and
still receipts the 11 to 16 definition arms of section 2. I do not recommend it.

## 4. Receipt or refuse (question 4)

Receipt the arm exactly when the arm confines the hazard: the spelled operation name or
the whole hazardous call site lies inside it. Such a receipt is the true condition. In a
command where the arm is live the pragma may really run, and that command's own answer
then sees it as live text.

Refuse when no arm confines it: a live body or command-line definition that spells the
name in non-strict form, a live call site, a directive expression this run did not
evaluate outside any skipped arm, live body fragments that form a name alone.

Do not receipt an arm for defining, undefining or naming a wrapper. That is what makes
`pstl_config.h` and `cdefs.h:810` show up in every Linux TU, and it buys no soundness.

## 5. Final rule text, twins, mutants (question 5)

### 5.1 Rule text

Replaces, in the binding closure, the "transitive pragma wrapper" part of Rule 1 and the
checks W10, W11, W13, W14. With A6 off, read every "receipt" below as
`Unknown(PushPopMacro)`.

**Terms.** An *op* is `push_macro` or `pop_macro`. *Read text* is every file this run
entered, every skipped inclusion it lexed, `<built-in>`, the command line and the
forced-include and prefix files, live and skipped alike, as preprocessing tokens after
translation phases 1 and 2 (raw-string contents with their line splices removed again).
An *op piece* is an identifier token that is a proper substring of an op. `forms(S)`
holds when an op is the concatenation of two or more members of the piece set `S`.

**O1 (spelled).** A token *spells* an op when it is
(a) an identifier equal to an op;
(b) a string or raw-string literal whose content, read as pragma text, has an op as its
first token, or contains a backslash that the existing classifier treats as able to
spell one;
(c) an identifier containing a universal character name, or a stray `\` token.
A spelling is *strict for `n`* when it reads `op ( "n" )` with one ordinary string
literal free of backslashes (as a `#pragma` line, as the content of one literal, or as a
token run). A strict spelling names `n`; any other names every name in `N`.
- Inside a non-live arm (running text, any directive line, any definition body): Rule 1
  receipt of the outermost non-live arm.
- In a live replacement list, on the command line, or in a directive expression this run
  did not evaluate that lies in no non-live arm: an event with no fixed arm.
- In live running text: a `#pragma` line or an executed `_Pragma` is its recorded stack
  event (Rule 2). A spelling inside an expansion site (O3) is an event with no fixed
  arm, whether or not this run executed it. Any other live spelling is no event (it can
  never be a macro argument).

**O2 (formed).** Let `B` be the op pieces among the non-parameter tokens of live
replacement lists, `B_A` the same for the definitions inside an outermost non-live arm
`A`, and `B*` the union of `B` and every `B_A`. Let `P_S` be the op pieces among the
tokens of an expansion site `S`.
- `forms(B)`: `Unknown(PushPopMacro)`.
- `S` lies wholly inside a non-live arm and `forms(B* ∪ P_S)`: receipt of the outermost
  non-live arm that holds `S`.
- `S` is live and `forms(B ∪ P_S)`: `Unknown(PushPopMacro)`.
- `S` is live and `forms(B* ∪ P_S)`, or `forms(B*)` with no site: receipt of every arm
  `A` whose `B_A` has a piece that `B` lacks.

**O3 (expansion sites).** A read replacement list is *balanced* when its parentheses
never close below zero and end at zero.
- (i) A raw parenthesis group, not inside another site, whose head as Rule S computes it
  is an unknown directive boundary or an identifier that is a macro name in read text
  (defined live or skipped, pushed, or state-changed) or open, together with every group
  that directly follows it. Its tokens are all tokens from its first `(` to its last
  `)`, including those of conditional arms inside it. A site that starts in live text is
  live.
- (ii) The token line of every directive other than `#define`, `#undef`, `#ifdef`,
  `#ifndef`, `#elifdef`, `#elifndef`, `#else`, `#endif`, `#error` and `#warning`.
- An unbalanced definition inside a non-live arm: receipt of that arm. A live or
  command-line one: each file's whole text is one site, and O1 and O2 apply per file.
- A `TextShape` failure refuses as today.

**O4 (accepted boundaries, to be written next to the existing ones).** An external
definition this run did not read (A3') contributes no token to a `push_macro` or
`pop_macro` pragma: no `_Pragma`, `__pragma`, op, op piece or target string. No file's
presumed name begins with an op (`_Pragma(__FILE__)`). `__pragma` outside Microsoft
mode, `include_alias` and module text stay as documented.

O4 is not new behaviour: R6 and the proposed R7 rule both rely on it silently
(`cl/t13.cpp`: `-DFOO=push_macro` with a live `PRAG(FOO("M"))`). It should be written
down and pinned by a boundary test.

### 5.2 Implementation notes

- **Delete**: `body_wraps_dynamic_pragma`, `body_propagates_pragma_wrapper`,
  `collect_pragma_wrappers`, `check_live_pragma_wrapper_exps`, `pragma_arg_is_safe`, the
  wrapper-name arm of `scan_skipped_running_pragmas`, and the substring prefilter in
  `collect_skipped_pragmas` (it works on raw text and misses splices).
- **Keep**: `SkippedPragmaState`, `record_unconditional`, `record_skipped`,
  `receipt_for`, the strict-literal classification.
- **Reuse**: `placement/config_scope/pieces.rs` (`Pieces::can_form`, and the
  `DefinedPieces` bitmask idea: 54 + 44 proper substrings fit two `u64`s per set); the
  Rule S scanner in `export_annotation.rs` (`scan`, `note_paren_head`, `switch_arm`) for
  heads and chained groups; `text_shape::TextShape`.
- **Cost**: one summary per file, independent of the unit: piece mask of definition
  bodies (with the defining arm for the few piece-bearing ones), piece mask of all other
  identifiers, offsets of O1 spellings, an unbalanced-definition flag. Run the site scan
  only for files where `forms(B* ∪ file mask)` holds.
- **Fix first, independent of R7**: the splice hole in
  `classify_pragma_string_target` (t5, t6) and the missing `#if` / `#elif` /
  `#include` / `#line` lines in `scan_skipped_directive_pragmas` (t2).

### 5.3 Twins

Each twin: default configuration is what kiln sees; `-DFOO` rebinds `M` in clang.
"Receipt" means HeadNeutral with the `FOO` arm listed.

| Twin | Shape | Expected | Clause |
|---|---|---|---|
| e1, e1b, e2b | piece in live body, rest at a skipped site | receipt | O2 |
| e5b, e5c, `cl2/tW` | chained groups `CATP(PR,AG)(..)`, `GETP()(..)` | receipt | O3(i) |
| e3, e5d | `#define P PRAG`, `P(..)` in the arm | receipt | O1 or O2 |
| e8, e8b | wrapper defined and invoked only in arms | receipt | O3(i) head |
| e6, e6b | wrapper real only in the arm, invoked live | Unknown | O1 live, O2 live |
| `cl2/tK` | e1 with the wrapper defined only in the arm, site live | receipt | O2 split |
| `cl/t1` | `PRAG(ID(push_)macro("M"))` in the arm | receipt | O2 adjacency |
| `cl/t2`, `cl/t2b` | `_Pragma` in a skipped `#if` line | receipt | O1 directive lines |
| `cl2/t2c`, `cl2/t2d` | unevaluated `#elif` outside any arm | Unknown | O1, O3(ii) |
| `cl/t5`, `cl/t6` | spliced string and raw string | receipt | O1(b) |
| `cl/t7` | `push_macro` | receipt | O1(c) |
| `cl/t8` | paste-formed `_Pragma` with a spelled literal | receipt | O1 |
| `cl/t11` | live `PRAG(push_macro(TARGET))` | Unknown | O1 live site |
| `cl/t12` | live site inside a dropped argument | Unknown | O2 live |
| `cl/t17` | live pieces, arm only redefines a helper | Unknown | O2 live |
| `cl2/tA` | arm inside a live call's parentheses | Unknown | O3(i) tokens |
| `cl2/tO` | object-like `DOIT`, pieces only in an arm's body | receipt | O2 `forms(B*)` |
| `cl2/tQ`, `cl2/tR` | pragma inside `#pragma message` and `#include` lines | receipt | O3(ii) |
| `cl2/tS` | arm redefines `S` to a strict string, live `_Pragma(S)` | receipt | O1 body |
| `cl2/tI` | skipped re-include of a read file | Unknown | O1 live site |
| `cl2/tB2` | paren-unbalanced body | Unknown | O3 balance |
| `cl/t13` | `-DFOO=push_macro` | HeadNeutral, boundary test | O4 |

Precision twins, all must stay HeadNeutral with **no** receipt:

- n1: the glibc shape. `W1(message) _Pragma(#message)`, `W(msg) W1(GCC warning msg)`,
  a skipped arm that redefines `W` empty, a skipped arm that invokes `W("x")`.
- n2: the pstl shape. Skipped arms defining and invoking `PRAGW(omp simd)`.
- n3: skipped arms full of open paste helpers (`__CONCAT(a,b)`, a `__MATHCALL` look-alike).
- n4: `const int _ = 0;` plus a plain function call `f(a, c, r, o)` (not a macro head).
- n5: a live string `"push_macro"` and a raw-string snippet
  `R"(#pragma push_macro("M"))"` passed to a macro.
- n6: `#define F(push_, macro) 0` (parameters are not pieces).
- n7: an identifier `push_macro` in live text outside any macro call.

### 5.4 Mutants each clause must kill

| Mutant | Killed by |
|---|---|
| O1 skips directive lines other than `#pragma` and `#define` | t2, t2b |
| O1 classifies literals on raw text | t5, t6 |
| O1 drops the UCN / backslash clause | t7 |
| O1 ignores live call sites | e6, t11, tI |
| O1 ignores unevaluated directive expressions | t2c |
| O2 leaves live bodies out of `B` | e1 |
| O2 leaves skipped bodies out of `B*` | tK, tO |
| O2 scans sites only in skipped arms | t12, t17, e6b |
| O2 counts pieces only at `##` operands | t1 |
| O2 has no body-only test | tO |
| O3 drops chained groups | e5b, e5c, tW |
| O3 counts only live-defined heads | e8, e8b |
| O3 drops directive sites | t2d, tQ, tR |
| O3 drops the tokens of arms inside a site | tA |
| O3 drops the balance precondition | tB2 |
| Every group is a site, parameters are pieces, any literal containing the name is an event, defining a wrapper receipts | n1 to n7 |

## 6. Limits of this review

- kiln was not run. H4 and the directive-line gap are read from the code.
- The site counts come from a Python approximation of the Rule S scanner (regex tokens,
  heads = any defined or conditionally mentioned name). It over-counts sites, so the
  zero-hazard results are conservative; the receipt counts for the proposed rule are
  exact with respect to `clang -E -dD` liveness.
- Boost was measured only for body fragments and unbalanced definitions, not as a
  compiled TU.
