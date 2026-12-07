# WP-4477: written occurrences for declarator chains

Design note for the declaration type extent model (`WrittenSide::Extent`).

## 1. Diagnosis

Types are interned and carry no source locations. An occurrence is found by
searching `templ.written_locs[key]` inside the active `WrittenScope`, with a
per-key cursor (`Substituter::written_used`). Three independent defects
motivated this design:

- D1 raw order. `After`/`Before` compare raw `Loc`s; macro tokens sort after
  all file tokens.
- D2 no extent. A declaration's scope is `After { bound = decl-specifier start }`,
  unbounded. A later declarator of a group walks into its sibling's declarator
  (even without macros: `K (*g)(K), (*h)(K);` gives `h`'s parameter no row and
  no miss).
- D3 expression holes. Expressions inside a declared type (array bound,
  `noexcept`, `decltype` operand, declarator attributes) have their own tight
  scope, but the declaration's cursor also walks through their tokens (e.g.,
  `int (*p[sizeof(K)])(K);` duplicates the row on the bound's `X`, leaving the
  parameter's `X` without a row).

Fixing D1 alone and then teaching the *substituter* where declarator chunks are
written (flooring at the declarator-id, tracking `declarator_begin`, or
reordering substitution into written order) breaks down because an interned
type cannot tell which chunk owns which token: a function type in a
decl-specifier is not a declarator chunk, a member-pointer class sits left of
the declarator-id, the substitution anchor is not the declarator-id during
function-template deduction, and reordering substitution changes SFINAE versus
hard-error semantics.

Key observation: **chunk order does not need to be known.** Inside one
declaration, two substitutions of the same key (same interned type, same
arguments) produce identical rows. Only the *set* of tokens claimed matters. A
cursor that hands out the declaration's own tokens of that key one after
another is a bijection for any substitution order, provided it (a) never leaves
the declaration's own tokens and (b) never enters a nested expression's tokens.

## 2. Chosen model: declaration type extent ("Extent" scope)

For a declaration `D` whose declared type is instantiation-dependent, the
parser-known extent is

    Sigma(D) = [S, spec_end)  U  [begin, end)      (token/expansion order, `token_cmp`)

`S` = decl-specifier start (`decls.cold.begin_loc`), `spec_end` = first token
after the decl-specifier-seq, `begin` = `D`'s declarator start
(`Declarator::loc`, or `S` for parameters), `end` = first token after `D`'s
declarator (before any initializer, default argument, or bit-field width). For
the first declarator `spec_end == begin`. Holes `H(D)` are token ranges of
expressions nested in the declared type (including nested bounded scopes and
expression operands of `D`'s attributes and annotations).

- **Invariant (I1, claims).** Under `D`'s scope, the `i`-th substitution event
  of key `K` (`anchor == scope.anchor`, `remember`) returns the `i`-th
  occurrence of `K` in `Sigma(D) \ H(D)` in token order. It never returns a
  token outside `Sigma(D) \ H(D)` as a row position.
- **(I2, fail closed).** When no such occurrence is left, the lookup runs the
  legacy unbounded `After { bound = S }` code path with the same cursor, and if
  that location lies outside `Sigma(D) \ H(D)` it is marked guessed, so the
  recording site notes a spec-miss, never a row.
- **(I3, order independence).** I1 holds for every substitution order;
  `subst/types.rs` keeps clang's substitution order unchanged.
- **(I4, mode independence).** `Sigma(D)`, `H(D)`, and the chosen locations do
  not depend on `-fkiln-written-refs` (WP-4637/WP-4646: recording must not move
  diagnostics or points of instantiation).
- **(I5, backstop, recording only).** At a successful exit of `D`'s scope that
  pushed at least one row (with pattern nodes enabled and no new errors or
  SFINAE failures during the scope), every occurrence in `Sigma(D) \ H(D)` of a
  key touched in the scope that lies after that key's cursor and has a
  `PatternNode::Type` entry gets a spec-miss.

Consequence for written refs off: semantics, diagnostic order, and wording
stay unchanged. A diagnostic or point-of-instantiation location (and any
duplicate-location coalescing) differs from the unbounded scope only where the
previous scope picked a token outside `Sigma(D) \ H(D)`: later declarators
(D2), expression holes (D3), and macro expansion order (D1). For example, on
`void (*g)(typename T::X), (*h)(typename T::X);` and
`int (*p[sizeof(typename T::X)])(typename T::X);`, the unbounded scope picked
`g`'s token for `h` and the array bound's token for `p`'s parameter, whereas
clang 19/22 and the extent model report each diagnostic at its own occurrence.
Each such difference is pinned by clang-checked `//@ diag` tests.

## 3. Alternatives evaluated

- Reserving each chunk's cursor in written order before substituting: requires
  knowing the number of occurrences each chunk will consume, i.e., a pre-walk
  that mirrors the substituter (alias sugar, `decltype`, packs). Any mismatch
  is a silent hole. Rejected.
- Snapshotting and restoring the cursor per declarator chunk: requires a token
  range per chunk, which interned types do not carry; proxies based on
  declarator-id or `declarator_begin` break on function types in
  decl-specifiers, member-pointer class qualifiers, and call-site deduction
  anchors. Unnecessary given the key observation. Rejected (the per-*scope*
  cursor save/restore of `with_written_scope` stays).
- Parse-time occurrence list per declarator in parser order (generalizing
  WP-4231's `leading_type_locs`): order-independent and exact, but built from
  written-ref rows it exists only while recording (breaks I4), and a
  mode-independent log needs new bookkeeping across tentative parses plus a
  `Vec` per declarator. Extent achieves the same property with intervals: token
  order equals parser order, 12 bytes per dependent declarator, and no parser
  replay issues.

## 4. Data structures

Parser (`kiln_parse`), three assignments, no logic:

- `DeclSpec::after: Loc` set at the exit of `parse_decl_specifiers_from`
  (`self.loc()`).
- `Declarator::after: Loc` set in `parse_declarator_in_group` after
  `parse_declarator`, and at the parameter declarator's end in the parameter
  loop (before `=`); copied into `ParamInfo::type_after`. An invalid location
  means "no extent" (legacy behavior), so a missed path degrades safely.

Sema:

- `TemplState::decl_type_spans: FxHashMap<DeclId, DeclTypeSpan { spec_end, begin, end }>`
  (snapshotted). Written by `note_decl_type_span` for typedefs, fields,
  variables, static data members, and parameters; copied to instantiated
  declarations at all three `begin_loc` copy sites in `subst/decls.rs`.
  Recorded only when all four locations are valid and ordered
  `S <= spec_end <= begin < end` by `token_cmp`.
- `WrittenSide::Extent { decl: DeclId, spec_end: Loc, begin: Loc }` with
  `bound = S`, `limit = end` (exclusive). `decl_written_scope(d, loc)` returns
  it when a span exists; otherwise it falls back to the legacy span-less rule
  (raw `begin < loc`, `After`/`Before`). The anchor is never used as a
  position.
- `WrittenState` (`subst/mod.rs`) gains `holes: Vec<(Loc, Loc, bool)>` (usually
  empty) and `rowed: bool`.
- Token-order index: lazy cached `TemplState::written_locs_exp` sorted by
  `token_order_key`, with incremental upkeep when `note_written_loc` appends.
  `written_loc_in_expansion` is built around one primitive
  `Sema::next_written_in(key, from, from_incl, to, to_incl) -> Option<Loc>`
  (direct raw binary search when the key has no macro occurrence and both ends
  are file locations of one entry without an inclusion between; otherwise the
  cached index, `O(log N)`).

Substituter (`subst/mod.rs`):

- `extent_next(key, sc, prev) -> Option<Loc>`: next occurrence after `prev` (or
  from `S`) in segment 1 then segment 2, skipping holes (restarting the search
  at a hole's end). `prev` outside `Sigma(D)` means exhausted.
- `occurrence()`: for `Extent` with matching anchor and a `Type` key: on an
  `extent_next` hit, store cursor, `unguess`, and return. On a miss, run the
  legacy `After` branch with `WrittenScope { side: After, limit: INVALID, ..sc }`
  (cursor remembered as before); if the result is not in `Sigma(D) \ H(D)`,
  insert it into `written_guessed`. Non-`Type` keys take the first occurrence
  in `Sigma(D)`, else the same fallback.
- Holes:
  1. On entry to an `Extent` scope for `decl`, pre-register operand expressions
     of `decl`'s attributes, annotations, and alignment expressions
     (`push_decl_attr_holes`) so outer type substitution skips declarator
     attributes (e.g., `[[gnu::aligned(alignof(typename T::X))]]`).
  2. At `with_written_scope` exit, if the restored outer scope is `Extent` and
     the inner scope is bounded (`limit` valid: expression scopes, inner
     `Extent`s), push `(inner.bound, inner.limit, hi_incl)` to the outer state.
     Same in `finish_leading_expr` when the current scope is `Extent`.
  3. `written_hole_expr(e)`: push `[begin_loc(e), end_loc(e)]` when the current
     scope is `Extent`. Called from `subst/types.rs` *before* the sibling type
     substituted first: the array arms with an expression bound (before the
     element), the `Function` arm for a `noexcept` expression (before the
     return type), `DependentVector` (before the element), and
     `DependentAddrSpace` (before the pointee). These one-line calls are the
     only changes to `subst/types.rs`.
- Sweep (I5): `note_spec_type`'s row path sets `rowed`. At `with_written_scope`
  exit for an `Extent` scope, if `rowed`, `has_pattern_nodes()`, and neither
  the error count nor `sfinae_errors()` moved during the scope, enumerate
  `extent_next` from each touched key's cursor; each hit with a
  `pattern_entry(PatternNode::Type(..))` gets `note_written_spec_miss(at, true)`.
  Recording only, with no effect on locations.

Unbounded scopes converted to `WrittenScope::expansion(at)` (alias,
base-specifier, enum base, friend, default template argument, trailing return,
expression scopes) preserve `After`'s fallback: nothing at or after the bound
gives the nearest occurrence, marked guessed, not the anchor.
`WrittenSide::Expansion` carries `or_nearest: bool`; converted unbounded scopes
pass `true`, while bounded/existing `Expansion` callers (`partial_arg_scope`,
`nttp_written_scope`, `anon.rs`) pass `false` and keep their behavior.

## 5. Shapes (`K = typename T::X`)

| shape | legacy unbounded scope | under Extent |
|---|---|---|
| macro-spelled members: `PASS(K) a; PASS(K) b;` | misses / row on wrong token | each `Sigma` is one expansion; own row |
| shared declarator: `TY (*g)(TY), (*h)(TY);` | `h`'s parameter silent | `h`: segment 1 = shared `TY`, segment 2 = `h`'s declarator; rows on both, `g`'s tokens unreachable |
| function type in decl-specifier: `Fn<void(K)> a;`, `a, b;` | ok | events in decl-specifier segment; no floor to lose them |
| member pointer: `void (Fn<K>::*mp)(K);` | ok | pointee parameter claims token 1, class claims token 2: both rowed (I3) |
| shared member pointers: `..(Fn<K>::*mp)(K), (Fn<K>::*mq)(K);` | `mq` silent twice | `mq`'s `Sigma` excludes `mp`'s declarator |
| nested function pointers: `void (*(*cb)(K))(K);` | ok | two events, two tokens |
| array bound hole: `void (Fn<K>::*a[sizeof(K)])(K);` | parameter silent | bound pre-registered as hole; class and parameter rowed, bound by its own scope |
| `noexcept` hole: `auto (*f)(K) noexcept(sizeof(K)>0) -> K;` | trailing silent | `noexcept` hole registered before the return type |
| `decltype` cast hole: `decltype(static_cast<void(*)(K)>(nullptr)) (Fn<K>::*m)(K);` | parameter silent | cast's scope becomes a hole at its exit, before the declarator's events |
| declarator attribute hole: `K (*a [[gnu::aligned(alignof(K))]])(K);` | attribute claimed / miss | attribute operand pre-registered as hole on `Extent` entry; all three rowed, zero misses |
| member-pointer SFINAE vs hard-error order | accept / reject as clang | `subst/types.rs` order unchanged; identical |
| deduced function-template parameter with call-site anchor | miss | span is keyed by the parameter declaration; the call-site anchor is only compared for equality |
| macro alias / trailing return: `using U = PASS(K);`, `-> PASS(K)` | silent / miss | token-order `expansion(at)` conversion |
| member function leading return (`Leading`) | ok | untouched |

## 6. Scope of changes

- `subst/types.rs` keeps clang's substitution order unchanged and adds only
  `written_hole_expr` calls before sibling type substitutions.
- `WrittenSide::Extent` and `TemplState::decl_type_spans` replace unbounded
  declaration scopes for dependent-typed declarations.
- Token-order helpers (`token_order_key`, `written_locs_exp`, `next_written_in`),
  macro-aware `Before` lookup and `note_guess` comparison, token-order `max` in
  `ret_written_scope`, member-template NTTP `nttp_written_scope`, and
  `WrittenScope::expansion(at)` (with `or_nearest: true`) handle expansion-order
  ordering uniformly.
- `pch_snapshot.rs` bumps `FORMAT_VERSION` (`270 -> 271`) for
  `TemplState::decl_type_spans`.
- `spec/sema-templates.md` §5.8 documents the extent model and invariants I1–I5;
  `spec/ast.md` §18.9.4 notes that module declaration images do not yet carry
  spans (tracked in `WP-4768`).

## 7. Test plan

Existing and ported coverage:

- `wp4477_*` unit tests (including `wp4477_declarator_shape_matrix`,
  `wp4477_function_type_in_decl_specifier_keeps_its_spec_rows`,
  `wp4477_many_macro_spelled_members_stay_linear`).
- Conformance tests: `subst-member-macro-occurrences`,
  `subst-default-macro-lambda`, `subst-default-requires-param-miss`,
  `spec-explicit-pch`.
- Recording invariance (`crates/kiln_driver/tests/decl_digest.rs`), full
  `cargo xtask ci`, and the `KILN_ORACLE=19 --oracle-only` lane.

Additional coverage:

1. Member-pointer substitution-order conformance pair (written refs off,
   checked against clang 19 and 22): SFINAE-first order (`f<int>(nullptr) == 2`
   via `static_assert`) and the reverse hard-error order
   (`int (T::*mp)(typename Hard<T>::type)`).
2. Function-template parameter extent unit tests with call-site anchors:
   explicit arguments, deduction, redeclaration after the call, macro-spelled
   parameter, member-function-pointer parameter, trailing return, and default
   argument (zero misses, exact rows per `X`).
3. Refs-off diagnostic location and error-count tests checked with clang 19/22
   (`//@ diag`): shared declarators, member-pointer declarator groups, array
   bounds, 2-D array bounds, `noexcept` expression holes, macro-spelled
   members, shared macro decl-specifiers, macro aliases, static member
   initializers, and trailing returns.
4. Recording invariance: declarator-chain, macro, and hole shapes in
   `decl_digest.rs` (declaration digests identical with and without
   `-fkiln-written-refs`).
5. Fail-closed cells in the matrix with expected misses and no wrong rows: a
   lambda with the same key inside an array bound, and
   `void (*(*cb)(int (*q[sizeof(K)])(int)))(K);` (a hole registered after an
   earlier event; every `X` gets a row or a miss).
6. Declarator attribute operand holes: `K a [[gnu::aligned(alignof(K))]];` and
   `K (*a [[gnu::aligned(alignof(K))]])(K);` (exact rows on every `K`, zero
   misses).
7. Scaling: `wp4477_many_macro_spelled_members_stay_linear` extended with 2000
   shared-specifier declarators and 2000 array-bound members.
8. PCH: shared-declarator and macro cases round-tripped through a snapshot
   (rows identical to source).

## 8. Risks and fallback

- `end` taken too early (before a trailing return or `noexcept`): tokens fall
  outside `Sigma`, rows become misses (fail closed; caught by the matrix).
- I5 over-reports when a token in `Sigma(D)` belongs to a construct that is not
  a nested bounded scope or pre-registered expression hole (for example, an
  un-holed type-operand attribute such as `alignas(type-id)` inside
  `[S, spec_end)`). Expression-operand attributes and annotations on `decl` are
  pre-registered as holes on `Extent` entry; any remaining over-reporting is
  permitted by `spec/ast.md` §18.14.11.
- Residual order dependence: a hole registered after an earlier event already
  claimed inside it (item 5 above). I5 turns the remaining unclaimed occurrence
  into a miss.
- Module declaration images do not carry spans yet: imported patterns fall back
  to the span-less occurrence rule (`spec/ast.md` §18.9.4, tracked in
  `WP-4768`).
- Memory: one 12-byte span per dependent-typed declarator in a hash map; can be
  split into two maps (end only / later-declarator starts) if needed.
- Fallback: no span, or any invalid or unordered location, falls back to the
  span-less occurrence rule.
