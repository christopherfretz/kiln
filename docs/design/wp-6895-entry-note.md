# Design review: the outcome digest's entry (WP-6895): symbol facts, config, the sweeps

Read on `origin/ext/wp-6895` = 51060a79b39e (the unit) and `origin/ext/wp-6899` = e35a6ed2c1a1 (the combined branch,
which contains the unit). Nothing was built or run. **Every statement below about what the code does is PREDICTED
(read, not run) unless it is marked MEASURED**; MEASURED means a program that was run in review.

## The ruling in five lines

1. **Symbol facts: no new shared function; the shared queries exist and the walker calls them with the wrong
   options.** `OutcomeConfig` gets the resolved `VisibilityOptions`, `EmissionOpts` and `StaticDestructors`, made from
   the `CodegenOptions` of the compile path's own `unit_codegen_options`; the walker builds ONE query of each, and a
   lint forbids every option default and option matrix in `crates/kiln_sema/src/outcome/`.
2. **Every row kind writes `Lv { vis, explicit }` of every declaration of its chain**, asked of that one query:
   namespace, class, template and template-argument visibility enter there.
3. **`config`: raw `Args` stays the fail-closed default and gets a third class**: a field is `read` (where a new field
   goes), `not read`, or `resolved by <fn>` (its whole effect is in a resolved structure that `<fn>` takes apart);
   `codegen fp coverage link asm` are taken apart; the **pass plan** from the function that builds `opt`'s arguments
   is a new resolved input.
4. **Two generated sweeps find the next member**: options from the help table, attributes from the generated attribute
   table times a list of placements, on the IR *after* the passes, in the differential worker, with exact pinned
   lists.
5. **Order: the constructor-order case is covered on the combined branch** by `init_order` (verdict "equal in core",
   `init_order` different), so the pass is made there. Used *variables* in `llvm.used` / `llvm.compiler.used` are in
   no digest and read unknown.

## 1. What the reading found

**The crates.** `kiln_ast` <- `kiln_abi` <- {`kiln_sema`, `kiln_codegen`}; the last two do not depend on each other;
`kiln_driver` depends on all. So anything shared lives in `kiln_ast` or `kiln_abi`, and it already does:
`crates/kiln_ast/src/visibility.rs` (its header: code generation and tooling clients share this one implementation),
`crates/kiln_abi/src/emission.rs` (code generation's `fn_def_linkage`, `set_def_linkage`, `discardable_fn`,
`vtable_linkage` are matches over `Emit`), `kiln_abi::startup::{start_sequence, ctor_dtor_functions}`. Code generation
makes their options in two places: `kiln_codegen::visibility::visibility_options(&CodegenOptions)` and `Cg::em()`
(`crates/kiln_codegen/src/module.rs`: `EmissionOpts { c, gnu89_inline, clang_compat }`).

**The walker's options** (combined branch unless said):

| site | what it passes | the real value |
|---|---|---|
| `rows.rs` on `ext/wp-6895`, all rows | `VisibilityOptions::default()` | MEASURED false equal |
| `rows.rs:147-160`, `struct Options` | ten queries (levels `[22, 21]` x five option sets), two `Emit`s | one of each |
| `rows.rs` `function()` | all ten `query.lv(def)`, both `rules.function(d)` | cured for function rows only |
| `rows.rs:208` | `options.visibility[0]` (defaults) to `variable_row`, `class_row`, `enumeration_row`, `declared_row` | open: step 0, V2 and V3 |
| `class.rs:37, 59`; `decl.rs:53, 218`; `live.rs:93, 109, 175`; `rows.rs:422, 430` | `EmissionOpts::default()` | level 19 changes rules at `emission.rs` 577, 713, 810, 830 |
| `expr.rs:207` | `EmissionOpts::default().clang_compat` | the level |
| `live.rs` `is_root`, `init_order` | `StaticDestructors::All` | `CodegenOptions::static_destructors` |
| `rows.rs:60, 232` `target_of(ast)` | a `Target` without the level | code generation: `.with_clang_compat(..)` |

A fact computed under options the command line does not have is `f_default(tree)` where the IR follows `f_real(tree)`;
two trees equal under the first and different under the second read equal. That is the measured visibility repro, and
every line of the table is the same defect waiting for its program. The matrix is no cure: over-strict, and still a
list.

**Which declaration is asked.** `Cg::decl_visibility(d, definition)` applies `value_lv(d)` only when `definition ||
lv.explicit`: a definition at `set_def_linkage(f, d)`, a referenced declaration at `module.rs:3891` with `(first,
false)`, an alias at `alias.rs:179` with `(first, true)`, a class through `class_visibility(rd, definition)`. The
walker writes `vis` alone, of one declaration it picks (`decl.rs`: `visibility.visibility(holder)`, `(latest)`;
`class.rs`: `class_lv(d).vis`), although `visibility.rs` says that redeclarations can differ. So even under real
options a row can read equal where `declare hidden` became `declare` (S4).

**Attributes.** `local.rs` `attrs_of` writes every `AttrNode` of every declaration of the chain, and a kind without
`attr_roles` is `NotCovered(Uncovered::Attr(kind))`: an attribute on the entity's own declarations is closed by
construction. Open is an attribute that code generation reads from **another** entity: the enclosing namespace or
class (visibility), a template argument's class, the pattern of an instantiation (`rows.rs` `PATTERN_ATTRS` has five
kinds by hand; the consumers ask `Ast::inherited_attr` / `Ast::emission_attr` for ten: `CODE_MODEL CONST ERROR
INTERNAL_LINKAGE NO_DESTROY PURE RETURNS_TWICE`, `RETAIN TLS_MODEL USED`). Code generation reads attributes at about
250 sites in 30 files and has no single symbol-head function; making one is not a unit of one pass, and sections 2 and
4 do without it.

**`config`.** `crates/kiln_driver/src/outcome.rs` `command_line` takes `Args`, `PredefArgs` and `ConstexprOpts` apart
with `options!` (`read` / `apart` / `not read`): right, and it stays. Too strict are (a) `codegen fp coverage link
asm`, `read` whole by their debug text (the measured path repro), and (b) fields read by their parsed spelling beside
their resolved value (`opt_flag`, `target`, `visibility`, `backend`, `hod`): `-O0` against no `-O` is PREDICTED not
comparable (step 0, C2).

## 2. Ruling 1: symbol facts

**2.1 `OutcomeConfig`** (`crates/kiln_sema/src/outcome/mod.rs`) carries the resolved options:

```rust
pub struct OutcomeConfig {
    pub literal_table: bool, pub node_places: bool, pub ordered_pragmas: bool,   // as today
    pub visibility: kiln_ast::visibility::VisibilityOptions,
    pub emission: kiln_abi::emission::EmissionOpts,
    pub static_destructors: kiln_abi::startup::StaticDestructors,
}
// kiln_driver outcome.rs, walker_config(fe, options): options is unit_codegen_options' result
visibility: kiln_codegen::visibility::visibility_options(options),
emission:   kiln_codegen::emission_opts(options),   // NEW name for the body of Cg::em(), which calls it
static_destructors: options.static_destructors,
```

The three fields have no default outside tests: a client that builds `FrontEndOptions` by hand gets them from the same
call.

**2.2 One set of queries.** `struct Options` and its matrix go:

```rust
struct Queries<'a> { visibility: VisibilityQuery<'a>, emit: Emit<'a>,
                     dtors: StaticDestructors, target: Target }
// Queries::new(ast, cfg): VisibilityQuery::new(ast, cfg.visibility), Emit::new(ast, cfg.emission),
//                         target_of(ast).with_clang_compat(cfg.emission.clang_compat)
```

Every site of section 1's table asks `Queries`; `live.rs` and `order.rs` take it too.

**2.3 The lint** (`xtask/src/outcome_lint.rs`, a third rule): in `crates/kiln_sema/src/outcome/`, outside a
`#[cfg(test)] mod`, these are errors: `VisibilityOptions::default`, `EmissionOpts::default`, `StaticDestructors::`
with a variant, `VisibilityOptions {`, `EmissionOpts {`, and `VisibilityQuery::new`, `Emit::new`, `target_of(`
anywhere but in `Queries::new`. The option sweep (4.3) finds an options structure the lint does not know.

**2.4 What a row writes of visibility.** For each declaration `r` of the chain, in chain order, two bytes `[lv.vis,
lv.explicit]`, with `lv` =

- function, variable, alias or ifunc item: `value_lv(r)`; for the definition also `lv(def)` (`Default` for internal
  linkage);
- class and enumeration rows and declared classes: `class_lv(r)`;
- declared functions and variables: `value_lv(r)` of every declaration, not of `latest` alone.

No row writes `vis` without `explicit`. How the pieces the input asked about enter:

- **an enclosing namespace's or class's attribute, `#pragma GCC visibility`**: inside `value_lv` / `class_lv`
  (`namespace_explicit`, the pragma's attribute nodes); not recomputed;
- **`-fvisibility=`, `-fvisibility-inlines-hidden`, `-fvisibility-ms-compat`**: `cfg.visibility` (`value`,
  `inlines_hidden`, `ty`), the structure code generation's query has;
- **a template and its arguments**: inside `value_lv` of the specialization (from level 22 the template's own too);
  the answer is in the specialization's own row;
- **symbols made for an entity** (vtable, type info, VTT, guard, thread-local wrapper, thunk) take `class_visibility`
  / `decl_visibility` of an entity whose row has all its `Lv`s.

**2.5 What stays unknown.** The pass pins every place of `crates/kiln_codegen/src` that sets a visibility in a new
list `xtask/outcome-visibility-sites.txt`, checked by the lint like `outcome-derived-choices.txt`: file, function, and
one of `decl_visibility`, `class_visibility`, `type_visibility`, `constant`. A site fed by anything else is moved
behind the query, or its entities read `NotCovered(Uncovered::Fact("visibility"))`. I did not read all those sites:
step 0, V0.

**2.6 The interim.** None is worth shipping: failing closed means "unknown whenever `VisibilityQuery::is_active()`",
and every command line with `-fvisibility-inlines-hidden` would get unknown for every unit. 2.1 to 2.4
come first. If the pass must stop inside them, the row kinds not yet done return
`NotCovered(Uncovered::Fact("visibility"))` while the query is active, never `visibility[0]`.

**2.7 Pattern attributes.** `PATTERN_ATTRS` goes. `Ast::inherited_attr` and `Ast::emission_attr` take a closed type
`InheritedKind` of `kiln_ast` (constants and `InheritedKind::ALL` made by one macro) instead of an `AttrKind`. Code
generation cannot ask for a kind that is no constant; for an instantiation the walker writes both functions' answers
for every kind of `ALL`. The call with a kind in a variable (`ast.rs:3017`) gets the typed parameter.

## 3. Ruling 2: `config`

**3.1 The rule.** `config` is the digest of (i) the build, the walker's scheme and configuration; (ii) the **resolved
inputs of the IR's producers**, each taken apart exhaustively by a function of `outcome.rs`: `language(LangStd)`,
`target(Target)`, `parse(ParseOptions)`, `evaluator(ConstexprLimits)`, `code_generation(CodegenOptions)`,
`coverage_instrumentation(CoverageOptions)` and new `pass_plan` (3.3); (iii) every field of `Args` and its
sub-structures of class `read`, by parsed value. Too lax is excluded as before: a new field does not compile until it
has a class, and the macro's comment names `read` as the class of a new field. Too strict is cured field by field:

```rust
options! { s, args: Args;
    read contract_semantic std macro_prefix_map source_path_style llvm_dir ...;
    resolved by code_generation: visibility visibility_ms_compat visibility_inlines_hidden ...;
    resolved by target: target march mcpu target_features ...;
    resolved by pass_plan: opt_flag sanitize_merge_written ...;
    apart predef constexpr sanitize codegen fp coverage link asm;
    not read inputs macros dirs includes output deps ...;
}
// `resolved by f: a b` gives `a: _, b: _` in the pattern and `let _: fn(&mut Settings, _) = f;`
// so that a resolver that is gone does not compile.
```

A field is `resolved by f` only if **every** reader of it outside `outcome.rs` is the builder of `f`'s structure or
cannot change the IR; the implementer shows it per field (`git grep 'args\.<field>'`, in the PR text) and assertion A
of the option sweep checks it. Any other field stays `read`. The lists above are examples: the rule and the sweep
decide, not this note.

**3.2 What must move in this pass.** `link`: `not read` whole. `asm`: apart; what only the assembler sees is `not
read`. `coverage`: apart; its path fields (`-dumpdir`, `-fprofile-dir`, `-fcoverage-compilation-dir`,
`-ffile-compilation-dir`, `-fcoverage-prefix-map`) are `not read` **iff** step 0, C3 measures equal IR; one that is
not is `resolved by pass_plan` (its path is then in `opt`'s arguments and "not comparable" is honest). `backend`,
`hod`: `not read` if the printed IR does not depend on the back end (C2). `codegen`, `fp`: apart; a field is `resolved
by code_generation` when `unit_codegen_options` is its only reader.

**3.3 The pass plan.** The options of the measured pass-parameter repro reach LLVM through `sanitizer_passes`,
`coverage_passes` and `opt_commands` (`crates/kiln_driver/src/codegen_cmd.rs`). `opt_commands` also reads the phase
(`-S`, `-discard-value-names`), which is the output's form. Split it:

```rust
pub(crate) struct PassPlan { passes: String, flags: Vec<String> }  // what decides what the passes do
fn pass_plan(args: &Args, tc: &Toolchain, facts: IrFacts) -> Option<PassPlan>
//   = ir_passes' choice of pipeline + coverage_passes + sanitizer_passes
fn opt_commands(args: &Args, tc: &Toolchain, plan: &PassPlan) -> Vec<Command>   // adds the phase only
// outcome.rs
fn pass_plan(s: &mut Settings, args: &Args, tc: &Toolchain) {
    for facts in IrFacts::ALL {                        // its 8 values, made where the struct is
        s.add(&format!("passes {facts:?}"), &codegen_cmd::pass_plan(args, tc, facts));
    }
}
```

`ir_passes` is written over `pass_plan`, so the compile path cannot give `opt` an argument that `config` lacks.
`IrFacts` is a function of the module, hence equal for equal IR. `-flto` and `-disable-llvm-passes` stay `read`.
`llc`, the assembler and the linker come after the IR.

**3.4 `-D`, `-I`, `-include`, precompiled headers** are `not read`, as today, and rightly: they change tokens, tokens
change the tree, the tree is in the rows. `macro_prefix_map`, `source_path_style` and `reproducible_time` stay `read`:
`__builtin_FILE` and `std::source_location` are evaluated from the source manager; no token holds the result.

**3.5 What two command lines are promised** (for `spec/driver.md`): "Two outcomes are comparable when `config` is
equal. It is equal when the command lines differ only in inputs, macros, search directories, outputs, dependency
files, diagnostics, dumps, and the linker's and assembler's options, or in spellings that resolve to the same
language, target, code generation options and passes. Any other difference may make them not comparable, also where
the generated code is the same (the known cases: `xtask/outcome-option-strict.txt`). It never makes them equal." A
client that wants a verdict uses one command line for both sides.

## 4. Ruling 3: the tests that find the next member first

**4.1 Where the tables are.** Options: there is **no machine-readable table of kiln's options** (`args.rs` matches
strings). The nearest is the help text `HELP` of `crates/kiln_driver/src/help.rs` (203 option lines by `grep -c '^
-'`), which the test `every_listed_option_is_accepted` parses with `entries()`, `expand(form)` and `sample(form,
placeholder)` inside `mod tests`, and `gcc_options.txt` beside it (generated, 1346 rows, 7 honoured). The pass moves
the three helpers to a `#[doc(hidden)] pub mod option_table` of `kiln_driver`, with the honoured GCC rows. Attributes:
`crates/kiln_sema/src/attr_args_table.rs` `ROWS` **is** machine-readable (generated: 430 rows of name, spelling mask,
argument counts), and `attr_triage.rs` says which names kiln implements; the pass exposes `#[doc(hidden)] pub fn
implemented_attributes()` (name, min args).

**4.2 Home and oracle.** Two new generators of the differential worker (`xtask/outcome-diff/src/generate.rs`, run by
`cargo xtask outcome-diff`): `option` and `attribute`. They run over a **probe set**, six files without `#include` in
`tests/outcome/probes/`: symbols (namespace-scope, inline, static, template instantiations, a class with vtable and
RTTI, an alias, a referenced declaration); bodies (calls, `memcpy`, floating point, exceptions, a lambda,
`always_inline`); start (dynamic initializers, `thread_local`, constructor functions, `used`); a class template with
out-of-line members; an explicit instantiation; a coroutine. The IR is taken **with the passes**; without `opt` the
generators fail, they do not skip. Not a unit test of `kiln_driver`: its jobs have no time left.

**4.3 The option sweep.**

```text
for form in option_table::entries() -> expand -> sample:          # every listed form, with a value
  if form changes the action or needs a file that is not there: must be a line of unswept.txt
  for carrier in [], [-fvisibility=hidden], [-fsanitize=address], [-fsanitize=memory],
                 [--coverage], [-fprofile-instr-generate], [-fclang-compat=19]:
    for probe in PROBES:
      a = outcome+ir(probe, BASE + carrier);  b = outcome+ir(probe, BASE + carrier + form)
      A: ir::difference(a.ir, b.ir, Names::Same) is some  =>  compare(a, b) is not equal / equal in core
  B: config differs and no probe under any carrier has an IR difference
       =>  form is a line of xtask/outcome-option-strict.txt
  every line of strict.txt and unswept.txt must still be true (exact, like outcome-diff-known.txt)
```

`BASE` = `-std=c++23 -S -emit-llvm -O0 -w -o -`. A list line is `<form> <reason> <text>`, the reason from a closed
set: `needs-construct` (the probes lack what the option changes) or `not-resolved` (the field is `read` and could be
resolved) in `strict.txt`; `action`, `needs-file`, `other-target` in `unswept.txt`. A wrong `strict.txt` line costs a
file, never an equal. Size: about 350 forms x 7 carriers x 6 probes x 2 tiny runs in process; PREDICTED 2 to 4
minutes, most of it `opt`; if longer, only `[]` runs for forms outside those carriers' parts.

**4.4 The attribute sweep.**

```text
for (name, min_args) in implemented_attributes():
  text = "__attribute__((name))" or with attr_sample(name); no sample => a line of unswept, continue
  for place in  definition | earlier declaration | later declaration | enclosing namespace |
                enclosing class | class used as parameter type | class used as template argument |
                template of an instantiation (declaration; out-of-line definition) | parameter |
                variable | static data member | enumeration | field:
    for carrier in [], [-fvisibility=hidden], [-fvisibility-inlines-hidden], [-fclang-compat=19]:
      a = probe;  b = probe with text at place            (skip when kiln refuses b)
      A: an IR item differs  =>  not equal / equal in core
  pinned: xtask/outcome-attribute-known.txt, a line per (name, place, carrier) that fails A, with
          the unit that owes the fix; at the end of this pass it has no line for the places
          enclosing namespace, enclosing class, template argument
```

A place is a marker comment in a probe (`/*@ns*/`), so a new placement is one line. PREDICTED 13 places x about 200
names x 4 carriers x 2 = about 21000 front-end runs on a 30-line file, no `opt`: 2 to 5 minutes; cut to the six places
that are another entity if it measures longer.

**4.5 Per-pair options.** `crates/kiln_driver/tests/outcome_pairs.rs` runs every pair of `tests/outcome/` under one
fixed command line, which is why no pair saw the visibility repro. The pass adds an options line to the pair format,
and step 0's programs as pairs.

## 5. Ruling 4: order, and unit-level content

| IR content | follows | state on the combined branch |
|---|---|---|
| module flags, `llvm.linker.options`, ident | `CodegenOptions`, `Target` (`module.rs` `trailer()`) | in `config` |
| `llvm.dependent-libraries`, module asm, `#pragma weak` / `redefine_extname`, aliases without a row | unit items, in order (`rows.rs` `unit_items`) | digested |
| `llvm.global_ctors`, `llvm.global_dtors` | `start_sequence`, `ctor_dtor_functions` | `init_order` (`live.rs`); unknown when a function is not emitted at its definition |
| inferred `nounwind`, order of on-use functions | `order.rs` | digested |
| `llvm.used`, `llvm.compiler.used` | `note_used_attrs`, push order | `order.rs` takes **function** rows only; variables: none found |
| `llvm.global.annotations` | `annotate.rs` | an annotation makes its row unknown: safe |
| order of the definitions; `_GLOBAL__sub_I_<file>`, `source_filename` | emission order; the input's name | outside the claim (design page 1.3: "as a set"); the spec says so |

Ruling: `order.rs` builds its used list over function **and variable** rows (kinds through `Ast::emission_attr`, as
`note_used_attrs`); a used variable not emitted at its definition (an inline variable, a static data member of a
template) makes the list unknown with `fact("place where a variable is emitted")`. `init_order` takes
`cfg.static_destructors`. `ext/wp-6895` alone has neither `order.rs` nor `live.rs`: decision D1.

## 6. Ruling 5: what belongs to this unit; the order of work for ONE pass

On the combined branch (D1). The pass may stop only at the end of a step.

0. **Step 0** (section 8), results in the PR text; no fix before it.
1. **Visibility** (2.1 to 2.6): `emission_opts`, `OutcomeConfig`, `Queries`, `Lv` per declaration in function,
   variable, class, enumeration and declared rows and alias items, the lint rule, `outcome-visibility-sites.txt`, the
   pair options line (4.5), pairs V1 to V6 and S4.
2. **The other defaults**, same mechanism: every `EmissionOpts::default()`, `StaticDestructors::All` and `target_of`
   site; pairs E1, E2.
3. **`config`** (3.1 to 3.4): the third class, the five sub-structures apart, `pass_plan`; tests in
   `crates/kiln_driver/tests/outcome_entry.rs` for C1 to C4.
4. **The sweeps** (4.1 to 4.4) with their lists; then 2.7 and section 5's used variables.
5. **Text**: `spec/driver.md` "Outcome entry" (the three classes, 3.5's sentence); design page 1.1 (its sentence on a
   closed list of options becomes 3.1's rule), 1.3 (D3), 5.3 (visibility and emission as derived choices under
   `config`); `docs/VALIDATION.md` (the two generators).

Not this unit's: a row's body stream; a symbol-head function in code generation; C; LTO.

## 7. The review notes' attack list

1. For each row kind (function, variable, static data member, class with vtable, enumeration, referenced declaration,
   alias) and each of namespace attribute, class attribute, pragma push, template argument's class, earlier and later
   redeclaration: a pair under the three visibility options, alone and together, with IR that differs in `hidden` /
   `protected` / `dso_local` and an equal verdict.
2. A place of `crates/kiln_codegen/src` that sets a visibility and is not in the pinned list, or is classed wrongly
   there. A default the lint missed in `crates/kiln_sema/src/outcome/` (a `Default::default()` of an options type, a
   literal `22`, a `Target` without the level).
3. `-fclang-compat=19`: a pair whose emission (root or on use, linkage) differs at 19 only.
4. An option of `args.rs` that the help text lacks (the sweep cannot see it). A field classed `resolved by f` with a
   reader outside `f`'s builder; a `not read` field that reaches `opt`, code generation or the evaluator. Two command
   lines with equal `config` and different IR.
5. An attribute on another entity than the row's (the places of 4.4, and ones not among them) that changes an IR item
   of an equal row.
6. Swaps: two used variables; a used variable and a used function; two constructor functions; a constructor function
   and a dynamically initialized variable of one priority.

A further strict case (not comparable, IR equal) is a `strict.txt` line, not a finding.

## 8. Step 0: measurements before any fix (combined branch)

- **V0** the visibility sites: `git grep -n -E '\.visibility =|visibility:' -- crates/kiln_codegen/src`, each classed
  (2.5). **V1** the measured visibility repro (function; alias): not equal already.
- **V2** `namespace __attribute__((visibility("default"))) N { int v = 1; }` against `namespace N { int v = 1; }`,
  both `-fvisibility=hidden`. PREDICTED equal, IR different.
- **V3** V2 with `struct S { virtual ~S(); }; S::~S() {}` in `N` (vtable, type info), and with an `enum class E {}`
  used in `typeid`. PREDICTED equal, IR different.
- **V4** `struct __attribute__((visibility("hidden"))) A {}; template<class T> int f() { return 1; } int g() { return
  f<A>(); }` against `A` without the attribute, plain options.
- **V5** `struct S { void f() {} }; void g(S s) { s.f(); }` with and without `-fvisibility-inlines-hidden` (`config`
  must differ). **V6** V2 with `#pragma GCC visibility push(default)` in place of the attribute.
- **S4** `namespace __attribute__((visibility("hidden"))) N { void g(); } void f() { N::g(); }` against the plain
  namespace, `-fvisibility=hidden`: PREDICTED `declare hidden` against `declare`.
- **E1** a pair that differs only where `emission.rs` asks `clang_compat >= 22`, under `-fclang-compat=19`. **E2**
  `struct T { ~T(); }; T a;` against `[[clang::no_destroy]] T a;` under `-fno-c++-static-destructors` (IR equal there;
  the verdict is at worst different).
- **C1** `-dumpdir a/` against `b/` (MEASURED not comparable today); `-L a` against `-L b`; `-Wl,-Map,x` against none:
  comparable after step 3. **C4** the three options of the measured pass-parameter repro: not comparable after step 3
  too.
- **C2** `-O0` against no `-O`; `-fexceptions` against none; `--target=<the default>` against none; the two back ends:
  comparable or not, and is the IR text the same.
- **C3** the five path options of 3.2 under `--coverage` and `-fprofile-instr-generate`, without `-g`: is the IR after
  the passes the same.
- **O1** the measured constructor-order repro: PREDICTED "equal in core", `init_order` different. **O2** swap
  `__attribute__((used)) static int a = 1;` and `b`; a used variable and a used function. **O3** swap a dynamically
  initialized variable and a constructor function; the same with `init_priority(200)` and `constructor(200)`.
- **P1** `template<class T> struct S { __attribute__((pure)) int f(); }; template<class T> int S<T>::f() { return 1; }
  int g(S<int> s) { return s.f(); }` against the same without `pure`; likewise `const`; `no_destroy` and `tls_model`
  on a variable template.

## 9. What must read unknown or not comparable for now

- **Unknown**: a row kind not yet moved to 2.4 while the visibility query is active (only if the pass stops inside
  step 1); an entity behind a visibility site of no listed class (2.5); the used list when a used variable is not
  emitted at its definition; and as today: `init_order` with a constructor or destructor function not emitted at its
  definition, C units, reporting sanitizers, coverage mapping, link-time metadata.
- **Not comparable although the IR may be equal**: every `Args` field still `read` (`-flto`, `-disable-llvm-passes`,
  `llvm_dir`, the prefix maps), and spellings not yet resolved.

## 10. Decisions

- **D1** The pass is made on the combined branch; the entry lands after the units that branch holds.
- **D2** Split. The entry's own pass is steps 0 to 2 and their text. `config`'s third class, the pass plan and the
  option sweep (section 3, 4.1 to 4.3, step 3) are one further package; the attribute sweep, 2.7 and the used
  variables (4.4, section 5) another. Until the first of those lands, `config` stays strict: command lines that differ
  in a path or a spelling may be not comparable although the generated code is the same; never equal.
- **D3** The sweeps compare the driver's `-S -emit-llvm -O0` output after the passes; the pair harness stays as it is.
- **D4** The LLVM tools' identity is not part of `config`.
