# WP-5217 Rule E: single entry as one closed invariant

Supersedes the Rule E text of the r6 design and amendment 1 (everything else there stands). The repro units are under
`wp-5217-repro/rule-e/`; each compiles (`-std=c++26 -fsyntax-only`) and expands (`-E -P`) identically with clang 19
and clang 22 in both configurations; `wp-5217-repro/rule-e/run.sh <dir> '<flags C>' '<flags C'>'` re-runs one.

The invariant: whenever `at` is live, the include stack is this run's. It is decided by a walk up the path over a
per-occurrence site list, with three conditions for each file that has another way in: a *certain* entry, a *shield
point* σ inside the file, and every other way in after σ. A shielded file then bounds what the files above it must
rule out (the *horizon*). Without the horizon, checking the main file like any path file would make one skipped
`#include` anywhere refuse every query in the unit.

## 1. Rule E, text for spec/ast.md (replaces the current Rule E bullet)

   - **Rule E (single entry):** The *path* of `at` is the chain of file instances from the main file to `at`'s
     file. A path file `f` has an *entry* `e(f)`: the start of the translation unit for the main file, else the
     path directive that entered it. Certify only if, in every `C'` and whenever `at` is live, the include
     stack is this run's path: each path file's instance was made by `e(f)`, processed in the path instance of
     the file above.
     The rule is decided over *sites*: every occurrence, per file instance, of `#include`, `#include_next` or
     `#import` in read user text (live or skipped, in any spelling the lexer accepts), every such directive of a
     TU-scope system header that entered or guard-/once-skipped a non-system file in this run, every forced
     include, and the start of the translation unit as a site of the main file.
     - A site is *known*, with target `g`, if it is live in this run, is `#include`, `#import` or a forced
       include, entered `g` or skipped it by guard or once, and its operand is a header-name, or a macro form
       whose identifiers, closing over read definitions, are all Fixed and include no built-in macro
       (`__FILE__`, `__LINE__`, `__COUNTER__`, `__INCLUDE_LEVEL__`, ...). Every other site is *open*: skipped by
       a conditional, `#include_next`, any other operand, or no entered or skipped file. An open site may enter
       any file in `C'`, and any text this run did not read.
     - **E0:** every path directive is a known site.
     - Walk the path from `at`'s file up to the main file with a *horizon* `h`, a point in this run's
       translation-unit order, at first the end of the unit. For a path file `f`, `K(f)` is every site before
       `h`, other than `e(f)`, that is open or known with target `f`. If `K(f)` is empty, `f` passes and `h`
       stays. Otherwise `f` passes only if all three hold, and `h` becomes `σ`:
       **E1 (certain entry):** every path directive from the main file down to `e(f)` lies outside every
       conditional group of its file other than that file's sound guard group, and is not in a forced-include,
       `-imacros` or PCH-prefix file or a file entered from one.
       **E2 (shield):** `f` has a shield point `σ`: the `#define G` of a *sound guard* (the guard is confirmed
       (A4), `G` is Fixed, and the `#define G` stands directly in the guard group), or a `#pragma once` outside
       every conditional.
       **E3 (order):** every member of `K(f)` comes after `σ` in this run's translation-unit order.
     - A file that fails refuses with `ConditionalEntry { file: f }`.

     *Argument.* A known site has the same target in every `C'` (A3'). So up to a point before which this run has no
     open site, `C'` enters only files this run entered before that point, by the same directives; platform headers
     add none (A2' i) and prefix files are this run's or fewer (A3'). Take the shield points the walk found, from
     the main file down: `σ1` in `g1`, `σ2` in `g2`, and so on. Before `σ1` this run has no open site and no way
     into a path file but the path directives (such a site would be in a `K` that is empty or lies after its `σ`).
     By E1, `C'` processes the path directives down to `g1`, each entering its file for the first time and finding
     its guard undefined (A4): `C'` reaches `σ1` on this run's stack. From `σ1` on, `g1` is shielded: `G` is Fixed,
     so read text keeps it; platform text (A2' i) and unread text (A4) keep it; `#pragma once` cannot be undone. The
     path directive in `g1` is therefore live in that one instance, and a later instance of any file above `g1`
     stops at `g1`. The same step leads from `σ1` to `σ2`, and so on; below the last shield point the remaining path
     files have no other way in at all.

In the step-7 closing paragraph replace "guarded/`#pragma once` headers remain admissible" by "a file entered at
a certain site and shielded before any other way in remains admissible; so does a file with no other way in".

## 2. Assumption changes (spec/ast.md step 7)
- **A2' (i)**, add: "and enters no non-system file other than those it enters in this run". (What it enters in
  this run is read text: sites, see the rule.) "Leaves user macros alone" already covers `#undef` of a guard.
- **A3'**, add: "`C'` has this run's source files and include search path; a directive that reaches a platform
  header in this run reaches a platform header in `C'`."
- **A4**, replace by: "A confirmed include guard's macro (empty replacement list, absent from every definition
  body and running text) is defined only by its own `#define`, and text this run did not read neither
  `#undef`s nor `pop_macro`s it. `#pragma once` is keyed by the file's canonical identity."
- Accepted boundaries, add: "an unread file that `#undef`s a guard and re-includes the header is outside A4; a
  system header whose skipped arm includes a user file is outside A2' (i)".
- No new assumption for the main file: it is the path file whose entry is the translation-unit start.

Consistency of the A4 clause: A4 says nobody else *defines* G; A2'(i) says platform text neither
defines nor removes it; the new clause says unread user text does not *remove* it. The three do not overlap or
conflict. It does not over-reach: an `#undef G` or pop in any lexed text, skipped arms included, still makes G
not Fixed. It would under-reach if it named only `#undef` (add `pop_macro`) or only "targets of skipped
includes" (unread text is also reached through macro-form, `#include_next` and unresolved sites): say "text this
run did not read". It deliberately gives nothing to unshielded files.

## 3. Attacks on the rule (verdict; all are valid C++ on clang 19 and 22 in both configurations)
1. Macro-form path directive, operand chosen by `#ifdef` (`p01_macro_s0`, `p23`), at any path level, through
   nested macros: the closure holds an unstable name, the site is open, E0: **refuse**.
2. `__FILE__` operand steered by `#line` (`p02`, `p02b`): built-in in the closure, open, E0: **refuse**.
3. `#line` otherwise changes no entry.
4. Main file includes itself by `__FILE__` or by name in a skipped arm (`p06_main_self`): open site, no shield:
   **refuse** in the main file; a guarded header entered before it **certifies** (`p25`, horizon). Queried in
   the inner instance when live: the TU start is in K and precedes every σ: **refuse**.
5. Include before `#define G` or before `#pragma once` (`p03`, `p03b`, `p04`): E3 at σ: **refuse**.
6. Self-include after the shield (`p16_self_after_shield`): known site after σ: **certify** (one copy).
7. `#include_next` as a path directive (`p08`): E0, **refuse**; elsewhere: an open member of K.
8. `__has_include` choosing the file (`p09_has_include`): the include is in a conditional group: E1 fails; the
   other arm is an open site. **Refuse** when another way in exists, certify when none.
9. `#pragma once` through a symlink (`p10_symlink_once`): clang enters once; kiln keys `once_files` by
   `FileId` (canonical path), so the second site is known with target `f`, after σ: **certify**. Pin it.
10. `#import` (`p11_import`): a site like `#include`, never a shield. An unguarded file with an `#include` and
    an `#import` site **refuses** (over-refusal: one copy in fact).
11. `-include` present or absent (`p12_forced`), `-imacros` defining the guard (`p20_imacros`), PCH prefix:
    entry from a prefix chain fails E1 (A3' "or fewer"); with another site: **refuse**.
12. Guard defined by `-D`: untested and unnamed, outside A3'/A4 (and `at` is then dead). Parent guard tested
    elsewhere (`p13_guard_tested`, C' is `-DP_H`): `P_H` is open, not Fixed, guard not sound, E1 fails:
    **refuse** (pin it).
13. First site skipped, later site live (`p15_skipped_then_live`): open site before σ: **refuse**.
14. Skipped arm of a system header includes a user file (`p07_sys_skipped`): outside A2'(i): **certify, pin**.
15. Unread file `#undef`s G and re-includes (`p21_unread_undef`): outside A4: **certify, pin**. The same
    `#undef` in a skipped arm of read text: G not Fixed: **refuse**.
16. Digraph `%:include` and a spliced `#inc\`+`lude` in a skipped arm (`p19_digraph`, `p19b_splice`): sites
    come from the unit's lexer; **refuse**. Pin both spellings.
17. X-macro file at two scopes (`p18_xmacro`): two known sites, no shield: **refuse**.
18. Second `#define G` in read text: conditional, G is not Fixed; unconditional and earlier, the body is dead
    in this run; later, harmless. No rule needed.
19. Shield inside a conditional (`#ifndef ALT` / `#pragma once`), nested `#define G`: not a shield;
    in a parent that re-includes itself before the child's include (`p24`): **refuse** at the parent.
20. Header-unit `import`, BMI images: fail closed before Rule E (R3); a recorded header import is an open site.

## 4. Over-refusal budget
Background that bounds the cost: R1/R3 already refuse every position that follows an open site in
translation-unit order. Rule E only adds refusals at positions *before* the first open site, or with none.
- Guarded or `#pragma once` header, included unconditionally, any number of times: **certifies**, also when
  platform-conditional includes follow it (`p22_positive`) and whatever the main file does after
  it. This is the common case, and it needs the horizon.
- Same header first entered inside a live conditional (`#ifdef __linux__` / `#include "posix_impl.h"`), and
  everything below it: certifies only if the unit has no open site and no second include of that file. With
  the usual sibling arm `#else` / `#include "win_impl.h"` it **refuses**.
- A query in the main file: certifies iff the unit has no open site in user text and nothing includes it. With
  an open site in some header, the code after that header's include was refused by R1 anyway; what E adds is
  the region above it.
- Unguarded files (X-macro `.def`, `.inl`/`.tcc` bodies): included once in a unit with no open site:
  **certify**; two sites, or any open site: **refuse** (meets the X-macro requirement; over-refuses when both
  sites have the same scope).
- libstdc++/libc++ self-includes and conditional includes: platform text, not sites, no effect. A system header
  included inside `extern "C" {` or a namespace is read as user text (as today); its skipped includes are open.
- Files first reached through a forced include or PCH prefix and included again elsewhere: **refuse** (existing,
  from A3' "or fewer"). With CMake precompiled headers this is every project header in the prefix; if that is
  too much, the lever is A3' ("exactly this run's prefix files"), which makes prefix entries certain.
- A user-text `#include_next` or non-Fixed macro-form include: everything entered through it refuses (E0), and
  it is an open site for the rest of the unit.

## 5. Possible extensions (not part of this change)
- **Main-file assumption.** An assumption "text this run did not read does not enter the main file", with
  open header-name sites matched by file name, would certify main-file positions above an open site. Small gain
  for one more assumption and a name-matching clause; decide from refusal counts.
- **Lex skipped include targets.** Resolve header-name operands of skipped includes and lex the
  target: unread text becomes read text, for R1 and for E. Removes most of section 5 and the A4 clause.
- **`#include_next` known.** `#include_next` as a path directive could be known (its container's entry is fixed). Rare in user text.

## 6. Implementation notes (against the current config_scope.rs)
1. One classifier `site_kind(inc) -> Known(FileId) | Open`, used by E0 and by `inc_sites`. Operand check: walk
   `operand_idents` through `body_refs`; a name that is unstable, or is in `is_fixed_builtin_macro` (it lists
   `__FILE__`, which is why the live-expansion check is silent on `#include __FILE__`), makes the site open.
   `IncKind::IncludeNext` is open.
2. `inc_sites`: keep TU-system sites with `!resolved_system` targets; add the TU start as a site of the main
   file; the rest as today.
3. `RawInstance` records `shield_at`: the hash of the direct `#define G`, or of the unconditional `#pragma
   once`. E3 is `tu_is_strictly_after(site, f_base, shield_at)`: the existing path comparison with `σ` as the
   last path element, so a site inside `f` before `σ`, or in a file entered there, fails.
4. Sound guard = the existing `strict_guard` (confirmed, direct define, `!unstable`). Delete `has_any_skipped_include`
   (:1637, :1719) and the separate `undefed_or_popped` test (Fixed implies it).
5. `check_rule_e_on_includer_path`: check E0 for the whole path first; then walk leaf to root, the root
   included (`e` = TU start, always certain), carrying `horizon: Option<(base, loc)>`; `others` keeps only
   sites before the horizon (same comparison); after a shielded level set the horizon to its `σ`.

## 7. Tests (tests/placement.rs; each source compiled by clang 19 and 22 in both configurations)
Refuse, each with a certifying control that differs in one line: `entry_macro_operand_selected_by_ifdef` (also
one level up, and through a nested macro), `entry_macro_operand_sole_site_unread_wrapper`,
`entry_builtin_file_operand_after_conditional_line`, `entry_fixed_macro_spelling_file_builtin`,
`main_file_self_include_by_file_macro`, `main_file_self_include_by_name`, `main_file_before_skipped_include`,
`include_before_guard_define_live`, `include_before_guard_define_skipped`, `self_include_before_pragma_once`,
`system_header_reenters_user_file_live` (query the earlier instance),
`parent_conditional_once_self_include_before_child`, `parent_guard_tested_elsewhere`,
`include_next_path_directive`, `has_include_arm_entry`, `import_site_on_unguarded_file`,
`forced_include_entry_with_second_site`, `imacros_guard_with_second_site`, `prefix_entry_with_second_site`,
`first_site_skipped_later_live`, `xmacro_file_two_scopes`, `unguarded_file_before_skipped_include`,
`skipped_include_digraph_spelling`, `skipped_include_spliced_spelling`,
`conditional_entry_with_sibling_arm_include`, and the five existing entry-uniqueness shapes, unchanged.
Certify: `guarded_header_before_conditional_system_include`, `once_header_before_conditional_system_include`,
`guarded_header_before_main_file_self_include` (the horizon), `guarded_header_included_twice`,
`once_header_second_site_through_symlink`, `self_include_after_guard_define`,
`conditional_entry_single_site_no_open_site`, `xmacro_file_single_site`, `main_file_no_open_site`.
Certify, named as assumption pins with the spec sentence in a comment:
`pin_system_header_skipped_arm_includes_user_file` (A2' i), `pin_unread_file_undefs_guard` (A4).
