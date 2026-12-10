# WP-5055 design: what a type-trait key reads (binding)
Base: ext/wp-5033 @ 40cfa0976ab4. Evidence = code reading plus a prototype (6 gates, ~90 lines,
not part of this branch).
## 1. Root cause
M2 charges a T1/T2 trait through a statically chosen set: the operand classes and their subobject closure
(`probe_trait_operand` -> `operand_walk`, written_keys.rs 4676 / 4777). Overload resolution inside the trait reads class
definitions the operands do not determine, through paths with no reach site:
- conversion-function result class: `add_conversion_candidate`, overload/ics.rs:2064-2068, uses `complete_class` +
  `is_derived_from` (conv/bases.rs: pure `&Sema` helpers, no completion request, so no `link_completion`);
- the temporary's destructor: `maybe_bind_temporary`, class/temporary.rs:124-135, reads `ast.definition` + `defn_bits`;
- parameter classes of converting constructors and `operator=`, pointees of derived-to-base conversions, aggregate elements.
M4 cannot repair it: it walks the built expression, but the answer also depends on candidates that lost or failed (a
`false` answer has no expression), and a template candidate's signature classes exist only after deduction. Second
defect under it: a gate at such a class needs its closure, not its own bit (non-template `D` completes after `H<long>`,
so `D` is never in `extent_miss`). Measured at 40cfa097, 7 shapes are complete while the value flips with `W`'s noexcept:
`__is_convertible(Src, Meta)`, `__is_constructible(Meta, Src)`, `__is_nothrow_convertible(Src, Meta)`, a constructor
parameter class (`T2(P)`, `P(Src)`, `P` holds `H<long>`), `T4::operator=(P)`, `S3::operator D *()` to `Meta *`, and
paren-aggregate `Agg{Meta}` from `Src` (C++20).
## 2. Decision: B, a dynamic read set; M2's walk stays as the per-class summary
- A (extend the static set) rejected. Which classes are read is decided by the run of overload resolution (candidates
  found, deduction results, conversions tried, ADL). A static set must re-derive that run and has failed three times. The
  only closed static set, the signature closure of every member of every reachable class, reaches most of a standard
  library from any class with a converting constructor and gives back the 73080 -> 22794 gain.
- C1 (T2 always charges again): sound, loses the gain; the fallback if 3.5 cannot be made clean. C2 (the key carries
  the trait's answer as a digest): outside the contract (complete = determined by recorded rows).
- B: the evaluation reports each class it reads; at its end each is linked and summarized by the existing walk.
  Prototype: all 7 shapes read `unaccounted=1`; controls stay `rows=0 unaccounted=0` (`Meta -> Meta`, `Str(const char *)`,
  `Q(Box<H<long>> *)` with `Box<H<long>>` never instantiated, every shape with a clean `H`). One libstdc++-heavy TU:
  C++17 1762 keys / 124 unaccounted, C++20 2728 / 222, identical to 40cfa097; same time and memory (7.9 s, 90 MB, dev).
## 3. Mechanism
3.1 Data, `KeyScopes`: `class_reads: RefCell<Vec<DeclId>>`, `class_read_depth: Cell<u32>` (gates are `&self`: the
conv/bases.rs helpers only have `&Sema`). Transient, never carried in PCH or BMI.
3.2 Scope. In `eval_type_trait` (templ/builtins/traits.rs:213, the single funnel of `__trait` and the reflection traits),
around `eval_type_trait_inner`, when `trait_reads_extents(t)` and `holder_stamp(extent_holder())` is `Some`:
`begin_trait_reads() -> mark`; `note_type_read` of every operand; evaluate; `end_trait_reads(mark)`. It replaces the
`probe_trait_operand` loop of `build_type_trait` (delete both). Scopes nest by mark: an inner trait drains to its holder.
3.3 `end_trait_reads(mark)`: `split_off(mark)`, map to first declarations, sort, dedup. For each class with a definition:
(1) `link_completion(c, None)`: X3 on its own bit, and R3 links its PartialMatch keys into the holder, so the class is a
completion link of the key and D2 holds for classes no operand names; (2) `operand_walk(c, 0)`. Any miss gives one
`note_extent_miss(None, ExtentSummary)`. A class without definition is skipped (reading it needs an instantiation: G4).
New `operand_walk` rule: a definition that is not `COMPLETE` and has no own open extent is missed and not memoized.
The drain runs before `stamp_trait_holder`, under the holder of `begin` (debug_assert).
3.4 Gates: `note_class_read(d)` / `note_type_read(q)`, one `Cell` load when no scope is open. `note_type_read` peels cv,
references, pointers, arrays, member pointers and function types; never enters template arguments; skips dependent types.
 Type-flow net (what the conversion rules can consult):
 - G0 the operands. G1 `try_implicit_conversion` entry (overload/ics.rs:312): `a.ty` and `to`; `object_ics_found` and
   `conv_object_ics`: the object type.
 - G2 candidates: the function's semantic class, its lexical class (a friend) and its return type; at the entry of
   `add_candidate` (overload/best.rs:69, beside `probe_member_extent`) and of `add_conversion_candidate` (ics.rs:1967,
   before the template dispatch; add the missing `probe_member_extent(f)` there), and in a new `Sema::new_candidate`
   replacing the 9 `Candidate::new` call sites (`Candidate::new` becomes private to overload/mod.rs).
 - G3 ADL: every associated class of `adl_associated_set_with` (overload/adl.rs:143): their friend lists are read.
 Primitive net (what the code touches):
 - G4 `link_completion`, first statement after the keys-on test (every `require_complete*`, `instantiation_fails`).
 - G5 conv/bases.rs `complete_class` and `defined_class` (every base-relation query goes through one of the two).
 - G6 `Sema::class_def` (class/special/implicit.rs:131; `defn_bits` and the special-member code use it) and
   `select_special` entry (class/special/deletion.rs:92, before any cached return).
 - G7 `aggregate_elements` (ics.rs:1054) and init.rs:775 / 887: the aggregate class.
 Do NOT note the parameter types of every candidate: measured, that withholds 5 of 2728 keys (`is_constructible_v` over
 `vector<Rec>`) for constructors that fail on argument count. G1 notes exactly the parameters converted to.
3.5 Audit (required; debug builds, verify mode). A `#[cfg(debug_assertions)]` thread-local log in kiln_ast, armed by
`begin_trait_reads` when `set_verify_written_refs` is on; `Ast::definition` pushes record declarations while armed. At
scope end every audited class must be in the subobject closure of the read set, in `self.defining`, or under an extent
opened inside the scope; else report `drv_verify_written_refs` ("trait read outside its read set") and charge.
3.6 Two nets: a read must evade both the rule-level argument (types enter a conversion only from operands, candidates
and deduction) and the definition funnels. The repro is caught three times (G2, G5, G6); the audit tests closure.
## 4. Caching, order, PCH, cost
- No trait answer is cached: `eval_type_trait` runs at every node build (`record_trait_answer`, layout.rs:371, is only
  the `-fkiln-decl-extents` digest). The read set is recomputed by each evaluation; nothing is stored with an answer.
- Reuse = first use needs every gate in front of its cache: G6 before `select_special`'s cache; an inheriting-constructor
  cache hit and a reused function specialization still pass G2; satisfaction is D1.
- The drain is a function of the AST, `extent_miss` and the read set, so a PCH or BMI consumer (empty log, empty memo)
  agrees. M2's memo and its `insert_extent_miss` invalidation are unchanged. Cost: a push per gate inside a scope.
## 5. Test matrix (tests/conformance/written_refs/extent-trait-reads.cpp + .refs; valid on clang 19 and 22)
Charge, each with a value-flip twin as a Rust test (crates/kiln_parse/tests/written_refs.rs): the conversion-result repro both ways
(`sizeof(int)` / `sizeof(long)`: `unaccounted=1` in both); the 6 other shapes of §1; `__is_invocable` on a function
pointer whose parameter and return classes are missed; an ADL `operator==` friend found only through a template
argument's class; a conversion function template deducing the result class; a `false` answer from an ambiguity between
two conversion functions whose result classes are missed.
Stay complete: every shape with a clean `H`; `Meta -> Meta`; `Str(const char *)`; the `Q(Box<H<long>> *)` control; a
read class whose only dependent evaluation is keyed (complete, the dump shows the completion link); extent-traits.refs
and extent-traits-walk.refs unchanged (T1 answers and accounts must not move).
Reuse vs first use: `template <class T> struct DD : Meta { H<T> h; }` as conversion result, with and without an earlier
`sizeof(DD<long>)`: same value, account and key set (needs §7's fix; with it the prototype gives `unaccounted=1`, no
`var-init` key and clang's value in both orders). Carry: classes and `extent_miss` in a PCH prefix and in a module
interface, trait in the consumer: same account as one file (kiln_driver/tests/written_refs_carry.rs).
Sweeps: `KILN_VERIFY_WRITTEN_REFS` shadow repeat and the 3.5 audit (dev build) clean on the suite and the libstdc++ /
libc++ census inputs; census moves only by explained keys; LLVM lib/Support unaccounted keys stay within ~1% of WP-5033's.
## 6. Spec changes (spec/ast.md §18.14.11, "Builtin type traits")
Replace "The evaluation charges when an operand class, or transitively a subobject class of it ..." by: the evaluation
records the classes it reads (operands; both types of every implicit conversion it computes; the class and return type
of every function it considers; every class whose completion it requests, whose bases it queries or whose special
members or definition bits it reads; ADL's associated classes); at its end each read class is linked as a completion of
the holder and charges when its subobject walk misses. Keep the walk, memo, cap and lazy-member text. Add: no trait
answer is cached. Amend docs/design/wp-5033-trait-extents.md M2 (design text only, no process or probe references).
## 7. Found on the way (outside WP-5055, both bear on it)
- Wrong answer on main, order dependent: ics.rs:2067 (and 1961) test a conversion result class with pure
  `complete_class` and never instantiate it. `struct Src { operator DD<long>() const; }`, `DD<long> : Meta` not yet
  instantiated: kiln answers `__is_convertible(Src, Meta)` false, clang 19 and g++ 14 true; after an earlier
  `sizeof(DD<long>)` kiln answers true. Fix as `ref_related` does (ics.rs:440: `require_complete_silent` first); 2 lines
  plus tests, verified in the prototype. WP-5056, landing before WP-5055.
- The pending `<optional>` one-sided key: plausibly this family, not proven. VarInit, ConstexprBody and
  dependent-argument Alias keys are withheld when charged (written_keys.rs 9445-9485), so since WP-5033 the presence of a
  trait-bearing key follows its account. Shown at 40cfa097: the `DD<long>` case commits `var-init:conv_v<Src, Meta>`
  when the trait is the first reader and withholds it after an earlier instantiation; an edit that moves a first
  instantiation makes the key one-sided. The fix above plus B gives one answer in both orders. To confirm on the real
  key: its kind must be one of the three, with a T1/T2 trait under it; otherwise it is unrelated.
- Landing: do not land #1603 without WP-5055 on top (stack them); alone it puts the 7 shapes on main.
## 8. Risks
1. Gate list incomplete: two nets plus the audit. The audit does not run in release-profile lanes, so the dev-build
   sweep of §5 is an acceptance step, and a later change to overload resolution needs the same sweep.
2. `link_completion` at the drain links from the scope's end, not from inside the SFINAE frame: check homes with the
   shadow repeat; if a link lands in a wrong home, keep X3 + walk and charge a read specialization that has keys.
3. Precision beyond one libstdc++ TU is unmeasured (G5/G6 note every class a base walk or special-member computation
   touches). If a census rises, report the gate and classes; no gate is dropped without a soundness note.
4. Same shape outside traits: `concrete_init_is_proved` (WP-5026 r2) is a static proof over overload resolution. Probe it.
## 9. Size
Code ~350 lines (written_keys.rs ~170, gates ~40 over 9 files, `new_candidate` ~30, kiln_ast audit hook ~30). Tests ~500
lines (one conformance file + refs, ~10 Rust tests, carry). Spec ~20. One implementer, 1 to 2 days with the sweeps.
