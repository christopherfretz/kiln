# WP-5217 r6: config-scope hazards by a closed bracket invariant

Design for round 6 of WP-5217 (`placement::config_scope`). It replaces the shape-based definition of Hot
(rounds 4 and 5) with one invariant that macro substitution preserves. Every "r5 certifies" below is by
reading `config_scope.rs` at 440e97676; step 1 of section 7 confirms each by test before code changes. The
repro units in `wp-5217-repro/` compile and expand as stated in both configurations with clang 19, 22 and GCC.

**Verdict: keep the approach (name table, Hot and Unstable, R1 to R4), but define Hot by a closed invariant.**
A mention is a hazard unless it is *Identical* (not Unstable) or *Neutral* (not Hot). r6 defines Neutral by one
invariant that substitution preserves ("every argument any macro can receive is bracket-nested"), not by shapes.
Simpler candidate rules (bracket balance alone; "tested anywhere is open"; "ignore system `##`") each fail open or over-refuse (section 1).
"Refuse every structural macro except a trusted set" is this same rule once the trusted set is defined.

## 1. What breaks the sketch, and seven fail-opens in r5 (by reading)
Frame for N6 to N15: `K(x)` is `x` with ALT and empty without, `D(x)` the reverse, `SEL(a, b)` is `a b` with ALT
and `a` without, `ID(x)` is `x`, `APPLY(m, x)` is `m(x)`; the unit is `namespace legacy { void keep1(); LINE
void a(); void other(); D(}) }`. Both configurations compile. With ALT r5 certifies `legacy` before
`void other();`; without ALT that byte is inside a namespace that LINE left open.
- **N6** LINE `ID(namespace q { namespace r { K(}) })`: `scan_macro_args` balances braces per top-level argument.
- **N11** `#define OPENQ namespace q { K( } )`, LINE `OPENQ`: `{}` and `()` balance separately (sketch S1 too).
- **N12** `#define CALL(m, args) m args`, LINE `CALL(SEL, (namespace q {, }))`: the comma is at paren depth 2.
- **N13** `#define OBJ (namespace q {, })`, LINE `ID(SEL OBJ)`: SEL meets its `(` only on the rescan inside ID.
- **N14** `#define TWO namespace q {, }`, LINE `APPLY(SEL, TWO)`: the rescan cuts the expanded argument again.
- **N15** `#define NS(...) namespace q { __VA_ARGS__ }`, LINE `APPLY(SEL, NS(,))`: no body holds a comma.
- **N5** `-DBEGIN_V= -DEND_V=` with `namespace legacy { void keep1(); BEGIN_V void a(); void other(); END_V }`:
  `lex_builtin_buffer` marks them Unstable but cold, so R2 is silent. C' is `-D'BEGIN_V=namespace shifted {'`.
- **S3 "contains a brace" does not fix F17:** glibc `assert` has a skipped definition with `({ ... })`, and
  keyword evidence makes `static_assert` Hot through `_Static_assert`. Probe: brace-or-keyword closure 60 names;
  rule B below 18 (libstdc++) and 8 (libc++), all scope openers and closers, plus 6 glibc internals by B3.
- **S3 "`##` in system text is ignored" fails open with unchanged system text:** `#define X(a, b) __CONCAT(a,
  b)`, `X(BEGIN_, VER)` with `VER` `v1` or `v2` by ALT (`wp-5217-repro/concat.cpp`); also `__CONCAT` passed as `m` to
  `m(a, b)`. r5 catches these through P; the sketch does not.
- **S2 misses** (r5 too) a tested name without a read definition used as an identifier: `#ifdef TAG` / `#endif`
  ... `int TAG;`, valid with `-D'TAG=x; } namespace shifted { int y'`; and `#define HAS(x) defined(x)` / `#if
  !HAS(BEGIN_V)`. **S2 over-refuses** by making `#undef`/push/pop names open: every helper macro undefined after
  use would refuse. Those only choose among read definitions: Unstable, as in r4.
- **The F14 alternative** (names from a conditionally or macro-included system header are Hot) re-breaks F17:
  `<cstdlib>` and clang's `<stdint.h>` reach libc through conditional `#include_next`. F14 cannot be closed from
  read text: "other system headers" lets C' replace `<cfgsel.h>` wholesale. It is assumption A2' or nothing.
- No rule needed: `[]`; digraphs (the lexer yields `LBrace`/`RBrace`/`HashHash`, lexer.rs:1990-2040; pin it); a
  function-like name whose `(` is behind a directive or in the includer (`peek_lparen`, preprocessor.rs:2238,
  reads one raw token of the same file, never through a file end; clang and GCC do the same: Fact F).

## 2. Model and assumptions (spec/ast.md step 7; replaces A2, A3 and the "general closure clause")
- **A1.** C' is well-formed. `defined` is never produced by macro replacement ([cpp.cond]); compilers accept that
  form, so a unit in which a read macro body spells `defined` is refused (every query), not trusted.
- **A2' (platform).** System headers entered at translation-unit scope and the compiler's predefined macros are
  the platform. In every C': (i) each such header is brace-balanced and leaves user macros alone; (ii) a
  platform name (all its read definitions are platform text) whose groups satisfy rule B is not a macro, or a
  macro with only *transparent* definitions: they satisfy B, are comma-capable only if a read definition is,
  and consume no text beyond the paren groups directly after the name. Not assumed for a name with a read
  definition that breaks B. (iii) An identifier with no read definition that is not open is not a macro, or is
  transparent where this unit uses it.
- **A3' (external definitions).** C' gives an identifier an external definition (`-D`, `-U`) only if this run's
  command line names it or user read text tests its definedness in a non-guard conditional. C' has this run's
  forced-include, `-imacros` and PCH-prefix files, or fewer.
- **A4.** A confirmed include guard's macro is defined only by its own `#define`; `#pragma once` likewise.
- **Fact F (pinned by test).** A function-like macro is invoked only when `(` is the next raw token of the same
  file; a directive line or the end of the file ends the search.

## 3. The rule
**Classes** (whole unit, order-free). *platform*: has a read definition, all in platform text; a name defined in
both is a user name. *open*: not platform, and named by this run's `-D`/`-U` (`DefSource::CommandLine`) or in
**E**: the operands of `#ifdef`, `#ifndef`, `#elifdef`, `#elifndef` and `defined` in non-guard conditionals of
user text, live or skipped. Tests in platform text are not evidence (libc++ tests `min`).

**Rule B**, for a *sequence*: a definition's replacement list, or the paren groups of a mention. `__VA_OPT__(`
and its `)` do not count as brackets. A position is *exposed* if no paren group of the sequence encloses it,
*bare* if its innermost bracket is `{`.
- B1, nested: `(`, `)`, `{`, `}` form one bracket language (one stack; N6, N11, F15).
- B2: no `,` and no variadic parameter at a bare position inside a counted group (N12, N13).
- B3: no comma-capable identifier inside a counted group (N14, N15). `cc(n)`: a read definition has a `,` or a
  variadic parameter at an exposed position; `cc*` closes over body identifiers.
- Counted groups: in a definition, every paren group. At a mention, its own groups, and inside them a group
  whose `(` follows a name with a read definition, an open name or a `)`, or begins a comma piece of a counted
  group. Any other group (`f({1, 2})` with a plain `f`) shields its content from B2 and B3, not from B1.

**Rule P (paste).** `paste*(q)`: q's closure contains `##`. A reference to q is *closed* if every paren group
directly after it holds only pp-numbers, character and string literals, `+`, `-`, `,` (in a body also that
body's parameters), and, when no group follows, q has no function-like read definition.

- `hot(n)` = open(n), or a read definition breaks B, or n is not platform and a read definition has `##` or an
  unclosed reference to a `paste*` name. `hot*` closes over body identifiers (fixpoint, as today).
- `unstable(n)` = open(n), or n has a platform definition or a non-platform `##`, or the r4 evidence (differing
  definitions, a conditional definition or include chain, `#undef`, push/pop, prefix file). `unstable*` closes
  the same way. *Fixed* = not unstable*.
- **Mention** = a running-text identifier that has a read definition or is open, with **every** paren group that
  directly follows it (no function-like flag). Hot(m): hot*(n); its groups break B; a group holds a hot*
  identifier or an unclosed `paste*` reference; n is itself an unclosed `paste*` reference; a group is unclosed
  or holds a directive. Unstable(m): unstable*(n); a group holds an unstable* identifier; a group is unclosed
  or holds a directive. The live paste set P goes; that is why a user `##` is unstable as well as hot.
- **R1 to R4 unchanged in text.** R2 hazard = Hot and Unstable. H3's "stable" now excludes every platform and
  open name, so no platform macro supplies a head prefix. R3 operands likewise.

## 4. Soundness (no shape list)
- **Closed world.** All user text C' reads before `at` is scanned (R1, R3). In C' a user name has a definition
  from its read set or none: platform headers do not define it (A2' i), the command line does not (A3'); a name
  A3' lets C' define is open, so Hot and Unstable. Platform and unknown names: A2' ii, iii.
- **L1, extent.** A mention consumes its name and the groups directly after it, nothing else: bodies are
  paren-balanced (B1), so an expansion reaches past its end only through a trailing function-like name (Fact F).
- **L2, Neutral.** If m is not Hot, its expansion is nested in every C'. Invariant: every argument piece any
  macro receives while m expands is nested. Pieces are cut from a paren group at that group's own commas. A
  group written in a body or at the use is nested and has no comma directly inside braces (B1, B2), so its
  pieces are nested. Substitution keeps this: what is inserted is a nested piece or a nested body, and it
  brings a comma outside its own parentheses only as a variadic parameter (kept out of braces by B2) or from a
  comma-capable name (kept out of groups by B3). A shielding group is never cut: the token before its `(`
  stays there and is not a macro (A3', A2' iii). A nested body filled with nested pieces, kept, dropped,
  repeated or reordered, is nested. Every paste that runs has platform and literal operands only (P), so it
  forms no brace and no user macro name.
- **L3, Identical.** If m is not Unstable, every name in its closure and groups is Fixed and user-defined and no
  paste runs: the same tokens in every C'.
- The rest is r4: arms are balanced with Neutral mentions (R1), shared mentions before `at` are Neutral or
  Identical (R2), files likewise (R3), platform headers balance (A2' i), R4 fixes the heads.

**Attack shapes.** Paste forming a brace or a name: P. `__VA_OPT__({) }`: B1; `{ __VA_OPT__(,) }` in a group: B2.
`#include_next`, `__has_include`, `#embed` in an arm: R1. `-imacros`/`-include`: prefix files; a name the scan did
not read fails closed in `add_unclosed_live_expansion_hazards` (keep it). `_Pragma`: r4 push/pop rules. Macro in
an `#include` operand: R3. Digraphs, splices, raw strings in skipped arms: the unit's lexer. Attributes, `asm`:
ordinary mentions. `import`, `module`/`export` lines, braceless `extern "C"`, `namespace a::inline b`: R4.

## 5. Positives and cost
- Certify: guards and `#pragma once` (A4); `LOG` defined both ways under `#ifdef DEBUG` (LOG is not tested, the
  bodies satisfy B), `do { ... } while (0)` bodies, the LLVM shape `do { if (on) { __VA_ARGS__; } } while (false)`
  used as a statement (comma-capable, but not inside a group); platform ladders for export and attribute macros;
  a stable scope macro pair; `NULL`, `assert`, `errno`, `EOF`, `stdout`, `INT64_MAX` (bare, object-like),
  `INT32_C(5)`, `assert(p != NULL && n < INT64_MAX)`, `#define MYASSERT(x) assert(x)`, `LOG("x", f({1, 2}))`.
  Probe: no public name of either library is hot or comma-capable; the public `paste*` names are 80 stdint
  limits (object-like) and 18 `INTn_C` macros.
- Typical configuration code does not trip E: `DEBUG`, `NDEBUG`, `_WIN32`, `HAVE_X` are tested but not used in
  running text. E refuses the customisation point: `#ifndef MYLIB_API` / `#define MYLIB_API` / `#endif` and
  uses of `MYLIB_API` (also `M_PI`, `MAX`, `TRUE` shims). That is F12 itself: its repro has only empty
  definitions, so "a test matters only when a read definition is non-inert" certifies F12 and F16 (D1).
- New refusals against r5: a parenthesised argument with a comma in braces, `assert((x == T{1, 2}))`,
  `EXPECT_EQ(v, (T{1, 2}))` (N12 has this shape); a `-D` value macro used in running text (N5); `min` used
  after `#ifdef min` / `#undef min` (the `int TAG;` shape); user `##` macros that r5 found stable; a
  comma-capable macro inside another macro's arguments; a platform macro directly before `at` (H3, that gap).

## 6. What r6 deletes from config_scope.rs (and beyond)
1. `may_expand_to_func_like` and `all_func_like` with their closure and the "not invoked" pruning (analyze_instance
   `next_is_other_running_tok`): every mention scans its following groups. Keep `any_func_like` (P, fixed braces).
2. The overridable-default detector: `Pass1CondFrame::tested_names`, `overridable_default_witness`,
   `collect_tested_names_from_span`, `ScanTarget::enclosing_tested`, the `enclosing_tested`/`cond_stack`/`outer_*`
   parameters of `parse_define_into_table`. One set replaces them: `scan_cond_tested_names` feeds E per directive.
3. `lex_system_header_into_table` shrinks to `#define` lines (body for B, `cc`, `##`, references): no conditional
   stack, row matching, `#undef`, pragma or string handling, canonical tokens. Platform names are always unstable.
4. P: `pasted_hot_and_unstable`, `pasted_witness`, the P loop in `finalize`; in kiln_pp `PpRecord::pasted_idents`,
   `pasted_ident_set`, `push_pasted_ident` (expand.rs:1182), the carry.rs rebuild and check, the snapshot field,
   the pp_record test at 7314, the P paragraph of spec/pp.md. No preprocessor hook remains.
5. Spec: the "general closure clause", the `may_expand_to_func_like*` and `has_paste*`-with-P sentences.
Keep `fixed_braces`, `BoundaryEffect`, the row cross-check and all of R4. Net: roughly 250 lines out, 180 in.

## 7. r6 implementation list
1. **Reproduce first.** Add N5, N6, N11 to N15 as tests at head 440e97676 (sources in `wp-5217-repro/`); report
   which certify, and for one that does not, why, before changing code.
2. **Origins.** `NameEntry` gets `user_def`, `platform_def`, `cmdline`, `tested` (with witness). Platform =
   `tu_system_instances` and `<built-in>` before `<command line>`. Prefix files stay user text, `unstable` (r5).
3. **E and A1.** E from user instances only, guard chains excluded. A read body that spells `defined` sets one
   table flag; `check_config_scope` then refuses every query with that definition as witness.
4. **Rule B in `parse_define_into_table`:** one bracket stack replaces the brace counters (`__VA_OPT__` parens
   skipped). It yields `breaks_b` (B1, B2), `cc`, and the identifiers that stand inside a paren group; `finalize`
   computes `cc*` and then sets `breaks_b` where such an identifier is `cc*` (B3), before the hot fixpoint.
5. **Rule P:** per definition, the references to identifiers with their shape (bare, literal-only groups, other);
   resolve against `paste*` and `any_func_like` in `finalize` before the hot fixpoint.
6. **`finalize`:** hot and unstable exactly as section 3; platform definitions skip the `##` and P clauses.
7. **Mentions (`analyze_instance`, `scan_macro_args`):** a mention is any identifier whose entry has a definition
   or is open; always loop over the following groups; `scan_macro_args` runs the same bracket stack with a
   counted flag per paren frame (section 3), checks B1 to B3 and P, and collects hot* and unstable* identifiers.
8. **Spec text:** section 2 verbatim; classes, B, P, Hot and Unstable from section 3; L1 to L3 as the argument;
   one sentence per accepted case: "F14: a name defined only by platform text is trusted when no read definition
   breaks B, also when another configuration's platform text defines it differently"; "a `-D` of a name this run
   does not define and user text never tests is outside A3'"; "`-D` of a guard macro is outside A4"; "another
   forced-include file is outside A3'".
9. **Tests** (tests/placement.rs, each source compiled by clang 19 and 22 in both configurations, as today).
   Refuse, with a certifying position before the hazard: F7 to F13, F15, F16 as they are; N5, N6, N11 to N15;
   both `__CONCAT` forms (`-isystem` header with `#define SYSCAT(a, b) a##b`); `int TAG;` after `#ifdef
   TAG`; `HAS(x) defined(x)` (whole unit); `__VA_OPT__({) }` and `ID({ __VA_OPT__(,) })` with an unstable name;
   digraph body `namespace shifted <%`; `%:%:` paste; F14 forms 1 and 3 in the configuration that reads
   `alt_cfg.h`; `-imacros` and `-include` files defining a hot `BEGIN_V`; a platform macro directly before a
   namespace head (H3). Certify, as positives: the list in section 5, each its own case. Certify, **named as
   assumption pins** with the spec sentence in a comment: F14 forms 1 to 3 in the default configuration (A2');
   `#if BEGIN_V_SET` / `#else` / `#define BEGIN_V` / `#endif` (A3'); guarded header with a hot macro, C' is
   `-DA_H` (A4); empty `BEGIN_V` from an `-include` file (A3'). Documented over-refusals, one case each:
   `#ifndef MYLIB_API` default, stable user `CAT`, `TEST(a, b)` from a system header, `assert(x == T{1, 2})`,
   `assert((x == T{1, 2}))`, `-DDATA_DIR` used in code, `min` after an `#undef min` shim. Fact F: `wp-5217-repro/factf.cpp`
   (directive between name and `(`) and `factf2.cpp` (file end) compile and a later position certifies.
10. **PR body:** refusal counts by cause (open by test, open by `-D`, user paste, platform paste, B1, B2, B3,
    skipped include, other) on one LLVM lib/Support unit and one libc++-heavy unit, against r5; first-query cost.

## 8. Decisions
- **D1, customisation points: strict for r6.** A use of a self-defaulted macro (`#ifndef MYLIB_API` / `#define
  MYLIB_API` / `#endif`) refuses every later position. Assumption A5 ("an external definition of a tested or `-D`
  name is transparent when every read definition of it is") is decided later from the refusal counts of item 10;
  it would be one condition in `hot(n)`.
- **D2, F14: accepted under A2'** with assumption pins. Lexing the `#include`s in skipped arms of platform headers
  is a separate package, not r6.
- **D3, forced includes: kept as r5** (Unstable, part of the text).
- **D4, precision left out on purpose** (each needs a per-definition flow rule): `(T{1, 2})` as a whole argument;
  `, ## __VA_ARGS__`; Fixed user pastes (keeping P). They stay documented over-refusals.
