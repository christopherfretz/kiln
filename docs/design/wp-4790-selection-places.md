# Selection-place attempt links: where a keyed attempt gets its place

Scope: spec/ast.md §18.14.12 "Selection-place attempt links", §18.15.
File:line references are at commit 0a31f6295918. "Observed" means measured
with a debug build of that commit under `KILN_VERIFY_WRITTEN_REFS=1
-std=c++20 -fsyntax-only -fkiln-dump-written-refs -fkiln-written-ref-keys`;
the verifier passed in every case shown.

## 1. Verdict

Saving and clearing `active_selection_places` and the attempt collectors at
instantiation entry is necessary, but it is neither complete nor checkable.
Replace the routing; keep the storage.

1. **No single entry choke point exists.** Three function families start
   work whose result is cached and shared between requesters:
   - instantiation frames: `push_inst_frame` (templ/stack.rs:545), 66 call
     sites: 29 key-scope frames in written_keys.rs and 37 others (§3);
   - context switches: `in_inst_context` (templ/class.rs:90), 27 call sites;
     it does not cover the third family;
   - implicit definitions: `push_synth` (class/special/define.rs:325), for
     special members (:405), defaulted comparisons (class/compare/synth.rs:93,
     560) and inheriting constructors (class/inhctor.rs:153).
     `define_implicit_special` runs without `in_inst_context` from
     class/temporary.rs:247, class/special/mod.rs:472, templ/class.rs:2328
     and from constant evaluation (oven_bridge.rs:674).
2. **Places and collectors are not the only ambient channels.**
   - Key scopes: `note_selection_attempt_key` writes to
     `key_scopes.scopes.last_mut()` (written_keys.rs:1273-1300) and three
     attach functions propagate when `!scopes.is_empty()` (1825, 1855, 2015).
     None uses the frame-aware owner (`written_key_owner`, :5839), so an
     opaque instantiation inside an open key scope links to that scope.
   - Proximity: `recent_written_ref_at_loc` (last 64 entries, :1922),
     `recent_spec_ref_at_loc` (last 32 rows, **no specialization filter**,
     :1904), `recent_written_ref_in_span` (:1976), `last_token_less` /
     `last_udc_token_less` (most recent row), `loc_attempts` and
     `pending_spec_attempts` (attached to whichever row comes next). A
     row-count window answers differently when a nested instantiation runs
     in between, which happens only for the first requester.
   - Transient place memory: `decl_type_places`, `base_type_places`,
     `base_loc_places`, `expr_type_places` are in `KeyScopes`, which no
     snapshot carries (snap.rs:91). After a PCH or module import they are
     empty and the code falls back to the ambient place.
3. **Nothing can check a link.** The verifier tests liveness, both
   directions and "at least one place" (written_refs.rs:2003-2160). A link to
   a wrong place satisfies all three.

Observed (column "today" of §5), 17 shapes measured: 10 link the key of a
body's attempt to a place outside that body (the requester's entry, the
first of two callers, a base specifier, an enclosing deduction), one gives
different places from a PCH than from its textual include, one shares a
single place between two specializations (D1), and 5 are correct.

## 2. Recommended design

**An attempt is owned by the cached entity being produced when it is made,
and can only be linked to a place owned by the same entity.** The owner is
derived from the structures that already decide where rows go. It is never
pushed or cleared by hand. Every link passes one function that compares the
two owners.

### 2.1 Home (derived, not maintained)

`Sema::selection_home() -> Home { Unit, Entity(DeclId), Key(KeyScopeId) }`, a
pure function of `inst.stack.frames` and `synth` (a `SynthContext` records
its `inst_depth`, define.rs:326-327). Walk outward from the innermost frame,
interleaving synth entries by `inst_depth`:

| frame or context | home |
|---|---|
| a frame owning a recording key scope (rules of `written_key_owner`) | `Key(scope)` |
| ClassInstantiation, MemberClass, Enum, MemberFunction, FunctionSpec, StaticDataMember, VarTemplateInstantiation, VarTemplateInit, Nsdmi, DefaultFunctionArg, ExceptionSpec, Annotation | `Entity(E)`, `E` = what `written_spec_key()` (written_specs.rs:148) gives for that frame |
| synth entry | `Entity(member)` |
| LambdaSubstitution, BindingInit, RequirementInstantiation | continue outward (part of the enclosing entity) |
| deduction, partial-match, alias, default-argument, prior-argument and constraint frames with no recording scope; DefaultArgChecking, PartialOrderingTtp, MetaSubstitution | continue outward (immediate context of the opener) |
| BuildingDeductionGuides | decision D4 |
| no frame left | `Unit` |

Consistency (debug assertion): when `written_spec_key()` is `Some(S)` and no
key scope owns, the home is `Entity(first(S))`. So the home equals the `spec`
field of every row created now. A new instantiation entry point must push a
frame to get its rows attributed at all; it gets the barrier with it.

### 2.2 Data flow

- **R1 note.** A collector records the stamp `(frames.len(), synth.len())`
  at open (two integer reads; the walk runs only when an attempt is noted).
  `note_attempt(key)` picks:
  1. in a `Key(s)` home, the innermost collector opened inside `s`, else
     `s.attempt_keys` (`Subst(key)` at close, as today);
  2. otherwise the innermost collector with **no boundary** between its
     stamp and now; a boundary is an `Entity` frame, a synth entry, a
     LambdaSubstitution frame or a recording key scope;
  3. otherwise the site place of R3; otherwise the attempt is *unplaced*
     (§2.3). It never falls through to an outer home.
- **R2 close.** `close_attempts(c, place)` sends the buffer to the sink with
  the collector's home. A key scope closing without a key hands its attempts
  to the collector that was innermost **when the scope opened** (index
  recorded at open).
- **R3 completion.** `PartialMatch` keys are linked only by the event "place
  P requires specialization C complete": `link_completion(C, site)`, called
  on entry of `instantiate_class_as` (templ/class.rs:1807; also for the
  already-defined path and for implicit instantiations), from
  `require_complete_unnoted` (:1172), `instantiate_for_init` (:1266),
  `require_complete_nns` (:1293), `require_complete_nns_ctx` (:1360) and the
  variable-template twins (templ/var.rs:76, 222). It runs in the requester's
  home, before any frame for C. The link is a function of (P, C): first use
  and cached reuse take one path. `record_spec_partial_attempt`
  (written_keys.rs:1812) only fills `spec_partial_keys`; it stops noting
  into collectors and scopes. `site` is: the explicit place argument, else
  R1 steps 1-2, else the innermost declared place with no boundary in
  between (`with_selection_place`, stamped like a collector), else unplaced.
- **R4 explicit place handles.** A place is the id returned by the code that
  created the row.
  - Calls, operators, member calls: `pending_written_ref` and the
    `resolve_written_*` results (already so in overload/call.rs:277-306).
  - Token-less rows: `push_token_less_resolved`
    (written_refs_tokenless.rs:339) returns its `TokenLessId`.
  - Declarator type, cast, `new`, `sizeof`, mem-initializer and base
    specifier at parse time: the `written_*_place_since(mark)` helpers stay
    (bounded by the construct just parsed).
  - The same constructs in an instantiation: `(S, entry)`, `entry` from the
    pattern-node map that snapshots and images already carry
    (`WrittenRefs::pattern_entry`, written_refs.rs:4268;
    written_refs_carry.rs:77; bmi_image/refs.rs:1502), extended with nodes
    for these constructs.
  - `return e;`: the operand's row id handed over by the code that built the
    operand, else the return type's place.
  - Deleted: the three `recent_*` lookups as place sources, `loc_attempts`,
    `pending_spec_attempts`, both "last token-less" slots, the four
    transient maps. `expr_attempts` may stay as a hand-over inside one
    full-expression; it must be empty when its home ends.
- **R5 places wrap actions only.** `with_selection_place` wraps the semantic
  action of its construct, never the parse or substitution of its operands.
  templ/subst/exprs.rs:1533-1535 breaks this today: `paren_list_init`
  substitutes the elements (:562) under the cast's place.

### 2.3 The sink and the verifier

`WrittenRefs::link_attempt(place, key, home_owner)` replaces
`link_selection_attempt(s)` (written_refs_subst.rs:761, 779) and is the only
writer of the link maps besides rollback, rekey and the loaders. In keys
mode it always checks:

| attempt home | accepted places |
|---|---|
| `Key(k)` | `Subst(k)`; a `Spec` or `TokenLess` row created after `k` opened (row marks taken at open; existing SFINAE fallback) |
| `Entity(E)` | `Spec(sid)` with `first(specs[sid].spec) == E`; `TokenLess(t)` with `t.spec == E`; `(E, entry)` (D1); for a synth member of a non-template class, `Written(w)` whose `enclosing` chain reaches that class |
| `Unit` | `Written(w)`; `TokenLess(t)` with `t.spec == None` |

A mismatch is not linked: the key gets a carried flag `PLACE_INCOMPLETE`
(dump: `place=unplaced`) and the pair goes to a rejected list.

Invariants: (I1) every link was accepted by the sink; (I2) an attempt is
linked in its own home or is unplaced; (I3) routing reads no state of
another home and no row-count window; (I4) every value a place is derived
from is carried by snapshots and images.

`KILN_VERIFY_WRITTEN_REFS=1` fails on:
1. a rejected link or a `PLACE_INCOMPLETE` key;
2. a committed `Deduction` or `PartialMatch` key without a place (existing);
3. containment: in verify mode each link records the source range of the
   construct that attached it, and the place's position must lie inside it
   (expansion ranges). This catches a wrong neighbour inside one home;
4. a hand-over stash left at the end of a home;
5. the existing liveness and bidirectional checks.

Checks 1 and 2 turn a wrong-place link into a visible missing place: the
shapes of §1 fail until the body's attempts are routed inside the body.

## 3. Entry points (reference; the design needs no code at them)

- Frames (templ/ unless noted): class.rs `instantiate_class_as`,
  `instantiate_member_class`, `instantiate_member_enum`,
  `instantiate_function_definition_inner`,
  `instantiate_out_of_line_defaulted`, `instantiate_static_member_def`,
  `subst_static_member_init`, `instantiate_nsdmi`,
  `alias_template_type_with_availability`, `arg_equals_default`; funcs.rs
  `instantiate_function_spec_definition`; var.rs `instantiate_var_spec_decl`,
  `instantiate_var_spec_init`; default_args.rs
  `instantiate_lazy_default_inner`; subst/decls.rs `default_args`;
  subst/lambda.rs `lambda_expr`, `lambda_declarator`; subst/local.rs
  `local_class`, `local_methods`, `local_exc_spec`; subst/contracts.rs
  `instantiate_declared_contracts`; ctad.rs `implicit_guides`, `alias_guide`,
  `build_alias_guide`; order.rs `deduce_partial`; deduce_call.rs
  `in_deduction_sfinae_frame`; args.rs `nttp_arg_param_type`,
  `default_template_arg_in`; ttarg22.rs `check_template_template_arg_22`;
  concepts/sat.rs `satisfy`; concepts/requires.rs `sfinae_as`; except.rs
  `substitute_exception_spec`; annot.rs `instantiate_annotations`;
  struct_bind.rs `decompose_tuple`; deprecated.rs
  `warn_alias_template_availability`.
- Implicit definitions: `define_implicit_special`,
  `define_defaulted_comparison`, the inheriting-constructor definition.
- Constant evaluation re-enters sema through `lend_oven`
  (oven_bridge.rs:603) for `instantiate_function_definition` (:708),
  `define_defaulted_comparison` (:347) and `define_virtual_dtor` (:674). Each
  pushes a frame or a synth entry.
- Deferred instantiations run from `end_of_tu_instantiations`
  (templ/pending.rs:123-140) and push frames like any other.

## 4. Determinism across images and caller order

- A cached entity is produced once, by whoever asks first. Its attempts are
  owned by it, so the requester cannot appear in a link.
- `PartialMatch(C)` links at every place that requires C complete, by
  (P, C), not by when the matching ran (R3).
- Repeats of a memoized `Deduction` key link at every place (existing rule;
  the stated exemption for a memoized successful deduction stays). Any other
  cache that lets a later selection skip a completion needs the same rule or
  a stated exemption.
- No transient place memory, no row-count window, no "most recent row": a
  unit that imports a pattern derives the place a unit that parsed it does.
- Twins test it: caller order swapped, PCH against textual include, module
  image against replay. The `key -> place` sets must be equal.

## 5. Test matrix

Prefix: `SP<T>` with partial `SP<T*>` holding `static const int v`; the key
is `partial:SP<int *>` unless noted. Each case asserts the exact place set of
the key in both directions and runs under the verifier. "Today" is the
observed link at this commit ("ok" = the expected place, measured for the
base shape of the row, not for every variant listed).

| # | shape | expected place | today | must not link |
|---|---|---|---|---|
| 1 | `auto h(T){return SP<T*>::v;}`; `h(1)` at 4:26 | `spec:expr 'v' in=h<int>` | `written:expr@4:26`; the `'v'` row has no link | the caller's `h` |
| 2 | case 1 with two callers, then swapped | the same single row in both orders | the first caller only (4:22, or 4:23 when swapped) | either caller |
| 3 | `[](auto x){return SP<decltype(x)*>::v;}`, two callers | `spec:expr 'v' in=operator()<int>` | `written:operator@4:21` (first caller) | either `operator()` entry |
| 4 | `constexpr int n(T)`; `int a[n(0)]; int b[n(0)+1];` | `spec:expr 'v' in=n<int>` | `written:expr@4:9` (the bound) | `n` at either bound |
| 5 | `Box<T>{int a[SP<T*>::v]; static const int w = SP<T**>::v;}`; `Box<int> b;` and `sizeof(Box<int>)` | one row per key, `in=Box<int>` | both keys at `written:template@4:1` | `Box` at either use |
| 6 | `Box<T>{int m = SP<T*>::v;}`; two `Box<int> x{}` | `spec:expr 'v' in=Box<int>::m` | `written:template@4:13` | both `Box` entries |
| 7 | `late<T>` instantiated at end of TU, two callers, both orders | `spec:expr 'v' in=late<int>` | ok | the callers |
| 8 | PCH. The prefix holds `Box<T>{T m; Box():m(7){}}` and `mk<T>(){T x(42);}`; the main file has `Box<M> x; mk<M>();` (constructor-template keys). Also: the prefix instantiates and the main file reuses; `Agg{M m;}` copied | dump equal to the textual-include twin, line for line | textual: `type@h:4:33`, `type@h:5:32`. PCH: `written:template@1:12` (main file), `mem-init@h:4:46`; the `5:32` link is missing | a main-file entry for attempts of the prefix's bodies |
| 9 | module image twin of 8 | equal to replay | not measured | same |
| 10 | `decltype(h(T())) g(T)`; `g(1)` | `spec 'v' in=h<int>` | `spec:expr 'h'@4:29 in=g<int>` | the `'h'` row in `g<int>`, `Subst` of `g` |
| 11 | `typename Outer<T>::type* g(T)`, an `Outer` member uses `SP<T*>::v`; with and without an earlier `Outer<int> first;` | `spec 'v' in=Outer<int>` in both | `written:expr` of `g(1)`, or `written:template` of `first` when present | `g`, `first` |
| 12 | `Der<T> : Base<T>`, a `Base` member uses `SP<T*>::v`; `Der<int> x` | `spec 'v' in=Base<int>` | `written:base@4:33` (in `Der`'s pattern) | the base specifier of `Der` |
| 13 | `r<N>` calls `r<N-1>`, each uses `SP<int(*)[N+1]>::v` | key of `r<0>` in `r<0>`, key of `r<1>` in `r<1>` | key of `r<0>` at `spec 'r' in=r<1>`; key of `r<1>` at the caller | cross links, the caller |
| 14 | default function argument `int = SP<T*>::v`, two calls | `spec 'v' in=d<int>` | ok | the callers |
| 15 | variable template `vt<T> = SP<T*>::v`, two uses | `spec 'v' in=vt<int>` | ok | the uses |
| 16 | `struct B{M m;}`, `M` has a SFINAE-rejected `M(U&&)`; `B c(b)` as a call argument; two uses, both orders | `written:type` of the field's `M` | ok | either use |
| 17 | `T conv(int i){return i;}` for `M` and `N` | `tokenless:converting-ctor in=conv<M>` and `in=conv<N>` | ok | each other |
| 18 | `mk<M>()` and `mk<N>()` with `T x(42); (void)T(43);` | per D1 | both specializations at `written:type@5:32` and `5:47` | one place shared by both |
| 19 | unit test: link a `Unit` place to a key noted in `Entity(E)` | rejected, key flagged, verifier fails | no such check | - |

## 6. Keep and rework

Keep:
- kiln_ast: `SelectionPlace`, the two link maps in `SubstTable`, accessors,
  rollback and rekey, dump lines, `TokenLessId`, snapshot and image carriage
  and validation.
- The collector pairs at the selection sites (call, operator, member, UDC,
  contextual conversion, structured binding, range-for, coroutine,
  allocation, literal operator, address of overload) and the `Subst(owner)`
  close path with its SFINAE fallback.
- The parse-time `written_*_place_since(mark)` helpers, the rule that
  repeats link everywhere, the spec text on place kinds.

Rework:
- written_keys.rs:1243-2030, the routing core (note, attach, propagate,
  scope close, completion, place stack): about 450 lines become about 300.
- About 40 call sites that use a deleted channel: `convert_call_args`
  (expr.rs:6685 on), class/construct.rs, struct_bind.rs,
  written_refs_tokenless.rs, init.rs, switch_conv.rs, `return_operand_place`
  (stmt.rs:2105-2126), class/ctorinit.rs:675 and
  class/special/define.rs:1163 (both prefer an active caller place over the
  field's place).
- kiln_ast: the sink with its owner check, `PLACE_INCOMPLETE`, the rejected
  list, the verify-only construct range, new pattern nodes, the `(S, entry)`
  place if D1 = A, format versions.
- The checks of §2.3, the fixtures of §5, and a re-read of every existing
  `.refs` place line that lies inside an instantiation.

Estimate: 1,600 to 2,200 changed lines, against 5,576 added by the change
today. kiln_sema gets smaller.

## 7. Risks

- **Unplaced tail.** Attempts that leaked outward now show as missing. Each
  needs a place inside its entity (base specifiers, field types, signature
  completion at body instantiation, static member and variable template
  initializers, exception specifications). This is the bulk of the work; the
  verifier lists the cases.
- **Fixture churn.** Expected places inside instantiations move.
- **Cost.** In keys mode only: a frame walk per noted attempt and one map
  probe per completion requirement. Collector open stays two integer reads.
- **Caches not listed here** (type-trait results, constant-evaluation memo)
  can skip a completion on reuse; the order-swap twins catch what the matrix
  reaches.

## 8. Decisions

- **D1. Place identity for a dependent construct with no row in its
  specialization** (direct-init `T x(42)`, `T(43)`, mem-initializer, field,
  base): `SelectionPlace::SpecEntry { spec, entry }`, a pair, no new rows,
  dump `spec-entry:<role>@<pos> in=<spec>`. A per-specialization row was
  rejected because it changes the §18.9/§18.15 row sets; keeping the bare
  pattern entry was rejected because it cannot prove an unchanged selection.
- **D2. Unplaced keys.** The spec states that a key with `PLACE_INCOMPLETE`,
  or with no place, proves nothing, and a difference in it is a real change.
  The flag is carried in snapshots and images and printed in the dump.
- **D3. Attempts made for constant evaluation outside any frame** are exempt
  with a stated reason in the spec and carry the D2 flag.
- **D4. Deduction-guide building** (once per template) is exempt with a
  stated reason and carries the D2 flag.
- **D5. Packaging.** One change, built in the order (a) storage, sink,
  carriage, dump and verifier, then (b) producers and fixtures, so that
  review of (a) stays small. The verifier checks of §2.3 are part of (a) and
  must fail closed on every wrong-place case of §5.
