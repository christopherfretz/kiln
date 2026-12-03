# WP-4263 design: `Ut_` vs typedef name for an unnamed local class in an instantiation

Study only; nothing in kiln/ was changed. Base: kiln main d3d1d6964. Oracles: clang++-19, clang++-22,
`--target=aarch64-linux-gnu` and `--target=x86_64-linux-gnu`. Probe helpers:
(`sym.sh X.cpp` = clang 22/19 on both targets, `ksym.sh X.cpp` = kiln main vs clang 22).

## 0. Verdict

- The hypothesis is right in substance, with one correction: it is **instantiation-time**, not
  parse-time. In a non-template function clang never produces `Ut_` (it gives `1L`, or a hard error).
- Clang's choice is an accident of when its code generator first computes and caches a mangled name.
  It is **not** a pure property of the entity: clang itself splits one function across two TUs
  (`odr_late/`: clang 22 prints `same=0`), changes names under PCH, and differs between a module's
  own object and its importers.
- GCC 14 always uses the typedef name (`1L`). Kiln main does the same today and is ODR-safe.
- The design below reproduces clang's common-case result as a property of the entity, computed from
  an order-independent "request graph". It deliberately diverges from clang in the few cases where
  clang's own answer depends on TU order (listed in §2.4, each with an xfail test).
- A mismatch with clang here costs duplicate vague-linkage bodies and unequal function addresses when
  kiln and clang objects are mixed. It cannot cause an undefined reference, because local types force
  every TU to define what it uses. That makes ODR safety inside kiln the hard requirement and exact
  clang parity the soft one.

## 1. The empirical rule

### 1.1 Mechanism (inferred from behaviour; clang source was not consulted, the names are from memory)

Let `L` be an unnamed class defined in the body of a templated function `F`, named by
`typedef struct {...} L;`. When `F` is instantiated:

1. The class is instantiated. Its member function bodies (and those of its member classes and of
   local classes nested in them) are instantiated immediately, before the typedef declaration.
2. Each such body is instantiated "recursively": every function or variable definition it requires
   is instantiated right after it, transitively, still before the typedef.
3. Each finished function or variable definition is handed to code generation, which computes its
   mangled name at once and caches it. At that moment `L` has no typedef name, so it mangles as an
   unnamed type: `Ut_` (or `$_N` when it has no external linkage).
4. The typedef is instantiated and `L` gets its name for linkage. Everything named later uses `1L`.

Names that are not cached per declaration (static locals, guard of a static local, RTTI, vtables,
VTT, thunks, TLS wrappers) are mangled fresh when their body or table is emitted at the end of the
TU, so they use `1L` even inside a `Ut_` function.

The window is per instance of `L`. An entity named while `K` is open and `L` is already closed gets
`1L` and `Ut0_` in the same symbol (h7).

### 1.2 Which entities get `Ut_`

`Ut_` for `L` iff the entity's name was first computed inside `L`'s window. That is:

- **A. Function definitions instantiated in the window** with a user-provided body:
  member functions of `L`, of its member classes, and of local classes nested in them (including
  user-provided constructors, destructors, conversion functions, all structor variants); function
  template specializations; member functions of class template specializations (also those reached
  only through a vtable, and out-of-line `= default`); generic-lambda `operator()` specializations.
  This is transitive.
- **B. Variable definitions instantiated in the window**: variable template specializations and
  static data members of class template specializations, with their guard `_ZGV` and reference
  temporaries `_ZGR`.
- **C. Whatever a dynamic initializer of a B variable references**, because clang emits that
  initializer inside the window: the `operator()` of a lambda called in it, and even `_ZTI`/`_ZTS`.

`1L` for everything else:
- non-generic lambda `operator()` (also inside a `Ut_` function), implicit and in-class-defaulted
  special members, inheriting constructors;
- static locals and their guards, RTTI, vtables, VTT, thunks, `_ZTW`/`_ZTH`;
- anything first required after the typedef: uses in the enclosing body, uses from outside, lazily
  instantiated generic lambdas, default arguments used outside, unevaluated-only references;
- anything first required from `L`'s class-level contexts (default member initializers), which are
  processed before the member bodies and queue into the enclosing function's list (h8, h13);
- a template that is only declared when the window runs (h1).

### 1.3 Evidence table

Symbols are identical for clang 19 and 22 and for aarch64 and x86_64 unless noted.

| # | shape (probe) | clang symbol | L as | why |
|---|---|---|---|---|
| 1 | `L::g` in a function template (e1) | `_ZZ3recIiEDavENUt_1gEv` | Ut_ | A: member body instantiated in window |
| 2 | `L::g` in a non-template function (reviewer p5/p9) | `_ZZ2nfvEN1L1gEv` | 1L | no instantiation; bodies emitted after the declaration |
| 3 | explicit specialization `template<> auto es<long>()` (h14) | `_ZZ2esIlEDavEN1L1gEv` | 1L | ordinary function |
| 4 | `take(N{})` in `L::g`, N local to g (e1) | `_Z4takeIZZ3recIiEDavENUt_1gEvE1NEiT_` | Ut_ | A: transitive |
| 5 | `take(*this)` in `L::g` (h1 take2, h7) | `_Z5take2IZ3recIiEDavEUt_EiT_` | Ut_ | A |
| 6 | member of class template, used in `L::g` (e1 `Box<N>::vf`) | `_ZN3BoxI...NUt_1gEvE1NE2vfEv` | Ut_ | A: virtual, reached through the vtable |
| 7 | local class in a `Ut_` function, member fn (e1 `Loc::q`) | `_ZZ4takeI...NUt_...EiT_EN3Loc1qEv` | Ut_ | A |
| 8 | same local class: implicit ctor, `_ZTI/_ZTS/_ZTV` (e1) | `_ZZ4takeI...N1L...EiT_EN3LocC2Ev` | 1L | named late |
| 9 | static local in `take<N>`, in `Box<N>::vf`, in `N::nf` (e1) | `_ZZ4takeI...N1L...EiT_E2sl` | 1L | fresh mangle at body emission |
| 10 | non-generic lambda in `take<N>` / in `N::nf` (e1) | `_ZZ4takeI...N1L...EiT_ENKUlvE_clEv` | 1L | not handed over at instantiation |
| 11 | generic lambda `gl(1)` called in `L::g` (r2 table) | `_ZZZ2b4IiEivENUt_1gEvENKUlT_E_clIiEEDaS1_` | Ut_ | A |
| 12 | generic lambda written in `L::g`, called only outside (a12) | `...EN1L1gEvENKUlT_E_clIS0_EEDaS1_` | 1L | instantiated after the window |
| 13 | user ctor/dtor/conversion of N local to `L::g` (h10) | `_ZZZN2CTIiE2mfEvENUt_1gEvEN1NC2Ev` | Ut_ | A |
| 14 | `D() = default`, `virtual ~VB() = default` in class (a10) | `_ZZZ2r1IiEPKcvEN1L1gEvEN1DC2Ev` | 1L | not user-provided |
| 15 | out-of-line `Box<U>::Box() = default` (h11) | `_ZN3BoxI...NUt_1gEvE1NEC2Ev` | Ut_ | user-provided, A |
| 16 | all structor variants C1/D0/D1/D2 of `VB<N>` (h11) | `_ZN2VBI...NUt_...ED0Ev` | Ut_ | A |
| 17 | virtual thunks, VTT of `VB<N>` (h11) | `_ZTv0_n24_N2VBI...N1L...ED1Ev` | 1L | emitted with the vtable |
| 18 | STL in `L::g` (a14): 104 symbols | `Ut_` | Ut_ | A; the only four `1L` symbols are implicit, in-class-defaulted or inheriting ctors |
| 19 | `vt<N>`, `S<N>::iv`, `S<N>::jv`, constinit `vc<N>` (h5) | `_Z2vtIZZ3recIiEDavENUt_1gEvE1NE` | Ut_ | B |
| 20 | their guards (h5), `_ZGR` (h15) | `_ZGV2vtI...NUt_...E` | Ut_ | B: initializer emitted in window |
| 21 | `thread_local` variable template (h11) | `tl`,`_ZGV`: Ut_; `_ZTW`,`_ZTH`: 1L | mixed | wrappers named late |
| 22 | lambda called in a dynamic initializer (e2 `vlam`, h14 `vcallonly`) | `_ZNK4vlamI...NUt_...EMUlvE_clEv` | Ut_ | C |
| 23 | closure only stored by a variable template, called in `L::g` (h14 `vl`) | `_ZNK2vlI...N1L...EMUlvE_clEv` (variable itself `Ut_`) | 1L | constant-initialized, call named late |
| 24 | `typeid(U)` in a dynamic initializer (e2, e3) | `_ZTIZZ3recIiEDavENUt_1gEvE1N` **and** `_ZTI...N1L...1N` in one TU | both | C: clang emits two type_info objects for one type |
| 25 | deduced-return `atake`, constexpr `ctake` used only in `decltype` / array bound in `L::g`; odr-use outside (h9b) | `_Z5atakeIZ3recIiEDavENUt_2N2EEDaT_` | Ut_ | instantiated at once for deduction / constant evaluation |
| 26 | `sizeof(take(N4{}))` in `L::g`, odr-use outside (h9b, a9) | `_Z4takeIZ3recIiEDavEN1L2N4EEiT_` | 1L | no instantiation in window |
| 27 | default argument of an L member, call outside (a3 c) | `_Z4takeIZ2d2IiEivEN1L1NEEiT_` | 1L | instantiated at the call |
| 28 | `two(this)` in a default member initializer and in `L::h` (h8, h13) | `_Z3twoIPZ3recIiEivE2L1EiT_` | 1L | first required at class level, queued outside the window; also when the initializer is declared after `h` |
| 29 | `three(this)` in `L::h` only (h8) | `_Z5threeIPZ3recIiEivEUt_EiT_` | Ut_ | A |
| 30 | member class `M` of L, `M::mm` (h8) | `_ZZ3recIiEivENUt_1M2mmEv` | Ut_ | A |
| 31 | typedef-named member class `TM` of L (h8) | `_ZZ3recIiEivENUt_2TM2tmEv` | L: Ut_, TM: named | TM's typedef is a member, instantiated before the bodies |
| 32 | `L2` nested in `L1::g`: `L2::k`, `one(*this)` in k (h8) | `_ZZZ3recIiEivENUt_1gEvENUt_1kEv` | both Ut_ | both windows open |
| 33 | `two(x)` in `L1::g` after `L2`'s typedef (h8) | `_Z3twoIZZ3recIiEivENUt_1gEvE2L2EiT_` | L1 Ut_, L2 named | per-instance window |
| 34 | `take(l, *this)` in `K::k`, L closed (h7) | `_Z4takeIZ3recIiEDavE1LZS0_IiEDavEUt0_EiT_T0_` | L named, K Ut0_ | per-instance window |
| 35 | recursion `rec(L0{})`, `take<L0>` (a1) | `_Z4takeIZ3recIiEDaT_E1LEiS1_` | 1L | the open window is another instance |
| 36 | L in class-template member fn, static member template, lambda in a template (h10) | `_ZZN2CTIiE2mfEvENUt_1gEv` | Ut_ | A |
| 37 | L in a namespace-scope generic lambda (h10) | `_ZZNK3$_0clIiEEDaT_EN3$_01gEv` | `$_0` | unnamed and not externally visible |
| 38 | `typedef struct {} L;` as a member of a class template (h12) | `_ZN2CTIiE1L1gEv` | 1L | member bodies instantiated lazily, after the typedef |
| 39 | `typedef union`, alias form `using A = struct {...}` in a template (h12) | `_ZZ2raIiEivENUt_1gEv` | Ut_ | same window |
| 40 | numbering (h14) | `Ut0_`, `Ut1_`; `take<B>` = `1B_1`; `take<A>` = `1A` | n/a | typedef-named tags consume mangling numbers |
| 41 | template only declared when the window runs (h1, `odr_late/`) | `_Z4takeIZ3recIiEDavE1LEiT_` | 1L | cannot be instantiated in the window; **TU-order dependent** |
| 42 | declared, never defined template (h11 `undefd`) | `_Z6undefdI...N1L...EiT_` | 1L | named at the call |
| 43 | macro-expanded call in `L::g` (a11) | `_Z4takeIZZ2m2IiEivENUt_1gEvE1NEiT_` | Ut_ | A; locations play no part |
| 44 | non-template: instantiation that mentions L from `L::g` (h2, h4) | hard error "…after its linkage was computed" | n/a | kiln main accepts these silently |

### 1.4 Where clang is not self-consistent

| case | observation |
|---|---|
| late definition (`odr_late/`) | TU1 defines `take` before the window, TU2 after. clang 22: `…EUt_…` in TU1, `…E1L…` in TU2, link + run prints `same=0`. clang 19 does not emit `take<R>` in TU2 at all (link error). kiln main: `same=1`. |
| PCH (`pch/`) | `rec<int>` instantiated in the header gives `1L` when used through the PCH; `rec<long>` instantiated in the main file gives `Ut_`. Same header without PCH gives `Ut_` for both. clang 19 = 22. |
| modules (`mod/`) | clang 22, one-phase (`-fmodule-output`): the module's object uses `Ut_`; two-phase (`--precompile` then compile the .pcm) and every importer use `1L`. **clang 19 one-phase uses `1L`.** This is the only 19/22 difference found. |
| row 24 | two type_info objects for one type in a single TU. |

`-g`, `-O2`, `-fno-inline`, `-std=c++17` never change a name (optimization only removes symbols).

## 2. Kiln design

### 2.1 Rule, stated as a property of the entity

Definitions:
- **Window of L**: from the start of the instantiation of an unnamed local class whose pattern has
  a typedef name for linkage, to the instantiation of that typedef.
- **Unit**: a definition being instantiated: a function definition (function template
  specialization, member of a class template specialization, generic-lambda call operator
  specialization, member function of a local class) or a variable definition (variable template
  specialization, static data member). A non-generic lambda body, an implicit special member and a
  class body are not units; what they require belongs to the unit around them.
- **Request edge U → E**: while unit U is the innermost unit being instantiated, the definition of
  E is required (odr-use, constant-evaluation or return-type-deduction need, vtable use, default
  argument use at a call). Recorded on every request, also when E is already instantiated or queued.
- **Seed**: a member function `m` of a local class gets every window that is open when its body is
  instantiated and was opened inside the current unit.
- **Pin**: when E is requested by unit U while a window L opened inside U is still open (that is,
  from L's class-level contexts), E is pinned to the typedef name for L (row 28).

`tags(E) = (seed(E) ∪ ⋃ tags(U) for every edge U → E) \ pins(E)`, least fixpoint.

Mangling: when the symbol being produced is the function symbol (any structor variant) of E, the
variable symbol of E, or E's `_ZGV` / `_ZGR`, and E is *eligible*, every class in `tags(E)` is
mangled as unnamed (existing `Ut_` / `$_N` path) throughout that symbol. Every other symbol
(static locals, RTTI, vtables, VTT, thunks, `_ZTW`/`_ZTH`, lambdas, comdat keys that are not the
function's own name) is mangled with no suppression.

Eligible: a function whose definition was instantiated from a user-provided body
(`is_user_provided`, crates/kiln_abi/src/call.rs:2038 per review r3; not re-checked here) and is not a non-generic lambda call
operator, conversion or static invoker; or an instantiated variable definition.

Why this is ODR-safe: the edges, seeds and pins are produced by instantiating bodies, and a body
makes the same requests in every TU regardless of what was instantiated before. The fixpoint does not
depend on the order in which kiln instantiates anything. No source location is consulted.

### 2.2 Why not "mark what is instantiated while the window is open"

That is clang's literal rule, and kiln's instantiation order is close to clang's but not equal:
`Substituter::local_methods` (crates/kiln_sema/src/templ/subst/local.rs) defines `L::g` inside the
window, but what `L::g` requires goes to `inst.pending` and is drained after the enclosing function
is done (crates/kiln_sema/src/templ/pending.rs). Clang drains it inside the window.

Making kiln drain there would reproduce clang, including row 41, where the result depends on
whether a template happens to be defined yet. Any time-based rule has that hole, plus a second one:
an entity instantiated early by an untagged constant-evaluation use in one TU and by a tagged
request in another. The request graph closes both, and does not require changing kiln's
instantiation or emission order.

### 2.3 Where it is recorded

Sema (all new state in `InstState`, crates/kiln_sema/src/templ/mod.rs, and derives `Snap`):
- `anon_windows: Vec<(DeclId /*L instance*/, Option<DeclId> /*opening unit*/)>`
  - push in `Substituter::local_class` when `definition(d) == d`, the instance is unnamed and
    `typedef_for_anon(pattern).is_some()`;
  - pop at `set_typedef_for_anon(new, td)` in crates/kiln_sema/src/templ/subst/decls.rs:2097;
    also truncate to the entry depth when the opening unit finishes or fails.
- `anon_tracking: bool`, set at the first push. Every hook below starts with `if !anon_tracking
  { return }`, so a TU without this construct pays one predictable branch per request.
- `req_edges: HashMap<DeclId, SmallVec<DeclId>>` (unit → requested), `anon_pins`, and the tag sets.
- Current unit: the innermost frame on `inst.stack` of kind `MemberFunction`, `FunctionSpec`,
  `StaticDataMember` or `VarTemplateInit`. Other frame kinds are skipped.

Hooks:
1. `note_used_for_instantiation` (crates/kiln_sema/src/templ/class.rs:2685), before its
   "already defined" early return: record edge and pin. Same in `note_var_referenced` (:2067).
2. `instantiate_function_definition` entry (:1822) and `instantiate_static_member_def` (:2336), for
   requests that bypass (1): return-type deduction (deduce.rs), the Oven bridge, explicit calls.
   Not when called from `instantiate_pending` (the requester is no longer on the stack; the edge
   was recorded at request time).
3. `local_methods`: seed each `m.f`, and record the edge current-unit → `m.f`.
4. Vtable uses: `vtable_uses` entries are marked later by `define_used_vtables`
   (crates/kiln_sema/src/class/virtual/used.rs). Keep the requesting unit with each entry (side map
   while tracking) and use it as the requester when the virtual members are marked.
5. `queue_default_arg_uses` already replays through (1) at the call, which gives row 27.

Propagation is online: adding a tag to E pushes it along E's recorded out-edges (worklist). Tags are
therefore final at the end of `end_of_tu_instantiations`, before codegen mangles anything.

AST: `ast.templates.anon_window_tags: ColdMap<DeclId, ListId>` written from Sema for eligible
entities only, plus `anon_window_tags_empty()`.

Mangler (crates/kiln_abi/src/mangle.rs): `mangle_decl`, `mangle_structor`, `mangle_guard`,
`mangle_ref_temporary` look the entity up once (skipped when the map is empty) and set
`Mangler.suppressed: &[DeclId]`. In the unqualified-name path, a typedef-named unnamed tag whose
first declaration is in `suppressed` takes the unnamed branch. The numbering work from PR #1159
(`Ut0_`, `1B_1`: typedef-named tags consume mangling numbers, row 40) is reusable as is; its
`local_anon_mangle_ctx`, `spec_point_of_instantiation` and `is_suppressed_local_anon_tag` are dropped.

### 2.4 Deliberate differences from clang (all order-independent in kiln; each gets an xfail test)

| # | case | clang | kiln | reason |
|---|---|---|---|---|
| D1 | template defined after the window (row 41) | `1L` in that TU, `Ut_` elsewhere | `Ut_` always | clang's answer is the ODR break |
| D2 | declared, never defined (row 42) | `1L` | `Ut_` | same edge; cannot link either way |
| D3 | lambda called in a dynamic initializer of a tagged variable (row 22) | `Ut_` | `1L` until stage 3 | needs "initializer is dynamic" as an entity property |
| D4 | `typeid` in such an initializer (row 24) | two names | `1L` only | clang bug |
| D5 | complete-object ctor of a class with virtual bases, implicit, first called in such an initializer | `Ut_` for C1 | `1L` | same cause as D4 |
| D6 | local class inside a lambda in a default member initializer of L, requesting E before a later initializer does | first request wins | pin wins | not worth an ordering rule |
| D7 | instantiation done inside a PCH or a module | `1L` (22 one-phase module object: `Ut_`) | same as the plain TU | clang is not consistent with itself |

Non-template functions need nothing. Row 44 (clang's hard error) is a separate diagnostic gap;
suggest its own row.

### 2.5 PCH, modules

- PCH snapshot: all new Sema state is `Snap` and the AST map is in the AST image, so a TU that
  continues after the preamble keeps propagating (a tagged request queued in the header whose
  template is defined in the main file still tags its callees). Windows are never open at a
  snapshot point. Replay mode recomputes the same graph. The PCH format version must be bumped.
- Modules: write `anon_window_tags` for every serialized instantiated function and variable
  (crates/kiln_sema/src/bmi_ast). Edges are not exported: an importer's new requests come from
  bodies it instantiates itself. If an importer re-instantiates a specialization instead of reading
  it, it recomputes identical tags. Test both directions (module object vs importer).
- Required property in tests: plain TU == snapshot PCH == replay PCH == module interface object ==
  importer, symbol for symbol.

### 2.6 Cost

- No such class in the TU (almost all code): one branch per instantiation request, one
  `is_empty()` per mangled symbol. No allocation.
- After the first window: one small-vector push per request edge for the rest of the TU, plus the
  tag sets (one or two ids each). a14 (vector + sort + make_unique) has about 110 tagged entities.
- Mangler: the suppressed slice is checked only at a typedef-named unnamed tag, which is rare. The
  256-step frame walk of PR #1159 disappears. The exponential nesting cost (P8) is untouched.
- Measure on perf400 and deep16/20/22 from rev1159r3-probes; expect parity with main.

### 2.7 Open risks

- The graph is only as complete as the hooks. A request path that reaches neither hook 1 nor hook 2
  silently yields `1L` (safe, a clang mismatch). The a14 symbol count (104 `Ut_`, 4 `1L`) is the
  completeness check.
- Mangling during Sema (reflection linkage queries) sees the tags as of that moment; a D1-shaped
  program could add a tag later. Acceptable, document it.
- The mechanism in §1.1 was inferred from 40+ behavioural probes, not read from clang's source.

## 3. Test plan

Harness tests (clang 22 and clang 19 as oracle, both targets), in `tests/mangle/`:
1. `local_anon_window.cpp`: rows 1-21, 25-40, 43 from §1.3, one function per row. Take the cases from
   PR #1159's `local_anon_class_template.cpp` and add h5, h7, h8, h9b, h10, h11, h12, h13, h14.
2. `local_anon_window_stl.cpp`: a14 (requires libstdc++ headers); exact symbol set.
3. xfail repros, one file per row of §2.4 (D1-D6), each stating clang's symbol and kiln's.
4. Regression: reviewer probes a1-a14, q1-q7, wide300, x_alias give 0 diffs except D-rows.

Two-TU ODR link-and-run tests (driver tests; compile both TUs with kiln, link, run, expect `same=1`;
also assert the symbol sets of the shared entities are equal with `nm`):
- `odr_late/` (D1): template defined before vs after the window.
- rev1159r3-probes `odr/` (lazy generic lambda) and `odr2/` (recursive instantiation).
- order permutations: TU1 uses `take<R>` before calling `r.g()`, TU2 after; TU1 forces `rec<int>`
  through `decltype` at namespace scope, TU2 through a call at the end of the TU.
- constant-evaluation variant: TU1 has a namespace-scope `constexpr` use of a function that a
  tagged body also calls, TU2 does not.
- static local inside a tagged function: both TUs increment it, the counter must be shared.
- kiln + clang 22 mixed link of row 1/4/6 shapes: `same=1` (parity check, not for D-rows).

PCH and modules (driver tests): the five-way equality of §2.5 on a header holding rows 1, 4, 19
with one specialization instantiated in the header and one in the main file.

Sweep: base-vs-head symbol sets over tests/{mangle,mangle-sweep,codegen,differential,conformance};
only the new tests may differ. Gates: `cargo xtask ci`, `KILN_ORACLE=19 cargo xtask ci
--oracle-only --step unit`, `mangle_vs_clang`, `modules_bmi`.

## 4. Staging

PR #1159 should not land with rules 1 and 2. Split it: the WP-4211 (`DO…E`) and WP-4144 parts are
approved in substance and can land alone; the local-class part is replaced by the stages below.

1. **Stage 1, mangler plumbing + numbering (no behaviour change for `L` itself).**
   `anon_window_tags` map (empty), `Mangler.suppressed`, the numbering fix of row 40 (kiln main
   gives `1B` / `Ut_` where clang gives `1B_1` / `Ut0_`; this is independent of the window).
   Tests: row 40, unit test that a hand-filled map yields `Ut_`.
2. **Stage 2, the request graph.** Windows, units, edges, seeds, pins, online propagation, hooks 1-5,
   functions and variables with `_ZGV` / `_ZGR`. Tests: everything in §3 except PCH/modules; D1-D6
   as xfail. This is the stage that changes names; it needs the two-TU tests in the same PR.
3. **Stage 3, modules.** BMI write/read of the tag map and the five-way equality tests. The Snap
   derives and the PCH format version bump belong to stage 2, so PCH is correct from the first PR
   that changes names. Stage 2 must not ship in a release without stage 3.
4. **Stage 4, optional.** D3 (lambda called in a dynamic initializer of a tagged variable).
   Skip unless a real case shows up.

Separate rows suggested: clang's "after its linkage was computed" error (row 44); alias form
(WP-4237) picks up the window for free once the alias gives the class a name for linkage.
