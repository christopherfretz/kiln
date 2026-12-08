# WP-4833 `Ast::local_index`: exclusion rule and counter mechanism

Against `ext/wp-4833` at `6f7529dd5f7b`. The core (u32 on `VarData`, `FnState::next_local_index`,
pattern -> instantiation copy, PCH/BMI carry) stays. This replaces the earlier edge patches
(counter save/restore, `IMPLICIT` on `__u`) with one rule.

## 1. Decision

**Root cause of the duplicate and shifted indices**: the four sema leaves that create a block-scope `VarDecl`
allocate from the counter no matter who calls them. Parser and `Substituter` (and
`expansion_decomp`) share those leaves, so every non-parser caller needs its own patch.

**Rule**: a variable gets a fresh index iff
1. its decl-specifier-seq was produced by the parser (new `DeclSpec::from_parser`), and
2. it is a new entity (`!ext && prev_ok.is_none()`, as today), and
3. its semantic context is the open function or lambda call operator (`ctx == func.decl`, as today).

Everything else has `None`, except that a `Substituter`-created local receives its pattern's
value by copy (which may itself be `None`). Nothing else writes the field (BMI/PCH load aside).

**Do not reuse `DeclFlags::IMPLICIT`. Revert it on `__u`.** Reasons:
- `IMPLICIT` has 322 uses in 112 files (pgo.rs, coverage/records.rs:197, debuginfo/func.rs:109/320/332,
  odr_def, mangle, unused-var, dumps). Proving the new flag on `__u` safe means auditing all of
  them; the `__u` case is the first one found, not the last one possible.
- `IMPLICIT` is already not the index predicate: the block-scope anonymous-union object is
  `IMPLICIT` and is indexed (the PR's own `assert_local_index_invariants` special-cases it).
- With the revert, `kiln_codegen` is byte-identical to main, so the PGO blast radius is zero and
  pgo.rs needs no change. Fixing pgo.rs instead would leave every other reader unaudited.

**Mechanism, the only one**: `DeclSpec::from_parser` defaults to `false` and is set in the
parser's two `DeclSpec` constructors. All sema-side constructors (`DeclSpec::new` in
`pattern_declspec`, `expansion_decomp`, subst/anon.rs, subst/stmts.rs handler, new_delete.rs,
bmi_image/anon.rs) leave it false. No sema or parser struct stores a `DeclSpec`, so a parsed
one cannot be replayed under a `Substituter`. Hence: **the counter cannot advance under a
Substituter or for any synthesized declaration**, whichever `FnState` is current. The counter
save/restore and `declare_implicit_decomposition` become dead and are removed.

Failure direction: a forgotten copy site or a new synthesized declaration gives `None`
(caught by invariant T2/T5 below), never a duplicate or a shift.

Rejected: a `Substituter`-alive depth counter (needs `Drop` on a type holding `&mut Sema`,
breaks NLL at ~70 construction sites); explicit `assign` calls from kiln_parse (6 sites, same
intent, more places to miss); numbering by a body walk at function end (expanded copies are
made before the walk; index unavailable while the body is parsed).

## 2. Every block-scope `VarDecl` creator

All sema `builder().var(` sites, `holding_var`, `init_capture_var` were enumerated (grep at head).

Indexed (fresh, parser path only):
- Simple declaration, incl. `static`, `thread_local`, `constexpr`, `constinit`:
  parse/decl.rs:6360 -> `act_on_declarator` -> leaf sema/decl.rs:9556.
- Init-statement of `if`/`switch`/`for`/range-for: same path.
- Condition variable: parse/stmt.rs:1024 -> same leaf, then `act_on_condition_var`.
- Range-for loop variable: parse/stmt.rs:1589, and the `for (x : r)` error form stmt.rs:1542.
- `template for` for-range-declaration (the user's `e`), all three forms: same path, one
  pattern variable.
- Structured binding decomposition variable (the unnamed object that holds the initializer,
  `is_decomposition`): sema/struct_bind.rs:175 -> leaf :342. Bindings are `Binding`, `None`.
- Handler variable: parse/stmt.rs:1150 -> `act_on_exception_decl` -> leaf try_stmt.rs:133.
- Block-scope anonymous union object: parse/decl.rs:6251 -> `act_on_decl_spec_only` -> leaf
  decl.rs:15275.

Copied from the pattern (never fresh; counter untouched):
- `Substituter::var_decl` decls.rs:231 (block declarations, init-statements, conditions via
  stmts.rs:283, expansion for-range-declaration via expansion.rs:1249, local statics).
- `decomp_declare` decls.rs:315 (also the range-for and expansion decomposition forms).
- Range-for loop variable stmts.rs:898; handler stmts.rs:682; `local_anonymous_object` anon.rs:138.
- This covers function templates, member functions of class templates, generic lambdas
  (copy of a copy when the enclosing function was itself instantiated), local classes, and
  parse-time expansion in a non-template function (expansion.rs:302, same `FnState`).

`None` (no leaf with a parsed `DeclSpec` is involved):
- Range-for `__range`/`__begin`/`__end`: `implicit_range_var` range_for.rs:355.
- Iterating `template for`: `__range`, `__begin`, `__end`, `__iter`, `__b`, `__idx`:
  `expansion_var` expansion.rs:319. Enumerating form: no implicit variable.
- Destructuring `template for`: `auto&& [__u...]` from `expansion_decomp` expansion.rs:1081
  (synthesized `DeclSpec`), on the parse-time path and on the instantiation path alike.
- Tuple-like per-binding holding variables: `holding_var` struct_bind.rs:1079.
- Coroutine promise, parameter copies, `__coro_gro`: `coro_var` coroutine.rs:252.
- Init-capture variables: `init_capture_var` lambda/capture.rs:1655. Captures are fields.
- Synthesized loop counters: class/special/define.rs:1846, class/compare/synth.rs:387/472,
  meta/iterate.rs:203.
- NRVO is a late bit on an existing variable; temporaries are expressions. No `VarDecl`.
- Block-scope `extern` and redeclarations (`ext` / `prev_ok`), parameters, bindings.
- Variables whose context is not a function (statement expression at namespace scope,
  static data members: class/members.rs:400, templ/class.rs:2758, member.rs:144/663, decls.rs:390).

Uniqueness, stated exactly: within one function, index <-> pattern declaration is a
bijection. Expanded copies of one pattern local (N elements of a `template for`) share its
index by design; two locals with different declaration loci never share one.

## 3. Code changes, in order (against `6f7529dd5f7b`)

1. `crates/kiln_sema/src/declspec.rs:215`: add `pub from_parser: bool` to `DeclSpec` (doc:
   set only by kiln_parse; false for every sema-synthesized decl-specifier-seq). `Default`
   gives false.
2. `crates/kiln_parse/src/decl.rs:1246` (`parse_decl_specifiers_from`) and
   `crates/kiln_parse/src/stmt.rs:1535` (`for (x : r)`): set `ds.from_parser = true`. Leave
   decl.rs:5159 (K&R parameter) alone.
3. `crates/kiln_sema/src/stmt.rs:281`: `assign_local_index(&mut self, v: DeclId, ds: &DeclSpec)`,
   first line `if !ds.from_parser { return; }`. This function is the whole predicate; update
   its doc comment to the rule in section 1.
4. Pass `ds` at the four leaves: decl.rs:9558, decl.rs:15276, struct_bind.rs:344, try_stmt.rs:134.
   decl.rs:15276 is in `act_on_anonymous_record_inner` (shared with the BMI image path, whose
   `DeclSpec` is synthesized): thread `ds` or the bool down from `act_on_anonymous_record`.
5. `struct_bind.rs`: delete `declare_implicit_decomposition`, `declare_decomposition_in` and the
   `implicit` parameter; `declare_decomposition` is the body again, calling
   `assign_local_index(v, ds)` unconditionally. No `IMPLICIT` on the decomposition.
6. `expansion.rs:1102`: back to `self.declare_decomposition(&ds, ty, &d, &dc, false)`.
7. `expansion.rs:302-311`: delete the `saved_local_index` save/restore; restore main's two lines.
8. Keep the five `copy_local_index` sites as they are. Keep bmi_image/PCH as they are.
9. `git diff origin/main -- crates/kiln_codegen` must be empty. Do not touch pgo.rs.
10. `spec/ast.md` §4.2 and the `Ast::local_index` doc: replace "compiler-synthesized implicit
    variables" as the criterion by the rule in section 1 (parser-declared, or copy of the
    pattern); say that expanded copies share the pattern's index.
11. Tests (`crates/kiln_parse/tests/local_index.rs`): `__u` is no longer `IMPLICIT`; find it by
    its binding name. Key the duplicate check on declaration locus, not on (name, bindings).

## 4. Invariant tests (each names its section in a comment)

T1 no duplicate. For every function in every test TU: map index -> declaration `loc`; two
   variables with one index must have one loc. Run it over a TU that mixes all forms below.
   [basic.scope.block], [stmt.expand].
T2 pattern == instantiation. For function templates, class-template members, generic lambdas
   (also nested in a function template), with: plain locals, statics [dcl.stc], init-statements
   and conditions [stmt.pre], range-for [stmt.ranged], decomposition [dcl.struct.bind], handler
   [except.handle], anonymous union [class.union.anon], discarded `if constexpr` branch
   [stmt.if]/2. Compare by loc: same loc => same `Option<u32>`. [temp.inst].
T3 expansion does not shift. Non-template function: `int a; template for (auto e : {..}) { int t; } int z;`
   with 0, 1, 3 elements, for the enumerating, iterating and destructuring forms: indices of
   `a`, `e`, `t`, `z` are identical in all variants, dense (0..3), and every expanded copy of
   `e`/`t` has the pattern's index. Same inside a function template and its instantiation.
   Nested `template for`. [stmt.expand]/5.1, /5.2, /5.3.
T4 synthesized are `None`: `__range/__begin/__end` [stmt.ranged]/1, the iterating set and
   `__u` [stmt.expand]/5, tuple-like holding variables [dcl.struct.bind]/4, coroutine variables
   [dcl.fct.def.coroutine]/13, init-captures [expr.prim.lambda.capture]/6, block `extern`
   [basic.link]. And they do not shift the user locals around them.
T5 completeness. In every non-instantiated function of the test TUs, every `Var` that was
   written by the user (named, or a decomposition whose first binding is not `__u`, or a
   handler variable) and is not `extern` has `Some`. This is what catches a parser path
   that misses `from_parser`.
T6 carry: the PR's `local_index_carry.rs` (PCH, BMI) unchanged.
T7 PGO, `tests/codegen/`, args `-fprofile-instr-generate -Xclang -disable-llvm-passes`, one
   file per form, expectations pinned from main's output (clang has no expansion statements
   to serve as oracle; say so in the test):
   - destructuring [stmt.expand]/5.3, the `__u` repro verbatim:
     `struct P { int x; long y; }; P a{1,2}, b{3,4};`
     `int g(bool c) { int s = 0; template for (auto e : c ? a : b) { s += e; } return s; }`
     The `?:` must own a counter: `__profc__Z1gb` has entry + `?:` (2 expected), and the
     increment for the true arm is not counter 0.
   - enumerating /5.1: `template for (auto e : {c ? 1 : 2, 3})`.
   - iterating /5.2: a class range with constexpr `begin`/`end`, `?:` in the init-statement
     and in the body.
   - range-for [stmt.ranged]: `for (int x : c ? v1 : v2)`.
   Also assert `git diff origin/main -- crates/kiln_codegen` empty in the PR description; that,
   not the tests, is the proof that counters equal main.
