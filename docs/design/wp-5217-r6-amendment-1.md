# WP-5217 r6 amendment 1: adversarial read of sections 2 to 4

**Result: the rule as written fails open.** Eight units certify a byte in C whose scope differs in C'. Three
break sections 3/4 with user text only (C1 L1, C2 rule P, C3 `__VA_OPT__`); three break the unchanged R1/R4
text that section 4 leans on ("the rest is r4"); two meet an assumption's letter where L2 needs more. The
core of L2 (B1 to B3 keep every argument piece nested) held against everything I tried (last section).
Evidence: every unit compiles in both configurations with clang++-19, clang++-22 and g++ 14.2 (`-std=c++26
-fsyntax-only`; C1, C3 to C6 also `-pedantic-errors -Wall`). Sources: `wp-5217-repro/adv/`; `all.sh` there re-runs all. Rule applied by hand, r5 by reading `config_scope.rs` at 440e97676; no
kiln binary was run. Frame macros (`K`, `D`, `SEL`, `ID`) as in the design.


Status: **binding for r6.** Every "Amendment" below is part of the rule in `wp-5217-config-scope-r6.md`, and
every counterexample C1 to C8 plus `r1_if_tag.cpp` and `r2_named_variadic.cpp` becomes a refusal test at compat
19/22 (C7 and the remarks as stated under "Decisions" here). Decisions on the remarks:
- **`#if TAG` (adopted):** every identifier in a non-guard `#if`/`#elif` expression of user text that has no read
  definition joins E (open). Typical config names (`DEBUG`, `_WIN32`) are not used in running text, so this costs
  little; pin `#if TAG` + `void TAG(int);` as a refusal.
- **Platform names tested by user text or `-U`'d (adopted, simpler form):** such a name is open (Hot and Unstable),
  regardless of the platform class.
- **Clauses 1 to 5 under "could read fail-open"** are binding clarifications: GNU named variadics count as variadic;
  group extent by parentheses alone, then B1; hot*/unstable*/paste* searches look inside shielded groups; the
  platform skip of section 7 item 6 is per NAME (a name with any user definition is a user name); "a name with a
  read definition" includes platform, skipped-arm, later and prefix-file definitions.

## Counterexamples within A1, A2', A3', A4, F as stated
**C1. A Fixed macro with an unbalanced `(` defeats L1** (`c1.cpp`; C `-DALT`, C' default)
`#define OPEN ID (`; `namespace legacy { void keep1(); OPEN SEL ) (namespace q {, }) void a(); void other(); D(}) }`
- Certifies: `OPEN` breaks B1 (hot) but is Fixed, so not Unstable: no R2 hazard (L3). `SEL` is followed by
  `)`, has no group, is not Hot. `(namespace q {, })` follows a `)`, belongs to no mention: B2 never applies.
- Reality: `ID(SEL)` leaves `SEL` before the group and `SEL` cuts at the bare comma. `-E`: C `namespace q { }
  void a(); void other(); }`, C' `namespace q { void a(); void other(); } }`. r5 certifies too. L1 is stated
  for every mention but argued from B1, which a Hot Fixed name does not satisfy.
- Amendment: `unstable(n)` also holds when the `(`/`)` of a read definition do not balance on their own
  (braces ignored), so the mention is a hazard; R1's stable object-like exemption excludes it likewise.

**C2. Rule P: a platform paste with a literal argument forms a user macro name** (`c2.cpp`; C' `-DALT`)
Platform (`sysP/sysver.h`, `-isystem`): `#define SYS_OPEN(n) LIBNS_OPEN_ ## n`, `SYS_CLOSE` alike. User:
`LIBNS_OPEN_1` empty, or `namespace shifted {` under `#ifdef ALT`. Unit: `... SYS_OPEN(1) void a(); void other(); SYS_CLOSE(1) }`
- Certifies: `SYS_OPEN` is platform and satisfies B; the reference is *closed* (one pp-number), so not Hot.
  `LIBNS_OPEN_1` is hot and unstable but never a running-text identifier; hot* of `SYS_OPEN` sees `LIBNS_OPEN_`.
- Reality: C' opens `namespace shifted {`. L2's "forms no brace and no user macro name" is false when the
  platform body supplies an identifier operand. r5 refuses this through the live set P that section 6 item 4
  deletes: a regression. The formed name can as well be an open (`-D`) name.
- Amendment: a reference to q is closed only if no `##` chain in q's closure (platform bodies included) has an
  operand to the right of a non-parameter identifier, and no body in that closure passes a non-parameter
  identifier to a `paste*` name. `c ## L` (`INT64_C`) stays closed; `PREFIX_ ## n` does not.

**C3. `__VA_OPT__`: B1 as written passes `{ __VA_OPT__( } )`** (`c3.cpp`; C `-DALT`, C' default)
`#define OPENV(...) namespace q { __VA_OPT__( } )`, used as `OPENV(K(~))` in the frame unit.
- Certifies: "`__VA_OPT__(` and its `)` do not count as brackets" leaves `{ }`: nested, no comma, no
  variadic. Section 7 item 4 agrees ("parens skipped"). Section 4 says B1 catches `__VA_OPT__({) }`; it does not.
- Reality: the variable argument is empty after expansion in C' (all three compilers), so the `}` is dropped.
- Amendment: the tokens of each `__VA_OPT__( ... )` must be nested on their own; its parentheses are no group
  only for *exposed*, *bare* and counted. (Non-variadic macro: clang drops the content, GCC keeps the tokens.)

**C4. R4/H3: an Unstable, Neutral mention that ends the previous sibling prefixes the head** (`c4.cpp`, `c4b.cpp`)
`END` is `;`, or `; extern "C"` under ALT. Unit: `void keep1() END` / `namespace legacy { void a(); void other(); }`
- Certifies (C default): `END` has no brackets, so R2 is silent. G starts at the previous sibling's end, the
  end of the `END` invocation, so H3 never sees it (r5: `m.lo >= g_lo`). H2 and H4 test boundaries; H3 does not.
- Reality (C' `-DALT`): `extern "C" namespace legacy {`; clang and GCC emit `a`, not `_ZN6legacy1aEv`.
  `c4b.cpp`: the same before `at`; a paste after `void keep1() END` lands inside a braceless `extern "C"`.
- Amendment: H3 also covers the mention that supplies the last token of the previous sibling.

**C5. A guarded header reaches `at` through a second include site** (`c5.cpp`, `c5d/x.h`; C' `-DALT`)
`#ifndef ALT` / `#include "x.h"` / `#endif` / `namespace outer { void keep1();` / `#include "x.h"` / `}`
- Certifies: `at` lies between two declarations of `x.h`, at translation-unit scope. The include site is in
  the chain's own live arm (admissible, and inert). The second `#include` is guard-skipped, never examined.
- Reality: with ALT the byte is live through the second site, inside `namespace outer`. A4 holds in both.
- Amendment: refuse when a file on the includer path of `at` is entered inside an open non-guard arm, or from
  a prefix file (A3' "or fewer"), and read text has another `#include` of that file.

**C6. R4/H4: a guard-skipped `#include` in G** (`c6.cpp`, `c6d/x.h`; C default, C' `-DALT`)
`x.h` guards a lone `extern "C"`. Unit: `#ifndef ALT` / `#include "x.h"` / `int q();` / `#endif` / `int z();` /
`#include "x.h"` / `namespace legacy { ... }`. The arm is inert; H4 checks only *entered* includes in G (r5:
`SkippedGuard` "expands to nothing"). C' enters `x.h` before the head: `extern "C" namespace legacy {`.
Contrived, but in the letter. Amendment: a guard- or once-skipped include in G needs the entered instance of
that file to end at a declaration boundary.

**C7. A4: "confirmed include guard" is undefined** (`c7.cpp`, `c7d/lib_ns.h`)
The whole header is `#ifndef LIB_NS_BEGIN` / `#define LIB_NS_BEGIN namespace lib {` / `#define LIB_NS_END }` /
`#endif`. `Conditional::is_guard()` is the controlling-macro test (spec/pp.md: "it does not say the file
defines X"), so `LIB_NS_BEGIN` is not in E and is Fixed: certified. C' `-D'LIB_NS_BEGIN=namespace lib { inline
namespace v2 {' -D'LIB_NS_END=} }'` compiles. A4's letter excludes it, but it is the customisation point D1
refuses, and it certifies when the block is alone in its file. Amendment: a guard is confirmed only if its
macro has an empty replacement list and appears in no body or running text; otherwise its operand is in E.

**C8. A2' (iii): "transparent" allows a macro that vanishes; L2 needs "not a macro"** (`c8.cpp`, `sysA`, `sysB`)
Arms under `#ifdef ALT`: `ID(FIRST plat_note (namespace q {, }))`, later `ID(SECOND plat_note ({, }))`.
- Certifies in C (`-isystem sysA`): `plat_note` has no read definition, so its group is shielded from B2;
  both arms are balanced and inert.
- C' (`-DALT -isystem sysB`, platform header has `#define plat_note`): the empty macro meets every clause of
  "transparent"; after pre-expansion `FIRST` meets the group and cuts it. `namespace q {` opens.
- Amendment: in (iii), an identifier directly before a `(` inside a mention's groups is not a macro in C'.
  "Transparent" also admits a macro that drops a piece, pastes, or renames a head; say what (ii)/(iii) exclude.

## Remarks outside the letter of the assumptions
- **A3' and `#if TAG`** (`r1_if_tag.cpp`): E takes only `defined`/`#ifdef` operands. With `#if TAG` / `#endif`
  and `void TAG(int);` in running text, C' `-D'TAG(x)=TAG(x); } namespace shifted { void z()'` compiles on all
  three (a function-like `TAG` is not invoked in `#if TAG`). Add identifiers of `#if`/`#elif` expressions
  that have no read definition to E, or pin this as an assumption.
- **Closed world, "a name A3' lets C' define is open":** false for a platform name that user text tests or the
  command line `-U`s ("open: not platform"); A2' (ii) must then exclude a `-D` of it. Simpler: make it open.

## Clauses an implementer could read fail-open
1. "Variadic parameter" (B2, `cc`) must include GNU named variadics: `#define NSN(args...) namespace q { args }`
   with `APPLY(SEL, NSN(,))` is N15 again and compiles on all three (`r2_named_variadic.cpp`).
2. Group extent when B1 fails inside a group (`( { ) }`): delimit by parentheses alone, as compilers do, then
   test B1; a one-stack scan that stops at the mismatch misses hot*/unstable* identifiers after it.
3. "A group holds a hot*/unstable* identifier or an unclosed `paste*` reference" must look inside shielded
   groups too; shielding is from B2 and B3 only.
4. Section 7 item 6 ("platform definitions skip the `##` and P clauses") is per definition; section 3 is per
   name. They differ for a name defined in both.
5. "Follows a name with a read definition" must include platform names and names defined only in skipped
   arms, after the use, or in prefix files. Running-text `(`/`)` outside any mention are unspecified (C1).

## Section 4 claims I checked and believe hold
- **Fact F:** `factf.cpp`, `factf2.cpp` compile both ways on all three. A function-like name at the end of an
  argument is invoked by the group after the outer call (C1 relies on it); in running text a mention between
  the name and `(` prevents the invocation (`r4_factf_mention.cpp`).
- **L2 core, user macros only:** no way found to cut a brace-unbalanced piece once B1 to B3 hold. Tried commas
  from `__VA_OPT__(,)`; variadics bare and exposed; `cc*` through aliases, through a parameter naming a macro
  (`APPLY(UNP, ...)`), through object-like names ending in a function-like name, through groups supplied by a
  later body (`#define ARGS (a, b)`); paren stripping (`EAT x`, `UNP x`); empty arguments; painted names;
  `_Pragma` between a name and its group; stringize into `_Pragma` push/pop (the bare-identifier rule catches
  it); definitions only in skipped arms or after the use; a name undefined in C' ("or none").
- **Shielding** is sound when the token before `(` is not a macro (only C8 breaks it); **L1** holds for
  Neutral mentions: with paren-balanced bodies an expansion reaches only the groups directly after it.
- **`__VA_OPT__`:** emptiness is decided after expansion on all three; `{ __VA_OPT__(,) }` in a group is B2.
- **Rule P for user text:** every user `##` is Hot and Unstable, and parameters forward the obligation through
  `paste*`. Only platform bodies with an identifier operand escape (C2).
- **No rule for `[]`:** no bracket-free expansion carries `;` or a namespace head across `[ ]` or `< >`.
- **Head prefixes:** a raw `namespace n {` takes only `extern "..."`, `inline`, `export`, attributes (C4, C6).
