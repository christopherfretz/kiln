# WP-5606 step 1: const locals initialized from something defined later in the unit

Baseline: kiln main 15068a2d8, x86_64 Linux host, `--target=x86_64-unknown-linux-gnu`.
Oracles: clang 22.1.8, clang 19.1.7, g++ 14.2.0. Every kiln answer was taken at `-fclang-compat=22` and `=19`; the two never differed, and neither did the two clangs.
No product code was written. "Shown" means a program or a throwaway switch showed it; "reading" means code reading only.

## Lead: is this the same code path as WP-5584?

**Partly. One shared piece, three separate ones. WP-5584 alone does not fix any automatic local.**

Shared: with the static-init-facts option off (the default), statics and automatic locals both reach the last arm of `fold::prepass` (kiln_codegen `fold.rs`). It runs once, after the whole unit is parsed, evaluates the initializer with every definition visible, and ignores a `NotConstant` that sema already recorded.

Separate, WP-5606 only:
1. **No verdict at the declaration.** Sema's `fix_const_int_init` returns early for a variable without static storage, and never handles references. Automatic `const int` and reference locals stay `NotEvaluated`.
2. **The static-init fact does not cover them.** It is recorded for static and thread storage only.
3. **The front end decides at each use**, not at the declaration, because it finds nothing recorded.

Shown with throwaway switches in an instrumented build (switches off = baseline answers on all 109 programs):

| switch | effect |
|---|---|
| WP-5584's fact option on (`KILN_STATIC_INIT_FACTS=1`, all other switches off) | no automatic local changes. Only `r_static_const_ptr` (a static) becomes right |
| `s`: prepass honours a recorded `NotConstant` for statics | same: only `r_static_const_ptr` |
| `p`: prepass honours it for automatic locals, nothing else | no change at all: nothing is recorded to honour |
| `d`: sema records the verdict of automatic const int/enum locals | 44 of the 62 wrong programs become right, including all 7 wrongly accepted ones |
| `d`+`p` | 49 |
| `d`+`p`+`l`+`r` (`r` = references too, `l` = a failed verdict is not evaluated again later) | 55. The 7 left are 6 static/thread_local ones (WP-5584) and `x_bcp` (not a variable) |

**Order of work.** The two packages edit the same prepass arm, so they should not run at the same time. Switch `l` without `s` makes three static programs that are right today wrong (`o_sc`, `t_sc`, `m_static`: 55 becomes 30); with `s` they stay 55. So WP-5584's part of that arm should land first, or in the same change.

### A second cause, not in the brief, that hits both packages

A template's initializer that does not depend on a template parameter is **one shared expression** for all instantiations, and the prepass keys its result by expression. One instantiation made before the definition and one after then get a single answer:

```
constexpr int f(int);
template<class T> auto t(){ const int v=f(0); return +v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
```
clang 22, clang 19, g++: 61 (55 + 30/5). kiln: 36 (30 + 30/5). **Still 36 with every switch on**, so recording the verdict is not enough: the fold must be per variable. The same with a pointer read (`ptr`: 61 / 36) and for a `static const int` (`static`: 61 / 36, with the facts option on as well), so WP-5584 needs it too.

## (a) Where the verdict is taken

For `const int v = f(0);` in a function:
- **At the declaration:** nothing (`fix_const_int_init`, static storage only).
- **At a use in the front end** (`usable_in_constant_expressions`): evaluated then, with what is defined at that point. This decides odr-use, captures, `static_assert`, template arguments, narrowing. A reference's answer is kept from its first use.
- **At the end of the unit** (`fold::prepass`): evaluated again. The result replaces the initializer and the reads. This is where `f` has become visible.
- **Reads inside other folds** (`resolve_var_in` in kiln_oven): the evaluator evaluates the initializer itself when asked, also at the end of the unit.

clang (known behaviour, consistent with every row below): decides at the declaration for const integral/enum and reference locals. For const aggregates, `const double` and const pointers it decides when it emits the function.

## (b) Programs

109 programs, 62 wrong in kiln. Exit code 55 = decided at the declaration, initialized at run time; 30 = folded with a later definition; `reject` = compile error. Flags: `-std=c++20 -O0 -w`. c++17 and c++23 give the same table, except `i_std` and `i_std_f`, which need C++20.
"IR=clang22?" compares functions and globals at -O0 with attributes and metadata dropped. Sources are in appendix A.

The brief's table was re-measured from the original programs: same answers here as on aarch64.

```
program              clang22 clang19 g++14.2 kiln@22 kiln@19 | IR=clang22? | with d / dp / rdpl | IR with rdpl
o_ac                 55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
t_ac                 55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
t_lac                55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
t_ref                55      55      55      55      55      | same        | 55 / 55 / 55 | same
o_sc                 55      55      55      55      55      | differs     | 55 / 55 / 30 | differs
t_sc                 55      55      55      55      55      | differs     | 55 / 55 / 30 | differs
o_s                  55      55      55      30      30      | differs     | 30 / 30 / 30 | differs  <-- wrong
o_tl                 55      55      55      30      30      | differs     | 30 / 30 / 30 | differs  <-- wrong
t_s                  55      55      55      30      30      | differs     | 30 / 30 / 30 | differs  <-- wrong
t_tl                 55      55      55      30      30      | differs     | 30 / 30 / 30 | differs  <-- wrong
t_lam                55      55      55      30      30      | differs     | 30 / 30 / 30 | differs  <-- wrong
t_late               30      30      30      30      30      | same        | 30 / 30 / 30 | same
r_plain              55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
r_ptr                55      55      55      30      30      | differs     | 30 / 55 / 55 | same  <-- wrong
r_ref                55      55      55      30      30      | differs     | 30 / 55 / 55 | same  <-- wrong
r_chain              55      55      55      30      30      | differs     | 30 / 55 / 55 | same  <-- wrong
r_nonconst           55      55      55      55      55      | same        | 55 / 55 / 55 | same
r_volatile           55      55      55      55      55      | same        | 55 / 55 / 55 | same
r_double             55      55      55      55      55      | differs     | 55 / 55 / 55 | differs
r_ptrconst           55      55      55      55      55      | differs     | 55 / 55 / 55 | differs
r_refstatic          55      55      55      30      30      | differs     | 30 / 30 / 55 | same  <-- wrong
r_enum               55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
r_bool               55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
r_cond               55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
r_for                55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
r_static_const_ptr   55      55      55      30      30      | differs     | 30 / 30 / 30 | differs  <-- wrong
r_agg                55      55      55      55      55      | differs     | 55 / 55 / 55 | differs
r_agg_list           55      55      55      55      55      | differs     | 55 / 55 / 55 | differs
r_agg_nc             55      55      55      55      55      | differs     | 55 / 55 / 55 | differs
r_arr                55      55      55      55      55      | differs     | 55 / 55 / 55 | differs
r_sb                 55      55      55      55      55      | differs     | 55 / 55 / 55 | differs
r_sb_arr             55      55      55      55      55      | differs     | 55 / 55 / 55 | differs
r_inline             55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
r_inline_agg         55      55      55      55      55      | same        | 55 / 55 / 55 | same
r_cxfn               55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
c_cap                55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
c_capref             55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
c_nocap              reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
c_localclass         reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
c_gen                55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
u_vla                55      55      55      30      30      | differs     | 30 / 55 / 55 | same  <-- wrong
u_sassert            reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
u_targ               reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
u_case               reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
u_enumtor            reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
u_bcp                55      55      55      30      30      | differs     | 30 / 30 / 55 | same  <-- wrong
u_constexpr          reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
ut_vla               55      55      55      30      30      | differs     | 30 / 55 / 55 | same  <-- wrong
ut_sassert           reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
u_cxvar              reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
m_read               55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
m_vla                55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
m_sassert            reject  reject  reject  30      30      | -           | reject / reject / reject | -  <-- wrong
m_targ               reject  reject  reject  30      30      | -           | reject / reject / reject | -  <-- wrong
m_case               reject  reject  reject  30      30      | -           | reject / reject / reject | -  <-- wrong
m_constexpr          reject  reject  reject  30      30      | -           | reject / reject / reject | -  <-- wrong
m_cap                55      55      55      1       1       | differs     | 55 / 55 / 55 | same  <-- wrong
m_nocap              reject  reject  reject  30      30      | -           | reject / reject / reject | -  <-- wrong
m_localclass         reject  reject  reject  30      30      | -           | reject / reject / reject | -  <-- wrong
m_narrow             reject  reject  55      30      30      | -           | reject / reject / reject | -  <-- wrong
m_bcp                55      55      55      30      30      | differs     | 30 / 30 / 55 | same  <-- wrong
m_ref                55      55      55      1       1       | differs     | 1 / 1 / 55 | same  <-- wrong
m_static             55      55      55      55      55      | differs     | 55 / 55 / 30 | differs
m_after              30      30      30      30      30      | same        | 30 / 30 / 30 | same
m_narrow_now         reject  reject  55      reject  reject  | -           | reject / reject / reject | -
e_var                55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_var_cx             55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_sdm                55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_sdm_t              55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_vt                 55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_vt_now             30      30      30      30      30      | same        | 30 / 30 / 30 | same
e_cxobj              55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_class              30      30      55      30      30      | same        | 30 / 30 / 30 | same
e_class_now          30      30      30      30      30      | same        | 30 / 30 / 30 | same
e_friend             55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_ctor               55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_method             55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_fnt                55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_trans              55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_inclass            55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_inclass_before     30      30      30      30      30      | same        | 30 / 30 / 30 | same
e_inclass_t          30      30      30      30      30      | same        | 30 / 30 / 30 | same
e_inclass_sassert    reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
e_inclass_ctor       55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_fn_template_ord    30      30      30      30      30      | same        | 30 / 30 / 30 | same
e_cxlambda           55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
n_char               reject  reject  55      reject  reject  | -           | reject / reject / reject | -
nt_char              reject  reject  55      reject  reject  | -           | reject / reject / reject | -
nt_char_late         55      55      55      55      55      | same        | 55 / 55 / 55 | same
n_constchar          reject  reject  55      reject  reject  | -           | reject / reject / reject | -
n_friend             reject  reject  55      reject  reject  | -           | reject / reject / reject | -
i_bi                 30      30      30      30      30      | same        | 30 / 30 / 30 | same
i_std                30      30      30      30      30      | same        | 30 / 30 / 30 | same
i_nonconst           55      55      55      55      55      | same        | 55 / 55 / 55 | same
i_std_f              55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
i_ifce               55      55      55      30      30      | differs     | 55 / 55 / 55 | differs  <-- wrong
x_bcp                55      55      55      30      30      | differs     | 30 / 30 / 30 | differs  <-- wrong
x_if                 55      55      55      55      55      | differs     | 55 / 55 / 55 | differs
r_sb_tuple           55      55      55      30      30      | differs     | 30 / 30 / 55 | same  <-- wrong
r_ref_member         55      55      55      30      30      | differs     | 30 / 30 / 55 | same  <-- wrong
c_init               55      55      55      55      55      | same        | 55 / 55 / 55 | same
e_spec               reject  reject  reject  reject  reject  | -           | reject / reject / reject | -
e_lambda_late        55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_friend_inclass     55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_inclass_sdm        30      30      30      30      30      | same        | 30 / 30 / 30 | same
e_inclass_dflt       30      30      30      30      30      | same        | 30 / 30 / 30 | same
e_inclass_bits       55      55      55      0       0       | differs     | 55 / 55 / 55 | same  <-- wrong
e_defctor            55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
e_member_later_ool   55      55      55      30      30      | differs     | 55 / 55 / 55 | same  <-- wrong
```

What it shows:
- **Wrong in every use form**: direct read, through a pointer or a reference, enum, bool, `if (const int v = ...)`, `for`, inline and constexpr functions, all capture forms, array bound, structured binding through `get`.
- **References in scope are wrong too** (`r_refstatic`, `r_ref_member`, `r_sb_tuple`). `t_ref` is right only because it binds a temporary.
- **Every kind of later definition triggers it**: function, constructor, member function, friend, template specialization, variable, static data member, variable template, lambda.
- **The commonest real shape is inside a class**: a member function body using a `static constexpr` member function written further down the same class (`e_inclass`, `e_inclass_ctor`, `e_inclass_bits`, `e_defctor`). No forward declaration is needed.
- **A class completed later** (`e_class`): clang and kiln agree (30), g++ differs (55). Nothing to fix.
- **Narrowing** `char c{f(0)}`: clang and kiln reject, g++ accepts. Kiln differs from clang only in `m_narrow`, see (c).
- **Const aggregates, `const double`, const pointers**: the value is right, only the IR differs (kiln stores a constant, clang calls). Same for `x_if`.
- **`x_bcp`**, `__builtin_constant_p(f(0))` with no variable: 55 against kiln 30. The prepass answers other expressions late too.
- **The brief says `static const` is right today. It is not in general**: a direct read is right, a read through a pointer is wrong (`r_static_const_ptr`: 55 / kiln 30). That is WP-5584's.

## (c) Does the front end already agree with clang?

**If nothing is defined between the declaration and the use: yes**, only emitted code is wrong. All 10 such programs that must be rejected are rejected (`u_sassert`, `u_targ`, `u_case`, `u_enumtor`, `u_constexpr`, `u_cxvar`, `ut_sassert`, `c_nocap`, `c_localclass`, `e_inclass_sassert`).

**If the definition arrives between the declaration and the use: no, both are wrong.** Inside a function this needs a friend function defined by a class template instantiated there (the `m_*` programs). There kiln:
- accepts 7 programs clang rejects: `m_sassert`, `m_targ`, `m_case`, `m_constexpr`, `m_nocap`, `m_localclass`, `m_narrow` (g++ rejects the first 6);
- does not capture a variable that must be captured: `m_cap` and `m_ref` exit 1, others 55.

Recording the verdict at the declaration (`d`, plus `r` for `m_ref`) corrects all of these.

## (d) The client's fact

Client pair (rebuild not needed, original programs, appendix B): clang and g++ give 30 / 55 for the two images; kiln gives 30 / 30.

| public record | differs between the two images today? |
|---|---|
| AST dump, the client's program | **yes**: `VarDecl referenced v` + read marked `non_odr_use_constant` in one, `VarDecl used v` + unmarked read in the other |
| AST dump, same program but read through a pointer (`const int*p=&v; return *p;`) | **no**: identical |
| odr-use dump | no: identical |
| written references | only the renamed namespace and a lookup made by the added overload; nothing about the verdict |
| static-init fact option | records nothing for automatic locals |
| `VarData.eval` | no: `NotEvaluated` in both |

So the dump already tells the client's own two images apart, and today it contradicts the emitted code. But that mark belongs to a *read*: a variable never read directly has none.

**Proposal: expose `VarData.eval`, which already exists.** After the fix it holds the verdict taken at the declaration: `Value(id)` or `NotConstant`. It is the evaluation the compiler acts on, not a second one and not a heuristic. Shown with the switches: `Value` / `NotConstant` for the two images, in the client's program and in the pointer form, where the dump does not differ. (The written-reference and odr-use dumps were not run on the pointer form.)
- API: already public (`ast.decls.var(d)` then `.eval.state()`).
- Dump: today the value is printed only for `constexpr` variables. A word on the `VarDecl` line is needed.
- `NotEvaluated` stays the truthful answer for what is not decided at the declaration (non-const, aggregates, `double`, dependent patterns, evaluation limits).

Memory cost, measured with the switches:

| unit | per variable | constant store growth |
|---|---|---|
| libstdc++ all headers, C++17 / 20 / 23 | 0 bytes (field exists, `VarData` stays 28 bytes) | 112 / 112 / 128 bytes |
| libc++ all headers, C++17 / 20 / 23 | 0 | 16 / 16 / 16 bytes |
| 137 LLVM Support units | 0 | median 32 bytes, largest 2,616 bytes per unit |

"Growth" is content bytes at the end of the parse, without spare capacity or index tables. Front-end user time (`-fsyntax-only`, 12 runs each, busy host): no increase visible above noise on either header unit or on APFloat.
Reading: the field is already carried by precompiled headers and module images with the same encoding, so no layout change is expected; more variables would hold a verdict. Not tested.

## (e) Exposure

**Zero, in every unit measured.** No const integral, enum, reference or aggregate local changes verdict between its declaration and the end of the unit.

| units (level 22; level 19 is identical) | const int/enum locals: constant / not | references: constant / not | changed |
|---|---|---|---|
| libstdc++, `bits/stdc++.h`, C++20 | 70 / 293 | 1 / 76 | **0** |
| libc++, every header, C++20 | 34 / 37 | 0 / 3 | **0** |
| 20 LLVM Support files, C++17 | 432 / 1656 | 1 / 638 | **0** |
| all 137 LLVM Support files, C++17 | 2145 / 10017 | 7 / 3019 | **0** |

Also zero: both header units in C++17 and C++23, and a separate unit including every libstdc++ header one by one in C++20 and C++23. That last unit does not compile in C++17 (`<coroutine>` is an error there), so it has no C++17 count.

**Units.** The same files WP-5584 prepared: its `gnu_all`, `gnu_dir`, `lcx_all`, and its list of 137 LLVM 19.1.7 `lib/Support` files with its flags. The 20 are the largest by size: UnicodeNameToCodepointGenerated, APFloat, VirtualFileSystem, APInt, YAMLParser, KnownBits, xxhash, Z3Solver, raw_ostream, YAMLTraits, Unicode, ConvertUTF, JSON, MemoryBuffer, SourceMgr, APFixedPoint, StringRef, ARMAttributeParser, OptimizedStructLayout, CrashRecoveryContext.

**Method.** When a local's initializer is attached, the instrument runs the same evaluation the prepass runs, and keeps the answer. After the prepass it compares. The prepass visits every function body in the unit, emitted or not.

**Why the zero can be trusted:**
- On the 109 programs it flags all 55 wrong ones in scope and none of the 7 out of scope.
- The brief's program planted at the end of the libstdc++ unit, the libc++ unit and APFloat is flagged in all three.
- Counting does not disturb the result: end-of-unit totals are the same with it on and off, in all 304 runs.
- Every const int/enum and reference local with a verdict at its declaration was found again at the end of the unit.
- A first version missed the shared-initializer case above. It was corrected, checked on that case (alone and planted in the libstdc++ unit), and the count was run again: still zero.

**What the zero does not cover:** templates these units never instantiate (505 locals with a dependent initializer in the libstdc++ C++20 unit), and code outside these libraries. The in-class form in (b) is ordinary C++, but it changes the program only if the later function gives a different answer at compile time than at run time.

Kiln's own test corpus (codegen + conformance, 11,357 files at C++23): the instrument flags 5 files, none because of a later definition (all evaluate `__builtin_is_constant_evaluated()` on purpose). With the switches, all 6,423 files that compile with my plain flags give byte-identical IR. The other 4,933 did not compile either way, mostly because I did not pass their own flags or they test errors, so their diagnostics were not compared; one file crashed the counter itself, not the switched fix.

## Suggested shape of the fix (reading, except where a switch is named)

1. Sema records the verdict at the declaration for const integral/enum locals (`d`) and references (`r`), for instantiations when instantiated. Failures must stay silent, as the block-scope question is today.
2. The prepass honours `NotConstant` (`p`), and keeps results per variable, not per initializer expression.
3. A variable whose verdict failed is not folded later with new definitions (`l`). Needed for `__builtin_constant_p(v)` (`u_bcp`, `m_bcp`) and for IR equal to clang's.

With `d p l r`, 47 of the 48 corrected programs that produce IR match clang 22's (they are all wrong today; the other 7 corrected ones are now rejected, as in clang). `i_ifce` still differs: clang folds the lambda call to 55, kiln calls it; same value.

## Rulings needed

1. **Order**: WP-5584's prepass change first, then this one? Or one package for the shared arm, including the per-variable key?
2. **References**: in scope? They are wrong today and need the extra recording (`r`).
3. **IR-only differences** for const aggregates, `double` and pointers: in or out? Values are right. Matching clang there means moving the whole prepass to per-function emission time.
4. **`x_bcp`** and other expressions without a variable: same question, and there the value is wrong.
5. **Dump word** for (d): on every const variable by default (changes existing goldens), or behind an option?

## Not run

aarch64 (this host is x86_64; the brief's table there was from an older main), optimized builds, precompiled headers and modules with the switches, debug info, `cargo` tests with the switches.

## Appendix A: programs of (b)

```
// ==== o_ac
constexpr int f(int); int g(){ const int v=f(0); return +v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
// ==== t_ac
constexpr int f(int); template<class T> auto sl(){ const int v=f(T()); return +v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
// ==== t_lac
constexpr int f(int); template<class T> auto sl(){ auto l=[]{ const int v=f(T()); return +v; }; return l(); } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
// ==== t_ref
constexpr int f(int); template<class T> auto sl(){ const int& v=f(T()); return +v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
// ==== o_sc
constexpr int f(int); int g(){ static const int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
// ==== t_sc
constexpr int f(int); template<class T> auto sl(){ static const int v=f(T()); return v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
// ==== o_s
constexpr int f(int); int g(){ static int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
// ==== o_tl
constexpr int f(int); int g(){ thread_local int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
// ==== t_s
constexpr int f(int); template<class T> auto sl(){ static int v=f(T()); return v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
// ==== t_tl
constexpr int f(int); template<class T> auto sl(){ thread_local int v=f(T()); return v; } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
// ==== t_lam
constexpr int f(int); template<class T> auto sl(){ auto l=[]{ static int v=f(T()); return v; }; return l(); } int x=sizeof(sl<int>()); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
// ==== t_late
constexpr int f(int); template<class T> auto sl(){ static int v=f(T()); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return sl<int>(); }
// ==== r_plain
constexpr int f(int);
int g(){ const int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_ptr
constexpr int f(int);
int g(){ const int v=f(0); const int*p=&v; return *p; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_ref
constexpr int f(int);
int g(){ const int v=f(0); const int&r=v; return r; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_chain
constexpr int f(int);
int g(){ const int v=f(0); const int w=v; return w; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_nonconst
constexpr int f(int);
int g(){ int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_volatile
constexpr int f(int);
int g(){ const volatile int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_double
constexpr int f(int);
int g(){ const double v=f(0); return (int)v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_ptrconst
constexpr int f(int);
extern const int a30,a55; constexpr const int* pick(int);
int g(){ const int*const v=pick(0); return *v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
extern const int a30=30,a55=55; constexpr const int* pick(int){ return __builtin_is_constant_evaluated()?&a30:&a55; }
int main(){ return g(); }
// ==== r_refstatic
constexpr int f(int);
extern const int a30,a55; constexpr const int& pick(int);
int g(){ const int& v=pick(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
extern const int a30=30,a55=55; constexpr const int& pick(int){ return __builtin_is_constant_evaluated()?a30:a55; }
int main(){ return g(); }
// ==== r_enum
constexpr int f(int);
enum E{E30=30,E55=55}; constexpr E e(int);
int g(){ const E v=e(0); return +v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
constexpr E e(int){ return __builtin_is_constant_evaluated()?E30:E55; }
int main(){ return g(); }
// ==== r_bool
constexpr int f(int);
constexpr bool b(int);
int g(){ const bool v=b(0); return v?30:55; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
constexpr bool b(int){ return __builtin_is_constant_evaluated(); }
int main(){ return g(); }
// ==== r_cond
constexpr int f(int);
int g(){ if(const int v=f(0)) return +v; return 1; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_for
constexpr int f(int);
int g(){ for(const int v=f(0);;) return +v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_static_const_ptr
constexpr int f(int);
int g(){ static const int v=f(0); const int*p=&v; return *p; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_agg
constexpr int f(int);
struct P{int x;}; constexpr P mk(int);
int g(){ const P v=mk(0); return v.x; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
constexpr P mk(int){ return {__builtin_is_constant_evaluated()?30:55}; }
int main(){ return g(); }
// ==== r_agg_list
constexpr int f(int);
struct P{int x;};
int g(){ const P v={f(0)}; return v.x; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_agg_nc
constexpr int f(int);
struct P{int x;};
int g(){ P v={f(0)}; return v.x; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_arr
constexpr int f(int);
int g(){ const int v[2]={f(0),1}; return v[0]; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_sb
constexpr int f(int);
struct P{int x;}; constexpr P mk(int);
int g(){ const auto [a]=mk(0); return a; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
constexpr P mk(int){ return {__builtin_is_constant_evaluated()?30:55}; }
int main(){ return g(); }
// ==== r_sb_arr
constexpr int f(int);
int g(){ const int s[1]={f(0)}; const auto [a]=s; return a; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_inline
constexpr int f(int);
inline int g(){ const int v=f(0); return +v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_inline_agg
constexpr int f(int);
struct P{int x;}; constexpr P mk(int);
inline int g(){ const P v=mk(0); return v.x; }
constexpr P mk(int){ return {__builtin_is_constant_evaluated()?30:55}; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_cxfn
constexpr int f(int);
constexpr int g(){ const int v=f(0); return +v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
static_assert(g()==30);
int main(){ return g(); }
// ==== c_cap
constexpr int f(int);
int g(){ const int v=f(0); auto l=[=]{ return +v; }; return sizeof(l)==1?1:l(); }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== c_capref
constexpr int f(int);
int g(){ const int v=f(0); auto l=[&]{ return +v; }; return sizeof(l)==1?1:l(); }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== c_nocap
constexpr int f(int);
int g(){ const int v=f(0); auto l=[]{ return +v; }; return l(); }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== c_localclass
constexpr int f(int);
int g(){ const int v=f(0); struct L{ int m(){ return +v; } }; return L().m(); }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== c_gen
constexpr int f(int);
int g(){ const int v=f(0); auto l=[=](auto){ return +v; }; return sizeof(l)==1?1:l(0); }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== u_vla
constexpr int f(int);
int g(){ const int v=f(0); int a[v]; return sizeof a/sizeof *a; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== u_sassert
constexpr int f(int);
int g(){ const int v=f(0); static_assert(v==30); return +v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== u_targ
constexpr int f(int);
template<int N> struct I{ static constexpr int m=N; };
int g(){ const int v=f(0); return I<v>::m; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== u_case
constexpr int f(int);
int g(){ const int v=f(0); switch(30){ case v: return 30; } return 55; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== u_enumtor
constexpr int f(int);
int g(){ const int v=f(0); enum{ K=v }; return K; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== u_bcp
constexpr int f(int);
int g(){ const int v=f(0); return __builtin_constant_p(v)?30:55; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== u_constexpr
constexpr int f(int);
int g(){ const int v=f(0); constexpr int w=v; return w; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== ut_vla
constexpr int f(int);
template<class T> auto sl(){ const int v=f(T()); int a[v]; return sizeof a/sizeof *a; }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
// ==== ut_sassert
constexpr int f(int);
template<class T> auto sl(){ const int v=f(T()); static_assert(v==30); return +v; }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
// ==== u_cxvar
constexpr int f(int);
int g(){ constexpr int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== m_read
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; return +v; }
int main(){ return g(); }
// ==== m_vla
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; int a[v]; return sizeof a/sizeof *a; }
int main(){ return g(); }
// ==== m_sassert
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; static_assert(v==30); return +v; }
int main(){ return g(); }
// ==== m_targ
template<int N> struct I{ static constexpr int m=N; };
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; return I<v>::m; }
int main(){ return g(); }
// ==== m_case
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; switch(30){ case v: return 30; } return 55; }
int main(){ return g(); }
// ==== m_constexpr
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; constexpr int w=v; return w; }
int main(){ return g(); }
// ==== m_cap
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; auto l=[=]{ return +v; }; return sizeof(l)==1?1:l(); }
int main(){ return g(); }
// ==== m_nocap
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; auto l=[]{ return +v; }; return l(); }
int main(){ return g(); }
// ==== m_localclass
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; struct L{ int m(){ return +v; } }; return L().m(); }
int main(){ return g(); }
// ==== m_narrow
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; char c{v}; return c; }
int main(){ return g(); }
// ==== m_bcp
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); Inj<int> inj; (void)inj; return __builtin_constant_p(v)?30:55; }
int main(){ return g(); }
// ==== m_ref
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
struct A{ static constexpr int s=30; };
struct Tag2 { friend constexpr const int& rflag(Tag2); };
extern const int a30,a55;
template <class T> struct Inj2 { friend constexpr const int& rflag(Tag2) { return __builtin_is_constant_evaluated()?a30:a55; } };
int g(){ const int& v=rflag(Tag2{}); Inj2<int> i; (void)i; auto l=[=]{ return +v; }; return sizeof(l)==1?1:l(); }
extern const int a30=30,a55=55;
int main(){ return g(); }
// ==== m_static
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ static const int v=flag(Tag{}); Inj<int> inj; (void)inj; int a[v]; return sizeof a/sizeof *a; }
int main(){ return g(); }
// ==== m_after
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ Inj<int> inj; (void)inj; const int v=flag(Tag{}); int a[v]; return sizeof a/sizeof *a; }
int main(){ return g(); }
// ==== m_narrow_now
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ char c{flag(Tag{})}; Inj<int> inj; (void)inj; return c; }
int main(){ return g(); }
// ==== e_var
extern const int late;
int g(){ const int v=__builtin_is_constant_evaluated()?late:55; return +v; }
const int late=30;
int main(){ return g(); }
// ==== e_var_cx
struct S{ static const int m; };
int g(){ const int v=__builtin_is_constant_evaluated()?S::m:55; return +v; }
constexpr int S::m=30;
int main(){ return g(); }
// ==== e_sdm
struct S{ static const int m; };
int g(){ const int v=__builtin_is_constant_evaluated()?S::m:55; return +v; }
const int S::m=30;
int main(){ return g(); }
// ==== e_sdm_t
template<class T> struct S{ static const int m; };
int g(){ const int v=__builtin_is_constant_evaluated()?S<int>::m:55; return +v; }
template<class T> const int S<T>::m=30;
int main(){ return g(); }
// ==== e_vt
template<class T> extern const int vt;
int g(){ const int v=__builtin_is_constant_evaluated()?vt<int>:55; return +v; }
template<class T> const int vt=30;
int main(){ return g(); }
// ==== e_vt_now
template<class T> const int vt=30;
int g(){ const int v=__builtin_is_constant_evaluated()?vt<int>:55; return +v; }
int main(){ return g(); }
// ==== e_cxobj
struct Q{int q;}; extern const Q late;
int g(){ const int v=__builtin_is_constant_evaluated()?late.q:55; return +v; }
constexpr Q late{30};
int main(){ return g(); }
// ==== e_class
struct C; extern C c; extern int i;
int g(){ const int v=__builtin_is_constant_evaluated()?((void*)&c==(void*)&i?1:30):55; return +v; }
struct C{ int m; }; C c; int i;
int main(){ return g(); }
// ==== e_class_now
struct C{ int m; }; extern C c; extern int i;
int g(){ const int v=__builtin_is_constant_evaluated()?((void*)&c==(void*)&i?1:30):55; return +v; }
C c; int i;
int main(){ return g(); }
// ==== e_friend
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ const int v=flag(Tag{}); return +v; }
int z=sizeof(Inj<int>);
int main(){ return g(); }
// ==== e_ctor
struct P{ int x; constexpr P(int); constexpr operator int() const { return x; } };
int g(){ const int v=P(0); return +v; }
constexpr P::P(int):x(__builtin_is_constant_evaluated()?30:55){}
int main(){ return g(); }
// ==== e_method
struct P{ constexpr int f(int) const; };
int g(){ const int v=P().f(0); return +v; }
constexpr int P::f(int) const { return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== e_fnt
template<class T> constexpr int f(T);
int g(){ const int v=f(0); return +v; }
template<class T> constexpr int f(T){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== e_trans
constexpr int f(int);
constexpr int h(int a){ return f(a); }
int g(){ const int v=h(0); return +v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== e_inclass
struct S{ static int g(){ const int v=f(0); return +v; }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int main(){ return S::g(); }
// ==== e_inclass_before
struct S{ static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
 static int g(){ const int v=f(0); return +v; } };
int main(){ return S::g(); }
// ==== e_inclass_t
template<class T> struct S{ static int g(){ const int v=f(T()); return +v; }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int main(){ return S<int>::g(); }
// ==== e_inclass_sassert
struct S{ static int g(){ const int v=f(0); static_assert(v==30); return +v; }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int main(){ return S::g(); }
// ==== e_inclass_ctor
struct S{ int x; int g(){ const int v=S(0).x; return +v; }
 constexpr S(int):x(__builtin_is_constant_evaluated()?30:55){} };
int main(){ return S(1).g(); }
// ==== e_fn_template_ord
constexpr int f(int);
template<class T> int sl(){ const int v=f(T()); return +v; }
int y=0; int g(){ return sl<int>(); }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== e_cxlambda
struct S{ int g(){ const int v=[]{ return f(0); }(); return +v; }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int main(){ return S().g(); }
// ==== n_char
constexpr int f(int);
int g(){ char c{f(0)}; return c; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== nt_char
constexpr int f(int);
template<class T> auto sl(){ char c{f(T())}; return c; }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
// ==== nt_char_late
constexpr int f(int);
template<class T> auto sl(){ char c{f(T())}; return c; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int x=sizeof(sl<int>());
int main(){ return sl<int>(); }
// ==== n_constchar
constexpr int f(int);
int g(){ const char c{f(0)}; return c; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== n_friend
struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ char c{flag(Tag{})}; return c; }
int z=sizeof(Inj<int>);
int main(){ return g(); }
// ==== i_bi
int g(){ const int v=__builtin_is_constant_evaluated()?30:55; return +v; }
int main(){ return g(); }
// ==== i_std
#include <type_traits>
int g(){ const int v=std::is_constant_evaluated()?30:55; return +v; }
int main(){ return g(); }
// ==== i_nonconst
int g(){ int x=30; const int v=__builtin_is_constant_evaluated()?x:55; return +v; }
int main(){ return g(); }
// ==== i_std_f
#include <type_traits>
constexpr int f(int);
int g(){ const int v=std::is_constant_evaluated()?f(0):55; return +v; }
constexpr int f(int){ return std::is_constant_evaluated()?30:56; }
int main(){ return g(); }
// ==== i_ifce
constexpr int f(int);
int g(){ const int v=[]{ if (__builtin_is_constant_evaluated()) return f(0); return 55; }(); return +v; }
constexpr int f(int){ return 30; }
int main(){ return g(); }
// ==== x_bcp
constexpr int f(int);
int g(){ return __builtin_constant_p(f(0))?30:55; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== x_if
constexpr int f(int);
int g(){ if(f(0)==55) return 55; return 30; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== r_sb_tuple
namespace std{ template<class T> struct tuple_size; template<unsigned long N,class T> struct tuple_element; }
extern const int a30,a55; struct Q{}; 
template<> struct std::tuple_size<const Q>{ static constexpr int value=1; };
template<> struct std::tuple_element<0,const Q>{ using type=const int&; };
template<int N> constexpr const int& get(const Q&);
int g(){ const auto [a]=Q{}; return a; }
template<int N> constexpr const int& get(const Q&){ return __builtin_is_constant_evaluated()?a30:a55; }
extern const int a30=30,a55=55;
int main(){ return g(); }
// ==== r_ref_member
struct S{ int a30=30,a55=55; }; extern S s; constexpr int& pick(int);
int g(){ int& v=pick(0); return v; }
constexpr int& pick(int){ return __builtin_is_constant_evaluated()?s.a30:s.a55; }
S s;
int main(){ return g(); }
// ==== c_init
constexpr int f(int);
int g(){ auto l=[v=f(0)]{ return v; }; return l(); }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== e_spec
template<class T> constexpr int f(T);
int g(){ const int v=f(0); return +v; }
template<> constexpr int f<int>(int);
template<class T> constexpr int f(T){ return 1; }
template<> constexpr int f<int>(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
// ==== e_lambda_late
struct S{ int g(){ auto l=[]{ const int v=f(0); return +v; }; return l(); }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int main(){ return S().g(); }
// ==== e_friend_inclass
struct S{ friend int g(){ const int v=S::f(0); return +v; }
 static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int g();
int main(){ return g(); }
// ==== e_inclass_sdm
struct S{ static int g(){ const int v=__builtin_is_constant_evaluated()?k:55; return +v; }
 static constexpr int k=30; };
int main(){ return S::g(); }
// ==== e_inclass_dflt
struct S{ static int g(){ const int v=S{}.m; return +v; }
 int m=__builtin_is_constant_evaluated()?30:55; };
int main(){ return S::g(); }
// ==== e_inclass_bits
struct S{ enum F{A=1}; static int g(){ const F v=A|A; return v==A?55:(int)v; }
 friend constexpr F operator|(F,F){ return __builtin_is_constant_evaluated()?F(0):A; } };
int main(){ return S::g(); }
// ==== e_defctor
struct S{ static int g(){ const int v=S().m; return +v; }
 constexpr S():m(__builtin_is_constant_evaluated()?30:55){} int m; };
int main(){ return S::g(); }
// ==== e_member_later_ool
struct S{ constexpr int size() const; int g() const { const int v=S().size(); return +v; } };
constexpr int S::size() const { return __builtin_is_constant_evaluated()?30:55; }
int main(){ return S().g(); }
```

Shared-initializer programs (`targ1` is rejected by all compilers, kiln included):
```
// ==== one
constexpr int f(int);
template<class T> auto t(){ const int v=f(0); return +v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>(); }
// ==== order2
constexpr int f(int);
template<class T> auto t(){ const int v=f(0); return +v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
// ==== ptr
constexpr int f(int);
template<class T> auto t(){ const int v=f(0); const int* p=&v; return *p; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
// ==== static
constexpr int f(int);
template<class T> auto t(){ static const int v=f(0); const int*p=&v; return *p; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
// ==== targ1
constexpr int f(int); template<int N> struct A{ static constexpr int n=N; };
template<class T> int t(){ const int v=f(0); return A<v>::n; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>(); }
```

## Appendix B: the client pair (automatic const local)

```
// ==== au/before/d.h
constexpr int f(int);
template<class T> auto sl(){ const int v=f(T()); return +v; }
struct B{}; template<class U,class V> int hit(const U&,const V&){return 0;}
namespace legacy{ } namespace acme{ template<class T> int hit(const B&,T,char(*)[sizeof(sl<T>())]=0); }
// ==== au/before/m.cpp
#include "d.h"
namespace legacy{ struct E:B{}; }
int x=sizeof(hit(legacy::E{},0));
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
// ==== au/after/d.h
constexpr int f(int);
template<class T> auto sl(){ const int v=f(T()); return +v; }
struct B{}; template<class U,class V> int hit(const U&,const V&){return 0;}
namespace legacy{ } namespace acme{ template<class T> int hit(const B&,T,char(*)[sizeof(sl<T>())]=0); }
// ==== au/after/m.cpp
#include "d.h"
namespace acme{ struct E:B{}; }
int x=sizeof(hit(acme::E{},0));
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
```

## Appendix C: raw counts, level 22

`C/N` = constant / not constant, at the declaration and at the end alike. `constagg` = other const locals, `agg` = non-const locals the prepass also folds, `dep` = dependent template patterns, not evaluated.
```
allstd-gnu.c++17@22 units=1 MOVED=0 int C/N=59/151 ref=1/41 constagg=0/19 agg=69/27 nohook=0 dep=431
allstd-gnu.c++20@22 units=1 MOVED=0 int C/N=70/294 ref=1/76 constagg=7/42 agg=136/82 nohook=0 dep=512
allstd-gnu.c++23@22 units=1 MOVED=0 int C/N=71/295 ref=1/76 constagg=7/42 agg=142/86 nohook=0 dep=562
allstd-lcx.c++17@22 units=1 MOVED=0 int C/N=31/7 ref=0/2 constagg=2/4 agg=63/38 nohook=0 dep=210
allstd-lcx.c++20@22 units=1 MOVED=0 int C/N=34/37 ref=0/3 constagg=5/16 agg=67/58 nohook=0 dep=253
allstd-lcx.c++23@22 units=1 MOVED=0 int C/N=34/38 ref=0/3 constagg=5/16 agg=82/71 nohook=0 dep=280
gnu_all.c++17@22 units=1 MOVED=0 int C/N=59/150 ref=1/41 constagg=0/19 agg=68/27 nohook=0 dep=424
gnu_all.c++20@22 units=1 MOVED=0 int C/N=70/293 ref=1/76 constagg=7/42 agg=136/82 nohook=0 dep=505
gnu_all.c++23@22 units=1 MOVED=0 int C/N=71/295 ref=1/76 constagg=7/42 agg=142/86 nohook=0 dep=555
gnu_dir.c++17@22 units=1 MOVED=0 int C/N=0/0 ref=0/0 constagg=0/0 agg=0/0 nohook=0 dep=0
gnu_dir.c++20@22 units=1 MOVED=0 int C/N=70/293 ref=1/76 constagg=7/42 agg=136/82 nohook=0 dep=512
gnu_dir.c++23@22 units=1 MOVED=0 int C/N=71/295 ref=1/76 constagg=7/42 agg=142/86 nohook=0 dep=562
lcx_all.c++17@22 units=1 MOVED=0 int C/N=31/7 ref=0/2 constagg=2/4 agg=63/38 nohook=0 dep=210
lcx_all.c++20@22 units=1 MOVED=0 int C/N=34/37 ref=0/3 constagg=5/16 agg=67/58 nohook=0 dep=253
lcx_all.c++23@22 units=1 MOVED=0 int C/N=34/38 ref=0/3 constagg=5/16 agg=82/71 nohook=0 dep=271
support-137@22 units=137 MOVED=0 int C/N=2145/10017 ref=7/3019 constagg=49/2191 agg=2362/790 nohook=0 dep=16053
support-20@22 units=20 MOVED=0 int C/N=432/1656 ref=1/638 constagg=7/358 agg=367/173 nohook=0 dep=2335
```
