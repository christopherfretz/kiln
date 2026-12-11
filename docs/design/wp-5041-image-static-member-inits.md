# WP-5041 design: static data members of class template specializations whose initializer is in the image's bodies

Binding. Invariant: the importer's written-refs dump through the declaration image equals the replay's (rows and
keys, compat 19 and 22) and valid code is accepted, or the unit gets no image, with a named reason.

## 1. Root cause
Replay instantiates `G<int>` when the whole pattern exists (every member initializer included) and the pattern's
own rows are in the written-refs table. The image importer keeps neither condition:

1. **Type.** `build_image_records` completes a `complete` `Spec` record at its record position (`image_spec` ->
   `image_complete_spec` -> `require_complete`), in the record window, before `image_bodies`. In that window a
   pattern member has an initializer only when it is an expression section (`INIT_SECT`, `static_init_section`).
   A lambda-expression can never be a section (its body is statements; `F::LB => !texpr`), so the initializer
   comes with the bodies. A member of placeholder type (`auto`, CTAD) cannot be declared without it: it goes
   invalid (base: `(unresolved)` rows, internal errors, a wrong `enum { e = lam(3) }`) or stays undeduced (the
   attempt), and all that is instantiated in the window sees that: siblings, bases, other templates (F1).
2. **Rows.** Once the bodies are in, `image_mark_specs` instantiates again the initializers the unit instantiated
   (`image_spec_member_inits`, `note_var_rereferenced`), still before `image_refs` appends the unit's entries,
   so they cannot record per-specialization rows as replay does (rows lost, or spurious `spec-miss` rows). The
   writer leaves out a row whose entity is not a record (spec/ast.md §18.10.2); a closure of a specialization
   never is one (F2).

   *On the WP-5044 base* (`image_refs` now runs before `image_mark_specs`), the mark pass no longer precedes the
   unit's rows, but (b) is still needed: it instantiates the initializer as a lone member, from the bodies, where
   replay instantiated it with the class or from an earlier use. With (a) alone (the base's behaviour for these
   rows): row 8's eager `static const int w = [] ...(3);` gives `spec=G<int>::w` on the call operator's row where
   replay gives `spec=G<int>`; row 9's `decltype(G<int>::fp)` gives an extra token-less `conversion-function` row
   `spec=G<int>::fp`; row 9's `int arr[fp(1)];` is rejected by the importer ("constexpr variable 'fp' must be
   initialized by a constant expression"), all at compat 19 and 22. Rows 8 and 9 named (`G<int>::v`,
   `G<int>::fp(1)`) gave image == replay on that base; (b) declines them too, as §4 says.

## 2. Decision: B, decline at `--precompile`
No image for a unit that instantiated a static data member whose pattern initializer the image keeps in its
bodies, where the importer would have to instantiate it while it builds the image. Two existing rules have the
same cause and answer: a complete specialization of a class template with a bit-field or a default member
initializer (WP-1300), and a variable template specialization of placeholder type.

Rejected. **A (carry)** needs three mechanisms that do not exist: (i) the closure type at the record, i.e. a
carried declaration of an implicit specialization (the image only references specializations and re-instantiates
them), or completing specializations after the bodies (every record after the `Spec` assumes it complete);
(ii) rows whose entity is a closure member of a specialization: a new reference kind in `refs` plus
de-duplication beyond WP-5042's token-less rule; (iii) build-time instantiation after `image_refs`. Per-member
deferral (the attempt) cannot work: the observers of the member's type are unbounded (F1, bases, other
templates). **C (carry when nothing observes the member in the window)** has no exact write-time predicate:
observation is by dependent name in any pattern; the gain is one shape, a lambda member no interface code uses.

## 3. Mechanism
Writer only (`crates/kiln_sema/src/bmi_image*`); no format change, no importer change.

- `body.rs`, `var_payload`: where the initializer goes to the bodies (`Root::Init(rec, e)`, i.e.
  `static_init_section` returned `None`), when `d` is a data member of a class and `dep_member(d)` (a member of
  a carried class template pattern, a partial specialization's pattern or a class nested in one), push
  `(d, rec)` on a new `Writer::pending_static_inits: Vec<(DeclId, u32)>`.
- `kiln_ast/src/templates.rs`: read-only `member_insts()` over `member_map`, yielding
  `(specialization, pattern member, instantiated member)`.
- `specinit.rs`, new `spec_static_inits(&mut self) -> W<()>`, called in the writer right after
  `spec_implicit_members()?` (all records exist, before `walk_roots`). Empty list: return. Else keep the pairs
  still recorded (`recs[d] == rec`) and scan `member_insts()` once. A noted pattern member `p` with an
  instantiated member `m` in this unit is a hit when
  - (a) the type of `p` contains a placeholder or is a CTAD placeholder (`contains_placeholder`,
    `is_ctad_placeholder`): `m` cannot be declared in the window; or
  - (b) `might_be_constant_var(m)` and (`m` has its initializer, or `m` is `USED` or `REFERENCED`): the
    importer's mark pass would instantiate the initializer before `image_refs`.
  Hits are sorted by record and reported with `self.miss(rec, SPEC_STATIC_INIT)` (the census names the pattern
  member; outside a census the first one refuses the image).
- Reason, one string: `a specialization of a class template with an instantiated static data member initializer
  the image carries in its bodies`.
- The scan is keyed on instantiated members, not on `Spec` records, so specializations completed without a
  record of their own (bases, nested classes) are covered. A unit with no noted member pays nothing.
- Still carried: a member the unit never referenced (the importer's later use instantiates it after
  `image_refs`, as after replay); a non-constant `static inline` one (queued to the end of the importer's unit).
- Remove from the attempt: `TexprState::{pending_inits, late_inits, late_patterns}`, the reader's notes, the
  hook in `var_init_with_place` (`templ/subst/decls.rs`), `image_late_member_inits` and its call in
  `image_mark_specs`, the widened gate in `note_written_tl_pattern`.
- WP-5042 (importer-made token-less rows a carried row shadows are dropped) is disjoint: it covers build-time
  instantiation of *section* initializers; after this rule no non-section initializer is instantiated at build
  time, so no row of one is carried, lost or shadowed. With both applied every decision of §4 is the same;
  row 16 needs WP-5042. Build on main after it has landed. WP-5044 removed WP-5042's drop as never reached; a
  section initializer of placeholder type (row 16) is instantiated in the record window, before `image_refs`,
  so the drop is kept for the rows recorded before `image_refs` (WP-5050, below WP-5041).
- `IMAGE_VERSION` stays: same wire layout, and the importer reads what it read before.

## 4. Test matrix
`crates/kiln_driver/tests/image_lambda_members.rs`, rewritten. Every row: compat 19 and 22, written refs
on / with keys / off. Check: `-v` at `--precompile` gives the expected decision; the importer accepts (exit 0
with `KILN_VERIFY_WRITTEN_REFS=1`); its dump is byte-equal to the replay's. `D` = declined with the reason of
§3, `C` = carried. Members are of `template <class X> struct G` unless said; "used": named in the unit's code.

| # | Shape | Decision |
|---|---|---|
| 1 | `static constexpr auto lam = [](auto x) {...};` unit uses only `G<int>::touch`; the same, non-generic | D |
| 2 | 1 + `using L = decltype(lam);`; 1 + `static constexpr auto cp = lam;` (F1) | D |
| 3 | `static constexpr auto v = [](int x) {...}(3);`; `auto b = [](int x) { return a(x) * 2; };` (F2) | D |
| 4 | 1 + `enum { e = lam(3) };` with importer `static_assert(G<int>::e == 3)`; 1 + `static_assert(lam(1) == 1)` | D |
| 5 | 1 + `int arr[G<T>::lam(2)]` in another template `H<T>`; `G : Bs<X>` naming `Bs<X>::lam` | D |
| 6 | lambda member of a nested class, of a partial specialization, of an explicitly instantiated `G<int>` | D |
| 7 | CTAD member `static constexpr W w = W([] ...);`; closure used only in `module_use` (`G<int>::lam(0)`) | D |
| 8 | `static constexpr int v = [] ...(3);` unit uses `G<int>::v`; unit does not; `static const int w = [] ...(3);` (eager); `static constexpr auto k = [] { ... }();` unit uses `G<int>::k` (image row `spec=G<int>::k`, replay `spec=G<int>`) | D; C; D; D |
| 9 | `static constexpr int (*fp)(int) = [] ...;` used; `decltype(G<int>::fp)` only; `int arr[fp(1)]`; unused | D; D; D; C |
| 10 | `static inline int z = [] ...(1);` odr-used in `module_use` (plus a run test: same exit status) | C |
| 11 | `static constexpr bool b = requires(X x) { x + 1; };` used | D |
| 12 | pattern never instantiated in the unit; importer instantiates `G<int>` and calls `lam` | C |
| 13 | lambda in a static constexpr variable template member: unused; a specialization used | C; existing reason |
| 14 | lambda in a default member initializer (`G<int>` complete); namespace-scope `inline constexpr auto` variable template lambda, specialization used | existing reasons |
| 15 | non-template `struct S { static constexpr auto lam = [](auto x) {...}; using L = decltype(lam); }` | C |
| 16 | section initializer `static constexpr auto k = sizeof(X) + 1; using K = decltype(k);` | C |

Also: one entry with the reason in the `modules_bmi.rs` refusal table; the corpus pair
`written_refs/lambda-member-module-{image,replay}.cpp` keeps one golden (the image variant now replays);
`module.interface/image-lambda-members-run.cpp` stays. The image census of every `.cppm` under `tests/`
(235 units, refs off and on) is unchanged: the rule declines none of them.

## 5. Spec
- `spec/modules.md` §11.11: drop the attempt's "Forms carried by WP-5041" section (F3 goes with it; keep one
  blank line before "**Forms carried by WP-1360.**"). In the WP-1300 paragraph ("The importer completes a
  specialization while it reads the records ...") add the rule: predicate of §3, reason, what stays carried.
- `spec/ast.md` §18.10.2, "A per-specialization row whose specialization or entity is not a record is left out
  (the importer makes the row again ...)": add that this holds for instantiations the importer makes after the
  image is built; build-time ones are section initializers (WP-5042) or declined (this rule).
- `changelog.d/wp-5041.md`: fixed, wrong rows / internal errors through the image become a named decline.

## 6. Risks
- Coverage: units with such members replay. The test corpus has none; a search of the libc++ 19 and
  libstdc++ 14 headers finds no lambda-initialized static data member of a class template.
- (b) is wider than lambdas by design: any non-section initializer (a requires-expression with parameters).
  That turns two existing importer errors into declines and declines one shape that worked with refs off (row 11).
- Out of scope, existing on the base, each needs its own package: a constexpr function template specialization
  the unit used is instantiated by the mark pass before `image_refs` (spurious `spec-miss` rows, no lambda
  involved); a non-template class with `enum { e = lam(3) }` over a *generic* lambda member fails in the
  importer ("enumerator added to a complete enumeration"). The cure for the first, and the first step towards
  option A, is to run build-time instantiations after `image_refs`.
