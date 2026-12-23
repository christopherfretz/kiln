# WP-5556 step 1 report

Base: main 15068a2d8. Host x86_64, `--target=x86_64-unknown-linux-gnu`. Oracles: clang++-22 (22.1.8), clang++-19 (19.1.7). g++ is 14.2.0.
"Levels": kiln default (22) and `-fclang-compat=19`.

## Answers

1. All value reads go through ONE function, `Sema::record_source_loc`. The mapping function below it (`presumed_line_col_in`) serves values,
   diagnostics AND debug info, so the fix must not go there.
2. 684 rows, each as a constant and as a run-time value, at both levels. kiln main is wrong in 456 of 613 (table 1) and 47 of 71 (table 2).
   The constant and the run-time value agree in every row, for kiln and for both clangs.
3. The rule holds, with ONE exception to its wording (section 3): a builtin written directly in an immediate invocation in a default argument
   uses the end of its OWN invocation, not of the use. kiln already keys that case correctly; only start / end was wrong.
4. A throwaway change (4 uses in `record_source_loc` + one 14-line helper) equals both clangs in all 684 rows and in every other program below.
   On 11,368 test files no diagnostic and no debug location moved. No schema changes, but old PCHs / module files hold old values: ruling 2.
5. No existing conformance or codegen test pins a wrong value (70 tests run). The Rust tests were read, not run.

## 1. Callers

`SourceManager::expansion_loc` (kiln_source/src/manager.rs:3237) is the start. `presumed_line_col_in` (:3464) applies it and serves both
`presumed_line_col` (:3453, diagnostics / debug) and `builtin_presumed_line_col` (:3460, values).

### 1a. VALUE, must change (all inside kiln_sema/src/builtins.rs `record_source_loc`, :3811)
| read | what |
|---|---|
| :3854 `pos_read_presumed(loc)` (ambient.rs:594) | file, line, column of every builtin |
| :3820, :3822, :3824 `note_source_path_use(loc)` (manager.rs:3494) | which file's spelling was observed (header-unit input check): must follow the value |

Who calls `record_source_loc`: `act_on_source_loc_expr` :3671 (the builtin itself), `note_default_arg_use` :4206, `note_default_init_use` :4240,
`image_source_loc_use` :3715 (module image). It covers `__builtin_LINE`, `_COLUMN`, `_FILE`, `_FILE_NAME`, `__builtin_source_location` and so both
libraries' `std::source_location`. `__builtin_FUNCTION` has no position. `__builtin_FUNCSIG` exists in neither clang (Linux target) nor kiln.
The constant evaluator (kiln_oven/src/compile.rs:9295 `source_loc`) and IR (kiln_codegen/src/consts.rs:407 `source_loc_value`) only READ the recorded
values, as do `srcloc_object_at` :3906 and `finish_source_locs` :3924. That is why the two cannot disagree.

### 1b. VALUE, but I propose NO change (ruling 1)
| caller | why |
|---|---|
| kiln_sema/src/contracts.rs:219 `record_contract_site` | its doc says GCC's presumed position; clang has no contracts |
| kiln_sema/src/builtins.rs:4056 `meta_source_location` (from meta/names.rs:469 `source_location_of`, meta/recipe.rs:240 `meta::exception`) | reflection; GCC 16 is the oracle |
| kiln_codegen/src/annotate.rs:173 `[[clang::annotate]]` line / file | clang uses the START: checked, kiln = clang 22 = line 5 for an invocation on lines 5-7 |
| kiln_codegen/src/ubsan.rs:246 `ub_loc` | clang uses the START: checked, both 8:23 for an invocation on lines 8-10 |
| kiln_sema/src/predefined.rs:143, kiln_ast/src/dump/names.rs:1401, kiln_abi/src/dump.rs:419: `(lambda at F:L:C)` inside a function name | clang prints the START: checked (`(lambda at fnname.cpp:5:13)`, all four) |
| kiln_pp/src/expand.rs:1448 `__LINE__` | already takes the end itself; unchanged |
| kiln_pp/src/expand.rs:1528 `__FILE__`, :1521; kiln_pp/src/modules.rs:1992 (includer's directory) | preprocessor; a file name only |
g++ 14 gives the START for `__builtin_LINE` and `source_location` (4 and 6 where clang gives 6 and 8), which fits leaving the GCC-oracle rows alone.

### 1c. DIAGNOSTIC / DEBUG / METADATA, must not change
How decided: by what consumes the result, read at each call site.
- Diagnostics: kiln_diag text.rs:66, :205, :238, :275, :284, :383; json.rs:84, :268; engine.rs:245-288; pragma.rs:70, :190; physical.rs:255; verify.rs:704;
  kiln_oven/src/notes.rs:65; kiln_sema empty_body.rs:63, :137; implicit_fallthrough.rs:515; unused_file_scope.rs:252; overload/diag.rs:721;
  builtins.rs:2704 (`va_start` warning); bmi_image.rs:6309 (census text); templ/report.rs:274; kiln_driver/src/crash.rs:306.
- Debug info: kiln_codegen/src/debuginfo/mod.rs:384, :426, :433, :657, :720, :727.
- Other output: `!srcloc` (kiln_sema/src/asm.rs:426, kiln_codegen/src/eh.rs:435), mason metadata (mason_defs.rs:527), sanitizer ignore lists (class_b.rs:157, :289),
  time trace (templ/stack.rs:1142, kiln_source/src/trace.rs:356-370), constexpr reports (kiln_driver/src/constexpr_opts.rs:170, :209), AST dump
  (kiln_ast/src/dump/mod.rs:1492), `-E` layout (kiln_pp/src/print.rs, 7 calls).
- The other `expansion_loc` calls (258 textual matches in crates/*/src in all, definition and comments included) in kiln_ast (`ns_lookup*`, `written_ref*`, `exact_map`, ...), kiln_driver (`requal`, `placement`, ...), kiln_sema
  (`written_*`, `bmi_*`, `modules`), kiln_parse and kiln_pp place text extents, scopes and edits. I classified these by file and by grep, not one by one.
  None feeds a builtin's value: `record_source_loc` is the only place that computes one, and with only it changed all 684 rows are right.

### 1d. Where one function serves both, and where a fix can go wrong
- `presumed_line_col_in`: values and diagnostics / debug. Do not change it.
- `builtin_presumed_line_col` / `pos_read_presumed`: the builtins, but ALSO contract sites, reflection and `__FILE__`. Changing them would change 1b.
- `kiln_driver/src/exact_path.rs` :728, :737 decodes the logged read (`PosRead.loc`) AGAIN with the start mapping. If only the value moved, the
  before / after check would still compare starts and keep hiding the client's case. Logging the END location (what the throwaway does) makes it
  compare the right position, and its fallbacks (:3343, :3536), which map a file offset, stay consistent. READING; its tests were not run.
- `note_compiler_position` (builtins.rs:3669, :4203, :4238) must keep the ORIGINAL macro location: it covers the whole invocation
  (written_refs_ns_layout.rs `compiler_site_range`). `SourceLocValues.at` must too: the module image writes it.
- The existing private `expansion_end_loc` (manager.rs:3246) is NOT usable as it is: kiln's expansion spans end one PAST the last token, so it gives
  column 33 where clang gives 32, and for an object-like macro the end of the name instead of its start.

## 2. Table

Every row was run four ways per compiler: `constexpr` local and plain local, at 22 and 19. In all rows constant = run time, and clang 22 = clang 19 except
the member-call rows marked (M).

Shared macros: `ID(c) c`, `NEST(x) ID(x)`, `TW2(x) second(x, x)`, `TW1(x) first(x, x)`, `ALIAS ID`, `STR(x) (void(#x), x)`, `HEAD ID(`, `CAT(a, b) a##b`,
`DEFER(x) x EMPTY`, `EVAL(...) __VA_ARGS__`, `VAO(x, ...) __VA_OPT__(junk) x`, `PRG(x)` = `_Pragma` push, x, `_Pragma` pop, `VA(...) __VA_ARGS__`,
`CMDID` from `-D`, `HID(...)` from a header, `OBJ_x X`, `FN_x() X`, `BI_x ID(X)`, `BF_x() NEST(  X )`.

Each form was run with 17 expressions X: direct builtins; `source_location::current()` direct; default arguments of builtins and of `source_location`;
the same two in `consteval` functions; aggregate default member initializers (builtins, `source_location`, `Agg()`); a constructor using default member
initializers; constructor default argument; implicit conversion `ci("x")`; `operator()`; member call; nested default argument; default arguments
written by a macro; default argument whose own text is in a macro. Four of them below, as `kiln main / clang` in line:column (`<nl>` = newline):
- D `mk(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())`; S `from(std::source_location::current())`; A `pos()`; G `ag(Agg{})`.

| form | D | S | A | G |
|---|---|---|---|---|
| `X` | 84:46 / 84:46 | 85:30 / 85:30 | 86:25 / 86:25 | 90:32 / 90:32 |
| `ID(X)` | 101:23 / 101:84 | 102:23 / 102:63 | 103:23 / 103:31 | 107:23 / 107:35 |
| `ID(   X   )` | 118:26 / 118:93 | 119:26 / 119:72 | 120:26 / 120:40 | 124:26 / 124:44 |
| `ID(<nl>     X)` | 135:26 / 136:64 | 137:26 / 138:43 | 139:26 / 140:11 | 147:26 / 148:15 |
| `ID(<nl>   X<nl>  )` | 169:35 / 171:3 | 172:35 / 174:3 | 175:35 / 177:3 | 187:35 / 189:3 |
| `NEST(   X)` | 220:25 / 220:91 | 221:25 / 221:70 | 222:25 / 222:38 | 226:25 / 226:42 |
| `NEST(<nl>  ID(X)<nl> )` | 237:28 / 239:2 | 240:28 / 242:2 | 243:28 / 245:2 | 255:28 / 257:2 |
| `NEST(  ID( ID(X) )   )` | 288:29 / 288:107 | 289:29 / 289:86 | 290:29 / 290:54 | 294:29 / 294:58 |
| `      OBJ_x` | 305:30 / 305:30 | 306:30 / 306:30 | 307:30 / 307:30 | 311:30 / 311:30 |
| `   FN_x(  )` | 322:26 / 322:33 | 323:26 / 323:33 | 324:26 / 324:33 | 328:26 / 328:33 |
| `FN_x(<nl>   )` | 339:26 / 340:4 | 341:26 / 342:4 | 343:26 / 344:4 | 351:26 / 352:4 |
| `  BI_x` | 373:31 / 373:31 | 374:31 / 374:31 | 375:31 / 375:31 | 379:31 / 379:31 |
| `BF_x(<nl>  )` | 390:32 / 391:3 | 392:32 / 393:3 | 394:32 / 395:3 | 402:32 / 403:3 |
| `TW2(  X)` | 424:27 / 424:91 | 425:27 / 425:70 | 426:27 / 426:38 | 430:27 / 430:42 |
| `TW1(<nl>  X)` | 441:27 / 442:61 | 443:27 / 444:40 | 445:27 / 446:8 | 453:27 / 454:12 |
| `ALIAS   (X )` | 475:26 / 475:94 | 476:26 / 476:73 | 477:26 / 477:41 | 481:26 / 481:45 |
| `ALIAS<nl>  (<nl>X<nl> )` | 492:29 / 495:2 | 496:29 / 499:2 | 500:29 / 503:2 | 516:29 / 519:2 |
| `STR(  X )` | 560:30 / 560:95 | 561:30 / 561:74 | 562:30 / 562:42 | 566:30 / 566:46 |
| `HEAD X )` | 577:25 / 577:89 | 578:25 / 578:68 | 579:25 / 579:36 | 583:25 / 583:40 |
| `HEAD<nl> X<nl>    )` | 594:28 / 596:5 | 597:28 / 599:5 | 600:28 / 602:5 | 612:28 / 614:5 |
| `CAT(I,D)( X )` | 645:31 / 645:100 | 646:31 / 646:79 | 647:31 / 647:47 | 651:31 / 651:51 |
| `EVAL(DEFER(ID)(X)  )` | 662:26 / 662:102 | 663:26 / 663:81 | 664:26 / 664:49 | 668:26 / 668:53 |
| `VAO(X )` | 679:26 / 679:89 | 680:26 / 680:68 | 681:26 / 681:36 | 685:26 / 685:40 |
| `PRG( X )` | 696:27 / 696:91 | 697:27 / 697:70 | 698:27 / 698:38 | 702:27 / 702:42 |
| `ID(X /* c */ // d<nl> /* e */ )` | 713:28 / 714:10 | 715:28 / 716:10 | 717:28 / 718:10 | 725:28 / 726:10 |
| `ID(X \<nl>    )` | 747:27 / 748:5 | 749:27 / 750:5 | 751:27 / 752:5 | 759:27 / 760:5 |
| `I\<nl>D(X)` | 781:32 / 782:61 | 783:32 / 784:40 | 785:32 / 786:8 | 793:32 / 794:12 |
| `ID(	X	)` | 815:24 / 815:87 | 816:24 / 816:66 | 817:24 / 817:34 | 821:24 / 821:38 |
| `(ID(0), X)` | 832:63 / 832:63 | 833:47 / 833:47 | 834:42 / 834:42 | 838:49 / 838:49 |
| `ID(ID(0)), ID(<nl>1), X` | 850:26 / 850:26 | 852:10 / 852:10 | 854:5 / 854:5 | 862:12 / 862:12 |
| `CMDID(  X )` | 883:24 / 883:91 | 884:24 / 884:70 | 885:24 / 885:38 | 889:24 / 889:42 |
| `HID(<nl>X )` | 900:29 / 901:60 | 902:29 / 903:39 | 904:29 / 905:7 | 912:29 / 913:11 |
| `VA([] { return X; }() )` | 934:30 / 934:109 | 935:30 / 935:88 | 936:30 / 936:56 | 940:30 / 940:60 |

In a wrong form 15 of the 17 expressions are wrong. The other two (`Ctr().p()` and `Agg()`) use a constructor's position outside the macro and agree.
Forms with 17 of 17 correct today: no macro, object-like macros (also one whose body invokes `ID`), and a use after an unrelated invocation.

Other rows (kiln main -> clang):
| row | kiln main -> clang |
|---|---|
| `#define CALLO(f) f(` : `CALLO(pos) )` / `)` on the next line | 27 -> 36 / 30 -> 39, the end of `CALLO(pos)`, not the call's `)` |
| `pos ID(  ())` (callee outside the macro) | 28 = 28, agrees |
| `ID(pos) ()` ; `CAT(po, s)()` ; `CAT(po, s() )` | 28 -> 34 ; 30 -> 39 ; 28 -> 40 |
| pasted builtins `mk(CAT(__builtin_, LINE)(), CAT(__builtin_, COLUMN)(), ...)` | 59 -> 81 |
| `ci(ID("x"))` ; stringized `ci(SZ( a b ))` ; `SZ` over three lines | 33 -> 39 ; 30 -> 38 ; 969:33 -> 971:3 |
| `ID(fo).m()` (M) ; `fo.ID(m)()` (M) | 22: 39 = 39, 19: 32 -> 37 ; 22: 36 -> 40, 19: 33 = 33 |
| (M) without a macro, `fo.m()` | 22: 97:28, 19: 97:25; kiln already does both |
| `#line 5000 "foo.h"`, then `ID(<nl> pos() )` | 5000:26:foo.h -> 5001:8:foo.h |
| `# 6000 "mark.h" 1`, then `ID(<nl> sl() )` | 6000:24:mark.h -> 6001:7:mark.h |
| `#line 7000 "mid.h"` INSIDE the arguments | 6004:26:mark.h -> 7000:3:mid.h (the FILE changes too) |
| header inline function `HID(<nl>    pos())`, called from the main file, also as `ID( hdr() )` | 30:35:pre.h -> 31:10:pre.h |
| templates, value fixed in the pattern / dependent argument / `Agg{}` / escalating call to a consteval function | 996:47 -> 997:9 / 998:47 -> 61 / 1002:47 -> 61 / 1007:48 -> 57 |
| function template or class with its constructor produced by a macro | 1009:1 -> 11 ; 1011:1 -> 13 |
| lambda default argument, call in a macro | 981:25 -> 982:4 |
| template default argument, NTTP, enumerator, array bound, bit-field width | 19 -> 43, 30 -> 54, 16 -> 40, 45 -> 69, 4 -> 8 (sizeof) |
| `ID( Base b;  )`, `ID( new Base  )`, `ID( throw Base();  )`, macro-made constructor calling a base | 14 -> 27, 24 -> 38, 19 -> 38, 22 -> 47 |
| coroutines: `ID( co_await 1 )`, `co_yield`, `await_resume`, `RT(  )` = `co_return`, a coroutine whose definition is a macro | 21:30 -> 45, 25:19 -> 35, 24:26 -> 43, 26:6 -> 11, 28:1 -> 15 |

No invocation spans two files: when a function-like macro's name ends an included file and `(` follows in the includer, clang 22 and kiln both
reject it (undeclared identifier). So `__builtin_FILE` differs between start and end only with `#line` inside the arguments.

### Programs from the brief (values for the text as written / after `llvm` -> `mason`)
| program | clang 22 | clang 19 | kiln main 22 | kiln main 19 | throwaway 22 and 19 |
|---|---|---|---|---|---|
| (1) `source_location::current().column()` in `ID(llvm::nd(...))` | 73/74 | 73/74 | 20/20 | 20/20 | 73/74 |
| (2) `__builtin_COLUMN()`, C++20 and C++17 | 51/52 | 51/52 | 20/20 | 20/20 | 51/52 |
| (3) builtin in the macro body | 34/35 | 34/35 | 20/20 | 20/20 | 34/35 |
| (4) default argument in a template | 55/56 | 55/56 | 37/37 | 37/37 | 55/56 |
g++ 14: (1) 20/20, (4) 37/37. The text of (3) was not in the brief; mine is
`#define ID(c) (c + __builtin_COLUMN())` / `int main() { int a[ID(llvm::nd(0))]; return sizeof(a) / 4; }`. (4) is 55/56, not the reporter's 58/59, because my file
follows the brief's text; the change of one is the same.

c1, c2, c3 (from the probes branch): clang 22 = 19 = throwaway at both levels, and the measured values in the brief are all reproduced:
c2 clang 45 7 55 8 35 10 26 25 32 32 52, kiln main 20 6 21 8 22 9 26 25 32 29 24; c3 clang 6 8 13 30 42 18 21 9 25, kiln main 6 8 12 23 24 16 20 19 25.

### PCH, modules, other modes
Header / module with macro uses in constants, inline functions, templates, default arguments and member initializers; the consumer uses them in its own macros.
| mode | clang 22 = 19 | kiln main | throwaway |
|---|---|---|---|
| textual include, 19 rows | yes | 18 wrong | = clang at 22 and 19 |
| PCH (snapshot accepted), 19 rows | yes | 18 wrong | = clang at 22 and 19 |
| module with a global module fragment (28 of 37 declarations not carried by the image), 19 rows | yes | 18 wrong | = clang at 22 and 19 |
| module fully carried by `-fkiln-bmi-image` (census: 15 of 15), 11 lines of output | yes | wrong | = clang at 22 and 19 |
| libc++ (both tables, 684 rows) | yes, except the 5 (M) rows | not run | = clang at 22 and 19 |
| C (`-x c`, c1 plus `__builtin_LINE`) | clang 22 accepts | 3 errors | accepts |

## 3. Does the rule explain every row?
Yes for 684 of 684 when "where it is used" is read as clang's use location, which kiln already has: every row without a macro agrees today. Two notes:
- EXCEPTION to the brief's wording: `P d3(P p = ID( cv(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())  ))` with `cv` consteval. `d3()` and `ID( d3()  )`
  both give 6:86, the end of the invocation INSIDE the default argument, in both clangs. The same for a member initializer (rows M1q, M2q).
- For a member call the use is the member name at 22 and the start of the object expression at 19 (5 rows). kiln already follows the level.
- "End" is the START of the last token: the `)` of a function-like invocation, the name of an object-like one.
- Function names keep the start position for lambdas (1b).

## 4. Proposed change
`SourceManager::expansion_last_token_loc(loc)`, used in `record_source_loc` only (path use, value and logged read). Everything else keeps `loc`.
```
pub fn expansion_last_token_loc(&self, mut loc: Loc) -> Loc {
    while loc.is_macro() {
        let Some(e) = self.expansion_info(loc) else { return Loc::INVALID };
        loc = match e.kind {
            // function-like: the span ends one past `)`
            ExpansionKind::Macro { name } if e.expansion.hi != name.hi => Loc(e.expansion.hi.0 - 1),
            _ => e.expansion.lo,
        };
    }
    loc
}
```
Built once (release). The worktree is back at main; the change is in throwaway.patch.

Nothing else moved, old build against new build:
- 11,368 files of tests/conformance, codegen and debuginfo, `-fsyntax-only -Wall -Wextra`: 6,065 print something, 0 real differences (5 crash tests print a random file name).
- The same files, `-g -O0 -S -emit-llvm`: 6,433 give IR; ONE differs, by a corrected value: conformance/dcl.fct.def.general/predefined-enclosing-params-written-run.cpp,
  `source_location` column 3 -> 56 inside a macro. Its expected output does not hold the column. (The path of kiln's own resource headers differs between
  the two builds and was filtered out; the other 5 are the same crash tests.) Flags were `//@ std:` plus `//@ args:`, not the full test runner.
- The table and coroutine programs with `-g`: 20,857 location and scope metadata lines, 0 differ.

Formats: no snapshotted type changes, so the PCH schema hash and the image layout stay. But files made by an old kiln hold old VALUES:
- PCH: checked. A different compiler path is refused and the header is processed again. With the binary REPLACED at the same path (both builds say
  `kiln 1.4.0 -`) the old PCH is accepted: header values stay at the start (h1 8:25), consumer values are at the end.
- Module image: checked. An old image is accepted by the new kiln: positions are recomputed (h1 5:44, correct), but a folded `constexpr int` stays 35 (clang 60)
  and an array bound stays 240 bytes (clang 340).

## 5. Tests that pin a wrong value
- tests/conformance and tests/codegen: the 70 files that name one of these builtins, `source_location` or `contract_violation`, with both builds, no oracle:
  63 pass, 2 fail, 5 skipped, the same for both builds. The two failures are also there on main. The 5 skipped need GCC 16: contract-constify-object,
  contract-constify-run, real-meta-options, source-location-of-include-path, workload-names.
- Rust tests: searched for these builtins next to macros in kiln_driver, kiln_parse, kiln_sema and kiln_source. I found no expected value from inside a macro.
  Not run: kiln_driver `exact_path_*`, kiln_parse `friend_view` / `ns_qual_lookup`, kiln_source `unit`.
- Text to correct with the fix: the doc comment of `record_source_loc` says clang's `getExpansionRange(Loc).getEnd()` is "kiln's expansion location".

## Not run
aarch64 (this host is x86_64); GCC 16 (contract sites, `source_location_of` inside a macro: a reading only); header units; `-fkiln-source-path-style=gcc` with `#line`
inside an invocation; the exact-path before / after check on the client's rename; all-headers sweeps, written_refs goldens and Rust test suites (step 2).

## Rulings needed
1. Contract sites, `std::meta::source_location_of` and `meta::exception` keep the START (GCC is their oracle). My proposal: yes.
2. Old PCH / module files (section 4). My proposal: bump IMAGE_VERSION (225 -> next) and add one component to the PCH identity (spec/pch.md "Identity", as was done
   for closure numbering, declaration use marking and others "including when the producer lacks a commit ID"). A stale constant is a silent wrong value. The PCH
   line names a commit only when `KILN_GIT_SHA` is set at build time (kiln_pp/src/bmi.rs:65), so builds without it cannot tell each other apart. FORMAT_VERSION does not move.
3. The exact-path log records the END position of the read (section 1d). My proposal: yes.
4. GO for step 2.

Files: t/gen.py, t/gen2.py (generators), t/table.cpp, t/extra.cpp, t/pre.h, t/coro.cpp, t/fnname.cpp, t/cl/, t/c123/, t/pm/, TABLE.txt (all 684 rows, every
compiler and level), corpus.py, corpus.log, filt.py, throwaway.patch.
