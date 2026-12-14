# WP-5265 Instantiation verdict for a written operator site

This is the approved v1 design. The implementation base is `728fcc4db`,
with WP-5165 landed. This query answers for a single finished translation
unit and its configuration. A caller needs the corresponding answer for
each unit and configuration that its edit relies on.

## Frame attribution

At `Sema::push_inst_frame`, record both declaration IDs when recording is
active outside a quiet window. These IDs are absence blockers. The frame
kind's depth and reporting rules do not imply that the operation produced
a concrete instance. Use this table even for the non-counting frame kinds.
An origin that cannot be attributed to a written declaration or its
enclosing chain prevents the seal. For a synthetic TU-rooted frame, use its
enclosing live attributed frame if one exists. An otherwise unattributed
frame prevents the seal, except for the explicitly marked local conversion
and overload trials. Any template work started by a trial enters its own
frame and follows the ordinary attribution rules.

| `FrameKind` | Meaning of `entity` | Meaning of `template` and attribution |
| --- | --- | --- |
| `ClassInstantiation` | Concrete class specialization | Primary template. Use the specialization's selected `SpecInfo.from` when present. |
| `MemberClass` | Class copied into a specialization, including a local class | Original member or local class. Lift its source context to the owner. |
| `MemberFunction` | Function being defined | Written member, friend or local-class function definition. Prefer its source origin. |
| `ExceptionSpec` | Function receiving the exception specification | Pattern function, or the same operator for a lambda replay. Include enclosing owners. |
| `Annotation` | Function receiving an annotation or another independently transformed part | Source function. Retain the declaring context. |
| `FunctionSpec` | Function template specialization | Describing function template. |
| `StaticDataMember` | Instantiated static variable | Pattern variable or its out-of-line definition. Include its class. |
| `AliasTemplate` | Source alias pattern | Alias template. Its own scope is unsupported but its work can trigger supported frames. |
| `Enum` | Instantiated member enumeration | Pattern enumeration definition. Include its class. |
| `Nsdmi` | Field with an instantiated initializer | Source field. Include its class. |
| `DefaultTemplateArg` | Template parameter whose default is read | Template taking the default. Include the writing parameter's owner. |
| `DefaultFunctionArg` | Function whose parameter needs its default | Source function declaring the default. |
| `DefaultArgChecking` | Parameter with a default or prior argument under checking | Template. Record the touch even for a check with no result. |
| `PartialSpecDeduction` | Partial under consideration | Primary. This attempt alone does not select a partial. |
| `VarTemplateInstantiation` | Variable specialization being declared | Variable template. Use a selected partial when known. |
| `VarTemplateInit` | Variable specialization whose initializer is read | Variable template. Use a selected partial when known. |
| `DeducedArgSubstitution` | Function template being deduced, or frame subject of a SFINAE replay | Usually the same template. Lift an expression/parameter scope through the enclosing chain. |
| `ExplicitArgSubstitution` | Function template receiving explicit arguments | Usually the same template. A failed substitution still blocks absence. |
| `ConstraintsCheck` | Template/function whose constraints are checked | Same declaration. Include any source member provenance. |
| `ConceptCheck` | Concept checked | Same concept. Touch covers the concept and source chain, while nested instantiation frames cover triggered work. |
| `ConstraintSubstitution` | Current source constraint owner, requires scope, or TU sentinel | Same/associated owner in the SFINAE frame. Borrow an enclosing live owner for a synthetic scope. The dedicated `in_constraint_trial` entry point exempts the TU sentinel for a local probe with no enclosing owner. |
| `RequirementInstantiation` | Requires-expression body or requirement's owner | Same scope. Lift its context or use the active frame, with a gap on failure. |
| `BindingInit` | Structured binding declaration | Same binding. Its written scope supplies attribution and triggered instantiations have their own frames. |
| `PriorArgSubstitution` | Non-type parameter | Template that declares the parameter. |
| `BuildingDeductionGuides` | Class template or alias building guides | Same template. Triggered instantiations have their own frames. |
| `PartialOrderingTtp` | Template template parameter | Candidate template argument. Follow both source contexts. |
| `LambdaSubstitution` | Rebuilt call operator | Same rebuilt operator. For supported written owners, its enclosing chain blocks absence for the original nested pattern even when no origin edge survives. |
| `MetaSubstitution` | Template being reflected/substituted | Same template. This mode prevents the v1 seal. |

The entry point is [`templ/stack.rs`](../../crates/kiln_sema/src/templ/stack.rs).
Frame arguments come from the ordinary class, function, member, variable and
argument paths, including [`templ/subst/lambda.rs`](../../crates/kiln_sema/src/templ/subst/lambda.rs)
and [`templ/concepts/requires.rs`](../../crates/kiln_sema/src/templ/concepts/requires.rs).
A rejected push prevents the seal, including a stop, depth limit or stack
guard. Inside a quiet window the existing suspension checks cover reusable
unrecorded work. An unattributable or stopped run remains open.

## Public query

Use the existing [selection-coverage index](../../spec/ast.md#1819-selection-coverage-of-pattern-sites-wp-5165).
It already collects the final AST's concrete witnesses in `EvidenceIndex`.

```rust
impl WrittenRefs {
    pub fn instantiation_verdict(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        site: WrittenRefId,
    ) -> InstantiationVerdict;
}

pub struct InstantiationVerdict {
    pub pattern: Option<DeclId>,
    pub status: InstantiationStatus,
}

pub enum InstantiationStatus {
    NeverInstantiated,
    Instantiated { resolved: bool, discarded: bool },
    Unknown(InstantiationUnknown),
}

pub enum InstantiationUnknown {
    UnsupportedOwner,
    RecordingOff,
    OpenUnit,
    Artifact,
    ExternDeclaration,
    IncompleteEvidence,
    SubstitutionSeen,
}
```

The reason distinguishes an unsupported owner or site, open/failed unit,
incomplete artifact observer, extern declaration, unattributable evidence,
or `SubstitutionSeen`. Return an owner even when the evidence is incomplete
if its canonical identity can be established.

The v1 allow-list covers function templates, function members (including
constructors, destructors and conversion functions) of a class template or
partial, member function templates, and generic-lambda call-operator
templates. Use the entry's written `enclosing`, lift parameters to their
writer and prefer a proved innermost part when appropriate. Use the first
declaration of a function template or of the member pattern. An out-of-line
definition and its in-class declaration share an ID. Keep its containing
pattern chain for the absence check. A partial keeps its identity and the
primary provides a family fallback for unselected touches. Nested generic
lambdas with supported written owners keep their original call-operator ID.
A non-generic lambda's work can block the containing pattern through its
enclosing chain. Use `Ast::closure_owner` as the enclosing edge for source
closures so a concept check can account for work inside its nested lambda.
Closure patterns in variable-template initializers, alias-template type-ids, and
default template arguments are unsupported, along with patterns nested
inside them. Their rebuilds have no required attribution to the original
call operator. The independent verifier uses the same owner check.

A positive verdict requires an AST witness for the exact pattern or a
selection row of the site or its proved twins. A touch alone gives
`Unknown(SubstitutionSeen)`. Filter extern-only concrete links out of the
positive witnesses. A signature formed solely to match an extern directive
is part of that obligation. A keyed row alone does not distinguish how
a specialization subject to an extern was reached. Instantiated members
with a proved body or independent local specialization/selection can
still be positive.

The `resolved` bit means the selection group has a row, regardless of which
other instances were observed. The `discarded` bit means an instantiated
definition registered a positive discard from
[`Substituter::if_stmt`](../../crates/kiln_sema/src/templ/subst/stmts.rs)
containing that operator's written site. Attribute the interval to the
actual source owner and definition. Only use a span with exact, non-macro
source coordinates. The bits may both be true. Neither a false bit nor zero
rows proves what happened to a site. This version keeps no argument
provenance, per-visit counters, or occurrence log.

## Closed-world evidence

`NeverInstantiated` requires the single finished-unit seal and no touch or
final AST witness for the supported owner, its containing patterns, or its
primary/partial family. An explicit pattern selected by `SpecInfo.from`
narrows attribution to that pattern; before selection, keep the family
fallback. Compare both IDs from a touch after canonicalizing their origin and
context. Expand ambiguity toward a broader blocker, never toward a broader
negative verdict. Treat an unclassifiable `EvidenceIndex` witness as a gap.
The function pattern remains queryable even if a separate function template
in the TU instantiated.

An extern template declaration is a sticky absence barrier from the parsed
directive's resolved subject. Keep it even if a later action changes
`SpecInfo.kind`. Apply it to the corresponding owner, enclosing chain and
family, including members of an externally instantiated class. In a sealed
ordinary textual TU, an independent local positive witness can override this
absence barrier. An extern declaration without such a witness gives
`Unknown(ExternDeclaration)`.

The recorder is part of transient `WrittenRefs` state and enabled with
written-reference keys from the first token. The seal is unavailable when
keys started late, a source was unrecorded, the TU has errors, a push was
rejected, a quiet window left reusable work without facts, any relevant work
is pending, a template frame is unattributable, or the unit uses reflection.
The reflect and splice parsers record actual syntax and the reflection
intrinsic dispatcher records execution. `MetaSubstitution` also prevents
the seal. The language mode itself does not affect eligibility.
A carried prefix, native PCH restore, BMI or header-unit load, module unit
(including exports), or continuation that reuses an incomplete record also
remains open. Recognize those modes by positive frontend provenance.
Ordinary textual includes are eligible. A true fresh textual fallback can
earn a fresh seal. The journal and seal are never serialized. A restored or
loaded observer starts with a carry gap even if old selection coverage was
complete.

## Producer hooks and finalization

Record absence touches only at successful non-quiet frame pushes and the
following four cache fills. Keep rejection, mode and carry facts in the same
TU state.

1. Function specialization signature creation in
   [`templ/funcs.rs`](../../crates/kiln_sema/src/templ/funcs.rs), at the
   first `note_quiet_specialization` call.
2. Deferred explicit-specifier completion in the same file, at its
   `note_quiet_specialization` call.
3. Atomic satisfaction result insertion in
   [`templ/concepts/sat.rs`](../../crates/kiln_sema/src/templ/concepts/sat.rs),
   with the current constraint owner.
4. Satisfaction result insertion in
   [`templ/concepts/sat_cache.rs`](../../crates/kiln_sema/src/templ/concepts/sat_cache.rs),
   using the memo owner and hint declaration.

Reuse the instantiated definition's positive `if constexpr` discard
intervals when computing the discard bit. Record the resolved subject of a
parsed extern directive before later specialization updates can hide it.
There are no additional per-producer touches. Do not infer an instance from
a frame lifetime, completion status or a memo count.

[`Parser::end_translation_unit`](../../crates/kiln_parse/src/decl.rs) flushes
module work and drains pending definitions and used vtables to a fixed point.
Those tasks can discover additional definitions, including implicit virtual
members and work triggered by default arguments, `noexcept`, constraints,
deduction or constant evaluation. The seal is set once in
[`finish_tu`](../../crates/kiln_parse/src/lib.rs), alongside discard
finalization, after the end-of-unit checks and before written-reference
verification. Include the status of the drain. An emptied queue after a
stopped instantiation does not close the world.

## Verification

With written-reference keys enabled, the end-of-TU
`KILN_VERIFY_WRITTEN_REFS=1` pass checks the independent witnesses from
`EvidenceIndex`, selection rows and positive discards. A witness with no
corresponding attributed touch in a supported observer diagnoses
`drv_verify_written_refs`. Check the same enclosing/family fallback as the
query. Verify this with a test that deletes the touch. Do not manufacture
instantiations in the verifier's AST walk.

Pin both compatibility modes in the query tests.

- Unused `f` gives `NeverInstantiated`, explicit `f<int>` gives
  `Instantiated { resolved: false, discarded: true }`, explicit `f<Big>`
  resolves the operator, and the combined fixture sets both bits.
- Cover in-class and out-of-line member identity, a member template in a
  partial, an unused and called generic lambda, an unused and activated
  nested pattern, and a class completion that does not instantiate the
  queried member body. Include a vtable-only out-of-line virtual member,
  use before pattern definition drained at TU end, and a constant-eval-only
  instance.
- Pin an unused function template alongside other instantiated templates, a
  failed SFINAE substitution with no positive witness, and extern function,
  class, variable and member directives where they can affect the supported
  pattern.
- Use actual PCH restore and module/BMI load for positive carry-gap tests.
  Cover an exported template, disabled recording, an error or stopped
  instantiation, and an ordinary textual include as a control.

On the existing compiler at `728fcc4db`, the operator in the unused fixture
and in the explicit `f<int>` definition both reported selection coverage
`Complete` with zero rows. The instantiation report had zero functions for
the unused fixture and one for `f<int>`. The `f<Big>` definition gave one
row. Both compatibility modes agreed. Separate probes recorded one operator
row in a vtable-instantiated member, a lazy default argument, `noexcept`,
a failed requirement and a generic lambda rebuilt without any invocation.
The query uses the sealed instantiation evidence in addition to these rows.
