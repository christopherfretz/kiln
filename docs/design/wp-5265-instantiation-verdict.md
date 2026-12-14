# WP-5265 Instantiation verdict for a written operator site

Status is proposed for review. The implementation base for this assessment is
`728fcc4db3f3f5c313c03013135d258455847cf6`, with WP-5165 landed.

## Contract

Expose a read-only query in the `WrittenRefs` selection-coverage API family.
It accepts a written operator `WrittenRefId` and a unit-scoped index. It returns
the innermost canonical source pattern, when that identity can be proved, and
one of three verdicts.

| Verdict | Evidence |
| --- | --- |
| `NeverInstantiated` | The unit's instantiation record is closed for the pattern. No specialization, member instance or relevant substitution of any part of the pattern occurred. |
| `Instantiated` | At least one local instance or actual substitution of the pattern is proved. Carry separate evidence about what happened to this site. |
| `Unknown` | The pattern cannot be identified or there is insufficient coverage to prove a verdict in this observation mode. Carry the reason and preserve the owner when known. |

Only `NeverInstantiated` discharges the uninstantiated-pattern gate for a
refactoring client. The answer covers one finished translation unit and its
configuration. The client must obtain independent evidence for every unit and
configuration it relies on. The query adds no specialization, lookup, or
diagnostic and does not evaluate the site.

Use `RefRole::Operator` with an exact written site. A dependent operator row
and an operator already bound in the definition can both have a template
owner. A written call to an operator-function-id keeps its existing call role.
An absent, invalid, recovery-only or unclassifiable site answers `Unknown`.
A written operator outside an instantiable pattern also answers `Unknown`,
with no pattern. This lets the existing non-template checks handle that site.

The query reports a verdict separately from the original owner. The index is
bound to the finished AST, like `SelectionCoverageIndex`. The API needs
reasons for unavailable recording, absent or ambiguous identity, an open or
failed unit, an incomplete artifact observer, an extern or export obligation,
and incomplete producer coverage. Report artifact or unfinished-unit gaps
before interpreting local witnesses. In a finished supported observer, a
positive local witness can establish `Instantiated` even when another path
leaves an absence gap. A selection-coverage gap limits interpretation of site
evidence when it does not affect pattern identity or the instantiation record.

### Site evidence on an instantiated pattern

Report which proved instances resolved the operator, which positively
discarded its site, and which only used other parts or left the site's outcome
unclassified. Counts or bits are enough for the first public API. Keep
occurrence identity internally so one specialization can both discard and
resolve copies of a site, for example after pack expansion. A resolved
built-in operator counts as a resolution.

A positive discard is a separate outcome. Report whether all instances that
reached the site-bearing part discarded the site only when that outcome is
established for each such instance. With an unresolved instance, an unopened
body, an unpaired redeclaration, or incomplete site evidence, report the
observations that exist and leave the rest unclassified. The pattern is
still `Instantiated`. A normal short circuit or a body that was never
demanded can leave a site unvisited without a C++ discarded statement.

In the requested fixture, `f<int>` produces a function definition and
positively discards the `if constexpr` branch holding `x == x`.
`f<Big>` reaches that operator, and the case containing both definitions
reports both outcomes. The unused fixture reaches `NeverInstantiated`
through the closed record. An `extern template` declaration alone gives
`Unknown` even when no body or selection appears.

[Selection coverage](../../spec/ast.md#1819-selection-coverage-of-pattern-sites-wp-5165)
answers a different question. Its `Complete` with zero rows means that no
resolution was observed for any completed substitution of the site group.
It admits both the unused fixture and `f<int>`. Its evidence classes,
paired parts and rows can help interpret a visit once one is known. Neither
an empty group nor a coverage gap establishes the instantiation verdict.

## Canonical pattern

Resolve ownership starting from the entry's original `WrittenRef.enclosing`
and its innermost `PatternPart` when available. Lift a parameter or a
synthetic requires-expression scope to the declaration that owns its written
part. Skip lexical wrappers, and use the written body or declaration to
recover enclosing context when a friend, out-of-line definition, or member
has a distinct semantic context. Walk outward only until an instantiable
entity is found. Carry the outer pattern chain internally for argument-level
provenance and barriers. Preserve the written declaration and part alongside
the canonical ID for matching site evidence across redeclarations.

- A function, class or variable template's primary has the first declaration
  of the corresponding template as its ID. A partial specialization has its
  own canonical pattern ID. Identity comes from the selected pattern
  (`SpecInfo.from` where available), not from the primary link alone.
  A standalone, user-written explicit specialization does not instantiate
  the primary or a partial's body. Treat its operator under its own written
  context. A class-scope explicit specialization copied as a member can
  still instantiate enclosing levels. Follow
  `Ast::class_scope_specialization_pattern` and classify that written
  pattern separately.
- A non-template member of a class template can be the innermost pattern.
  Use its first written member declaration, with the containing primary or
  partial as a parent. This includes member functions, static data members,
  fields with default member initializers, member classes, and friend
  functions defined in the class when their body can be instantiated.
  Use the declaring field for a default member initializer, since its
  execution is lazy and can be triggered by several constructors.
- A member template keeps its own template ID even under an outer class
  template. An out-of-line member definition, its in-class declaration and
  generated copies attributable to those declarations share the same
  innermost source ID. A failed redeclaration match leaves the affected
  identity or coverage unknown.
- For a generic lambda's body, parameter or trailing part use the canonical
  written call-operator template. Its capture initializers use the pattern
  that owns evaluation of the lambda expression. A non-generic lambda inside
  a template uses the enclosing instantiable pattern. The body of a
  generic lambda nested in another template remains owned by the inner
  call-operator template after the enclosing template is instantiated.
  Record the link from a rebuilt call operator and its template to the
  original, plus which enclosing argument levels were applied. A rebuilt
  declaration alone is only a copy. If the rebuild actually substitutes
  the inner pattern's parts under concrete outer arguments, record that
  work and its residual dependence. It blocks a claim that the inner
  pattern was untouched even without an invocation. A discarded enclosing
  branch that never visits the lambda does not instantiate the inner
  pattern.
- In a templated concept, alias, explicit deduction guide, or another
  instantiable declaration with a written operator, follow the same
  innermost-owner rule. A guide synthesized from a constructor is a route
  back to the source pattern of the part it uses. Keep unsupported or
  ambiguous kinds `Unknown` until their routes have coverage.

The current building blocks are `site_owner`, `lift_parm`, `entity_of` and
`pattern_part_of` in
[`written_refs_selcov.rs`](../../crates/kiln_ast/src/written_refs_selcov.rs),
and `Ast::described_template`, `Ast::first`, `Ast::instantiated_from` and
`Ast::class_scope_specialization_pattern` in
[`templates.rs`](../../crates/kiln_ast/src/templates.rs) and
[`ast.rs`](../../crates/kiln_ast/src/ast.rs).
`SpecInfo.from`, `MemberSpecInfo.instantiated_from`, template member maps
and the sparse instantiation links help trace generated declarations.
Normalize only after following the provenance of the particular redeclaration.
The sparse map can distinguish an out-of-line member definition from the
declaration that shares its specialization link. A generated generic lambda
can have a new template ID with its own specializations.
[`Substituter::lambda_expr`](../../crates/kiln_sema/src/templ/subst/lambda.rs)
has both the source and rebuilt call operators before it enters
`FrameKind::LambdaSubstitution`. That boundary can record the missing edge.
A context or origin chain that cannot be followed unambiguously is a gap.
Do not join owners using only a name, a source line, argument spelling or
a coincident macro location.

## Closed-world evidence

Add an opt-in, transient TU record. Ordinary builds with recording disabled
allocate no table and the query reports `Unknown(RecordingOff)`. Enable
recording with written-reference keys and in the verifier's corresponding
mode. Keep unresolved provenance and barriers monotonic. An attempt
discarded by a private parser or verifier replay can be removed only with
proof that no semantic result, cache entry, or further instantiation escaped
the trial. A result from an ordinary concrete substitution remains evidence
even if overload resolution falls back or Sema later drops the temporary
declaration. A still-dependent pattern comparison, a mere name such as
`P<int>*` that does not instantiate `P<int>`, and a purely synthetic replay
on private state are not positive instances.

Record these facts independently of selection:

- Pattern IDs and the origin links of generated copies. Use canonical
  argument levels, an instantiated declaration, or a local attempt ID to
  associate a fact with its instance. Record the actual writing declaration
  and part when work starts. Track whether it was a concrete attempt, a
  partial replay under concrete enclosing arguments, or a proven
  definition-time comparison. A started attempt that cannot be classified
  prevents absence. Closing or retrying it cannot erase semantically
  performed work. Account for failures and cancellation as well as success.
- A declaration, definition, or lazy part actually instantiated. A class
  specialization and each member it instantiates get separate attribution.
  Class completion alone does not prove a member body ran. If it
  instantiated that member's declaration, the member verdict can be
  `Instantiated` with only declaration work observed. If it only copied a
  still-dependent inner pattern, keep that provenance and record any
  subsequent semantic substitution separately.
- Each site visit needed to distinguish resolutions, explicit discards and
  other parts. Record a discard when
  [`Substituter::if_stmt`](../../crates/kiln_sema/src/templ/subst/stmts.rs)
  already knows the concrete branch it replaces with an empty compound.
  Associate the original statement subtree with the attempt. Its existing
  discarded spans support space-efficient storage when they can be matched
  exactly to original site IDs. Fall back to unknown site evidence if a
  macro, copied or expanded statement prevents exact attribution. Match
  branch evidence to the same source owner and attempt. A discard in an
  outer body cannot be attributed to a different inner pattern. The
  discarded-trial substitution-key marks (§18.14.14) classify evaluation
  roots and cannot describe this event.
- Gaps for unsupported or unmapped work, unresolved obligations and
  external instantiation declarations. Scope a gap to a pattern or family
  only when attribution and reachability are proved. A potentially
  executing suspended task can trigger instantiations elsewhere, so
  unresolved task reach uses a TU-wide gap. Leave a template's ordinary,
  unused lazy definition out of the pending-task set. A concrete
  specialization with a part still deferred cannot use that part's silence
  as evidence of absence.

A negative verdict requires a positive seal set by the finished frontend
after all semantic work. Apply these conditions together:

1. The queried site and its pattern were recorded from trusted source, with
   exact ownership and no redeclaration, origin or recording gap that can
   affect the pattern.
2. This is a clean, completed textual C++ TU with recording from the start.
   Textual `#include` and textual forced includes are part of this world.
   Prefix producers, imported artifacts, intentionally partial entry
   points, reflection or token-rewrite modes before coverage is established,
   and modes that replay cached semantic work without the record cannot
   produce the seal.
3. No fatal abort, recovery, truncation, instantiation-depth stop, quiet
   window with unaccounted semantic work, deferred obligations, or late TU
   work that can affect the answer. Merely reaching source EOF or finding
   `pending` empty is insufficient. The stop path in
   `drain_pending_instantiations` can clear queues. An unrequested lazy
   default or exception specification on a source pattern is just a
   potential use. Outstanding concrete work is a gap when no positive
   instance already proves the pattern was used.
4. The pattern and enclosing chain have no relevant external instantiation
   declaration or export gap. Attribute `extern template` across all
   candidate declarations and their member effects, even if an AST link
   later changes kind. A class extern declaration can suppress member
   definitions. Signature work solely to match the directive is part of
   its obligation. An independent local instantiation can prove the
   positive verdict in an otherwise supported TU. Absence under an extern
   declaration remains unknown. A selected class partial must not inherit
   an absence claim from a sibling partial.
5. All supported producer paths below are covered, and the sealed record
   has no work for the canonical pattern. Include transformed copies and
   every specialization, including instances whose site had no resolution.

### Artifact policy

Treat a native PCH restore or an in-process prefix continuation as a carried
prefix in the first implementation. A prefix may instantiate a pattern
before the consumer starts, or contain a user that instantiates a pattern
during consumer finalization. A PCH-owned pattern, including its fresh
redeclarations, answers `Unknown`. In a consumer with a carried prefix,
also answer `Unknown` for fresh owners. Positive events in the suffix
cannot establish that its observation mode was complete. Check prefix
provenance at entry to
[`continue_preprocessed`](../../crates/kiln_parse/src/lib.rs).
`parse_prefix` stops after `end_prefix`, before the full-TU drain.

Give BMI producers and consumers, named-module and header-unit imports,
and module source replay the same conservative policy. An exported
template or member of an exported entity remains `Unknown`, including
in the producer. Include export and owner state across redeclarations and
outer patterns (`Ast::entity_is_exported` and `modules.owner` in
[`modules.rs`](../../crates/kiln_ast/src/modules.rs)).
`is_imported_named_unit_decl` alone misses header units and local callers
using imported code. Set the gap from the actual import/continuation path
rather than from filename syntax.
[`Sema::load_module_image`](../../crates/kiln_sema/src/bmi_image.rs) and
[image written-reference import](../../crates/kiln_sema/src/bmi_image/refs.rs)
can drop parts or leave keys unrecorded. A complete selection group
imported through them still does not carry the independent record.
A confirmed fallback that reparses the original inputs as ordinary textual
source from the start is eligible for a fresh seal if no artifact or
semantic prefix was consumed. Module or header-unit semantics remain
outside this initial contract when reached through source replay.

Keep the record outside PCH and BMI serialization, with restored state
starting unsealed and an explicit carry gap. This avoids changing artifact
formats for this design. Future artifact coverage needs a format with
producer capability, origin remapping, scope, and a coverage proof at the
consumer. Mere carriage of the existing AST links, a zero quiet-window
counter, or the flags in `WrittenRefs::unrecorded()` cannot justify it.

## Producer and finalization audit

Use `Sema::push_inst_frame` and explicit phase completion as entry points
for framed work. Neither `FrameKind::is_instantiation` nor
`keeps_a_specialization` covers every relevant path. They drive depth,
reporting or quiet-window behavior. In particular there are signature cache
fills without a definition frame, and requirement, concept and lambda
frames with their own attribution. Audit the following paths before
allowing the seal for the relevant owners.

| Work | Current evidence to inspect and account for |
| --- | --- |
| Class and member declarations | [`templ/class.rs`](../../crates/kiln_sema/src/templ/class.rs) `instantiate_class`, `instantiate_class_as`, `instantiate_class_body`, `instantiate_member_class` and `instantiate_member_enum`; [`templ/member.rs`](../../crates/kiln_sema/src/templ/member.rs) member materialization and origin links. Record class, member and partial-pattern provenance. Declaration work, nested definitions, and subsequently invoked member bodies are separate. |
| Function signatures, bodies and explicit instantiations | [`templ/funcs.rs`](../../crates/kiln_sema/src/templ/funcs.rs) function-specialization creation, explicit directives, `finish_function_spec_explicit` and `instantiate_function_spec_definition`; `instantiate_function_definition` and `instantiate_out_of_line_defaulted` in `templ/class.rs`; class and member directives and `instantiate_members_of` in [`templ/spec.rs`](../../crates/kiln_sema/src/templ/spec.rs). Instrument committed signature work before cache insertion, including declaration-only uses and SFINAE work that actually read the written part. Keep terminal status of extern declarations even if the specialization kind later changes. |
| Variable templates and member initializers | [`templ/var.rs`](../../crates/kiln_sema/src/templ/var.rs) `instantiate_var_spec_decl`, `instantiate_var_spec_init`, `instantiate_late_var_spec`, and explicit variable/member directives. In `templ/class.rs` include `instantiate_static_member_def`, `instantiate_static_member_init`, `instantiate_missing_static_member_init` and `instantiate_nsdmi`. Completion of the class declaration gives no evidence that a particular initializer was needed. |
| Default, exception and constraint parts | [`templ/default_args.rs`](../../crates/kiln_sema/src/templ/default_args.rs) `instantiate_lazy_default` and its writing-parameter origin; delay from `subst/decls.rs` and class replay; [`class/special/excspec.rs`](../../crates/kiln_sema/src/class/special/excspec.rs) `resolve_exception_spec`; [`templ/concepts/sat.rs`](../../crates/kiln_sema/src/templ/concepts/sat.rs) satisfaction and atomic caches, and [`templ/concepts/requires.rs`](../../crates/kiln_sema/src/templ/concepts/requires.rs) actual requirement checks. Include default template arguments, written constraints on guides and members, late explicit-specifiers, and secondary instantiations caused by these uses. Record real uses in unevaluated or failed requirement checks even with no residual function body or specialization. |
| Deduction and nested patterns | [`templ/ctad.rs`](../../crates/kiln_sema/src/templ/ctad.rs) written and synthesized guide paths; `Substituter::lambda_expr` and `templ/member.rs` rebuilt pattern links. Building a guide or comparing still-dependent constraints need not instantiate its nominal owner, but any real work triggered by that comparison must retain its own owner and arguments. Rebuilding a closure can substitute an original body without invoking the new call operator. Audit local classes, friends and multiple enclosing argument levels in the same way. |
| Quiet frames and reuse | [`templ/stack.rs`](../../crates/kiln_sema/src/templ/stack.rs) `push_inst_frame`, `pop_inst_frame`, `note_quiet_specialization`; the signature and explicit-specifier cache fills in `templ/funcs.rs`; satisfaction and atomic result cache fills and hits. The verdict record must remain active across reporting suppression or mark a gap. Each reusable result needs either an already-recorded current-TU origin or a gap. Count replay of saved work only as a hit of that origin. Keep tooling-only copied closures and verifier replays isolated. |
| Implicit ODR-use and end of TU | [`templ/pending.rs`](../../crates/kiln_sema/src/templ/pending.rs) `queue_instantiation`, `queue_explicit_instantiation`, `end_of_tu_instantiations` and `drain_pending_instantiations`; [`class/virtual/used.rs`](../../crates/kiln_sema/src/class/virtual/used.rs) `define_used_vtables` and `mark_virtual_members_referenced`; `note_used_for_instantiation` and `queue_or_defer_instantiation` in `templ/class.rs`. Propagate proof through implicit defaulted special members and lazy uses, and wait for the fixed point including work enqueued by a vtable, a late definition or a reference. |

The phase boundary is [`Parser::end_translation_unit`](../../crates/kiln_parse/src/decl.rs).
It flushes the parser's module events, drains instantiations and used vtables,
runs `act_on_end_of_translation_unit`, records static-init facts and settles
late charges. Seal in
[`finish_tu`](../../crates/kiln_parse/src/lib.rs) after those phases and
before written-reference verification, where discard marks and unit errors
are already finalized. Use an explicit successful drain indication and
check remaining semantic state there, including work left by the final
checks. Distinguish the statement-discard evidence from the existing
substitution-key discard table. Any end-of-TU or later consumer path that
can still instantiate keeps the record unsealed until it is covered.

The first implementation can store an opt-in map of observed pattern facts
and gaps, plus compact branch records tied to attempts that need them.
Build the site-to-pattern index lazily from the finished AST, with no
per-operator state in ordinary compilation. The seal and the cost of the
producer hooks need measurement on a representative template-heavy corpus
before making wider coverage claims.

## Verifier and acceptance cases

Extend the `KILN_VERIFY_WRITTEN_REFS=1` end-of-TU verifier in
[`Sema::report_written_ref_faults`](../../crates/kiln_sema/src/written_refs.rs).
In the keyed mode, walk final declarations independently of the new attempt
record. Use `SpecInfo`, `MemberSpecInfo`, actual definitions,
`DeclArena::fn_def_insts`, instantiated-member/origin links, explicit instantiation
directives and the existing end-of-TU definition list. Traverse all
specializations, including concrete classes that have their declarations
materialized, nested generated patterns, and class-scope specializations.
For concrete written work, find the source pattern via the separate AST
origin edges. Report `drv_verify_written_refs` if a `NeverInstantiated`
claim conflicts with any such evidence, or with a selection row, observed
lazy-part activity, a retained extern declaration or an open TU obligation.
Use the same canonical ID representation while enumerating the witness
independently. If a witness cannot be classified, require an affected
coverage gap.

The final AST can miss work that left no node, such as a failed requirement,
a cache fill for a late part or a dropped substitution. The verifier also
needs independent probes where these events commit, plus fault-injection
tests that remove a primary event or leave a pending marker. They should
either make the verdict `Unknown` or refute a synthetic false negative.
Existing selection verification is useful corroboration and retains its
own contract. For discard tests verify against the actual branch decision,
and pin examined original statements in tests that also check mixed
resolution. The verifier never creates work in the observed AST to prove
what already happened.

Run the following in compatibility modes 19 and 22, with verifier on and
with the query API exercised. Pair each positive test with an unused or
otherwise negative control. Compile the C++ fixtures under native Clang 19
and 22. AST or IR facts can confirm presence of specific concrete bodies
and calls. Their absence alone is not the query's negative oracle.

- **Function fixture.** Unused `f` gives `NeverInstantiated`. Explicit
  `f<int>` gives `Instantiated` with a discard. Explicit `f<Big>` gives a
  resolved instance, and using both retains both outcomes.
  `extern template bool f<int>(int)` alone gives `Unknown`. A later
  explicit-instantiation definition proves its own local event.
- **Owner isolation.** Pin an unused member of an unused class template,
  declaration-only class instantiation, and a member body reached by
  ODR-use. Use a virtual member reached only through vtable work and an
  out-of-line definition available when the queue drains. Include a
  class-template partial, a static or variable template initializer and
  a default member initializer reached through an implicit constructor.
  Keep an unrelated unused template certifiable in a finished clean TU.
- **Nested identity.** Test an untouched generic lambda, a generic-lambda
  call, and a call to a rebuilt lambda after its outer template
  instantiates. Test a rebuilt lambda with no call whose body was
  substituted under outer arguments. Verify one canonical written lambda
  ID across outer specializations and two distinct IDs for separate lambdas
  on the same source line. Add a non-generic lambda, a member template
  with two argument levels, and an explicit-specialization control that
  does not instantiate its primary.
- **Parts without a body.** Pin a default function argument, default
  template argument, late `noexcept`, and requires/concept activity that
  visits an operator without demanding a function definition. Include
  a substitution failure followed by a viable overload, and an explicit
  or synthesized deduction-guide route that instantiates another
  pattern. A declaration with unrequested lazy parts must still be
  certifiable in its unused textual twin.
- **Incomplete worlds.** Test actual native PCH restore, in-process prefix
  continuation, and actual BMI or header-unit import with owner in the
  carried source. Include a fresh local pattern used through a carried
  helper at end of TU, local unused patterns in the consumer, and an
  unused exported template in the producer. Verify the carried path was
  taken, since an accidental textual fallback is a different test.
  Include an affected pending or stopped task, an unattributed cache
  witness, missing keys, and an ordinary textual include as a clean twin.
- **Verifier attacks.** Omit the event for a stored member/class/function
  instance, omit a late default/requirement event that leaves no body,
  attempt to seal after a discarded pending queue, and attempt to seal
  with an ambiguous lambda/member origin. Cover both a directly affected
  pattern and an unrelated pattern when the gap's reach is known.
  Also check that cached visits and nested drain scope resumes do not
  fabricate additional attempts.

The eventual implementation adds a section adjacent to §18.19 in
`spec/ast.md`, a changelog fragment, the query and mode contract, and Rust
tests for identity, seal, artifact handling and verifier faults. This
design review should settle which producer paths and artifact modes can
assert the initial seal before that implementation proceeds.

### Baseline probe

```cpp
struct Big { char b[2048]; bool operator==(const Big&) const; };
template<class T> bool f(T x) {
  if constexpr (sizeof(T) > 1024) return x == x;
  return true;
}
```

The compiler built at `728fcc4db` reported the following for this source
and the indicated additions with `KILN_VERIFY_WRITTEN_REFS=1`,
`-fkiln-written-ref-keys -fkiln-dump-selection-coverage` and
`-fkiln-instantiation-report=all` in both compatibility modes.

| TU | Coverage at the operator | Function instantiations in the report |
| --- | --- | --- |
| Unused | `complete`, 0 rows | 0 |
| Explicit `f<int>` definition | `complete`, 0 rows | 1 |
| Explicit `f<Big>` definition | `complete`, 1 row | 1 |
| Both definitions | `complete`, 1 row | 2 |
| `extern template` only | `complete`, 0 rows | 0 |

Native Clang 19 and 22 `-std=c++20 -S -emit-llvm` both emitted `f<int>`
without an operator call and `f<Big>` with the call. These observations
demonstrate why the existing selection and reporting interfaces alone
cannot answer the new query.

Separate probes in both compatibility modes recorded an operator row for a
member reached through its vtable, a default function argument, a `noexcept`
operand, and a failed requirement followed by a successful fallback. One
probe returned `[x](auto) { return x == x; }` from a function template and
constructed the closure without calling it. Kiln recorded a body row at the
operator during the outer function's instantiation. Native Clang 19 and 22
emitted the outer function without a call-operator definition. A search for
concrete generic-lambda call operators alone would miss that work.
