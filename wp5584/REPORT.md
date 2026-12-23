# WP-5584 step 1: static-initialization verdict taken at the end of the unit

Report only; no product code. Baseline: kiln main 15068a2d8. Oracles: clang 22.1, clang 19.1.7, g++ 14.2. Host x86_64, `--target=x86_64-unknown-linux-gnu`, `-O0 -w`, `-std=c++20` unless said. kiln answers are at the default level (22); level 19 was run beside it and never differed on the programs.
"Shown" = a program or a throwaway change showed it. "Reading" = code reading only. "Prototype" = the throwaway change in `instrument.patch` that implements the proposal of (c); it is not product code.

## 1. EXPOSURE COUNT

**Both counts are 0 on every unit measured.**

| units | variables with a fact (level 22) | (f) of the later message: `constant` today, not constant at the declaration | (f) of the brief: would get the "undecided" mark | fact word changes under the proposal |
|---|---|---|---|---|
| libstdc++ all headers, C++17 / 20 / 23 | 819 / 2430 / 2758 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| libc++ all headers, C++17 / 20 / 23 | 477 / 1245 / 1514 | 0 / 0 / 0 | 0 / 0 / 0 (*) | 0 / 0 / 0 |
| 20 LLVM Support files, C++17 | 16,258 | 0 | 0 | 0 |
| all 137 LLVM Support files, C++17 | 103,748 | 0 | 0 | 0 |

Level 19 on the six header units: 822 / 2503 / 2834 and 489 / 1389 / 1684 facts, same zeros. The Support files were counted at level 22 only.
(*) The raw detector flags 1 variable in libc++ C++23: `format_kind` (`__format/range_format.h:44`). It is a false positive: the "later" entity is the closure type of the lambda in the variable's own initializer.

No variable on these units is `early-static` today, so none of the `const` forms of (b) occur there either. In the 20 files, 16,248 facts are `constant` and 10 `dynamic`; the 10 are dynamic at both moments.

**Units.**
- libstdc++ 14: `#include <bits/stdc++.h>`. Extra unit with every public header by name (C++17 without `<coroutine>`, an error there): 821 / 2437 / 2760 facts, 0 and 0.
- libc++ 22 (`-stdlib=libc++`): the repository's ready list `bench/pch/lcx.h` (106 headers). Extra unit with every header of the directory: 477 / 1245 / 1516 facts, 0 and the same false positive in C++23.
- LLVM 19.1.7 `llvm/lib/Support`: 137 of the 142 files. Not compiled: CRC, CommandLine, Compression, Path, Signals (my generated `config.h` lacks what they need). The 20 are the largest by size: UnicodeNameToCodepointGenerated, APFloat, VirtualFileSystem, APInt, YAMLParser, KnownBits, xxhash, Z3Solver, raw_ostream, YAMLTraits, Unicode, ConvertUTF, JSON, MemoryBuffer, SourceMgr, APFixedPoint, StringRef, ARMAttributeParser, OptimizedStructLayout, CrashRecoveryContext.

**Method.** An instrumented build evaluates each static/thread variable's initializer when it is attached (the declaration, or the instantiation of the definition), again at the end of the unit, and prints both beside the recorded fact. For the mark it also compares the moment every entity reachable from the initializer was defined with the variable's first point of instantiation. The last column is a second, independent count: the fact words of today's code against the prototype's.

**Why the zero can be trusted.**
- It keys by variable, not by expression. On the shared-initializer programs of section 2 it gives the two instantiations different verdicts, alone and planted at the end of both header units in C++17/20/23. So no recount was needed.
- Two controls planted in both header units (one of each kind) are found, at every standard and level.
- On the programs of (b) it gives the known answer, except `n02_program2`, where the verdict count finds the variable but the mark's detector does not (see (e)).
- Every counted variable with an initializer has a verdict at its declaration. The few without one (1 in libc++, 9 in the 137 files) have no initializer and are zero-initialized.
- The fact words of the instrumented and the baseline build are identical on the 20 files.

**What it does not cover:** templates these units never instantiate, and code outside these libraries.

**kiln's own tests** (12,081 `.cpp` files with their own flags, 7,175 compile alone, 213,588 facts): 5 variables in 4 files change verdict, all `const` or `constexpr` (`expr.const/initializer-not-yet-seen.cpp`, `initializer-not-yet-seen-siblings.cpp` (2), `constant-p-memo-across-definition.cpp`, `meta.reflection.access.queries/is-accessible-neg.cpp`). A sixth hit, `ext.kiln.host_call/host-call-order.cpp:60`, is made by the instrument: it evaluates a host call twice. The mark's detector flags 85 variables; 46 name only a closure on the variable's own line, and for the other 39 I read the sources: none names something defined after the first use. 33 of those are in one `import std.compat` test, so the detector does not handle imported declarations yet.

## 2. The shared arm: honour `NotConstant`, one fold per variable

This part is the split with WP-5606, as ruled (WP-5584 first and owner of the last arm of `fold::prepass`; WP-5606 on its head).

**Same code path as WP-5606? Yes in code generation, no in sema.** Shown: with the declaration's verdict also recorded for automatic `const` integral locals, the same arm corrects `o_ac`, `t_ac`, `t_lac`.

**Cause 1.** Sema records `NotConstant` for a `const` variable at its declaration, but the last arm drops it and evaluates again with every definition visible.

**Cause 2.** An initializer in a template that does not depend on a parameter is one shared expression for all instantiations. The prepass keys variables (`inits`) and results (`Folds::expr`) by expression, so all instantiations get one answer. Shown for every kind below: the fact word is right per variable and the emitted code is still wrong until the fold is per variable.

```
constexpr int f(int);
template<class T> auto t(){ static const int v=f(0); const int*p=&v; return *p; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
```
clang 22, clang 19, g++: 61. kiln: 36, option on or off. Fact words today: `t<int>` early-static, `t<long>` constant, so the record already contradicts the code. Prototype: 61.

Same shape per variable kind (`D` = the form; the template is used with `int` before `f` is defined and with `long` after; result = int + long/5):

| form | clang 22 / 19 / g++ | kiln off / on | prototype | fact today: early use, late use | proposed |
|---|---|---|---|---|---|
| static local | 61 / 61 / 61 | 36 / 36 | 61 | constant, constant | early-static, constant |
| static const local, direct read | 61 / 61 / 61 | 61 / 61 | 61 | early-static, constant | early-static, constant |
| static const local, read through a pointer | 61 / 61 / 61 | 36 / 36 | 61 | early-static, constant | early-static, constant |
| thread_local local | 61 / 61 / 61 | 36 / 36 | 61 | constant, constant | early-static, constant |
| static in a lambda | 61 / 61 / 61 | 36 / 36 | 61 | constant, constant | early-static, constant |
| static in a member function of a specialization | 61 / 61 / 61 | 36 / 36 | 61 | constant, constant | early-static, constant |
| static const int& local | 61 / 61 / 61 | 36 / 36 | 61 | constant, constant | dynamic, constant |
| static aggregate local | 61 / 61 / 61 | 36 / 36 | 61 | constant, constant | early-static, constant |
| variable template, implicit | 36 / 36 / 61 | 36 / 36 | 36 | constant, constant | constant, constant |
| variable template, explicit instantiation | 61 / 61 / 61 | 36 / 36 | 61 | constant, constant | dynamic, constant |
| const variable template | 61 / 61 / 61 | 36 / 36 | 61 | early-static, constant | dynamic, constant |
| static data member, implicit | 36 / 36 / 61 | 36 / 36 | 36 | constant, constant | constant, constant |
| static data member, explicit instantiation | 61 / 61 / 61 | 36 / 36 | 61 | constant, constant | dynamic, constant |
| static const data member | 61 / 61 / 61 | 36 / 36 | 61 | early-static, constant | dynamic, constant |
| inline static data member, implicit | 36 / 36 / 61 | 36 / 36 | 36 | constant, constant | constant, constant |
| inline static data member, explicit instantiation | 61 / 61 / 61 | 36 / 36 | 61 | constant, constant | dynamic, constant |

Notes: for the implicitly instantiated non-const members and variable templates clang itself gives 36 (it instantiates both at the end of the unit); g++ gives 61. Those early instantiations are the "undecided" case of (e). With the use order swapped the local forms give 41 in all three compilers, 36 in kiln except the direct `static const` read, 41 in the prototype.

**What the change consists of** (all in the prototype; a sketch, not reviewed code):
1. The last arm evaluates only a variable that sema left `NotEvaluated`; a recorded `NotConstant` goes to the fallback fold outside a constant context, or to nothing when clang emits eagerly (see (c)). The arm must keep evaluating `NotEvaluated` variables that sema never judges, such as the hidden reference of a range-for. An earlier version of the prototype skipped them and lost the constant binding in two of kiln's tests (`codegen/loop_hints_o1.cpp`, `written_refs/token-less-range-for.cpp`); the exit codes did not show it, the IR comparison did.
2. A result per variable beside the result per expression. Where the variables sharing an expression disagree, the expression has no result of its own. 15 lookups in 4 files of kiln_codegen (`expr.rs` 5, `global_init.rs` 4, `module.rs` 4, `tls.rs` 2) and two places inside `fold.rs` (reads of a static const, constant destruction) ask by variable.
3. In kiln_oven, `resolve_var_in` evaluates a `NotConstant` variable's initializer again when a fold reads it. For a variable clang emits eagerly it must not: without this, `q02_read_in_function` and two of the client programs in (g) stay wrong although the variable itself is emitted dynamically (shown: 55 before this change, clang's answer after).

**Split.**

| part | package |
|---|---|
| last arm honours a recorded `NotConstant`, whatever the variable's storage | WP-5584 |
| fold keyed per variable, automatic variables included | WP-5584 |
| no later re-evaluation of a failed static/thread variable (point 3) | WP-5584 |
| verdict at the declaration for static and thread storage; fact word from it; mark | WP-5584 |
| verdict at the declaration for automatic `const` integral/enum locals and references | WP-5606 |
| no later re-evaluation of a failed automatic local (its switch `l`) | WP-5606 |
| front-end part, public accessor, dump word | WP-5606 |

**The automatic 61/36 program cannot pass at WP-5584's head.** `const int v=f(0); return +v;` stays 36 with this package alone, because nothing records a verdict for an automatic local; it is 61 as soon as WP-5606's recording is added (both shown). The ruling names it as a WP-5584 test. See ruling 1.

**The three static programs that WP-5606's part alone would break:**

| program | clang 22 / 19 / g++ | kiln today off / on | WP-5606's `d p r` | + its `l` | + its `s` | WP-5584 prototype | fact today | proposed |
|---|---|---|---|---|---|---|---|---|
| `o_sc` | 55 / 55 / 55 | 55 / 55 | 55 | **30** | 55 | 55 | early-static | dynamic |
| `t_sc` | 55 / 55 / 55 | 55 / 55 | 55 | **30** | 55 | 55 | early-static | early-static |
| `m_static` | 55 / 55 / 55 | 55 / 55 | 55 | **30** | 55 | 55 | early-static | dynamic |

They are right today only because the read folds; the emitted object is already wrong: `@v` is `constant i32 30` in all three. clang 22: `global i32 0` plus a guard for `o_sc` and `m_static`, `constant i32 55` for `t_sc`. The prototype emits what clang emits. (The switch columns were run with that package's own trial binary.)

```
// o_sc
constexpr int f(int); int g(){ static const int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
// t_sc
constexpr int f(int); template<class T> auto sl(){ static const int v=f(T()); return v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
// m_static
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ static const int v=flag(Tag{}); Inj<int> inj; (void)inj; int a[v]; return sizeof a/sizeof *a; }
int main(){ return g(); }
```

**Correction to the message's item (h):** "`static const int` is already right (55)" holds for direct reads only. Read through its address it gives 30 where the others give 55 (`h03b_static_const_addr`). With the facts option on kiln gives 55, so the option changes emitted code today, against spec/ast.md section 25. That happens in 11 of the 80 programs of appendix A; with the prototype in none.

## (a) Where the fact is decided, and why at the end

`Sema::record_static_init_facts` (`crates/kiln_sema/src/static_init_facts.rs`), called once from `Parser::end_translation_unit` after the pending instantiations. The spec gives the reason (25.2): only then do the instantiated static members, variable template specializations and static locals all exist. It is not about `extern` or tentative definitions: an `extern` declaration followed by a definition is one entity, decided on the declaration that holds the initializer, and C records no facts.

Per variable: a recorded `Value` gives `constant`; a recorded `NotConstant` gives `early-static` if it folds outside a constant context, else `dynamic`; `NotEvaluated` is **evaluated there and then**. A plain `int v = f();` is never evaluated at its declaration (only `constexpr`, `constinit` and `const` integral variables are), so it always takes the last branch. With the option off, `fold::prepass` does the same at the same moment.

The verdict to reuse sits in `act_on_init` / the no-initializer path of `crates/kiln_sema/src/decl.rs` (`check_constexpr_init`, `fix_const_int_init`, `check_constinit`). Instantiated variables pass through the same function. Two kinds do not and must be covered separately: the holding variables of structured bindings and file-scope compound literals.

## (b) Every way the two moments differ

80 programs, each run on clang 22, clang 19, g++ and kiln. clang 22 and 19 emit the same static data on all of them. Default kiln gives a wrong exit code on 55 (3 are automatic locals, WP-5606; 2 are programs clang does not link); 14 more differ from clang only in the emitted form. Full sources and IR in appendix A, which can be forwarded alone.

| what is defined or completed later | programs | differs |
|---|---|---|
| constexpr function | n01, n03-n20, h*, o_*, t_s* | yes |
| friend defined by a later class template instantiation | n02 (clang and g++ 7, kiln 50), m_static | yes |
| `extern const` then definition; static data member; inline constexpr member | r01, r02, r03, r15 | yes |
| explicit specialization of a member / function template | r07, r09 | yes |
| explicit specialization of a variable template | r04 | no: ill-formed after the implicit instantiation, all reject |
| definition of a variable template / member template / function template / member function | r05, r06, r08, r10 | yes |
| callee reached through another function | r16 | yes |
| class completed later | r12, r17 (evaluation needs the complete class) | yes |
| class completed later, only its address used | r11 | no |
| `weak` attribute added later | r13 | yes, **the other way**: constant at the declaration, `dynamic` today (kiln exits 0, clang 1) |
| constexpr destructor defined later | r18, r19 | the **destruction** word: `constant` today, clang registers the destructor |
| array bound completed later | r14 | no: kiln says dynamic at both moments, clang emits it statically. A separate defect |
| instantiation placed at the end of the unit | t01, t03, t05, h15 | no difference in kiln or clang (30, static); g++ 55. This is the undecided case |
| explicit instantiation or specialization before the definition | t06, t07, t08 | yes |

## (c) The moment proposed, per kind

The verdict is taken **once, when the variable's initializer is complete**, and never revised.

| variable | moment | if constant | if not constant |
|---|---|---|---|
| namespace scope, static data member (also `thread_local`) | its definition | `constant` | `dynamic`; `early-static` only if clang defers the variable (below) |
| const / reference static member or variable template specialization | instantiation at the first use that needs the value | `constant` | `dynamic` |
| other implicitly instantiated static members and variable templates | end of the unit, as clang | `constant`, with the mark if (e) applies | `dynamic` |
| explicit instantiation / specialization | where it is written | `constant` | `dynamic` |
| static / `thread_local` local of an ordinary function | its declaration | `constant` | `dynamic` |
| the same in an inline, in-class, internal-linkage, template or lambda function | its declaration, or the instantiation of the body | `constant` (mark if (e) applies) | `early-static` if it folds outside a constant context, else `dynamic` |

**Decision (2) needs a correction.** clang does not simply read the cached failure. Reading of clang 19.1.7: on failure `checkForConstantInitialization` clears the evaluated state "to allow re-evaluation as a non-constant initializer", and `tryEmitPrivateForVarInit` evaluates again, outside a constant context, when the variable is **emitted**. An eagerly emitted variable is emitted before the later definition, so it is dynamic. A deferred one is emitted at the end of the unit, sees the definition, and is static with 55. The programs agree: `h01` (ordinary function) `global i32 0` plus a guard; `h08` (inline function), `h04`, `h06`, `t_s` `global i32 55`, no guard. So `EarlyStatic` is needed for exactly these deferred forms, plus the ones it exists for today.
clang 22's source was not read; its output is the same on every program.

Eager, as implemented in the prototype: non-discardable linkage; or discardable (internal, inline, implicitly instantiated) with an initializer that may have side effects in clang's sense, which any call has. `r15` (`static int v = a;`, no call) is the deferred namespace-scope case.

**What changes in emitted code.**
- All-headers units: nothing. IR (`-O0`, option off) is identical with the prototype off and on for both libraries at C++17/20/23; as include-only units they emit no variables.
- 137 Support files: IR identical for all.
- kiln's tests: IR identical for 7,169 of 7,175 files. One differs: `meta.reflection.extract/references-run.cpp`, two references initialized by `extract<int&>`, dynamic today with the option off, static under the prototype (and today with the option on); its exit code stays right. Five gave no comparison: 2 are rejected by the baseline too, 1 is a deliberate crash test, 2 are stress tests that ran out of time (one also exceeds 50 s with the baseline; the other timed out the same way in the earlier runs, not timed alone).
- Moved facts by kind, all-headers units: none of any kind. Test corpus: 4 namespace-scope `const`, 1 `constexpr` static member.
- `ir_vs_clang` and the other cargo tests were **not run** with the prototype.

**Against clang on the 80 programs** (option off and on, 160 comparisons of exit code, static data and initializer count): the prototype differs in 18 at both levels; in 12 with WP-5606's recording added. The 12: `h07` (below), `r05`/`r06` (clang does not link them; kiln and g++ exit 9), `r14` (separate defect), `r18`/`r19` (destruction). Option on and off now give the same IR on all 80.
`h07`: same exit code, but clang emits a guard. Reading: another part of clang asked for the value earlier and that failure stayed cached; the sibling `t_sc` differs only in how the variable is read. Following this exactly would mean copying clang's evaluation cache.

**Cost to expect.** Every static variable is evaluated at its declaration also with the option off; not measured. Host-call evaluations (`spec/host-calls.md`) of non-constexpr variables move from the end of the unit to the declaration.
**Precompiled headers** (reading): the prefix would now hold verdicts for its variables. `VarData.eval` is already in the snapshot, so no format change is expected; not tested.

## (d) The constant value

It exists and is reachable. `VarData.eval` holds `Value(id)` and the value is in `ast.consts`, both public. `Ast::object_value(d)` returns the id through redeclarations; it answered for namespace, member, local and variable-template variables in the probe of section (i).

What is not truthful today: the value is the one of the end of the unit (30 for a variable clang computes at run time); it is present for variables whose fact is `dynamic` because the value names an automatic object; it is absent for a variable without initializer or with trivial default construction (`constant`, zero), and for `early-static`.

A truthful accessor is small, after the moment is fixed: return the value only when the fact is `constant` without the mark, say "zero" for the no-value case, refuse patterns. No new storage. It should share its code with the accessor ruled for WP-5606.

## (e) Detecting "undecided" without a second evaluation

The lead works. Keep a counter; note its value when a function body, variable definition or class completion is finished, and when a variable (or the function around a local) is first needed. At the verdict, if it is constant, walk what the initializer reaches; anything defined after the first need gives the mark. Four refinements were needed on real code: a specialization counts by its pattern, an explicit specialization by itself, an implicit member by its class, and an entity inside an instantiation by the pattern around it. Closures in the variable's own initializer must be left out.

It misses:
- an entity defined by a class template instantiation (a friend): its pattern is old (`n02`'s shape);
- attributes added later (`weak`) and array bounds completed later;
- imported declarations, which have no moment of their own (false positives in the module test above).

It over-marks: it walks everything reachable, not what the evaluation used, so a class completed later whose address alone matters is flagged (`r11` shows 6 late entities with an unchanged answer; it is not an instantiation, so it gets no mark).

**Encoding** (reading): the fact has 3 initialization bits (values 0 to 4 used) and 3 reason bits used only for `not-evaluated`. The mark can be one reason bit on `constant`: nothing moves, and an old reader still sees `constant`. A new value 5 would also move nothing, but an old reader would see no fact. Module images mask the bits, so no format change is expected.

## (g) The six client programs, and how their fact is read

The dump shows no line for `X<int>::m` because the default dump prints only declarations of the main file and `m` is defined in `d.h`. `-fdump-ast=all-files` prints it, as does the same program in one file. The API is `Ast::static_init_fact(d)`.

`X<int>::m` (`X<long>::m` is `dynamic` in all, today and proposed):

| program | fact today | verdict at its moment | uses something defined later | proposed |
|---|---|---|---|---|
| late_constexpr pre, post | constant | constant | yes | constant + mark |
| late_constexpr_ctl pre, post | constant | constant | yes | constant + mark |
| late_constexpr_twin, _const_twin pre, post | constant | constant | no | constant |
| late_constexpr_const pre, post | early-static | not constant | yes | dynamic |
| late_constexpr_const_ctl pre, post | early-static | not constant | yes | dynamic |

Exit codes (clang 22 / clang 19 / g++ / kiln / prototype): `_const` pre 5 / 5 / 5 / **55** / 5, post 55 in all; `_const_ctl` pre and post 5 / 5 / 5 / **55** / 5. The other eight: kiln, the prototype, clang 22 and clang 19 all give 55; g++ gives 5 for `late_constexpr` pre and `late_constexpr_ctl` pre and post, which are the undecided case.

## (h) Block-scope forms: fact words

| form | fact today | proposed |
|---|---|---|
| `static int`, ordinary function (`h01_static`) | constant | dynamic |
| `thread_local int` (`h02_thread_local`) | constant | dynamic |
| `static const int` (`h03_static_const`) | early-static | dynamic |
| `static const int&` (`h12_static_ref`) | constant | dynamic |
| static aggregate (`h16_static_agg`) | constant | dynamic |
| `static int`, inline function (`h08_inline_fn_static`) | constant | early-static |
| `static int`, static function (`h09_static_fn_static`) | constant | early-static |
| `static int`, in-class member function (`h11_member_inline_class`) | constant | early-static |
| `static int`, lambda at namespace scope (`h13_ns_lambda_static`) | constant | early-static |
| `static int`, function template (`h04_tmpl_static`) | constant | early-static |
| `thread_local int`, function template (`h05_tmpl_thread_local`) | constant | early-static |
| `static int`, lambda in a function template (`h06_tmpl_lambda_static`) | constant | early-static |
| `static const int`, function template (`h07_tmpl_static_const`) | early-static | early-static |
| `static int`, member function of a specialization (`h10_member_of_spec`) | constant | early-static |
| function template first used after the definition (`h14_tmpl_late_control`) | constant | constant |
| function template with a written return type, used before, instantiated at the end (`h15_tmpl_int_ret`) | constant | constant + mark |

**Does the mark cover them? Yes, as a rule per variable.** A local's first point of instantiation is that of the function around it, so static locals, `thread_local`, lambda bodies and member functions of specializations are covered (`h15` is marked by the detector). Automatic locals carry no fact, so no mark.

## (i) What the verdict accessor answers for a pattern and for each instantiation

One shared initializer `f(0)`, `<int>` instantiated before `f` is defined and `<long>` after. Read today through `static_init_fact` and `VarData.eval` / `object_value`:

| variable | pattern today | `<int>` today | `<long>` today | `<int>` proposed | `<long>` proposed |
|---|---|---|---|---|---|
| `static const int` local | no fact; `NotConstant` | early-static; `NotConstant` | constant; value 30 | early-static; `NotConstant` | constant; value 30 |
| `static int` local | no fact; `NotEvaluated` | **constant; value 30** | constant; value 30 | early-static; `NotConstant` | constant; value 30 |
| `const` variable template | no fact; `NotConstant` | early-static; `NotConstant` | constant; value 30 | dynamic; `NotConstant` | constant; value 30 |
| `static const` data member | no fact; `NotConstant` | early-static; `NotConstant` | constant; value 30 | dynamic; `NotConstant` | constant; value 30 |
| variable template, `static int` member | no fact; `NotEvaluated` | constant; value 30 | constant; value 30 | constant + mark; value 30 | constant; value 30 |
| automatic `const int` (WP-5606) | no fact; `NotEvaluated` | `NotEvaluated` | `NotEvaluated` | `NotConstant` | value 30 (reading) |

- The storage already allows two answers: each instantiation is its own variable with its own `eval`. The record is wrong for `<int>` only where the evaluation ran at the end.
- **The pattern can mislead today.** For the `const` forms its raw `eval` holds a verdict of its own, taken where the template is written: `NotConstant` here, and `Value` (30) when `f` is defined before the template.
- **Proposal:** for a variable in a template pattern the accessor answers "template pattern, no verdict", even when the raw `eval` holds one, and never falls back from an instantiation to the pattern. `static_init_fact` already gives none for a pattern. Spec sentence: "Each instantiation has its own verdict, taken when that instantiation's initializer is complete; a variable of a template pattern has none."

```
constexpr int f(int);
template<class T> auto a(){ static const int va=f(0); return va; }
template<class T> auto b(){ static int vb=f(0); return vb; }
template<class T> auto c(){ const int vc=f(0); return +vc; }
template<class T> int vt=f(0);
template<class T> const int vtc=f(0);
template<class T> struct X{ static int m; static const int mc; };
template<class T> int X<T>::m=f(0);
template<class T> const int X<T>::mc=f(0);
int early=sizeof(a<int>())+sizeof(b<int>())+sizeof(c<int>());
int e2=vt<int>+vtc<int>+X<int>::m+X<int>::mc;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int late(){ return a<long>()+b<long>()+c<long>()+vt<long>+vtc<long>+X<long>::m+X<long>::mc; }
int main(){ return 0; }
```

## Rulings needed

1. **The automatic 61/36 program:** a WP-5606 test (my proposal), since it needs WP-5606's recording? WP-5584 would take the static twins of section 2.
2. **Decision (2):** accept that deferred variables stay `early-static` with the end-of-unit fold outside a constant context, as clang does, rather than all becoming `dynamic`?
3. **`h07`:** accept the guard difference (same behaviour) as a known IR difference?
4. **Destruction word** (`r18`, `r19`): same defect, same moment. In this package? I propose yes.
5. **The mark:** is it still wanted in this package, given that no variable on the measured units would carry it? If so, a spare reason bit on `constant` or a new value? I propose the bit.
6. **Structured bindings and file-scope compound literals:** in this package? I propose yes; no program here tests them.
7. **`r14`** (address of an element of an array completed later): own package?

## Not run

aarch64 execution (clang's and the baseline's static data were compared between x86_64 and aarch64 on 91 of these programs: identical; the prototype was not). `cargo` tests, `ir_vs_clang`, optimized builds, debug info, precompiled headers, modules with the prototype. Standards other than C++20 for the programs. Compile-time cost.

## Appendix A: list (b) with every answer (can be forwarded alone)

Exit codes: clang 22 / clang 19 / g++ 14, then kiln at 22 with the facts option off / on (19 is identical). IR: static data at `-O0` with linkage and alignment dropped, then the number of dynamic initializer functions and guards; clang 19 = clang 22 throughout. Fact: today -> proposed. `x` = the kiln answer differs from clang 22.

### h01_static
```
constexpr int f(int);
int g(){ static int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### h02_thread_local
```
constexpr int f(int);
int g(){ thread_local int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### h03_static_const
```
constexpr int f(int);
int g(){ static const int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 55 / 55; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `_ZZ1gvE1v=constant i32 55 [0 dynamic init]`
- fact: v early-static -> dynamic
### h03b_static_const_addr
```
constexpr int f(int);
int g(){ static const int v=f(0); return *&v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `_ZZ1gvE1v=constant i32 55 [0 dynamic init]`
- fact: v early-static -> dynamic
### h04_tmpl_static
```
constexpr int f(int);
template<class T> auto sl(){ static int v=f(T()); return v; }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### h05_tmpl_thread_local
```
constexpr int f(int);
template<class T> auto sl(){ thread_local int v=f(T()); return v; }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### h06_tmpl_lambda_static
```
constexpr int f(int);
template<class T> auto sl(){ return []{ static int v=f(T()); return v; }(); }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZZ2slIiEDavENKUlvE_clEvE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZZ2slIiEDavENKUlvE_clEvE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### h07_tmpl_static_const
```
constexpr int f(int);
template<class T> auto sl(){ static const int v=f(T()); return *&v; }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `x=global i32 4; _ZZ2slIiEDavE1v=constant i32 55 [0 dynamic init]`
- fact: x constant, v early-static
### h08_inline_fn_static
```
constexpr int f(int);
inline int g(){ static int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global i32 55 [0 dynamic init]`
- kiln: `_ZZ1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> early-static
### h09_static_fn_static
```
constexpr int f(int);
static int g(){ static int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZL1gvE1v=global i32 55 [0 dynamic init]`
- kiln: `_ZZL1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> early-static
### h10_member_of_spec
```
constexpr int f(int);
template<class T> struct C{ auto s(){ static int v=f(T()); return v; } };
int x=sizeof(C<int>{}.s());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return C<int>{}.s(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZN1CIiE1sEvE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZN1CIiE1sEvE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### h11_member_inline_class
```
constexpr int f(int);
struct C{ int s(){ static int v=f(0); return v; } };
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return C{}.s(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZN1C1sEvE1v=global i32 55 [0 dynamic init]`
- kiln: `_ZZN1C1sEvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> early-static
### h12_static_ref
```
constexpr int f(int);
int g(){ static const int& v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global ptr null; _ZGRZ1gvE1v_=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=constant ptr @_ZGRZ1gvE1v_; _ZGRZ1gvE1v_=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### h13_ns_lambda_static
```
constexpr int f(int);
int (*p)() = []{ static int v=f(0); return v; };
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return p(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `p=global ptr @"_ZN3$_08__invokeEv"; "_ZZNK3$_0clEvE1v"=global i32 55 [0 dynamic init]`
- kiln: `p=global ptr @"_ZN3$_08__invokeEv"; "_ZZNK3$_0clEvE1v"=global i32 30 [0 dynamic init]`
- fact: p constant, v constant -> early-static
### h14_tmpl_late_control
```
constexpr int f(int);
template<class T> auto sl(){ static int v=f(T()); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int x=sizeof(sl<int>());
int main(){ return sl<int>(); }
```
- exit: 30 / 30 / 30; kiln 30 / 30; prototype 30
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant
### h15_tmpl_int_ret
```
constexpr int f(int);
template<class T> int sl(){ static int v=f(T()); return v; }
int x=sl<int>();
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```
- exit: 30 / 30 / 30; kiln 30 / 30; prototype 30
- clang: `x=global i32 0; _ZZ2slIiEivE1v=global i32 30 [1 dynamic init]`
- kiln: `x=global i32 0; _ZZ2slIiEivE1v=global i32 30 [1 dynamic init]`
- fact: x dynamic, v constant
### h16_static_agg
```
constexpr int f(int);
struct A{int a,b;}; int g(){ static A v={f(0),0}; return v.a; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global %struct.A zeroinitializer [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=global %struct.A { i32 30, i32 0 } [0 dynamic init]`
- fact: v constant -> dynamic
### n01_program1
```
constexpr int f();
int v = f();
constexpr int f() { return 1; }
int main() { return v; }
```
- exit: 1 / 1 / 1; kiln x 1 / 1; prototype 1
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 1 [0 dynamic init]`
- fact: v constant -> dynamic
### n02_program2
```
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return 1; } };
extern int late; int look() { return late; }
int early = look();
int late = flag(Tag{});
int z = sizeof(Inj<int>);
int main() { return early == 0 ? 7 : 50; }
```
- exit: 7 / 7 / 7; kiln x 50 / 50; prototype 7
- clang: `late=global i32 0; early=global i32 0; z=global i32 1 [2 dynamic init]`
- kiln: `late=global i32 1; early=global i32 0; z=global i32 1 [1 dynamic init]`
- fact: early dynamic, late constant -> dynamic, z constant
### n03_ns_plain
```
constexpr int f(int);
int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n04_ns_static
```
constexpr int f(int);
static int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZL1v=global i32 0 [1 dynamic init]`
- kiln: `_ZL1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n05_ns_inline
```
constexpr int f(int);
inline int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0; llvm.used=appending global [1 x ptr] [ptr @v] [1 dynamic init guard1]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n06_ns_const
```
constexpr int f(int);
const int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return *&v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `_ZL1v=global i32 0 [1 dynamic init]`
- kiln: `_ZL1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `_ZL1v=constant i32 55 [0 dynamic init]`
- fact: v early-static -> dynamic
### n07_ns_extern_const
```
constexpr int f(int);
extern const int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return *&v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `v=constant i32 55 [0 dynamic init]`
- fact: v early-static -> dynamic
### n08_ns_thread_local
```
constexpr int f(int);
thread_local int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0; _ZTH1v=alias void (), ptr @__tls_init [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n09_ns_static_thread_local
```
constexpr int f(int);
static thread_local int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZL1v=global i32 0; _ZTHL1v=alias void (), ptr @__tls_init [1 dynamic init]`
- kiln: `_ZL1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n10_ns_ref
```
constexpr int f(int);
const int& v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global ptr null; _ZGR1v_=global i32 0 [1 dynamic init]`
- kiln: `_ZGR1v_=global i32 30; v=constant ptr @_ZGR1v_ [0 dynamic init]`
- fact: v constant -> dynamic
### n11_ns_double
```
constexpr double f(int);
const double v = f(0);
constexpr double f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return (int)*&v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZL1v=global double 0.000000e+00 [1 dynamic init]`
- kiln: `_ZL1v=constant double 3.000000e+01 [0 dynamic init]`
- fact: v constant -> dynamic
### n12_ns_agg_list
```
constexpr int f(int);
struct A{int a,b;}; A v = {f(0), 0};
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v.a; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global %struct.A zeroinitializer [1 dynamic init]`
- kiln: `v=global %struct.A { i32 30, i32 0 } [0 dynamic init]`
- fact: v constant -> dynamic
### n13_ns_static_agg_list
```
constexpr int f(int);
struct A{int a,b;}; static A v = {f(0), 0};
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v.a; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZL1v=global %struct.A zeroinitializer [1 dynamic init]`
- kiln: `_ZL1v=global %struct.A { i32 30, i32 0 } [0 dynamic init]`
- fact: v constant -> dynamic
### n14_ns_ctor
```
struct A{int a; constexpr A(int);}; 
A v(0);
constexpr A::A(int):a(__builtin_is_constant_evaluated()?30:55){}
int main() { return v.a; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global %struct.A zeroinitializer [1 dynamic init]`
- kiln: `v=global %struct.A { i32 30 } [0 dynamic init]`
- fact: v constant -> dynamic
### n15_ns_static_ctor
```
struct A{int a; constexpr A(int);}; 
static A v(0);
constexpr A::A(int):a(__builtin_is_constant_evaluated()?30:55){}
int main() { return v.a; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZL1v=global %struct.A zeroinitializer [1 dynamic init]`
- kiln: `_ZL1v=global %struct.A { i32 30 } [0 dynamic init]`
- fact: v constant -> dynamic
### n16_anon_ns
```
constexpr int f(int);
namespace { int v = f(0); }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN12_GLOBAL__N_11vE=global i32 0 [1 dynamic init]`
- kiln: `_ZN12_GLOBAL__N_11vE=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### n17_ns_static_unused
```
constexpr int f(int);
static int v = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return 3; }
```
- exit: 3 / 3 / 3; kiln x 3 / 3; prototype 3
- clang: `_ZL1v=global i32 0 [1 dynamic init]`
- kiln: `[0 dynamic init]`
- fact: v constant -> dynamic
### n18_static_member_out
```
constexpr int f(int);
struct S{ static int m; }; int S::m = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return S::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN1S1mE=global i32 0 [1 dynamic init]`
- kiln: `_ZN1S1mE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### n19_static_member_inline
```
constexpr int f(int);
struct S{ inline static int m = f(0); };
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return S::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN1S1mE=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_ZN1S1mE] [1 dynamic init guard1]`
- kiln: `_ZN1S1mE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### n20_static_member_constinclass
```
struct S{ static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } inline static int m = f(0); };
int main() { return S::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN1S1mE=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_ZN1S1mE] [1 dynamic init guard1]`
- kiln: `_ZN1S1mE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### q01_read_before_init
```
constexpr int f(int);
extern const int w;
int early = w;
const int w = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return early; }
```
- exit: 0 / 0 / 0; kiln x 55 / 55; prototype 0
- clang: `early=global i32 0; w=global i32 0 [2 dynamic init]`
- kiln: `early=global i32 55; w=constant i32 30 [0 dynamic init]`
- kiln, facts on: `early=global i32 55; w=constant i32 55 [0 dynamic init]`
- fact: early early-static -> dynamic, w early-static -> dynamic
### q02_read_in_function
```
constexpr int f(int);
int rd();
int early = rd();
extern const int w;
const int w = f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int rd() { return w; }
int main() { return early; }
```
- exit: 0 / 0 / 0; kiln x 55 / 55; prototype 0
- clang: `early=global i32 0; w=global i32 0 [2 dynamic init]`
- kiln: `early=global i32 0; w=constant i32 30 [1 dynamic init]`
- kiln, facts on: `early=global i32 0; w=constant i32 55 [1 dynamic init]`
- fact: early dynamic, w early-static -> dynamic
### q03_read_plain
```
constexpr int f(int);
int rd();
int early = rd();
int w = f(0);
constexpr int f(int){ return 30; }
int rd() { return w; }
int main() { return early; }
```
- exit: 0 / 0 / 0; kiln x 30 / 30; prototype 0
- clang: `early=global i32 0; w=global i32 0 [2 dynamic init]`
- kiln: `early=global i32 0; w=global i32 30 [1 dynamic init]`
- fact: early dynamic, w constant -> dynamic
### r01_late_extern_const
```
extern const int a;
int v = a;
const int a = 9;
int main() { return v; }
```
- exit: 9 / 9 / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; a=constant i32 9 [1 dynamic init]`
- kiln: `v=global i32 9; a=constant i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r02_late_static_member
```
struct S{ static const int a; };
int v = S::a;
const int S::a = 9;
int main() { return v; }
```
- exit: 9 / 9 / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; _ZN1S1aE=constant i32 9 [1 dynamic init]`
- kiln: `v=global i32 9; _ZN1S1aE=constant i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r03_late_inline_constexpr_member
```
struct S{ static const int a; };
int v = S::a;
constexpr int S::a = 9;
int main() { return v; }
```
- exit: 9 / 9 / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; _ZN1S1aE=constant i32 9 [1 dynamic init]`
- kiln: `v=global i32 9; _ZN1S1aE=constant i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r04_late_var_template_spec
```
template<class T> extern const int vt;
int v = vt<int>;
template<> const int vt<int> = 9;
int main() { return v; }
```
- exit: reject / reject / reject; kiln reject / reject; prototype reject
- clang: `ERR`
- kiln: `ERR`
- fact: v dynamic
### r05_late_var_template_def
```
template<class T> extern const int vt;
int v = vt<int>;
template<class T> const int vt = 9;
int main() { return v; }
```
- exit: reject / reject / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; _Z2vtIiE=constant i32 [1 dynamic init]`
- kiln: `v=global i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, vt constant
### r06_late_member_template_def
```
template<class T> struct S{ static const int a; };
int v = S<int>::a;
template<class T> const int S<T>::a = 9;
int main() { return v; }
```
- exit: reject / reject / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; _ZN1SIiE1aE=constant i32 [1 dynamic init]`
- kiln: `v=global i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r07_late_member_expl_spec
```
template<class T> struct S{ static const int a; };
template<> const int S<int>::a;
int v = S<int>::a;
template<> const int S<int>::a = 9;
int main() { return v; }
```
- exit: 9 / 9 / 9; kiln x 9 / 9; prototype 9
- clang: `v=global i32 0; _ZN1SIiE1aE=constant i32 9 [1 dynamic init]`
- kiln: `v=global i32 9; _ZN1SIiE1aE=constant i32 9 [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r08_late_function_template_def
```
template<class T> constexpr int ft(T);
int v = ft(0);
template<class T> constexpr int ft(T){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### r09_late_function_template_spec
```
template<class T> constexpr int ft(T);
template<> constexpr int ft(int);
int v = ft(0);
template<> constexpr int ft(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### r10_late_member_function_template_class
```
template<class T> struct S{ constexpr int g() const; };
int v = S<int>{}.g();
template<class T> constexpr int S<T>::g() const { return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### r11_class_completed_later_addr
```
struct A; struct B; extern A a; extern B b;
bool v = (void*)&a != (void*)&b;
struct A { int x; }; struct B { int y; }; A a; B b;
int main() { return v; }
```
- exit: 1 / 1 / 1; kiln 1 / 1; prototype 1
- clang: `v=global i8 1; a=global %struct.A zeroinitializer; b=global %struct.B zeroinitializer [0 dynamic init]`
- kiln: `v=global i8 1; a=global %struct.A zeroinitializer; b=global %struct.B zeroinitializer [0 dynamic init]`
- fact: v constant, a constant, b constant
### r12_class_completed_later_dyncast
```
struct B; struct A; extern A& ra;
struct A { int x=4; constexpr int get() const; }; extern const A a;
int v = a.get();
constexpr int A::get() const { return x; }
constexpr A a{};
int main() { return v; }
```
- exit: 4 / 4 / 4; kiln x 4 / 4; prototype 4
- clang: `v=global i32 0; a=constant %struct.A { i32 4 } [1 dynamic init]`
- kiln: `v=global i32 4; a=constant %struct.A { i32 4 } [0 dynamic init]`
- fact: v constant -> dynamic, a constant
### r13_weak_later
```
extern int w;
bool v = &w != nullptr;
extern int w __attribute__((weak));
int main() { return v; }
```
- exit: 1 / 1 / reject; kiln x 0 / 0; prototype 1
- clang: `v=global i8 1 [0 dynamic init]`
- kiln: `v=global i8 0; w=extern_weak global i32 [1 dynamic init]`
- fact: v dynamic -> constant
### r14_array_completed_later
```
extern int arr[];
int* v = &arr[3];
bool b = (&arr[3] == &arr[2]+1);
int arr[5];
int main() { return b && v == arr+3; }
```
- exit: 1 / 1 / 1; kiln x 1 / 1; prototype 1
- clang: `v=global ptr getelementptr (i8, ptr @arr, i64 12); b=global i8 1; arr=global [5 x i32] zeroinitializer [0 dynamic init]`
- kiln: `v=global ptr null; b=global i8 0; arr=global [5 x i32] zeroinitializer [2 dynamic init]`
- fact: v dynamic, b dynamic, arr constant
### r15_late_extern_const_static
```
extern const int a;
static int v = a;
const int a = 9;
int main() { return v; }
```
- exit: 9 / 9 / 9; kiln 9 / 9; prototype 9
- clang: `a=constant i32 9; _ZL1v=global i32 9 [0 dynamic init]`
- kiln: `a=constant i32 9; _ZL1v=global i32 9 [0 dynamic init]`
- fact: v constant -> early-static, a constant
### r16_nested_call_late
```
constexpr int f(int);
constexpr int g(int x){ return f(x); }
int v = g(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### r17_late_class_templ_instantiated
```
template<class T> struct W; 
constexpr int sz(const W<int>* p);
int v = sz(nullptr);
template<class T> struct W { int a[3]; };
constexpr int sz(const W<int>*){ return sizeof(W<int>); }
int main() { return v; }
```
- exit: 12 / 12 / 12; kiln x 12 / 12; prototype 12
- clang: `v=global i32 0 [1 dynamic init]`
- kiln: `v=global i32 12 [0 dynamic init]`
- fact: v constant -> dynamic
### r18_virtual_dtor_late
```
struct A{ int x; constexpr A():x(1){} constexpr ~A(); };
A v;
constexpr A::~A(){}
int main() { return v.x; }
```
- exit: 1 / 1 / 1; kiln x 1 / 1; prototype 1
- clang: `v=global %struct.A { i32 1 } [1 dynamic init]`
- kiln: `v=global %struct.A { i32 1 } [0 dynamic init]`
- fact: v constant
### r19_const_virtual_dtor_late
```
struct A{ int x; constexpr A():x(1){} constexpr ~A(); };
const A v;
constexpr A::~A(){}
int main() { return v.x; }
```
- exit: 1 / 1 / 1; kiln x 1 / 1; prototype 1
- clang: `_ZL1v=global %struct.A { i32 1 } [1 dynamic init]`
- kiln: `_ZL1v=constant %struct.A { i32 1 } [0 dynamic init]`
- fact: v constant
### t01_vt_implicit
```
constexpr int f(int);
template<class T> int m = f(T());
int x = m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return m<int>; }
```
- exit: 30 / 30 / 55; kiln 30 / 30; prototype 30
- clang: `x=global i32 0; _Z1mIiE=global i32 30 [1 dynamic init]`
- kiln: `x=global i32 0; _Z1mIiE=global i32 30 [1 dynamic init]`
- fact: x dynamic, m constant
### t02_vt_const
```
constexpr int f(int);
template<class T> const int m = f(T());
int x = m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return *&m<int>; }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `_Z1mIiE=global i32 0; x=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_Z1mIiE] [2 dynamic init guard1]`
- kiln: `x=global i32 55; _Z1mIiE=constant i32 30 [0 dynamic init]`
- kiln, facts on: `x=global i32 55; _Z1mIiE=constant i32 55 [0 dynamic init]`
- fact: x dynamic, m early-static -> dynamic
### t03_member
```
constexpr int f(int);
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=f(T());
int x = X<int>::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
```
- exit: 30 / 30 / 55; kiln 30 / 30; prototype 30
- clang: `x=global i32 0; _ZN1XIiE1mE=global i32 30 [1 dynamic init]`
- kiln: `x=global i32 0; _ZN1XIiE1mE=global i32 30 [1 dynamic init]`
- fact: x dynamic, m constant
### t04_member_const
```
constexpr int f(int);
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=f(T());
int x = X<int>::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return *&X<int>::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 55; prototype 55
- clang: `_ZN1XIiE1mE=global i32 0; x=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_ZN1XIiE1mE] [2 dynamic init guard1]`
- kiln: `x=global i32 55; _ZN1XIiE1mE=constant i32 30 [0 dynamic init]`
- kiln, facts on: `x=global i32 55; _ZN1XIiE1mE=constant i32 55 [0 dynamic init]`
- fact: x dynamic, m early-static -> dynamic
### t05_member_inline
```
constexpr int f(int);
template<class T> struct X{ inline static int m=f(T()); };
int x = X<int>::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
```
- exit: 30 / 30 / 55; kiln 30 / 30; prototype 30
- clang: `x=global i32 0; _ZN1XIiE1mE=global i32 30 [1 dynamic init]`
- kiln: `x=global i32 0; _ZN1XIiE1mE=global i32 30 [1 dynamic init]`
- fact: x dynamic, m constant
### t06_member_explicit_inst
```
constexpr int f(int);
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=f(T());
template struct X<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN1XIiE1mE=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_ZN1XIiE1mE] [1 dynamic init guard1]`
- kiln: `_ZN1XIiE1mE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### t07_vt_explicit_inst
```
constexpr int f(int);
template<class T> int m = f(T());
template int m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return m<int>; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_Z1mIiE=global i32 0; llvm.used=appending global [1 x ptr] [ptr @_Z1mIiE] [1 dynamic init guard1]`
- kiln: `_Z1mIiE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### t08_member_expl_spec
```
constexpr int f(int);
template<class T> struct X{ static int m; }; template<> int X<int>::m=f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZN1XIiE1mE=global i32 0 [1 dynamic init]`
- kiln: `_ZN1XIiE1mE=global i32 30 [0 dynamic init]`
- fact: m constant -> dynamic
### t09_member_late_use_control
```
constexpr int f(int);
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=f(T());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return *&X<int>::m; }
```
- exit: 30 / 30 / 30; kiln 30 / 30; prototype 30
- clang: `_ZN1XIiE1mE=constant i32 30 [0 dynamic init]`
- kiln: `_ZN1XIiE1mE=constant i32 30 [0 dynamic init]`
- fact: m constant
### o_ac
```
constexpr int f(int); int g(){ const int v=f(0); return +v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 30
- clang: `[0 dynamic init]`
- kiln: `[0 dynamic init]`
### o_s
```
constexpr int f(int); int g(){ static int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### o_sc
```
constexpr int f(int); int g(){ static const int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 55 / 55; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `_ZZ1gvE1v=constant i32 55 [0 dynamic init]`
- fact: v early-static -> dynamic
### o_tl
```
constexpr int f(int); int g(){ thread_local int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `_ZZ1gvE1v=global i32 0 [0 dynamic init guard1]`
- kiln: `_ZZ1gvE1v=global i32 30 [0 dynamic init]`
- fact: v constant -> dynamic
### t_ac
```
constexpr int f(int); template<class T> auto sl(){ const int v=f(T()); return +v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 30
- clang: `x=global i32 4 [0 dynamic init]`
- kiln: `x=global i32 4 [0 dynamic init]`
- fact: x constant
### t_lac
```
constexpr int f(int); template<class T> auto sl(){ auto l=[]{ const int v=f(T()); return +v; }; return l(); } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 30
- clang: `x=global i32 4; __const._Z2slIiEDav.l=private constant %class.anon undef [0 dynamic init]`
- kiln: `x=global i32 4; __const._Z2slIiEDav.l=private constant %class.anon undef [0 dynamic init]`
- fact: x constant
### t_lam
```
constexpr int f(int); template<class T> auto sl(){ auto l=[]{ static int v=f(T()); return v; }; return l(); } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; __const._Z2slIiEDav.l=private constant %class.anon undef; _ZZZ2slIiEDavENKUlvE_clEvE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; __const._Z2slIiEDav.l=private constant %class.anon undef; _ZZZ2slIiEDavENKUlvE_clEvE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### t_late
```
constexpr int f(int); template<class T> auto sl(){ static int v=f(T()); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 30 / 30 / 30; kiln 30 / 30; prototype 30
- clang: `_ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- kiln: `_ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: v constant
### t_ref
```
constexpr int f(int); template<class T> auto sl(){ const int& v=f(T()); return +v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln 55 / 55; prototype 55
- clang: `x=global i32 4 [0 dynamic init]`
- kiln: `x=global i32 4 [0 dynamic init]`
- fact: x constant
### t_s
```
constexpr int f(int); template<class T> auto sl(){ static int v=f(T()); return v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static
### t_sc
```
constexpr int f(int); template<class T> auto sl(){ static const int v=f(T()); return v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 55 / 55; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=constant i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=constant i32 30 [0 dynamic init]`
- kiln, facts on: `x=global i32 4; _ZZ2slIiEDavE1v=constant i32 55 [0 dynamic init]`
- fact: x constant, v early-static
### t_tl
```
constexpr int f(int); template<class T> auto sl(){ thread_local int v=f(T()); return v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
```
- exit: 55 / 55 / 55; kiln x 30 / 30; prototype 55
- clang: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 55 [0 dynamic init]`
- kiln: `x=global i32 4; _ZZ2slIiEDavE1v=global i32 30 [0 dynamic init]`
- fact: x constant, v constant -> early-static

## Appendix B: the client programs and the shared-initializer programs

### late_constexpr
```
// d.h
// X<int>::m starts with a constexpr function; X<long>::m reads X<int>::m
constexpr int f(int); int f(long);
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=f(T());
template<class T> auto af(){ return X<T>::m; }
struct B{}; template<class U,class V> int hit(const U&,const V&){return 0;}
namespace legacy{ } namespace acme{ template<class T> int hit(const B&,T,char(*)[sizeof(af<T>())]=0); }
// pre
#include "d.h"
namespace legacy{ struct E:B{}; }
int x=sizeof(hit(legacy::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
constexpr int f(int){ return 5; }
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
// post
#include "d.h"
namespace acme{ struct E:B{}; }
int x=sizeof(hit(acme::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
constexpr int f(int){ return 5; }
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
```
### late_constexpr_const
```
// d.h
// X<int>::m starts with a constexpr function; X<long>::m reads X<int>::m
constexpr int f(int); int f(long);
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=f(T());
template<class T> auto af(){ return X<T>::m; }
struct B{}; template<class U,class V> int hit(const U&,const V&){return 0;}
namespace legacy{ } namespace acme{ template<class T> int hit(const B&,T,char(*)[sizeof(af<T>())]=0); }
// pre
#include "d.h"
namespace legacy{ struct E:B{}; }
int x=sizeof(hit(legacy::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
constexpr int f(int){ return 5; }
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
// post
#include "d.h"
namespace acme{ struct E:B{}; }
int x=sizeof(hit(acme::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
constexpr int f(int){ return 5; }
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
```
### late_constexpr_ctl
```
// d.h
// X<int>::m starts with a constexpr function; X<long>::m reads X<int>::m
constexpr int f(int); int f(long);
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=f(T());
template<class T> auto af(){ return X<T>::m; }
struct B{}; template<class U,class V> int hit(const U&,const V&){return 0;}
namespace legacy{ } namespace acme{  }
// pre
#include "d.h"
namespace legacy{ struct E:B{}; }
int x=sizeof(hit(legacy::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
constexpr int f(int){ return 5; }
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
// post
#include "d.h"
namespace acme{ struct E:B{}; }
int x=sizeof(hit(acme::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
constexpr int f(int){ return 5; }
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
```
### late_constexpr_const_ctl
```
// d.h
// X<int>::m starts with a constexpr function; X<long>::m reads X<int>::m
constexpr int f(int); int f(long);
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=f(T());
template<class T> auto af(){ return X<T>::m; }
struct B{}; template<class U,class V> int hit(const U&,const V&){return 0;}
namespace legacy{ } namespace acme{  }
// pre
#include "d.h"
namespace legacy{ struct E:B{}; }
int x=sizeof(hit(legacy::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
constexpr int f(int){ return 5; }
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
// post
#include "d.h"
namespace acme{ struct E:B{}; }
int x=sizeof(hit(acme::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
constexpr int f(int){ return 5; }
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
```
### late_constexpr_twin
```
// d.h
// X<int>::m starts with a constexpr function; X<long>::m reads X<int>::m
constexpr int f(int){ return 5; } int f(long);
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=f(T());
template<class T> auto af(){ return X<T>::m; }
struct B{}; template<class U,class V> int hit(const U&,const V&){return 0;}
namespace legacy{ } namespace acme{ template<class T> int hit(const B&,T,char(*)[sizeof(af<T>())]=0); }
// pre
#include "d.h"
namespace legacy{ struct E:B{}; }
int x=sizeof(hit(legacy::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
// post
#include "d.h"
namespace acme{ struct E:B{}; }
int x=sizeof(hit(acme::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
```
### late_constexpr_const_twin
```
// d.h
// X<int>::m starts with a constexpr function; X<long>::m reads X<int>::m
constexpr int f(int){ return 5; } int f(long);
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=f(T());
template<class T> auto af(){ return X<T>::m; }
struct B{}; template<class U,class V> int hit(const U&,const V&){return 0;}
namespace legacy{ } namespace acme{ template<class T> int hit(const B&,T,char(*)[sizeof(af<T>())]=0); }
// pre
#include "d.h"
namespace legacy{ struct E:B{}; }
int x=sizeof(hit(legacy::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
// post
#include "d.h"
namespace acme{ struct E:B{}; }
int x=sizeof(hit(acme::E{},0));
int z=sizeof(af<long>())+sizeof(af<int>());
int f(long){ return X<int>::m; }
int main(){ return X<long>::m*10+X<int>::m; }
```
### s01_static
```
constexpr int f(int);
template<class T> auto t(){ static int v=f(0); return v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
```
### s02_static_const
```
constexpr int f(int);
template<class T> auto t(){ static const int v=f(0); return v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
```
### s03_static_const_ptr
```
constexpr int f(int);
template<class T> auto t(){ static const int v=f(0); const int* p=&v; return *p; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
```
### s04_thread_local
```
constexpr int f(int);
template<class T> auto t(){ thread_local int v=f(0); return v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
```
### s05_lambda_static
```
constexpr int f(int);
template<class T> auto t(){ auto l=[]{ static int v=f(0); return v; }; return l(); }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
```
### s06_member_fn_static
```
constexpr int f(int);
template<class T> struct C{ static auto s(){ static int v=f(0); return v; } };
int early=sizeof(C<int>::s());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return C<int>::s()+C<long>::s()/5; }
```
### s07_static_ref
```
constexpr int f(int);
template<class T> auto t(){ static const int& v=f(0); return +v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
```
### s08_static_agg
```
constexpr int f(int);
struct P{int a;}; template<class T> auto t(){ static P v{f(0)}; return v.a; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
```
### s10_vt
```
constexpr int f(int);
template<class T> int m=f(0);
int early=m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&m<int>+*&m<long>/5; }
```
### s10_vt_explicit
```
constexpr int f(int);
template<class T> int m=f(0);
template int m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&m<int>+*&m<long>/5; }
```
### s11_vt_const
```
constexpr int f(int);
template<class T> const int m=f(0);
int early=m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&m<int>+*&m<long>/5; }
```
### s12_member
```
constexpr int f(int);
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=f(0);
int early=X<int>::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&X<int>::m+*&X<long>::m/5; }
```
### s12_member_explicit
```
constexpr int f(int);
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=f(0);
template struct X<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&X<int>::m+*&X<long>::m/5; }
```
### s13_member_const
```
constexpr int f(int);
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=f(0);
int early=X<int>::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&X<int>::m+*&X<long>::m/5; }
```
### s14_member_inline
```
constexpr int f(int);
template<class T> struct X{ inline static int m=f(0); };
int early=X<int>::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&X<int>::m+*&X<long>::m/5; }
```
### s14_member_inline_explicit
```
constexpr int f(int);
template<class T> struct X{ inline static int m=f(0); };
template struct X<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&X<int>::m+*&X<long>::m/5; }
```