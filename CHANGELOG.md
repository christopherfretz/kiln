# Changelog

All notable changes to kiln are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and kiln adheres to [Semantic Versioning](https://semver.org/). What a
version number promises is in [docs/STABILITY.md](docs/STABILITY.md).

## [Unreleased]

### Changed (WP-5276)

- Index namespace reopening positions for exact lookups in
  `namespace_introductions`, so a row need not rescan later reopenings to
  establish which declaration was visible at its end.

### Added (WP-4742)

- Expose stable pattern-relative coordinates for `SubstKind::Deduction` keys
  through `WrittenRefs::subst_region(ast, id)` by adding `RegionPart` variants
  `ReturnType`, `ParamType`, `Noexcept`, and `Explicit` and recording function
  template declaration regions across return types (leading, declarator-wrapped,
  conversion-type-id, trailing), parameter types (indexed, excluding default
  function arguments), template-head parameters and default template arguments
  (including redeclared defaults), trailing `requires` clauses, conditional
  `explicit(...)` specifiers, and `noexcept(...)` specifications (including
  late-parsed member `noexcept`). Scope region presence checks by kind
  (`has_subst_region_for`) so existing `Alias`, `DefaultArg`, `PartialMatch`,
  and `Satisfaction` regions remain isolated (with `libcxx-cxx23` gaining one
  complete `Satisfaction` key on recursive `std::byteswap<unsigned long>`,
  `576 -> 577`, `no-account: 1 -> 0`, because function-template regions attach
  before parsing the body; abbreviated/mixed-head function templates omit
  `Constraint` spans to fail closed, and regions past `u16::MAX` spans or
  parameters are withheld cleanly without panicking); verify Deduction
  row and failure-entry region membership under `KILN_VERIFY_WRITTEN_REFS=1`;
  bump PCH `FORMAT_VERSION` to 270 and BMI `IMAGE_VERSION` to 178
  (`spec/ast.md` §18.14.11–12, `spec/pch.md`, `spec/modules.md`).

### Added (WP-4734)

- Add `Ast::call_lookup_deferred_to_instantiation(&self, expr: ExprId) -> bool`
  (and `ExprNode::is_instantiation_dependent(&self) -> bool`) to report
  whether an ordinary unqualified `CallExpr` defers lookup and
  argument-dependent lookup to template instantiation (`[temp.dep]/2`,
  `[temp.dep.candidate]`, `spec/ast.md` §20.1). Operator-syntax calls and
  member calls are explicitly out of scope and return `false`.

### Fixed (WP-4734)

- Stop setting `ExprDeps::INSTANTIATION` on references to non-dependent
  template-local variables, parameters, structured bindings, and contract
  result bindings (`AstBuilder::decl_deps`), using spare bit
  `ExprDeps::LOCAL` (bit 5, value 32) instead (`Substituter::needs_rebuild`,
  PCH snapshots, and BMI body serialization/validation preserve
  `ExprDeps::LOCAL` so specializations continue to remap locals and re-check
  expressions; `spec/ast.md` §5.1, `spec/modules.md` §11.11, `spec/pch.md`).
  Non-dependent unqualified calls inside member templates of non-template
  classes (such as `h(*this, radix, v)`) and non-dependent array `new`
  expressions with template-local bounds (`new char[n + 1]`) are no longer
  spuriously marked instantiation-dependent. Bumps BMI `IMAGE_VERSION`
  (176 -> 177) and PCH snapshot `FORMAT_VERSION` (268 -> 269).
- Align Itanium mangling of `sizeof`, `noexcept`, and `decltype` expressions
  over non-dependent function parameters in function template signatures
  with clang 19 and clang 22 (`A<sizeof(n)>` -> `ILm4E`,
  `decltype(t + sizeof(n))` -> `plfp0_Lm4E`, `A<noexcept(h(n))>` -> `ILm0E`;
  `spec/abi.md` §8.15, `tests/mangle/template_local_fold.cpp`).

### Changed (WP-4733)

- Serialize heavy `std.cppm` / `std.compat.cppm` tests in `cargo xtask test`
  via a two-phase exclusive scheduler (`runner::WorkQueue`) so all normal tests
  run at full `-j` parallelism first and heavy standard-module tests then run
  strictly one at a time with zero concurrent normal-test contention (holding
  no jobserver token while waiting), and add per-test slow-duration summary
  reporting (`--slow-threshold <secs>`, default `30` s; `spec/harness.md`).

### Added (WP-4730)

- Record route sets (`RouteState::Complete` empty or populated with all
  ordinary, ADL namespace, and ADL friend candidates found, or
  `RouteState::Incomplete` when candidate provenance is unavailable) on
  failed (`REF_UNRESOLVED`) unqualified/ADL call, unqualified implicit-`this`
  member call, overloaded operator, and literal-operator written-reference rows
  across entries, specializations, all substitution key kinds (alias,
  default-argument, partial-match, deduction, and satisfaction), and in-scope
  token-less selections (spec/ast.md §18.16.1).
- Extend presence invariant P (spec/ast.md §18.16.5) to recorded failure
  rows and in-scope token-less selections in both
  `written_refs_accounting` and `KILN_VERIFY_WRITTEN_REFS=1` /
  `cargo xtask written-refs census --verify`. No PCH or BMI format
  changes (`FORMAT_VERSION` 267, BMI capsule `3`, `IMAGE_VERSION` 175).

### Fixed (WP-4704)

- Keep `DeclNameView::Conversion` canonical while carrying
  instantiation-dependent conversion-function-id written target types in
  `ColdExprData::conv_written_type` through PCH snapshots (`FORMAT_VERSION`
  267) and module images (`COLD_CONV_WRITTEN`, `IMAGE_VERSION` 175), so
  substitution matches their written pattern nodes and SFINAE behavior
  across member accesses, qualified-ids, reflections, aliases, and
  requirements without breaking template redeclaration matching or
  definition-time lookup diagnostics.
- Register pattern nodes for dependent pseudo-destructor names, record
  failed dependent template-template argument lookups outside requirements,
  scope member partial argument substitution to the partial's written
  argument range, and record unattributed SFINAE failures on the active key
  scope and deduction attempt (and poisoned partial matches on the active
  deduction attempt) so callers fail closed instead of reporting
  `unaccounted=0` without evidence.

### Added (WP-4731)

- Certify unqualified C-language-linkage function and variable declarations
  (`[dcl.link]/4, /6-7`) to stay verbatim as written in exact-site declarator
  queries (`respell_namespace_declarator_admissible` under both
  `NsCounterfactual` and WP-4710 split sessions,
  `respell_namespace_declarator_in_place` for definitions, and keep-as-written
  `respell_admissible`), returning the typed positive certificate
  `UnchangedDeclarator::CLanguageLinkage(LanguageLinkageRecord)` (display label
  `"unchanged: C language linkage"`) on `MemberDeclaratorEdit::unchanged` with
  a verbatim `LanguageLinkageRecord` readable via
  `Ast::language_linkage_record` and `RequalSession::language_linkage_record`
  (spec/ast.md §4.3.1, §4.5). Certifies only when the declaration and every
  redeclaration in its chain individually carry C language linkage (refusing
  inner `extern "C++"` blocks, class members, `static`/internal-linkage/`const`
  variables, templates/specializations, and mixed-linkage chains), when no
  redeclaration of the function in the TU carries a default argument
  (`Ast::c_language_linkage_entity_has_default_arg`, `[dcl.fct.default]/4`,
  `[over.match.best.general]/4` — also refusing the C-linkage partial-move and
  split-redeclaration relaxations), when no using-declaration naming the entity
  sits in any edited holder or target scope (across counterfactual, split, and
  `in_place` paths), and when no conflicting or ambiguous same-name declaration
  is visible in any destination/holder/lexical/global scope
  (`NamespaceLookupAt::c_language_linkage_conflict_free`). Zero PCH/BMI schema
  changes.

### Added (WP-4741)

- Document the written-reference table consumer contract in `spec/ast.md`
  §18.8.1 (cross-referenced from §18.1), stating what error-free TUs
  guarantee for resolved identifier tokens (main-table `WrittenRef`,
  definition found set, per-specialization `SpecRef` / keyed `SubstRef`,
  and `spec_misses()` backstop), explicitly deferring to §18.9.1 / §18.9.4
  for documented instantiation-time no-row/no-miss exemptions, recording
  fresh identifier-accounting measurements over `tests/conformance` (4,190
  error-free files / 426,040 main-file identifiers, 327 non-name
  attribute-argument leftovers, 0 genuine entity leftovers; 5,550 skipped
  with errors and 8 non-UTF-8 files) and host libstdc++ `<bits/stdc++.h>`
  (387,763 header identifiers, 0 leftovers), and enumerating every current
  recording gap and accounting-harness limitation.

### Fixed (WP-4732)

- Limit cached/memoized `SubstKind::Deduction` replay row/delegation
  containment divergence checks (`finish_deduction_key`) to replays with
  the same `explicit_count` as the matched key, so a replay with a
  different explicit-argument count does not falsely mark an earlier key
  `diverged` when its explicit-argument substitution buffers distinct
  evidence before committing its own key. Broaden memo-key lookup
  (`find_memo_deduction_key`) to find committed keys across any
  explicit-argument count (including `1 -> 0`, `1 -> 2`, and parameter
  packs) while keeping strict divergence checks on same-`explicit_count`
  replays, and preserve cached `Post` constraint-failure replay
  delegation in `-fclang-compat=19` (spec/ast.md §18.14.12).

### Added (WP-4534)

- Add the in-place namespace rename layout to `kiln_ast` counterfactual
  views (`NsCounterfactual::rename_ns`, `NsPath`, `NsMerge`,
  `ns_rename_merges`, and `NsViewError::{InvalidRename, OverlappingRename,
  MacroNamespaceName}`). Supports absolute target paths, implied wrapper
  parents, recursive merging into existing namespaces, symmetric cross-kind
  namespace-vs-non-namespace conflict rejection, inline-namespace
  ordering checks, macro-origin namespace-name refusal, `NamespaceLookupAt`
  layout reuse (`lookup_in_namespace`, `resolve_ns_path`, `ns_closure`,
  `rename_merges`), and `RequalSession` respelling over renamed paths
  (spec/ast.md §4.3.1).

### Added (WP-4720)

- Record non-type template parameter type substitutions as
  `SubstKind::NttpType` (`nttp-type`) written-reference substitution keys
  with `(template, canonical prior args, parameter)` identity, single-type
  roots, parent/child delegations, dependent-value miss accounting, and
  WP-4670 SFINAE failure-key / divergence rules, retiring `unkeyed.nttp-type`
  marks where keys commit (spec/ast.md §18.14). Carried across PCH snapshots
  (`FORMAT_VERSION` 268) and C++20 module declaration images
  (`IMAGE_VERSION` 176).

### Fixed (WP-4738)

- Record the enclosing written namespace opening in both `DeclArena::lexical_ctx`
  and `DeclArena::written_ns` for every explicit instantiation declaration and
  definition (`[temp.explicit]`, `[namespace.def]`) — class templates, function
  templates, variable templates, member functions, static data members, and
  member classes (including repeated `extern template` and no-effect explicit
  instantiations following an explicit specialization) — as well as explicit and
  partial specializations (`[temp.expl.spec]`, including member class explicit
  specializations in reopened namespaces) across reopened namespaces, header +
  translation-unit boundaries, inline namespaces, and out-of-line qualified
  forms. Per-directive redeclaration `DeclId`s (`class_inst_redecl`,
  `function_inst_redecl`, `var_inst_redecl`) keep each earlier `extern template`
  declaration's opening unclobbered while giving each directive its own opening,
  extent, `written_refs` owner, and `members(opening)` entry (including function
  and member function `extern template` declarations); kiln-only non-class
  directive redeclarations carry `DeclMisc::expl_inst_directive` so `-fdump-ast`
  stays aligned with the clang oracle and variable/static-member definitions do
  not carry `VarStorage::Extern` or count as variable definitions. Visibility
  walks in `kiln_ast::visibility` continue to follow clang's `getDeclContext()`
  rule (`spec/codegen.md` §8). Carried through PCH snapshots and C++20 module
  BMI declaration images without schema version bumps (`PCH 266`, `IMAGE 174`
  unchanged; `spec/ast.md` §4.1/§4.3); module interfaces containing out-of-line
  explicit specializations of members of class templates (member functions,
  static data members, member classes — fixing a pre-existing native-image bug
  that silently dropped member explicit specializations so importers saw the
  unspecialized generic member), no-effect class or function explicit
  instantiations after an explicit specialization, or repeated function
  `extern template` declarations across reopened namespace openings fail closed
  out of the native image and replay from source so specialized definitions and
  per-opening metadata are preserved.

### Fixed (WP-4708)

- Certify in-place namespace-declarator and whole-opening renames inside braced
  `extern "C++" { }` blocks (`[dcl.link]/4`) across `respell_out_of_line_in_place`,
  `respell_namespace_declarator_in_place`, `respell_member_declarator_in_place`,
  `RequalSession::with_retained_openings`, and whole-opening `with_split_segments`,
  while keeping cut-under-linkage-block refusals (WP-4710) and `extern "C"` /
  `export` refusals intact (`spec/ast.md`).
- Certify in-place namespace-declarator edits for non-template functions also
  declared (or sibling overloads defined) as unqualified non-member `friend`s
  inside non-local classes and class templates carried by the selected openings
  (`[class.friend]`, `[namespace.memdef]/2-3`), while refusing hidden-friend-only
  definitions, qualified friends, friends in unmoved/split/out-of-line/local/
  `extern "C"` classes, and templates (`UnsupportedForm`).

### Added (WP-4729)

- Extend `-fclang-compat=<major>` program-name inference to target-prefixed
  versioned clang driver names (`<triple>-clang-NN`, `<triple>-clang++-NN`,
  `<triple>-clang-cpp-NN`, `<triple>-clang-c++-NN`, `<triple>-clang-g++-NN`,
  with optional `.exe`), clang's `clang-c++-NN` and `clang-g++-NN` driver
  suffixes, and the dependency scanner aliases `[<triple>-]clang-scan-deps-NN`
  (applying compat `NN` to entries with unversioned compilers when no
  explicit `-fclang-compat=` is present, without overriding versioned clang
  compilers or explicit `-fclang-compat=` flags; unsupported majors silently
  keep `22`; spec/driver.md, spec/modules.md §11.9).

### Changed (WP-4727)

- Derive `kiln_ast::written_refs::SPEC_UNKEYED_MASK` by folding
  `SpecUnkeyedKind::ALL` in a `const` loop, add exhaustive
  `SpecUnkeyedKind::index` and `SpecUnkeyedKind::bit` methods with a
  compile-time assertion checking that `ALL` matches `index` densely with
  distinct power-of-two bits, and verify that all `SpecRef::unkeyed`
  writers stay within `SPEC_UNKEYED_MASK` and round-trip losslessly across
  PCH snapshots and native BMI declaration images (no format change).

### Fixed (WP-4728)

- Read the process command line via `std::env::args_os()` in `kiln_driver`
  entry and crash-hook paths instead of panicking in `std::env::args()` on
  non-UTF-8 bytes. `argv[0]` is decoded lossily so non-UTF-8 symlink paths
  or basenames never abort the driver, while non-UTF-8 arguments after
  `argv[0]` emit a clean `<program>: error: command-line argument '...' is
  not valid UTF-8` diagnostic and exit 1 (spec/driver.md).

### Added (WP-4725)

- Infer `-fclang-compat=<major>` from versioned clang driver names
  (`clang-NN`, `clang++-NN`, `clang-cpp-NN`, stripping path and `.exe`)
  when no explicit `-fclang-compat=` flag is present on the command line
  (unversioned names, non-clang names, and unsupported majors keep `22`
  silently). Report `Clang compat: <major> (flag|program name|default)`
  under `-v`, and preserve the inferred `-fclang-compat=<major>` in `-MJ`
  compilation-database fragments and `-grecord-command-line`
  (spec/driver.md).

### Added (WP-4670)

- Record failed and rejected function template deductions as
  `SubstKind::Deduction` written-reference substitution keys
  (`DeductionExtra` step/explicit-count/index encoding, failure points,
  caller delegations, cached/memoized replay divergence checks, and
  per-TU attempt-key limits; spec/ast.md §18.14.12). Carried across PCH
  snapshots (`written-reference attempt evidence` policy `3`,
  `FORMAT_VERSION` unchanged at 266) and C++20 module declaration images
  (`IMAGE_VERSION` 173).
- Record failed alias template substitutions and failed class, variable,
  and alias default template argument substitutions as `Failed`
  written-reference substitution keys, with their failure points,
  `Skip` divergence checks, and caller delegations (spec/ast.md
  §18.14.12). Carried across PCH snapshots (`written-reference attempt
  evidence` policy `2`, `FORMAT_VERSION` unchanged at 265) and C++20
  module declaration images (`IMAGE_VERSION` 171).

### Fixed (WP-4670)

- Skip `DeclFlags::INVALID` specializations in BMI declaration image
  emission (`bmi_image::varspec::var_spec_at` skips invalid function and
  variable template specializations, and `bmi_image::spec::spec_rec`
  refuses direct references to invalid specializations) so valid module
  interface units containing SFINAE-failed template deductions emit
  clean declaration images and import without error, including with
  written references and substitution keys disabled.

### Fixed (WP-4711, WP-4715)

- Resolve destructor-name lookup after a current-instantiation prefix
  (`[basic.lookup.qual.general]/4.2`, `[temp.dep.type]/1`): `nns_prefix_ctx`
  now yields the current-instantiation class pattern for injected-class-name
  (`E::`), template-specialization (`E<T>::`, `E<T*>::`), enclosing nested
  or local class (`Outer<T>::Inner::`), and alias/typedef prefixes, and
  `act_on_nested_name_template` resolves alias-template specializations
  naming the current instantiation. Qualified destructor lookup checks the
  prefix before non-injected members of the terminal qualifier and defers
  lookup to instantiation when the prefix is dependent rather than falling
  back to the object's class or lexical scope. Companion written-reference
  `type` rows bind to the prefix qualifier (`InPrefix`) with accurate
  using-shadow and `how` provenance (WP-4711).
- Preserve `ColdExprData::dtor_written_type` when `bind_object_argument`
  rebuilds a destructor `MemberExpr` for a derived-to-base or qualification
  conversion (`p->Base::~Base()`, `p->B::~B()`, `p->B::~Base()`,
  `p->Base::~B()` through a `Derived*`), for both non-templates and
  templates (pattern and instantiation; WP-4715).

### Added (WP-4668)

- Record the written destroyed type (`ExprArena::dtor_written_type`) and
  companion written-reference `type` entry (resolved type/alias/typedef
  entity, using-shadow `found`, lookup qualifier/routes, and `tilde` lead)
  for every explicit destructor call — including member aliases/typedefs,
  qualified `p->N::~X()` and prefix-resolved `p->N::S::~Alias()`,
  template-ids, `~decltype(...)`, and pseudo-destructors — while keeping
  `ColdExprData::dtor_written_type` gated on
  `has_written_exprs || records_written_refs()` so default builds retain
  zero extra cost and unchanged declaration digests. Carried across PCH
  snapshots (`destructor written types` policy `1`) and native BMI
  declaration images (`IMAGE_VERSION = 169`).

### Changed (WP-4703)

- `kiln_abi::call_spelling_uses_dependent_lookup` (introduced in WP-4544)
  now returns `false` for recorded non-signature owner declarations (such
  as class- or namespace-scope `static_assert`, `consteval` blocks,
  enumerators, fields, and plain non-template variables), instead of the
  previous conservative `true`. Signature owners continue to return the
  exact mangler decision, and unknown owners (`None`) keep the conservative
  fallback.

### Added (WP-4703)

- Add `kiln_abi::CallSpellingContext` and
  `kiln_abi::call_spelling_uses_dependent_lookup_in` so callers can
  distinguish `Owner(DeclId)`, `NonSignature`, and `Unknown` contexts.
- Add `kiln_abi::call_spelling_is_adl_open` to report whether qualifying a
  call could change its candidate set through ADL at definition or
  instantiation, returning `false` only when ADL is already disabled by
  exact AST evidence or when no written argument is type-dependent and no
  written argument type has associated namespaces, classes, or enumerations.

### Added (WP-4702)

- Record canonical non-`ParmVar` text-owning declaration links for
  function-prototype `ParmVar`s in `WrittenRefs`
  (`prototype_param_owner`, `prototype_param_owners`, `text_owner`),
  covering prototypes in default template arguments, template parameter
  types, alias targets, typedefs, callback fields, nested function-pointer
  parameters, class-template partial-specialization patterns, and function
  types nested as template arguments. Carried and validated across PCH
  snapshots (`FORMAT_VERSION` 265) and C++20 module declaration images
  (`IMAGE_VERSION` 170), with zero overhead when written references are
  disabled.

### Fixed (WP-4706)

- Let template parameters of an out-of-line namespace-qualified template
  definition hide members of the re-entered namespace(s) and their
  using-directives (`[temp.local]/7-8`), covering function templates,
  class-template members, nested namespaces, variable templates, and
  non-type and template template parameters while preserving class-member
  hiding of enclosing class-template parameters inside class scope.

### Added (WP-4710)

- Support ordered half-open in-place wrap segments (`OpeningWrapSegment`,
  `SplitSide`, `BoundarySide`, `SplitSegmentRefusal`, and
  `RequalSession::with_split_segments` / `NamespaceLookupAt::with_split_segments`)
  for projecting namespace splits that close and reopen a physical lexical
  opening in place, including an explicit `edited_openings` completeness check,
  nested openings, C++17 nested namespace definitions, per-side unnamed-namespace
  edges, refusals for cuts reopening inline or attributed namespaces, and
  `at_boundary` disambiguation on `AddedUsingDirective`.
  `RequalSession::with_retained_openings` delegates to the same segmented
  projection as the single-segment case.

### Fixed (WP-4696, WP-4712)

- Exempt pure dependent value initializers (such as bare non-type template
  parameters like `integral_constant<T, V>::value`, fixed-layout `sizeof(T)`,
  and pure builtin expressions over a variable template's own parameters)
  and pure dependent base-specifier chains (such as `D<T> : B<T>` and
  `is_integral<T>`) from charging dependent-value misses on written-reference
  substitution keys, while keeping impure bases, constrained or non-structural
  partials, and template-instantiated layout checks fail-closed.

### Fixed (WP-4655)

- Resolve block-scope using-directives in out-of-line definitions using
  their lexical namespace. Unqualified lookup and written-reference routes
  now agree on where the nominated declarations appear.

### Fixed (WP-4646)

- Use the partial specialization's argument range to select the same
  instantiation locations in every written-reference recording mode.
  Older C++ PCH snapshots replay and older native BMI images require
  replay to recover this source evidence.

### Added (WP-4645)

- Check a namespace definition's qualifier in place when selected
  lexical openings change to a fresh outer namespace name. Qualified
  operator and literal-operator declarators use typed lookup, and the
  exact spelling check supports conversion declarations whose class and
  conversion-type-id are preserved.

### Fixed (WP-4512)

- Require full declarator-id evidence for namespace qualifier edits
  on redeclaration and specialization prefixes, including member and
  operator declarators. Refuse edits that change a class or enum
  definition's nominated namespace or rely on unrooted lookup inside
  a namespace reopening through an omitted inline parent.

### Added (WP-4626)

- Written reference patterns record when member lookup is deferred through
  a qualifier that denotes a dependent type. The written-reference dump
  prints `dep-lookup=type-member` before any instantiation, and PCH
  snapshots and module declaration images preserve the classification.

### Fixed (WP-4636)

- Include dependent value lookups in accepted partial matches and defaults.
  Carry misses from accepted matches and deduction defaults into the
  caller's completeness account, including when a function default reads
  a type or value from an accepted partial and when that partial is a
  member template.

### Fixed (WP-4629)

- Link a constraint that reads a variable template to the Satisfaction
  account of its direct or forwarded concept initializer. Count a miss
  for a value-dependent initializer whose lookup cannot be accounted for.

### Fixed (WP-4647)

- Count constraint completeness misses when a constexpr construction reaches
  dependent lookups through member or base-class initialization.

### Fixed (WP-4635)

- Count constraint completeness misses for dependent enumerator values,
  constexpr bodies, constructor and default member initializers, and
  inherited names selected through dependent bases.

### Fixed (WP-4618)

- Count a completeness miss when a constraint resolves a variable
  instantiated from a value-dependent initializer.

### Fixed (WP-4529)

- Written-reference satisfaction keys account for trailing requires-clauses
  on non-template functions of class templates, including constrained
  constructors and hidden friends.
- Constraint completeness checks now require evidence for would-be-dependent
  references such as `ok` in `requires (ok)`. A definition-time binding can
  still depend on lookup during instantiation.

### Fixed (WP-4530)

- Failed partial-specialization matches and rejected function-template
  deductions preserve each reached dependent lookup as a written-reference
  miss and charge the caller's substitution key when it used the result.
  The census reports both occurrence misses and per-key miss counts.
  PCH replay and the native BMI version gate recompute or reject stale
  accounting.

### Fixed (WP-4637)

- Keep the origin of an instantiated member-template parameter with a
  substituted default consistent across written-reference recording modes.
  Replay older C++ PCH snapshots that may omit the origin.

### Fixed (WP-4650)

- Preserve the producer's partial specialization deduction results in
  native module images so import can use them while concept definitions
  and initializers are still being loaded.
### Fixed (WP-4658)

- Mark fixed bindings from dependent alias expansions when the expansion
  has no substitution key.

### Fixed (WP-4651)

- Reuse a default template argument's substitution key when later
  redeclarations inherit the default. The key identifies the parameter
  that wrote the default, so its completeness account is reported once.
- Record definition-time default substitutions whose lookups settle.
  Keep ordinary rows marked when a substitution completes without a key.

### Added (WP-3872)

- Query C++ qualified declarator-ids in a finished `kiln_driver::FrontEnd`.
  Use `with_designator_session` to reuse private semantic state across
  multiple lookups.

### Fixed (WP-4540)

- Record dependent lookups in non-type template parameter types on the
  key that converted their explicit or defaulted arguments. Report a
  coverage gap when partial concept mapping, alias conversion, or
  function deduction cannot carry that evidence to the caller.

### Fixed (WP-4509)

- Keep delegated written-reference evidence when only part of a concept-id
  argument mapping fails. The caller records the result of the delegated
  check and reports a coverage gap when a default is substituted after an
  earlier argument failed. The census reports dependent names in skipped
  constraint arms.

### Fixed (WP-4563)

- Partial specialization matching checks the substituted type of a
  dependent non-type template parameter against the type of the
  template-id argument that deduced it. Previously, some mismatched
  arguments selected the partial specialization.

### Fixed (WP-4562)

- Reject deduced array bounds whose substituted non-type parameter type
  is non-integral or cannot represent the bound, including each element
  of a parameter pack. Older PCH snapshots and capsules replay to
  recompute overload selection.

### Fixed (WP-4546)

- Check a deduced non-type template argument against the function template's
  parameter type after substitution, including dependent packs. Reject
  mismatches when the argument is deduced from a template-id.

### Fixed (WP-4553)

- Classify constrained friends that name inherited members through a class
  with a dependent base like Clang 22. Inherited type aliases in the
  constraint now keep separate friends for each class instantiation,
  preventing false redefinition errors and preserving their mangled names.

### Fixed (WP-4572)

- Diagnose a non-static member function named without an object before
  checking operator operands or function arguments. Bare overload sets
  of non-static members get the same diagnostic.

### Fixed (WP-4549)

- Diagnose non-static member functions used without an object in
  `decltype` operands, including during template argument substitution.
  Older PCH snapshots replay, and module declaration images require
  this validation policy.

### Fixed (WP-4548)

- Report Clang-compatible compound statement extents for defaulted
  special-member bodies.

### Fixed (WP-4579)

- Report an inline declaration after definition when an out-of-class
  `constexpr` redeclaration first makes a static data member inline.

### Added (WP-4544)

- Expose `kiln_abi::call_spelling_uses_dependent_lookup` and classify the
  expression-header flags by semantics, spelling, and conditional ABI use.
  Verifiers can preserve mangling evidence when a dependent-base argument
  requires it.

### Fixed (WP-4552)

- Preserve field, array-index, and array-range designators when mangling
  dependent expressions. Nested designators and explicitly braced
  subobject initializers retain their distinct Clang encodings.
- The public `kiln_ast::roles` `flag_roles` masks changed: the
  `InitListExpr` flag `DESIGNATED` moved from `spelling_only` to
  `conditional_abi`.

### Fixed (WP-4558)

- The AST operand roles describe the written forms of `malloc` and
  `format`, including rejected attributes that remain in the arena.
  PCH snapshot refusal names the attribute parameter index policy when
  it differs.

### Fixed (WP-4536)

- Written references to types and values found through using-directives record
  the visible declaration and each verified ordinary lookup path. This includes
  functional-cast types, type names used as qualifiers, and unscoped enumerators.
  Distinct declarations of the same canonical type retain their own routes.

### Added (WP-4560)

- Friend bindings identify the friends that await matching at
  instantiation: unqualified class and function friends, and qualified
  dependent function friends with no match. The status is available
  without a written friend form and survives PCH and module declaration
  images.

### Fixed (WP-4580)

- Certify an unrooted namespace qualifier on an enum definition in its
  own namespace when it resolves directly and preserves the binding.
  Refuse qualifiers on opaque enum declarations.

### Fixed (WP-4532)

- Refuse qualifiers on non-template redeclarations in the entity's own
  namespace where GCC rejects explicit qualification. Non-defining function
  template redeclarations can name a stable inline parent from an enclosing
  scope. Variable template redeclarations require direct ownership.
- Refuse adding a qualifier to the leading name or result template-id of a
  deduction guide.

### Fixed (WP-4543)

- Diagnose ambiguous namespace-qualified variable template redeclarations
  and class and variable template specializations that find competing
  declarations through inline namespaces.
- Reject ambiguous namespace-qualified tag declarations and definitions in
  both Clang compatibility modes, following the C++ standard and GCC.
  Clang can silently discard those definitions. Kiln skips rejected tag
  definitions without a template-id and continues to diagnose errors
  inside ambiguous class template specialization bodies. Standalone
  qualified declarations retain Clang's qualifier diagnostic.

### Added (WP-4516, WP-4517)

- The driver exposes `used_but_undefined` and
  `-fkiln-dump-used-but-undefined` for the final translation unit. The
  inventory includes used functions and variables without a usable
  definition in the unit, including members. Recognized builtins are
  omitted. Restored PCHs, header units and usable inline module definitions
  can supply definitions.
- The language specification documents the final `DeclFlags::USED` bit
  and its coverage for explicit and implicit uses. Older PCH snapshots
  replay to recompute the flags, and declaration images require the new
  marking policy.

### Fixed (WP-4516, WP-4517)

- Reflection in a template still instantiates a concrete function whose
  definition is needed. Marking follows the selected subobject constructors
  and constexpr defaulted special members, and zero-only value-initialization
  does not mark a trivial default constructor as used.
- Declaration keys qualify constructors and destructors once.

### Fixed (WP-4282)

- Written references record dependent class lookups in pointers to members
  such as `int T::X::*`, including during alias substitution, partial
  specialization matching, default arguments, and constraints.
- Substitution errors on a dependent member-pointer class now point at
  its qualifier, matching Clang 19.

### Added (WP-4488)

- Refuse compile commands when their resolved Clang driver can supply an
  unsupported default configuration. Honor `--no-default-config` and diagnose
  explicit configuration overrides.

### Changed (WP-4488)

- Match Clang's GNU response-file token boundaries, byte-order mark
  decoding and NUL truncation. Checked expansion refuses invalid UTF-8
  and reports a bare `@` as a directory read. The compilation-database
  scanner uses raw arguments after an expansion error, leaving out the
  unread response-file contents when there is no adjacent config candidate.
- Keep unexpanded response files visible to compiler identity. Refuse
  Windows-quoted response files and the Clang MSVC-compatible driver mode.
- A chain of more than 512 nested response files stops the driver with
  `response file nesting exceeds 512 files at '<path>'`, a kiln limit,
  instead of being reported as a recursive expansion.

### Fixed (WP-4527)

- Refuse namespace qualifier edits that name an inline parent on a
  primary function or variable template redeclaration or a friend
  function template declaration, where GCC can reject the declaration,
  introduce another template, or change friendship.

### Fixed (WP-4504)

- Certify qualifier edits on non-template function definitions in the
  enclosing namespace of their inline namespace and on explicit function
  specializations in nested namespace openings when lookup and ownership
  agree. A function template definition's qualifier must name its own
  namespace to preserve the template's identity in GCC.

### Fixed (WP-4246)

- Partial specialization match roots retain substituted non-type template
  parameter types, including dependent `decltype` operands. The type slots
  follow the existing written argument slots. PCH snapshot format 256
  replays earlier prefixes to rebuild the roots. Declaration image format
  140 rejects older images whose roots may omit the type slots.

### Fixed (WP-4470)

- Written-reference substitutions reuse the qualifier of a dependent
  template-id, recording the lookup once at its written occurrence.
  A substitution-key miss affects the account of its owning key.
  Lookups with an ordinary specialization-row owner retain their miss
  alongside the keyed count, including dependent alias and default arguments.

### Fixed (WP-4535)

- Record the namespace lookup routes of qualified operator and literal
  operator definitions, including inline namespace paths and the earlier
  declarations in the overload set.

### Fixed (WP-4537)

- Written references record the class searched by lookup through
  `decltype`, pack indexing and type splices, including dependent
  lookups resolved during substitution.

### Fixed (WP-4551)

- Diagnose empty or unknown attribute specifiers before a namespace alias
  name at namespace and block scope. The parser recovers the alias target and
  still warns about unknown attributes on namespace definitions.

### Fixed (WP-4533)

- Accept `[[...]]` after the name in a single-component namespace definition.
  Apply the attributes to the opening and warn about the placement only under
  `-Wpedantic`. Declaration extents record whether attributes appeared before
  or after the name.
- Diagnose attributes after a namespace alias name using the active Clang
  compatibility mode and recover by parsing the alias target.

### Fixed (WP-4483)

- Written-reference keys retain constrained lookup results for each concrete
  satisfaction check, including checks delegated by another substitution.
  Satisfied and unsatisfied checks have independent evidence from each argument
  list.

### Fixed (WP-4481)

- Record written-reference keys and converted arguments for concrete
  dependent template defaults in class, variable and alias templates,
  including defaults used outside another key. Keep separate default
  lookups for different prior arguments even when the resulting
  argument is the same.

### Fixed (WP-4479, WP-4480)

- Written-reference keys capture the dependent lookups of concrete alias
  substitutions, including aliases first expanded in function constraints,
  trials, or other aliases. The table also marks template-keyed rows observed
  without an owning key scope, including non-type template parameter types.
  The written-reference census reports those marks by kind.

### Fixed (WP-4413)

- Keep Clang's dependent mangling for calls and template-ids that name an
  inherited member through a class with a dependent base. Unqualified
  calls, overload sets and function-template calls use the original lookup
  form when the argument type becomes dependent for mangling. A qualified
  singleton retains its resolved function name. These calls encode their
  written arguments without implicit conversions or default arguments.

### Fixed (WP-4476)

- Written-reference delegations to keys with unknown accounts now count as
  unaccounted. A member-template default uses the region of the parameter
  that wrote it.

### Fixed (WP-4468, WP-4486, WP-4487)

- Out-of-line class-template member functions carry platform availability
  from the redeclarations visible when the class specialization is formed.
- Alias template-ids diagnose the alias declaration's availability, including
  those that use a cached substitution.
- An unavailable member template called through an object is diagnosed by
  its template name and by its specialization name, as in Clang.

### Fixed (WP-4482)

- Alias written-reference key roots use the canonical arguments in every
  Clang compatibility mode. Delegation records keep a deterministic order:
  the first encounter of each identity, preserved through PCH and BMI.

### Added (WP-4489)

- `PpRecord::audit_reads()` counts each record's public shared accessor
  calls, including lookups that return without a result.

### Changed (WP-4501)

- Preprocessing-record inclusion queries use a file index for declaration
  images, including after PCH restore. Looking up a file in the index is
  logarithmic in the number of distinct image files.

### Fixed (WP-4478)

- Keep closures built during requirement checking in a deferred
  exception specification with their lexical requires-expression body,
  including inside nested lambdas. Preserve Itanium lambda numbering.

### Fixed (WP-4503)

- At the default Clang 22 compatibility, closures rebuilt while checking a
  requirement in a deferred noexcept-specifier are no longer numbered, so
  later closures match Clang 22 symbols. Clang 19 compatibility is
  unchanged.

### Fixed (WP-4405)

- Match Clang's lambda numbering in class-template enumerator initializers,
  including a separate stream for scoped enums outside functions at compatibility
  level 22. Scoped enums in local classes inside templated functions use
  their class's closure context. In a templated context, Kiln keeps distinct
  symbols for a generic lambda's local enum closures in each call operator
  specialization, intentionally differing from Clang 19.
  Local enums in non-template inline functions share the function's stream
  at both compatibility levels. This intentionally differs from Clang 22 to
  avoid closure symbol collisions.
  Type constraints and concept-ids accept injected class names as template
  template arguments and preserve their written type for mangling.
  Unresolved injected names retain their ABI tags.
- At Clang compatibility level 22, enumerator-initializer lambdas do not
  trigger the anonymous type's linkage warning. Later class members can
  still determine the warning and its note.

### Added (WP-4485)

- Expose the filesystem identity of a compile command's compiler to driver
  clients, including the resolved driver, proven versions and the evidence
  for each field.

### Added (WP-4267)

- `FrontEndReport::thread_cpu` reports the front-end worker's CPU
  nanoseconds on Linux, through compiler teardown. It also records CPU
  for driver refusals that return a report without calling the callback.

### Fixed (WP-4467)

- Validate function attribute parameter indices against a prototype or the
  named parameters of a K&R definition, using the applicable Clang 19 or 22
  object-parameter and variadic rules. Diagnostics now cover type-tag and
  ownership attributes, format-string attributes, allocation attributes,
  `nonnull`, callback indices and XRay counts.

### Fixed (WP-4401, WP-4402)

- Reflection layout and alignment propagation for GNU `__attribute__((aligned(N)))`
  typedefs (`typedef int A8 __attribute__((aligned(16)));`):
  - Added `TypeAttrKind::Aligned` (`TypeContext::attributed_aligned` /
    `attributed_alignment`) so reflection-produced types (splices and
    `define_aggregate`-injected data members) carry aligned-typedef alignment
    into `kiln_abi` layout, `kiln_oven` `alignof`, and `kiln_codegen` without
    introducing a synthetic type alias.
  - `data_member_spec` now validates explicit `.alignment` against the
    reflected aligned-typedef alignment (throwing `std::meta::exception` when
    smaller), preserves reflection-carried alignment on the returned
    data-member description while keeping canonical `Dms` equality, and
    `define_aggregate` applies that alignment to injected fields (`sizeof 16 /
    alignof 16`, and `char` + `A8` `sizeof 32 / alignof 16 / offsetof 16`,
    matching GCC 16.1).
  - Propagated GNU aligned-typedef alignment (including multi-level pointer and
    reference alignments via packed `ReflAlign` encoding) through `type_of`
    (variables, objects, members, parameters, data-member descriptions),
    `return_type_of`, `dealias`, unary type transforms (`remove_cv`/`const`/
    `volatile`, `add_const`/`volatile`/`cv`, `remove_pointer`/`add_pointer`,
    `remove_reference`/`cvref`, `add_lvalue_reference`/`add_rvalue_reference`,
    `remove_extent`/`all_extents`, `decay`, and identity `make_signed`/
    `make_unsigned`), type splices (`typename [: ^^const A8 :]`,
    `[: remove_pointer(^^A8*) :]`, `[: ^^A8& :]`, transformed reflections),
    `template_arguments_of`, and `substitute`.
  - Extended kind-2 BMI carried-constants (`bmi_ast::VERSION` 6 -> 7) so
    `TAG_ALIGNED_REFLECTION` accepts `DataMemberSpec` reflectees and packed
    `ReflAlign` words, preventing kind-2 `.pcm` corruption on exported
    aligned `data_member_spec` constants.
  - Fixed `alignof(T&)` in `kiln_oven` to preserve referent layout sugar via
    `Ast::layout_ref_pointee`.
  - Added GCC 16.1 differential conformance coverage
    (`tests/conformance/meta.reflection.layout/aligned-typedef-propagation.cpp`),
    kind-1/kind-2 module conformance coverage
    (`tests/conformance/module.interface/carried-aligned-dms-run.cpp`),
    cross-TU `kiln` + `g++-16` ABI and module link-and-run tests
    (`gcc_define_aggregate_aligned_typedef_link`,
    `gcc_module_carried_aligned_dms_kind1_and_kind2`), and PCH snapshot restore
    coverage. PCH snapshot `FORMAT_VERSION` bumped to 251;
    BMI carried-constants `VERSION` bumped to 7; BMI image format unchanged.

### Fixed (WP-4465)

- Partial-specialization accounts link dependent default template arguments
  to their own substitution keys. Written-reference dumps identify
  unaccounted occurrences and delegation targets.

### Fixed (WP-4456)

- Partial-specialization substitution records dependent names supplied by
  macros, including repeated uses of the same argument, in expansion order.

### Fixed (WP-4432, WP-4433)

- Written-reference substitution keys for partial-specialization NTTP types:
  - Committed `SubstKind::Alias` keys (with `RootSlot::ty(u)`) in
    `act_on_alias_template_specialization` when a non-trivial alias template
    sub-substitution is delegated from an active recording key scope (bypassing
    `alias_cache` once if the alias was previously cached without a key), so
    alias delegations inside partial-specialization NTTP types such as
    `EI_t<true, void_t<typename T::X>> *P` link cleanly (`unaccounted == 0`).
  - Replaced raw `Loc` ordering in NTTP-type `WrittenScope` (`nttp_written_scope`)
    with expansion-site ordering (`WrittenSide::Alignment` plus
    `written_loc_after_alignment`) so every macro-written NTTP-type occurrence
    (including repeated `void_t<MX(typename T::X)> *Q, void_t<MX(typename T::X)> *R`
    and repeated occurrences within one NTTP) maps to its own written-reference
    entry and receives its partial-specialization key.
  - Extended written-refs unit, PCH/BMI carriage, and conformance coverage. No
    PCH, BMI capsule, or BMI image format change.

### Fixed (WP-4458)

- Qualifier certification derives lookup scopes from each written
  declaration occurrence and proves that the original and edited
  spellings agree in the scopes used by Clang and GCC.
- Refuse qualifiers on block-scope declarations and removal of the
  last qualifier on any using-declarator. Allow unqualified using-enum
  operands and qualified explicit function specialization definitions
  when lookup agrees. Check template parameter names as written in
  out-of-line declarations and partial specializations.
- Use the semantic class for dependent out-of-line member suffixes.
  Friend and operator template arguments retain their written lookup
  checks, including checks on the original relative spelling before
  rooting it.

### Fixed (WP-4445)

- Refuse qualifier edits that change the written spelling of a
  dependent name in a signature. Its Itanium mangling can encode the
  qualifier even when the edited lookup finds the same declaration.

### Fixed (WP-4447)

- Use the written scope for qualifier edits in declared template
  arguments and enum bases. Check relative names in namespace-qualified
  friend suffixes in both the nominated and lexical scopes.

### Fixed (WP-4435)

- Check qualifier edits in the written scope of declarations, including
  leading types and explicit instantiations after specialization. Accept a
  namespace alias in a shortened qualifier when it names the same namespace.

### Fixed (WP-4439, WP-4440)

- **WP-4439:** Local classes and their member functions inside an explicitly instantiated exported function template (or explicitly instantiated class template member function) are no longer treated as non-discardable strong definitions owned by the module unit (`Emit::enclosing_is_implicit_instantiation` now stops at enclosing functions, matching `governing_explicit_inst_compat` and `class_instantiation_kind`, and `Emit::is_implicit_instantiation` / `class_is_templated_or_instantiated` recognize instantiated local classes). Importers now emit local class member functions and vtables `linkonce_odr` on use so module + importer link cleanly across BMI kind-1, kind-2 replay, and kind-2 declaration images.
- **WP-4440:** `Sema::match_function_spec_noted` and `Sema::match_function_spec_quiet` (`crates/kiln_sema/src/templ/funcs.rs`) now compare against `declared_fn_type(s)` instead of `ast.decls.get(s).ty()`, so `template auto rec<int>();` (and other deduced return placeholders) after prior implicit instantiation and return-type deduction matches the declared placeholder type (`auto ()`) instead of failing with `"could not match 'L ()' against 'auto ()'"`. No PCH or BMI format change.

### Fixed (WP-4112)

- Substitution rejects pre-C++20 pointer-to-member calls on rvalues
  through `const &` and reinterpret casts that strip qualifiers through
  unrelated levels, regardless of the warning mapping. Direct uses follow
  Clang's extension diagnostics.
- Bumps PCH snapshot `FORMAT_VERSION` to 250 (the new diagnostic ids); the
  BMI capsule and BMI image formats are unchanged.
### Fixed (WP-4059, WP-4060)

- In-class explicit specializations of member function templates inherit
  defaults whose parsing waits for class completion.
- Itanium local names preserve enclosing prototype depth when mangling a
  function's signature. Parameter references inside that encoding now use
  the corresponding `fL` level.
- Bumps PCH snapshot `FORMAT_VERSION` to 250 (the new diagnostic ids, shared
  with WP-4112); the BMI capsule and BMI image formats are unchanged.
### Fixed (WP-4106, WP-4107)

- Itanium mangling includes dependent exception specifications on nested
  function types and in their template arguments, including in C++14.
- Lambdas in delayed member exception specifications, instantiated
  exception specifications and lambda declarators reserve their numbers
  before the surrounding function's body lambdas.

### Fixed (WP-4418, WP-4417)

- GCC 16.1 ABI compatibility for frozen constant object (`_ZTA`) and pointer
  NTTP mangling (`crates/kiln_abi/src/mangle.rs`):
  - **WP-4418:** pointer and reference NTTPs to P3491R3 frozen constant objects
    (`define_static_string`, `define_static_array`, `reflect_constant_array`)
    now mangle in GCC 16.1's length-prefixed source-name form
    (`XadL_Z<len>_ZTA...EE` built in a fresh substitution table via
    `mangle_const_object`, omitting `so` for array-to-pointer decay at offset 0
    and using `dt`/`ix` for member/index subobjects, including inherited
    members and anonymous aggregates). Templates such as
    `X<std::define_static_string("ab")>` and
    `X<std::define_static_array(...).data()>` cross-link with `g++-16` in
    both directions. A whole-array address uses `so` when the argument's
    type is deduced or reflected. A fixed pointer parameter or field keeps
    GCC's spelling. A reflected `void*` retains the cast and typed subobject
    path, and repeated bases keep the cast that selects their branch.
  - **WP-4417:** inside standalone `_ZTA` frozen constant objects
    (`mangle_const_object`), emit GCC 16.1's inner `tl <array-type> ... E`
    wrapper for non-empty direct union member char arrays (even when
    NUL-terminated) and non-empty top-level non-NUL-terminated char arrays, and
    type bit-field literals narrower than their declared type by the narrowest
    standard integer type holding the bit-field width (`int:3` -> `Lan1E`,
    `unsigned:5` -> `Lh31E`, `int:9` -> `Lsn200E`, `long long:33` -> `Ll...E`)
    and use `Lh` for padded `bool` bit-fields,
    while leaving non-reflection C++20 class-type NTTPs (`mangle_param_object`)
    100% aligned with Clang 19 and Clang 22.
  - Added bidirectional `kiln` <-> `g++-16` cross-link run tests for WP-4418
    (`gcc_pointer_nttp_define_static_link_both_directions`) and symbol-exact
    checks against `g++-16` for WP-4417
    (`gcc_zta_union_char_array_and_bitfield_symbols`), including top-level
    non-NUL char arrays and typedef'd element types. No PCH or BMI format
    change.

### Fixed (WP-4384)

- ABI mangling of qualified names and types through a class with a dependent
  base (`D::NQ`, `typename D::NT`, `D::BQ`, `D<T>::NQ`, `D::Nested::NV`):
  - Keep standard qualified lookup (`[temp.dep.type]/5.4`, so `D::NQ` and
    `typename D::NT` continue to resolve through non-dependent bases for
    semantics, written-refs, extents, using-declarations, elaborated tags, and
    out-of-line member definitions) while mangling resolved expressions and
    types written through a qualifier naming a class with a dependent base
    using the written dependent qualifier (`sr1DE2NQ`, `N1DIT_E2NTE`,
    `sr1DE2BQ`), matching clang 19 and clang 22 on both `x86_64` and `aarch64`
    (clang treats these qualified names as dependent).
  - Made `Sema::has_dependent_bases` transitive via `has_dependent_bases_in`
    with an O(1) `DeclFlags::DEPENDENT_CTX` fast-path.
  - Added `tests/mangle/dependent_base_lookup.cpp` (124 symbols verified
    against clang 19 and clang 22 on both `x86_64` and `aarch64`) and
    conformance tests in `tests/conformance/temp.dep.type/`. No PCH/BMI format
    change.

### Fixed (WP-4072)

- Parser pragma handlers (`pack`, `clang loop`, `unroll`/`nounroll`/`unroll_and_jam`/`nounroll_and_jam`, `GCC unroll`/`nounroll`, `clang attribute`, `weak`, `options align`/`align`, `redefine_extname`, `ms_struct`, `clang fp`, `float_control`, `STDC FENV_ROUND`, `clang optimize`, `clang max_tokens_here`, and `clang max_tokens_total`) now macro-expand operands lazily token-by-token under `PpOptions::parser_pragmas`, stopping where Clang's handler stops so unconsumed trailing tokens are discarded unexpanded without macro argument errors or `__COUNTER__` increments, and yielding pragma markers immediately so diagnostics print in source order (`-E` remains unexpanded).
- `#pragma pack(...)` now parses its alignment literal through the parser/sema numeric literal path (emitting Clang's 64-bit overflow error, `-Wimplicitly-unsigned-literal` warning, invalid numeric literal errors, and numeric user-defined suffix error, while suppressing them on malformed pragma syntax).
- `#pragma weak` now lazily macro-expands its identifier operands; `#pragma clang max_tokens_here` and `#pragma clang max_tokens_total` now diagnose missing, invalid, and extra arguments matching Clang 19 & 22 (PCH snapshot `FORMAT_VERSION` bumped to 249 for the new diagnostic IDs; BMI capsule and BMI image unchanged).

### Fixed (WP-4096)

- Alias-declarations directly naming an unqualified anonymous class or
  enumeration (`using UA = struct { ... };`, `using UE = enum { ... };`) now
  confer the alias name for linkage purposes (`[dcl.typedef]/9`) in namespace
  scope, class scope, class templates, and local scope, matching Clang 19 and
  22 mangling (`_ZN2UA1fEv`, `_ZN1O2UB1gEv`, `_Z3foo2UE`, `_Z3barN1O3UBEE`)
  and local unnamed tag discriminator numbering.
- Implemented Clang's on-by-default `-Wnon-c-typedef-for-linkage` extension
  warning (P1766R1) with exact diagnostic wording, fix-it hint, and reason/name
  notes (including lambda expressions, with enum-enumerator lambdas gated on
  `-fclang-compat=19`) for both `typedef` and `using` declarations.

### Fixed (WP-4098, WP-4099)

- `#pragma GCC visibility push(...)` no longer applies to explicit
  instantiations of class templates or member classes (`template struct TV<int>;`,
  `extern template struct ...`, `template struct TV<int>::Inner;`), matching
  Clang 19 and 22 under both default visibility and `-fvisibility=hidden`
  (explicit `__attribute__((visibility(...)))` on explicit instantiations and
  `#pragma GCC visibility` on primary templates and explicit specializations
  continue to apply).
- `#pragma GCC visibility` stack state no longer carries across a PCH boundary
  in either snapshot PCH or replay PCH (`-fno-kiln-pch-snapshot`) modes
  (including chained PCHs, while preserving visibility pushes from the
  consumer's own `-include` files), matching Clang 19 and 22: declarations
  inside the PCH keep their pushed visibility, consumer declarations do not
  inherit it, and an unmatched `#pragma GCC visibility pop` in the consumer
  diagnoses `#pragma visibility pop with no matching #pragma visibility push`
  (`AmbientState::vis_stack` cleared at `end_prefix` / `Event::EndPchPrefix`;
  no PCH/BMI format change).

### Fixed (WP-4354)

- Inline variable-template lambdas instantiated from another lambda's
  declarator (`kiln_sema`, `kiln_abi`):
  - `Sema::in_lambda_declarator` now respects `lambda_base` across
    instantiation contexts for inline variables: it slices `self.lambdas`
    from `self.lambda_base`, so an inline variable template instantiated
    via `in_inst_context` inside another lambda's declarator (such as
    `lam<3>` instantiated from `lam2<3>`'s parameter `decltype(lam<N>)`)
    does not mistake the suspended outer lambda's unclosed declarator for
    its own. The closure in that inline variable template specialization
    keeps its variable mangling context and `linkonce_odr` linkage across
    TUs, matching clang 19 and 22.
  - `kiln_abi::mangle::Vis` shares a single lazily-created inner non-spec
    `Vis` across delegating `is_internal_symbol` / `has_internal_linkage` /
    `reflection` calls when `spec_has_linkage` is set, preserving cycle-safe
    `VisMemo::Done`-only memoization and resetting `saw_cycle` on each entry.
    No PCH/BMI format change.

### Fixed (WP-4253, WP-4258)

- A type pack expansion with all lengths known to be zero skips its pattern
  before substitution. Partial specializations and deductions no longer
  depend on whether an invalid type operand appears before the empty pack.
- A skipped type pattern contributes no written-reference rows. Later uses
  of the same type retain their own written locations.

### Fixed (WP-4231)

- Substitution records repeated dependent names in a leading return type
  at each written occurrence, including macro expansions.
  A missing pattern link reports a miss at the corresponding token.
- The generated first declaration of an explicitly specialized member
  function template links to its written in-class signature source
  (leading and trailing return types, parameter types and conversion
  types), so its written references resolve at the written tokens.
- Exception specifications and inherited default arguments of such a
  specialization use the source expression with its template argument
  levels, so a default argument that uses both the enclosing class
  argument and the function template argument has Clang's value.
- Bumps PCH snapshot `FORMAT_VERSION` to 249 and BMI image
  `IMAGE_VERSION` to 138 (ordered leading return type locations and the
  signature source link); the BMI capsule format is unchanged.

### Fixed (WP-4194, WP-4195)

- A direct import and a named-module replay share a header unit when
  the files, lookup answers, and consulted macro inputs agree. Conflicts
  name the differing input and point to both imports in either order.
  Two imports of the same header-unit capsule use its recorded source
  spellings, including for `__FILE__` and source-location builtins.
- A textual include after named-module replay reads the live header.
  The replay retains the recorded bytes for its own declarations.
- Bumps PCH snapshot `FORMAT_VERSION` to 249 (the header-unit input
  conflict diagnostic and recorded source spellings on header-unit file
  ranges); the BMI capsule and BMI image formats are unchanged.

### Fixed (WP-4427)

- Apply template-directive GCC portability refusals to queries on qualifier
  components as well as queries on the declared name.

### Fixed (WP-4404)

- Exact namespace respelling accepts kept unqualified partial
  specializations and explicit instantiations in an inline namespace's
  parent. It reports `GccPortability` for rooted class and enum definition
  heads and for unsupported template qualifiers, including qualifiers that
  name an enclosing inline parent.

### Fixed (WP-4263 Stage 3)

- **WP-4263 (Stage 3):** The fix affects only importers of BMI declaration images, not PCH or header-unit consumers. BMI declaration images (`-fkiln-bmi-image`) now record `typedef_for_anon` for local unnamed classes and their `typedef` / `using` aliases inside function and template bodies (`Writer::anon_typedefs` runs after `walk_roots`, no `IMAGE_VERSION` or PCH/BMI format change). Tests check identical `Ut_` / `1L` mangling and cross-module ODR unity across plain `#include`, PCH replay, PCH snapshot, header units (BMI kind-1 and kind-2), named modules (BMI kind-1, kind-2 replay, and blanked-source kind-2 declaration images), module implementation units with late definitions, and combined PCH snapshot + BMI image consumers.

### Fixed (WP-4263 Stage 2)

- **WP-4263 (Stage 2):** Template instantiations of unnamed local classes with a `typedef` name for linkage now compute suppressed linkage-name tags (`Ut_` / `$_N` vs `1L`) via an order-independent Sema request graph (`InstState::anon_window`), matching clang 19 and 22 across local member functions (including `constexpr` methods instantiated on use before `local_methods`), transitive function/class/variable template specializations, vtable-reached virtuals, generic lambdas, and libstdc++ STL instantiations while remaining ODR-safe across TU instantiation-order permutations, late definitions, and PCH snapshots. Hardens nested partial `Mangler` construction (`sub_mangler`) against dropping `suppressed` and verifies `C5`/`D5` structor comdat names against clang 19 and 22. Bumps PCH snapshot `FORMAT_VERSION` to `249` (no BMI capsule or BMI image format change).
### Fixed (WP-4374)

- Constant-expression caching across points of definition (`WP-4374`):
  - Calling a `constexpr` or `consteval` function that tests
    `__builtin_constant_p` on a forward-declared `extern const` variable,
    forward-declared `constexpr` object, reference, array, or function, or a
    variable mid-initialization no longer caches a stale `false` result once
    the later definition appears (covering direct reads, pointers, direct
    references, class NTTPs, virtual calls, `dynamic_cast`, `typeid`, address
    comparisons, pointer arithmetic on unknown-bound arrays, and objects under
    construction).
  - Functions that only take the address of an initializer-less `extern`
    variable without reading its value remain cached, and `consteval`
    escalation diagnostics are unaffected. No PCH/BMI format change.

### Fixed (WP-4392)

- `respell_admissible` can keep unqualified explicit specializations in
  the enclosing namespace of an inline primary template. Qualified
  class and variable specializations through that parent still require
  a spelling accepted by Clang and GCC.

### Fixed (WP-4393)

- Strengthened the namespace-qualifier move tests to check complete
  overload sets and lookup at the paste position of a template.
  Documented unrooted class-head spellings for GCC compatibility.

### Added (WP-4047, WP-4068, WP-4069, WP-4309)

- Exact-site namespace qualifier insertion and replacement for written
  references. The queries return the components for a target namespace
  when lookup preserves the found set, checking macro state at the edit
  and refusing declaring tag uses, comments and line splices in the name.

### Fixed (WP-4389)

- Written references record specialization rows for template redeclarations
  inside C++ linkage blocks, module export blocks, and single-declaration
  exports.

### Fixed (WP-4375)

- Written references record specialization rows for an unqualified friend
  template's trailing return type when the friend redeclares a template
  from an earlier opening of its namespace.

### Fixed (WP-4238)

- Itanium mangling now encodes dependent and instantiation-dependent
  `noexcept(expr)` on function types as `DO <expr> E` in every C++ standard
  mode (including C++11 and C++14, while keeping non-dependent `Do` gated to
  C++17+ and preserving pre-C++17 canonical type identity), including inside
  function pointers, references, member function pointers, direct function
  parameters, return types, class template arguments (`Box<void()
  noexcept(N)>`), and alias template arguments under `-fclang-compat=22`.
- Redeclared function templates in C++11/14 whose parameter or return types
  differ in exception specification (or redeclarations with different alias
  sugar) now declare their specialization signature, call checks, return checks,
  and mangling from the most recent valid non-friend declaration visible at the
  point of specialization while instantiating the function body with the
  definition's substituted parameter types, matching clang 19 and 22.
- Itanium mangling now matches clang's `mangleType` canonicalization and
  substitution rules for instantiation-dependent non-dependent alias templates
  (such as `za(first<void(S::*)(), typename T::X>, void(S::*)())` and
  `ze(first<Two<char>, typename T::X>, Two<char>)`): outer sugar is peeled
  without re-canonicalizing, stopping at non-alias class-template
  specializations so written arguments are mangled, while `ParenType` around
  function declarators and written-qualifier sugar on `T S::*` are preserved
  under `-fclang-compat=22`. This emits clang 22's `M1SFvvEMS1_FvvE` /
  `3TwoIcES2_` under `-fclang-compat=22` and clang 19's `M1SFvvES3_` /
  `3TwoIciES2_` under `-fclang-compat=19`. No PCH/BMI format change.

### Fixed (WP-4387)

- Empty pack expansions (`kiln_sema::templ::pack`, `pack_empty`):
  - Pre-check unexpanded parameter packs in a pack-expansion pattern before
    probing or substituting non-pack operands ([temp.variadic]/7). When every
    unexpanded pack in the pattern is substituted to an empty pack (with no
    retained, partial, or dynamically evaluated packs and no length mismatch),
    the expansion now yields zero elements without probing earlier invalid
    non-pack operands, regardless of operand order. Covers function types
    (`void(typename T::X, Ts)...`), `decltype` / expression patterns
    (`decltype(F2<typename T::X, Ts>())...`,
    `decltype(declval<typename T::X>() + declval<Ts>())...`), arrays
    (`F2<typename T::X, Ts>[2]...`), pointers-to-members
    (`F2<int T::X::*, Ts>...`), dependent non-type arguments
    (`F3<I<T::k>, Ts, int>...`), NTTP packs (`F2<typename T::X, I<Ns>>...`),
    `I<sizeof(Ts)>`, fold-expressions (`(0 + ... + sizeof(F2<typename T::X, Ts>))`),
    base lists, mem-initializers, using-declarator packs, function parameter
    packs, and template template parameter packs.
  - When two substituted unexpanded packs in a pattern have mismatched lengths,
    the length mismatch is diagnosed before substituting an invalid non-pack
    operand, matching clang and GCC.
  - Skipped empty pack expansions advance `written_used` and mark all skipped
    dependent written references as `NotReached` under `SuspendKind::EmptySweep`
    so substitution-key completeness accounting stays at `unaccounted == 0`
    across both operand orders. No PCH/BMI format change.

### Fixed (WP-4380)

- Function template partial ordering with dependent `noexcept` (`WP-4380`):
  - `Sema::mark_used_type` now traverses `TypeView::Function` exception
    specifications (`DependentNoexcept`, `NoexceptExpr`, `Dynamic`), so
    template parameters referenced only in a dependent `noexcept(...)` of a
    function-reference, function-pointer, pointer-to-member-function, or
    decayed function parameter type are marked used under
    `[temp.deduct.partial]/12` and cannot remain undeduced during partial
    ordering (fixing false selection instead of ambiguity for
    `void(&)()` vs `void(&)() noexcept(T::v)` and related forms in C++17+).
  - `Sema::deduce_noexcept` now deduces a bare `bool` non-type template
    parameter from a dependent `noexcept(expr)` argument via
    `TemplateArg::profile` (fixing inconsistent deductions during partial
    ordering), rejects non-deduced exception-specification mismatches against
    dependent `noexcept` under `-fclang-compat=22` while matching clang 19
    under `-fclang-compat=19`, and validates non-deduced dependent
    `noexcept(expr)` specifications on dependent function prototypes after
    deduction in `Sema::ordering_dep_noexcept_match`. No PCH/BMI format change.

### Fixed (WP-4390)

- Same-block `extern` variable redeclarations (`WP-4390`):
  - `Sema::act_on_var` now routes repeated `extern` variable declarations in
    the same block through the linkage-redeclaration path rather than the
    local-variable error-only path, chaining them into one redeclaration group
    together with enclosing-namespace and file-scope declarations in both C++
    and C modes.
  - Because every redeclaration now links to the entity's first declaration,
    the second block-scope `extern` emits a `redecl` written-reference row and
    the first declaration stays connected to the entity for downstream
    refactoring tooling; array bounds, thread-local compatibility, and
    type/storage diagnostics now match clang 19 and clang 22, and invalid
    block-scope `extern` declarations no longer shadow earlier valid ones in
    `find_prev_linkage`. No PCH/BMI format change.

### Fixed (WP-4376)

- Weak pointer-to-member-function null comparisons and boolean conversions
  (`kiln_oven`): `Op::MpCmp` now consults `Ast::is_weak` (covering GNU `weak`,
  `weakref`, and clang `weak_import` — and automatically any availability-weak
  members once `Ast::is_weak_imported` expands), failing equality comparisons
  with `Fault::MpWeakCmp` (`"comparison against pointer to weak member '...'
  can only be performed at runtime"`, checked before virtuality) and failing
  `CastKind::MemberPointerToBoolean` quietly (`Fault::Quiet`). Because Oven no
  longer folds weak member-pointer comparisons or conditions, codegen preserves
  runtime null checks (`if (&S::a) s.a();`, `bool b = &S::a != nullptr;`) at
  both `-O0` and `-O2`, matching clang 19 and 22. No PCH/BMI format change.

### Fixed (WP-4398)

- Mangling of nested 1-byte character arrays inside frozen constant objects
  (`WP-4398`): `Mangler::array_or_vector_value` now applies GCC 16.1's unsigned
  raw-byte `STRING_CST` literal spelling (`La255E`/`Lc255E`/`LS<n>_255E` on both
  `-fsigned-char` and `-funsigned-char`) to every 1-byte character array
  (`char`, `signed char`, `unsigned char`, `char8_t`) inside `_ZTA` frozen
  constant objects (`mangle_const_object`, covering `reflect_constant_array`,
  `define_static_array`, and array `define_static_object`) — whether top-level
  or nested inside class/array members, NUL-terminated or not, and `const` or
  non-`const` — while keeping signed `Lan1E`/`Lcn1E` on scalar `signed char`/
  `char` members and keeping C++20 class-NTTP / `TemplateParamObject` mangling
  (`mangle_param_object`) aligned with Clang 19/22. No PCH/BMI format change.

### Fixed (WP-4355, WP-4356)

- Mangling of NUL-terminated 1-byte character constant arrays (`WP-4355`):
  `Mangler::array_or_vector_value` now applies GCC 16.1's `STRING_CST` literal
  spelling (`LS_<u8>E`, unsigned raw byte values on both `-fsigned-char` and
  `-funsigned-char`) to `signed char` and `unsigned char` in addition to `char`
  and `char8_t` for `_ZTA` frozen constant objects (`reflect_constant_array`,
  `define_static_array`), matching GCC 16.1 byte-for-byte.
- Mangling of class-type NTTPs with `const` array members (`WP-4356`):
  `Mangler::array_or_vector_value` now recursively drops cv-qualifiers from
  array element types (`A<N>_<T>`, not `A<N>_K<T>`) for C++20 class NTTP array
  values (`!const_char_lits && !in_mangleable_const`), matching Clang 19 and
  Clang 22 on both `x86_64` and `aarch64` while keeping `A<N>_K<T>` for `_ZTA`
  frozen constant-array objects across all reflection-mangling modes. No
  PCH/BMI format change.

### Fixed (WP-4293)

- Constant-object pointers and references (`PtrBase::Const`, e.g. P3491R3
  `std::define_static_array`, `std::define_static_string`,
  `std::define_static_object`, and `std::meta::reflect_constant_array` +
  `extract`) used as non-type template arguments (or inside class-type NTTPs)
  now mangle distinctly as Itanium C++ ABI `_ZTA <value>` template parameter
  objects with `const` array element types (`A<N>_K<T>`) and `so` subobject
  paths instead of falling back to `XLi0EE`; codegen emits every mangleable
  `PtrBase::Const` object (arrays, strings, and objects) as a `@_ZTA<value>`
  COMDAT `linkonce_odr` global with no `unnamed_addr` (`internal` when
  TU-local), preserving cross-TU pointer identity at both compile time and run
  time; and `reflect_constant_array` / `reflect_constant_string` reflection
  literals match GCC 16.1's `LDmvr<len>_ZTA...E` spelling byte-for-byte. No
  PCH/BMI format change.

### Fixed (WP-4327)

- Wrong code at `-std=c++26`: the default member initializers of an anonymous
  struct member of a union (`union { struct { float x = 1, y = 2; }; float v[2]; }`,
  at namespace or class scope) were dropped, so default initialization left
  `x` and `y` uninitialized (zero for a static). The P3074R7 trivial-union
  rules treated the anonymous struct as a variant member the union's default
  constructor does not initialize and made that constructor trivial. An
  anonymous struct whose members have default member initializers now keeps
  the union's default constructor non-trivial, and its default constructor and
  destructor count as before C++26 (a non-trivial destructor deletes the
  union's, [class.dtor]/7.2.2), in code generation and constant evaluation,
  as clang and GCC do. An anonymous struct without them still follows P3074.

### Fixed (WP-4274)

- A substitution failure in a compound requirement's return-type
  constraint produces a `false` requires-expression that can match a
  partial specialization's Boolean template argument.

### Fixed (WP-4399)

- Module producers in written-reference tests now run the declarative
  verifier with declaration extents. A dependent class friend with a
  `template` disambiguator records its written name as an elaborated row
  owned by the friend declaration.

### Fixed (WP-4391)

- Written-reference conformance tests now enable declaration extents and
  run the declarative-row verifier. A rejected explicit instantiation of
  a class template keeps its own extent and written name when lookup
  identified the specialization.
- An elaborated type specifier that redeclares a tag previously introduced
  by a hidden friend records the new declaration as its written owner.

### Fixed (WP-4262)

- Repeated type-alias declarations now record their redeclaration names
  and owners, as repeated typedefs do. With declaration extents enabled,
  written-reference verification checks unqualified redeclaration rows
  and their owners against the redeclaration chains and written name
  locations. Written-reference rollback skips scanning declarative owner
  links when the surviving entries and declarations keep them all.

### Fixed (WP-4403)

- Emit constant-initialized variables whose initializers consume reflection
  sequences, including comparisons and sequence sizes. Diagnose non-`constexpr`
  variables initialized to consteval-only values.

### Fixed (WP-4170, WP-4171)

- Fixed enumerations use the natural alignment of the underlying integer.
  Alignment requested on the enum itself still controls its layout.
- `alignment_of` retains alignment requested by a GNU aligned typedef
  through cv qualifiers, `decltype`, and copies of the reflection value.

### Fixed (WP-4383, WP-4385)

- Class-template partial-specialization requires-clause lambda mangling (`WP-4383`):
  - `Mangler::spec_or_partial_of` in `crates/kiln_abi/src/mangle.rs` now treats
    `ClassTemplatePartialSpecialization` declarations as specializations of
    their primary template with their pattern arguments in `prefix`, `name_in`,
    and `closure_prefix`, so lambdas (and nested classes) in a partial
    specialization's requires-clause mangle with `<template-prefix>
    <template-args>` (`NS_IT_iEUlvE_E`) instead of the bare class name (`N2TS`).
  - `Sema::is_dependent_decl_context` and `Sema::lambda_numbering_context` in
    `crates/kiln_sema/src/lambda/mod.rs` now recognize `partial_spec_info` and
    number class-scope lambdas (such as requires-clauses and `static_assert`s)
    in dependent `CXXRecord` contexts, matching clang 19 and 22 across primary
    templates, partial specializations, nested classes, and explicit
    specializations.
- Injected-class-name unresolved qualifier mangling (`WP-4385`):
  - `Mangler::unresolved_type_or_simple_id` in `crates/kiln_abi/src/mangle/dep.rs`
    now handles `TypeView::InjectedClassName` as a simple-id (the bare record
    name), so `O::template In<int>::Q` in a constraint mangles as
    `sr1O2InIiEE1Q` instead of `sr1OIT_E2InIiEE1Q` while explicit template-ids
    (`O<T>::template In<int>::Q`) keep their template arguments.
  - Added differential mangling probes `tests/mangle/lambda_partial_spec_requires.cpp`
    and `tests/mangle/injected_class_unresolved_qualifier.cpp`. No PCH/BMI format change.

### Fixed (WP-4396, WP-4397)

- Block-scope `extern thread_local` / `extern _Thread_local` (`WP-4396`):
  - `Ast::is_static_local` (and the AST name dumper's `is_static_local`) no
    longer classify block-scope `extern thread_local` / `extern _Thread_local`
    variables as static locals; only block-scope `static` and storage-class-less
    `thread_local` / `_Thread_local` declarations (`VarStorage::None`) are
    static locals, so block-scope `extern thread_local` now references the
    namespace/file-scope TLS global instead of emitting a private
    zero-initialized local TLS definition.
  - `Cg::emit_decl_ref` now dispatches TLS address emission on
    `is_static_local(ast, d)` rather than `is_local(ast, d)` so block-scope
    `extern thread_local` uses `tls_var_addr` (invoking `_ZTW` wrappers for
    dynamically initialized, external-only, or reference TLS variables, and
    `@llvm.threadlocal.address` for constant-initialized or C `_Thread_local`
    variables), and `Cg::is_no_destroy` / `Cg::auto_init_mode` exclude
    block-scope `extern` variables from automatic-local handling.
- Named-module attachment of block-scope `extern` (`WP-4397`):
  - Itanium mangling (`Mangler::module_prefix` and `Vis::is_unique_external`)
    and AST linkage queries (`compute_decl_linkage`,
    `var_declared_linkage_for_closure`) now treat block-scope `extern`
    declarations alongside file-context declarations, preserving named-module
    attachment (`W<len><mod>`) when a block-scope `extern` variable or function
    precedes its namespace-scope declaration (exported or module-linkage, in
    primary interfaces, interface partitions, and internal partitions), while
    keeping global-module-fragment, `extern "C"`, `extern "C++"`, and
    internal-linkage entities unprefixed.
  - Module visibility and `[basic.link]/11` redeclaration checks
    (`Ast::entity_is_exported`, `Sema::module_check_links`) diagnose
    module-attachment mismatches on block-scope `extern` declarations across the
    global module fragment and module purview and ensure a block-scope `extern`
    inside an exported function body does not export a later non-exported
    namespace-scope declaration.
  - BMI declaration images (`Writer::redecl_prev`) skip omitted block-scope
    `extern` declarations from non-inlined function bodies of the same unit when
    recording a namespace-scope redeclaration. No PCH/BMI format change.

### Changed (WP-4416)

- CI: a pull request now runs only a quick lane (`.github/workflows/quick.yml`:
  lints on both architectures, `guard` and `unit xtask` on aarch64). The full
  fan-out in `ci.yml`, which produces the required checks `check` and
  `check-x86_64`, runs on pushes to `main` and to `land/**` branches; a pull
  request is gated by pushing its head commit to a `land/...` branch.

### Fixed (WP-4386)

- Hidden friend template requires-clauses naming enclosing classes (`WP-4386`):
  - `Substituter::friend_function_template` no longer eagerly substitutes a
    friend function template's associated constraints while the enclosing class
    is still being instantiated (`[temp.friend]`, `[temp.constr.decl]`).
    Instead, `Sema::constraints_name_enclosing` determines whether constraints
    depend on an enclosing template parameter or enclosing templated class
    (such as `sizeof(In)`, `sizeof(typename OutF::In)`, `sizeof(S)`,
    `offsetof(In, y)`, type-constraints, lambda captures/template heads/default
    arguments/bodies, `UnresolvedLookupExpr` qualifiers, and trailing
    requires-clauses, preserving `-fclang-compat>=22` typedef-qualifier rules
    from WP-4351) via a pure linear read-only AST walk without evaluating or instantiating them, and `Sema::ensure_friend_cmp_constraints`
    lazily substitutes non-enclosing constraints only when redeclaration
    matching actually encounters a prior candidate with non-identical
    constraints.
  - Matching clang 19 and clang 22, non-defining friend function templates
    whose constraints reference an enclosing templated class or written
    enclosing qualifier are diagnosed at class definition time, while defining
    hidden friends defer constraint checking to use and preserve exact clang 19
    and clang 22 Itanium mangling (`F` prefix and class prefix).
  - Bumps PCH snapshot format version to 249 (transient `Sema::pending_friend_cmp`
    changes `SCHEMA_HASH`); no BMI capsule or BMI image format change.

### Fixed (WP-4350, WP-4351)

- Lambda mangling in member requires-clauses (`WP-4350`):
  - `Sema::lambda_numbering_context` now includes
    `self.is_dependent_decl_context(ctx)` alongside
    `in_non_alias_instantiation()` for namespace/class contexts (matching clang
    `getCurrentMangleNumberContext`'s `Normal` rule), so lambdas written in a
    member function's requires-clause (or `static_assert`) inside a class
    template receive class mangling numbers (`UlvE_`) rather than `$_N`,
    matching clang 19 and 22.
- Constrained friend templates naming enclosing-class members (`WP-4351`):
  - Constrained friend templates whose constraints only refer to non-dependent
    enclosing-class members (syntactic qualifiers on resolved `DeclRefExpr` /
    `TypeView::Elaborated` typedef/using aliases) mangle at namespace scope
    under `-fclang-compat>=22` (matching clang 22), while dependent member
    typedefs (`using TyT = T;`) remain enclosing-dependent and compat 19
    preserves clang 19 mangling. No PCH/BMI format change.

### Fixed (WP-4255, WP-4256)

- Partial-specialization template template parameter checks (`WP-4255`):
  - `check_deduced_template_template_args` in `deduce_partial` now runs inside
    the `PartialMatch` key scope rather than before `key_scope_open`.
  - Dependent non-type parameter types of a partial specialization's own
    template template parameters (`ttp_nttp_type`, `ttp22_nttp_type`) no longer
    override `spec_key` during `PartialSpecDeduction`, substitute under
    `WrittenScope::Before` so repeated types resolve their exact occurrences,
    and walk through `PartialOrderingTtp` frames into the owning `PartialMatch`
    key scope (while keeping foreign template template parameters isolated).
    This eliminates leaked template-level `spec=` rows on matching and
    non-matching partial specializations, drops `ttp-head` `unaccounted` to 0,
    and preserves identical `specs()` with keys on and keys off.
- Dependent field designators (`WP-4256`):
  - Field designators (`RefRole::Designator`) resolved during template
    instantiation now record keyed `SubstRef` rows in partial-specialization
    matching (`unaccounted == 0`) and `SpecRef` rows in ordinary template
    instantiations (including nested, C99 nested, anonymous-member, and
    overload-selected designators), `SUBST_DEPENDENT` rows when still dependent
    (such as inside generic lambdas), `NotReached` marks in empty pack
    expansions, SFINAE key-scope poisoning or `(unresolved)` rows on failure,
    and `SpecMiss` backstops when the pattern entry is absent.
  - BMI declaration-image import repopulates the transient `designators` map
    from imported `REF_DEPENDENT` `RefRole::Designator` entries so post-import
    instantiations match replay bit-for-bit. No PCH/BMI format change.

### Fixed (WP-4259)

- Exact-path edited re-run (`kiln_driver::exact_path`): classify
  `Event::PragmaUnused` as `PragmaExactClass::Ordered`, add
  `OrderedPragmaKind::Unused` (`"unused"`), and record `#pragma unused(...)`
  in `Parser::ordered_pragmas` whenever any target does not resolve to a
  parameter or non-`extern` function-local declaration (including all
  namespace-scope pragmas and in-function / inline-member-body /
  lambda-initializer pragmas referencing namespace-scope, block-scope
  `extern`, or undeclared names), while leaving in-function pragmas whose
  targets all resolve to parameters or non-`extern` function-local
  declarations unrecorded so they do not refuse unrelated namespace-scope
  moves. Refuses moves that cross an `ORDERED` pragma, contain one inside the
  moved declaration, or declare a target named by one with
  `InvalidMoveReason::OrderedPragmaConflict`. Updated stale `optimize_off` /
  `Frame` / ambient-list / ordered-pragma docs in `crates/kiln_sema/src/modules/mod.rs`,
  `spec/parse.md`, `spec/ast.md`, and `spec/driver.md`. No PCH/BMI format change.

### Fixed (WP-4307)

- An attribute kiln accepts and drops because it only feeds clang
  analyses (the thread-safety, Objective-C, Swift, OpenCL, ownership and
  similar attributes) now gets clang's diagnostics when it is written on
  something it does not apply to: "'X' attribute only applies to ..."
  (an error where clang gives one, such as `objc_ownership` or
  `type_tag_for_datatype` on a function), "cannot be applied to a
  declaration / a statement / types", "attribute ignored", for every
  spelling, as clang 19 or 22 gives them. The cases that depend on the
  declaration's type or the arguments are listed in
  `docs/status/attr-subjects.tsv`.
- PCH snapshot format bumped.

### Fixed (WP-4308)

- GNU `error("msg")` / `warning("msg")` (and `[[gnu::error]]` /
  `[[gnu::warning]]`) are no longer accepted and dropped. They stay on the
  function declaration as clang's `ErrorAttr` (spelling and message, shown
  by `-fdump-ast`, carried by PCH snapshots and module images), are
  inherited by redeclarations, and lower to `"dontcall-error"` /
  `"dontcall-warn"` on the function as clang does, with `!srcloc` on each
  call. A call that survives to the back end now fails the compile (or
  warns); an uncalled declaration, `sizeof`, or a discarded `if constexpr`
  branch does not.
- clang's checks: only functions (`'error' attribute only applies to
  functions`, a `-Wignored-attributes` warning in a type position), a
  string literal first, exactly one argument, conflicting spellings,
  a different message (`-Wignored-attributes`), and one added by a
  redeclaration (`does not appear on the first declaration`).
- PCH snapshot format bumped.

### Fixed (WP-4286)

- Memoized constant-value and reflection walks (`ConstValueId` and
  `ReflectionId` with cycle-safe `Memo<T>` / `saw_cycle`) in
  `kiln_ast::linkage` (`LinkageWalk::value_linkage`, `TuLocalWalk::value`,
  `reflection_linkage`, and `TuLocalWalk::reflection`) and in
  `kiln_abi::mangle::Vis` (sharing `DeclId`, `ConstValueId`, and
  `ReflectionId` memo tables across `is_internal_symbol`,
  `has_internal_linkage`, `Vis::value`, and `Vis::reflection`),
  fixing exponential `2^depth` blowup on shared constant-relocation DAGs such
  as chained `reflect_constant_array` or `TemplateParamObject` pointers.
  No PCH/BMI format change.

### Fixed (WP-4300)

- Allow qualified lookup inside a reachable enumeration (`Sema::lookup_qualified_walk`
  and `Sema::lookup_in_dn` for `DeclKind::Enum`) to find all enumerators of
  the enumeration regardless of global-module-fragment ownership
  (`[module.reach]/5`), fixing `"no member named"` errors in importers across
  BMI kind 1, BMI kind 2, and BMI declaration image (`--bmi-image`) for
  `export using ::En;` (`En::ea`), scoped enums (`Sc::sa`), `typedef enum { ... } E;`
  (`E::ea`), `using U = enum { ... };` (`U::ua`), and aliases to named enums
  (`EnAlias::ea`).
- Make unscoped enumerators visible to unqualified and namespace-qualified
  lookup (`ea`, `::ea`, `N::ea`) in a namespace `ns` when `ns` holds a visible
  `UsingShadow` targeting that enumeration (`Ast::is_exported_unscoped_enumerator_in_edges`
  in `walk_ns_qualified`, `Sema::lookup_in_dn`, and `Sema::lookup_name_walk`),
  matching clang 22 and GCC while keeping plain enumerators hidden when only a
  typedef/alias is exported or when the `export using` targets a different
  namespace. No PCH/BMI format change.

### Fixed (WP-4254)

- A partial-specialization match completing through a `false`
  `requires`-expression in its template arguments now commits its
  `PartialMatch` substitution key and records `(unresolved)` keyed rows
  carrying `REF_UNRESOLVED` (qualifying for §18.14.11 close accounting)
  for failing names (including failing middle nested-name-specifier
  components such as `T::Nope::Deeper`, `T::template Miss<int>::type`,
  `T::Nope::v`, and `T::template Miss<int>::v`) inside requirements (and
  requires-parameters / nested requirements) instead of poisoning the key
  scope, leaving unreached subsequent requirements rowless and avoiding
  spurious rows during pack-expansion probes. Return-type-requirement
  type-constraint arguments substitute under a `RequirementInstantiation`
  SFINAE frame so non-name failures (`void&`, `int&*`) commit their keys
  without poisoning while unrecorded name failures still poison. Empty-pack
  fold sweeps (`EmptySweep`) with nested `requires`-expressions stay inside
  the discarded-trial exemption (no spurious `spec-miss` with keys on). With
  `-fkiln-written-ref-keys` off, names inside requirements in
  partial-specialization template arguments likewise fall under the
  `PartialSpecDeductionWithoutKeys` exemption (no `spec-miss`), keeping
  `specs()` identical with keys on and off. Requirement sites that fail
  without recording their bound qualifier prefix or failing name — or with
  an unsubstituted qualifier prefix — explicitly poison the enclosing key
  scope (skipped during pack-expansion probes) so no incomplete key is
  committed, while requirements that fail after all names resolve still
  commit their keys (`spec/ast.md` §18.14.2–§18.14.3, §18.14.11; `PCH: NO,
  BMI capsule: NO, BMI image: NO`).

### Added (WP-4306)

- clang's `availability` attribute is implemented for every declaration
  kind clang accepts (functions, variables, fields, types, enumerators,
  namespaces, templates) and in each of its spellings
  (`__attribute__((availability))`, `__availability__`,
  `[[clang::availability]]`, `[[_Clang::availability]]`, `#pragma clang
  attribute`), instead of being ignored. The platform and the API level
  come from a `*-linux-android<N>` target; a use of an unavailable,
  obsoleted or (with `strict`) not yet introduced declaration is an error
  and a deprecated one a warning, with clang's messages and notes;
  `message=`/`replacement=` are shown, redeclarations merge and inherit
  the attribute (with clang's `-Wavailability` warnings), and unavailable
  or deprecated contexts suppress uses as in clang. The bionic-style
  `__availability__(android, strict, introduced=N)` is an error before
  level N, as in clang; without `strict`, a function or variable
  introduced after the target's level is a weak import as in clang (the
  NDK's weak-symbol mode): a declaration the unit does not define (a
  specialization under `extern template` whose body clang would not have
  instantiated included) is an `extern_weak` reference, `&f != nullptr`
  is not a constant expression and `if (&f)` stays a run-time test. A class template's attribute applies to a specialization
  once it is instantiated (`TU<char> *p` is accepted); clang 22's
  diagnostic at the point of instantiation is followed under
  `-fclang-compat=22`, not under 19. WP-4305's interim error for
  namespaces is removed. The attribute survives precompiled headers
  (snapshot format 246) and module declaration images (IMAGE_VERSION
  137).
  Diagnostics about a `[[clang::availability(...)]]` attribute point at
  its name, as clang's do.

### Fixed (WP-4305)

- An `availability` attribute that names the target's platform (Android
  for a `*-linux-android*` target) on a namespace definition, in any
  spelling clang accepts (`__attribute__((availability))`,
  `__attribute__((__availability__))`, `[[clang::availability]]`,
  `[[clang::__availability__]]`, before or after the name), or applied
  to namespaces by `#pragma clang attribute`, is an error ("'availability'
  attribute on a namespace is not supported yet") instead of being
  silently ignored, so a unit clang may reject for a use of an
  unavailable, obsoleted or deprecated namespace is never accepted. This
  is interim until the attribute is implemented (WP-4306). An
  `availability` attribute for another platform, or on a GNU/Linux
  target, stays ignored, as clang ignores it; availability on functions,
  variables and types is unchanged.

### Added (WP-4311)

- Added importer-first and module-first dynamic initialization execution coverage (`modules_bmi::wp4311_importer_first_standard_init_order`) across `--bmi-kind=1`, `--bmi-kind=2`, and `--bmi-kind=2 -fkiln-bmi-image`, pinning `[basic.start.dynamic]/3` guarantees that imported inline variables initialize ahead of the importer's ordered variables (including when read through non-inline module functions or non-inline class-member definitions, across chained inline variable initializers `a2`/`b2`, and alongside imported variable-template specializations and discarded/unevaluated references). No PCH/BMI format change.

### Fixed (WP-4239)

- Named-module Itanium mangling now omits the `W<module>` prefix for unnamed namespace-scope structs, unions, and enums without a typedef name for linkage, anonymous-namespace tags, and `internal_linkage` class-template specializations (while keeping `W<module>` on typedef-named unnamed tags, template-template arguments, and externally visible class templates instantiated with unnamed/internal arguments), matching clang 19 and 22.
- Deferred dynamic global variable initializers in named module units now share the `DeferredDeclsToEmit` (`to_emit`) worklist with deferred `static`, inline, and template functions (for all named module units under `-fclang-compat=22` and for module implementation units under `-fclang-compat=19`), fixing `$_N` lambda ordinal divergence when `static` functions with lambdas are interleaved with global/static variable initializers.
- `Cg::init_priority` now matches clang 19 and 22 across non-template redeclarations, non-member variable templates (taking `init_priority` from the pattern's first declaration, while explicit specializations follow their own redeclaration chain), member variable templates, and static data members of class templates (taking the pattern chain latest-first before the instantiation's copied in-class attribute, while explicit specializations follow their own redeclaration chain), placing prioritized variable-template initializers inside `_ZGIW<module>` ahead of ordered initializers while comdat inline-variable and variable-template entries continue to precede `_ZGIW<module>` in `@llvm.global_ctors`. No PCH/BMI format change.

### Fixed (WP-4303)

- Mangle bare injected-class-name qualifiers (`TypeView::InjectedClassName`,
  e.g. `C::value`, `C::In::Q`, `C::E::e1`, `C::template M<T>::v`) as the bare
  class name `1C` matching clang 19 and clang 22 (`unresolved_type_or_simple_id`),
  while preserving explicit template-id qualifiers (`C<T>::`, `1CIT_E`),
  typedef qualifiers (`Self::`), and `decltype(...)` qualifiers through
  `Sema::unknown_specialization_nns`.
- Mangle `DeclRefExpr`s qualified by an unentered dependent member class or
  enumeration (`In::Q`, `C::In::Q`, `C::E::e1`, `Outer::OIn::oq`) as
  unresolved names (`sr...`), mangle canonical current-instantiation
  `DependentIdentifier` template arguments as `sr<name>E`, mark
  `DependentTemplateSpecialization` nested-name components as dependent
  contexts in `act_on_nested_name_template_id` (only when the template is not
  already a dependent context) so `C::template M<T>::v` resolves through the
  dependent base instead of the enclosing class, and skip Sema's transient
  unlinked `decltype_scope_marker()` alias in the BMI declaration image writer
  so named modules using `decltype(e)::name`, `C::template M<T>::`, or other
  dependent-scope qualifiers emit declaration images instead of falling back to
  replay (`PCH: NO, BMI capsule: NO, BMI image: NO`).

### Fixed (WP-4313)

- Key per-expansion written-reference `SpecRef` rows of an expansion statement
  (`template for`, [stmt.expand]) inside a non-template function (including
  non-generic lambdas and explicit specializations) to the enclosing function
  via `WrittenRefs::set_spec_key` during `Substituter::expansion_element`
  (`spec/ast.md` §18.9.2), eliminating false `spec-miss` on `(translation unit)`
  and recording real per-iteration operator, call, member, and dependent-type
  resolutions with keys-on/keys-off `specs()` parity and PCH/BMI round-trip
  carriage while keeping nested template, concept, partial-specialization, and
  generic-lambda keys isolated. Token-less rows inside non-template expansion
  bodies now record in the per-specialization table keyed to the enclosing
  function, while a non-template coroutine's implicit initial/final suspend
  rows remain in the main table regardless of whether the first `co_await`
  appears inside or before the expansion. No PCH/BMI format change.

### Fixed (WP-4294)

- Track ephemeral pointer dependencies across `kiln_oven` thaw waves
  (`resolve_global`, `resolve_let`, `thaw`, and `thaw_ptr_raw`) so a static
  global, template parameter object, lifetime-extended temporary, or thawed
  constant that observes a `GState::Bound` stack object under construction, a
  `flags::RESOLVING` placeholder, or a forward-declared provisional global is
  marked provisional (invalidated on `unbind_object` / `end_outermost` /
  `begin_outermost`, reusing `Global.slot` outside trials without leaking
  static storage, and marking `Op::GlobalAddr` impure so `Memo` never caches
  provisional pointers). Fixes rejects-valid `"pointer to temporary"` and
  stale-address failures on mutually recursive and forward-declared
  `extern const` / `constexpr` class-type and pointer non-type template
  arguments (`extern const N m1, m2; constexpr N m1{&m2}; constexpr N m2{&m1}; A<m1>`).
  No PCH/BMI format change.

### Added (WP-4245)

- Substitution-key completeness accounts, stage 1 (`spec/ast.md` §18.14.11):
  - Parse-time entry-id `RegionSpan` tables (`Args`, `NttpType`, `TtpParams`,
    `AliasType`, `DefaultArg`, `Constraint`) recorded only when
    `-fkiln-written-ref-keys` is enabled (zero cost and `subst_mem() == (0, 0)`
    when off), with `WrittenRefs::subst_region`, `subst_region_spans`, and
    rollback truncation of regions, `outer_bound`, and zero-row keys whose
    region lost an entry.
  - Per-key saturating `u16` `unaccounted` count in `SubstKey` (keeping
    `size_of::<SubstKey>() == 24`, with `0xFFFF` = no account via
    `SubstKey::unaccounted()`), multi-reach counting so a silent second
    element in a pack expansion (`typename Ts::X...`) cannot read as bound,
    `EmptySweep` not-reached marking, pack-probe truncation in
    `expand_pattern_impl`, key-scoped misses, persisted explicit delegation
    records (`SubstDelegation`) with `linked-trivial` classification, and
    explicit member-partial `OuterBoundEntry { entry, spec }` records naming
    the enclosing class specialization `DeclId`.
  - Updated `keys` dump format (`unaccounted=<k>` / `unaccounted=?`, optional
    `foreign=<f>`), PCH snapshot `FORMAT_VERSION` 242 and BMI `IMAGE_VERSION`
    135 carriage with contiguity and structural validation, differential
    verifier checks 1–3 under `KILN_VERIFY_WRITTEN_REFS=1`, hidden driver flag
    `-fkiln-dump-written-ref-census`, and `cargo xtask written-refs census`
    with tracked baselines under `tests/written_refs_census/`.
### Fixed (WP-4133, WP-4196, WP-4197, WP-4198)

- Index explicit and partial specializations of class templates and member class
  templates incrementally in `ClassifyMemo::template_spec_members` (O(1)
  amortized, zero PCH/BMI schema change), deferring to real specialization
  scope annotation when a primary template and specialization disagree on
  whether a member is a template, type, or value (`P<1+2>::Regular::New < 3 > c`,
  `W<0+1>::template X<1+1>::name`, `X<1+1>::name`, CWG 727 class-scope
  specializations, member alias templates, and nested member classes), and allow
  extending already-annotated scopes for multi-level nested specializations
  (WP-4133, WP-4197).
- Pre-annotate unresolved non-dependent specialization and `decltype(e)::`
  scopes in `new (...)` parenthesized type-id vs placement-new disambiguation
  (`Parser::paren_is_type_id`), handling both directions (`new
  (O<1+1>::Regular::name)(6)` and `new (O<1+1>::Regular::name) int(6)`),
  pointer/const/template-id new-types, `decltype(e)::name`, and nested
  functional-cast placement arguments via tentative type-id disambiguation
  (WP-4196).
- Treat failed pre-annotated scopes as ambiguous rather than fatal errors in
  tentative parameter-clause disambiguation so trailing tokens (`, 1`, `+ 1`,
  `* 2`) still resolve direct-initialization (`S a(Inc<0+1>::x, 1);`), and
  suppress spurious follow-on `"excess elements in scalar initializer"` and
  ambiguous `operator new` errors on error-typed operands, matching Clang's
  single diagnostic (WP-4198).
### Fixed (WP-4236)

- Written-reference `using-decl` rows (`spec/ast.md` §18.4, §18.16.4, for
  downstream refactoring tooling):
  - `WrittenRefs::route_selected` (and `spec_route_selected` /
    `subst_route_selected`) now marks every found declaration in a complete,
    unambiguous `using-decl` route set selected (`[namespace.udecl]/1`), so
    overload sets split across multiple namespace openings have every
    introduced declaration selected.
  - `using enum [qual::]E;` now records `E`'s name with role `using-decl` and
    claims its qualifier and terminal rows under the `UsingEnum` declaration
    returned by `Ast::shadow_using` for its enumerator shadows.
  - `using a::f, b::g;` produces one `Using` declaration per declarator holding
    its qualifier and `using-decl` rows, with `specs()` identical across key
    modes and full PCH snapshot round-trip. No PCH/BMI format change.

### Fixed (WP-4244)

- Eliminated exponential (`O(2^k)`) compile-time blowup in `kiln_abi::mangle`
  linkage queries on deeply nested local classes (`C1::f -> C2::f -> ... -> Ck::f`):
  `has_internal_linkage` now delegates enclosing-record visibility once to
  `Vis::tag` instead of redundantly walking the enclosing context loop, and
  `is_internal_symbol`, `has_internal_linkage`, `is_unique_external`, and
  `Vis::tag` share per-query memoization tables in `Vis` (depth 32–64 drops
  from >9.5 min to ~0.03–0.12 s in a debug build). No PCH/BMI format change.

### Fixed (WP-4237)

- Alias-declarations naming an unnamed class, union, or enumeration
  (`using L = struct { ... };`, `using E = enum { ... };`, `[dcl.typedef]/9`)
  now record `typedef_for_anon` on the unnamed tag, emit the declared tag in
  block `DeclStmt`s ahead of the `TypeAlias`, and propagate `typedef_for_anon`
  through template instantiation (matching `typedef` and clang 19/22):
  - Namespace-scope and class-scope alias-named unnamed tags now get external
    linkage and emit their out-of-line members (`_ZN1L1gEv`, `_ZN1L1sEv`,
    `_ZN5Outer1M1gEv`) while cv-qualified, pointer/reference/array, named-tag,
    and second-alias forms preserve `[dcl.typedef]/9` rules.
  - Named modules emit external/module-linkage symbols (`_ZW1m2t7S_2AS`,
    `_ZNW1m2AS1gEv`, `_ZW1m2t8S_2AE`, `_ZW1m2t9S_2MS`), omit `W<module>` on
    no-linkage unnamed namespace-scope tags without `typedef_for_anon`, and
    round-trip across all three BMI modes (`kind=1`, `kind=2`,
    `kind=2 --bmi-image`) and PCH.
  - Fixed instantiation ICEs (`member '' of 'mf' was not instantiated` /
    `no member named ''`) for local alias-named classes and enums inside member
    functions of class templates and member function templates.
  - Un-xfailed `tests/conformance/temp.deduct/alias-anon-local-class-mangle-ir.cpp`
    and added `tests/mangle/alias_anon_tag.cpp` and `dcl.typedef/` run/PCH
    tests. No PCH/BMI format change.

### Fixed (WP-4222)

- Out-of-line member definitions of class templates now rebuild leading return,
  static-member, and `decltype`/NTTP types and qualifiers through concrete
  template-ids over current-instantiation members (`W<typename C<T>::type>::it`,
  `W<typename C<T>::type>::V`), aliases of non-dependent base members
  (`C<T>::In2::type`, `C<T>::In2::Q`), base enumerations (`C<T>::E::e1`,
  `C<T>::F::f1`), concrete base member templates (`C<T>::template Tm<int>::type`,
  `::Q`), and nested class templates (`O<T>::template C<U>::In::type`,
  `::Own::type`), while deferring lookups into unentered dependent member
  classes and enumerations (`[temp.dep.type]/1`) so forward-declared nested
  classes match consistently across in-class and out-of-line declarations;
  every written name records an accurate definition-time or specialization row
  with zero `SpecMiss`es and identical `specs()` in both key modes. No PCH/BMI
  format change.

### Fixed (WP-4235)

- Pinned redeclaration `lexical_ctx`, `prev`, `enclosing_namespace`, and
  `Route::found` invariants for qualified out-of-line redeclarations/definitions
  (functions, variables, classes, opaque enums, and templates of each), friend
  declarations, block-scope function / `extern` variable declarations, and
  reopened namespaces (`spec/ast.md` §4.4, §18.16.4; unit tests `wp4235_*` in
  `crates/kiln_parse/tests/written_refs/namespace_routes.rs`).
- Fixed qualified out-of-line redeclarations/definitions targeting entities
  inside an inline namespace: variables and variable templates (`L::iv`,
  `L::tv`) now take the inline namespace `v1` as `Decl::ctx()` (matching
  functions and clang), while tag kinds (`L::S`, `L::TC`, `L::E`) keep the
  written outer namespace `L` as `Decl::ctx()` to match clang's ABI and derive
  `Ast::enclosing_namespace` and inline-namespace lookup route steps from the
  entity's first declaration.
- Fixed qualified namespace route recording for redeclared variable template-ids
  (`legacy::tv<int>` / `a::atv<int>` / `L::itv<int>`):
  `Sema::written_lookup_provenance` now matches non-shadow
  `DeclRefExtra::found_decl` against redeclarations of the same entity so
  qualified routes stay `Complete` and report the latest visible
  redeclaration. No PCH/BMI format change.

### Fixed (WP-4263 Stage 1)

- **WP-4263 (Stage 1):** In functions whose local types have no external linkage, a plain unnamed local class no longer shifts the mangling numbers of typedef-named local classes (`1A_0` -> `1A`, matching clang), alongside the AST/mangler suppression plumbing for Stage 2. Bumps PCH snapshot `FORMAT_VERSION` `242 -> 243` (no BMI capsule or BMI image format change).

### Fixed (WP-4216, WP-4234)

- **WP-4216** (`[expr.unary.noexcept]`, `[expr.call]`): `Sema::can_throw` and
  `Sema::resolve_operand_exc_specs` now descend into `CXXDefaultArgExpr`
  (`Ast::default_arg_expr`) and `CXXDefaultInitExpr` (`Ast::default_init_expr`),
  so `noexcept(expr)` accounts for potentially-throwing default arguments
  (including conversions, temporaries, destructors of default-argument
  temporaries, `__LINE__`-dependent default arguments, nested default
  arguments, and default member initializers) (`spec/sema.md`,
  `tests/conformance/expr.unary.noexcept/default-arg-throws.cpp`).
- **WP-4234a** (`[except.spec]/13`, `[temp.friend]/1`): `declare_friend_spec`,
  `instantiate_friend_spec`, and `declare_member_template_spec_friend` now
  resolve a specialization's pending exception specification before befriending
  it even when the friend declarator's own `noexcept(...)` is late-parsed,
  `act_on_friend_exception_spec` compares the replayed specification at the end
  of the class, and `check_member_access` matches `delayed_access_depth`
  against `access_start()` so an outer declaration's delay point never swallows
  access checks inside a template instantiation (`spec/sema-templates.md`,
  `tests/conformance/temp.friend/friend-spec-late-noexcept-access.cpp`).
- **WP-4234b** (`[class.mem.general]/7`, `[except.spec]/5`): qualified friend
  declarations inside a class body now delay parenthesized `noexcept(...)` /
  `throw(...)` to the befriending class's complete-class context (re-entering a
  namespace qualifier's scope for `[basic.lookup.unqual]/6` lookup while
  keeping `ctx` on the class), and `check_delayed_exc_equiv` resolves a
  previous declaration's uninstantiated exception specification once the
  delayed specification is replayed after friendship has been granted,
  eliminating spurious access errors on befriended member functions and their
  friend declarators (`spec/sema-templates.md`,
  `tests/conformance/temp.friend/qualified-friend-member-late-noexcept-access.cpp`).
- **WP-4234c** (`[dcl.type.auto.deduct]/2`, `[expr.prim.lambda.closure]`):
  lambdas with constrained deduced trailing return types (`-> C auto`,
  `-> C decltype(auto)`) now record their `Declarator::trailing_constraint`
  location in `inst.concepts.placeholder_locs` (and preserve it through
  `Substituter::lambda_declarator`), so `"deduced type ... does not satisfy"`
  points at the type-constraint rather than at `[` (`spec/sema-lambda.md`,
  `tests/conformance/dcl.spec.auto/lambda-constrained-deduced-return-loc.cpp`).
- No PCH/BMI format change.

### Added (WP-4290)

- Written references record transparent `QualStep::AnonRecord(DeclId)` route
  steps (dumped as `anon:union@<l:c>` / `anon:struct@<l:c>`) with `Route::found`
  pointing to the member `Field` for both qualified and unqualified lookups of
  namespace-scope anonymous-union members, including nested anonymous
  structs/unions, non-static anonymous unions in unnamed namespaces, inline
  namespaces, and using-directives (`spec/ast.md` §18.16.4; class-scope and
  block-scope anonymous-union lookups remain `RouteState::NotInScope`).
- BMI declaration images now carry namespace-scope anonymous unions and
  `QualStep::AnonRecord` route steps alongside PCH snapshots (`PCH: YES` —
  `FORMAT_VERSION 244 -> 245`;
  `BMI capsule: NO`; `BMI image: YES` — `IMAGE_VERSION 135 -> 136`).

### Fixed (WP-4292)

- Itanium mangling of type references, vtables (`_ZTV`), VTTs (`_ZTT`),
  construction vtables (`_ZTC`), RTTI (`_ZTI`/`_ZTS`), thunks, pointer-to-member
  types, template arguments, ABI substitutions, and LLVM IR named record types
  for out-of-line definitions of non-template tags (`struct`/`union`/`enum`)
  declared inside inline namespaces now uses the definition's enclosing
  namespace (`L::C` -> `N1L1CE`, `%"struct.L::C"`) while forward-declared-only
  tags and class templates and their specializations (implicit, explicit, and
  partial) keep the inline namespace (`N1L2v1...E`), matching `clang++-19` and
  `clang++-22`. No PCH/BMI format change.

### Fixed (WP-4225)

- Instantiating an out-of-line static data member definition applies its
  alignment specifiers and records dependent lookups at the written operands.
### Added (WP-4215)

- Written references expose the declaration behind redeclaration,
  specialization, instantiation and friend target entries.
- Redeclaration entries also cover unqualified function and variable
  declarations and definitions, and class and enum definitions after a
  forward declaration.
### Fixed (WP-4211, WP-4122, WP-4144)

- **WP-4211:** Itanium mangling now encodes both value-dependent (`noexcept(noexcept(T()))` -> `DO nxcvS2__E`) and non-dependent instantiation-dependent (`noexcept(sizeof(void_t<typename T::X>*) > 0)` -> `DO gtstPvLi0EE`) `noexcept(...)` function types while preserving canonical `Nothrow` / throwing type identity, and skips canonicalization and substitution matching for non-dependent instantiation-dependent types (such as `void_t<typename T::X>*` in `Tn Pv LPv0E`) to match clang 19 and 22.
- **WP-4122:** Function-local unnamed classes with a `typedef` name for linkage now share unnamed-tag numbering and local discriminators (`Ut0_`, `1L3_1`) with other unnamed local tags (`tests/mangle/local_anon_multi.cpp`). Template-instantiation suppression (`Ut_` vs `1L`) is split to WP-4263 (`local-anon-class-template-mangle-ir.cpp`, xfail), and alias-named unnamed classes (`using L = struct { ... };`) are tracked in WP-4237 (`alias-anon-local-class-mangle-ir.cpp`, xfail).
- **WP-4144:** Named-module functions and template patterns whose own signature has unique-external/internal linkage (such as private module fragment functions taking anonymous-namespace parameter types) no longer receive a `W<module>` prefix; dynamic global variable initializers in named module units are deferred after top-level declarations under `-fclang-compat=22` so internal `$_N` lambda ordinals match clang 22 (while preserving declaration-order emission matching clang 19 under `-fclang-compat=19`); and `wp4117_mixed_link_with_clang22` logs a visible skip notice when `clang++-22` is unavailable.
### Added (WP-4218, WP-4219, WP-4220, WP-4221)

- Added `Toolchain::clang_driver(&self) -> Option<PathBuf>` returning
  `<llvm>/bin/clang++` of the selected LLVM installation (WP-4219).
- Added `kiln_pp::SearchDirOrigin` (`User`, `CxxStdlib`, `ResourceDir`,
  `System`, `ExternCSystem`) on `SearchDirSpec`, `SearchDir`, and
  `LookupLog::list_origins` (recording the exact origin of each realized search
  directory, including `<resource>/include-clang22` and `<resource>/include` as
  `ResourceDir`; bumps PCH snapshot `FORMAT_VERSION` `240 -> 241`, zero BMI
  schema change; WP-4218).
- Exposed `kiln_driver::search_list(&Args) -> SearchList` sharing `toolchain_of`
  and `pp_cmd::build_search_list` with compile jobs (WP-4220).
- Specified `-E -dM -fclang-compat=N` predefined-macro parity against
  `clang++-N -E -dM` in `spec/driver.md` and pinned it across C++17–C++26
  against `clang++-19` and `clang++-22` (WP-4221).
### Fixed (WP-4224)

- Partial specializations (class and variable templates) and function templates
  with placeholder function-pointer, function-reference, pointer-to-member-function,
  pointer-to-array, and constrained placeholder non-type template parameters
  (such as `auto (*P)(int)`, `auto (C::*P)(int)`, `auto (&P)(int)`,
  `auto (*...Ps)(int)`, `auto (*P)(T)`, `C auto (*P)(int)`, and `noexcept`
  function pointers) now match and partially order properly:
  - `contains_deduced`, `nttp_type_has_placeholder`, and
    `names_dependent_placeholder` now walk every declarator supported by
    `placeholder_step` (including function return types, member pointers, and
    arrays).
  - `deduce_match` enforces `[conv.qual]` and CWG 1584 so cv-qualifiers cannot
    be added inside function return types or below non-`const` multi-level
    pointers and `const auto *`/`const auto C::*` never match function types;
    `deduce_match_exact_exc` (used by `nttp_placeholder_matches`) disables
    the `noexcept`-to-throwing conversion in template-parameter matching so
    placeholder patterns stay consistent with fixed and dependent ones.
  - `deduce_ty` treats undeduced placeholders inside dependent NTTP types
    (such as `auto (*P)(T)` and `auto (C::*P)(A)`) as wildcards validated by
    `nttp_placeholder_matches`; `fixed_nttp_type_mismatch` and `nttp_arg_type`
    preserve declared reference types of synthesized NTTPs and validate
    placeholder NTTPs during function template deduction and partial ordering.
  - Non-bare constrained placeholders (`C auto (*P)(int)`, `C auto *P`,
    `C decltype(auto) P`) check their type-constraint silently against the
    deduced placeholder during matching.
  - `act_on_non_type_template_param` records `begin_loc` so written-reference
    scopes for post-name declarator chunks (`auto (*P)(void_t<typename T::X> *)`)
    attribute `PartialMatch` rows to the parameter's own written tokens.
### Added (WP-3994)

- Tooling clients: unified namespace-qualified lookup core and ambiguity
  classification in `kiln_ast::lookup` (`LookupEdgeProvider`,
  `Ast::walk_ns_qualified` delegating to `ns_lookup::walk_closure`,
  `Ast::filter_lookup`, `Ast::designated_type`,
  `Ast::is_ambiguous_ordinary_lookup`,
  `Ast::is_ambiguous_namespace_scope_lookup`, `Ast::classify_ns_lookup`,
  `Ast::lookup_ns_qualified*`, and C++20 module visibility via
  `Ast::module_visibility` / `Ast::module_visible_redecl`, shared directly
  with `Sema::lookup_qualified_walk`), exact-path edited re-run
  (`kiln_driver::exact_path::run_exact_path` with mandatory
  `ExactPathConfig`), total 1-to-1 old-to-new declaration map
  (`kiln_ast::exact_map::DeclMap` with closed `UnmappedReason` including
  structured `ReferentUnmapped { referent: UnmappedReferent, read: ReferentReadKind }`
  enforcing both identity and value via result-equality `R-equal` across
  `Sema::with_oven<R: EvalAnswer>` (`R-value`), sealed `SealedLayoutCache` +
  traits (`R-layout`), sealed `SealedSatCache` (`R-sat`), stored-value
  comparison, and structural class-layout `R-record`, per-unit
  `unattributed_referent_count`, strict cross-pass injectivity, moved-declaration
  verbatim/signature compatibility checks, inclusion-order disambiguation for
  twice-included unedited headers, and owner-mapped implicit special members,
  deduction guides, lambda closures with Itanium numbering checks, and unique
  TU-scope builtins), and annotated plain
  namespace-qualified lookup on `P'`. Re-parses `P'` under the TU's exact
  configuration through `kiln_source::Overlay`, unconditionally verifies full
  configuration equivalence (expanded `argv`, working directory, resolved
  header-search list, sysroot, `-fmodule-file` map, environment variables,
  predefines, language/target, and semantic parser options;
  `ExactPathError::ConfigMismatch`), enforces position-state equivalence
  (`Ambient` funnel, Rules A-sample/A-equal/A-inert/A-chain, C-pp/C-sema/C-lint,
  S-state, and Rule T with closed `InvalidMoveReason`, `MovedLineFileNote`,
  `KeptLineShift`, and `coordinate_read_count`), refuses PCH flags via
  structured `DiagId` checks (`ExactPathError::PchRefused`), is parallel-safe,
  bounded, and deterministic; bumps PCH snapshot `FORMAT_VERSION` (`241 -> 242`, shared with WP-4245)
  for `Sema::ambient` with zero BMI schema changes (spec/ast.md §4.3.2–§4.3.3,
  spec/driver.md "Exact-path edited re-run", spec/sema.md §8b).

### Fixed (WP-4178)

- Counterfactual namespace and friend views (`FriendView::new`,
  `lookup_in_namespace`, `resolve_ns_path`, `ns_closure`) now treat effective
  `rehome_ns` entries as source-text moves of every non-implicit opening of
  the re-homed namespace (cutting from the original parent and pasting into
  the effective destination, skipping last-entry-wins no-op re-homes),
  applying PP1 (`NotPlainText`), PP2 (`MacroStateDiffers`), and PP3
  (`PositionBuiltin`, covering both preprocessor and compiler position
  builtins including moved `__PRETTY_FUNCTION__` and kept shifted sites) to
  re-home-only views as well as combined views (`spec/ast.md` §4.3.1;
  `PCH: NO, BMI capsule: NO, BMI image: NO`).

### Fixed (WP-4177)

- Refined stationary `__LINE__` and compiler position-builtin checking in
  counterfactual namespace and friend views (`FriendView::new`,
  `lookup_in_namespace`, `resolve_ns_path`, `ns_closure`) so kept sites
  after an edit no longer over-refuse with `NsViewError::PositionBuiltin`
  when provably invariant or harmless:
  - Kept preprocessor (`__LINE__`) and compiler position-builtin hazards
    shielded by an executed `#line` or GNU linemarker directive in the
    hazard's own file instance strictly between the edit (cut end or
    destination's latest eligible paste gap) and the hazard's start are now
    accepted (`#line` before an edit, `#line __LINE__`, conditional `#line`
    skipped in another header inclusion, and destination gaps straddling
    `#line` remain refused).
  - Kept plain (non-preprocessing) `__LINE__` uses inside verified safe
    function bodies (braced, non-`constexpr`, non-`consteval`, non-escalated,
    non-deduced-return, non-lambda, and free of nested `friend`,
    `static_assert`, `consteval` blocks, or block-scope `extern` declarations)
    and inside verified safe default function argument expressions
    (non-`constexpr`, non-`consteval`, non-lambda `ParmVar` default arguments,
    excluding parameter types, default template arguments, and NSDMIs) are now
    accepted — including under global-namespace (`::`) destinations — while
    keeping all soundness-sensitive twins and shiftable top-level sites
    refused (`PCH: NO, BMI capsule: NO, BMI image: NO`).

### Fixed (WP-4176)

- Counterfactual namespace and friend views (`FriendView::new`,
  `lookup_in_namespace`, `resolve_ns_path`, `ns_closure`) now check
  compiler position-sensitive builtins (`__builtin_LINE()`,
  `__builtin_COLUMN()`, `__builtin_FILE()`, `__builtin_FILE_NAME()`,
  `__builtin_source_location()` / `std::source_location::current()`,
  caller-site default-argument and default-member-initializer uses,
  `std::meta::source_location_of`, and `__PRETTY_FUNCTION__` moved across
  namespaces or formatting unnamed tags/lambdas), refusing moved or
  edit-shifted sites (including same-line column shifts and repeated
  headers) with `NsViewError::PositionBuiltin`
  (`-layout:position-builtin`) while accepting sites strictly before all
  edits or in unrelated files. Evidence is transient in `NsLayout` with
  zero PCH/BMI schema changes.
### Fixed (WP-4223)

- `placement_admissible` (`crates/kiln_driver/src/placement.rs`,
  `crates/kiln_ast/src/ns_placement.rs`) now admits preprocessing-directive
  boundary offsets under its newline-on-each-side paste contract: both the
  directive's `#` (`at == start`, fixing adjacent `#include`/`#define`/
  `#if`/`#endif` pairs and indented or file-start directives) and its logical
  end before the terminating newline or at EOF without a trailing `\` splice
  prefix (`at == end`, after `\` line continuations and trailing `/* ... */`
  block comments; trailing `//` comments remain refused as `InsideComment`
  and splitting CRLF `\r\n` remains refused as `InsideDirective`). Liveness
  and include-guard checks at the `#` of `#elif*`/`#else`/`#endif` evaluate
  against the preceding conditional branch that the paste lands in
  (`spec/ast.md` §4.3.1). Zero PCH/BMI schema change.
### Fixed (WP-4188)

- Replay of a prebuilt header unit recomputes constants when its
  dependency inputs or preprocessing configuration have changed or
  cannot be verified. Capsule format 3 adds the header-input digest.
  The reader still accepts format 2 and recomputes its carried header-unit
  constants. A matching configuration and include tree reuse the results.
### Fixed (WP-4180)

- After an explicit instantiation declaration (`extern template struct A<int>;` or
  `extern template ... var<int>;`), constant-initialized `static constexpr` /
  `const` / reference static data members and variable template specializations
  now emit `available_externally constant` (matching Clang 19 and 22, including
  `available_externally` `_ZGR` temporaries for constant-initialized references
  and union initializer retyping, while preserving `external` for mutable,
  non-trivially destructed, dynamically initialized, and initializer-less
  out-of-line C++14 definitions and `extern_weak` for weak members).
- Suppress implicit instantiation of non-constant in-class `static inline` data
  member initializers (`Sema::instantiate_static_member_init`) and variable
  template specialization initializers (`Sema::instantiate_var_spec_init`) under
  an explicit instantiation declaration (`[temp.explicit]/12`), and teach
  `Cg::tls_defined_here` / `Cg::uses_thread_wrapper` about explicit instantiation
  declarations, `constexpr` TLS, and pending (`held`) instantiations so
  `static inline thread_local` members and `thread_local` variable templates
  under `extern template` are accessed through `linkonce_odr hidden` `_ZTW`
  wrappers calling `extern_weak` `_ZTH` initializers (matching Clang 19 and 22
  and fixing silent omission of dynamic TLS initialization/destruction across
  translation units).
- Zero PCH/BMI schema change.
### Fixed (WP-4145, WP-4146, WP-4147)

- Lambdas inside templates with constrained deduced trailing return types
  (`-> C<typename T::X> auto` / `decltype(auto)`, generic or non-generic) now
  keep their written placeholder constraint arguments through
  `begin_lambda_body` (`sugared_proto`), recording exact `SpecRef` and keyed
  `SubstRef` rows with zero `spec_misses` (WP-4146, also resolves WP-3964).
- `Substituter::written_types_of` (and `instantiate_exception_spec`) now check
  access in the function specialization's own context
  (`friend_template_access_ctx`) and map each redeclaration's parameters onto
  the specialization's, eliminating spurious `spec_misses` and access errors on
  qualified friend function templates naming private members in trailing return
  types or `noexcept` clauses (WP-4145).
- Constructor mem-initializers naming dependent bases (`S() : T::Bx(1) {}`,
  out-of-line definitions, template-ids, virtual bases, pack expansions, and
  qualified `UnresolvedUsing` bases) now register their `PatternNode::Type` in
  `resolve_written_mem_init` and substitute under `WrittenScope::after`,
  recording exact `SpecRef` rows with zero `spec_misses` (WP-4147).
### Fixed (WP-4175)

- `Ast::is_member_spec_declaration` now excludes in-class static data members
  (`!is_in_class_static`), so uninitialized in-class CWG 727 explicit
  specializations of `constexpr` (and `inline`) static member variable
  templates (`template<> constexpr int v<int>;`, `template<> static constexpr
  int v<int>;`, `template<> inline const int cv<int>;`) are treated as in-class
  definitions and diagnosed when lacking a required constant/const initializer
  in C++17+ (and in C++14 for explicit `inline constexpr`), matching Clang 19
  and 22. Inside class templates, `Substituter::member_explicit_var_spec`
  defers `inline` (including C++17+ `constexpr`) specializations via
  `defers_inline_member_init` / `deferred_inits` (`[temp.inst]/4`), so
  dependent-type uninitialized specializations are accepted when unused and
  diagnosed on first use.
- Constant-expression uses of eagerly initialized static data members record
  their point of instantiation on `MemberSpecInfo` so later explicit
  specializations are diagnosed as specialization after instantiation, and
  duplicate initializers on C++14 explicit specializations of in-class-initialized
  `static constexpr` data members are diagnosed cleanly (`decl.rs` skips the
  pre-C++17 missing-initializer check on out-of-line definitions).
- `Cg::instantiated_var_def` now checks `Ast::is_var_definition` (or an
  implicit specialization of an out-of-line member variable template
  definition) rather than `v.init.is_some()`, so eagerly initialized pre-C++17
  non-`inline` `static constexpr` members without an out-of-line definition
  remain `available_externally` while uninitialized in-class `inline` CWG 727
  variable template explicit specializations emit their `linkonce_odr`
  definition. Zero PCH/BMI schema change.

### Fixed (WP-4156)
### Fixed (WP-4212)

- Leading return types and variable types in out-of-line member
  definitions record the members found in the current instantiation,
  including qualified names in `decltype` operands and functions
  selected when a call becomes non-dependent.

### Fixed (WP-4193)

- Keyed partial-specialization matches record each resolved occurrence
  in the written template-id, including repeated types that also
  appear in the specialization's body.

### Fixed (WP-4192)

- Covered concrete template substitutions record a written-reference row
  or a miss tied to the nearest written template when no row key is
  available. If the template cannot be identified, the miss names the
  translation unit.

### Fixed (WP-4189)

- Alias template deduction guides check the alias's defaults, associated
  constraints and defining type. Successful substitutions contribute
  written-reference rows for the guide specialization.

### Fixed (WP-4156)

- A namespace-qualified friend function lookup that finds no declaration
  records a complete empty written-reference route set.

### Fixed (WP-4187)

- Imports rebuild a header unit from source when its primary header
  differs from a supplied module file, including same-size edits.
### Fixed (WP-4210)

- Instantiation-dependent non-type template parameter types in class and
  variable template partial-specialization heads (CWG 1558, `[temp.alias]`,
  `[temp.spec.partial.match]`, such as `void_t<typename T::Nope> *P`, empty and
  non-empty NTTP packs `void_t<typename T::Nope> *...Ps`, pack-expansion NTTPs,
  and member partial specializations) are now substituted during partial
  specialization matching (`deduce_partial`). Failing substitutions SFINAE-reject
  the partial specialization and fall back to the primary template, matching
  clang 19/22 (and GCC 16.1 outside NTTP packs), and valid matches record keyed `PartialMatch`
  written-reference rows through the ordinary substitution path.

### Fixed (WP-4191)

- Instantiation-dependent but non-dependent alias specializations (CWG 1558,
  `[temp.alias]`, such as `void_t<typename T::Nope>`) are now substituted in
  template-head non-type parameter types (class, variable, alias, member
  function, concept, deduction guide, deduced NTTPs, and trailing empty NTTP
  packs on function templates), `noexcept(...)` specifiers (function templates,
  class template members, function pointer types, and lambdas), and
  `explicit(...)` specifiers (whether evaluating to `true` or `false` at
  template definition time). SFINAE now removes failing candidates, invalid
  head/`noexcept`/`explicit` specializations are rejected matching clang 19/22
  and GCC 16.1, `alignas(...)` and base-specifier rejections follow
  `[temp.alias]` and GCC 16.1 with an explanatory note (`instantiation-dependent
  <alignas|base-specifier> operand is substituted per CWG 1558 (clang accepts
  this)`), and written-reference rows arrive through the ordinary substitution
  path.

### Added (WP-4183)

- `PpRecord::spelled_in` distinguishes file, macro argument,
  replacement-list, and macro-made spellings. It follows nested argument
  substitutions and preserves exact byte offsets in source files.

### Fixed (WP-4113, WP-4120, WP-4174)

- Defer instantiation of initializer-less `static inline` data members in class
  templates (`[temp.inst]/4`), stop deferring non-inline C++14 `static constexpr`
  in-class initializers (so C++14 out-of-line definitions without initializer of
  direct `static constexpr` members of class-scope explicit specializations such
  as `constexpr int O<char>::I<int>::dc;` emit strong definitions while duplicate
  initializers are diagnosed, WP-4174), and stop inheriting `constexpr`/`inline`
  when an explicit specialization replaces a deferred C++17+ `static
  inline`/`constexpr` definition. Explicit specializations of `static inline`
  members now compile with Clang-matching IR linkage, duplicate/post-instantiation
  specializations and C++14 duplicate in-class initializers are diagnosed as in
  Clang, and unspecialized initializer-less `static inline` members emit
  `linkonce_odr` definitions.
- Diagnose explicit specializations of destructors, constructors, conversion
  functions, and `operator=` after explicit (and, for non-destructors,
  implicit) instantiation with Clang's wording and point-of-instantiation
  notes.
- Match Clang's class-scope explicit specialization lookup for conversion
  functions and special members (CWG 727), diagnosing unmatched class-scope
  and out-of-line specializations while preserving exact mangling and linkage
  for matching templates.

### Fixed (WP-4159)

- Out-of-line declarations of static data members of implicitly instantiated
  nested member classes inside class-scope explicit specializations (such as
  `constexpr int O<char>::I<int>::Nn::x;` and
  `const int O<char>::I<int>::Nn::x;`) are now recognized as explicit member
  specializations (`Sema::is_explicit_member_var_spec_decl`):
  - C++17+ declaration-only `constexpr` declarations without an initializer are
    accepted rather than rejected as uninitialized `constexpr` definitions
    (while pre-C++17 mode rejects uninitialized `constexpr` explicit member
    specialization declarations, and odr-using an undefined inline variable or
    specializing after an instantiating use is diagnosed, matching Clang 19
    and 22).
  - Out-of-line `const` declarations without an initializer are declaration-only
    (`external constant`) rather than emitting duplicate strong definitions
    across translation units, and non-`constexpr` out-of-line definitions do
    not inherit `constexpr`/`inline` from the primary pattern.
  - `Ast::has_written_out_of_class_member_def` now requires `is_var_definition`
    for variable redeclarations so non-defining out-of-line redeclarations do
    not suppress instantiation linkage.
  - Added IR linkage and two-TU linking regression coverage across C++14–C++26
    for nested member static data members and `constexpr` static member
    variable-template explicit specializations inside class-scope explicit
    specializations (`O<char>::I<int>::vt<long>`, `O<char>::I<int>::Nn::nvt<long>`).
  Zero PCH/BMI schema change.
### Fixed (WP-4149, WP-4150)

- Tentative disambiguation (`is_cxx_function_declarator`, `is_cxx_type_id`)
  now annotates unannotated non-dependent template specialization and
  `decltype` scopes ahead (`Parser::annotate_scope_at`,
  `Parser::promote_annotated_scope_here`) instead of treating unresolved
  qualified names as ambiguous parameter types. Direct-initializations such
  as `S s(O<0+1>::Regular::name);`, `S s(O<decltype(ip)>::Regular::name);`,
  `S s(Def<int>::Regular::name);`, and `S s(O<0+1>::Mid::Regular::name);`
  now disambiguate accurately at both namespace and block scope even when
  explicit or partial specializations disagree on the member's kind or
  override a primary-pattern member with the opposite kind.
- Eliminated the quadratic per-use specialization scans in
  `Sema::classify_pattern_member_in_specs` and
  `Sema::existing_spec_for_lookahead_args` via incremental per-template
  caches in `ClassifyMemo` (`pattern_members`, `spec_lookahead`; rebuilt,
  so PCH/BMI schemas are unchanged), plus read-only lookahead support for
  default template arguments and named `constexpr`/`const` integral
  constants (`O<kN>::Regular::name`).
### Fixed (WP-4165)

- Precomputed header-unit reachability once per translation unit in codegen
  (`ModuleTable::main_header_units`, cached on `Cg` with zero AST/PCH/BMI
  schema change) instead of running a graph walk per deferred variable.
- Tightened GNU `alias` / `ifunc` target resolution (`deferred_visible_to_alias`)
  so deferred declarations owned solely by an imported named-module unit (not
  merged into the main unit via a shared header) and internal-linkage
  variables of header units reached only through a named module are not forced
  out of `deferred` by an alias in an importer; aliases to unused imported
  inline variables, internal variables, and inline functions are now rejected
  as undefined unless odr-used in the importer, matching clang 19 and 22.
- Accepted `export import` directives inside C++20 header units (re-exporting
  another header unit or module), matching clang 19 and 22, while continuing
  to reject other `export` declarations inside header units.
- Documented clang 19/22's re-execution of `static int s = bump(); export int
  get() { return s; }` in importers and module implementation units in
  `spec/modules.md` §7 and added an oracle-exempt conformance run test plus
  BMI-mode driver tests verifying once-only initialization.

### Added (WP-4163)

- Written-reference routes cover unqualified namespace names and namespace
  aliases, including every distinct using-directive path to each retained
  declaration.

### Added (WP-4142)

- Written-reference routes record namespace-qualified lookup, including
  using-directive and inline-namespace steps. Ordinary routes also expose
  inline steps and retain their existing using-directive paths.
### Fixed (WP-4154)

- Include paths and dependency files match Clang when a search directory
  ends in repeated slashes. Header search removes one trailing slash
  when it realizes each directory. GCC source-location builtins use the
  directory's requested spelling.

### Fixed (WP-4182)

- A `new` expression whose value-dependent initializer deduces a fixed
  class type uses the definition-time allocation written-reference row.

### Fixed (WP-4124, WP-4125)

- Overlays and header search identify files and directories by canonical
  path when a filesystem reports unstable inode numbers. Linux resolves
  new header spellings from their open files. Dependency files retain
  distinct paths with interior dots and separators. Module cache identity checks
  can verify a still-named Linux descriptor after inode drift.
### Fixed (WP-4131)

- Counterfactual namespace and friend views (`FriendView::new`,
  `lookup_in_namespace`, `resolve_ns_path`, `ns_closure`) now refuse with
  `NsViewError::PositionBuiltin` (`-layout:position-builtin`) whenever a cut,
  paste, or generated namespace opening can shift any kept (stationary)
  `__LINE__` expansion later in the same physical file (across all inclusions
  and destination openings), fixing a wrong `Bound` answer when shifting a
  stationary declaration's signature such as `void f(char (*)[__LINE__]);`
  while keeping stationary `__LINE__` strictly before edits unrefused.
- Refined preprocessing-state checking to avoid two over-refusals:
  `__BASE_FILE__` is treated as a translation-unit constant rather than
  position-dependent, and identifiers consumed solely as unexpanded `#x`
  stringize operands (as well as macro parameter placeholders in replacement
  lists) no longer create spurious `MacroStateDiffers` refusals while
  indirectly expanded stringize macros (`XSTR(T)`) continue to track `T`.
- Added regression, header-unit import (`import "t.h";`), `clang++-19` AST
  differential, and 250-seed randomized macro-redefinition soak coverage
  across all four namespace/friend views (`PCH: NO, BMI capsule: NO, BMI image: NO`).

### Added (WP-4168)

- Added `kiln_ast::visibility::VisKind` (`Value`, `Type`) and
  `VisibilityQuery::namespace_explicit(decl, kind) -> Option<Visibility>`
  sharing the internal namespace-visibility walk with `lv`/`value_lv`/
  `class_lv`, so tooling clients can query the explicit visibility
  inherited from enclosing namespace openings (innermost opening with
  `visibility`/`type_visibility` wins; reopenings do not inherit an
  earlier opening's attribute; `#pragma GCC visibility` is suspended
  inside an attributed opening).

### Fixed (WP-4169)

- `Sema::act_on_namespace_attrs` now checks attribute subjects against
  `NamespaceDecl` (`Sema::check_namespace_attr`) and drops attributes
  that clang drops on namespace definitions (`maybe_unused`, `unused`,
  `nodiscard`, `warn_unused_result`, `weak`, `used`, `always_inline`,
  `noinline`, `cold`, `hot`, `packed`, `retain`, `nodebug`, `no_destroy`,
  `always_destroy`, `section`, `noreturn`, statement and class B
  attributes, etc.) with clang's diagnostic wording, attaching no
  attribute node in the AST while keeping valid namespace attributes
  (`deprecated`, `unavailable`, `visibility`, `type_visibility`,
  `abi_tag`, `annotate`, GNU `aligned`, `const`, `pure`, `may_alias`,
  `selectany`).

### Fixed (WP-4086)

- `FriendView::binding` now answers for non-macro declaring
  elaborated-type-specifiers in friend signatures (such as `friend void
  f(struct Tag3*);` with no bases or K′-cleared bases) when the declared
  name is not in ΔNames, no enclosing class directly holds the name, and
  no other namespace-scope declaration, redeclaration, or elaborated use
  of the tag exists in the edited unit; other declaring cases keep
  refusing `-A:E2` (and base-held tags keep refusing `-C:K-base-found`).

### Fixed (WP-4097)

- Local classes inside generic lambdas (and function or member function
  templates) now resolve unevaluated uses of enclosing parameters,
  parameter packs, init-captures, local variables, and enclosing local
  classes cleanly during on-demand member instantiation (later
  `constexpr` or `auto`-return methods, default arguments, NSDMIs,
  exception specifications, and contracts) instead of hitting the
  `member '...' of 'operator()' was not instantiated` internal error.
- Parsing a lambda expression (or consteval block) inside a class body
  (such as a `static constexpr` member initializer or `decltype([...])`
  field) now isolates the parser's delayed class-member queue so local
  classes inside the lambda replay their complete-class contexts while
  the lambda's parameters are still in scope.

### Fixed (WP-4104, WP-4105)

- Diagnose missing empty template heads on ordinary members of nested class
  template specializations.
- Diagnose non-empty heads matched to implicitly instantiated classes and
  an extra empty head on an ordinary qualified variable.

### Fixed (WP-4138)

- Three residuals in out-of-line member definitions of class-scope explicit
  specializations (CWG 727), matching Clang 19 & 22 on x86_64 and aarch64:
  - C++14 out-of-line `constexpr` static data member redeclarations
    (`constexpr int O<char>::I<int>::c;`) now instantiate the non-inline
    in-class initializer with the class definition (`defers_init` defers
    only `inline` static data members) and emit strong `dso_local constant`
    definitions, while C++17+ redundant out-of-line redeclarations preserve
    `linkonce_odr` linkage (`has_written_out_of_class_member_def` requires
    `is_var_definition`).
  - Direct `__attribute__((visibility("default")))` on out-of-line
    definitions of members of instantiated nested classes inside a
    class-scope explicit specialization with a hidden template argument
    (`O<H>::I<int>::N::n`, `N::g`, `N::Deep::d/h`, `N::OutDeep`) now
    suppresses the enclosing template-argument visibility (`default`),
    while direct members of `I<int>` (`sdm`, `f`, `I()`) and members of
    out-of-line `OutN` (`OutN::on`, `OutN::og`) remain `hidden`.
  - `[extern] template struct O<char>::I<int>::OutN;` is now diagnosed as
    `explicit instantiation of non-templated type` after its out-of-line
    definition and `explicit instantiation of undefined member class`
    before it (with `note: non-templated declaration is here` pointing to
    the latest declaration).
### Fixed (WP-4161)

- Library LLVM discovery errors use the same diagnostic messages and
  installation hints as the command-line driver.

### Added (WP-4157)

- The driver toolchain API exposes the selected libc++ include base and the
  ordered C++ standard library include paths for either library.
- `Toolchain::try_llvm_dir` returns a typed LLVM discovery error with display
  text when no installation is selected.

### Fixed (WP-4143)

- Importers and module implementation units no longer re-emit or re-run
  dynamic initializers, destructors, or thread-local initializers of
  internal-linkage variables (`static`, anonymous-namespace, GMF `const`,
  `static inline`, `static thread_local`, internal structured bindings,
  and inline static data members of internal classes) owned by an imported
  named-module interface or partition unit (or by a header unit reached
  only through an imported named-module unit). Such variables are now
  deferred to first use in importers unless also parsed by the main unit
  via a shared header, while non-internal inline variables and implicit
  instantiations keep their comdat-keyed guarded once-only initialization
  and direct header-unit imports keep clang 22's per-importer semantics.
  Named-module `_ZGIW` liveness propagation also accounts for header units
  imported by a named module so importers still invoke `_ZGIW` when the
  module's only dynamic initializers originate in an imported header unit.

### Fixed (WP-4139)

- GNU `__extension__` preserves default-on extension diagnostics and
  substitution failures, matching Clang's overload selection and
  warning controls.
### Added (WP-4162)

- `#pragma unused(...)` is now rejected in contexts where Clang errors:
  class/struct/union bodies (`this pragma cannot appear in <tag> declaration`),
  namespace, linkage-specification, and export bodies (`expected
  unqualified-id`), enum bodies (`expected identifier`), and non-compound
  sub-statements (`if`, `else`, `while`, `for`, range-`for`, `do`, `switch`,
  `case`, `default`, labels: `expected expression`).
- `#pragma clang optimize off`/`on` and `#pragma comment(lib, ...)` inside
  in-class member function bodies, default arguments, and NSDMIs now execute
  eagerly during lexing/capture (matching Clang 19/22) rather than waiting
  until after the class closes, fixing `optnone` application on sibling/nested
  members and `!llvm.dependent-libraries` lexical ordering.
- Implemented default-off `-Wused-but-marked-unused` (`'<name>' was marked
  unused but was used`, enabled by `-Wused-but-marked-unused`,
  `-Werror=used-but-marked-unused`, and `-Weverything`) for `#pragma unused(...)`
  (both when used before and after the pragma) and GNU `unused` attributes
  (`__attribute__((unused))`, `[[gnu::unused]]`), leaving C++17
  `[[maybe_unused]]` silent and suppressing uses inside functions that are
  themselves marked `unused` or `maybe_unused` (while still warning inside
  nested lambdas and local-class methods).
- Matched Clang 19/22 warning emission order and multi-argument reporting for
  `#pragma unused(...)` (including interleaved syntax and semantic warnings and
  non-deduplicated per-argument warnings on the same pragma line).

### Added (WP-4111)

- `#pragma clang optimize off` / `on` (and `_Pragma("clang optimize ...")`)
  now macro-expands its operand during compilation, validates arguments with
  Clang's diagnostics, and applies implicit `optnone` (`noinline optnone` in
  LLVM IR) to subsequent function definitions — free functions, in-class and
  out-of-line member functions, explicitly defaulted members, lambdas, and
  template patterns at point of definition (inherited by specializations on
  instantiation) — silently skipping functions with `always_inline`,
  `minsize`, or existing `optnone`. Open `optimize off` state carries across
  PCH boundaries (both snapshot and replay PCH; `FORMAT_VERSION` 239).
- `#pragma comment` (ELF) and `#pragma unused` (and their `_Pragma(...)`
  forms) now macro-expand their operands during compilation while keeping
  standalone `-E` output unexpanded: `#pragma comment(lib, ...)` emits
  `!llvm.dependent-libraries` (carried across PCH), `#pragma comment` with
  `linker`/`compiler`/`user`/`exestr` warns ignored without expanding further
  operands, and `#pragma unused(...)` attaches implicit `unused` to in-scope
  variables/parameters (including in delayed member function bodies) to
  suppress `-Wunused-*`.
- `#pragma omp` and `_Pragma("omp ...")` no longer macro-expand during
  compilation without `-fopenmp` (matching Clang's `__COUNTER__` and macro
  side-effect behavior), while continuing to expand under standalone `-E`.

### Fixed (WP-4100, WP-4101)

- Out-of-line variable template definitions on concrete class-scope explicit
  specializations supply the initializer and template arguments for implicit
  and explicit instantiations.
- An explicit instantiation definition of a member class emits its vtable
  and RTTI with `weak_odr` linkage. An explicit instantiation declaration
  uses the definitions supplied by another translation unit.

### Fixed (WP-4071)

- `constexpr` static data member variable-template explicit and partial
  specializations are now implicitly `inline` from C++17 (`[dcl.constexpr]/1`,
  `[dcl.inline]`), matching C++17+ and GCC 16 (`Sema::act_on_var_spec_declarator`
  sets `inline` + `inline_implied` for record-context `constexpr` variable
  template specializations when `implies_inline_static()` holds, and
  `Substituter::pattern_declspec` preserves `inline_implied` rather than
  promoting it to written `inline`). Out-of-class `constexpr` static member
  variable-template explicit specializations (such as
  `template<> template<> constexpr int O<char>::v<long> = 32;`) now emit
  `weak_odr` + COMDAT instead of a strong definition (preventing two-TU
  multiple-definition link errors while still emitting for declaration-only or
  C++14 TUs), explicit `inline constexpr` / `inline` specializations and
  in-class CWG 727 `constexpr` explicit/partial specializations emit
  `linkonce_odr` + COMDAT (fixing `available_externally` undefined symbols for
  in-class `constexpr` explicit/partial specializations), and C++14 mode keeps
  strong definitions.
- Non-`constexpr` static data member explicit specializations
  (`template<> const int O<char>::s = 32;`) no longer inherit `constexpr` or
  `inline` from the primary class template's in-class declaration, matching
  `[temp.expl.spec]` and Clang 19/22 (zero PCH/BMI schema change).

### Fixed (WP-4077)

- On Linux, Kiln reduces its default compile-thread stack under a finite
  address-space limit. Memory-capped harnesses allow for that smaller
  stack and use one glibc allocation arena by default for Kiln
  compiler and oracle invocations. Explicit stack sizes still take precedence.

### Fixed (WP-4095)

- Emit non-inline constructor, destructor, and conversion specializations
  even when the defining translation unit has no calls. Preserve inline
  destructor linkage when a runtime use leaves its body deferred.
  Diagnose conversion functions explicitly specialized after an
  instantiating use.

### Fixed (WP-4103)

- Parser lookahead and specialization-scope annotation now resolve members
  and member templates declared inside explicit member class
  specializations (including when the primary template only forward-declares
  the member class, defines it differently, or nests it across multiple
  member-class levels) and inside explicit/partial class template
  specializations. Both qualified type/member lookups (in declarations,
  parameters, `sizeof`, functional casts, and template arguments) and
  explicit/partial specializations of those member templates now resolve
  against the specialization's definition rather than the primary pattern.

### Fixed (WP-4117)

- Lambdas in non-inline functions and variables with external or module
  linkage in C++20 named module units (including in-class member functions
  of exported non-template classes, nested classes, static data members,
  namespace-scope variables, and instantiated module-purview template
  default arguments) now receive Itanium ABI closure mangling numbers
  (`Ul..E[n]_`, `linkonce_odr`) instead of internal `$_N` names across
  module interfaces and all BMI import modes (`-fkiln-bmi-kind=1`,
  `-fkiln-bmi-kind=2`, and declaration images), matching Clang 20+/22 while
  preserving Clang 19 numbering under `-fclang-compat=19` (zero PCH/BMI
  schema change).

### Added (WP-4058)

- Dependent function and function-template friend rows expose the
  definition-time name lookup set through `FriendFormView::found`.
  The set records first declarations before signature matching.
  `FriendFormView::found_complete` distinguishes an exhaustive lookup
  from unavailable evidence. PCH snapshots preserve both, and module
  declaration images retain available candidates even when the set is
  incomplete (spec/ast.md §23).

### Fixed (WP-4114)

- Repeated includes share a source buffer when a filesystem reports
  different inode numbers for the same canonical path. Symlinks and
  hard links share include-guard and pragma-once state.

### Fixed (WP-4063)

- Out-of-line constructor specializations inherit the class template
  member's default arguments, including defaults that still await
  instantiation. A specialization after the member's first instantiating
  use is diagnosed.

### Added (WP-4045)

- Namespace lookup views check macro-definition identity at each paste
  location, including transitive expansions and pasted identifiers.
  They refuse changed or unavailable macro state and position-dependent
  builtin expansions that could change the answer. With written
  references and declaration extents enabled, `Ast::macro_state_at`
  exposes the original translation's macro state at a file location.

### Fixed (WP-4084)

- C++17 bool increments and the extension converting string literals
  to `char*` reject the candidate during substitution under any warning
  mapping. Warning promotions no longer change
  coroutine promise construction, expansion statement analysis or
  `_Generic` association checking.
- A diagnostic pragma affects reporting for a non-POD `__builtin_va_arg`
  while the AST error bit follows the command-line warning options.

### Fixed (WP-4083)

- `WrittenRefs::found_at_definition` (and `OperSearch` found sets) now record
  the visible redeclaration lookup actually saw at that point in
  `FoundDecl::found` — matching `Route::found` (`spec/ast.md` §18.12.3,
  §18.16.4) instead of collapsing non-shadow entries to the entity's first
  declaration. Single function template-ids (`widen_function_template_id_dn`),
  dependent friend function template specializations, dependent operators, and
  BMI declaration-image decoding all preserve the visible redeclaration without
  changing PCH or BMI schemas.

### Fixed (WP-4075)

- `PpRecord::onces()` now records the raw `#` or `_Pragma` token location
  (matching `StackEvent::at`) instead of collapsing `_Pragma("once")` through
  `SourceManager::expansion_loc`, so macro-produced `_Pragma("once")` (from a
  macro body or a macro argument) preserves its macro location, spelling
  location (`sm.spelling_loc`), expansion location (`sm.expansion_loc`), and
  macro origin (`PpRecord::origin`) in both `Full` and `Structure` scopes
  without changing the PCH snapshot schema. `-fkiln-dump-pp-record` prints
  `once <exp> spelling <sp> [at <origin>]` for macro-produced `_Pragma("once")`
  while keeping `once <key>` unchanged for literal `#pragma once` and literal
  `_Pragma("once")`.

### Fixed (WP-4050)

- Lambdas in instantiated default arguments of inline function templates
  use the enclosing specialization's Itanium closure numbering. The
  numbered callbacks can be shared across translation units. An explicit
  member specialization and its inherited defaults share one numbering
  stream. In-class friend template defaults retain per-parameter names.
  Internal names also share the function's redeclaration counter. An
  early use of an explicit specialization's out-of-class default keeps
  an internal name so it links with a definition-first translation unit.

### Fixed (WP-4070)

- Diagnose missing `template<>` heads on out-of-line specializations of
  member class and variable templates. The qualifier's implicit class
  specializations and the member template each require a head.

### Fixed (WP-4061)

- Replaying a class-scope variable template specialization during qualifier
  lookup preserves the template heads of the out-of-line specialization
  being declared.

### Fixed (WP-4055)

- Elaborated-type-specifiers introducing a new tag inside a non-friend
  qualified out-of-line definition or declarator (e.g.
  `struct N::C { struct Fresh* p; };`,
  `void N::f(int = sizeof(struct Fresh*)) {}`,
  `int N::C::x = sizeof(struct Fresh*);`, and template/nested-class
  equivalents) now declare the tag in the qualifier's enclosing namespace
  (`N`) rather than unwinding to the lexical namespace (`::`), matching
  Clang 19 & 22 (`DeclaratorScope::friend` in `Sema::tag_decl_context`).
  Qualified friend declarators (`friend int ::O::fs<>(struct MB *);`,
  `friend int ::O::X::f<>(struct MB *);`, including inside out-of-line
  classes) continue to unwind their friend qualifier back to the
  befriending class's enclosing namespace or block scope (preserving
  WP-3868). Namespace-view tag stability now answers unrelated moves past
  out-of-line elaborated declarations while still refusing moves into a
  qualified friend's qualifier namespace.

### Fixed (WP-4056)

- Named-module linkage for class-scope explicit specializations (CWG 727) and
  non-template class-scope member function explicit specializations:
  - Members of an instantiated class-scope explicit specialization inside a
    class template (`O<char>::I<int>::k()`, nested `J<double>::nested_k()`,
    `O<char>::mt<int>()`, `Q<char>::v<int>`, and dynamic `V<char>::I<int>`
    vtables without a key function) are now classified as implicit
    instantiations (`linkonce_odr` / weak `W`) rather than strong `external`
    definitions, fixing duplicate-symbol link failures when multiple
    translation units import the module (and undefined-symbol failures when the
    enclosing class was already instantiated in the interface unit). Under an
    explicit instantiation definition (`template struct O<char>;`), members of
    `O<char>::I<int>` emit `weak_odr` in the defining unit and `declare` in
    importers while class-scope member function explicit specializations
    follow `-fclang-compat` (omitted from the enclosing explicit instantiation
    at default clang 22 compat; governed at `-fclang-compat=19`) and vtables
    preserve the class-scope specialization boundary (matching clang 19 and
    22).
  - Out-of-class member definitions of an instantiated class-scope explicit
    specialization (`int O<char>::I<int>::nf() {}`, `int O<char>::I<int>::sd = 4;`,
    and out-of-class key function definitions `int O<char>::I<int>::kf() {}`,
    `[temp.expl.spec]/5`) remain ordinary non-template strong definitions and
    preserve key-function vtable/RTTI emission (matching clang 19 and 22).
  - Non-inline class-scope explicit specializations of member function
    templates inside a non-template class attached to a named module
    (`export struct A { template<class U> int mt(); template<> int mt<int>() { ... } };`)
    are now emitted strongly (`external`) by the owning module interface unit
    whether or not the interface unit calls them, matching clang 19 and 22.

### Fixed (WP-4062)

- Annotation-token pragmas (`#pragma pack`, `#pragma options align` /
  `#pragma align`, `#pragma ms_struct`, `#pragma GCC visibility`, `#pragma
  clang attribute`, `#pragma weak`, `#pragma redefine_extname`, loop-hint
  pragmas, and floating-point pragmas) appearing inside complete-class
  buffered token regions (inline member function bodies, constructors and
  ctor-initializers, destructors, conversion operators, in-class friend
  definitions, default arguments, default member initializers,
  `noexcept`-specifiers, contract specifiers, thread-safety attribute
  arguments, nested classes, local classes in member bodies, and class
  templates) are now captured in `LateToks` and replayed through
  `Parser::on_event` at late-parse time in clang's three complete-class
  phases instead of taking effect immediately during token buffering;
  pragmas between an outermost class's closing `}` (or trailing GNU
  attributes) and `;` are likewise deferred until after late-parse replay,
  local classes inside lambdas in non-late-parsed member contexts (`static
  constexpr` initializers, `decltype` aliases, base clauses) replay their
  bodies and pragmas at their own `}` rather than deferring to the enclosing
  class, and `#pragma clang section` remains eager as in Clang 19/22 (zero
  PCH/BMI schema change).

### Added (WP-4046)

- `kiln_driver::placement_admissible` checks whether a source offset is
  a namespace member boundary suitable for a paste. It returns the
  opening and neighbouring members, or a closed refusal reason.

### Fixed (WP-4074)

- Memory-capped `xtask test` compiles with Kiln default to one glibc
  allocation arena. This keeps unused arena reservations from exhausting
  the address-space budget in the debug-linkage stress tests.

### Added (WP-4054)

- `VisibilityQuery::lv` exposes a declaration's computed symbol
  visibility and whether an attribute or pragma supplied it.

### Fixed (WP-4032 stage 0)

- Namespace lookup views refuse a new namespace when an inline enclosing
  namespace already finds the same name as a namespace. The differential
  harness now checks views that create and populate namespaces.
- Check moved and kept elaborated type specifiers before answering
  lookups that depend on namespace tags. The differential harness checks
  both ends of every opening, including moves of a tag with its carrier.
- Report `NotPlainText` when a declaration's text crosses a file or macro
  boundary or contains a preprocessing directive.

### Fixed (WP-4057)

- `#pragma pack(...)` and `_Pragma("pack(...)")` now macro-expand their
  operands (parentheses, action, push/pop label identifiers, and alignment
  value) under `PpOptions::parser_pragmas` while keeping `-E` output
  unexpanded, matching Clang's `PragmaPackHandler`. Missing-token diagnostics
  at the end of a pragma line now use the `Eod` token location so truncated
  macro-expanded pragmas report the exact column without spurious macro notes
  (zero PCH/BMI schema change).

### Fixed (WP-4049)

- Class-scope explicit specializations of member templates inside a class
  template (CWG 727, `[temp.expl.spec]/2-3`) now inherit `DeclFlags::DEPENDENT_CTX`
  from their enclosing semantic context and give class specializations a
  dependent `RecordType` (`record_type_dependent`), so member functions of a
  class-scope explicit specialization (`O<T>::I<int>::use()` calling `tm(1)`,
  `this->tm(1)`, `I::tm(1)`, static member templates, member variable
  templates, nested class-scope specializations, or non-template members via
  `this->`) no longer bind to the pattern's declarations or collide on one
  pattern ODR symbol across `O<char>` and `O<long>`. Member variable template
  accesses `this->tv<short>` in dependent classes now stay
  `CXXDependentScopeMemberExpr` instead of prematurely specializing the pattern
  variable template, and `Substituter::member` only redeclares explicit
  variable template specializations (zero PCH/BMI schema change).

### Added (WP-3933)

- Written-reference table (`spec/ast.md` §18.9.1, §18.9.4):
  - Added `WrittenRef::extra_flags` (`REF_WOULD_BE_DEPENDENT`, accessor
    `WrittenRef::would_be_dependent()`, dumped `would-be-dep`, preserving
    the 28-byte entry size) marking definition-resolved template-pattern
    expression and member-initializer (`mem-init`) entries that would have
    been dependent had the enclosing template's arguments been unknown
    (`[temp.dep.type]/1`, `[temp.dep.expr]/5`: current-instantiation members
    `this->m`, implicit `m`, `R::m`, `C<T>::m`, constructor member
    initializers `A() : m(...)`, members of current-instantiation bases,
    current-instantiation member variable templates, members of templated
    local classes, and enclosing template-dependent names in member
    templates and generic lambdas).
  - Extended the fail-closed `spec_misses()` backstop to expression and
    dependent-operator recording sites (`note_written_spec_expr`,
    `note_written_spec_failed`, `note_written_spec_oper`,
    `note_written_spec_fold`, `note_written_spec_fold_none`) so missing
    pattern nodes are reported as `SpecMiss` instead of dropped silently,
    protecting fail-closed tooling clients beyond type sites.
  - Carried `WrittenRef::extra_flags` through PCH snapshots (`FORMAT_VERSION`
    236) and C++20 module declaration images (`IMAGE_VERSION` 130),
    validating unknown bits and `REF_WOULD_BE_DEPENDENT` invariants
    (clear on `REF_DEPENDENT` and entity-less entries) on restore/decode.

### Fixed (WP-4034)

- An explicit instantiation definition of a class template no longer
  reports a spurious "duplicate explicit instantiation" error for a member
  class that is declared and later defined (a forward declaration in the
  class followed by its definition, in class or out of class): each member
  class is instantiated once, as in clang. The regression never shipped
  in a release.

### Fixed (WP-3861)

- An in-class explicit specialization of a constructor or `operator=`
  template of a class template (`template<> W(short) {}`, CWG727) is now
  the instantiated member template's specialization in every
  instantiation of the class, so it keeps the template's `explicit` /
  `explicit(expr)` ([temp.expl.spec]/2, [dcl.fct.spec]/3): conversions,
  copy-initialization and overload resolution no longer treat it as a
  converting constructor. One that only an instantiation deduces
  (`template<> Q(T)` of `template<class U> Q(U *)`) is matched there,
  also when the class template comes from a module built with
  `-fkiln-bmi-image`. An out-of-class `template<> template<>
  W<int>::W(short) {}` redefines that specialization; with a single
  `template<>` the definition matches no declaration, as in clang.

### Added (WP-4001, stage 1b)

- Narrowed rule K (`K′`, accept arm `+C:K-bases`, spec/ast.md §4.3.1 Table C
  row K) in `View::classes_around_k` for both `FriendView` and namespace
  counterfactual stability (`lookup_in_namespace`): classes with closed, bound
  base hierarchies (including CRTP class-template facades) now answer when no
  checked unqualified declarator name or non-global `as_if` head is held by any
  base, primary pattern, partial specialization, explicit specialization,
  injected-class-name, or enclosing class `using`-shadow. Splits the former
  `-C:K-bases` refusal into `-C:K-base-name`, `-C:K-base-open`,
  `-C:K-base-found`, and `-C:K-using`.

### Added (WP-4001, stage 1a)

- `kiln_ast::FriendView` (`FriendView::new`, `FriendView::binding`, `AsIf`,
  `BeforeFriend`, `FriendAnswer`, `FriendRefusal`, spec/ast.md §23.8) answers
  view-aware friend binding under a counterfactual namespace view for tooling
  clients (stage 1a: frozen prefix `F0`, unqualified function friends `U`,
  unqualified friend function templates with no same-name template `UT∅`, and
  namespace-qualified function friends `QF` both as written and under `as_if`,
  with base-specifier rule-K refusals tallied separately under `-C:K-bases`
  apart from `-C:K`).

### Fixed (WP-4018)

- Prototype `ParmVar` declarations created while parsing a qualified
  `friend` declaration whose qualifier names a namespace or class that
  does not enclose the befriending class (friend function template
  specializations such as `friend constexpr int ::acme::g<>(C);`,
  deduced member template specialization friends, special-member
  friends, `[temp.friend]/5` member friends, nested function-type
  parameters, class template pattern and instantiation friends, and
  error-recovery paths) are now adopted by the `Friend` declaration (or
  the befriending class on error recovery) rather than left owned by the
  qualifier scope, so `written_refs` `enclosing` chains, `lexical_ctx`,
  `enclosing_namespace`, and `is_tu_local` resolve to the befriending
  class consistently with unqualified friend declarations (spec/ast.md
  §18.3).

### Fixed (WP-4010, WP-4011)

- **WP-4010:** Constrained lambdas written directly inside a `requires { ... }`
  expression in a `template for` body (in both non-template and template
  functions, with trailing or template-head `requires`-clauses,
  `requires`-expression parameters, nested `template for`, local iteration
  `constexpr` variables, compound requirements, and nested `requires`
  expressions) now resolve enclosing expansion variables `I` and iteration
  locals `K` instead of evaluating to `false`. `constraint_has_enclosing_fn`
  and `Substituter::seed_enclosing_params` now unwrap transparent
  `RequiresExprBody` contexts, and `expr_has_target` descends into
  `RequiresExpr` requirements (zero PCH/BMI schema change).
- **WP-4011:** Returning a `constexpr` expansion variable `I` (or local
  `constexpr` variable `K`) by value from a generic lambda with a deduced or
  dependent non-reference return type (`[](auto) { return I; }(0)`,
  `[]<class T>(T) { return I; }(0)`, `-> decltype(auto) { return I; }`) no
  longer emits a bogus `"variable 'I' cannot be implicitly captured"` error
  before return-type deduction inserts `LValueToRValue` (`[basic.def.odr]/5`).
  Actual odr-uses (address-of `&I`, reference bindings, reference return
  types, parenthesized `decltype(auto)` return `(I)`, array decay, and
  non-`constexpr` variables) continue to diagnose implicit-capture errors.

### Fixed (WP-4023, WP-4024)

- Elaborated friend template-ids record the using-declaration that
  supplied the template name, including on instantiated friends.
- A friend declared in a nested local class can bind a tag from the
  enclosing local class's members, bases or using-declarations.

### Added (WP-4004)

- `Ast::udir_path` reports the first verified using-directive path of a
  written reference, including type, variable, namespace and qualified
  names. Its status is independent of exhaustive lookup routes.

### Fixed (WP-4021, WP-4025, WP-4026)

- Array types from cached variable-template specializations complete from
  a later definition when an expression needs the bound.
- Qualified friend declarators search the named scope before looking up
  parameter names from the friend's enclosing scopes.
- Rejected block-scope qualified function declarations keep their
  parameters in the lexical declaration's context.

### Fixed (WP-3996)

- Function template specializations begin their redeclaration chains at
  the first written explicit declaration, in that declaration's file.
- Declaration images use version 126 for the written specialization
  records and their carried default-argument references.

### Added (WP-3997)

- `kiln_driver::visibility_options` and `kiln_codegen::visibility_options`
  expose AST visibility inputs from parsed arguments and code generation
  options, respectively.

### Fixed (WP-3902, WP-3941)

- **WP-3902:** In a template pattern, a `new`-expression whose allocated type
  is non-dependent now analyzes each non-type-dependent, pack-free part in the
  pattern instead of deferring the whole expression to `dependent_new`:
  non-dependent and value-dependent-only initializers (`new (buf) X(4)`,
  `new (buf) H2(4)`, `new (H2)(N)`, `new (H2){N}`, `new (buf) X{4}`,
  `new (buf) int(4)`, `new (buf) auto(4)`, `new (buf) X[2]{...}`,
  `new (buf) X[]{...}`) build their semantic initializer (`CXXConstructExpr`,
  `InitListExpr`, `CXXParenListInitExpr`, scalar initializer) and diagnose
  ill-formed non-dependent initializers or incomplete allocated types in the
  pattern, matching clang; dropped the three `tests/extents/kinds.txt` quirks.
  - Written-refs contract (`spec/ast.md` §18.13.6): `operator new` now resolves
    at the template definition with no per-specialization rows whenever the
    allocated type, array bound, and placement arguments have no dependent
    allocated type, dependent array bound, or type-dependent/unexpanded-pack
    placement operands (even when the initializer is dependent or a placement
    argument is value-dependent).
- **WP-3941:** Hardened PCH lazy disk path resolution and BMI `disk_path`
  validation with zero schema change:
  - Restored PCH `Origin::Lazy` buffers with relative paths now open against
    `SourceManager::work_dir` (matching `same_disk_file`) instead of the
    process's current directory, and `SourceManager::set_work_dir` rebuilds
    `by_path` against `work_dir` when a fixed directory is applied to a
    manager containing relative disk paths.
  - `kiln_pp::bmi::read` now rejects any non-empty relative
    `CapsuleFile::disk_path` as `BmiError::Corrupt("relative disk path")`
    while continuing to accept empty `disk_path` for virtual/in-memory buffers.

### Fixed (WP-3972, WP-3975, WP-3981)

- **WP-3972:** Explicit instantiation of in-class `= default` special members
  (default/copy/move constructor, copy/move assignment, destructor),
  in-class and out-of-line defaulted comparisons (`operator==`,
  `operator<=>`), and defaulted members of nested class templates
  (`Outer<int>::Inner`, `Outer<int>::InnerT<long>`) now succeeds without
  requiring a prior enclosing class explicit instantiation and without
  falsely reporting them as undefined member functions. Special-member
  explicit instantiations also allow omitting `noexcept` per
  `[except.spec]/4` while diagnosing mismatched exception specifications,
  and match `clang++-19`/`clang++-22` IR linkage (`linkonce_odr` on use for
  in-class `= default`, `weak_odr` eagerly for out-of-line `= default`) on
  both `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`.
- **WP-3975, WP-3981:** `Substituter::record_member_constraints` now captures
  and composes enclosing local-declaration mappings into a transient
  `FnState::member_constraint_locals` table on the outermost open function (seeded
  during `constraint_subst` and propagated to lambda function-pointer
  conversion thunks and implicit `operator==`). Deferred lambda and
  local-class requires-clauses inside `template for` now resolve expansion
  variables (`I`) and iteration locals (`K`) cleanly in both template and
  non-template functions (including before the enclosing non-template
  function's body finishes parsing, inside `requires { g(0); }` checks on a
  local lambda variable, and across nested `template for` and nested generic
  lambdas), with zero PCH/BMI schema changes.
- **Constraint hard-error diagnostics:** `act_on_requires_clause` now drops
  parse-time invalid requires-clauses (e.g. non-`bool` non-dependent atomic
  constraints or unexpanded parameter packs) instead of attaching an error
  expression that caused a redundant follow-on `"no matching function"`
  diagnostic at call sites; `sema_non_bool_atomic_constraint` and
  `sema_non_constant_constraint` are now treated as `NoSFINAE`
  (`is_sfinae_report`) so hard constraint errors inside SFINAE /
  `requires`-expressions are reported immediately (never silently cached in
  `sat_cache` or `atom_cache`, cached on printed hard error only under
  `-fclang-compat=22` and re-checked per use under `-fclang-compat=19`);
  `ensure_template_constraints` returns early on `sat_hard_error_diagnosed`
  (suppressing redundant `"constraints not satisfied for class/variable/alias
  template"` diagnostics without ever accepting invalid code silently); and
  `sema_non_constant_constraint` attaches Oven constant-evaluation failure
  notes (`with_failure_notes`), matching `clang++-19` and `clang++-22`.

### Fixed (WP-3979, WP-3986b)

- Diagnose conflicting `thread_local` and `register` declaration specifiers
  in either order.
- Keep block-scope `extern` initializer checks after a conflicting `auto`
  type specifier, including C23's missing initializer diagnostic. Mark a
  variable with a rejected initializer invalid before checking later uses.
- Check the initializer of a static data member declared `consteval` as
  `constexpr` after diagnosing the invalid specifier.
- Preserve the deleted state when `= delete` redefines a function with a
  body, so unqualified and qualified calls diagnose the deleted function.
  Deduction from a rejected function template reports a substitution failure.
- Identify a previous class member definition in redeclaration notes,
  including when its body is pending delayed parsing.

### Fixed (WP-3951, WP-3952, WP-3955, WP-3956)

- **WP-3951:** Out-of-class `inline` definitions of a class's key function
  (including virtual destructors and explicit specializations) now emit both
  the key function and the class's vtable, VTT (when virtual bases are
  present), and RTTI (when enabled) as `linkonce_odr` with comdat even when
  unused, matching clang 19 and 22 on AArch64 and x86-64 (while in-class
  virtual functions and anonymous-namespace classes remain omitted when
  unused).
- **WP-3952:** `__attribute__((weak))` written only on an out-of-class
  template member definition seen before `extern template` now propagates
  onto the instantiated member declaration so calls emit `declare extern_weak`
  (while reverse order stays `external`), out-of-class weak static data
  member definitions emit `weak` with comdat, and defined `weak` inline
  template members/functions under `extern template` emit `weak` definitions
  without trivial comdats (keeping `C5`/`D5` structor comdats).
- **WP-3955:** Classes carrying `__attribute__((weak))` (on a forward
  declaration or definition) and classes transitively deriving from them now
  emit `_ZTI` and `_ZTS` as `weak_odr` in a comdat while keeping normal
  vtable linkage (`_ZTV`/`_ZTT`), matching clang 19 and 22 in both ordinary
  translation units and C++20 module interface/importer units (and staying
  `linkonce_odr` under `-fno-rtti`).
- **WP-3956:** Lambdas inside `decltype(...)` or `noexcept(...)` in variable
  initializers, default member initializers, or default arguments now clear
  clang's `LambdaContextDecl` so they fall back to their enclosing
  `DeclContext` (e.g. `template <class T> auto dv = decltype([]{ return 7; }){};`
  emits `_ZNKUlvE_clEv` and `_Z2dvIiE` as `internal`, `inline auto di = ...`
  emits `"_ZNK3$_0clEv"` and `@di` as `internal`, `S<int>::ds` emits
  `_ZNK1SIiEUlvE_clEv` as `linkonce_odr`, and `ns::ndv<int>` emits
  `_ZNK2nsUlvE_clEv` as `linkonce_odr`), while preserving direct lambdas,
  `sizeof(...)`, function-template signatures, and default template arguments.
  File- and namespace-scope alias templates and variable-template declared
  types substitute in the use site's context (matching clang's
  `CheckTemplateIdType` / `BuildVariableInstantiation`), and non-member
  variable-template definition instantiation (`InstantiateVariableDefinition`)
  re-substitutes the pattern's declared type in the variable's own context
  (immediately for `constexpr`/reference/`const`-integral/placeholder variables
  and at end of TU otherwise), keeping namespace lambda numbers aligned across
  TUs and giving file-scope specializations (`gvt<int>`, `pv<int*>`,
  `Box<decltype([]{})> counter<int>`) `internal` linkage.

### Added (WP-4003)

- `Ast::friend_binding` exposes the lookup rule, first bound declaration,
  selected using-declaration, and introduction status for friend patterns
  and instantiations.
  `-fkiln-dump-friend-bindings` prints those decisions.

### Fixed (WP-4009)

- Unqualified class-key friend declarations can name classes reached through
  using-directives whose nominated names appear in the nearest enclosing
  namespace. Lookup records the selected class and prefers a using-declaration
  in that namespace when it reaches the same class.

### Fixed (WP-4000)

- File-scope `asm` declarations now record their own declaration extent,
  including inside namespaces and linkage specifications.

### Fixed (WP-3919, WP-3920)

- The written-reference table records the per-specialization rows of
  the template-head of a member template of a class template (a
  non-type parameter's dependent type such as `typename T::X *Q` or
  `T::template Z<int> *Q`, and a default type argument such as
  `class U = typename T::X`, in member function, class, alias and
  variable templates, at any depth and in partial specializations):
  the rebuilt type the class's instantiation makes is now written where
  the pattern's was, so the member template specialization finds the
  pattern's entry. Diagnostics in such a substitution now point at the
  name as written, as clang's do (spec/ast.md §18.9.2, §18.9.4).
- The dependent names of a deduced placeholder's type-constraint
  (`C<typename T::X> auto` for a variable in a function template's
  body, a function template's return type and a variable template) get
  their per-specialization rows (spec/ast.md §18.9.4).
- A dependent template name written as a template template argument
  or default (`Def<T::template Z>`, `template <class> class Tm =
  T::template Z`, also in a member template's, an alias template's, a
  concept's or a generic lambda's head and as a pack expansion) gets its
  per-specialization rows; before, it got none (spec/ast.md §18.9.4
  "Template names"). Dependent types in a generic lambda's head in any
  templated context get theirs too (spec/ast.md §18.9.1
  "Completeness").
- A recording site for a dependent type, template name, using-declarator
  or dependent identifier-named friend specialization that cannot find
  the pattern entry it substituted no longer drops the row silently: it
  notes a
  miss, which `WrittenRefs::spec_misses()` exposes, the dump prints as a
  `spec-miss` line, and PCH snapshots and module images carry
  (`FORMAT_VERSION` 229, `IMAGE_VERSION` 125). For those entries, with no
  misses, no rows means never substituted; spec/ast.md §18.9.1
  "Completeness" lists the entries covered, the ones not covered yet
  (dependent expressions) and the exemption for a redeclaration's
  template-head.
- A dependent elaborated-type-specifier (`struct T::Y *p`, `friend
  struct T::Y;`) gets its per-specialization rows; before, it got none.
- A dependent type written more than once in a template (`typename
  T::X a = typename T::X{};`, two functional casts, an alias template's
  or base-specifier's `P<typename T::X, typename T::X>`, two type
  requirements, a concept-id's arguments, a qualifier in an
  expression's template arguments) gets its row at each occurrence;
  before, the rows of all landed on the nearest one and the others got
  none. An occurrence chosen by distance alone among several notes a
  miss and records no row, and diagnostics for a type in an expression
  point at its own occurrence (spec/sema-templates.md §5.8, spec/ast.md
  §18.9.4). A conversion function's type, an enumeration's base, a
  friend's type, a variable template's declared type and the parameter
  and return types a call with explicit template arguments substitutes
  each resolve at their own occurrence, also through a PCH. An
  occurrence outside the scope that applies is a guess too, however
  many there are, and so is a dependent template name's.
- The types written in an out-of-line member function's definition
  (a conversion function's type after `operator` included, also when
  the in-class declaration spelled it through a typedef or an alias
  template; carried by PCH snapshots and module images), a static
  data member's out-of-line definition, a function template defined
  after its declaration, every other declaration of a variable template
  (`template <class T> extern typename T::Y vt;`) and a member variable
  template's out-of-line definition (its type and array bound) get their
  own per-specialization rows, keyed by the member or specialization;
  before, they got none, or a row on the first declaration's
  occurrence. A member variable template's in-class declaration, its
  in-class partial specialization, a member alias template of a class
  specialization and a default template argument inherited from a
  forward declaration find their own occurrence (spec/ast.md §18.9.1,
  spec/sema-templates.md §5.8). A redeclaration's noexcept-specifier is
  not covered yet. A friend function template declared or defined in a
  class that is not templated gets its rows too.
- A default template argument inherited by a member template's
  out-of-line definition (of a class template specialization, a nested
  member template, a member of a partial specialization) is diagnosed
  at its own occurrence after the `=`, as clang does; before, at another
  occurrence of the same dependent type.
- `std::meta::substitute` keeps the rows of the template-id it forms
  (an alias template's aliased type, a default template argument, a
  concept's requirements), keyed by the template; before, they were
  dropped with its SFINAE frame (spec/ast.md §18.9.2).

### Added (WP-3957)

- Token-less selection rows name their holder, requested by a refactoring
  client (spec/ast.md §18.15.1): `TokenLessSelection::holder` (48 bytes)
  is the declaration whose definition holds the implicit use, by the rule
  of a written name's `enclosing` (§18.3): the defaulted comparison, the
  decomposition declaration of a structured binding, else the function,
  lambda, variable or class holding the construct, narrowed by the same
  claims; a per-specialization row is held by the pattern's holder (as
  its expression rows are), `spec=` naming the specialization.
  `-fkiln-dump-written-refs` prints it as `in=`. Carried through PCH
  snapshots (`FORMAT_VERSION` 228, with `Sema::written_tl_patterns`,
  the pattern declarations of instantiated locals and closures) and
  module declaration images (`IMAGE_VERSION` 124). A coroutine's implicit
  initial and final suspend rows are held by the coroutine even when its
  first `co_await` is in a variable's initializer.

### Fixed (WP-3957)

- A defaulted comparison's subobject rows whose operator was found by
  ordinary lookup printed `routes=incomplete` even in a non-template
  class: the routes of the lookup captured at the `= default` are now
  kept with it (`CompareState::ord_routes`), so they are complete where
  the same operator expression written there would be (through a
  using-declaration, a direct using-directive or a using-directive
  chain, spec/ast.md §18.16.4).

### Added (WP-3918)

- `-fkiln-written-ref-marks` (with `-fkiln-written-refs` implied;
  `FrontEndOptions::written_ref_marks`): the written-reference table
  records, per row, how many declarations the unit held when the lookup
  that made the row ran (a member body's and a default member
  initializer's names at the outermost class's end), a bit for a
  block-scope using-directive visible there, and per
  per-specialization row the declaration count when its instantiation
  ran argument-dependent lookup; plus the unit's using-directives in
  declaration order with their scopes. Rows made without a lookup read
  `NoContext`; rows from a module image read `Imported`. The dump prints
  `mark=`, `adl-mark=`, `block-udir`, the directive lines and a summary;
  PCH snapshots carry the marks (`FORMAT_VERSION` 227). Off, memory, the
  snapshot and the dump are unchanged (spec/ast.md §18.17).

### Added (WP-3962)

- Written references to unqualified non-member functions now record
  ordinary lookup routes in non-call expressions, including when a
  target type selects an overload. Missing definition-time evidence is
  reported as incomplete.

### Fixed (WP-3953, WP-3954)

- **WP-3953:**
  - Enclosing `static constexpr` / `constexpr` local variables, local
    enumerations, and local classes declared inside a function template,
    generic lambda, or class template member function now resolve when
    named in a nested lambda's or local class member's deferred
    requires-clause (both during the enclosing body's instantiation via
    `InstFrame::subst_locals` and afterward via body traversal in
    `map_enclosing_locals`, including returned lambdas and function-pointer
    conversions, with no PCH/BMI schema change). Constrained local entities
    inside an enclosing function bypass the cross-entity `atom_cache` (so
    distinct `template for` iterations cannot reuse another iteration's
    atom evaluation) and instead cache concrete multi-level satisfaction in
    `sat_cache` keyed by `(tmpl, canonical_args)` so repeated calls to the
    same local lambda or local-class member hit the cache.
  - Capture-defaults (`[=]` / `[&]`) in a lambda's post-parameter
    declarator clauses (`noexcept`, trailing return type, trailing
    requires-clause) are now checked in the call operator's function
    context (accepted at namespace scope, matching clang 19 and 22),
    `RequiresExprBody` is unwrapped for the local-lambda capture-default
    check under `-fclang-compat=19` (matching clang 19 while preserving
    clang 22's rejection unless `this` is capturable), and
    `this_capturable` now checks open post-introducer lambdas so an
    uncapturing enclosing lambda inside a member function or default member
    initializer blocks `this` capture under clang 22.
  - Verified `-Wextraneous-template-head` against `clang++-19` (plain
    warning, no group) and `clang++-22` (default-error warning in
    `-Wextraneous-template-head` across C++11–C++23, downgraded by
    `-Wno-error=extraneous-template-head` and silenced by
    `-Wno-extraneous-template-head`); kiln already matches both.
- **WP-3954:** Explicit instantiation of a class template specialization
  (`template struct O<int>;` / `extern template struct O<int>;`) now
  propagates member specialization kind and point of instantiation onto its
  defined non-template member functions (including `= default` and
  `= delete`), static data members (out-of-line, `inline`, `constexpr`),
  and member classes recursively in `instantiate_members_of`, skipping
  friends, undefined members, explicit specializations, and
  `exclude_from_explicit_instantiation` members. Duplicate explicit
  instantiations (`[temp.spec.general]/5`) and `extern template`
  declarations after definitions (`[temp.explicit]/11`) are diagnosed in
  both member-after-class and class-after-member orders with clang's
  unqualified member names and points of instantiation (including implicit
  uses queued prior to the explicit instantiation).

### Fixed (WP-3982)

- Unqualified using-directives resolve directly declared, unique namespace
  names without revisiting the directive graph for each name.
- Driver integration tests use fresh, isolated scratch directories and
  remove them on success.

### Fixed (WP-3958, WP-3986a)

- Diagnostic parity fixes matching clang 19 and clang 22:
  - Added `-Wextern-c-compat` (`Group::ExternCCompat`, `sema_extern_c_compat`)
    warning on C-like `struct`/`union` definitions in `extern "C"` contexts
    that have size 0 in C and non-zero size in C++ (suppressing dependent,
    templated, specialized, and instantiated records); `extern "C"` structs
    whose only member is a variable, class, type-alias, or friend class
    template still emit `-Wextern-c-compat` while member or friend function
    templates do not, matching clang.
  - Extended `[temp.pre]/6` `templates must have C++ linkage`
    (`sema_template_c_linkage`, WP-3943) recovery across explicit/partial
    specializations and nested templates inside class templates in `extern "C"`
    (WP-3986a): enclosing class templates, partial specializations, and
    explicitly specialized member classes in the same `extern "C"` block
    suppress duplicate nested template diagnostics (including inside deferred
    member function bodies), while function templates and generic lambdas in
    `extern "C"` still diagnose nested local-class member templates, matching
    clang 19 and 22.
  - `internal_linkage` attribute checks (`check_internal_linkage_attrs`) now
    consult `attr_merge_prev` so invalid variable and out-of-line static data
    member redefinitions after a definition emit the `-Wignored-attributes`
    `"attribute declaration must precede definition"` warning before the
    redefinition error, while function redeclarations after a definition emit
    `"'internal_linkage' attribute does not appear on the first declaration"`.
  - Overload candidate filtering (`is_invalid_candidate`) keeps invalid
    redefinitions of already-valid functions (whose canonical declaration is
    valid) in free-call, member-call, operator, and address-of-overload sets
    and candidate notes, while marking return-type-only redeclarations
    (`sema_ovl_diff_return_type`) invalid so they neither duplicate candidate
    notes nor cause spurious ambiguity.
  - Conflicting storage-class and `constexpr`/`consteval`/`constinit`
    specifier combinations (`cannot combine with previous '...' declaration
    specifier`) no longer mark the `DeclSpec` invalid, keeping the preceding
    valid specifier so subsequent calls and uses (such as `extern mutable int
    bl(int); bl(1, 2);`) are still checked.
  - PCH snapshot `FORMAT_VERSION` bumped to 231 (batch 8) for `sema_extern_c_compat`
    (`Group::ExternCCompat`) and removal of `HeadBuild::c_linkage`; no BMI
    capsule or BMI image schema changes.

### Added (WP-3963, WP-3970, WP-3971, WP-3977)

- Preprocessor provenance and skipped-macro recording in the opt-in
  preprocessing record (`-fkiln-pp-record`) plus builtin-macro inspection,
  requested by a tooling client (`spec/pp.md` "Preprocessing record"):
  - **WP-3963:** An identical `-D` redefinition of an active predefined macro
    (e.g. `-D_GNU_SOURCE` on `linux-gnu` C++ or `-D__STDC_HOSTED__=1`)
    preserves `DefSource::Predefined` instead of switching to
    `DefSource::CommandLine`. Added a 1-byte `Provenance` bitflag
    (`EMPTY`, `CMDLINE`, `PREDEFINE`, `ALL`) propagated transitively across
    conditionals (`PpRecord::cond_provenance`, `#if`/`#ifdef`/`#ifndef`/
    `#elif*`/`#else` chains and nested groups), across `#include` boundaries
    via `FileFrame::base_prov`, definitions (`Definition::provenance`),
    `#undef`s (`Undef::provenance`, sorted `undef_prov`, `skipped_macro_prov`
    for skipped `#define`/`#undef` inside provenanced conditionals without
    mutating `Interner`, and `push_prov` preserving `-U`/skipped provenance
    across `push_macro`/`pop_macro`), and inclusions (`Inclusion::provenance`,
    including `SkippedGuard` guard provenance and `SkippedOnce` `once_prov`
    from `#pragma once`), with zero size growth on `Definition` (32 B),
    `Undef` (24 B), `Conditional` (20 B), and `Inclusion` (72 B).
  - **WP-3970:** `#define` and `#undef` directives inside skipped conditional
    groups (including nested dead groups and skipped `#else`/`#elif`
    branches) are now recorded in `PpRecord::skipped_macros()`
    (`SkippedMacro`, `SkippedMacroIx`, `SkippedMacroKind::{Define, Undef}`,
    `Full` scope only), kept strictly separate from `defs()`, `undefs()`, and
    `MacroTable`. Uses read-only `Lexer::peek_macro_name_readonly` (linear
    in macro-name length, matching live `kiln_lex` identifier rules for UTF-8
    tables, UCNs, line splices, comments, and encoding prefixes), with zero
    `Interner` / `Lexer` perturbation, zero diagnostics on malformed skipped
    directives, and zero cost when recording is off or in `Structure` scope.
  - **WP-3971:** `#define`, `#undef`, inclusion, and conditional directives
    inside files entered via `-include` or `-imacros` (and transitively any
    files `#include`d from them at any depth) carry `DefSource::ForcedInclude`
    and `Provenance::CMDLINE`, preserving their physical file keys and include
    contexts while propagating command-line provenance into downstream
    conditionals and skipped-once/guard inclusions.
  - **WP-3977:** Exposed `MacroDef::builtin(&self) -> Option<Builtin>` so
    tooling clients can identify `__COUNTER__`, `__LINE__`, `__FILE__`,
    `__FILE_NAME__`, `__INCLUDE_LEVEL__`, and all other builtin macros
    directly from `MacroTable` or `PpRecord::def(id).def`.
  - `-fkiln-dump-pp-record` prints `forced-include`, `prov <flags>` (on `def`,
    `undef`, `cond`, `inc`, `skipped-inc`, `skipped-def`, and `skipped-undef`
    lines), and `skipped-def` / `skipped-undef` lines. Carried through PCH
    snapshots (`FORMAT_VERSION` 231; BMI capsules and module declaration
    images do not carry `PpRecord` and are unchanged).

### Fixed (WP-3946)

- Aggregate and union constants containing vectors whose LLVM IR ABI
  alignment exceeds C++ record alignment (such as `<3 x double>`,
  `<4 x double>`, `<2 x fp128>`, and `<3 x fp128>` on AArch64, where C++
  vector alignment caps at 16 bytes) now emit packed IR struct constants
  `<{ ... }>` with explicit padding matching `sizeof(T)`, fixing wrong
  array element strides (e.g. `ga[1].tail` reading padding `0` instead of
  the element value).
  - Removed the erroneous 16-byte ABI alignment cap on `D::Vector` in
    `Cg::ir_layout`, matching LLVM's uncapped `DataLayout` vector alignment
    on both AArch64 and x86-64.
  - Routed `Cg::union_const` through `build_struct_const` so union
    constants with an active member whose IR alignment does not divide the
    union size (or 1-byte tail padding) emit packed literal structs.

### Fixed (WP-3969, WP-3976)

- **WP-3969:** Overloaded assignment and compound-assignment operators (`=`,
  `+=`, `-=`, `*=`, `/=`, `%=`, `^=`, `&=`, `|=`, `<<=`, `>>=`) invoked in
  operator notation (`CXXOperatorCallExpr`) now evaluate their right-hand
  operand before their left-hand operand in both constant evaluation (Oven)
  and runtime codegen across member, non-member, explicit-object-parameter
  (`deducing this`), virtual, trivial, by-value, reference, and `sret` forms
  (`[over.match.oper]/2`, P0145R3), while `<<`, `>>`, `[]`, `->*`, `,`, `&&`,
  `||` and explicit `.operator=(...)` / `operator+=(...)` calls keep
  left-to-right order (matching clang 19 and 22 on aarch64 and x86_64).
- **WP-3976:** Gated union active-member activation by assignment during
  constant evaluation on C++20+ (`P1330R0`), rejecting active-member changes
  in C++17 and earlier with clang's exact `assignment to member ...` /
  `member call on member ...` notes while keeping assignments to the already
  active member and whole-union trivial copy/move assignments valid; restored
  C++14 RHS-first evaluation for inline trivial `operator=` in Oven.

### Fixed (WP-3947, WP-3948, WP-3940)

- **WP-3947:** Constexpr union active-member activation (`Op::SetActive`) and
  active-member checks (`Op::ActiveCheck`) are now deferred until the full
  lvalue chain—including array subscript indices—has been evaluated, so
  expressions such as `u.b[(u.a[0] = 7, 1)] = 5;` and `u.b[u.a[0]] = 5;`
  activate `b` at store time after evaluating the index (and reject reading
  `u.a[0]` afterwards), compound assignment / increment / read checks see
  index side effects, parenthesized/comma/conditional LHS forms outside
  `S(E)` do not change the active member, and trivial `CXXOperatorCallExpr`
  `operator=` evaluates its RHS before its LHS per `[expr.ass]/1`.
- **WP-3948:** Fixed literal-type and C++20 `constexpr` destructor checks for
  classes with virtual bases (`[basic.types.general]/10`, `[class.dtor]/9`):
  `Sema::has_constexpr_dtor` and `special_member_bits` now check subobject
  `constexpr` destructors recursively in C++20 for implicit and in-class
  defaulted destructors (rejecting unions and anonymous-union structs holding
  a class with a virtual base as non-literal, and rejecting defaulted
  `constexpr` destructors on wrappers), require `TRIVIAL_DTOR` before C++20
  (so defaulted virtual destructors are not literal in C++17), and print
  anonymous-union field types in `note_non_literal_field`.
- **WP-3940:** Under C++20+, `Oven::has_constant_destruction` now skips
  `Op::SetVptr` on unbacked `Origin::External` objects during `destroy_var`,
  so local objects with an implicitly- or explicitly-`constexpr` defaulted or
  empty virtual destructor have constant destruction and emit no destructor
  call (matching clang 19 and 22 on both aarch64 and x86_64), while virtual
  calls on non-`const` objects inside a destructor still read the missing
  vptr and keep the call.

### Fixed (WP-3927, WP-3936, WP-3944)

- **WP-3927:** Block-scope function declarations (including overloaded
  operators such as `operator==`, literal operators such as
  `operator""_k`, and declarations matching hidden friends) inside
  function-template instantiations, class-template member functions, and
  generic lambdas now chain onto their enclosing namespace-scope entity
  in either order (`find_prev_function` now searches `redecl_candidates`
  with full `DeclName`, records block-scope operators/literal operators
  in `local_externs` and `Scope::local_names`, defers dependent-type
  block-scope function matching until instantiation, preserves
  `FnStorage::Extern` in `pattern_declspec`, and remaps pattern
  block-scope operator declarations in `Substituter::oper_rebuild_set` /
  `remap_oper_set`; found by a tooling client). No PCH or module image
  schema change.
- **WP-3936:** Block-scope `extern` declarations inside `extern "C"`
  blocks (member functions, lambdas, lambdas in namespaces, members of
  classes in unnamed namespaces, lambdas in member functions, and
  generic-lambda instantiations; covered by WP-3923 + WP-3927; found by
  a tooling client) now also report clang 22's `conflicting types`
  diagnostic on return-type mismatch (`enclosing_linkage_lang` instead
  of `ctx_is_extern_c`) and diagnose non-dependent `extern "C"`
  conflicts in generic lambdas in either order, while leaving
  non-`extern "C"` block-scope declarations and non-`extern` locals
  unchained. No PCH or module image schema change.
- **WP-3944:** `extern "C"` internal-linkage separation (A1:
  `__attribute__((internal_linkage))` in separate namespaces inside
  `extern "C"`) and friend-in-`extern "C"` cross-namespace chaining
  (A2), covered by WP-3921 and WP-3922, verified with AST redeclaration
  chain tests and clang-19 `nm` parity.

### Fixed (WP-3949)

- `cargo xtask release-gate run` deleted `oss-llvm_clang`'s build tree as
  soon as the row finished, so `oss-llvm_selfhost`, which builds with that
  tree's clang, failed at once with "which is not built". A row's build
  tree is now kept while a pending row (one this run has not started, or
  any row without a done record for this commit and `kiln++`) is staged on
  it (`stage_of`), and deleted after the last such row has run; a run that
  ends with a kept tree prints its path and size. A staged row whose
  parent's tree is gone, or whose parent is not done for this commit and
  `kiln++`, fails before building and names the `--step <parent>,<row>
  --redo` command to run (spec/harness.md "Release gate").

### Fixed (WP-3950)

- A constant union whose active member is a bit-field (`union { int i : 3;
  long l; }` initialized with `.i = 1`) is emitted as clang emits it: one
  `i8` per byte the bit-field covers, with the bits outside the field zero,
  then the padding (`{ i8 1, [7 x i8] undef }`), instead of the bit-field's
  storage unit type (`{ i32 1, [4 x i8] undef }`). The same holds for arrays
  of unions, unions in classes, a local's `__const` copy, template parameter
  objects and C. A one-byte union tail is `i8` padding, not `[1 x i8]`, as
  in clang (spec/codegen.md "Constants").

### Fixed (WP-3866)

- The written-reference table's ranges are half-open and ordered in one
  location space (spec/ast.md §18.2.1). A name re-measured from the
  source text in an included header (a specialization or instantiation
  target, a deduction guide's or constructor's declarator-id) no longer
  gets an end before its start. A name with non-ASCII characters is
  measured whole, and a name followed by Unicode whitespace ends at the
  name. An operator-function-id or conversion-function-id whose
  `operator` a macro spells while the next token is written in the file
  (`R{}.OP==(r)` with `#define OP operator`) is recorded as the file
  characters from the invocation through that token
  (`SourceManager::one_space_range`). A name with a universal-character-name
  (`caf\u00e9`, `\U...`, `\N{...}`) or a line splice is measured whole, not
  up to its first backslash.
- A name that is not one run of source text in one location space
  (`operator` before an `#include` whose header spells `==`; a macro
  invocation that spells more than the name, `W(R{}.OP) == r`; a name
  built by `__VA_OPT__` with text after it in the body) is recorded with
  its first token as the range and flagged inexact (`REF_INEXACT`, dumped
  `inexact`). The first case crashed a debug build; the others recorded
  text that is not the name. The check fails closed: a name of more than
  one token that is longer than the parser's 32-token window, an
  `#include` or directive between two of its tokens, tokens from two
  arguments of one macro invocation (`P(operator, ==)`, also through a
  nested macro, `#define P(a, b) I(a) b`, or with a body token between
  them, `PK(operator, int)` with `#define PK(a, b) a const b`), an empty
  macro expansion between a token and the edge of its argument
  (`W(operator EF(junk)) ==`, `W(EF(junk) operator) ==`, also behind a
  `//` comment), an argument whose invocation spells other arguments
  that the body drops (`W(SEL(junk, operator)) ==` with
  `#define SEL(a, b) b`), a function-like macro whose body spells a
  token of the name while its arguments are not blank
  (`OPN(junk) ==` with `#define OPN(z) operator`, `operator EQF(junk)`,
  a directive between its parentheses), and a range of a macro body that
  would cover a parameter (`M2(R{}, ==)` with
  `#define M2(o, x) o.operator x`) also make it inexact.
- A constructor's or destructor's ref-qualifier error in a header
  entered twice is reported once per entry, as clang 19 does; it was
  reported once.

### Added (WP-3866)

- `KILN_VERIFY_WRITTEN_REFS=1` records the written-reference table and
  checks every entry against the range contract at the end of the unit
  (error `drv_verify_written_refs`), as `-fkiln-dump-written-refs` also
  does. `SourceManager::loc_in_range_of` and
  `SourceManager::one_space_range`, `SourceManager::gap_range`, and
  `kiln_lex::is_unicode_whitespace`.

### Added (WP-3961)

- Written-reference lookup routes (spec/ast.md §18.16.4): an unqualified
  call or operator found through using-directives gets one complete
  `Ordinary` route per directive path instead of `routes=incomplete`:
  several directives nominating the same namespace (in one scope, as a
  source file and a file it includes both write, or in a block scope, an
  enclosing namespace and an inline namespace) give one route each, and a
  chain of directives (`b` nominates `c`, `c` nominates `a`) gives one
  route naming the whole path, a diamond one route per path, a cycle no
  extra route. `scope` follows [namespace.udir]/2 (the nearest namespace
  enclosing the nominated namespace and the first directive's scope).
  Routes through directives are ordered by their directives in
  declaration order.
- `RouteKind::Ordinary::udir` is now an `Option<UdirPath>`:
  `UdirPath::One(DeclId)` for one directive, `UdirPath::Chain(UdirChainId)`
  for two or more (interned; `WrittenRefs::udir_chain`), with
  `WrittenRefs::udir_path` and `WrittenRefs::route_udirs` returning the
  directives as a slice either way. The dump keeps `udir=X` for one
  directive and prints a chain as `udir=X>Y`. Carried by precompiled
  headers (snapshot format 225) and module images (image version 123).
- Unqualified lookup with many using-directives in scope: the walk's
  directive set is indexed by hash and the directives consumed at a scope
  are taken in one pass (each was a linear scan per directive).

### Added (WP-3959)

- Written references: `route_state(id) -> RouteState { NotInScope,
  Complete, Incomplete }` (with `spec_route_state`, `subst_route_state`,
  `token_less_route_state`, `route_state_of`, and the
  `Ast::token_less_route_state` forwarder), a three-valued read of a
  row's lookup routes. spec/ast.md §18.16.1 now states that a route set
  is present on every row it puts in scope and absent otherwise, so
  `NotInScope` means "not a lookup of this kind", never "unknown"; the
  route invariant test checks it (presence invariant P) over the
  written-reference corpus, and an ignored variant over
  `<bits/stdc++.h>` or any `KILN_REFS_TU`. The dump is unchanged.

### Fixed (WP-3959)

- Written references: the per-specialization row of an instantiated
  unqualified call kept only its selected function, without `how`, the
  ADL set or the lookup routes, when building the call instantiated a
  constexpr winner's definition whose own overload resolutions (an
  overloaded member call such as `c.begin()`) overwrote the
  last-resolution slot before the call's lookup was described. The
  call's rows are now kept until it is described (spec/ast.md §18.9.4,
  §18.16).

### Fixed (WP-3954, WP-3938)

- Queue template calls in default arguments at the point where a call uses
  the default, preserving Clang's deferred lambda emission order.
- Assign internal anonymous class names when their inline members are first
  mangled, before later uses consume the same counter.
- Diagnose a concept that refers to itself at the reference, with a note at
  the concept declaration, in Clang 22 compatibility mode.

### Fixed (WP-3965, WP-3968)

- Instantiate class-scope explicit specializations of member class
  templates with the enclosing class's arguments (CWG 727).
- Emit namespace-scope friend function definitions once when their
  friend declarations appear in an explicitly instantiated class template.

### Fixed (WP-3984, WP-3987)

- Reserve internal closure names for eagerly instantiated constexpr
  functions when their definitions reach codegen. Defer a non-dependent
  call's default-argument instantiations until the enclosing template is
  instantiated.
- Diagnose constrained concepts, qualified specializations in the wrong
  class, duplicate in-class variable template specializations, and storage
  classes on explicit function specializations.
- Emit members of class-scope explicit specializations when explicitly
  instantiating their enclosing class. Suppress their definitions under
  `extern template`.

### Added (WP-3885)

- Written-reference lookup routes and ADL namespace bringers, requested by
  a tooling client (spec/ast.md §18.7.4, §18.16):
  - `AdlSet` records for each associated namespace the associated entities
    (classes, enumerations, and templates of template template arguments
    per `[basic.lookup.argdep]/3.2`) that brought it via the inline
    namespace closure (`AdlSet::namespace_bringers`,
    `AdlSet::namespaces_with_bringers`).
  - Unqualified calls (including direct non-overloaded calls), operators
    (`[over.match.oper]`), literal operators (`UdSuffix`), and existing
    token-less unqualified/ADL/operator lookups record their looked-up
    names (`lookup_names`: written name plus `[over.match.oper]/3.4`
    rewritten names), all lookup routes of the selected function
    (`routes`: `Route { found, kind }` with `Ordinary { scope, udir }`,
    `AdlNamespace { ns }`, `AdlFriend { class }`, preserving
    `UsingShadow`s even on function template specializations and listing
    all routes without first-wins), and a fail-closed `ROUTES_COMPLETE`
    flag (`routes_complete`, with `spec_*`, `subst_*`, and `token_less_*`
    accessors).
  - Interned in `WrittenRefs` (keeping `WrittenRef` at 28 bytes); zero
    cost when written references are off (byte-identical tracked heap on
    `<bits/stdc++.h>`).
  - `-fkiln-dump-written-refs` prints `adl-bring=`, `names=` (when
    multiple), and `routes=`.
  - Carried through PCH snapshots (`FORMAT_VERSION` 217) and C++20 module
    declaration images (`IMAGE_VERSION` 120).

### Fixed (WP-3913, WP-3914, WP-3915)

- **WP-3913:** Freezing `long double` (`x86_fp80`) vector constants on
  x86-64 now checks each lane's initialized value length (`value_len`,
  10 bytes for x87 80-bit extended) rather than its 16-byte stride with
  tail padding in `Oven::walk`, preserving real lane values in IR
  constants, constant evaluation, NTTP equivalence, and Itanium
  mangling. `IrType::Vector` and codegen `ir_layout` also use LLVM's
  80-bit element size for `x86_fp80` vectors so structs holding odd-lane
  `long double` vectors (`ext_vector_type(3)`) emit matching tail
  padding.
- **WP-3914:** Array reference and pointer non-type template arguments
  with qualification conversions (`const`, `volatile`, `const volatile`,
  multi-dimensional arrays, struct arrays, multi-level pointer
  conversions, and known-to-unknown bound array conversions) now compare
  similar types (`TypeContext::similar`, `[conv.qual]/2`) in mangling
  `lvalue_path`, `Sema::is_subobject_ptr` / `subobject_path`,
  `nttp_value_expr`, and constant printing, emitting whole-object `cv`
  conversions instead of `so` subobjects while keeping subobject `so`
  and no-conversion forms intact.
- **WP-3915:** Unified vector byte-size calculation in `AstNames::size_of`
  and `kiln_abi::layout` onto `TargetTypes::vector_width_align_bits`
  (and fixed `_BitInt` element sizing in `AstNames::size_of` via
  `TargetTypes::bit_int_size_align_bits`), guarded by an exhaustive
  `kiln_abi` unit test covering every `VectorKind` and element type on
  AArch64 and x86-64.

### Added (WP-3935, WP-3937, WP-3945)

- **WP-3935:** Added public `Ast::is_inline_namespace(ns) -> bool` in
  `crates/kiln_ast/src/linkage.rs` right beside `Ast::is_anonymous_namespace`
  (with `AstBuilder::is_inline_namespace` delegating to it), reporting
  per-entity namespace inlineness from the original definition's
  `NamespaceData::INLINE` bit across reopenings (`false` for non-namespaces).
- **WP-3937:** Added public `Ast::alias_chain(d)` in
  `crates/kiln_ast/src/ast.rs` beside `Ast::resolve_alias`, yielding each
  intermediate `NamespaceAlias` in hop order through the final `Namespace`
  (canonical first declaration, matching `resolve_alias`), empty for
  non-aliases, bounded to `10_000` hops, reusing `using_target` with zero
  new AST storage.
- **WP-3945:** Made `Ast::is_file_context(d) -> bool` public in
  `crates/kiln_ast/src/linkage.rs` with a `MAX_CTX` loop bound (and
  `kiln_abi::mangle` delegating to it) and documented it in `spec/ast.md`
  §4.5 (`Ast::enclosing_namespace` is covered by WP-3924, #1045).

### Changed (WP-3934)

- **WP-3934:** Documented and pinned kiln's consistent acceptance of
  `__typeof_unqual__(type)` in all disambiguated C++ type-id contexts
  (template arguments, parameter lists, `sizeof`, `alignof`, C-style casts,
  parenthesized `new (...)`) as an intentional extension in `spec/parse.md`
  (where clang 19/22 omit `kw___typeof_unqual` from C++ type-id
  disambiguation despite accepting it in `using`/`typedef`/`static_cast`/bare
  `new`/`catch`/`requires`), verified by `ext.gnu.typeof/unqual-type-id.cpp`.

### Fixed (WP-3926, WP-3931, WP-3939)

- **WP-3926:** Mangling a generic or templated lambda whose trailing
  requires-clause names its own init-capture(s) no longer recurses forever
  through `operator()`'s requires-clause and overflows the stack: `Mangler`
  tracks active `encoding_stack` and `active_requires`, encodes references
  to the lambda's own init-capture as implicit-object member access
  (`dtdefpT <source-name>`, non-primary) matching `[expr.prim.lambda.capture]/6`,
  and guards `Mangler::encoding` against general cycles (failing closed via
  `unmangleable`).
- **WP-3931:** Forming a pointer-to-member type or declaring a non-type
  template parameter of pointer-to-member type whose class is an incomplete
  class template specialization (`template<class> struct E; template<int E<int>::*> int m();`,
  including through type aliases, `decltype(...)`, member classes, and splices)
  no longer requires the class to be complete or implicitly instantiates it
  when `::` is immediately followed by `*` (`[dcl.mptr]/1`, `[temp.inst]/2`),
  while value-typed incomplete class NTTPs and nested member-class lookups
  (`E<int>::Inner::*`) continue to be rejected as in clang.
- **WP-3939:** Lambda expressions (as well as nested class definitions,
  consteval blocks, and GNU statement expressions) appearing inside an
  explicit specialization's, partial specialization's, or explicit
  instantiation's template arguments, parameter types, or trailing return
  type (`template<> struct X<decltype([] { int k2 = 0; return k2; }())> {};`)
  no longer inherit the enclosing declaration's pending `template<>` /
  `[extern] template` / template-head state (`Sema::hide_open_heads` now
  clears all pending template-declaration markers and `parse_lambda_expr`
  saves and restores them across the lambda).

### Fixed (WP-3888, WP-3889, WP-3892, WP-3896)

- **WP-3888:** Implicit `co_await __promise.initial_suspend()` and
  `co_await __promise.final_suspend()` in coroutine templates now use
  the template definition's ordinary lookup set for `operator co_await`
  (recorded on the body statement in `OperLookups::by_stmt`, carried
  through PCH snapshots and module images without format changes) plus
  ADL at instantiation, rejecting late non-ADL `operator co_await`
  declarations declared after the template per `[temp.dep.candidate]`
  (stricter than clang/GCC, which accept a late global-namespace
  `operator co_await` for a type in another namespace).
- **WP-3889:** When a class befriends only a specific specialization of
  a function template (`friend int g<>(int);`), `is_friend` now marks
  the pattern-time grant speculative so non-dependent member accesses in
  the template body (`B::k`, `B{}.s`, private type aliases, private
  static functions, and lambdas) are recorded in `dependent_access` and
  re-checked in non-friend instantiations (`g<double>`).
- **WP-3892:** Explicit specializations of static data member templates
  without an initializer (`template<> int S::m<int>;`) are now treated
  as non-defining declarations ([temp.expl.spec]/14) whether they appear
  before or after the defining specialization, creating redeclarations
  via `var_spec_redecl` so `inline`, `constexpr`, `constinit`, and
  `init_style` are preserved on the defining declaration without bogus
  redefinition errors or repeated default-initialization.
- **WP-3896:** Vector-typed non-type template parameter values
  (`vector_size` and `ext_vector_type`, including bit-packed `bool` ext
  vectors) now work end-to-end without internal errors: substituted via
  `ConstantExpr` in Sema (`nttp_value_expr`), thawed in constant
  evaluation (`valued_leaf`/`init_inner`), printed losslessly in
  clang's format (`{1, 2, 3, 4}`, `{true, false, true, false}` via
  `Shape::Vector`), mangled per the Itanium ABI (`XtlDv...EE`, verified
  against clang on AArch64 and x86-64), and round-tripped through PCH
  and BMI.

### Added (WP-3893, WP-3894)

- The opt-in preprocessing record (`-fkiln-pp-record`) adds O(1) `push_of(i)`,
  live `#line` / GNU line-marker rows, and macro reads for `push_macro` /
  `pop_macro` events, requested by a tooling client (`spec/pp.md`
  "Preprocessing record"):
  - `PpRecord::push_of(i)` is now O(1) via a stored matching-`Push` index on
    `StackEvent` (20 -> 24 bytes), with per-symbol `Push` index stacks rebuilt
    on PCH snapshot restore so a consumer `Pop` links to a prefix `Push`.
  - `PpRecord::line_directives() -> &[LineDirective]` (8 bytes per row,
    `{ hash, end }`, kept in both `Full` and `Structure` scopes, never in
    skipped conditional groups) records every live `#line` directive and GNU
    line marker (`# <n> ["file" [flags...]]`) in source order, with
    `ReadOwner::Line(u32)` carrying `Expanded(e)` reads for macro-expanded
    operands.
  - `ReadOwner::Stack(u32)` carries `Expanded(e)` and `Left` reads (unbound
    identifiers and uninvoked function-like macros with `def()`) for
    `push_macro`/`pop_macro` events (`Push`, `Pop`, and `PopUnmatched`),
    covering both operand expansions (`#pragma push_macro(S)`, `_Pragma(S)`)
    and every read since the enclosing outermost macro expansion started
    (including argument pre-expansion such as `XCAT(PUSH_IF_, A)`). Plain
    `#pragma push_macro("M")` has an empty read set. Uses a fail-closed
    8,192-read bound that sets `StackEvent::reads_incomplete()` /
    `PpRecord::stack_reads_incomplete()` (`reads <key> incomplete` in
    `-fkiln-dump-pp-record`).
  - PCH `FORMAT_VERSION` 218 (`038e5aa4c400dbf0`).

### Added (WP-3875)

- Namespace-definition records and declaration file-range queries on the
  opt-in declaration-extent table (`-fkiln-decl-extents`), requested by a
  tooling client (spec/ast.md §19.4, §19.10):
  - `NamespaceHead` (16 bytes; 20 bytes per opening in `ns_heads`,
    +2,752 bytes on `<bits/stdc++.h>`, 0 bytes when off) now records the
    exact raw `Loc` of the closing `}` token (`rbrace`, including digraph
    `%>`, macro tokens, or cross-file braces; `None` only when EOF error
    recovery saw no `}`).
  - `NamespaceDef`, `Ast::namespace_def(d)` / `Ast::namespace_defs()`,
    and `DeclExtents::verify_namespace_defs(ast)` expose one row per
    parsed namespace-definition opening — `namespace` and optional
    `inline` keyword locations, name token span (`None` for anonymous
    namespaces), `{` and optional `}` locations, nested-namespace
    component index/count and first component `DeclId`, lexical parent
    `DeclId` (`TranslationUnit`, enclosing `Namespace`, `LinkageSpec`, or
    `Export`), and header attribute / not-spelled flags. Locations are
    raw token `Loc`s, never repaired into another file.
  - `-fkiln-dump-decl-extents` adds `ns-exp=` (for a macro-expanded
    `namespace` keyword), `rbrace=` / `rbrace-exp=` / `rbrace=none`,
    `nested=<i>/<n>` (for nested definitions), and
    `parent=LinkageSpec|Export` (when lexically inside a transparent
    linkage specification or export). `-fsyntax-only` runs
    `verify_namespace_defs` whenever `-fkiln-decl-extents` is enabled, and
    `cargo xtask extents` enables `-fkiln-decl-extents` so the corpus sweep
    verifies the invariant on every unit.
  - `FileRange`, `FileRangeError` (`NoExtent`, `SpansFiles`,
    `MacroSpansFiles`, `Synthetic`, `Imported`, `StaleFile`),
    `Ast::decl_file_range(d, sm)`,
    `DeclExtents::decl_row_file_range(d, n, sm)`, and
    `DeclExtents::span_file_range(span, sm)` compute the smallest
    contiguous byte range in one file covering a declaration's text,
    expanding macro-expanded tokens outward to their whole outermost
    invocation (including closing `)` of multi-line function-like macros),
    and returning an explicit error when tokens, a recorded interior
    `#include` or `#embed`, or a cross-file macro invocation span multiple
    files, have no real file location, touch partial module-image location
    records (`Imported`), or target a lazily-loaded/recorded module file
    whose on-disk bytes no longer match (`StaleFile`; backed by
    lazily-indexed O(log N) `SourceManager::has_inclusion_or_embed_in`,
    `SourceManager::has_cross_file_macro_in`,
    `SourceManager::is_partial_entry`, and
    `SourceManager::file_matches_disk`). Module images
    (`-fkiln-bmi-image`) carry each extent row's pre-computed verdict
    (using a 1-byte `OkSameAsFull` tag when `Ok` matches the row's carried
    raw `full` span) so imported declarations return the exact exporter
    verdict without relying on omitted import-side source records.
  - PCH `FORMAT_VERSION` 219, BMI capsule `FORMAT_VERSION` 2, module
    `IMAGE_VERSION` 121.

### Fixed (WP-3912, WP-3916, WP-3917)

- A variable template whose declared type is a class-template placeholder
  (including a template template parameter: `TT vt(1.5)`, `TT vu = TT(1.5)`,
  `H2 vd(T{})`, list-init, `const`/`constexpr`, default-initialized TTP, and
  partial specializations) now instantiates its initializer and deduces its
  specialization type when named, instead of leaving an undeduced placeholder
  type (WP-3912). Found by a tooling client.
- A range-based `for` with a class-template placeholder loop variable over a
  dependent range (`for (H2 h : a)` with a type-dependent range or
  dependent-sized array) now marks the loop variable's type as the dependent
  placeholder (`deduced: Some(DEPENDENT)`), so calls taking it resolve at
  instantiation rather than silently binding early at definition, while
  non-dependent ranges still deduce eagerly (WP-3916). Found by a tooling
  client.
- Parenthesised CTAD new-type-ids (`new (H2)(t)`, `new (H2){t}`,
  `new (TT)(1.5)`, `new (H2 const)(t)`, `new (buf) (H2)(t)`, and non-template
  `new (H2)(1)`) are now recognized as type-ids rather than placement
  arguments and follow the same CTAD and dependence rules as unparenthesised
  `new H2(...)`, while placement arguments that are CTAD expressions
  (`new (H2(1)) int`, `new (H2{1}) int`) remain placement arguments
  (WP-3917). Found by a tooling client.

### Fixed (WP-3903, WP-3904, WP-3905)

- A `.*` / `->*` that reaches a union member now designates that member in
  constant evaluation: `(u.*pm)[2]` and `(u.*pm) + 1 - u.b` with `pm =
  &U::b` step within `b`, not a sibling array member over the same bytes
  (both were rejected), and the template argument `(u.*pm) + 1` no longer
  collides with `&u.a[1]` ("duplicate explicit instantiation"; the two
  symbols now match clang's). A member pointer template argument whose
  base conversion path has no record layout is an internal error instead
  of a silently wrong `this` adjustment in its symbol.
- A subscript of a union array member whose element lvalue is only
  loaded, or only written by an assignment, compound assignment or
  increment whose result is discarded (directly or through a `.` member,
  base class or `.*`), is tagged with the member only where a sibling
  array of that element type has another extent, so
  `union { int a[64]; int b[64]; }` subscripts in `x += u.a[i]`,
  `u.a[i] += 3;` and `v.b[i].e += 1;` take the untagged fast path again
  (a 9-16% regression since WP-3869). Any other subscript stays fully
  tagged, so a reference that outlives the access (`int &r = ++u.b[1]`,
  `int &r = ++v.b[1].e`, `&(u.b[1] = 7)`) still designates its member.
- The "in call to" note of a constant evaluation prints a pointer argument
  through the union member it was formed through (`&u.b[0]`, not the
  active member's `&u.a[0]`). `std::construct_at` of a subobject of an
  inactive union member was already rejected before C++26; a test pins it.

### Fixed (WP-3883, WP-3884)

- Template-argument value printing in entity keys (`AstNames::for_keys` /
  `type_key` / `decl_key`), written-reference dumps, declaration-extent
  dumps (`-fkiln-dump-decl-extents`), function-name dump labels and sort
  keys (`-fkiln-dump-fn-names`), and `PrintOptions::exact_floats` now
  prints floating-point values losslessly using shortest round-trip
  digits (`consts::format_float_exact`) with a distinct type suffix
  (`""` for `double`, `f` for `float`, `L` for `long double`, `f16` for
  `_Float16`, `fp16` for `__fp16`, `bf16` for `__bf16`, `Q` for
  `__float128`, `f128` for `_Float128`, and `f32`/`f64`/`f32x`/`f64x`
  for the extended types), distinguishing `-0e0` from `0e0`, subnormals,
  typed infinities (`(float)inf`), and NaN sign/quiet/signaling/payload
  (`nan`, `-nan`, `nan(0x1)`, `snan(0x...)`, x87 `nan(raw:0x...)`), and
  printing pointers to `TemplateParamObject` declarations as `&F{...}`
  under `exact_floats` and `&<template param F{...}>` in clang form
  (found by a tooling client; default `PrintOptions::exact_floats = false`
  preserves clang's 6-digit `%e` spelling across diagnostics,
  constant-evaluation notes, AST and vtable dumps, DWARF debug info, and
  `__PRETTY_FUNCTION__`). On x86_64, x87 80-bit `long double` encodings
  now canonicalize like LLVM `APFloat` (pseudo-denormals to normal
  `exp = 1`, unnormals to `exp = 0x7fff` NaN, and pseudo-infinities
  classified as NaN across all formatters and `softfloat`), preventing
  template-argument collisions and matching clang. Extended
  floating-point types (`_Float32`, `_Float64`, `_Float128`, `_Float32x`,
  `_Float64x`) are also decoded as aggregate member shapes in
  `AstNames::shape_at`. spec/ast.md §9.3, §20.5.
- Union values whose active member is an anonymous struct or union now
  print `.<anon N> = ...` (using the active member's 0-based index in the
  record's field list, counting unnamed bit-fields) instead of `. = ...`,
  keeping distinct anonymous members and nested anonymous structs/unions
  unambiguous while leaving named active members as `.name = ...` (found
  by a tooling client). spec/ast.md §9.3, §20.5.

### Added (WP-3881)

- `kiln_ast::dump::AstNames::write_component` is now `pub` and documented
  for tooling clients that assemble qualified names component by component,
  appending only a declaration's own component without enclosing scopes,
  template arguments, function parameters, locations, or ordinals.
  spec/ast.md §20.5.

### Fixed (WP-3869)

- Pointer and reference template arguments are told apart, printed and
  mangled from one designator (`consts::designate`), as clang 19 mangles
  them ([temp.type]/2.4, Itanium `so ... [p] E`):
  - one past the end of a union member against the next member (`&t.u.a
    + 1`, `&t.u.b + 1`, `&t.c`) and of a union's array members (`ua.a +
    2`, `ua.b + 2`) were one argument; now they differ;
  - one past the end of an object is mangled with `p` (it was ignored);
  - a pointer into a virtual base subobject no longer gets a spurious
    `p`;
  - pointer arithmetic steps within the union member the pointer
    designates, not in a sibling array over the same bytes (`&u.m.q.b +
    1` beside `int arr[2]` is one past `q.b`, not `r.b`; `&u.s[0].y + 1`
    beside `int i[4]` is not `&u.s[1].x`; `u.b[0][1] = 7` beside a
    shorter `int a[1]` is no longer one past the end), and subtraction
    likewise ([expr.add]/4, /5);
  - `&static_cast<E&>(d) + 1` of an empty base is its past-the-end
    pointer (it was rejected);
  - a member pointer converted from a non-primary base mangles its
    `this` adjustment (`mc ... E 8 E`);
  - unions nested 25 to 40 deep that repeat one member type laid out
    in time and memory exponential in the depth (depth 27 took more
    than 6 GiB); now linear (depth 40: 0.01 s, 17 MB).
- New public API: `ConstStore::designator(value, env) ->
  Option<Designator>` (the steps from the complete object: bases,
  virtual bases, members, union members, indices, and `past`),
  `PrintEnv::write_pointer` (default `false`), and
  `Ast::member_pointer_natural(value)`. `Shape::Record` lists virtual
  bases. Module `IMAGE_VERSION` 119; the PCH `FORMAT_VERSION` is
  unchanged (the schema is). spec/ast.md §9.1 "Designators",
  spec/oven.md "Union member designators".

### Fixed (WP-3880)

- In a template, `new C(t)` / `new C{t}` deducing a class template's
  arguments from a type-dependent `t` is type-dependent
  ([temp.dep.expr]/3): `auto *p = new C(t);` no longer fails at
  instantiation with "cannot initialize 'C *' with 'C<int> *'", and a
  call taking the new-expression (`pick(new C(t))`) is resolved at
  instantiation instead of being bound at definition to an overload
  that does not see `C<int> *` (a silent wrong overload). Found by a
  tooling client.
- In a template, a placeholder for a deduced class type naming a
  template template parameter (`TT(i)`, `TT{i}`, `new TT(i)`,
  `TT x(i)`) is a dependent type in the pattern rather than an
  undeduced placeholder, so tooling that reads the pattern sees a
  type-dependent expression.

### Added (WP-3900, WP-3901)

- A declaration-order contract for tooling clients (spec/ast.md §4.6):
  the `DeclId` order of written declarations is the translation-unit
  order of their loci ([basic.scope.pdecl]), macro expansions included.
  Exempt: declarations in class bodies, in trailing requires-clauses and
  in enum-bases, explicit specializations and instantiations, labels
  and imported declarations; `Ast::decl_order(sm).contains(d)` (or
  `Ast::in_decl_order`) says whether a declaration is in the order.
  `Ast::decl_order_violations` checks the contract over the
  declaration-extent table, and `KILN_DECL_ORDER_VERIFY=1` makes kiln++
  report each violation as an internal-check error (its diagnostic ID
  makes the PCH snapshot `FORMAT_VERSION` 220).
- The written-reference table's `using-directive` entries and their
  qualifier entries carry `enclosing` = the directive's
  `UsingDirective` declaration, as namespace-alias entries do; the dump
  prints `in=using-directive@<line>:<col>` (spec/ast.md §18.3).

### Changed (WP-3900)

- A concept is made at its name, before its constraint-expression, and
  a template parameter after its default argument, at their loci
  ([basic.scope.pdecl]): the declarations in a concept's
  constraint-expression (a requires-expression's parameters, lambdas'
  declarations) now follow it, and those in a template parameter's
  default precede it. Lookup is unchanged: the concept's name is still
  found only after its definition.

### Added (WP-3899)

- Added `Ast::formal_linkage(DeclId) -> Linkage` for pure [basic.link]/3-6
  language-rule linkage, while `Ast::linkage` computes effective / symbol
  linkage (weakening function and class template specializations and partial
  specializations by their template, and all specializations by their
  template arguments — recursively through compound types, parameter packs,
  nested specializations, template template arguments,
  pointer/reference/member-pointer/reflection/class-type NTTPs and
  `TemplateParamObject`s, and closure types or local classes; for
  variable-template specializations, explicit specializations keep their own
  declared linkage, instantiations take `static` from the matched pattern,
  and only `[[clang::internal_linkage]]` on the pattern weakens — and
  weakening non-`extern "C"` namespace-scope and class-member functions and
  variables by their declared type), agreeing with
  `kiln_abi::mangle::is_internal_symbol` and LLVM IR linkage (found by a
  tooling client; spec/ast.md §4.5, §29.4).
- Added `Ast::is_tu_local(DeclId) -> Option<bool>` implementing
  [basic.link]/15.1-15.4 and /16 bullet by bullet independently of
  `Ast::linkage`, returning `None` when undecidable (spec/ast.md §4.5,
  §29.4). Also extended module exposure checks for template template,
  non-type, and pack arguments ([basic.link]/15.4).

### Fixed (WP-3897, WP-3899, WP-3895)

- Fixed `std::meta::has_linkage(^^::)` and `std::meta::has_external_linkage(^^::)`
  to return `true` (changed from `false`), matching GCC 16.1 and [basic.link]/4
  for the global namespace.
- A friend function template instantiated from a class template that
  redeclares a written namespace-scope function template no longer stamps
  `instantiated_from` onto the written namespace-scope declaration; only
  the instantiated friend template carries `instantiated_from == Some(pattern)`,
  while `Sema::inst_template` and `Sema::inst_lexical_class` find the
  defining friend along the symmetric `redecls_of` chain (found by a
  tooling client; spec/ast.md §4.4).
- The written-reference dump (`-fkiln-dump-written-refs`) now formats
  anonymous struct/union and unnamed-tag locations using only the file's
  base name (independent of cwd-relative command-line paths) and prints
  each enclosing scope once instead of duplicating enclosing classes for
  anonymous members (found by a tooling client; spec/ast.md §18.6,
  §18.7.5).

### Fixed (WP-3921, WP-3922, WP-3923)

- Internal-linkage functions and variables inside `extern "C"` blocks
  (via `__attribute__((internal_linkage))` / `[[clang::internal_linkage]]`,
  `#pragma clang attribute`, `static`, or a non-volatile `const` variable
  in a braced specification; found by a tooling client) no longer match or
  populate the TU-wide `Sema::extern_c` table (`record_extern_c` now runs
  after declaration attributes are attached, and `extern_c_prev` checks
  internal linkage ahead of matching). Two internal-linkage definitions of
  the same name in different namespaces stay distinct internal symbols
  matching clang 19 and 22.
- Unqualified friend function declarations inside classes in `extern "C"`
  blocks (`namespace a { extern "C" { struct S { friend void cf(int); }; } }`)
  now chain with `extern "C"` declarations of the same name in other
  namespaces in either order, producing a single entity and symbol while
  leaving non-`extern "C"` friends unchained.
- Block-scope `extern` variables and block-scope function declarations
  inside `extern "C"` (`namespace a { extern "C" { struct S { int m() { extern int cv; return cv; } }; } }`)
  now chain with `extern "C"` declarations of the same name in other
  namespaces in either order, while leaving non-`extern` locals and
  block-scope `extern` declarations outside `extern "C"` unchained. No PCH
  or module image schema change.

### Added (WP-3924)

- `Ast::enclosing_namespace(&self, d: DeclId) -> DeclId` (for tooling
  clients, documented in `spec/ast.md` beside `redecl_context` /
  `primary_context`): climbs semantic contexts (`DeclNode::ctx`) through
  classes, functions, enumerations, `LinkageSpec`, and `Export` to the
  innermost enclosing `Namespace` or `TranslationUnit`, applying
  `primary_context` so reopened namespaces return their first declaration
  and without skipping inline namespaces.

### Added (WP-3849)

- The written-reference table records the operator name searches of
  each `operator` entry and per-specialization row
  ([over.match.oper]/3): per searched name (`operator!=` and
  `operator==` for a `!=`, the operator and `operator<=>` for `<`, `>`,
  `<=`, `>=` from C++20, the operator itself otherwise), whether the
  member, reversed member, unqualified and argument-dependent searches
  ran, and what argument-dependent lookup found; for a call on a class
  object, that its conversion functions were searched
  ([over.call.object]/2); for `!=` and `==` from C++20, the scopes
  searched for `operator!=` to decide which `operator==` candidates are
  rewrite targets and what that found ([over.match.oper]/4). A
  dependent operator's entry marks the searches each instantiation
  runs with its own types, which covers instantiations that fail or are
  substituted out and so have no row. The dump prints
  `search=operator<op>:<kinds>` and `ne-search=<scopes>:(<found>)`; PCH
  snapshots and module images carry the records (`FORMAT_VERSION` 213,
  `IMAGE_VERSION` 117) (spec/ast.md §18.13.10).

### Fixed (WP-3856)

- Declarations of different kinds of one name in one scope are rejected in
  either order where they were accepted: a block-scope `extern` variable or
  function and a later namespace, namespace alias, enumerator, typedef-name,
  class, variable or alias template or concept of the enclosing namespace
  (`void g() { extern int acme; } namespace acme {}`); a function template,
  variable template or concept and a declaration of another kind; a
  redefined concept (clang's "redefinition of concept ... with different
  template parameters or requirements"); and a namespace, typedef-name,
  class template, variable template or concept after a using-declarator or
  `using enum` whose target is of another kind
  (`using enum E; namespace v2 {}`).
- A name found both in a namespace and in an element of its inline
  namespace set is ambiguous wherever it is looked up, also as a
  nested-name-specifier (`acme::g()`), the namespace of a namespace alias or
  using-directive, and a class template name in a qualified template-id;
  so is `acme::` that finds a namespace `acme` and, through a
  using-directive, a class first declared as `struct acme` in a parameter.
- A nested namespace definition with an attribute-specifier (also an empty
  `[[]]`) or a leading `inline` (`inline namespace a::b {}`) is rejected,
  with clang's "attributes cannot be specified on a nested namespace
  definition" and "nested namespace definition cannot be 'inline'".

### Fixed (WP-3842)

- Binary fold-expressions over `->*` (such as `(p ->* ... ->* m)` with pointer
  and pointer-to-member operands, found by a tooling client) now record their
  definition-context unqualified lookup set for `operator->*` in
  `templates.oper_lookups` and corresponding `DEPENDENT` written-reference
  entries on both `->*` tokens even when neither written operand has an
  overloadable type, because an intermediate built-in `p ->* m` can produce a
  class or enumeration lvalue for a subsequent `->*` step. Rebuilt
  still-dependent operators and folds also preserve their pattern's recorded
  operator set across partial instantiations. Late non-ADL `operator->*`
  declarations are no longer found by point-of-instantiation lookup, matching
  clang 19 and 22. Dependent `co_await`/`co_yield` coverage (already handled
  by WP-3805) is also extended for namespace-scope, non-dependent-promise,
  no-`await_transform`, and nested coroutine templates. No PCH or module image
  format bump.

### Fixed (WP-3874)

- Per-opening `DeclArena::members(opening)` and `DeclArena::lexical_ctx(d)`
  are now exact after an explicit specialization or opaque enumeration
  redeclaration in an earlier namespace opening (including nested
  `namespace a::b` and `extern "C++" {}`), found by a tooling client:
  - Redeclarations and definitions of class template explicit
    specializations (`AstBuilder::class_spec_redecl`) and variable template
    explicit specializations (`AstBuilder::var_spec_redecl`), as well as
    forward redeclarations of opaque enumerations (`act_on_tag_impl`), now
    create their own redeclaration `DeclId` in the opening where they are
    written with `lexical_ctx` pointing to that opening, instead of reusing
    the first declaration's `DeclId`.
  - `act_on_start_delayed_class`/`act_on_finish_delayed_class` and
    `act_on_start_enum_definition`/`act_on_finish_enum_definition` now save
    and restore `Sema::ctx` on a stack rather than reconstructing it from
    the declaration's `lexical_ctx`, preventing trailing declarations after
    a class body replay from landing in an earlier namespace opening.
  - Module declaration images (`bmi_image/classtempl.rs`, `latedef.rs`)
    round-trip redeclared explicit specializations directly with no PCH
    (`213`) or BMI (`117`) format bump. spec/ast.md §4.1/§4.3.

### Fixed (WP-3868)

- Elaborated-type-specifiers in qualified friend declarators (such as
  `friend int ::acme::fs<>(struct MB *);`,
  `template<class T> friend int ::acme::g(T, struct MB *);`,
  `friend int ::acme::h(struct MB *);`, or
  `friend int ::X::f<>(struct MB *);`) and in the template-argument-list
  of any qualified identifier declarator-id now declare new tags — and
  redeclare earlier hidden `friend struct MB;` tags — in the enclosing
  lexical namespace or block scope ([basic.scope.pdecl]/7.2,
  [dcl.type.elab]/4) rather than in the qualifier's scope (found by a
  tooling client). Both class and namespace qualifier scopes continue to
  be entered for unqualified name lookup after the declarator-id per
  C++23 [basic.lookup.unqual]/1, /6 (standard-over-clang, matching GCC 16),
  entered after `parse_specialization_declarator_id` so template arguments
  of a qualified declarator-id bind in the lexical scope; when tag lookup
  finds no visible tag, `Sema::tag_decl_context` unwinds active
  `declarator_records` back to the pre-declarator lexical context. No PCH
  (`FORMAT_VERSION` 213) or BMI (`IMAGE_VERSION` 117) bump.
  spec/sema.md §4.4, spec/sema-class.md §8.3.

### Added (WP-3865)

- Opt-in skipped-inclusion resolution in the preprocessing record
  (`PpOptions::pp_record_resolve_skipped`,
  `FrontEndOptions::pp_record_resolve_skipped`,
  `-fkiln-pp-record-resolve-skipped`, default off; requested by a tooling
  client): `SkippedInclusion::resolution` (`SkippedIncResolution`:
  `Found(FileId) | NotFound | Unresolved`) records what a skipped-group
  `#include`, `#include_next`, `#import`, or `#embed` directive with a
  header-name operand would resolve to under the TU's search state at
  that point (quote/angled, `#include_next` from the directive's search
  directory entry, `#embed` directories), using identify-only `stat`
  (`(dev, ino)`) with zero file reads, zero UTF-8 decoding, and zero file
  location-space consumption, without perturbing `-M`/`-MD` dependencies,
  `FrontEnd::consulted`, `PpCallbacks`, `#pragma once` / `#import` /
  `entered` marks, `LookupLog`, header characteristics, include guards,
  or diagnostics. Performs zero filesystem lookups when off; on
  `<bits/stdc++.h>` (`-std=c++26`, 367 skipped inclusions), enabling it
  resolves 336 `Found` and 31 `NotFound` (+57 `statx`, +0 `openat`, +0
  `read` bytes, +0.15 MiB RSS). Carried through PCH snapshots
  (`FORMAT_VERSION` 216; module `IMAGE_VERSION` unchanged at 118).
  spec/pp.md.

### Fixed (WP-3862, WP-3863)

- `PpRecord` `IncOutcome::Embedded` inclusion rows now carry the
  embedded resource's `FileId` in `Inclusion::file` (the same
  `SourceManager` identity as `Entered` rows, resolved via identify-only
  `stat` with zero extra file reads, zero UTF-8 decoding, and zero file
  location-space consumption; `None` only when replayed from a module
  file), upholding the invariant that every file entered or embedded has
  an `Entered`, `Imported`, or `Embedded` row naming it while a file only
  probed by `__has_include` has only a `queries()` row (found by a
  tooling client; spec/pp.md).
- `#import` of an unguarded header already entered by an earlier
  `#include` now skips re-entry (recording `IncOutcome::SkippedOnce`)
  and marks the file imported so later `#include`s skip it too, matching
  clang 19 and 22 (`HeaderSearch::ShouldEnterIncludeFile`), including
  across PCH snapshots and C++20 header units while keeping named
  modules' `#import` state isolated without altering
  `Preprocessor::was_entered` (found by a tooling client; spec/pp.md).

### Added (WP-3850)

- The declaration-extent table (`-fkiln-decl-extents`) records each
  namespace opening's header, requested by a tooling client:
  `DeclExtents::namespace_head(d)` gives the `namespace` keyword's
  location, the `inline` written on that opening (before `namespace`, or
  `a::inline b`; a macro location when it comes from a macro), whether
  the header holds an attribute (also one sema drops) and whether a
  header token is not spelled in the file (a macro, a `_Pragma`);
  `namespace_openings(d)` lists the components of a nested definition,
  each with its name in its row; `written_inline(d)` /
  `Ast::written_inline(d)`. Unlike `NamespaceData::INLINE`, which an
  extension inherits from the original definition
  ([namespace.def.general]/3), it says which opening wrote the keyword.
  The dump prints `ns=`, `inline=`, `header-attrs`, `header-unspelled`.
  16 bytes per namespace opening, only with the table on (+11,008 bytes
  on `<bits/stdc++.h>`). PCH `FORMAT_VERSION` 213, module
  `IMAGE_VERSION` 117. spec/ast.md §19.4.

### Added (WP-3851)

- Three semantic queries on the finished unit for tooling clients, each
  the one implementation sema, constant evaluation and code generation
  use (spec/ast.md §29): `Ast::is_var_definition` ([basic.def]/2),
  `kiln_ast::assoc::associated_entities` (the associated namespaces,
  classes and enumerations of a type, [basic.lookup.argdep]/3) and
  `kiln_ast::visibility::visibility` (a declaration's symbol visibility
  under `-fvisibility=`, `-fvisibility-ms-compat` and
  `-fvisibility-inlines-hidden`, clang `getLVForDecl`). Re-exported from
  `kiln_parse`.

### Fixed (WP-3851)

- The "declared here" note on a constant-expression read of a static
  data member that is not usable names its out-of-class definition, not
  the in-class declaration with an initializer, which is no definition
  ([basic.def]/2.4); the constant evaluator now uses the shared
  definition query.

### Added (WP-3848)

- `kiln_ast::lookup_in_namespace(ast, ns, name, cf)`: qualified lookup of
  `N::name` on the finished unit ([namespace.qual]/2, spec/ast.md §4.3.1),
  with no live sema. It returns the found set at the end of the unit, every
  member of an overload set, each declaration with how it became visible
  (`Own`, `Inline { via }`, `UsingDecl(NsUsing)`, or `Directive { path,
  directive, held }` with a shortest chain of using-directives). Hidden
  friends are not found. A counterfactual view (`NsCounterfactual { new_ns,
  rehome_ns, add, remove }`) answers what the lookup would find if namespaces
  were created (also ones the unit does not have) or re-homed and
  declarations, using-directives, using-declarations and namespace aliases
  were added or removed (removal is per declaration and scoped to the
  declaration's own namespace); kiln applies the hiding and the directive
  closure, and recomputes each using-declaration's set under the view by its
  point of declaration (refused where the view leaves the order unknown, such
  as an added declaration; an added using-declaration is exact when every
  place in its new namespace gives the same set), so an unrelated view gives
  the plain answer. A move lists every declaration of the entity (a template's
  explicit and partial specializations included; an unscoped enumeration's
  enumerators, an anonymous union's members, a structured binding
  declaration's bindings and a class an elaborated-type-specifier declares
  move with it); a partial move (a class with a member defined outside it, a
  class template with a member explicit specialization or instantiation or a
  deduction guide left behind included), and a move into a namespace whose
  declaration of the name it (or a friend a moved class carries: friend
  functions, templated classes' friends, friend classes, friend template-ids;
  a block-scope `extern` there counts) may conflict with or redeclare, are
  refused (a class beside a variable, function or enumerator of its name is
  answered; two functions are compared by parameter-type-list only when both
  are *stable*, a memoized check that denies by default: a declaration before
  the first edit, or a function or typedef whose every written name passes a
  closed table matched exhaustively by role, lookup kind and entity kind, with
  identity and class content kept apart (a class used as a qualifier needs its
  definition and member before the edit, or a direct nested class or
  enumeration of a plain class), elaborated-type-specifiers that could declare
  refused, default template arguments that must be identity-only (every
  declaration of the template before the edit), and friends only in base-less,
  non-templated classes (their own injected-class-name accepted); anything
  else, such as a variable, constant, alias template, a `decltype` operand or
  a value in a parameter type, is unverified and conflicts; a refusal is meant
  to be retried through an exact path). A namespace re-homed or created where
  its name is already declared, or an unnamed namespace re-homed or created,
  is refused (the view does not merge namespaces). An `extern "C"` or `export`
  block in the view is an error (its members are moved instead). An added
  using-directive's, using-declaration's or namespace alias's written name is
  looked up again from its new place, and an alias whose target the view may
  change is not followed. Under a view the answer is exact or refused: a set
  kiln cannot recompute is flagged, a lookup through a using-directive whose
  written name the view may change is refused, so is an entity reached both
  through a moved using-declaration or using-directive and another route
  (where the text is pasted decides which is reported), a using-declaration
  left naming nothing is reported as ill-formed, and an inconsistent view is a
  typed `NsViewError`, never a panic. The contract (spec/ast.md §4.3.1): when
  the program the view stands for (each added declaration pasted anywhere in
  its destination, each removed one deleted) is accepted by kiln, an answered
  lookup equals kiln's plain lookup on that program, ambiguous and empty
  results included; the tests check it differentially on every view test, a
  fixed-seed generator of gadgets and carriers (300 units; 2,500 for each of
  six seeds with `KILN_NSQ_GEN_FULL=1`, `KILN_NSQ_SEED` to pick one; every
  accept arm of the stability table must be hit with a matched answer, counted
  by a test-only tally that also names each refusal's rule), a negative twin
  per refusing rule and a completeness corpus, pasting at the start of the
  destination's first opening and at the end of its last. A lookup under a
  view costs time linear in the view's size plus the declarations of the
  looked-up name and the namespaces it walks (each namespace's adds indexed by
  the names a lookup must read them for) (overloads moved together, and a
  using-declaration's set, are keyed by parameter-type-list, each walked
  namespace reads only its own adds, the names moved using-directives'
  namespaces find are checked once per name, and each namespace's directives
  are indexed by target, so a lookup through n directives is linear). The
  query answers ordinary lookup (`N::name` in an expression or declarator),
  not the type-only lookup of `struct N::S` or a nested-name-specifier.
  `LookupTables::keys` iterates the lookup table's keys. `resolve_ns_path`
  names a namespace under the view and `ns_closure` lists the namespaces a
  lookup walks (under a view, refused where a moved using-directive adds a
  second route to a namespace). Requested by a refactoring tool. The closure
  walk (`ns_lookup::walk_closure`) is now shared with sema's qualified lookup,
  whose behaviour is unchanged. Nothing is stored.

## [1.4.0] - 2026-11-30

A feature release with the work made since 1.3.0. Most of it is an
opt-in API for tooling clients that rewrite source: a written-reference
table (every name as written, with its lookup provenance, the set it
found and its per-specialization rows), written extents of declarations,
statements, clauses and expressions, a preprocessing record, the front
end as a library call with a source overlay, and evaluation sessions
(retained sessions, host calls, results as data). Each part is opt-in.
Every "not yet implemented" and "not supported yet" site the static-gap
inventory found is closed (WP-1719 and its rows,
docs/status/static-gaps.md), among them the SVE, SME and FP8 ACLE
intrinsics, function multiversioning, the floating-point environment
pragmas and flags, header units as module files and the last TU-local
exposures of module interfaces. Constant evaluation is faster (WP-1907,
WP-1908, WP-1917, WP-1918, WP-1924), the release archives are kiln's
profile-guided build (WP-1862), and the tooling work found and fixed a
long list of correctness bugs (the Fixed sections). Some API changes
break tooling clients (the Changed section); the crates have no stable
API ([docs/STABILITY.md](docs/STABILITY.md)), and nothing in this
release changes what that page promises. The gate results are in
`docs/status/release-1.4.0.md`.

### Fixed (WP-3844)

- A string-literal attribute argument in parentheses is accepted again, as clang does (glibc 2.41's fortify headers, `-O2 -D_FORTIFY_SOURCE=2/3` with `<string.h>`, write `__diagnose_if__(c, (msg), "warning")`), and a tag-less `abi_tag` on an inline namespace tags with the namespace's name instead of being "takes at least 1 argument" (regressions of WP-1879).

### Fixed (WP-3845)

- Constant evaluation no longer crashes on a value-dependent expression.
  An `enable_if` condition checked for a call in a template definition no
  longer binds a value-dependent argument (`E(t)`) to its parameter, as
  clang's `EvaluateWithSubstitution`. A lambda in a default template
  argument whose body names an open template parameter (an `if constexpr
  (requires { typename T::type; })`, GCC's lambda-uneval16) now fails the
  evaluation without a note, as clang 19 and 22 do: every dependent
  expression the Oven meets fails silently instead of reaching an
  internal error.
- A class-type `b ? throw x : A{1}` in a constant expression throws (or,
  before C++26, is "not valid in a constant expression") instead of
  crashing the compiler (GCC's constexpr-eh16).
- `std::move(++p)`, `std::move(p += 1)`, `std::move(p = q)`,
  `std::move((u, p))` and the other forms the register-local scan looks
  through keep `p` a register and evaluate: they failed with "the address
  of a register value was taken", which rejected libstdc++'s
  `std::ranges::unique_copy` in constant evaluation (25 stdexec TUs).

### Fixed (WP-3860)

- A lambda-expression in an alias template's template argument, used
  with dependent arguments (`AT<T>` in a template definition), gets a
  dependent closure type, as in clang 19 and 22: its call is
  value-dependent and is evaluated when the template is instantiated
  ([temp.dep.type]/9, [temp.dep.constexpr]/2). kiln rejected
  `using AT = A<[]{ return sizeof(T) != sizeof(T*); }(), T>;` used as
  `AT<T>` in a function template ("non-type template argument is not a
  constant expression"; GCC's lambda-targ10, accepted by clang 19 and 22
  and GCC), a regression of WP-3845. As in clang 19 and 22, an
  out-of-line redeclaration that spells such an alias with dependent
  arguments (`template<class T> using A = D<T, []{ return 1; }()>;` and
  `template<class T> A<T> H<T>::get()` declared in `H` as `A<T> get();`)
  no longer matches its declaration, since each use is a new closure
  type; GCC and kiln before this change accepted it. A lambda in a
  default template argument is unchanged (clang parity: GCC's
  lambda-uneval16 is still rejected, as by clang 19 and 22).

### Fixed (WP-3846)

Regressions the 1.4.0 release gate's g++.dg row found, each fixed to
clang 19's behaviour:

- `f<int>(1)` and `D::f<int>(1)` in a class template that has both
  `using T::f;` (a dependent base) and its own member template `f` are
  resolved over the instantiated class's whole overload set again, the
  base's member templates included (they were dropped since WP-3731: "no
  matching member function"; `D::f<int>` had never worked).
- `friend constexpr void f<>(int);` in a class template that is never
  instantiated is accepted again; a friend template specialization's
  `constexpr` is compared with the template's when the class is
  instantiated (`[dcl.constexpr]/1`, WP-3732).
- GNU `x ?: y` whose `x` names a member function without calling it, in a
  class template, no longer crashes the instantiation ("OpaqueValueExpr
  rebuilt") after its error.
- A braced-init-list no longer deduces a pack from `std::initializer_list<B...>`
  (`B` is the empty pack and the candidate fails, as in clang and GCC; it
  was accepted since WP-1733).
- `template class x {};` is clang's error "class cannot be defined in an
  explicit instantiation" again (accepted since WP-1740).
- A braced-init-list does not convert to an undefined (incomplete)
  `std::initializer_list<E>`: no "layout not recognized" error for it, and
  the initializer-list constructor is not viable (clang's "no matching
  constructor").
- An error at the end of a file that ends in a new-line is reported on its
  last line (the final new-line, where clang places the end of the file),
  not at column 1 of the line after it.

### Fixed (WP-3803)

- Array declarator bounds of class type (`int ca[CI{}];`) now undergo
  converted-constant-expression conversion to `std::size_t` in C++14+
  (`[dcl.array]/1`, `[expr.const]/12`) and contextual implicit conversion to an
  integral or unscoped enumeration type in C++11, requested by a tooling client.
  Shared `Sema::convert_cce_integral` and `ContextualConv::IntegralConstant`
  (`switch_conv.rs`) also fix class-type bounds/operands in multidimensional
  `new T[n][m]` later dimensions, `_BitInt(N)` widths, `alignas(N)`, bit-field
  widths, enumerator initializers (both fixed and unfixed underlying types),
  and `case` label narrowing/no-viable-conversion diagnostics. PCH
  `FORMAT_VERSION` bumped to 209 (3 new ICE contextual-conversion `DiagId`s);
  BMI `IMAGE_VERSION` (116) unchanged.

### Added

- Computed `#include` / `#include_next` / `#import` / `#embed` (and header-unit
  `import`) rows in `PpRecord` carry the macro reads of expanding their operand
  (and any `#embed` parameters such as `limit(...)`, `clang::offset(...)`,
  `prefix(...)`, `suffix(...)`, `if_empty(...)`) via the unified
  `PpRecord::reads(owner: impl Into<ReadOwner>)` accessor accepting both
  `CondIx` and `IncIx` (`spec/pp.md` "Condition and inclusion reads", WP-3828,
  requested by a tooling client). Every macro expansion entered during the
  directive (nested macros and builtins included) is recorded as `ReadKind::Expanded(e)`
  in entry order — including skipped (`SkippedGuard`, `SkippedOnce`) and
  malformed directives — while leftover identifiers are not reads and plain
  non-computed directives carry `&[]`. Stored in one shared stage-3 table
  (`Stage3::reads` + `Stage3::dir_reads`, 0 cost when off or in
  `PpRecordScope::Structure`, dumped as `read <inc> expanded ...` lines under
  `-fkiln-dump-pp-record`, and carried across PCH snapshots with
  `FORMAT_VERSION` 211; BMI `IMAGE_VERSION` unchanged at 116).
- Friend class template head reachability (`Ast::decl_written_exprs(friend)`
  and `Ast::friend_head_refs(friend)` returning `FriendHeadRefs<'_>` /
  `FriendHeadRefSlice<'_>`, spec/ast.md §23.4.1, §18.10, WP-3782, requested by
  a tooling client): every written expression and written reference in a
  friend class template's own template-heads (non-type parameter types,
  type/non-type/template template default arguments, type-constraints, head
  requires-clauses, and nested `[temp.friend]/5` heads; both unqualified and
  qualified forms, patterns and instantiations) is reachable directly from the
  `Friend` declaration outermost head first with a per-head split matching
  `FriendForm::heads`, computed from recorded parser head ranges rather than
  location spans so multiple friends in one macro invocation and heads
  interrupted by `#include` keep exact attribution and spelling locations.
  Zero bytes in `WrittenRefs::friend_head_refs` when `written_refs` is off;
  carried identically across PCH snapshots (`FORMAT_VERSION` 208) and C++20
  module declaration images (`IMAGE_VERSION` 116, which also carries
  `FriendFormKind::Class` rows and their own template-head and `K_HEAD`
  requires-clause on `Payload::Friend` and accepts both class-template and
  function-template friends in `RefsRec::friend_head_refs` so non-template
  classes with qualified/enclosing-member friend class templates or rowed
  function-template friends stay declaration images whether `written_refs` is
  on or off). Instantiated qualified and enclosing-member friend class
  templates also record their `FriendFormKind::Class` row unconditionally
  (with their substituted head when valid, or keeping the pattern head on
  mismatch or substitution failure, regardless of `written_refs`), and hard
  head-substitution errors are diagnosed rather than SFINAE-suppressed.
- `PpRecord::stringized_tokens(sm, loc)` exposes, for any `MadeKind::Stringize`
  made token (`#x` or `#__VA_OPT__( )`), the tokens the stringizer saw paired
  with the exact white-space-before flag it used (`false` for the first token;
  `LEADING_SPACE || START_OF_LINE` at stringize time for subsequent tokens,
  never re-derived from raw source; `Some(empty)` for empty/omitted arguments,
  `None` for non-stringize locations and `PpRecordScope::Structure`;
  `spec/pp.md` "Preprocessing record", WP-3720, requested by a tooling client).
  Stored sparsely at stringize time (0 bytes when recording is off, in
  `Structure` scope, or for stringizations with no internal spaces; 8 bytes
  inline up to 31 tokens, overflow packed bitset past 31; +0 B on
  `<bits/stdc++.h>`), carried through PCH snapshots (`FORMAT_VERSION` 205; BMI
  `IMAGE_VERSION` unchanged).
- Opt-in checked silent folds (`Oven::try_fold_checked`,
  `Oven::fold_rvalue_checked`, `Oven::fold_manifest_checked`,
  `Sema::try_fold_checked`, `Sema::fold_rvalue_checked`,
  `Sema::fold_manifest_checked`, `FoldFlags`, `FoldPolicy`, `FoldValue`,
  spec/oven.md "Checked silent folds", WP-3772, WP-3787): report when a
  silent fold relied on behaviour a non-silent manifest evaluation at the
  strictest supported compat level (`-fclang-compat=22`) rejects
  (`ENUM_RANGE`, `NON_CONSTANT_OP`, `LAX_READ`, `FOLD_EXTENSION`), letting
  clients choose between value+flags (`FoldPolicy::Report`) and
  decline-on-reliance (`FoldPolicy::Strict`). Covers all call depths
  (callees, constructors, destructors, lambdas, default member initializers,
  inlined calls), the leaf fast path, memo/global cache hits (via verified
  `MemoVal` flags, `Alloc::flags` bits 12..15 gated by `Memory::check_mask`,
  static-only `UNVERIFIED_INIT` verification, thawed pointers / pointer NTTPs,
  and `Ast::eval_rejected` for compat-19 pre-evaluated `VarDecl`s /
  `ConstantExpr`s / NTTP arguments, including instantiated/deduced pointer and
  integer NTTPs without tainting unrelated members like `y.k`, per-`TypeId`
  type-walk caching, and C++20 module images), excludes speculative
  `__builtin_constant_p` and contract-predicate trials from outer flags while
  still verifying globals lazily initialized inside trials, and marks
  `fold_outer` capture/unrepresentable redirects and `fold_c_static`
  `fp_in_const_ctx` ops impure in all modes so unchecked memo entries never
  leak into stricter evaluations. Normal compiles run zero checked folds and
  keep their existing fast paths, with two intentional normal-compile
  behaviour fixes matching clang: (1) at `-fclang-compat=22` (WP-3787),
  `Sema::fix_const_int_init`, `check_consteval_only_var`, and `eval_var_init`
  reject out-of-range enum constant initializers for file-scope, local,
  variable-template, and out-of-class template-static `const` integral/enum
  variables (matching `clang++-22`); and (2) at `-fclang-compat=19`,
  `nttp_value_expr`'s `ImplicitCastExpr <BitCast>` fallback accepts
  function-pointer-to-`void *` NTTPs such as `Y<(void*)&fn>` (matching
  `clang++-19`, whereas `main` previously gave internal error
  `sema_nttp_value_no_expression`). At `-fclang-compat=19`, `*p` emits
  `Op::Field` aux 3 and reference binding emits `Op::RefChk` aux 1
  (dispatching one extra op per site on compat-19 bytecode, +392 B live / 0 B
  reserved on `<bits/stdc++.h>`, 0 extra ops at `-fclang-compat=22`). PCH
  snapshot `FORMAT_VERSION` bumped to 206 and BMI `IMAGE_VERSION` bumped to
  114.
- Stated and tested the pattern AST and written-reference contract for
  qualified dependent calls (`N::f(t)`, `N::g(t)`, `N::ft(t)`, `N::ov(t)`,
  `N::h<T>(v)`, `N::h<int>(t)`, `N::template h<T>(v)`, global `::`
  counterparts, dependent qualifiers `T::f(t)` / `B<T>::f(t)` /
  `this->B<T>::mf(t)`, and namespace using-declarations `using M::f;`;
  spec/ast.md §18.12.2, §18.12.7, WP-3719): single non-template targets
  resolve at the definition to a `DeclRefExpr` with no found set, while
  overloaded sets, function templates, and function template-ids stay a
  no-ADL `UnresolvedLookupExpr` keeping `expr_nns` and a closed
  `how=Qualified` found set, matching `clang++-19` and `clang++-22`. Added
  client API test `qualified_dependent_call_forms` and golden
  `found-qualified-calls`.
- Stated and tested the pattern-node-to-definition-set join invariant for
  written references (`spec/ast.md` §18.12.4.1, WP-3717): every ADL
  `UnresolvedLookupExpr` and every dependent operator node with
  `Ast::dependent_oper_candidates` joins its `DEPENDENT` written-reference
  entry (one per operator token for binary folds) whose
  `found_at_definition` equals the node's normalized §18.12.3 declarations
  with `ADL` set, and conversely every `DEPENDENT`+`ADL` entry points to
  such pattern nodes (with every client-visible exception enumerated).
  Verified across the written-reference corpus and §18.8 pinned directories
  by `pattern_nodes_join_definition_sets` in
  `crates/kiln_parse/tests/written_refs_accounting.rs` and
  `tests/conformance/written_refs/found-node-join.cpp`.
- Non-manifest `Oven::try_fold` (and `Oven::fold_rvalue`) now folds `_BitInt(N)`
  scalars of every width (narrow `N <= 128` and wide `N > 128`, signed and
  unsigned) even when a client `SemaBridge` leaves `opaque_size_align` at its
  default `(0, 1)` (spec/oven.md "Trial folds" and "`_BitInt`", WP-3758,
  requested by a tooling client): `TargetTypes` gains `bit_int_max_align_bits`
  and `bit_int_size_align_bits` (shared by `kiln_abi::Target` and
  `kiln_oven::ty` as a single source of truth) when `opaque_size_align` returns
  `(0, _)`, preventing wide `_BitInt` types from degrading to `TyKind::Opaque`
  and narrow `_BitInt` types from getting size 0; `Compiler::convert` also
  declines `TyKind::Opaque` cleanly rather than panicking. Widths `<= 128` stay
  on the allocation-free leaf fast path and widths `> 128` decline cleanly to
  the full arbitrary-width path (`TyKind::WideInt` / `crate::bigint`). PCH
  `FORMAT_VERSION` 201 (BMI `IMAGE_VERSION` unchanged).
- Concatenated `StringLiteral` token locations in source order
  (`Ast::string_token_count`, `Ast::string_token_loc`,
  `Ast::string_token_locs`, and the corresponding `ExprArena` accessors
  returning `StringTokenLocs<'_>`, spec/ast.md §5.3, WP-3716; clang's
  `StringLiteral::getNumConcatenated` / `getStrTokenLoc`): single-token
  literals add nothing (0 bytes in the cold table; their one location is
  the node's `loc`), while concatenations of two or more tokens store a
  `ListId` of raw `Loc` words in `ColdExprData::string_token_locs`,
  keeping macro locations intact and preserving locations through
  user-defined literals, unevaluated strings, and template instantiation.
  Carried by PCH snapshots (`FORMAT_VERSION` 202) and C++20 module
  declaration images (`IMAGE_VERSION` 111, `COLD_STR_TOKS` bit 19).
- Per-declaration written template arguments of explicit specializations and
  explicit instantiations (`Ast::spec_written_args`, `SpecWrittenArgs`,
  spec/ast.md §8.3, WP-3766): records `(name_loc, ArgListId)` in source
  order for every declaration that writes a template argument list across
  class explicit specializations, class explicit instantiations
  (`extern template` and `template`, in either order or duplicated), member
  class template specializations and instantiations, variable template
  explicit specializations and instantiations, and function template
  explicit specializations and explicit instantiations writing `<...>`
  (omitting deduced explicit specializations and deduced explicit
  instantiations; a written `f<>` gives an empty-list entry), keeping exact
  type sugar (`__typeof_unqual__`, aliases, `decltype(...)`) and non-type
  argument expressions identically under both `-fclang-compat=19` and
  `-fclang-compat=22` while leaving `TemplateTables::args_as_written`
  clang-compatible. Overflow rows are allocated only for multi-declaration
  entities and variable/function explicit instantiations writing `<...>`
  (zero overflow storage for single-declaration class explicit
  specializations/instantiations, single-declaration variable explicit
  specializations, and pure redeclared function explicit specializations;
  `+4,407` live bytes, `+0.01%`, across `<bits/stdc++.h>` at `-std=c++2c`).
  Carried by PCH snapshots (`FORMAT_VERSION` 204) and C++20 module
  declaration images (`IMAGE_VERSION` 113).
- Public conservative side-effect query
  `kiln_parse::has_side_effects(&Ast, ExprId) -> bool`
  (`kiln_ast::side_effects::has_side_effects`, spec/ast.md §28, WP-3708):
  runs on a finished `Ast` without a live `Sema` and returns `false` only
  when evaluating the expression (outside unevaluated operands and lambda
  bodies) writes no object, calls only visibly effect-free functions
  (`__attribute__((const))`/`pure` non-virtual or devirtualized, trivial
  special members, or known-pure builtins), cannot throw, and reads no
  `volatile` object. Dependent, erroneous, macro-expanded, `StmtExpr`,
  `VAArgExpr`, virtual non-final, and explicitly throwing calls answer
  `true`; `Sema::has_possible_side_effects` delegates to the shared walker
  preserving clang's warning behaviour.
- Conformance tests and specification coverage pinning qualified friend
  function template constraint matching (`[temp.over.link]/6`,
  `[temp.friend]/1`, `[dcl.meaning]/1`, spec/sema-templates.md §4.8,
  WP-3738): a constrained qualified friend function template
  (`template<class U> requires C<U> friend void A<V>::g(U);`) does not
  match an unconstrained member across non-template, explicit-specialization,
  and dependent qualifiers (kiln and GCC reject all three; clang 19 and 22
  diverge for template-scoped qualifiers while rejecting the non-template
  form), with matching unconstrained and constrained valid controls granting
  access.
- Lean `Structure` scope for the preprocessing record (`PpRecordScope::Full`
  default, `PpRecordScope::Structure`, `PpOptions::pp_record_scope`,
  `FrontEndOptions::pp_record_scope`, `PpRecord::scope()`, and driver flags
  `-fkiln-pp-record=structure` / `-fkiln-pp-record=full`, spec/pp.md
  "Preprocessing record", WP-3729): records only inclusions (with instances
  and `#embed` resources, `IncOutcome::SkippedGuard { def: Option<DefIx> }`),
  skipped-group inclusions, conditionals (with `enclosing` and `cond_at`),
  `#pragma once`, and declaration-image imports (for `inclusion_of`), skipping
  all macro and stage-3 recording work. Every query over an unstored table
  returns its empty/`None`/`Unknown` answer without panicking;
  `-fkiln-dump-pp-record` prints only the kept sections in `Structure` scope.
  Carried in PCH snapshots (`FORMAT_VERSION` 200, narrowing `Full` PCHs to
  `Structure` cleanly and reporting `RecordCarry::NarrowerScope` for a
  `Structure` PCH loaded by a `Full` consumer); cuts `pp.record` bytes by
  65.6% (9.78 MB to 3.37 MB) and recording peak RSS overhead by ~63% (+7.58 MiB
  to +2.80 MiB) on `<bits/stdc++.h>` (`-std=c++2c`).
- Per-specialization `SpecRef` rows (`spec/ast.md` §18.9.2, §18.9.4, WP-3743)
  are now recorded for dependent names in template-head entries and deferred
  `explicit(expr)` specifiers: non-type template parameter types (including
  inside template-template parameter heads), NTTP placeholder type-constraints
  (in function, class, and variable templates, matching the type-parameter
  type-constraint key), and deduction-guide and constructor/conversion template
  `explicit(expr)` specifiers (keyed by the specialization). No `SpecRef` rows
  are added for non-dependent forms or SFINAE failures; rows round-trip through
  PCH snapshots and module declaration images with no format version bump.
- Token-less compiler selections in the opt-in written-reference table
  (`TokenLessCause`, `TokenLessRole`, `TokenLessSelection`,
  `Ast::token_less_selections`, `Ast::token_less_for`,
  `Ast::token_less_naming`, `Ast::token_less_adl_set`, spec/ast.md §18.15,
  WP-3706): records calls and lookups sema makes with no written token of
  their own — range-for (`begin`/`end`, member, ADL, or built-in array),
  structured bindings (`tuple_size`, `tuple_element`, `get<I>` member/ADL, or
  built-in array/aggregate), implicit conversions (converting constructors,
  conversion functions, built-in conversions), `new`/`delete` (`operator new`,
  `operator delete`, destructor), coroutines (`coroutine_traits`,
  `await_transform`, `operator co_await`, `await_ready`/`suspend`/`resume`,
  and all promise hooks), and defaulted comparisons (`operator==` and
  `operator<=>` member/base selections, including rewritten/reversed
  candidates). Each 40-byte row carries its typed causing node (`ExprId`,
  `StmtId`, or `DeclId`), role, index, selected entity, template `found`,
  lookup `how` (`member`/`adl`/`both`/`builtin`), `udir`, interned ADL
  associated set, and per-specialization key (with SFINAE rollback and
  non-dependent template-pattern deduplication). Zero heap overhead when
  `written_refs` is off; appended as a sorted `token-less` section in
  `-fkiln-dump-written-refs` and carried through PCH snapshots
  (`FORMAT_VERSION` 203) and C++20 module declaration images
  (`IMAGE_VERSION` 112).
- Friend declarations' function-relevant decl-specifiers (`constexpr`,
  `consteval`, `inline`) and their token locations are now recorded on
  `FriendForm` (spec/ast.md §23.1, §23.2, §23.5, §23.6, WP-3732):
  `FriendForm::specs: FriendDeclSpecBits` fits in one padding byte so
  `size_of::<FriendForm>()` stays 40 bytes, and token locations live in
  `ColdDeclData::friend_spec_locs` (`FriendDeclSpecLocs`, allocated only when
  `specs` is non-empty). Unqualified friend functions and function templates
  with `constexpr`/`consteval`/`inline` now also get a `FriendForm` row;
  `FriendFormView` exposes `decl_specs()`, `constexpr_kind()`,
  `is_constexpr()`, `is_consteval()`, `is_inline()`, `spec_locs()`,
  `constexpr_loc()`, `consteval_loc()`, and `inline_loc()`, and
  `-fkiln-dump-friend-forms` prints `constexpr@<loc>`, `consteval@<loc>`, and
  `inline@<loc>`. Carried through template instantiation, PCH snapshots
  (`FORMAT_VERSION` 196), and module declaration images (`IMAGE_VERSION` 108).
- Inclusion directives in skipped conditional groups in the preprocessing
  record (`PpRecord::skipped_inclusions()`, `SkippedIncIx`,
  `SkippedInclusion`, `SkippedIncOperandKind`, spec/pp.md "Preprocessing
  record", WP-3728): records `#include`, `#include_next`, `#import`, and
  `#embed` directives encountered inside skipped groups with their kind, `#`
  and logical-line end locations, raw operand (`HeaderName`, unexpanded
  `Macro`, or `Malformed` with zero diagnostics), innermost enclosing skipped
  conditional (`CondIx`), and include context (`parent()` / `inclusion_of`).
  Live `incs()` and recording-off scanning are unchanged (zero allocation and
  one branch when off). Dumped by `-fkiln-dump-pp-record` as `skipped-inc`
  lines and carried by recording PCH snapshots (`FORMAT_VERSION` 197).
- Written width expression sugar on dependent `_BitInt(expr)` types
  (`TypeView::DependentBitInt`, `TypeContext::dependent_bit_int`,
  spec/types.md §5.2, §7.2, §8.4, §21, WP-3736): `DependentBitInt` now keeps
  each spelling's written width `ExprId` as sugar (`ExprOperand::Expr`, stored
  inline in `TypeNode::data` with `AUX_PROFILE` clear) while canonicalizing by
  expression profile (`ExprOperand::Profile`, `AUX_PROFILE` set), printing each
  spelling's written width and reporting it through `TypeContext::written_exprs`.
  Carried across PCH snapshots (schema unchanged, `FORMAT_VERSION` 195) and
  C++20 module images (`IMAGE_VERSION` 109, `ExTy::DepBitInt`).
- Written extents of clauses (`kiln_ast::clause_extents::ClauseExtents`,
  `kiln_parse::clause_extent::ClauseExtents`, `ParseOptions::clause_extents`,
  `FrontEndOptions::clause_extents`, `-fkiln-clause-extents`, spec/ast.md §27,
  WP-3703): opt-in side table recording exact written extents and list
  punctuation (`:`, `,`, `<`, `>`, `[`, `]`) for mem-initializer lists,
  base-specifier lists, template argument lists (including split `>>`), lambda
  capture lists, and attribute specifiers (`[[...]]`, `__attribute__((...))`,
  `__declspec(...)`, `alignas(...)`, including attributes sema drops and what
  each specifier appertains to). Core AST nodes (`StmtNode` 16 B, `AttrNode`
  16 B, `ExprNode` 20 B, `CtorInit` 16 B, `BaseSpec` 12 B) are unchanged; cost
  when off is 0 bytes (+0.00% on `bench/frontend/nested-template-ids`). Carried
  by PCH snapshots (`FORMAT_VERSION` 195) and C++20 module images
  (`IMAGE_VERSION` 107).
- Written extents of statements (`kiln_ast::stmt_extent::StmtExtents`,
  `kiln_parse::StmtExtents`, `-fkiln-dump-stmt-extents`, spec/ast.md §26,
  WP-3702): every written statement across all 26 `StmtKind`s now has an
  exact `(first, last)` token extent and half-open byte range including its
  terminating `;` where the grammar ends in one (while `consteval { ... }`
  ends at `}`, C++23 trailing labels before `}` end at `:`, instantiated
  statements including `if constexpr` keep their pattern extent, and
  desugared/synthesized/error-recovery statements return `None`). `StmtNode`
  remains 16 bytes; end tokens are recorded in a sparse sorted
  `StmtArena::end_locs` side vector (PCH snapshot `FORMAT_VERSION` 194,
  module image unchanged). `cargo xtask extents` now compares both
  expressions and statements against `clang++-19` across `tests/conformance`
  with 0 mismatches.
- `Ast::explicit_inst_qualifiers(d: DeclId) -> impl Iterator<Item = (Loc, Option<NnsId>)>`
  records every explicit instantiation targeting `d` (keyed on `first(d)`), in
  source order, with the `extern` or `template` keyword location and the
  written nested-name-specifier (`None` when written unqualified), including
  explicit instantiations that have no effect (after an explicit
  specialization, redundant `extern template` declarations, and diagnosed
  duplicate definitions / declarations after definitions; spec/ast.md §4.2,
  WP-3721). Stored in `TemplateTables::explicit_inst_qualifiers` (0 bytes for
  entities without explicit instantiations) and carried by PCH snapshots
  (`FORMAT_VERSION` 193) and module declaration images (`IMAGE_VERSION` 106,
  via `ExplInst::qualifiers` and `explicit_inst_qualifiers`).
- Full lookup provenance and built-in candidate entries for operator uses in
  the written-reference table (spec/ast.md §18.7.4, §18.13, WP-2920, WP-3701):
  non-member `Operator` entries (direct, rewritten/reversed comparisons,
  `co_await`, and dependent per-specialization / keyed rows) now report
  `how=both` when ordinary unqualified lookup and ADL both find the selected
  function (keeping `found=` and `udir=` from ordinary lookup) and carry the
  operands' associated sets (`adl-ns=`, `adl-cls=`, `adl-enum=`); member
  operators remain `how=member` with no ADL set. When operator overload
  resolution runs because an operand has class or enumeration type and
  selects a built-in candidate (`[over.built]`), the table now records an
  `Operator` entry with flag `REF_BUILTIN` (`64`), `how=builtin`, dumped
  `(builtin)`, and the associated ADL set (consistent with dependent
  `SPEC_BUILTIN` rows, which also gain the associated set for class/enum
  operands); operators on fundamental/pointer operands still record no entry.
- `Ast::decl_qualifier(d: DeclId) -> Option<NnsId>` records the written
  nested-name-specifier on qualified declarations with template arguments,
  alias template specializations, typedefs, and namespace aliases kept as
  written (spec/ast.md §4.2, WP-3690): covers out-of-line member
  functions/vars/nested classes/enums, explicit and partial specializations,
  namespace-qualified definitions, member templates (forwarded from their
  pattern), `using enum`, `using` (consistent with `Ast::using_qualifier`),
  qualified friends, and explicit instantiations of members, classes, and
  templates (recorded on the target specialization/member's first
  declaration). Stored in `ColdDeclData::decl_qualifier` (0 bytes per
  unqualified declaration) and carried by PCH snapshots (`FORMAT_VERSION`
  192) and module declaration images (`IMAGE_VERSION` 105).
- Written label uses (`goto l`, `&&l`, and `asm goto` label operands) are
  now recorded in the written-reference table with role `RefRole::Label`
  (`label`), pointing to their `LabelDecl` (updated to the `l:` definition
  location after a forward jump; pattern-local in templates with no
  per-specialization rows, matching local variables and parameters), and
  `AstNames::decl_key` gives every label (including multiple `__label__`
  declarations of one name in a function) a unique stable key
  (spec/ast.md §18.4, §18.8, WP-3688). Carried by PCH snapshots
  (`FORMAT_VERSION` 191) and module declaration images (`IMAGE_VERSION`
  104).
- `FrontEndOptions::decl_extents` (default `false`) enables the
  declaration-extent table (`fe.ast.decl_extents`, spec/ast.md §19) from
  the front-end library entry without passing `-fkiln-decl-extents` on
  argv; either the option or the flag enables it (spec/driver.md
  "Front-end library entry", WP-3694).
- Lookup-context (naming) class on per-specialization and keyed
  written-reference rows (WP-3695, spec/ast.md §18.9.1, §18.14.2):
  `SpecRef::naming_class` and `SubstRef::naming_class` record the
  canonical first declaration of the class in which a resolved `Member`
  or `Qualified` lookup ran ([class.access.base]/5), including dependent
  member and class-scope operators (`operator+`, `operator->`, class
  `operator new`/`delete`, surrogate calls) and nested member chains,
  staying `None` for non-class, ADL, built-in and unresolved rows.
  Distinct naming classes stay distinct rows in `WrittenRefs::specs()`.
  `-fkiln-dump-written-refs` prints `naming=<class>` only when it
  differs from the semantic parent of `entity`. Carried by PCH snapshots
  (`FORMAT_VERSION` 189) and module declaration images (`IMAGE_VERSION`
  103).
- Opt-in shared bytes on `FrontEnd::consulted` (`FrontEndOptions::consulted_bytes`,
  `Consulted::bytes: Option<Arc<[u8]>>`, `SourceManager::shared_original_bytes`,
  spec/driver.md "Front-end library entry", WP-3692): when enabled, each
  consulted entry carries the shared bytes read for that event (the
  resolver's shared `#embed` buffer or the source manager's shared buffer
  for a loaded `__has_include` hit) with no second read; off by default
  with `bytes == None` and no extra allocation or copy.
- Entity keys in evaluation session results (WP-3481,
  spec/eval-session.md §4.1 "Entity keys"): every `Entity` of a run's
  value tree and of `RunError::Uncaught` carries `key`, the key
  printer's text (spec/types.md §12.1): a type's `type_key`
  (`store<f()::Local>`, `S<(int *)nullptr>`, `sib(bool)::L#2`), a
  declaration's new `AstNames::decl_key` (`stat(bool)::x#2`,
  `ov(long)`). Two entities are the same exactly when their keys are
  equal, within a session and across sessions on one translation unit,
  also for a class a run instantiated (`decl` `None`). The type key now
  names a pointer or reference template argument by its declaration key,
  so a second static local of one name and an overload print apart
  (`P<&f()::x#2>`, `P<&ov(long)>`).
- The shadow a using-declaration named, for tooling clients (WP-3401,
  spec/ast.md §4.2): when a using-declarator's lookup finds a
  using-shadow (`namespace acme { using std::string; } using
  acme::string;`), the new shadow records the shadow it found, while its
  target stays the entity. The total accessor `Ast::shadow_named(s)` gives
  that first link, and a client walks the chain link by link. It covers
  namespace, block and class scope, one record per shadow of an overload
  set, inheriting constructors (the nominated base's shadow) and each
  specialization of a template. A cold map holds a row only for a shadow
  that found a shadow. PCH snapshots and module images carry it (a fourth
  word in an image's shadow records).
- Substitution keys of the written-reference table, stage 0 (WP-3540,
  spec/ast.md §18.14), for tooling clients: an opt-in sub-switch
  `-fkiln-written-ref-keys` (`ParseOptions::written_ref_keys`,
  `FrontEndOptions::written_ref_keys`; implies `-fkiln-written-refs`)
  and a second table beside `specs()`, keyed by a completed substitution
  of a template pattern (a partial specialization match, a satisfaction
  check, a default template argument, an alias template: kind, template,
  canonical arguments, payload), with what each dependent entry bound to
  under it (`WrittenRefs::subst_keys`, `subst_rows`, `subst_key_of`,
  `subst_rows_of`, `subst_rows_naming`, `SUBST_DEPENDENT`,
  `SUBST_EXPANDED`). The substituter's key scopes buffer rows privately
  and commit them once per identity at a completed close. The table is
  carried in PCH snapshots and module images, and a prefix or unit made
  without keys, or keys an image left out, are listed
  (`Unrecorded::PrefixKeys`, `ModuleKeys`, `ModuleKeysLeftOut`;
  `subst_keys_complete()`); the dump prints keyed rows and the memory
  report a `written_refs.subst` row. No compiler path opens a key yet;
  `specs()` and every dump are unchanged with the sub-switch on or off.
  PCH `FORMAT_VERSION` 184, `IMAGE_VERSION` 98.
- Substitution keys, stage 1 (WP-3541, spec/ast.md §18.14.10): a
  partial specialization match opens a `PartialMatch` key. Its rows are
  what each written name of the partial's arguments bound to under the
  deduced arguments (ADL sets, qualified names, operators, nested
  matches), and every key has a root, `WrittenRefs::subst_root(id)`: one
  `RootSlot` per written argument, the arguments as substituted, so a
  reader walks to the operator function, constructor or conversion no
  written name selects (`RootTag`, `RootSlot::{as_args, as_expr,
  as_type}`). Partial ordering and an empty pack expansion record
  nothing. Runs that record and do not complete are counted
  (`subst_not_completed`); the memory report gains `written_refs.roots`
  and `written_refs.subst.not_completed`. Roots are carried in PCH
  snapshots and module images; `specs()` is unchanged. PCH
  `FORMAT_VERSION` 186, `IMAGE_VERSION` 100.
- What a using-declaration names, for tooling clients (WP-3403,
  spec/ast.md §4.2): total accessors `Ast::using_named(u)` (each shadow
  with its target and the member that hides it, `UsingNamed`),
  `Ast::shadow_hider(s)`, `Ast::shadows_hidden_by(m)` (a scan of the
  class) and `Ast::overridden_methods(m)` (read at the first declaration).
  The rules the record keeps are stated: one mark in either declaration
  order, the hider is the corresponding member's in-class declaration,
  marks set by the class's `}` for implicit hiders, a pattern's dependent
  correspondence left to each specialization, and `Ast::lookup_local`
  holding hidden shadows while sema's lookups never find one. A class-scope
  using-declarator repeated through another class now makes its own shadow,
  which replaces the earlier one in lookup, as at namespace scope.
- Using-shadows of unresolved names (WP-3400, spec/ast.md §8.8): an
  `UnresolvedLookupExpr` keeps, per element of its declarations, the
  `UsingShadow` through which lookup found it (`legacy::forward<T>` after
  `namespace legacy { using std::forward; }`), as clang's
  `UnresolvedLookupExpr::decls()` does, for tooling clients: total
  accessors `Ast::unresolved_shadow(e, i)` and
  `Ast::unresolved_found_pairs(e)`. A parallel cold list
  (`templates.unresolved_found`), only on nodes with a shadow; kept
  through instantiation, PCH snapshots and module images (`COLD_SHADOWS`).
- Written references for every dependent template-id whose template name
  is not dependent (WP-3405, spec/ast.md §18.5): a member variable
  template of the current instantiation named after `this->` (`this->mw<T>`,
  `this->template mw<T>`) in a class without a dependent base now names
  the template, as `mw<T>` and `S::mw<T>` already did, so a rename of a
  template claims every token of its name in a template that uses it
  with dependent and non-dependent arguments. The rule and its
  exceptions (function template-ids keep their found set, a dependent
  base keeps `this->` names dependent, unknown specializations have no
  definition-context lookup) are written down, with goldens for each
  form and through PCH snapshots and module images (no format change).
- Function-name spans for tooling clients (WP-3280, spec/ast.md §24):
  with `-fkiln-fn-names` (or `-fkiln-dump-fn-names`, which prints it), each
  string `__PRETTY_FUNCTION__`, `__FUNCTION__`, `__func__`,
  `__builtin_FUNCTION()` and `std::source_location::function_name()`
  make has a record of the byte range of every declaration name printed in
  it and the declaration it names (namespaces, classes, the function,
  parameter and return types as written, template parameters and the
  bracketed arguments). Read with `Ast::fn_name_of_string` (at a
  `PtrBase::StringLit` pointer), `fn_name_of_value`,
  `fn_name_of_predefined` and `fn_name_at_use`. `KILN_FN_NAMES_VERIFY=1`
  self-checks every record; the harness directive `fn-names:` compares
  the dump with a golden. Off by default; the strings are unchanged. PCH
  snapshots and module images do not carry the table yet (PCH format 178
  for the self-check's new diagnostic id).
- Silent-failure marks (WP-3281, spec/ast.md §4.1): `DeclArena::subst_failed`
  says which invalid declarations kiln made invalid while every error was
  trapped (SFINAE or a discarded capture) and what failed to form (a
  function signature, an `explicit` specifier, a variable or class partial
  specialization choice, a local of a failed signature, other); in a
  translation unit without errors every invalid declaration is marked.
  The dump prints `subst-failed=<kind>`; snapshots carry the marks (PCH
  format 176); `-fkiln-verify-subst-failed` / `KILN_VERIFY_SUBST_FAILED=1`
  checks the rule. Under a trap, a class template used inside its own
  definition and a lambda naming `this` in a requires-expression are no
  longer made invalid, and an implicit definition is not a SFINAE context.
- Module images carry the arguments as written of every specialization
  they list (WP-3102, spec/ast.md §8.3, spec/modules.md §11.11
  "Arguments as written"): an importer's partial specializations,
  explicit specializations of class, variable and function templates
  have the `TemplateTables::args_as_written` row the interface's parse
  gave, each non-type argument the expression written (built from its
  section, never evaluated), and its non-dependent written array bounds
  keep their expressions (`WrittenArray` type records); a partial
  specialization of a member template redeclared in an instantiation of
  its class gets the original's row, substituted (`In<U, f(7)>` in
  `O<long>`). PCH snapshots already carried both (now tested).
  `IMAGE_VERSION` 95.

- The value of each immediate invocation of a default argument or default
  member initializer per use (WP-3279, spec/ast.md §5.8.2):
  `ColdExprData::use_imm` on the `CXXDefaultArgExpr`/`CXXDefaultInitExpr`
  beside its source-location record, read with
  `Ast::default_use_immediate_value`, carried in PCH (format 175) and
  printed by the AST dump as the use's `ConstantExpr` value.
- The search directories the driver drops, in the lookup log (WP-3275,
  spec/driver.md "Dropped directories", spec/pp.md "Lookup log"):
  `SearchList::dropped()` and `LookupLog::dropped` give each requested
  directory the list does not search (nonexistent ones, the toolchain's
  own included, and duplicates by identity such as a symbolic link to an
  earlier `-I`) with its path, group, whether it is the toolchain's
  (`SearchDirSpec::toolchain`, `SearchDirSpec::of_toolchain`), its index
  in the command's order, the position in the list it would have been
  searched at, why (`DropReason`) and, for a duplicate, the directory
  searched instead. The search list and `-v` are unchanged. PCH
  snapshots (format 174) carry it, and their schema hash now covers the
  lookup log.
- The module probes of `import` in the lookup log (WP-3276, spec/pp.md
  "Lookup log", spec/modules.md §2): each `-fprebuilt-module-path`
  candidate (`.pcm`, `.cppm`, `.ixx`, `.cpp`) and the standard library
  module's source, hit or miss, in probe order, as a `LookupForm::Module`
  lookup whose name is the candidate joined onto the working directory;
  replay repeats them as it repeats absolute names
  (`IncludeResolver::record_module_probe`).
- Written constant array bounds for tooling clients (WP-3015,
  spec/types.md §7.2 "Written bounds", §8.4): a constant bound keeps its
  written expression as type sugar after it folds, on a variable, a
  member, a parameter of reference-to-array type, a `sizeof` or cast
  operand and every bound of a `new` after the first, and in a class
  template's pattern and its instantiations; the canonical type is the
  value's (`int[f(2)]` is `int[2]`). `TypeContext::written_exprs(ty)`
  and `written_arg_exprs(args)` give the expressions written in a type
  or an argument list, so a walk from a declaration reaches every call
  written there. The PCH snapshot format is version 173.
- The arguments as written of a class-scope explicit specialization of a
  member function template (WP-3142, spec/ast.md §8.3 "Arguments as
  written"), and of every explicit specialization of a function or
  variable template: `TemplateTables::args_as_written`, where an
  instantiation-dependent argument (`h<sizeof(sizeof(g(T())))>`) stays
  an expression.

- A friend's written form on the `Ast` (WP-3164, spec/ast.md §23): each
  friend written with a qualified declarator-id, a template-id, a
  special member name, or a qualified class name with a template-head of
  its own has a `FriendForm` row with its kind, the qualifier and the
  template arguments as written (instantiation-dependent expressions
  included), its own template-heads and trailing requires-clause, the
  templates found, and its entity (a candidate when it is matched per
  specialization). `Ast::friend_form(fd)` answers `Row`, `None` or
  `NotCarried` (a friend from a module image). Sema matches friends from
  the row; the written-reference entry of a friend's name takes the row's
  entity; a qualified class friend's type keeps its written qualifier
  (`struct ::G`, `struct Bq<sizeof (sizeof (f(T())))>::Y`), as clang's
  dump shows it; `friend void Bq<8>::template t<1>();` parses.
  `-fkiln-dump-friend-forms` prints the rows. PCH snapshots (format 172)
  carry them; module images do not yet.

- The declarator group of a shared decl-specifier in the written-reference
  table (WP-3144, spec/ast.md §18.3.1): in `S a, b;` the entry of `S` is
  still enclosed by `a`, now with the flag `REF_GROUP` (32), and
  `WrittenRefs::holders(id)` gives every declaration of the group
  (`group(first)`, `groups()`); member declarator lists, `typedef` lists
  and a function and a variable in one group are covered, a group of
  one and a structured binding declaration have no mark. The dump prints
  `shared=` after `in=`. PCH snapshots (format 170) and module images
  (version 93) carry the groups.
- The mem-initializers of a constructor defined in a template on the
  `Ast` (WP-3026, spec/ast.md §8.6): `Ast::pattern_mem_inits(ctor)` gives
  the `:`, a `failed` flag and, per mem-initializer in written order, the
  member, base or delegated-to type the definition resolved (or the
  identifier when it names nothing), the written range, the pack
  expansion and the initializer's expressions (a braced list as a
  type-`void` `InitListExpr`). It is the one record instantiation reads,
  and PCH snapshots (format 166) and module images (version 89) carry
  it. A pack expansion `m(args)...` whose name is neither a member nor a
  type is now reported at the definition, as clang does.
- An inventory of the Sema tables that hold a template's parsed syntax
  off the `Ast` (WP-3027, spec/ast.md §8.7), each reachable from the
  `Ast` or with its follow-up row (WP-3120..WP-3124).
- The maker of a string kiln makes itself (WP-3000, spec/ast.md §5.8.1):
  `ExprArena::string_maker(origin)` and `Ast::string_maker_of(value)`
  lead a pointer to a source-location, reflection or contract-site
  string held in a constant to its maker, `StringMaker::SourceLoc {
  role, decl }` (the use's role and the declaration it is evaluated in;
  a default argument counts as its caller's use), `Reflection` or
  `ContractSite`, for tooling clients.

- The unit's tokens as a table (WP-2825, spec/parse.md §2.6): with
  `FrontEndOptions::token_table` (`ParseOptions::token_table`) a tooling
  client reads `FrontEnd::token_table` (`ParsedTu::token_table`): every
  token the preprocessor delivered to the parser, in order, with its
  kind, location, spelling length and macro / macro-argument flags in
  16 bytes; a `>>`, `>=` or `>>=` the parser split to close a template
  argument list is the tokens it consumed; `starts_token(file, offset)`
  and `token_at(file, offset)` answer per file in O(log n), with no
  second lex (a skipped group starts no token). Off by default, one
  branch per token when off.
- The written-reference table records operator uses and user-defined
  literals (WP-2820, spec/ast.md §18.13): the operator token of an
  operator expression whose overload resolution selected a function is
  an entry of the new role `operator` naming it (unary, binary,
  compound-assignment, increment, `=`, `,`, `[]` and `()` with their
  closing token in `WrittenRefs::close`, one entry per `operator->` of
  an `->` chain, surrogate calls, implicitly declared and defaulted
  operators), with `how` `member` or `adl` where it applies; a rewritten
  or reversed comparison is flagged `REWRITTEN` / `REVERSED`, with a
  second entry when the comparison of a `<=>` result with zero is itself
  overloaded; a failed resolution on a class or enumeration operand is
  `UNRESOLVED`. The ud-suffix of every user-defined literal (integer,
  floating, character, string of any prefix, raw, literal operator
  templates, each suffixed piece of a concatenation) is a `ud-suffix`
  entry over the suffix's own bytes, located through line splices,
  which its literal operator's callee joins. PCH snapshots
  (`FORMAT_VERSION` 164) and module images (`IMAGE_VERSION` 88) carry
  them. Dependent operators and folds follow (WP-2910, below), then `new`,
  `delete` and `co_await` (WP-2911, below).
- Written references for friends kept as a function type and for
  variable template-ids (WP-3008, WP-3009, spec/ast.md §18.4, §18.5,
  §18.11.2): a friend function template specialization with dependent
  arguments (`friend void f<>(T);` in a class template) has a dependent
  `elaborated` entry whose found set is the templates lookup found, a
  row per instantiation naming the specialization befriended, and the
  `<` and `>` of its template argument list (`WrittenRefs::template_args`,
  dump `args=`); a [temp.friend]/5 friend (`template <class T> friend
  void n::S<T>::f();`) names the member of the class pattern its
  qualifier names (the primary's, or a partial specialization's own);
  `n::v<T>` names the variable template instead of being dependent.
  The `spec-target` and `elaborated` entries of a template-id
  declarator-id name the template the declaration matched, not the
  first of several overloads lookup found. PCH `FORMAT_VERSION` 167,
  `IMAGE_VERSION` 90.
- The written-reference table records dependent operators (WP-2910,
  spec/ast.md §18.13.6, [temp.dep.candidate]/1): an operator with a
  type-dependent operand that could select an operator function is a
  `DEPENDENT` `operator` entry at its token with the found set of its
  definition (the non-member candidates of `operator@` and the `ADL`
  flag; none for `=`, `[]`, `()` and `->`), and each specialization that
  reached it has rows: the operator function selected (`how` `member`,
  `adl`, `udir=`), `REWRITTEN` / `REVERSED` for a rewritten or reversed
  candidate, a row per `operator->` of a dependent `->` chain in
  application order, and a new `SPEC_BUILTIN` row (dumped `(builtin)`,
  `how=builtin`) for a built-in candidate or a call through a pointer
  to function, so a specialization that reached the token is told from
  one that never did (a discarded `if constexpr` branch). Each operator
  token of a fold-expression is an entry with one row per distinct
  resolution of the expansion (an expansion applying no operator gets a
  `(builtin)` row). A call whose callee is not a function name and which
  is type-dependent (`lt(a, b)` with a function object) is an entry at
  `(`; a data member `t.f` called as `t.f(x)` is not covered. PCH
  snapshots (`FORMAT_VERSION` 168) and module images (`IMAGE_VERSION`
  91) carry the operator pattern nodes.
- The written-reference table records new-, delete- and
  await-expressions (WP-2911, spec/ast.md §18.13.6, [expr.new]/12,
  [expr.delete]/9, [expr.await]/3.3): the `new` keyword is an `operator`
  entry naming the allocation function selected (a class's own or the
  global one, an allocation function template's specialization with
  `found=` the template), `delete` (`delete[]` one entry over its three
  tokens) the deallocation function (sized, aligned and destroying forms;
  under a virtual destructor, the static type's), `how=qualified`;
  `::new` / `::delete` have the `::` as lead. `co_await` names the
  `operator co_await` applied (member, non-member, by ADL, after
  `await_transform`); none applies, `co_yield` and the suspend points
  have no entry. Dependent ones (a dependent type or operand, any
  `co_await` of a coroutine template) are `DEPENDENT` entries (with the
  definition's `operator co_await` lookup as found set) whose rows name
  what each specialization selected, `(builtin)` for an await with no
  `operator co_await`; failed ones are `UNRESOLVED`. No carriage change.
- A refused evaluation session's diagnostics as data (WP-2827,
  spec/eval-session.md §2, spec/diag.md §10.4):
  `SessionRefused::TuHasErrors` and `Stopped` carry `records`
  (`kiln_diag::DiagRecord`: id, severity, message, group, option, caret
  location as buffer and offset plus presumed file, line and column, and
  the notes), which outlive the call (`SessionRefused::records()`,
  `kiln_diag::diag_records`, `SessionFrontEnd::records`); `Stopped`
  carries `stack_exhausted`, the phase when the native-stack guard
  stopped the unit (`SessionRefused::stack_exhausted()`,
  `StackPhase::of_record`), so a client no longer reads the rendered
  line to recognise a stack trip.
- Builtin-macro literal provenance (WP-2821, spec/ast.md §22, spec/pp.md
  "Builtin macros"): with `-fkiln-builtin-literals`
  (`FrontEndOptions::builtin_literals`, `PpOptions::builtin_literals`)
  a tooling client reads which builtin macro a literal came from with
  `Ast::literal_builtin`: `__LINE__`, `__FILE__`, `__FILE_NAME__`,
  `__BASE_FILE__`, `__COUNTER__`, `__INCLUDE_LEVEL__`, `__DATE__`,
  `__TIME__`, `__TIMESTAMP__` and `__FLT_EVAL_METHOD__`, written
  directly, through a user macro, as a macro argument, or pasted and
  stringized into the literal, any piece of a concatenated string
  included. `-fdump-ast` appends ` from <name>` to such a literal. Off
  by default and free when off.
- `ExprArena::predefined_function` (WP-2823, spec/ast.md §16): a
  `PredefinedExpr` (`__func__`, `__FUNCTION__`, `__PRETTY_FUNCTION__`)
  records the function it names, as clang's `getPredefinedExprDecl`
  finds it: a lambda's call operator, the constructor of a member
  initializer, a coroutine, the pattern's function in a template and the
  specialization in an instantiation; `None` at namespace scope, in a
  default argument, a default member initializer or a requires-clause
  (where clang warns). Always on, in a word the node already had; module
  image version 87, PCH snapshot format 161.
- Written references (WP-2828, spec/ast.md §18.11.2): the name after a
  `decltype(...)::` or splice specifier (`[: r :]::`,
  `template [: r :]<A>::`, `typename [: r :]<A>::`) has the qualifier
  `RefQualifier::SPECIFIER` (it was `NONE`) and the specifier's first
  token as `WrittenRefs::specifier_lo`, so `qualified_lo` gives where
  `decltype(s)::m` begins; the dump prints `q=specifier:L:C`. Expression
  extents already began such a name at its specifier, as clang does; a
  test pins it.
- `-imacros <file>` (WP-2822; also `--imacros`, `--imacros=`): the
  file's directives run and its text is discarded, every `-imacros`
  before every `-include`, as clang (`#__include_macros` in the
  predefines; the directive elsewhere is an error); in the dependency
  output and the lookup log. `-iprefix`, `-iwithprefix` and
  `-iwithprefixbefore`, with GCC's `--include-prefix`,
  `--include-with-prefix[-after|-before]` aliases, in clang's search
  order (spec/driver.md "Options"). `-MJ` splits a joined value that
  starts with `=` (`-I=inc` as `-I`, `=inc`), as clang.
- Response files (WP-2826): `rsp::expand_with` reads each `@file`
  through a caller's hook and reports the files read; one that exists
  but cannot be read (`cannot not open file '<path>': <reason>`) or
  that names itself (`recursive expansion of: '<path>'`) stops the
  driver with exit 1, as clang, and is `FrontEndError::ResponseFile` in
  the front-end library entry (spec/driver.md "Response files").
- The lookup log (WP-2829) records the `--embed-dir` list and an
  `#embed` found in one (`Found::EmbedDir`); `LookupLog::tried` names
  the directories each lookup searched, and `check` trusts the
  producer's misses for `#embed` as for `#include` (spec/pp.md "Lookup
  log").

- `Ast::exception_spec_computed` (WP-2505, spec/ast.md §4.2): a tooling
  client tells an explicitly defaulted function's written exception
  specification (`S() noexcept(false) = default;`) from one computed
  from its subobjects, which has the same type once resolved; the new
  `FnSpec::exc_spec_computed` bit is set on every redeclaration when sema
  resolves a deferred specification, and PCH snapshots and module images
  (`IMAGE_VERSION` 83) carry it.
- Tooling locations (WP-2541, WP-2542): the row of an explicit
  instantiation in the declaration-extent table records the attributes
  written on it, each one's kind, syntax and extent
  (`DeclExtents::row_attrs`, spec/ast.md §19.2; carried by PCH snapshots
  and module images); the split `>` locations move onto `Ast`
  (`Ast::split_greaters`, carried by module images) and the public
  token-end query has a split-aware form (`kiln_lex::token_end_split`,
  `token_range_split`), so an expression ending at the first `>` of a
  `>>`, `>=`, `>>=` or `>>>` ends where sema says.

- `ValueError::StackExhausted` for an evaluation session's
  `variable_value` (WP-2510, spec/eval-session.md §9): a read whose
  initializer exhausts the stack of the thread it runs on is refused as
  a stack exhaustion, as `RunError::StackExhausted` refuses a run, not
  as `NotAConstant`.
- Native stack sizing for evaluation-session workers (WP-2500,
  spec/eval-session.md §9 "Limits that bound the native depth"): every
  kiln limit that bounds how deep a run's semantic work recurses on the
  native stack (`-ftemplate-depth`, the Oven's call depth, its nested
  on-demand initializations, the parser's nesting), with its default,
  its option and the measured stack per level in debug and release
  builds (a reflection-driven class template chain: about 55 KiB and
  24 KiB per level, so a 4 MiB worker stops at level 46 or 118, long
  before `-ftemplate-depth=1024`), and how a client sizes a worker
  against them; the ignored test `measure_native_stack_per_level`
  re-measures it.

- The found set of a dependent written reference (WP-2472, spec/ast.md
  §18.12): for an unqualified dependent call `f(t)`, a parenthesized or
  qualified one, and a member of the current instantiation (`this->a(t)`,
  `C::a(t)`, `a(t)` with an implicit `this`), the declarations lookup
  found at the template definition, with flags for an open set
  (argument-dependent lookup adds to it), a dependent base and a
  dependent using-declarator. `WrittenRefs::found_at_definition`,
  `entries_finding` (rename in templates no specialization of which is
  instantiated) and `Ast::spec_origin` (the element a per-specialization
  row selected); `-fkiln-dump-written-refs` prints `def=` lines; carried
  by PCH snapshots and module images. Off, nothing changes.
- A per-run source overlay for tooling clients (WP-2390, spec/source.md
  "Overlay", stage 1): `kiln_source::Overlay` holds replacement bytes for
  files that exist, keyed by the identity of the file each path names
  (another spelling, a symbolic link or a hard link is the same file);
  `SourceManager::set_overlay` makes every load of an overlaid file take
  them (`FileOrigin::Overlay`, `original_bytes` the overlay's), `#embed`
  reads through it, and `FrontEndOptions::overlay` gives one to a
  front-end run, which then sees what the same command sees over a tree
  holding those bytes. A module file built from an overlaid file is
  refused (`drv_front_end_overlay_input` for one the command line names,
  `pp_module_file_overlaid` at an import).
- Evaluation sessions for tooling clients (WP-2412, WP-2413;
  spec/eval-session.md §2, §7): `SessionFrontEnd::consulted` lists the
  `#embed` resources and `__has_include` / `__has_embed` hits of the unit
  with their contents, as `FrontEnd::consulted`; an exception leaving a
  run's entry is reported with the call stack at its throw as `in call
  to` notes under `-fconstexpr-backtrace-limit=` (session runs only;
  compile output keeps clang's shape). `FrontEndOptions::response_files`
  (default on) turns off `@file` expansion in `run_front_end` (WP-2411).

- The source overlay creates and removes files (WP-2391, spec/source.md
  "Overlay", stage 2): `Overlay::create`, `remove` and `write`, keyed for
  created files by their deepest existing directory and the path below
  it; one resolver answers loads, header search (`kiln_pp::OverlayFs`:
  every `HeaderFs` query, listings with the created names, the search
  list) and the driver's input check, so a run sees what the same
  command sees over a copy of the tree with the edit applied;
  `Overlay::replace_with` / `create_with` take a loader called at most
  once per overlay, its failures in `FrontEndReport::overlay_failures`;
  `LookupLog::check` takes a `Trust` (replaying a log under another view
  asks every directory again). An overlay that creates any file refuses
  module files (`drv_front_end_overlay_creates`,
  `pp_module_file_overlay_creates`); a run without an overlay is
  unchanged.
- The written-reference table joins the AST and keeps the tokens
  outside a name (WP-2326, spec/ast.md §18.11): the location a
  `DeclRefExpr` or `MemberExpr` stores is its name's entry's `name_lo`
  (the `~` of a destructor, else `range.lo`), with the exceptions listed
  and a join test over the corpus; the leading `::` of a globally
  qualified name (`global_colon`, `qualified_lo`, also from a macro or
  across a comment or line splice) and a destructor's `~` (`tilde`) are
  recorded at parse in a cold side table, carried by PCH snapshots and
  module images, and dumped as `q=::L:C` and `tilde=L:C`.
- `__builtin_offsetof` keeps, for a non-dependent expression, its operand
  type and its resolved designator (per component the member, the base
  class stepped through, or the index position) in a cold row
  (`ExprArena::offsetof_designator`; PCH format 148), so tooling clients
  tell apart `offsetof(A, y)` and `offsetof(B, q)` at one offset. The ODR
  definition hash moves to scheme `kiln-odr-2`: it hashes that
  designator, a local class's tag, `#pragma pack` value and layout
  attributes, a local enumeration's underlying type, a coroutine lambda's
  wrapped body, a tuple-like structured binding's `get` call and a
  local's `cleanup(f)`, each a pair of definitions that differ in meaning
  and hashed alike before; `[[clang::musttail]]` and concatenated string
  literals are documented misses (WP-2360, WP-2361; spec/ast.md,
  spec/abi.md "Definition hash").

- The preprocessing record is carried in PCH snapshots and named by
  module imports (stage 4, WP-2113, WP-2260, WP-2300, WP-2301; spec/pp.md
  "Preprocessing record"): a PCH built with `-fkiln-pp-record` carries its
  header's record, and a recording consumer's record is that of the same
  compile with the header as `-include` (a PCH built without it leaves the
  record `restored`, with a `-v` note); a header unit's exported macros
  keep the unit's keys, so its import is complete; an import built from a
  module image is an `image` entry whose locations answer `Imported`. An
  `#embed` row records the resource read and its `--embed-dir` index, and
  `-fkiln-dump-pp-record=source-order` prints a condition's reads in
  source order. Off, a snapshot has no byte of the record (PCH
  `FORMAT_VERSION` 150).
- Written extents of expressions for tooling clients (WP-2327, WP-2328;
  spec/ast.md §21, spec/lex.md "Token ranges"):
  `kiln_ast::expr_extent::WrittenExtents` gives the first and last token
  of an expression exactly or `None`, and
  `kiln_parse::ExprExtents` maps it to bytes of one file by the rule the
  macro fix-its use (`kiln_lex::token_range`); `-fkiln-dump-expr-extents`
  prints them, and `cargo xtask extents` compares them with clang's source
  ranges, its stage 1 (the conformance corpus) a run of `ci`.
- The written-reference table's stage-4 gaps are closed (WP-2220..WP-2224,
  WP-2170; spec/ast.md §18.8, §18.9): per-specialization entries name the
  using-directive their lookup went through (`SpecRef::udir`), re-find
  dependent types rebuilt still dependent (generic lambdas, member
  templates), cover using-declarations with a dependent qualifier in class
  templates and the names they introduce, and record names in constraint
  satisfaction and requires-expressions keyed by the concept or the
  constrained template (cache hits keep the rows); `spec=` dump lines print
  canonical template arguments, so dumps agree whatever the order and
  spelling of instantiations; and the names in GNU thread-safety attribute
  arguments (`guarded_by(mu)`, `requires_capability(m)`) are looked up for
  the table, as clang parses them, without analysis. PCH FORMAT_VERSION
  145, IMAGE_VERSION 78.
- Declaration extents for module and import declarations, and for the
  declarations inside imported bodies (WP-2091, WP-2092; spec/ast.md
  §19.6, §19.9): every module-declaration and module-import-declaration
  has a row of its own kind (`ModuleDeclExtent`: `export`, the keyword,
  the module or header-unit name, the partition, the attributes and the
  `;`); an importer built from a module image has the rows a parse of the
  unit gives for the locals, lambdas, block-scope classes, structured
  bindings, init-statements and requires-expression parameters of the
  inline functions, inline variable initializers and template patterns
  it imports. The table gives back its spare capacity at the end of the
  parse. Off, nothing changes (PCH `FORMAT_VERSION` 146, `IMAGE_VERSION`
  79).
- Tooling-client API for evaluation sessions (WP-2320..WP-2325):
  `FrontEndOptions::written_refs` records the written-reference table in
  process (the table read after the closure equals the
  `-fkiln-dump-written-refs` dump); `kiln_diag::render_diagnostics` and
  `SessionFrontEnd::render` render `RunReport::diagnostics` in text or
  JSON through the driver's own sink (`kiln_diag::format_sink`), equal to
  the driver's standard error; `SessionFrontEnd` carries the unit's
  `diag_options` and `tu_diagnostics`; `RunError::Uncaught` gains
  `scalars`, the thrown object's first four integral or enumeration
  members (`UNCAUGHT_SCALARS`, spec/eval-session.md §8); `Ast: Send +
  Sync` is asserted at compile time. Under `-fkiln-reproducible-time`,
  `__TIMESTAMP__` is the pinned epoch's spelling in every file, whatever
  its modification time (spec/driver.md "Reproducible time").

- The written-reference table is carried in PCH snapshots and module
  images (stage 5, WP-1934; spec/ast.md §18.10): a TU restored from a
  snapshot made with the table continues its table (the dump equals the
  one with the header included as text), and an importer that records
  merges a module unit's entries from its image (the dump equals the one
  a replay of the unit gives). A prefix or module built without the
  table is listed as unrecorded (`WrittenRefs::unrecorded()`, the dump's
  first lines), never a silent gap. `-fkiln-written-refs` records
  without the dump (for a PCH or module build). Off, a snapshot grows by
  one byte and an image by four, and neither is read (PCH
  `FORMAT_VERSION` 144, `IMAGE_VERSION` 77).
- The preprocessing record's conditionals and inclusions (WP-2111,
  stage 2 of 4): one row per conditional directive, live or in a
  skipped group, with its outcome (taken, not taken, not evaluated,
  dead, closes), its condition and group ranges, its links to the rest
  of its conditional and its guard and unterminated flags; the
  `#pragma once` that took effect; one row per `#include`,
  `#include_next`, `#import`, header-unit `import`, `#embed` and
  `-include` with its outcome (entered, skipped by once or guard, not
  found, depth limit, ...), the file found and its search index; and
  `PpRecord::inclusion_of`, the include context of any location.
  `-fkiln-dump-pp-record` prints them as `cond`, `inc` and `once` lines,
  and every line in a header names its instance (`in i<n>`). No change
  with recording off (spec/pp.md "Preprocessing record").
- Evaluation-session results decode classes with virtual bases (each
  virtual base subobject once, at the most derived object, in
  `RecordValue::virtual_bases`, in initialization order; a pointer into
  one has a `PathStep::VirtualBase` step), and a pointer-to-member
  result gives its conversion path (`MemberPointerValue`: the member,
  clang's derived flag and the class chain), so `int B::*` and
  `int D::*` holding one member differ (WP-2210, WP-2212;
  spec/eval-session.md §4.1).
- The preprocessing record's stage 3 (WP-2112, stage 3 of 4): the
  operands of every paste and `#__VA_OPT__` and the argument of every
  `#x` (`PpRecord::made`); the reads of every evaluated condition
  (names tested, expansions entered, identifiers left as 0, each with
  the definition bound, and a partial flag when an error cut the
  condition off); the value and operand of every `__has_include` and
  feature query; every `push_macro`/`pop_macro` as an event paired with
  its push; and `enclosing`/`cond_at`, the innermost conditional group
  holding a location. `-fkiln-dump-pp-record` prints them as `made`,
  `read`, `query`, `push` and `pop` lines. No change with recording off
  (spec/pp.md "Preprocessing record").
- The written-reference table records what each dependent name of a
  template resolves to in every specialization (stage 4, WP-1933;
  spec/ast.md §18.9), in a separate table keyed by (pattern entry,
  specialization): member and qualified names, `typename`/`template`
  names and their dependent qualifier components, dependent bases'
  members, and unqualified dependent calls with their
  argument-dependent `how` and set, for function, member, variable and
  alias template instantiations, explicit instantiations, default
  arguments and generic lambdas. A substitution failure records
  nothing; a name an instantiation cannot resolve is `(unresolved)`.
  `-fkiln-dump-written-refs` prints the rows sorted after their entry
  (`spec=<specialization>`), and `specs_naming(d)` finds every
  instantiated use of a declaration for a rename.
- The written-reference table records declarative names (stage 3,
  WP-1932, WP-2100, WP-2131; spec/ast.md §18.4): using-declarators,
  using-directives, namespace alias targets, the names qualified
  declarator-ids and class-head-names redeclare (new role `redecl`),
  declaring elaborated-type-specifiers and friends, explicit and partial
  specialization and explicit instantiation targets, type-constraint
  concept names, field and offsetof designators and deduction-guide
  names, each with its lookup provenance; an identifier-accounting test
  (`crates/kiln_parse/tests/written_refs_accounting.rs`, `KILN_REFS_DIR`)
  checks that every identifier the parser sees is an entry, a
  declaration's own name or a documented non-name (spec/ast.md §18.8).
  The gaps it found are filled: `sizeof...(pack)` names, and
  declaration-extent rows for for-range and expansion-statement
  variables, condition and for-range bindings, exception declarations,
  requires-expression parameters and init-captures, with friend
  declarations no longer overwriting the row of what they name.
- Evaluation-session results of any result type (WP-2071,
  spec/eval-session.md §4.1): an entry may return a class, union, array,
  enumeration, floating-point, pointer, pointer-to-member or
  `std::meta::info` value, and `RunReport::result` is a `RunValue` tree
  the client owns (names as `display_string_of` spells them, `decl` only
  for what existed at open, objects without a name in a constants table
  `RunReport::constants` in first-reached order, one index per object),
  read through the freezer `constexpr R v = f();` uses and capped by the
  new `RunBudget::result_bytes` (64 MiB, `RunError::ResultTooLarge`).
  A `constexpr` entry's result is destroyed after the read. New
  `EvalSession::variable_value` / `variable_value_named` decode a
  constant variable's value through the same decoder. `RunValue` is no
  longer `Copy`; a class with a virtual base is refused for now
  (WP-2210).
- `constexpr` entries for evaluation sessions (WP-2072,
  spec/eval-session.md §3-§4): a session runs a parameterless
  `constexpr` function returning `void` or an integral type, not only a
  `consteval` one, by name or by `DeclId` (a function template
  specialization included). Its run is the manifestly
  constant-evaluated initialization of a notional `constexpr` variable
  at the end of the translation unit, so `if consteval` and
  `std::is_constant_evaluated()` are true and no declaration can be
  injected; a failure reports "call to constexpr function 'f' is not a
  constant expression" with the notes clang gives for
  `constexpr int v = f();`. A function escalated to immediate runs as an
  immediate invocation and is reported as one ("call to immediate
  function"). Budgets, isolation, determinism and replay are those of
  `consteval` entries. PCH snapshot format 139 (a new diagnostic id).
- The front end as a library call for tooling clients (WP-2120):
  `kiln_driver::front_end::run_front_end(argv0, command_line, options, f)`
  runs one `-fsyntax-only` job through the same driver stages as `kiln`
  and hands `f` the parsed unit (AST, Oven, source manager, preprocessor,
  the files `__has_include` / `__has_embed` / `#embed` consulted with
  their size and digest); nothing is written but diagnostics and the
  `import std;` module cache is read only. Options: a fixed
  `Environment` (no process variable is read), the PCH probe off.
  `front_end::std_config(std, options)` gives the configuration of
  `-std=<std>` with no other flag; the tables an `Ast` holds have
  (hidden) public paths.
- A working directory for the front end (WP-2121): `-working-directory
  <dir>` (clang's option) and `FrontEndOptions::working_directory` resolve
  every relative path of a compile (inputs, header search, `-include`,
  `#embed`, module files, PCH, `-o` / `-MF`, sanitizer lists) against a
  directory without changing the process's, so library entries in
  different directories can run at the same time; names as written
  (`__FILE__`, diagnostics, dependency files) stay relative.
  The command line's option wins over the library one.
- Location utilities for tooling clients that rewrite source text
  (WP-2150): `SourceManager::editable_range` / `editable_file_range` give
  the file characters a range written through macros stands for when
  they can be edited as one file range (clang's `makeFileCharRange`
  rules; fix-its now call the same function), `kiln_lex::token_end`
  lexes exactly one token to find its end, `SourceManager::expansion_entries`
  lists the macro-expansion entries with their parents, and
  `Preprocessor::add_callbacks` installs several preprocessor observers,
  called in registration order (spec/source.md, spec/lex.md, spec/pp.md).
- Two queries for tooling clients that read the `Ast` after the
  translation unit (WP-2025): `Ast::using_shadows(u)` gives the shadows a
  using-declaration introduced, in introduction order (namespace-, block-
  and class-scope using-declarations, `using enum`, inheriting
  constructors, and a dependent using-declaration's instantiations), and
  `Ast::shadow_using(s)` the reverse; `Ast::language_linkage(d)` gives a
  function's or variable's language linkage ([dcl.link]: C, C++ or none),
  from the one computation mangling and reflection now share (which also
  gives a block-scope `extern` declaration external linkage in
  reflection's `has_external_linkage`). Module images carry the link
  (image format 61); PCH snapshot format 127 (spec/ast.md §4.2, §4.5).
- A preprocessing record for tooling clients (WP-2110, stage 1 of 4):
  with `PpOptions::pp_record` (off by default) the preprocessor keeps
  every macro definition with its history (`#undef`, redefinition,
  `pop_macro`, `-D`/`-U`), each parameter's uses (plain, `#`, `##`), one
  entry per expansion with its parent and argument spans, and
  `PpRecord::origin`, which tells where any macro location came from
  (body token, argument token, pasted, stringized or builtin). Gaps are
  flagged, never silent (`record incomplete: restored` after a PCH).
  `-fkiln-dump-pp-record` prints it (with `-E`, the origin of each
  token), the library entry keeps it with `FrontEndOptions::pp_record`,
  and the test directive `pp-record:` checks it (spec/pp.md
  "Preprocessing record").
- Public tables for tooling clients that read the AST's untyped words
  (WP-2024, spec/ast.md §20): `kiln_ast::roles`, an operand-role row for
  every type, expression, statement and attribute kind and every cold
  side map (which the module image's attribute checks now derive from,
  with the image format unchanged); `kiln_snap::Describe` descriptors
  for the borrowed views (`TypeView`, `ArgView`, `ConstValue`, ...);
  and stable names for the `FuncInfo` layout and SME bits, the
  floating-point option bits, the address spaces and the atomic
  builtin ids.
- Two facts overload resolution and instantiation read now stay in the
  `Ast` after the translation unit, for tooling clients (WP-2020,
  WP-2021): an overloaded member access's qualifier, explicit template
  arguments and naming class (`Ast::member_access_name`, kept whether or
  not a call resolves the access), and a dependent operator expression's
  definition-context lookup set (`Ast::dependent_oper_candidates`, sets
  interned by content), which sema now reads from there at
  instantiation (spec/ast.md §5.10, §8.5). PCH snapshot format 122.
- A closure owner query for tooling clients (WP-2023):
  `Ast::closure_owner(record)` names the innermost declaration whose
  source text holds a lambda-expression (the template parameter, the
  templated declaration of a requires-clause, the alias, the function,
  the parameter, the variable or field), an instantiated closure's being
  the instantiated declaration. Kept only where it differs from the
  closure's context, and carried by PCH snapshots and module images.
- A checked marker on attribute nodes for tooling clients (WP-2022):
  `AttrNode::CHECKED` (flags bit 6) says the checks of the declaration
  or statement the attribute appertains to have run on it, so its
  argument words have their checked meaning (a `cleanup`'s `a` is the
  function's `DeclId`, not the argument's `ExprId`). Query it with
  `AttrNode::is_checked` / `AttrArena::is_checked`. After the
  translation unit every attribute a declaration or an attributed
  statement holds is checked; implicit attributes are built checked,
  and PCH snapshots and module images carry the bit in the existing
  flags byte (no format change).
- Lookup provenance on the written-reference table for tooling clients
  (WP-2130): each entry now says how lookup found the name
  (`WrittenRef::how`: unqualified, qualified, member, argument-dependent
  only, both, builtin, injected-class-name, none), the using-directive an
  unqualified or qualified lookup went through
  (`WrittenRefs::using_directive`, the innermost link of a transitive
  chain), and, for a call subject to argument-dependent lookup, the
  associated namespaces, classes and enumerations it searched
  (`WrittenRefs::adl_set`, interned). The entry stays 28 bytes; the rest
  is a sparse side table. `-fkiln-dump-written-refs` prints the new
  fields; under the same switch, no cost when off (spec/ast.md §18.7).
- A declaration-extent table for tooling clients (WP-2090):
  `-fkiln-decl-extents` records, for every declaration as written, its
  full range from its first token (an attribute, a template head, a
  braceless `extern "C"`) to its `;` or `}`, its own declarator range in
  a declarator group, its name and qualifier, its body (with
  ctor-initializers and handlers, or `= default`/`= delete`/`= 0`) and
  where its decl-specifiers end (`Ast::decl_extent`);
  `-fkiln-dump-decl-extents` prints them. Off by default; carried in PCH
  snapshots (format 129) and module images (version 62)
  (spec/ast.md §19).
- A written-reference table for tooling clients (WP-1930, stage 1):
  `-fkiln-dump-written-refs` records, for each expression name, member
  name and nested-name-specifier component written in the source, the
  declaration it denotes (the overload resolution winner for an
  overloaded name, none for a dependent one), what lookup found, the
  enclosing declaration and the qualifier to its left, and prints one
  line per name. Stage 2 (WP-1931) adds type names in every
  type-specifier context (casts, `new`, `sizeof`, handlers, template
  arguments, typename-specifiers, elaborated references, `using enum`,
  pseudo-destructors), template names (template-ids, CTAD, template
  template arguments, `.template` members), base-specifiers and
  mem-initializer-ids, with the using-shadow as `found` when a
  using-declaration brought the name in. Off by default, with no cost
  beyond one branch per name; not carried in PCH snapshots or module
  images yet (spec/ast.md §18).
- Host calls for tooling clients (WP-1990, spec/host-calls.md): a
  program embedding kiln can register a Rust handler (`HostCalls`, with
  `HostOut` and `HostError`, through `parse_preprocessed_with_host`)
  that constant evaluation calls through
  `__builtin_kiln_host_call(op, in, n_in, bin, n_bin, out, cap_out,
  bout, cap_bout)`. The builtin exists only with a handler registered.
  Its ranges are checked before the handler runs, it is never memoized,
  a handler error ends the evaluation with its message, and a call in a
  speculative evaluation or at run time is an error. No precompiled
  header or module file is written with a handler. PCH snapshot format
  120.
- Retained evaluation sessions for tooling clients (WP-1995,
  spec/eval-session.md): after a translation unit, `EvalSession` (opened
  from a parsed `Sema`, or from a driver command line with
  `kiln_driver::session::with_eval_session`) runs a named parameterless
  `consteval` entry any number of times. Each run starts from the
  finished translation unit's state and nothing it does reaches the
  next; it has its own host-call handler, step, memory and depth budget
  (a program profile by default) and a cancellation token checked from
  any thread, and returns its value, cost counters and diagnostics
  (with call-stack notes, not printed). Steps and diagnostics do not
  depend on what earlier runs memoized or instantiated, every failure
  leaves the session usable, and the memory it keeps stays flat over
  runs. A translation unit with errors is refused. PCH snapshot format
  128 (a new driver diagnostic id).
- Header units' external definitions (WP-1800): while a header unit is
  built (by `-fmodule-header` or at an import), a definition of a
  non-inline function or variable with external linkage is now clang's
  "non-inline external definitions are not permitted in C++ header units"
  error ([module.import]/6), with clang's exemptions (no initializer,
  `extern`, inline, constexpr, templated, instantiated; `weak` and
  `selectany` from clang 22). PCH snapshot format 108.
- Header units in the conformance harness (WP-1802): two-step tests and
  `--bmi-kind` / `--bmi-image` runs now give kiln header-unit module
  files built with `-fmodule-header` (`header-unit:` tests are selected
  by `--bmi-kind`), `two-step` accepts `header-unit:` lines, and the new
  `as-header-unit` directive builds the test file itself as a header unit.

- The Arm FP8 types and intrinsics (WP-1791), as clang 22 has them:
  `__mfp8` (`mfloat8_t`), `__SVMfloat8_t` (`svmfloat8_t`) and its x2/x3/x4
  tuples, NEON vectors of `__mfp8`, and all 325 FP8 SVE and SME builtins
  (247 + 78) with `fpm_t` operands, lowered as clang 22 lowers them. The
  types follow clang 22's rules (sizeless SVE vector, opaque byte with no
  arithmetic or conversions, its mangling, calling convention, RTTI and
  debug info); at `-fclang-compat=19` they do not exist, as in clang 19.
  Also fixed on the way: SVE vector `/`, `%` and `>>` on signed element
  types are now `sdiv`, `srem` and `ashr`, as clang emits them (kiln
  emitted the unsigned operations).
- clang 22's `<arm_sve.h>`, `<arm_sme.h>` and `<arm_vector_types.h>`
  (WP-1842): at the default `-fclang-compat=22` the driver searches
  `<resource>/include-clang22` first, so clang 22-only SVE/SME intrinsics
  (the FP8 ones, `__arm_in_streaming_mode` as a builtin) and the
  `mfloat8_t` / `fpm_t` helpers are declared; `-fclang-compat=19` keeps
  clang 19's headers. The install tree carries the new directory.

- Template heads in module interface exposures (WP-1855): a template
  that is not TU-local whose template-head names a TU-local entity (a
  type-constraint's concept, also `Hid auto` and a placeholder's in a
  variable's type, a requires-clause naming a concept, function, type or
  variable, a template parameter's type or default argument, a lambda's
  head) is now a "declaration of 'f' exposes TU-local entity" error
  ([basic.link]/14), as GCC 16.1 rejects; also for partial
  specializations and deduction guides. It was accepted.
- Deduced types in module interface exposures (WP-1856): a variable whose
  placeholder type, or a non-inline function whose return type, is
  deduced to a TU-local type, or to a local class or closure type of a
  TU-local specialization, is now an exposure error ([basic.link]/15.1,
  15.2, 16.5), as GCC 16.1 rejects. It was accepted.
- Imported templates re-check nested function-type parameters (WP-1859):
  the module image now carries the written parameters of function types
  inside declarators, so substituting an imported template rejects an
  address space or Swift parameter ABI the arguments make invalid, as
  after a replay. The image version is now 47.
- Concept definitions in module interface exposures (WP-1845): a
  concept that is not TU-local whose constraint-expression names a
  TU-local entity (a function, also in `sizeof` or a requires-expression,
  a type, a TU-local concept, a use in a lambda there) is now a
  "declaration of 'C' exposes TU-local entity" error, as GCC 16.1 rejects
  it ([basic.link]/14); a concept-name denoting a TU-local concept now
  names it in an inline function too. A constant read and an enumerator
  stay valid (GCC 16.1 rejects those).
- Local classes of function template specializations in module interface
  exposures (WP-1846): a specialization of a non-inline function template
  whose deduced return type names a local class or closure type naming a
  TU-local entity (in a member, a base, a constexpr member function's
  body, a returned lambda; also through argument-dependent lookup in the
  instantiation) is TU-local ([basic.link]/15.5), so an inline function
  using it is now an exposure error naming the specialization; it was
  accepted. GCC 16.1 rejects some of these at the instantiated member.
- Folded full-expressions in module interface exposures (WP-1847): a use
  of a TU-local entity is no longer dropped when its full-expression
  folds (`(void)helper;`, `0 ? helper() : 1`, `&K != nullptr` in an
  inline function or a default member initializer): [basic.link]/14
  names it, so each is now an exposure error. GCC 16.1 folds these away
  and accepts them (a documented deviation).
- Overload sets in module interface exposures (WP-1819): an
  id-expression names every function of its overload set
  ([basic.link]/14.5), so a set holding a TU-local function that overload
  resolution does not select (found by lookup or argument-dependent
  lookup, a function template, a template-id, `operator+(a, b)`) is now a
  "declaration of 'f' exposes TU-local entity" error in an inline
  function, a declaration's type or default argument and a default member
  initializer; an operator expression's candidates are not. GCC 16.1 and
  clang 22 accept these (a documented deviation).
- Local classes of non-inline functions in module interfaces (WP-1820):
  one rule. Such a class is part of the ignored body whatever its
  members' specifiers (a constexpr member function naming a TU-local
  entity is no longer an error), except a class the function's deduced
  return type names, whose declarations are all checked, as GCC 16.1.
  An importer calling a non-inline member function of such a class
  through the deduced type now links (it emits its own internal
  definition, as clang).
- Unevaluated operands, discarded statements and declarators in module
  interface exposures (WP-1821): naming a TU-local entity in `sizeof`,
  `decltype`, `noexcept`, a requires-expression or an `if constexpr`
  branch not taken in an inline function, or in a declarator's
  `decltype(helper()) f();`, is now an error, as [basic.link]/14 names
  them (clang 22 warns, GCC 16.1 accepts). An enumerator or a
  specialization that is not TU-local used there, and a direct use of an
  inline template specialization whose body names only such entities,
  get clang 22's `-WTU-local-entity-exposure` warning.
- The last TU-local exposures kiln accepted silently in a module
  interface (WP-1814, GAP-174): a local class's base, data member or
  member function signature naming a TU-local entity in an inline
  function, and a use of an inline template's instantiation whose body
  names one (an argument-dependent call in the instantiation too,
  [basic.link]/16.5) are now "declaration of 'f' exposes TU-local entity"
  errors, as GCC 16.1 rejects them. An enumerator of a TU-local
  enumeration, a non-inline local-class member's body and a non-inline
  function template's specialization are not exposures by the text and
  get clang 22's `-WTU-local-entity-exposure` warning.
- clang address spaces (WP-1803): `address_space(N)` and the `opencl_*`
  attributes (`__attribute__` and `[[clang::]]`) are a type qualifier, as
  in clang: part of the type for overloading, templates and deduction,
  converted implicitly only into a space that holds the source (a
  C-style cast converts any), mangled `U3AS<N>` / `U8CLglobal`, lowered
  to `ptr addrspace(N)`, `addrspace(N)` globals and `addrspacecast`, and
  transparent to constant evaluation. They were "not supported by kiln
  yet".
- A value-dependent `address_space(N)` in a template (WP-1811, WP-1812,
  WP-1813): clang's `DependentAddressSpaceType`, with its checks at
  instantiation, deduction of N, the mangling `U2ASI <expression> E` and
  modules and PCH carrying it; a space after a grouping `(` of a
  declarator qualifies the type at the parentheses (a function type
  there is now the clang error); an alias's decl-specifier space no
  longer qualifies the whole type; tests for x86's `__seg_gs` /
  `__seg_fs`.
- clang's C++ spelling of the `_BitInt` literal suffix, `__wb` / `__uwb`
  (WP-1797): `1__wb` is a `_BitInt(2)`, in expressions and in `#if`, with
  clang's pedantic `-Wbit-int-extension` warning.
- `#include <arm_sme.h>` compiles (WP-1794): `__builtin_arm_get_sme_state`
  is declared and lowered as clang does, a call of the SME ABI routine
  `__arm_sme_state`, so `__arm_has_sme()` and `__arm_in_streaming_mode()`
  work on any AArch64 host.
- Every known-incomplete language corner is listed in
  docs/status/static-gaps.md and a lint keeps the list exact (WP-1719).
- Function multiversioning on x86-64, as clang 22 does it (WP-1745):
  `target("default")` beside other `target` versions, `target_clones`
  and `cpu_dispatch` / `cpu_specific` compile to per-version functions
  and an `ifunc` whose resolver picks one from the running CPU, with
  clang's redeclaration checks and diagnostics. On AArch64 a non-default
  `target_version` member or friend is now a specific error.
- The `swiftcall` and `swiftasynccall` calling conventions (WP-1745):
  `swiftcc` / `swifttailcc` with clang's Swift argument lowering on
  x86-64 and AArch64 (classes split into at most four register values,
  vectors into legal vectors), `musttail` for a `swiftasynccall`
  function's returned `swiftasynccall` call, and the "variadic function
  cannot use X calling convention" error (also for `regcall` and
  `vectorcall`).
- The Swift parameter attributes `swift_context`,
  `swift_async_context`, `swift_error_result` and
  `swift_indirect_result` (WP-1745), as clang: part of the function
  type (and its mangling), clang's position, type and calling
  convention checks, `swiftself` / `swiftasync` / `swifterror` /
  `noalias` (+`sret`) in IR, and the `swifterror` temporaries on both
  sides of a call. A calling convention among a type-id's
  decl-specifiers (`using F = __attribute__((swiftcall)) void (*)()`)
  is no longer dropped.
- x86 `interrupt` handlers (WP-1745): `x86_intrcc` definitions with
  clang's signature checks, the error for a direct call and
  `-Wexcessive-regsave`.
- The x86-64 GNU `model("small" | "large")` variable attribute
  (WP-1745, clang 22) and clang's `weak_import` (WP-1745: `extern_weak`
  declarations, warnings on definitions).
- Pack expansions in the contexts that reported "not yet implemented"
  (WP-1733): a mem-initializer pack expansion of a member class
  template's own pack, a using-declarator pack expansion at block scope
  and of a conversion function, a
  base-specifier pack naming a generic lambda's pack in a local class, a
  pack expansion nested in a partly substituted pattern
  (`T... x, decltype(x)... y`), deduction against partly substituted pack
  expansions, and a type-constraint of a concept whose last parameter is a
  pack (`C<T> auto`).
- A pack named outside an expansion in a template's declarations is
  diagnosed when the template is defined, as clang does: a base type, an
  enumerator value, a using-declaration, a bit-field width, a fixed
  underlying type, an explicit- or noexcept-specifier, a mem-initializer
  and an attribute argument (WP-1733).
- Class templates instantiate members that used to stop with "not yet
  implemented" (WP-1734): member deduction guides ([temp.deduct.guide]),
  `using enum` members ([enum.udecl]), and member and friend templates
  whose own non-type or template template parameters appear in their
  signatures or noexcept specifiers ([temp.mem], [temp.friend]).
- Initialization and conversion corners that reported "not supported
  yet" now follow the standard (WP-1735): `void{}` (CWG2351), braced
  placement arguments of a new-expression (`new ({1, 2}) T`), an empty
  braced list calling a constructor template as the default constructor,
  a conditional operator over two xvalues of differently cv-qualified
  types, and a defaulted assignment operator whose subobject assignment
  needs overload resolution.
- Dependent names that reported "not yet implemented" (WP-1737): member
  friends named by an operator (`friend void *A<T>::operator new(...)`),
  qualifiers that stay dependent inside generic lambdas and their local
  classes, deduction guides of alias templates and inherited
  constructors whose parameter types name members of the class template,
  qualified destructor names looked up at instantiation
  (`p->NS::S::~Q()`, `p.T::~Q()`), and `D::template f<A>` through a
  dependent using-declarator ([temp.dep.type], [over.match.class.deduct],
  [basic.lookup.qual.general]/4).
- The GNU `x ?: y` operator on class types (WP-1738): `x` is evaluated
  once (a class prvalue materialized), converted to `bool` by its
  conversion function, and the result is the conditional of [expr.cond]
  with `x` as its second operand, in code generation and in constant
  evaluation.

- clang 21-22 builtins (WP-1740): `__builtin_structured_binding_size`,
  `__builtin_{lt,le,gt,ge}_synthesizes_from_spaceship`,
  `__builtin_invoke` and `__builtin_common_type`; `__has_builtin`
  answers 1 for them at clang compatibility 22, so libc++ 22 takes its
  builtin paths.
- A function template declared through a typedef, alias or `decltype`
  of a function type (`template<class T> F f;`, [dcl.fct]/13) can be
  specialized and called (WP-1740).
- Code generation paths that reported "not supported yet" (WP-1739):
  the builtins the frontend accepted but could not lower (the AMX
  `*_internal` and Key Locker builtins, MMX `maskmovq`, AArch32
  `__a32_vcvt_bf16_f32`, `__atomic_always_lock_free` with a size known
  only at run time); compound assignment, `++` and `--` of `_Atomic long
  double` on x86-64; C23 `= {}` of a variable length array; constants of
  classes with a `[[no_unique_address]]` member that overlaps its
  neighbours (laid out as clang does); `typeid`, throw and handlers of
  `_BitInt` and `_Atomic` types; the caller-side postcondition check of
  a function returning an `_Atomic` class type; an under-aligned `byval`
  argument (copied to an aligned temporary).
- More code generation paths that reported "not supported yet"
  (WP-1739): the GNU `x ?: y` operator on `_Complex` operands, `_Atomic
  _Complex` objects (loaded and stored whole and atomically, also through
  the `__c11_atomic_*` builtins), a `co_await` or `co_yield` whose result
  is `_Complex`, a `_Complex` conditional with a throw-expression arm (as
  GCC accepts it), and a C structure assignment used as an arm of `?:`.
  The remaining exhaustive arms of the code generation visitors name the
  invariant that keeps them unreachable.
- AAPCS64 pure scalable types (classes and arrays of
  `arm_sve_vector_bits` vectors and predicates) and SVE tuple types
  (`svint8x2_t`) can be passed and returned by value at
  `-fclang-compat=20` and later, in SVE registers as clang 20+ does (by
  reference once the registers run out or for a variadic argument);
  kiln reported "passing or returning 'T' by value is not supported yet"
  (WP-1739).
- Every SVE, SVE2 and SME ACLE intrinsic (`<arm_sve.h>`, `<arm_sme.h>`,
  `<arm_neon_sve_bridge.h>`) is lowered as clang lowers it: clang 22's
  8987 builtins from `-fclang-compat=20`, clang 19's 8628 below, IR equal
  to clang's, read off clang's own output by
  `scripts/gen-sve-builtins.py` into a generated table; all but 720 of them
  reported "code generation for SVE builtin ... is not supported yet".
  An alias of a name that is not one of these builtins is "can only be
  applied to an ARM builtin", as in clang; the FP8 intrinsics wait for
  the FP8 types (WP-1739).
- `-verify`, the record-layout, vtable-layout and CFG dumps work with
  every action (WP-1745): a codegen job checks its diagnostics and
  writes its output only without errors, and prints the dumps before its
  IR; `-E` verifies the preprocessor's diagnostics. `-fdump-ast` is an
  action, as clang's `-ast-dump`, and `-###` prints the step of `-E`,
  `-M` and `-fsyntax-only` jobs.
- GNU variable length array types outside a function (WP-1745):
  `sizeof(int[n])` at namespace or class scope is evaluated at run time,
  and a function template's parameter may be variably modified. In C++
  no variable length array is formed in a SFINAE context ("variable
  length array cannot be formed in a SFINAE context"): a non-constant
  bound in a requirement or a deduced signature is a substitution failure.
- `#pragma clang section bss|data|rodata|relro|text="name"` (WP-1744):
  variable definitions with static or thread storage duration get the
  current data sections as LLVM global attributes, function definitions
  the text section; section type conflicts with a pragma are diagnosed.
- `#pragma options align=k` and `#pragma align=k` (`native`, `natural`,
  `packed`, `power`, `reset`) share `#pragma pack`'s stack (WP-1744).
  `#pragma pack(show)` prints the value, and the `#pragma pack` forms
  clang ignores (an invalid alignment, `pop` on an empty stack, an
  unknown action) get clang's warnings instead of an error. A push
  never popped is reported at the end of the file (`-Wpragma-pack`).
- Before C++20, `export template <...>` is accepted with clang's
  "exported templates are unsupported" warning ([diff.cpp03.temp]), and
  any other `export` is clang's "expected template" error, instead of the
  "modules is not supported yet" error (WP-1744).
- Header units as module files (WP-1744): `-fmodule-header`,
  `-fmodule-header=user|system`, `-x c++-user-header`,
  `-x c++-system-header` and `-x c++-header-unit-header` write a header
  unit's module file, and `-fmodule-file=h.pcm` imports it at
  `import "h.h";` / `import <h.h>;`, as clang does. `kiln-scan-deps`
  scans header-unit imports (it used to reject them), and `-E` / `-M`
  perform them for their macros and print them as clang 22 does.
- Module directives follow clang outside the usual places (WP-1744):
  before C++20 `module` and `import` lines are ordinary declarations, a
  module declaration or import after a `#pragma` that the parser handles
  is accepted, `-E`/`-M` of a module file is clang's "previously
  preprocessed input" warning, and `-fdump-ast` of a module file
  dumps its unit.
- The floating-point environment pragmas (WP-1744): `#pragma STDC
  FENV_ACCESS ON`, `#pragma clang fp exceptions(maytrap|strict)`,
  `#pragma float_control(except, on)` and `#pragma STDC FENV_ROUND
  FE_TONEAREST|FE_DYNAMIC` make the function `strictfp` and its FP
  operations `llvm.experimental.constrained.*` calls with the scope's
  rounding and exception metadata, as clang does; constant expressions
  are still evaluated in the default environment. clang's "is illegal
  when precise is disabled" family of errors is reported.
- Directed rounding modes and evaluation methods (WP-1744): `#pragma
  STDC FENV_ROUND FE_UPWARD|FE_DOWNWARD|FE_TOWARDZERO|FE_TONEARESTFROMZERO`
  emits clang 22's constrained intrinsics with the mode, and constant
  evaluation rounds every operation, conversion and literal in the mode
  written at it, in every float format (functions and templates keep
  their definition's mode). `#pragma clang fp eval_method(double|extended)`
  promotes lower-ranked operands as clang does, in code and in constant
  evaluation, with clang's `__FLT_EVAL_METHOD__` and fast-math errors.
- The floating-point environment flags (WP-1798): `-frounding-math`,
  `-ftrapping-math`, `-ffp-exception-behavior=maytrap|strict`,
  `-ffp-model=strict` and `-ffp-eval-method=double|extended` are no
  longer errors. They set the unit's rounding, exception and evaluation
  state, emitting clang 22's IR (`strictfp` functions and constrained
  intrinsics), its `__FLT_EVAL_METHOD__` and its `option 'ffp-eval-method'
  cannot be used with ...` errors.
- A function with many nested blocks or a long chain of `const` locals
  no longer takes minutes to compile when its floating-point environment
  is dynamic (`-frounding-math`, or `FENV_ACCESS ON` in a block): the
  check that keeps such code from being folded is now linear (WP-1798).
- Constant evaluation of the expressions that reported "not supported
  yet" (WP-1741): a `case` label nested in a statement of its switch
  body (Duff's device), the taken branch of an `if constexpr` whose
  discarded branch names an uncaptured entity, a discarded built-in
  `<=>`, an array new-expression initialized by a string literal,
  `std::initializer_list` with two pointer members, and in C an
  assignment's value used as a structure's initializer. A `(T&)x` cast
  that performs a reinterpret_cast is reported as clang does, and an
  `std::initializer_list` of another layout is an error ("layout not
  recognized"; the PCH format is now 78).
- Constant evaluation of the builtins on a `_BitInt` wider than 128 bits
  (WP-1741, WP-1742): the checked arithmetic builtins
  (`__builtin_add_overflow` and the rest, wrapping the result as at run
  time), `__builtin_popcountg`/`clzg`/`ctzg`/`ffsg`/`parityg`/`clrsbg`, the
  element-wise builtins, `__builtin_align_up`/`_down`/`__builtin_is_aligned`
  with a wide value or alignment, `__builtin_constant_p`, and a wide
  `new T[n]` size.
- Before C++26, constant evaluation of `delete` of a `void *` destroys the
  allocation's dynamic type, as clang does (WP-1741).
- Constant evaluation of vectors of `_BitInt` lanes wider than 128 bits
  (`_BitInt(256) __attribute__((ext_vector_type(2)))`; WP-1742): the
  operators, lane subscripts and writes, element access,
  `__builtin_convertvector`, shuffles, splats, reductions and element-wise
  builtins; a narrow vector shifted by a wide count. The PCH format is
  now 84.
- Constant evaluation of a `_BitInt` wider than 128 bits as a subscript,
  a pointer offset (`p + s`, `p += s`), the shift count of a narrow left
  operand (`1 << s`, `x <<= s`) and the operand of an integral to pointer
  conversion, and of `.hi`/`.odd` of an odd-sized ext vector prvalue,
  whose lane past the end holds no value (WP-1742).
- Reflection corners that reported "not implemented" or "not supported
  yet" (WP-1743): `constant_of` of a `_BitInt` member or element wider
  than 128 bits, `reflect_constant` of such a value, splices of their
  value reflections, and splices of an object reflection of the real or
  imaginary part of a complex object (`reflect_object(__real__ z)`; also
  a reference template argument designating one, which used to stop with
  an internal error). Every value and object reflection now splices; the
  `std::meta` traits and the query family have no unimplemented row.
- `std::meta::constant_of` of an explicit-object member function
  (`void f(this S&)`, also a conversion function, an operator and a
  member function template specialization) is the function itself, and
  `extract` of an explicit-object conversion function gives its pointer
  (WP-1782).
- The static-gap lint also reads the spec: a `spec/*.md` paragraph led by
  "Not implemented" or "Unsupported" must be listed in
  docs/status/static-gaps.md, for gaps with no message of their own in
  the code (WP-1782).
- `-fconstexpr-profile-split` (WP-1864): a sampled split of the
  constant evaluator's time by phase (instruction dispatch, checks, the
  memory model, the memo table, sema-bridge callbacks, call frames,
  compiling to bytecode), one more `constexpr: split` line after the
  `-fconstexpr-stats` summary. It is measured by a kiln built with the
  `kiln_oven/split` feature; any other build reports it unavailable and
  pays nothing for it (spec/driver.md "Constexpr profile", spec/oven.md
  "Cost split").
- Promoted complex arithmetic (WP-1795, GAP-172):
  `-fcomplex-arithmetic=promoted`, and `-ffp-model=fast`, which selects
  it, no longer stop with "not supported by kiln". A complex division is
  done in the next wider floating type with the algebraic formula
  (Smith's algorithm, and clang 22's end-of-file
  `-Whigher-precision-for-complex-division` warning, when there is no
  wider type), as clang 22 does on both targets. The complex-range flags'
  interactions with `-ffp-model=`, `-f[no-]fast-math` and `-Ofast` now
  follow clang 22, with its `-Woverriding-complex-range` warnings, and
  clang 19 at `-fclang-compat=19`, with its `-Woverriding-option`
  warnings.
- Sanitizer coverage (WP-1863): `-fsanitize-coverage=` (every clang
  feature: `trace-pc-guard`, `inline-8bit-counters`, `trace-cmp`,
  `pc-table`, `stack-depth`, `control-flow`, ...),
  `-fno-sanitize-coverage=`, `-fsanitize-coverage-allowlist=`,
  `-fsanitize-coverage-ignorelist=` and clang 22's
  `-fsanitize-coverage-stack-depth-callback-min=` no longer stop with
  "not supported by kiln". They combine with `-fsanitize=fuzzer` as in clang, with its
  deprecated spellings, warnings and errors, and the instrumentation
  matches clang 22's (clang 19's at `-fclang-compat=19`).
  `no_sanitize("coverage")` and `__has_feature(coverage_sanitizer)` work.
  The fuzzer set now also traces indirect calls, as clang's does, and
  `-fsanitize=fuzzer`'s `"no-builtin-<name>"` attributes are clang's.
  `-fno-builtin-<name>` now drops a name clang does not know as a
  builtin (`-fno-builtin-memmem` gives no attribute), as clang does.
- CI misbehaviour checks (WP-1901): a new `guard` job on the aarch64
  lane runs a corpus slice (run tests, links, modules) under strace
  (`cargo xtask guard trace`) and fails when any process opens a socket
  or writes outside the target directory. On a pull request it first
  annotates the changes that run code at build time or change CI (new
  or changed dependencies in `Cargo.toml`/`Cargo.lock`, a new `build.rs`
  or proc-macro crate, `.github/`, `.cargo/`) with `::warning::` lines
  and a job summary (`cargo xtask guard risky`; it does not fail). Every
  workflow now has a read-only default token (`permissions: contents:
  read`).
- Tier-0 CI for outside pull requests (WP-1902): `.github/workflows/tier0.yml`
  runs `cargo xtask ci --step lints` and the workspace's library unit
  tests on x86_64, for pull requests from forks only, with a read-only
  token, no secrets and a timeout on every job (docs/VALIDATION.md
  "Tier-0 (outside pull requests)", spec/harness.md "CI").
- `-mgeneral-regs-only` on AArch64 and x86-64 (WP-1804), as clang 22
  and 19: AArch64 disables `fp` and what depends on it (`neon`, `sve`,
  `crypto`, ...) after the `-march=` / `-mcpu=` extensions, and a
  function or call that passes or returns a floating-point, vector or
  HFA value is the error "requires 'T' type support, but ABI 'aapcs'
  does not support it"; x86-64 adds `-x87,-mmx,-sse` where the flag
  stands among the `-m` feature flags, so the SSE and MMX macros go and
  each use of a `long double` declaration is "requires  'long double'
  type support". The predefined macros and `"target-features"` follow.
  The flag was an unknown argument.
- Embedders can import a named module (or partition) whose interface
  source is a buffer already in the source manager (WP-2824,
  spec/modules.md §2 item 0): `ModuleOptions::module_buffers` names
  `(module, FileId)` pairs, asked before every other lookup step. The
  unit is built as from a source named by `-fmodule-file=<name>=<path>`
  (the same `ModuleTable`, owners and diagnostics, with the buffer's
  name as the file name), and nothing of the host's file system is
  asked for it. A buffer is always a source, never read as a module
  file whatever its name or first bytes; recording a module file of a
  unit that imports one is the error `module 'M' is built from the
  in-memory buffer 'B', which a module file cannot record as its
  import`. The driver never sets the field. (An in-memory header's
  header-unit key is computed with no file-system call since WP-2621.)

### Changed (performance) (WP-3802)

- Bounded the lexer's phase-2 clean-run scan (`next_special` in
  `crates/kiln_lex/src/lexer.rs`, requested by a tooling client,
  `spec/lex.md` "Performance obligations"): `Lexer::next` now scans from
  `max(start, clean_until)` up to `end` plus an adaptive chunk starting at
  `0` and growing `64 -> 256 -> 1024 -> 4096` bytes, clamped to the lexer's
  range end. A per-token `Lexer::new_in_range` query (such as coverage
  mapping's `tok_end`/`scan`/`eq_default` or external range-lexer callers)
  now scans O(token length) bytes instead of scanning to the next `\`/`?` or
  EOF (80k-line splice-free repro: 2009 ms → 1.9 ms release, 15.97× → 4.00×
  scan-byte ratio for 4× N), while full-file lexing keeps zero rescanning
  and byte-identical tokens and diagnostics on `<bits/stdc++.h>`.
- Matched clang's `Lexer::getEscapedNewLineSize` for `\<LF><CR>` line
  splices (`\n\r` after `\` or trigraph `??/` with optional horizontal
  whitespace, under both `-fclang-compat=22` and `-fclang-compat=19`):
  `n>\<LF><CR>>1` lexes `>>`, `a\<LF><CR>b` and `1\<LF><CR>0` stay single
  tokens, string literals and `//` comments continue across `\<LF><CR>`, and
  block comment `*/`, `#error`/`#warning` text, and leading `__LINE__`
  splices agree with `clang++-19 -E` and `clang++-22 -E`. PCH
  `FORMAT_VERSION` (208) and BMI `IMAGE_VERSION` (116) unchanged.

### Changed

- Member operator rows (`how=member`) in both the main written-reference table
  and the per-specialization table now carry the non-member argument-dependent
  lookup associated set (`adl_ns`, `adl_cls`, `adl_enum`, computed on the
  unconverted operands in clang's order rule) for every operator other than
  member-only `=`, `[]`, `()` (including surrogate calls) and `->`
  (`[over.match.oper]/3.2`, `[expr.await]/3.3`, `spec/ast.md` §18.13.7,
  WP-3791, requested by a tooling client) — covering binary arithmetic,
  bitwise, logical, comma, relational/equality/three-way (including rewritten
  and reversed comparisons and the secondary comparison of `<=>` with zero),
  unary prefix/postfix, compound assignment, `->*`, folds, and `co_await`,
  while `=`, `[]`, `()`, and `->` continue to carry no associated set (`None`).
  `spec/ast.md` §18.13.1 now exhaustively lists the no-entry operator forms
  (including `int = class`, `int = enum`, `p[e]`/`e[p]` with an enumeration
  index, constraint-spine `&&`/`||`, and `co_await` with no `operator
  co_await`) with their reasons. No PCH (`FORMAT_VERSION` 205) or BMI
  (`IMAGE_VERSION` 113) format version change.
- `Ast::decl_qualifier(d)` now returns only the written nested-name-specifier
  on `d`'s own declaration (declarator-id, tag head, `using` / `using enum`,
  or qualified `friend`); explicit instantiations moved to
  `Ast::explicit_inst_qualifiers(d)` (spec/ast.md §4.2, WP-3721), so an
  instantiated specialization or member whose declaration came from the
  template pattern returns `None` from `decl_qualifier`, and an explicit
  specialization keeps its own `decl_qualifier` independently of any later
  explicit instantiations targeting it.
- `kiln_driver::front_end::std_config` now returns
  `Result<FrontEndReport<JobConfig>, FrontEndError>` instead of
  `FrontEndReport<JobConfig>`, returning `Err(FrontEndError::WorkingDirectory { .. })`
  when `FrontEndOptions::working_directory` cannot be resolved or is not an
  existing directory rather than silently falling back to the process's
  current directory (matching `run_front_end`; spec/driver.md
  "Front-end library entry", WP-3699).
- `kiln_parse::Entity` (evaluation session results) has a new public
  field `key: Arc<str>` (WP-3481): a client that builds an `Entity` by a
  struct literal (a test's expected tree) adds it; reading code is
  unaffected.
- `PatternMemInits::colon` is an `Option<Loc>` and every constructor
  definition in a template has a record, the empty list included
  (WP-3200, spec/ast.md §8.6): `S() {}` is a record with `colon: None`
  and no mem-initializers, so a tooling client tells it from a
  constructor that is no pattern on the `Ast` alone.
  `Sema::act_on_mem_initializers` takes the `:` as `Option<Loc>`.
  Instantiation is unchanged. PCH snapshot format 171, module image
  version 94.

- String identity (WP-3000, spec/ast.md §5.8.1): a source-location
  string is one object per (content, role, declaration the use is
  evaluated in), and reflection's and contract sites' strings are
  objects of their own, so each object has one maker. Objects with
  equal contents keep one address at run time (one `.str` per content,
  as clang) and to the Oven's pointer comparison and subtraction
  (`f(1) == f(1L)` for two overloads' `__builtin_FUNCTION()` stays a
  constant `true`, as in clang 19, 22 and GCC 16.1).

- `kiln_ast::dump::AstNames::for_keys` / `type_key` print a type as a
  key: unlike the diagnostic text, two different types never print alike
  (a typed null pointer argument keeps its type, a local class its
  enclosing function and a block ordinal, an unnamed class or closure its
  location; spec/types.md §12.1). `oper_lookup::SetSpan` is public, with
  `OperLookups::span`. The unused `DeclMisc` module-ownership bits are
  removed (the owner is `ModuleTable::owner`) (WP-2477, WP-2545).

- Breaking, for tooling clients (WP-2480, WP-2502, WP-2500, WP-2503;
  spec/eval-session.md §8, §9): what a failed evaluation-session run
  hands over. `RunError` moved from `kiln_oven` to `kiln_sema::session`
  (still re-exported by `kiln_parse`; the Oven's own outcome is now
  `kiln_oven::RunFault`). `RunError::Uncaught`'s `type_name: String`
  is replaced by `ty: Entity`, the exception type spelled fully
  qualified (`ns::v0::error`, as `display_string_of` spells it) with
  its class's first declaration when it existed at open, and it gains
  `value: Result<Box<ValueTree>, String>`, the thrown object's value as a
  result would be read (or why it has none). A host call refused by
  kiln's check of its arguments is the new `RunError::HostArgument {
  message }` (the handler is not called); `RunError::Host` is now only
  the handler's own error. A run that exhausts the calling thread's
  stack is the new `RunError::StackExhausted` (was `Failed`), also when
  it reaches work an earlier exhaustion stopped. New
  `RunError::is_host()`: an unknown kind is kiln's failure of the run,
  never the host's.
- More expressions have a written extent for tooling clients (WP-2350..
  WP-2353, spec/ast.md §21): a dependent template-id keeps its `>` and an
  operator-function name its end (`this->f<T>`, `T::template v<int>`,
  `operator==(a, b)`, `x.operator()<1>`); a qualified name through an
  implicit `this` (`B::f`) and a qualified concept-id (`ns::C<T>`) keep
  their qualifier's begin; a pseudo-destructor keeps the end of its type
  (`p->~T`), a designated initializer its designator (`.x = 1`), a
  parenthesized aggregate initialization its parentheses (`S s(1, 2)`);
  and a substituted template argument maps to the parameter's name. The
  locations live in the cold maps only; a designator keeps its `.`, so
  PCH snapshots change format (`FORMAT_VERSION` 153).

- Breaking, for tooling clients (WP-2411, spec/eval-session.md §2):
  `with_eval_session` takes its command line as words with no `@file`
  response-file expansion; an `@x` word is an ordinary word (an input
  named `@x`).

- The front-end library entry's environment (WP-2122, spec/driver.md
  "Front-end library entry"): `KILN_WREF_RAW` (the written-reference
  dump's raw locations), `KILN_STATS_LOG`, `KILN_HOD_STRICT`,
  `KILN_PCH_SNAPSHOT_PASSES` and the crash reproducer's `TMPDIR` are read
  from the driver's environment (`FrontEndOptions::environment` for a
  library run) instead of the process's; the remaining process-wide
  developer switches are listed in one table.
- Breaking, for tooling clients (WP-2321, WP-2322, WP-2324, WP-2325):
  `HostCalls` no longer requires `Send`; only a registered handler is
  `Box<dyn HostCalls + Send>`, and `EvalSession::run` takes any handler
  (an `Rc` one included). `SessionRefused` says why no session was
  opened: `CommandLine { message }` (the driver's message),
  `TuHasErrors { errors, diagnostics }` (the records, not only a count),
  `Stopped { diagnostics }` (a fatal error, or no tree) and
  `Panicked(text)` (a front-end panic, caught). `RunError::Uncaught` has
  the new field `scalars`. A host call in work a run triggers is refused
  with the note "a host call cannot be evaluated here: this expression
  is evaluated when the code is instantiated, not when it runs", and
  every run that reaches the work fails identically.
- The decoded preprocessor-state record `kiln_pp::state::PpRecord` is
  renamed `kiln_pp::state::StateRecord` (WP-2114), so it no longer
  shares its name with the preprocessing record `kiln_pp::PpRecord`.
- `EntryError::NotConsteval` is renamed `EntryError::NotConstexpr`
  (WP-2072): it is now returned only for a function that is neither
  `constexpr` nor `consteval`.
- Evaluation sessions charge nested work to the run (WP-2073,
  spec/eval-session.md §5.1): constant evaluations that semantic work
  needs during a run (an instantiation's `static_assert`, a static
  member's initializer, a reflection query) run to completion under the
  translation unit's limits, are recorded once per unit, and are charged
  to every run that reaches them. `RunReport` gains `nested_steps` and
  `nested_calls`; `steps` and `calls` stay the run's own. The step, byte
  and depth budgets apply to the run's own plus its charged nested cost,
  so a run that does the work and one that replays it get the same
  counts, budget decision and diagnostics. A host call in nested work
  is refused with the note "host call in semantic work a run triggered
  (its result is kept across runs)". Fixed: a memoized call could skip
  a replay of diagnostics; work shared by two units was replayed with
  the first only; an initializer read under a small run budget kept its
  failure for later runs. PCH snapshot format version 135.

- Peak memory since 1.1.0 measured and explained (WP-1891,
  docs/status/perf.md "Peak RSS since 1.1.0 (WP-1891)"): kiln's peak RSS
  is 1.4-5.1 MiB higher than 1.1.0's. Nearly all of the rise is kiln's own
  code pages mapped into the process (`.text` grew from 12.0 to 16.2 MB),
  and the heap of a small compile grew by at most 0.6 MiB. No table,
  cache or buffer is allocated earlier or larger than in 1.1.0. spec/bench.md
  now says that the bench's peak RSS includes those code pages.

- Faster constant evaluation of standard-library string plumbing
  (WP-1864): `std::string_view` comparisons over many `std::string`s
  run 4-5x faster on libstdc++ (an N=4300 all-pairs comparison: 32 s
  to 6 s). The Oven now reads the evaluation context for a call of
  `std::is_constant_evaluated` or the library's own wrapper of it without
  running the call, evaluates `std::char_traits<C>::compare`, `length`
  and `find` natively (declining, so the library's code runs and
  diagnoses, whenever a read would be invalid or a limit would be
  crossed), caches the element extent of an array inside a union
  (std::string's small buffer), and keeps two union paths per
  allocation in its path memo. A call of one of these library functions
  now costs fewer `-fconstexpr-steps` than in clang: none for the
  wrapper, one per element examined for a bulk operation (spec/oven.md
  "Library fast paths"); user code is counted as before.
- Fewer constant-evaluation allocations for scalar locals (WP-1908).
  An argument of `std::move`, `std::forward`, `std::forward_like`,
  `std::move_if_noexcept` or `std::as_const` no longer forces the local
  into the Oven's abstract memory. Neither does a scalar declared
  without an initializer and assigned before any other use. Both now
  stay in VM registers, and the libc++ `std::sort` bench allocates 55%
  fewer bytes. Steps, values and diagnostics do not change. The
  `-fconstexpr-stats` memory counters (`bytes`, `peak-live`,
  `reclaimed`, `peak-arena`) drop where such locals were in memory
  (spec/oven.md "Register locals").
- Cheaper constant-evaluation calls (WP-1907, WP-1917, WP-1918). A call
  of a function that makes no frame object (a light frame) skips the
  Oven's memory mark, frame serial and release. `std::min` and
  `std::max` of two arithmetic values (with no comparator, or a
  `std::less`/`std::greater` one) and `std::char_traits<C>::assign(c1,
  c2)` are evaluated natively, declining to the library call whenever it
  would diagnose or a limit would be crossed; read for its value, a
  `std::min`/`std::max` leaves its locals in VM registers and allocates
  no temporary. The `string-view-find-if` bench runs 7.8% faster with
  22% fewer bytes. Each such call now costs one `-fconstexpr-steps` step
  (spec/oven.md "Library fast paths", "Light frames"); light frames
  change no step count.
- Inlined constant-evaluation calls of small leaf functions (WP-1924).
  At its first execution, a direct call of a short function that makes
  no call, no frame object and no allocation and is not memoized (an
  accessor, `operator[]`, an iterator step) is replaced by a copy of the
  callee's body in the caller's code. That saves about 80 instructions
  per call. Steps, the depth limit, values, the memo and every
  diagnostic, with its "in call to" note, are unchanged. The bench's
  steps, calls and bytes are identical. Evaluation time drops 1.6% for
  `string-view-find-if`, 3.4% for `sort` and 7.5% for `table`
  (spec/oven.md "Inlining"). PCH snapshot format 116.
- The bench and status numbers are re-measured (WP-1886): `docs/status/perf.md`
  is now against clang 22.1.8 (it was clang 19), and the new
  `docs/status/perf-gcc.md` holds the same corpus against GCC 16.1
  (`cargo xtask bench --compare-with g++-16 --record` writes it). Bench
  records and pages write a measured compiler's path relative to the
  checkout (`target/release/kiln++`) or as its name, never a local
  absolute path, and `cargo xtask ci --step lints` rejects a local
  absolute path in any tracked file. `scripts/env.sh` takes
  `KILN_TARGET_ROOT` to move the per-checkout target directories.
- The release archives are kiln's profile-guided build (WP-1862):
  `release.yml` runs `cargo xtask dist --pgo --check` on aarch64 and
  x86_64, and the release gate builds and tests that same binary (its
  record names the profile; `--no-pgo` is the escape hatch for a
  re-run). On the held-out bench set the PGO binary takes 0.82x the time
  of the plain one on both aarch64 and x86_64, with 0.96x to 0.97x the
  memory ([docs/status/perf.md](docs/status/perf.md) "PGO build"). `cargo xtask dist` writes `build-info.txt` beside the
  archives (plain or PGO, the profile's sha256), and the sweep workflow
  has an opt-in `pgo` measurement job. The count of functions without
  profile data no longer puts build scripts and proc macros in kiln's
  share when cargo prints in color (as on CI runners), nor the proc
  macro `kiln_snap_derive` at all. `cargo build --release` and
  `cargo xtask dist` without `--pgo` still build plain; the packager's
  path is unchanged (`cargo xtask pgo-profile`, README.md "For
  packagers").

### Fixed (WP-3826)

- Non-type template arguments naming an overload set, function template, member
  pointer (`&C::m`), cast (`static_cast<int(*)(int)>(&g<int>)`), or class-NTTP
  initializer (`Box{&C::m}`, `{&C::m}`, nested braces) in explicit
  instantiations (function, class, variable, member), `extern template`,
  explicit specializations, friend specializations, ordinary template-ids, and
  partial specializations now attach the resolved `DeclRefExpr` / rebuilt
  `UnaryOperator` / semantic `InitListExpr` in their written argument lists and
  patch their `written_refs` row to the chosen declaration (`spec/ast.md` §5.11,
  §8.3, requested by a tooling client). Instantiated non-dependent default
  template arguments on non-dependent pattern parameters patch their
  `written_refs` row while keeping `UnresolvedLookupExpr` in
  `TemplateTables::defaults` (matching clang); dependent pattern parameters
  (including member templates of class templates) stay `(dependent)`.
  Speculative `ExplicitArgSubstitution` captures pending resolutions in
  transient `Sema::nttp_resolve` (PCH `FORMAT_VERSION` 210; BMI `IMAGE_VERSION`
  116 unchanged), cleared at rest and committed only for the winning candidate;
  `Ast::unreachable_exprs` (`reach.rs`) now also walks `spec_written_args_extra`,
  `explicit_inst_qualifiers`, and `FriendForm` rows.
- Dependent alias template-ids in `decltype(...)` with a non-dependent
  overload-set NTTP argument (`decltype(B<f, T>::value)`) now mangle the
  resolved target (`L_Z1fiE`) matching clang's Itanium ABI
  (`tests/mangle/nttp_overload_arg.cpp`), and resolved `&f` arguments in
  `DeclRefExtra::template_args` odr-mark per instantiation
  (`templ/subst/shared.rs`, matching clang's `TransformDeclRefExpr`).

### Fixed (WP-3831)

- `alignas` (and C11 `_Alignas`) in positions it does not apply to (`[dcl.align]/1`, requested by a tooling client) is now diagnosed matching clang 19/22: namespace definitions (named, inline, unnamed, reopened, nested, and namespace aliases), unnamed bit-fields (including in templates and C11/C23), labels (`alignas(8) L: ;`, including alongside statement attributes and in templates), concepts (`concept C alignas(8) = true;`), reference declarator type positions (`int & alignas(8) r`, `int && alignas(8) r`), trailing using-declarator attributes (`using N::x alignas(8);`), explicit class instantiations (`template struct alignas(8) S<int>;`), module-declarations before the module-name (`export module alignas(8) M;`), and C11 `_Alignas` spelling/subject wording (`'_Alignas' attribute only applies to variables and fields`, plus rejecting `_Alignas` / C23 `alignas` after `struct`/`enum`). Valid positions (variables, data members, classes, type/pack/dependent operands, structured bindings, GNU `aligned` on namespaces) remain accepted without new warnings. PCH snapshot `FORMAT_VERSION` bumped to `212` for the two new parse diagnostic IDs (`parse_attributes_on_namespace_alias`, `parse_nested_namespaces_with_attributes`); BMI `IMAGE_VERSION` unchanged (`116`).

### Fixed (WP-3819, WP-3823)

- A friend function defined in an instantiated class template (or partial specialization / nested class of one) is now recognized as an existing definition by later namespace-scope definitions and `= delete` definitions even before the friend's body is instantiated on odr-use (`Sema::instantiated_friend_definition` in `act_on_start_function_def`, `deleted_impl`, and `friend_prior_definition`; `[temp.inst]/4`, `[basic.def.odr]/1`, diagnosing `redefinition of '...'` with a `previous definition is here` note at the friend definition while keeping uninstantiated class templates, distinct dependent friend signatures, declaration-only friends, and non-friend member specializations valid; `spec/sema.md`, WP-3819, requested by a tooling client).
- Writing `explicit` or `explicit(bool)` on an out-of-class explicit specialization (declaration or definition) of a constructor template, conversion function template, member template of a class template, or `operator=` template now diagnoses `'explicit' can only be specified inside the class definition` (`[dcl.fct.spec]/4`, `act_on_special` running `check_explicit_spec` before `act_on_explicit_special_template_spec`; in-class explicit specializations of `operator=` with `explicit` diagnose `'explicit' can only be applied to a constructor or conversion function`; `spec/sema.md`, WP-3823, found in review). No PCH (`FORMAT_VERSION = 208`) or BMI (`IMAGE_VERSION = 116`) format version change.

### Fixed (WP-3825)

- Namespace-qualified friend functions and function templates whose lookup finds matching declarations in sibling inline namespaces (distinct target scopes per `[dcl.meaning.general]/2`) are now diagnosed as ambiguous with a note on each candidate (`reference to '...' is ambiguous`, standard-over-clang; `spec/sema.md`, found in review, and requested by a tooling client).
- Namespace-qualified friends now check `UsingShadow`s in declaration order so using-declaration targets introduced through inline namespaces are diagnosed with `cannot befriend target of using declaration` even when a direct sibling follows; class-qualified friends naming base members introduced via using-declarations and unqualified friends (including template and dependent friends in class templates) matching non-function, non-tag using-declaration targets likewise diagnose `cannot befriend target of using declaration`.
- Unqualified friends in class templates now diagnose kind conflicts against hidden friend class templates of non-template classes at definition time (`redefinition of '...' as different kind of symbol`), and qualified variable and variable template definitions in a namespace now diagnose conflicts with using-declaration targets (`declaration conflicts with target of using declaration already in scope`).

### Fixed (WP-3806)

- Qualified friend functions and function templates naming a namespace no longer befriend targets of using-declarations (`cannot befriend target of using declaration`, both non-template and template, including on class template instantiation), and `friend_spec_lookup` no longer looks through using-directives, using-declarations, or base classes (`spec/sema.md`, found in review and requested by a tooling client).
- Qualified friend class templates with a class qualifier (`act_on_qualified_friend_class_template`) no longer search base classes (`friend declaration of '...' does not match any declaration in '...'`), and qualified out-of-line variable definitions (`diagnose_no_member_var`) no longer follow using-directives (`no member named '...' in namespace '...'`).
- Qualified friends in class templates now find earlier hidden friends (`deferred_friend` + `Adl::friend_of_any` walking from `Ast::latest`) and recognize out-of-line member class definitions of class templates (`in_templated_class` walking semantic `ctx()` for non-friends).
- Friend function templates constrained by member variable/function templates or qualified static members of an enclosing class template now diagnose `[temp.friend]/9` (`friend declaration with a constraint that depends on an enclosing template parameter must be a definition`), and unqualified friends in class templates diagnose kind conflicts against enclosing-namespace templates at definition time (`redefinition of '...' as different kind of symbol`).

### Fixed (WP-3794)

- Per-specialization (`SpecRef`) rows for dependent names, calls, operators, and folds inside `explicit(bool)` conditions are now preserved and recorded across synthesized implicit and alias deduction guides (as well as constructor templates, conversion function templates, two-level member templates, explicit specializations, and deduced-but-unselected candidates; `spec/ast.md` §18.9.2, §18.13.7, requested by a tooling client).
- Synthesized implicit deduction guides (from constructors, constructor templates, and member class templates) and alias/inherited deduction guides now preserve, re-index, and evaluate value-dependent `explicit(bool)` specifiers per specialization under a `BuildingDeductionGuides` frame (`[over.match.class.deduct]/1, /3`, including dropping `explicit(true)` constructor-template guides such as `explicit(sizeof...(A) == 0)` during copy-initialization), check the evaluated specialization in copy-list-initialization (`ctad_outcome`), and link synthesized guide patterns back to their source guide or constructor via `Ast::instantiated_from`.
- Explicit specializations of constructor templates (both out-of-line and in-class per CWG727), member constructor templates of class templates, and conversion function templates (including member conversion function templates of class templates) now preserve the template's evaluated `explicit(bool)` specifier in `Sema::explicit_spec_fnspec` (`[temp.expl.spec]`, `[dcl.fct.spec]`). No PCH (`FORMAT_VERSION = 205`) or BMI (`IMAGE_VERSION = 113`) format version change.

### Fixed (WP-3800)

- Deduction from an lvalue qualified with an address space (`__attribute__((address_space(N)))` or OpenCL spaces) now drops the top-level address space along with cv-qualifiers across `auto`, `new auto`, template argument deduction from a call, generic lambdas, abbreviated function templates, range-for, init-captures, CTAD, conversion operator templates, and dependent `address_space(N)` after substitution, while keeping `_Atomic`, pointee spaces under `auto *` / `T *`, reference and forwarding-reference spaces (`auto &`, `const auto &`, `auto &&`, `T &`, `const T &`, `T &&`), `decltype(auto)`, and structured-binding member spaces (`deduce.rs`, `templ/auto.rs`, `templ/deduce_call.rs`, `new_delete.rs`, `struct_bind.rs`; `spec/sema.md`, requested by a tooling client).

### Fixed (WP-3795)

- Non-manifest Oven evaluations (`Oven::try_fold`, `Oven::fold_rvalue`) now
  preserve manifestly constant-evaluated semantics inside every manifest
  context they reach and restore the ambient flag on exit (`spec/oven.md`
  "Manifestly constant-evaluated context", `docs/design/expr-eval.md` package
  A, requested by a tooling client):
  - `Op::IsConstEval` aux 4/8 around re-run block-scope `constexpr` locals
    (references, C++26 structured bindings, classes with `mutable` members or
    virtual table pointers, member pointers, vectors, complex numbers, wide
    integers, and local/temporary/label pointers) now saves `RunState::const_context`
    in bit 33 of its saved register, sets it true for the initializer, and
    restores it on exit, so e.g. `constexpr M m{0, std::is_constant_evaluated()};`
    with a `mutable` member yields `true` (and allows dynamic-FP-environment
    operations) even under `try_fold`.
  - Block-scope potentially-constant locals (`const` non-volatile integral or
    enumeration variables, references including structured-binding
    decompositions and tuple-like holding references, and CWG 3135 tuple-like
    holding objects of `const` non-volatile integral or enumeration type
    `T_i`, `[expr.const]/4`, `[expr.const.init]/4`, e.g. the
    `[meta.const.eval]` `const int n` / `int m` pair) materialize a recorded
    value when present and otherwise reuse cached `globals[g].state` or try
    strict (non-lax) standalone constant initialization once on `Unresolved`
    (`bi::CONST_LOCAL` via `resolve_global` with `(run.lax, mem.lax) = (false,
    false)` and `eval_var_init` using `lax_read`, manifest true, charging the
    trial's work to the enclosing budget; sub-mode 2 initializes fresh
    automatic holding objects for CWG 3135 paired with codegen's
    `emit_const_holding_object`; resource-limit failures stay uncached and
    propagate, while `MAX_NESTING` cutoffs keep a per-evaluation provisional
    entry in `nesting_provisional` for O(1) sibling reuse and return
    `NotConstant` from `bi::CONST_LOCAL`; failing non-limit trials still run
    `refold_var_init` so `LAX_READ` caching is order-independent) during
    non-manifest evaluations when their initializer can observe
    `const_context`, falling back to ambient-mode initialization when already
    manifest or when constant initialization fails (e.g. parameter-dependent
    or non-static/local-temporary reference); plain initializers emit no extra
    instructions and manifest `bench/oven` counters are unchanged.
  - Added full session-free §8.3 mode-conformance unit tests
    (`crates/kiln_driver/tests/oven_eval_mode.rs`) and runtime corpus tests
    (`tests/conformance/meta.const.eval/eval-mode-shapes-run.cpp`,
    `eval-mode-structured-binding-run.cpp`,
    `eval-mode-decomp-const-local-run.cpp`,
    `eval-mode-decomp-cwg3135-run.cpp`,
    `eval-mode-refold-order-before-run.cpp`,
    `eval-mode-refold-order-after-run.cpp`). No PCH or BMI format version
    change.

### Fixed (WP-3799)

- Qualified function and friend declarations naming a namespace with inline namespaces now bind to the first corresponding declaration in first-declaration order (`pick_prev_function_first`, semantic context set to the matched inline namespace, `friend_fn_candidate` updated; `spec/sema.md`, requested by a tooling client).
- Non-type template parameters now drop top-level cv-qualifiers per `[temp.param]/6` (`adjust_nttp_type` on creation and substitution, `nttp_types_equivalent` across class, function, variable, alias, friend, and partial specialization heads; `spec/sema-templates.md`, requested by a tooling client).
- Qualified redeclarations and qualified friend declarations in a namespace no longer search namespaces nominated by using-directives (`prev_candidates_dn` and `act_on_qualified_friend_class_template` use `lookup_in_dn`/`lookup_in`, diagnosing unmatched friends with `friend declaration of '...' does not match any declaration in namespace '...'`; `spec/sema.md`, requested by a tooling client).

### Fixed

- Dependent `co_await` and `co_yield` expressions with non-overloadable
  operands (`int`, `T*`, braced-init-list) now record their definition-context
  unqualified lookup set for `operator co_await` in `templates.oper_lookups`
  (`Sema::note_dependent_oper`, `[temp.dep.candidate]/1`, `spec/sema.md`,
  WP-3805, found in review). Previously, `note_dependent_oper` returned early
  when no written operand could instantiate to a class or enumeration type,
  leaving `ord = None` at instantiation so `operator_coawait_with_ord` fell
  back to point-of-instantiation lookup on the class awaitable returned by
  `await_transform` or `yield_value` and silently selected a late global
  `operator co_await`. Instantiation now uses only the definition-context set
  plus ADL and diagnoses late non-ADL `operator co_await` declarations via
  `two_phase_operator` identically to `clang++-19`/`clang++-22`. Also unified
  `Sema::note_written_coawait` onto `note_written_oper_found` so dependent
  `co_await` entries record template-definition `using namespace` directives
  via `note_pattern_udir` (`SpecRef::udir`) and agree with
  `dependent_oper_candidates` in both directions. No PCH (`FORMAT_VERSION` 205)
  or BMI (`IMAGE_VERSION` 113) format version change.
- Attached written expressions across all eight previously-orphaned expression
  groups are now reachable from declaration, type, and expression walks
  (spec/ast.md §5.11, spec/types.md §8.4, spec/modules.md §11.11, WP-3784,
  requested by a tooling client):
  - `Ast::decl_written_exprs` now walks written template-id arguments
    (`args_as_written` and `spec_written_args`, deduped across redeclarations)
    so converted non-type template arguments (`S<n::k>`) and explicit
    instantiation template-id arguments (`template void g<f(1L)>();`) reach
    their written expressions without altering `-fdump-ast`; walks declarator
    qualifiers (`decl_qualifier`, `using_qualifier`, `explicit_inst_qualifiers`)
    via the newly public `TypeContext::written_nns_exprs`; walks
    `TemplateTables::explicit_inst_types` (`Ast::explicit_inst_written_types`)
    for explicit instantiation declarator types (`noexcept(expr)`); walks
    `Friend` written types (including late-parsed `noexcept(expr)` and contract
    specifiers on friend specializations via `act_on_friend_exception_spec` with
    the friend declarator's parameter scope re-entered for `FriendTarget::Type`),
    `FriendTarget::Type`, and `FriendForm`; and walks `Typedef`/`TypeAlias` and
    fixed `Enum` underlying types, `CXXRecord` bases, constructor base-initializer
    types, `conversion_spec_target`, `alignment`, `explicit_expr`, attributes
    (`Ast::attr_written_exprs`, including on bindings and `auto` placeholders),
    and P3394 annotations.
  - Non-dependent `TypeView::BitInt` (`Shape::Pair`) and `TypeView::Vector`
    (`Shape::Triple`) now keep their written width/size expressions
    (`width_expr` / `size_expr`, via `TypeContext::bit_int_written` and
    `vector_written`, canonicalizing to `None`) so `_BitInt(N)` (direct and via
    macro) and `vector_size` / `ext_vector_type` / NEON / SVE arguments are
    walked by `TypeContext::written_exprs` without changing printed types;
    `TypeContext::same_ignoring_written_exprs` preserves clang's diagnostic
    same-type elision in `ty_arg_pair` and `second_ty_arg`.
  - `ColdExprData::dtor_written_type` (`ExprArena::dtor_written_type`) keeps
    the written destroyed type of destructor `MemberExpr`s (`p->~X<f(1L)>()`)
    when it contains written expressions; `CXXNewExpr` preserves pre-deduction
    placeholder types (`new C<f(1L)> auto(0)`) in `cast_written`; multi-redecl
    deduced returns keep each redeclaration's own written return type; and
    `Ast::expr_written_exprs` exposes a single walk over all expression type,
    qualifier, template-argument, destructor, pack-indexing, rewritten-binary,
    and syntactic-list operands.
  - Carried across PCH snapshots (`FORMAT_VERSION` 207) and BMI module
    declaration images (`IMAGE_VERSION` 115: `explicit_inst_types`,
    `ExTy::WrittenBitInt` with width validation, `ExTy::WrittenVector`,
    `COLD_DTOR_WRITTEN`, and `Payload::Friend` in `written_decls`; external
    friend template specializations continue to fall back to replay per
    `validate_friend`). Memory overhead on `<bits/stdc++.h>` is +392 bytes live
    (+0.0009%). Added `written_expr_completeness.rs` (including an identity-based
    check and a non-ignored `written_refs/` regression gate),
    `written-expr-owners.cpp`, conformance tests for dependent friend replay and
    vector diagnostic elision, and PCH/BMI carry tests in `written_args_image.rs`.
- Dependent `co_await` and `co_yield` expressions with non-overloadable
  operands (`int`, `T*`, braced-init-list) now record their definition-context
  unqualified lookup set for `operator co_await` in `templates.oper_lookups`
  (`Sema::note_dependent_oper`, `[temp.dep.candidate]/1`, `spec/sema.md`,
  WP-3805, found in review). Previously, `note_dependent_oper` returned early
  when no written operand could instantiate to a class or enumeration type,
  leaving `ord = None` at instantiation so `operator_coawait_with_ord` fell
  back to point-of-instantiation lookup on the class awaitable returned by
  `await_transform` or `yield_value` and silently selected a late global
  `operator co_await`. Instantiation now uses only the definition-context set
  plus ADL and diagnoses late non-ADL `operator co_await` declarations via
  `two_phase_operator` identically to `clang++-19`/`clang++-22`. Also unified
  `Sema::note_written_coawait` onto `note_written_oper_found` so dependent
  `co_await` entries record template-definition `using namespace` directives
  via `note_pattern_udir` (`SpecRef::udir`) and agree with
  `dependent_oper_candidates` in both directions. No PCH (`FORMAT_VERSION` 205)
  or BMI (`IMAGE_VERSION` 113) format version change.

- Per-specialization (`SpecRef`) operator rows in the written-reference table
  (`spec/ast.md` §18.13.7, WP-3789) now compute their ADL associated set
  (`adl_ns`, `adl_cls`, `adl_enum`) and `how` provenance on the unconverted
  substituted operands rather than on arguments after implicit parameter
  conversion (`[basic.lookup.argdep]/2`, `[over.match.oper]/3.2`). Previously,
  when a non-member operator took a base class or converting-constructor target
  by value (e.g., `bool operator==(B, B)` called with `n1::D1 : B` inside a
  template specialization `pe<n1::D1>`), `written_call_unconverted_args` stopped
  at the implicit `CXXConstructExpr`, dropping the derived class and its
  namespace (`([::], [B])` instead of `([n1, ::], [D1, B])`) and misclassifying
  converting-constructor calls as `how=both` instead of `how=unqualified`.
  `Substituter` now passes the unconverted substituted operands directly to
  `note_written_spec_oper` and `note_written_spec_fold` across binary, unary,
  compound-assignment, rewritten/reversed comparison, fold, and built-in forms,
  and `written_oper_unconverted` / `written_rewritten_calls` peel implicit
  non-list `CXXConstructExpr` conversions for `operator co_await` and the
  secondary comparison of rewritten `<=>` expressions while preserving explicit
  temporaries and casts; also fixed `written_builtin_spec_adl`'s
  `CompoundAssignOperator` fallback reading `ExprId::new(n.b())` (the extra-table
  index) instead of `compound_assign(x).rhs`, which had attached a spurious ADL
  set to built-in `int += int` in `token-less-range-for.cpp`. No PCH or BMI
  format version change.
- Written-reference rows for `co_await` now carry their operator ADL set when
  no `operator co_await` applies, and non-dependent plain `co_await` gets a
  `REF_BUILTIN` entry (`spec/ast.md` §18.13.6, §18.13.7, WP-3790, requested by
  a tooling client):
  - `Sema::written_oper_sels` computes the post-`await_transform` awaitable's
    associated ADL set (`Sema::written_coawait_builtin_adl` over
    `CoawaitParts::common` peeled of temporary materialization) for
    `SPEC_BUILTIN` rows of dependent `co_await` specializations instead of
    recording `adl=None`, matching `[expr.await]/3.3`, `[over.match.oper]/1`,
    and the token-less `OperatorCoAwait` row.
  - `Sema::note_written_coawait` records a `REF_BUILTIN` (`how=builtin`)
    main-table entry carrying that same post-`await_transform` ADL set when a
    non-dependent `co_await` applies no `operator co_await` (while member
    `operator co_await` keeps `how=member` with no ADL set, non-member
    `operator co_await` keeps `how=adl`/`how=both` with its ADL set, and
    `co_yield` and initial/final suspend points remain in the token-less table
    with no main-table or spec-table row).
  - PCH `FORMAT_VERSION` (205) and BMI `IMAGE_VERSION` (113) are unchanged.
- Unqualified enclosing-member and qualified friend class template head checks
  against member class templates of class template specializations
  (`O<T>::S<W>` befriending `In` with a requires-clause such as
  `requires(U u) { f(u); }`, `[temp.over.link]/6`, `[temp.friend]/1`,
  `[temp.constr.decl]`, WP-3782) now substitute the target template's deferred
  `member_constraints` (`check_template_heads_match_against` in
  `check_friend_class_template_head` and `Substituter::check_friend_class_head`)
  and keep lexical-only enclosing class template parameters unsubstituted when
  comparing constraints against a member class template's semantic context
  instead of comparing a depth-0 over-substituted friend head against an
  unsubstituted pattern-depth constraint: matching requires-clauses (including
  enclosing-template parameters `T` and matching concrete arguments) are now
  accepted and grant friendship while diverging lookups (e.g., an intervening
  `static void f(int);`) and lexical-only parameter mismatches (`Same<U, W>`
  vs `Same<U, T>` even when `T` and `W` both instantiate to `int`) are
  rejected with clang 19's `requires clause differs in template redeclaration`
  diagnostic and exact instantiation/previous-declaration notes, recording the
  `FriendForm` row with its `heads` on both pattern and instantiation either
  way.
- Eliminated discarded conversion and compile-time counting expression nodes
  that were left unreachable in `Ast::exprs` (spec/ast.md §5.1, WP-3771,
  requested by a tooling client): `Sema::comparison`, `Sema::additive`, and
  `Sema::arith_conditional` now pass their already-decayed operands to
  `conv::usual_arithmetic_conversions_decayed` instead of re-decaying the
  original operands; `Sema::act_on_cast` skips speculative `conv::decay` in
  its `const_cast` check when the target is not a similar pointer or
  data-member pointer; `Sema::call_uses_adl` returns `false` in C mode; and
  `Sema::expansion_size` / `Sema::expansion_runtime_size` count iterating
  expansion ranges with `<= 128`-bit integer difference types via
  `Oven::prepare_int_eval` / `Oven::evaluate_prepared_int` inside a
  constant-evaluated context instead of allocating unattached
  `IntegerLiteral` nodes per step (keeping the literal path for non-integer
  and wide `_BitInt` difference types so list-init narrowing rules and wide
  values are preserved). Added `Ast::reachable_exprs` / `Ast::unreachable_exprs`
  (`kiln_ast::reach`) and documented the arena reachability contract in
  `spec/ast.md` §5.1. PCH `FORMAT_VERSION` (204) and BMI `IMAGE_VERSION`
  (113) are unchanged.
- Unqualified function and operator template-id callees now compute their
  argument-dependent lookup (`ADL`) bit through a single shared rule
  (`Sema::template_id_uses_adl` over `Sema::decls_allow_adl`,
  `[basic.lookup.argdep]/1-3`, `[temp.names]/3`, spec/sema-overload.md §2.2,
  spec/sema.md, WP-3785, requested by a tooling client): `act_on_template_id_call_name`,
  `act_on_assumed_template_id`, and `act_on_operator_template_id` all
  suppress ADL when ordinary lookup finds a class member (direct, inherited,
  using-declared, or member operator template), a block-scope function
  declaration (not a using-declaration), an implicit builtin, or a
  non-function, while enabling ADL for unqualified, unparenthesized
  non-member function and operator template-ids (`operator+<int>(t, t)`) and
  P0846 empty lookups. `act_on_operator_template_id` also records
  `found.naming` in `ule_found` so inherited member operator template-ids
  keep their `+base` written-reference flag and naming class. No PCH
  (`FORMAT_VERSION` 204) or BMI (`IMAGE_VERSION` 113) format change.
- Instantiating a class template (including member class templates, member
  classes of class templates, and partial specializations) now instantiates
  its unqualified namespace-scope friend class template declarations into
  substituted `ClassTemplateDecl` redeclarations whose lexical parent is
  the specialization and whose semantic parent is the innermost enclosing
  namespace, matching clang's `TemplateDeclInstantiator::VisitClassTemplateDecl`
  (`[temp.friend]/1`, `[temp.over.link]/6`, `[namespace.memdef]/3`,
  spec/sema-templates.md §4.8, spec/ast.md §23.1, WP-3781, requested by a
  tooling client): the dependent pattern friend stays unlinked and out of
  the namespace's lookup table until instantiation (`act_on_friend_class_template`,
  `AstBuilder::add`), `Substituter::instantiate_unqual_friend_class_template`
  substitutes parameter types, default arguments, type-constraints, and
  requires-clauses (`friend_head`), looks up any prior declaration in the
  enclosing (or nested inline/using-declared, or pattern-captured unnamed)
  namespace without consulting the point-of-instantiation scope, diagnoses
  parameter-list or default mismatches (denying friendship and keeping the
  target's chain clean; `check_friend_class_head` also checks default-argument
  redefinition on qualified friends), links matching redeclarations with
  inherited/merged defaults, or declares a hidden (`FriendKind::Undeclared`)
  template invisible to ordinary lookup until declared outside. `Ast::prev`
  now follows a template's pattern redeclaration chain like `Ast::first` and
  `Ast::latest`, so `-fdump-ast=ids` prints `prev=#d...` on template
  redeclarations and `Ast::first` of the instantiated unqualified friend
  matches the qualified spelling `friend struct N::Y`. `Cg::units_with_own_inits`
  now tracks visited contexts and template entities so self- or
  mutually-befriended class templates (such as `std::shared_ptr` in `import
  std;`) do not cycle during module-initializer scanning. Verified through
  PCH snapshots and BMI declaration images with no format version bump
  (`FORMAT_VERSION` 205, `IMAGE_VERSION` 113).
- Unqualified friend class templates conflicting with a using-declaration
  target in the innermost enclosing namespace (`using M::X; struct S {
  template<class U> friend struct X; };`, `[temp.friend]/1`,
  `[dcl.meaning.general]/3.5`, `[namespace.udecl]/11`,
  `[basic.scope.scope]/4`, `/6`, spec/sema-class.md §2.4, WP-3761) are now
  rejected with `declaration conflicts with target of using declaration
  already in scope` at the class-key plus `target of using declaration` and
  `using declaration` notes (matching clang 19 and 22, both in non-template
  classes and in class templates, across all target entity kinds and
  inline/chained using-declarators), recovering cleanly without entering a
  new template into the namespace's lookup or granting friendship
  (`act_on_friend_class_template`, `declare_friend_type`). Valid
  neighbouring forms — non-template `friend struct X;` befriending `M::X`,
  qualified `template<class U> friend struct M::X;`, friend functions with
  non-corresponding signatures, and using-declarators naming a class
  template in a namespace enclosed by the innermost enclosing namespace —
  remain accepted.
- Printing a name or type containing a pack-indexing expression
  (`template<class... Ts> auto g(Ts... ts) -> decltype(ts...[0]);`,
  `[expr.prim.pack.index]`, spec/ast-dump.md, WP-3767) no longer panics with
  `"PackIndexingExpr has no single operand"`: `AstNames::expr` reads
  `PackIndexingExpr`'s pack operand from `n.a()` instead of calling
  `ExprArena::operand`, and prints both dependent `PackIndexingExpr` nodes
  and substituted elements (`TemplateTables::pack_index_origin` /
  `pack_index_written`, also routed through `DiagNames::write_expr`) as
  `pack...[index]`, matching clang 22.
- Written expression extents (`kiln_ast::expr_extent::WrittenExtents`,
  `kiln_parse::ExprExtents`, `-fkiln-dump-expr-extents`, spec/ast.md §21,
  WP-3770) are now O(n) total across all nodes of deep left-recursive,
  right-recursive, conditional, member-call, explicit-object
  (`ExprFlags::MEMBER_SYNTAX`), overloaded-operator, and brace-elided
  initializer chains instead of O(n²). `WrittenExtents` memoises
  `written_first`, `written_last`, and `written_node` bottom-up along each
  walked spine in a lazily allocated `RefCell<ExtentMemo>` (0 bytes when
  unused or shallow, 9–25 bytes/`ExprId` only for spilled directions, with
  separate `MAX_STEPS` budgets for wrapper unwrapping and operand walks and
  order-invariant cutoff behaviour; `Ast` stays `Send + Sync` with zero
  default-compile cost), `ExprArena::last_child`
  avoids per-step `Vec` allocation, `ExprExtents::dump` computes each node's
  range once, and `kiln_lex::token_end` skips the to-EOF phase-2 dirty scan
  (`Lexer::skip_phase2_scan`) so dumping 20,000-term `+` and `=` chains drops
  from 3.00 s / 20.82 s to 0.06 s / 0.06 s in release builds with identical
  output.
- Expression written extents for C++20 rewritten comparisons and C++26 expansion
  statements (`WrittenExtents`, `kiln_ast::dump::written_exprs`,
  `StmtExtents`, spec/ast.md §21, §26, WP-3769): semantic-form outer and inner
  operators of `CXXRewrittenBinaryOperator` (`UnaryOperator('!')`,
  `CXXOperatorCallExpr`, `BinaryOperator`, across `<`, `>`, `<=`, `>=`,
  reversed `0 < a` / `b < a` / `b <=> a`, builtin-`int` `<=>`, `!=`, reversed
  `!=` and `==`, and zero-tag conversions) now span the full written comparison
  (`w0 .. w1`) instead of truncating to `a <` / `!= b` or returning an inverted
  range, while compiler-synthesized `0` operands (and any implicit conversion
  or constructor wrapper around them) return `None` while preserving written
  `0` operands. For `CXXExpansionStmt` (`template for`),
  `CXXExpansionSelectExpr` explicitly returns `None`, `written_exprs`
  (`-fkiln-dump-expr-extents`) walks the written pattern of expanded
  `CXXExpansionStmt`s (mirroring `for_each_written_expr` and `written_stmts`),
  synthesized `prelude`/`expansions` expressions (`__begin`, `__iter = __begin + i`
  index literals, `*__iter`, destructuring `__u` binding references and
  `static_cast`s) return `None` instead of slicing `:`, and the leading
  synthesized `DeclStmt`s of each `expansions` compound (the first two for
  iterating expansions, the first one otherwise) are marked unwritten in
  `StmtExtents` while preserving non-compound `DeclStmt` bodies.
- Constraint normalization spine operators (`&&` / `||` in parenthesized
  sub-expressions of requires-clauses to any nesting depth — including lambda
  template heads followed by `(` or `->`, concept definitions, nested
  requirements, and substituted/instantiated constraints;
  `[temp.constr.normal]/1`, `[temp.constr.op]/1`, spec/ast.md §8.5 and
  §18.12.4.1, WP-3775, requested by a tooling client) now go through
  `Sema::act_on_constraint_binary` (which validates non-dependent operands
  with `check_constraint_expression` before `builtin_binary`, never performs
  operator overload resolution or records `dependent_oper_candidates` or
  `operator` written-reference entries) while keeping the clang-identical
  `BinaryOperator` / `ParenExpr` AST shape (`parse_constraint_expr` /
  `paren_body_is_constraint_spine` / `parse_constraint_paren_rest`,
  `Substituter::constraint_expr` in `friend_head`, `ctad_guide_requires`,
  and `Requirement::Nested`). Operators inside atomic constraints (under
  `!`, call arguments, casts, requires-expression simple/compound
  requirements, template arguments, comparison/ternary/comma operands) and
  fold-expressions over overloadable operands keep their candidate sets and
  `operator` entries. No PCH `FORMAT_VERSION` (204) or BMI `IMAGE_VERSION`
  (113) bump; verified by `constraint_spine_lookups.rs`,
  `found-constraint-spine.cpp`, and PCH/BMI round-trip tests in
  `written_refs_carry.rs`.
- Written-reference rows for lambda template-head and trailing
  requires-clauses and for enclosing-dependent names in generic lambdas
  (`spec/ast.md` §18.3, §18.9.2, §18.9.7, §18.12.7, WP-3718, requested by
  a tooling client): `Parser::parse_lambda_expr` now claims the lambda's
  template-head, template-head requires-clause, exception-specification,
  trailing return type, and trailing requires-clause for the closure's
  call operator (`claim_written_names`, leaving captures with the
  enclosing declaration and parameters with their own names);
  `Sema::add_function_pointer_conversion` / `share_call_constraints` now
  propagate a generic lambda's trailing requires-clause and enclosing
  `member_constraints` to its conversion function template (and leave the
  static invoker `__invoke` unconstrained, matching clang 19 and 22,
  `[expr.prim.lambda.closure]/9`), while `Sema::constraint_function_scope`
  seeds the call operator's parameters when checking a lambda conversion's
  trailing requires-clause — enforcing conversion-template constraints
  (even without written refs enabled) and recording `SpecRef` rows on
  conversion to function pointer; and `Sema::note_lambda_trailing_arrow` +
  `Substituter::lambda_declarator` now record `trailing_arrow` and apply
  `ret_written_scope` with the real `->` location when substituting a
  lambda's dependent trailing return type (both apply unconditionally,
  even without written refs enabled) so repeated dependent types across
  the template-head and trailing return each record their own `SpecRef`
  row. Verified across called and uncalled generic lambdas, non-template
  functions, nested lambdas, class template members (including default
  arguments and default member initializers), PCH snapshots, and BMI
  module images (no PCH/BMI version bump; 0 B live delta on
  `<bits/stdc++.h>`).
- `[temp.friend]/5` member friend class templates (`template<class T>
  template<...> friend struct O<T>::In;`, `[temp.over.link]/6`,
  `[dcl.type.elab]/5`, spec/sema-templates.md §4.8, spec/ast.md §23.1,
  WP-3744) now check their inner template-head (kind, arity, pack, non-type
  parameter type, template template parameter head, type-constraint, and
  requires-clause) and template-vs-non-template kind both at the declaration
  / instantiation when a unique class template pattern is named
  (`declare_member_friend_class` → `check_member_friend_class` at depth 0,
  `Substituter::check_instantiated_member_friend_class` when a class
  template instantiates to depth 0) and at access time in
  `member_friend_match_uncached` (via `member_friend_template_of`,
  `member_friend_heads_match`, and `member_friend_constraints_match`,
  covering forward-declared templates and non-pattern qualifiers such as
  `O<T*>`). Ill-formed friends keep their `FriendForm` row, are marked
  `DeclFlags::INVALID`, and grant no access; valid depth-0 matched member
  class template friends emit no `-Wunsupported-friend` warning (matching
  clang 19 and 22).
- Non-manifest Oven folds (`Oven::try_fold`, `Oven::fold_rvalue`,
  `Oven::fold_for_overflow`, `Sema::try_fold`, non-manifest
  `__builtin_constant_p`, warning folds, and automatic non-usable `const`
  local reads) now decline floating-point operations whose result or
  exception status depends on the dynamic floating-point environment
  (`#pragma STDC FENV_ACCESS ON`, `-frounding-math`,
  `-ffp-exception-behavior=strict`/`maytrap`, `#pragma clang fp exceptions`,
  `#pragma float_control(except, on)`), matching clang's
  `checkFloatingPointResult` (spec/oven.md, spec/parse.md, spec/codegen.md,
  WP-3742): `ColdExprData::fp_env` records per-expression environment
  dependence (empty on the default path, carried across template
  instantiation and PCH snapshots, bumping PCH `FORMAT_VERSION` to 199;
  BMI `IMAGE_VERSION` unchanged at 108), and `softfloat::*_rm_exact` tracks
  IEEE exact/exception status so exact operations (`1.0 + 1.0`, exact casts,
  `-x`, `(int)3.5`, `(bool)x`, `fabs`/`copysign`/`fmin`/`fmax`) and directed
  `#pragma STDC FENV_ROUND` modes alone still fold, while inexact results,
  overflow, underflow, division by zero, invalid ops, signaling NaNs, and
  unordered NaN comparisons decline. Manifestly constant-evaluated contexts
  (`constexpr`, `static_assert`, template arguments, `if constexpr`,
  `consteval`, `fold_manifest`, static-storage initializers, and C static
  initializers) remain unchanged. Codegen's prepass drops its coarse
  `involves_float` skip and now folds exact FP operations under constrained
  scopes as clang does.
- Explicit specializations and explicit instantiations of members of class
  template specializations after a friend declaration names the member
  (`[temp.expl.spec]/1`, `[temp.explicit]/3`, `[class.friend]/7`,
  spec/sema-class.md §2.4, WP-3709), and failed qualified friend declarations
  left in lookup (`[class.friend]/4`, WP-3752): `AstBuilder::add` no longer
  registers `FriendKind::Declared` declarations (qualified friends, whether
  matched or failed, and unqualified friends redeclaring an already-visible
  declaration) in the target scope's lookup table, while `AstBuilder::latest_of`,
  `AstBuilder::template_decl`, `Ast::contract_first`, `Sema::visible_to_ordinary`,
  `Sema::member_of_spec_candidate`, `Sema::most_constrained_member_match`, and
  `Sema::act_on_explicit_{member,function}_inst` keep the member's
  `MemberSpecInfo` and non-friend redeclaration notes intact. Requested by a
  tooling client; PCH `FORMAT_VERSION` and BMI `IMAGE_VERSION` unchanged.
- Dependent CTAD placeholders (`TypeView::DeducedTemplateSpecialization` with
  `deduced: Some(QualType::DEPENDENT)`, requested by a tooling client,
  spec/types.md §5.3, WP-3710): `TypeContext::dtst_node` now canonicalizes a
  dependent CTAD placeholder to the canonical `DeducedTemplateSpecialization`
  of `canonical_template_name(name)` (with `DEPENDENT` / `INSTANTIATION_DEPENDENT`
  flags and no `UNDEDUCED`, matching clang's
  `ASTContext::getDeducedTemplateSpecializationType` and
  `DeducedType::isDeduced`) instead of collapsing every template's dependent
  CTAD placeholder to the single generic `QualType::DEPENDENT` node, while
  non-dependent deductions still canonicalize to their deduced type.
  `TypeContext::desugar_once` and type printing now stop at dependent CTAD
  placeholders (printing the template name instead of `<dependent type>`),
  `Sema::build_decl_ref` gives CTAD non-type template parameter references
  (`template<C V>`) their dependent DTST, `Mangler::ty` handles dependent and
  undeduced DTSTs directly without duplicate substitutions or pattern
  `abi_tag`s (fixing `new A(t)` substitution numbering and `abi_tag` mangling
  against clang), and `profile_expr` drops the redundant `ctad_word`
  workaround. No PCH `FORMAT_VERSION` or BMI `IMAGE_VERSION` bump.
- Dependent functional and braced constructions (`CXXUnresolvedConstructExpr`:
  `T(a, b)`, `T(a)`, `T()`, `T{a, b}`, pack expansions `T(as...)`, dependent
  arguments `A(u, b)`, CTAD aggregates, and nested templates; spec/ast.md §5.3,
  §21.2, WP-3724) now record their opening `(` or `{` in the existing
  `ColdExprData::trait_rhs_loc` side table
  (`ExprArena::unresolved_construct_open_loc`) and thread it through
  substitution (`Sema::act_on_paren_list_cast`, `act_on_value_init_cast`,
  `keep_unresolved_construct_open`). Instantiated multi-argument parenthesized
  aggregate `CXXParenListInitExpr` nodes now record `(` in
  `templates.expr_begin` so `WrittenExtents` / `ExprExtents` yield `(a, b)`
  instead of `None`, matching direct `A(a, b)` and clang 19/22, and survive PCH
  snapshots and C++20 module declaration images (`COLD_RHS`) with no format
  version bump.
- `UnresolvedLookupExpr` using-shadows stored in `templates.unresolved_found`
  (spec/ast.md §8.8) are now read as fallback alongside `ovl.ule_found` in
  `Sema::note_pattern_found`, `Sema::written_var_template`,
  `Sema::resolve_overload_call`, and `Sema::ule_candidates` (spec/ast.md
  §18.12.2, WP-3719): qualified dependent calls and template-ids naming a
  function template or mixed overload set through a namespace
  using-declaration (`using M::u_ft; ... N::u_ft(t)`, `N::u_ov(t)`,
  `N::u_ft<T>(v)`, `N::u_ft<int>(t)`) now preserve the `UsingShadow` in
  both `FoundDecl::found` (`def=... found=`) and resolved `DeclRefExpr` /
  `SpecRef` `found=` entries.
- Definition found sets and ADL marking on dependent call/operator pattern
  nodes (`spec/ast.md` §18.12.4.1, WP-3717):
  - `Sema::note_pattern_found` (and `Sema::written_var_template`) now fall
    back to `Ast::unresolved_shadow` when `ovl.ule_found` has no entry, so
    function template overload sets found through `using`-declarations
    preserve their `found=` using-shadows in the definition found set.
  - `Sema::act_on_template_id_call_name` and `Sema::dependent_call` now
    check `Sema::decls_allow_adl` (`[basic.lookup.argdep]/1`), suppressing
    ADL on unqualified class-member function template-id calls and
    block-scope function declarations called with dependent arguments.
  - `parse_requires_clause` / `parse_constraint_and` now build constraint
    conjunction (`&&`) and disjunction (`||`) via
    `Sema::act_on_constraint_binary` (`[temp.constr.op]/1`), without
    recording `dependent_oper_candidates` on non-overloadable constraint
    operators.
  - `Sema::note_dependent_oper` (`spec/ast.md` §8.5) now checks
    `Sema::could_overload_operand` (shared with `written_refs_oper.rs`
    §18.13.6) and skips recording `templates.oper_lookups` when no operand
    can instantiate to a class or enumeration type (`T * != T *`,
    `T * += int`, folds over `int`/`bool`), saving 490 `oper_lookup`
    entries (4,931 B live / 147,456 B reserved) on `<bits/stdc++.h>` at
    `-std=c++2c` and eliminating non-overloadable dependent operators from
    the §18.12.4.1 node-to-set join.
- Dependent range-based `for` statements and dependent `co_await`/`co_yield`
  expressions now unconditionally capture their definition-context ordinary
  operator lookup sets (`OperLookups::by_stmt` for `!=`/`==`/`++`/`*` on
  `CXXForRangeStmt`, carried through PCH snapshots and BMI declaration images
  via `Bodies::stmt_opers`; and `OperLookups::by_expr` for `operator co_await`
  on `DependentCoawaitExpr`, carried through PCH snapshots while coroutine
  bodies in BMIs still fall back to replay; `[temp.dep.candidate]/1`,
  `[stmt.ranged]`, `[expr.await]/3.3`, WP-3706): non-ADL operators declared
  after the template definition are no longer found at instantiation
  (matching clang 19/22 on `co_await` and `[temp.dep.candidate]/1` on
  range-for).
- Qualified friend class templates (`template<...> friend class N::X;`,
  member templates of classes, explicit specializations, implicit
  specializations after `template<>`, current instantiations, and targets
  found through namespace aliases or using-declarations; `[temp.over.link]/6`,
  `[temp.friend]/1`, `[temp.constr.decl]`, spec/sema-templates.md,
  spec/ast.md §23.1, WP-3733) now check their template-head and
  requires-clause against the target class template — at the declaration
  outside a template (`declare_friend_type` →
  `check_friend_class_template_head`) and at instantiation inside a class
  template (`Substituter::check_friend_class_head`, reading the written head
  from the `FriendForm` row). Ill-formed friends keep their `FriendForm` row,
  are marked `DeclFlags::INVALID`, and grant no friendship. Dependent
  qualifiers such as `T::X` and `T::Y::X` in
  `ignore_dependent_friend_class_template` are now also ignored with
  `-Wunsupported-friend` as in clang.
- Unqualified friend class templates naming an enclosing member class
  template (`template<...> friend struct In;` and injected-class-names;
  `act_on_friend_class_template`, spec/sema-templates.md, spec/ast.md §23.1,
  WP-3737) now check their template-head and requires-clause against the
  member template (at the declaration outside a template and at instantiation
  inside one) and record a `FriendForm` row (`FriendFormKind::Class`,
  `qualifier: None`, with the friend's written `heads`).
- `typeof_unqual` / `__typeof_unqual__` (C23 6.7.3.6, `TypeContext::typeof_unqual_strip`,
  spec/types.md §5.3, spec/sema.md §5.8, WP-3735): now strips every top-level
  qualifier — cv, `restrict`, `_Atomic`, and address spaces (`ExtQual`, both
  `address_space(N)` and `opencl_*`) — rather than only cv/`restrict` via
  `TypeContext::unqualified`, covering type and expression operands, C23 and
  C++ modes, array element cv/address-space stripping (keeping `_Atomic` on
  array elements and qualifiers on pointer pointees, matching clang 19/22), and
  dependent operands upon instantiation.
- Dependent `typeof_unqual(T)` canonicalization (`TypeContext::typeof_type`,
  spec/types.md §5.3, WP-3736): a dependent `typeof_unqual(T)` now gets its own
  canonical dependent `TypeOf` node over `canonical(T)`, distinct from `T`, and
  collapses to the stripped type only once non-dependent (while plain
  `typeof(T)` still canonicalizes to `T`). Dependent expressions profiling `T`
  vs `__typeof_unqual__(T)` no longer merge into one profile, and function
  templates differing only there are distinct overloads rather than
  redeclarations.
- Written-reference `found=` shadows for members found through a member
  using-declaration (spec/ast.md §18.2, WP-3731): `Sema::member_of_object` now
  preserves `DeclRefExtra::found_decl` on `Field` and anonymous-union
  `IndirectField` `MemberExpr`s (`Sema::member_pointer_of` and
  `Sema::undo_dependent_implicit_member` preserve it when converting to a
  `DeclRefExpr`), `Sema::address_of` calls `retarget_written_ref` (updating
  pending entries and pattern-node links) when converting an implicit qualified
  member overload set (`&DD::h` inside `DD`) to an `UnresolvedLookupExpr`,
  `Sema::widen_function_template_id_dn` keeps `ovl.ule_found` for unqualified
  member function template-ids (`mt<int>(1)`), `Sema::note_var_template_id_shadow`
  preserves the using-shadow on variable template-id `DeclRefExpr` /
  `UnresolvedLookupExpr` nodes (and through template substitution), and
  dependent member class/alias template-ids (`typename X::template NT<int>`)
  and elaborated `UnresolvedUsing` types (`typename DT::Ty`) preserve their
  using-shadow `SpecRef` rows. Member accesses now record the `UsingShadow` in
  `found=` across implicit `this`, explicit `this->`, `o.m` / `p->m` /
  `(&o)->m`, qualified `DD::m` / `o.DD::m` / `p->DD::m`, pointer-to-member
  `&DD::m` / `&DD::h` / `&DD::mt<int>`, overloaded member calls, static
  members, member templates, nested types and enumerators, dependent/template
  `SpecRef` and keyed `SubstRef` rows, PCH snapshots, and C++20 module
  declaration images (also allowing `Payload::Indirect` class using-shadows and
  member `VarTemplate` `Payload::Member` targets in `bmi_image`, with no
  snapshot or image format version change).
- Redeclared class and variable template partial specializations now retain
  each redeclaration as its own `DeclId` in the redeclaration chain with its
  own `PartialSpecInfo` (`params`, `args`, `canonical`) and
  `TemplateTables::args_as_written`, while `TemplateTables::partials_of`
  updates the entity's slot in place to the most recent declaration's row
  (spec/ast.md §8.3, spec/sema-templates.md §4.4, WP-3740). Partial
  specialization matching, partial ordering, and constraint satisfaction now
  use the most recent declaration's template head and associated constraints
  at the point of the match (following clang 19/22 when lookup sees a
  different overload set between a forward declaration and its definition or
  later redeclaration, while preserving clang's in-class member partial
  specialization behavior for class templates and libstdc++ 14
  `std::iterator_traits<_Tp*>`). Carried through PCH snapshots
  (`FORMAT_VERSION` 198, removing `TemplState::partial_def_loc` and
  `partial_def_head`) and C++20 module declaration images (`IMAGE_VERSION`
  110, each redeclaration carried directly in `ClassSpecs` with `prev` and
  its own head constraints).
- Speculative constant folding (`Oven::try_fold`, `fold_rvalue`,
  `fold_manifest`, spec/oven.md "Evaluation entry points", WP-3741) no longer
  panics when a tooling client folds arbitrary expressions on a finished `Ast`
  whose `SemaBridge::ensure_layout` does not compute layouts on demand:
  missing-layout (`TyKind::Opaque` or array thereof) roots, class/array/vector
  prvalues, member accesses, `sizeof`/`alignof`/`__datasizeof`, derived-to-base
  casts, member pointers (`&C::m`), `<=>` category objects,
  `std::initializer_list`, `ArrayInitLoopExpr`, `new`, ctor-initializers, and
  standalone `CXXInheritedCtorInitExpr` all decline cleanly (`None`) instead
  of hitting `unreachable!` or returning bogus zero sizes/offsets. Class
  prvalues whose layouts are available continue to initialize in memory and
  freeze to a record `ConstValueId`.
- Argument-dependent lookup (`Sema::assoc_class`, `AssocSet`,
  spec/sema-overload.md §2.2, WP-3730): presence in `AssocSet::classes` is now
  tracked separately from `expanded` (direct enclosing class and own
  specialization template arguments) and `bases_expanded` (direct and indirect
  bases). A class first added only as an enclosing class (of a nested class,
  nested enum, or member template template argument) or as a base class is no
  longer skipped when later reached as an associated class in its own right or
  as a base of another associated class, making ADL and written-reference
  `adl-ns=` / `adl-cls=` provenance independent of argument order.
- `[dcl.constexpr]/1` mismatches on dependent special-member friends,
  special-member template friends, and non-dependent / dependent friend
  function template specializations are now diagnosed where the friend
  resolves (at the declaration for non-dependent friends, and at instantiation
  for dependent ones via `FriendForm::specs`), using clang's
  `sema_constexpr_redecl_mismatch` wording (spec/sema-class.md §2.4, WP-3732).
  `constinit` on functions and friend functions is now also diagnosed with
  clang's `"constinit can only be used in variable declarations"`
  (`sema_constinit_non_var`).
- Written extents (`WrittenExtents::get`, `ExprExtents::written_extent`) of
  instantiated expressions in template specializations now inherit the pattern
  node's side-table `end_loc` and `templates.expr_begin` across substitution
  (spec/ast.md §21.2, WP-3704): rebuilt function/variable/member template-ids
  (`g<T>`, `n::gt<T>`, `n::nv<T>`, `T::template tv<int>`, `t.template f<int>`),
  qualified implicit-`this` member accesses (`Base::bm`, `Base::bm_fn`,
  `Base::ov`), qualified concept-ids (`n::Small<T>`), operator/conversion names
  (`t.operator int`), pseudo-destructors (`tmp.~T`), parenthesized aggregate
  initializers (`Pair(1, N)`), and `unshare_temporaries` clones no longer drop
  their closing token or qualifier/paren begin. The written-extent rule for
  instantiated expressions (shared non-dependent nodes, rebuilt nodes, pack
  expansions, fold expressions, and nothing-written nodes) is now documented in
  spec/ast.md §21.2 and tested across three-way function-template and
  class-template-member specializations.
- Written-reference `udir=` provenance for operator expressions inside a class
  declaring a member `operator@` of the same name (spec/ast.md §18.9.1,
  WP-3722): `Sema::written_walk` now dispatches unqualified `RefRole::Operator`
  lookups through `Sema::lookup_operator_name_provenance`, sharing
  `Sema::lookup_operator_name`'s `[over.match.oper]/3.2` rule (skipping class
  scopes) so both direct entries and dependent `pattern_udir` (`SpecRef` /
  `SubstRef`) rows reach namespace-scope using-directives past enclosing member
  operators.
- Qualified friend class template-ids (`friend struct m::X<int>;`, `friend
  class m::X<T>;`, `friend class m::template X<int>;`) now preserve their
  written nested-name-specifier on `FriendTarget::Type`'s `Elaborated` type
  via `Sema::friend_elaborated_type` in `parse_class_template_id_tag`,
  matching plain elaborated class friends (spec/ast.md §23.2.1, WP-3723).
- Dependent class template-ids containing a parameter pack or pack expansion
  argument now convert non-expansion non-type arguments whose parameter type
  is known in their canonical type, matching clang's
  `CheckTemplateArgumentList` (spec/sema-templates.md §4.2, WP-3689):
  non-expansion arguments before the first expansion (`V<n::k, Ns...>` vs
  `V<3, Ns...>`, `V2<n::k, Ns..., 4>` vs `V2<3, Ns..., 4>`), defaults before
  a pack (`D2<T>` vs `D2<T, 1>`), and non-expansion arguments matched to a
  trailing parameter pack (including after an in-pack expansion, `auto...`,
  unsigned/enum conversions, and structural class NTTPs) all convert while
  written arguments stay as sugar. Arguments after a pack expansion that
  hits a non-pack parameter (`P2<Ns..., n::k>` vs `P2<Ns..., 3>`,
  `V2<3, Ns..., 1 + 1>` vs `V2<3, Ns..., 2>`) and arguments for a
  dependent-typed parameter (`template<class U, U... vs>`) stay unconverted
  as written, and Itanium mangling no longer wraps trailing arguments in
  `J...E` when a pack expansion precedes the parameter pack.
- Function template specializations whose signature or explicit-specifier
  substitution failed are no longer permanently memoized across later
  declarations (spec/sema-templates.md §11.5, WP-3697): `DeclArena::decl_gen`
  advances on declarations, definitions, completions, default arguments, and
  formed specializations; a failed specialization is retired from
  `TemplateTables` and re-substituted once `decl_gen` changes (reporting its
  own first error if it fails again outside a trap), and a class template
  specialization's kind-4 `ClassPartialAmbiguity` mark is cleared when a
  later explicit or partial specialization resolves it. PCH `FORMAT_VERSION`
  190.
- Constant evaluation (and static-initialization/codegen constant
  folding) no longer ICEs on `CastKind::BooleanToSignedIntegral` when
  splatting a `bool` into an `ext_vector_type` vector (e.g. `(V4)bb`,
  `constexpr V4 v = (V4)true`, including signed/unsigned integers,
  floating vectors, 128-bit integers, and wide `_BitInt` lanes): `true`
  now evaluates to `-1` / all-ones (`-1.0` for floating lanes) and
  `false` to `0` (spec/oven.md "Vectors", WP-3698).
- Calls to C++23 explicit-object member functions written with member
  syntax (`s.f(2)`, `(*p).f(2)`, `p->f(2)`, `this->f(2)`, and
  instantiated `t.f(2)`) now begin their written extent
  (`WrittenExtents::get` and `Ast::begin_loc`) at the object argument
  rather than the callee name, via `ExprFlags::MEMBER_SYNTAX` on
  `CallExpr` (spec/ast.md §21.1, WP-3691).
- `run_front_end` now returns `FrontEndError::WorkingDirectory { path, source }`
  when `FrontEndOptions::working_directory` is set to a path that cannot
  be resolved or is not an existing directory, instead of silently
  falling back to the process's current directory (spec/driver.md
  "Front-end library entry", WP-3693).
- `FrontEnd::consulted` now reports every distinct read of a consulted path
  with that read's content (spec/driver.md "Front-end library entry",
  WP-3692): an `#embed` of a file the preprocessor also entered is no
  longer dropped (in either include/embed order), and a path read twice
  with differing contents produces one entry per read in order instead of
  keeping only the first content. Reads of the same path with identical
  content still merge into one entry in first-met order (upgrading a probe
  to an embed), and probes of entered files stay dropped.
- Member functions of local classes carrying `__attribute__((constructor))`,
  `__attribute__((destructor))`, or `__attribute__((used))` (including
  `[[gnu::used]]` and `__attribute__((used, retain))`, and `used`
  constructors/destructors) are now emitted with clang's linkage and
  `@llvm.global_ctors` / `@llvm.global_dtors` / `@llvm.used` /
  `@llvm.compiler.used` entries wherever declared — including inside
  unused `inline`, `constexpr`, `consteval`, member-function, lambda,
  and instantiated template bodies — without emitting unused enclosing
  functions or uninstantiated template patterns (spec/codegen.md §2a,
  WP-3687).
- A friend function defined in a class template specialization is now
  instantiated on odr-use even when the call binds a later bodyless friend
  redeclaration (from another specialization, from the same class template,
  or at namespace scope after an earlier bodyless friend) (WP-3686).
- A class that inherits constructors from a base whose default constructor is
  a template with defaulted parameters (such as `std::pair`) no longer
  requires a nested class's default member initializers inside the enclosing
  class definition (regression since `1f2951a7b`, WP-3685): evaluating a
  special member's implicit exception specification (`SynthKind::ExceptionSpec`,
  clang `ExceptionSpecEvaluation`) no longer breaks out of an enclosing SFINAE
  context such as `__is_constructible` (implicit definitions and
  `SynthKind::Declaring` still end SFINAE, matching clang `isSFINAEContext`).
- `Ast::decl_written_exprs` now keeps expressions written around a
  deduced placeholder (spec/types.md §8.4, WP-3640): array bounds in a
  declarator (`auto (*p)[f(1)] = &a;`), type-constraint arguments on a
  deduced variable (`C<f(1)> auto v = w;`) or deduced return type
  (`C<f(1)> auto g() { return 0; }`), and their template instantiations
  are preserved in `ColdDeclData::written_decl_type`
  (`DeclArena::written_decl_type`) when the deduced part contains at
  least one written expression, and carried by PCH snapshots
  (`FORMAT_VERSION` 188) and module images (`IMAGE_VERSION` 102).
- `Ast::decl_written_exprs` no longer descends into a function's deduced
  return type (`FnSpec::return_deduced()`, spec/types.md §8.4, WP-3641):
  a function, member function, lambda call operator or function template
  specialization whose return type was deduced from a placeholder now
  appends only the expressions written in its parameter types and
  `noexcept(e)` operand, not expressions carried by the deduced return
  type.
- The explicitly specified template arguments are substituted into the
  pattern of a trailing function parameter pack too ([temp.deduct.general]/2-3,
  /8, WP-3380): `h<int>()` of `template<class T, class... Ts> void
  h(L<Ts, typename T::type>...)` is a deduction failure, not accepted
  with `Ts` empty, and such a candidate leaves the overload set instead of
  winning the call; the same for a nested expansion over an explicitly
  given pack and for taking the address of `h<int>`.
- Per-specialization written references (spec/ast.md §18.9, WP-3520):
  the names in a function template's default template argument used by
  a deduction (`template <class T, int = sizeof(T::s())> int call();`
  called as `call<n::S>()`) get rows for the specialization the
  deduction forms (`call<n::S, 4>`); they were dropped with the
  deduction's SFINAE frame even when it succeeded. A failed deduction
  still records nothing. A dependent call whose lookup finds one
  function no longer records a row naming it when the call's arguments
  do not convert (an unsatisfied `requires (T &a) { swap(a, a); }` with
  one `swap` found by argument-dependent lookup): the name stays
  unresolved, as with two candidates.
- Written references (`-fkiln-written-refs`, spec/ast.md §18.5,
  §18.12.2, WP-3450): in a class template with a dependent base,
  `this->mw<T>` and `this->template mw<T>` now name the member variable
  template `mw` when the class declares it itself (also in a nested class
  of a class template, and through a using-declaration of a non-dependent
  base's member), since class member lookup finds the class's own
  declaration before any base ([class.member.lookup]/2); they were left
  dependent with per-specialization rows. Found sets of overload sets the
  class declares itself (`this->g(t)`, `g(t)`, `R::g(t)`,
  `this->template mf<T>()`) lose `+base` (`FoundSet::dependent_base()` is
  false: the set is closed). A name the class does not declare stays
  dependent with `+base`, and a using-declaration of a dependent base's
  member (`using B<T>::mw;`) stays dependent. Changed goldens:
  `template-id-current-inst` (`R::a`'s `this->template mw<T>`: one entry
  naming `R::mw`, its `def=` and `spec=` rows gone) and `found-this-base`
  (`def=2+base` to `def=2` for `D::a`).

- A function template specialization's parameter attributes come from
  the template's latest declaration where the specialization is
  declared, not from its first ([temp.inst]/3, [dcl.attr.grammar]/5,
  WP-3407): `nonnull` written only on the definition
  (`template<class T> void f(T *p); template<class T> void f(T *p
  __attribute__((nonnull))) {}`) or only on a later declaration now
  reaches `f<int>` (its AST and its argument's `nonnull` in IR), as do the
  definition's `align_value`, `annotate`, `maybe_undef` and the
  parameters' names; a first declaration's non-inherited `align_value` or
  `maybe_undef` no longer does. Class template members, explicit
  specializations and declarations after the point of instantiation are
  unchanged, as in clang 19 and 22.

- The note on an exception that leaves a constant evaluation ("unhandled
  exception of type 'T' ...") names the exception object's type by one
  rule however the operand was written ([except.throw]/3, WP-3408):
  clang's diagnostic spelling of the canonical type, so an inline
  namespace is left out only where it is redundant, at every depth
  (`lib::error` and `app::lib::error`, where before `lib::v0::error`
  kept `v0` as written and `app::lib::v0::error` through a template
  lost it; `m::v1::e` where `m::e` is ambiguous), a class of the unnamed
  namespace prints `(anonymous namespace)::error` and a class declared
  in a function prints through it (`f()::error`, `box<f()::error>`),
  where before both printed a bare `error` that equals a namespace-scope
  class's; a closure type prints `(lambda at F:L:C)` (was `(lambda)`).
  `RunError::Uncaught`'s `ty` keeps `display_string_of`'s spelling, now
  specified for every shape (spec/eval-session.md §8).

- A module interface with a generic lambda in a template (a function
  template's body or default argument, a class template's member, a
  variable template's initializer, nested ones) keeps its declaration
  image under `-fkiln-bmi-image`: the image's own read-back check
  rejected the call operator template's depth and the conversion
  function template, so every importer replayed the interface (WP-3410).

- A member access's qualifier on a type-dependent object
  (`t.acme::B::f()` in a template) looks its first component up in the
  object's class at instantiation before using what the definition found
  ([basic.lookup.qual.general]/2-3, WP-3406). Before, `f<W>` called
  namespace `acme`'s `B::f` even when `W` has a member `acme`: a silent
  wrong call. A later component that only the class's `acme` has
  (`t.acme::Only::f()`) is no longer rejected at the definition. On an
  object of class type, a template-id first component (`x.TB<int>::f()`)
  names the class's member template before one found in the enclosing
  scope (it named the enclosing one). The written-reference table gives
  the rebound qualifier components per-specialization rows
  (spec/ast.md §18.9.1).
- A dependent call to a static member function of a class template whose
  using-declaration names a base member the specialization hides
  ([namespace.udecl]/14: `using B::m; static int m(T); int call(T t) {
  return m(t); }` in `D<int>`) is no longer ambiguous: the substituted
  overload set leaves out the hidden base member, as lookup in the
  specialization does (WP-3403, spec/ast.md §8.8).

- The first use of a reference variable template specialization or of a
  reference static data member of a class template specialization
  (`template<class T> const S &vt = S{...}; ... vt<int>.a[0]`) loads
  through the reference, whose global (`@_Z2vtIiE`) is now emitted, as
  clang 19 and 22 do; it used to be folded to the lifetime-extended
  `_ZGR` object with no reference global. Later uses still fold, as in
  clang (WP-3290, spec/sema.md §5.2).
- Two specializations of a function template whose `constexpr` expansion
  statement destructures a non-dependent glvalue designating a temporary
  (`static_cast<const P &&>(P{1, 2})`) each extend their own temporary:
  the pattern's was shared, so the second specialization was rejected
  with "reference to temporary is not a constant expression" (WP-3291,
  spec/sema-templates.md).
- A reference bound through more than 256 levels of nested glvalue
  expressions (a chain of `?:` with xvalue arms) extends the temporary at
  the bottom; it was destroyed at once and the reference dangled. An
  instantiated initializer copies the pattern's extended temporaries at
  any depth, not only down to 256 levels (WP-3292, spec/ast.md). The PCH
  snapshot format is version 179 (a new transient field of sema).

- Class member lookup through a lattice of virtual bases is linear in the
  classes, not exponential in the depth (WP-3404, spec/sema.md §3 "Class
  member lookup cost"): a virtual base is searched once, however many paths
  reach it. A using-declaration naming a member of the root of an N-deep
  virtual lattice (`using LNa::f;`) took 26 s at depth 10 and over 8
  minutes at depth 12 in a debug build; it is now about 0.1 s at depth 20.
  The access check's best-path search ([class.paths]/1) folds each class
  once too, and no longer gives up after 64 paths, so a member reachable
  through a public path that comes after the first 64 is accessible (kiln
  rejected it from depth 7 on; clang rejects it at every depth,
  docs/status/deviations.md). An ambiguous member lists one path per
  subobject, as clang does (kiln repeated paths through a shared virtual
  base).
- A class-scope using-declaration whose name's lookup is ambiguous (a
  member of two subobjects of the same type, or members of different
  bases) is diagnosed ([class.member.lookup]/7, [namespace.udecl]/1); kiln
  introduced the first declaration found.
- A class or variable template specialization whose partial-specialization
  choice is ambiguous is diagnosed at its first use outside a substitution
  also when a SFINAE context or a probe whose diagnostics are dropped (the
  empty-pack sweep of a pack expansion) met it first; such a use was
  silent, so a program could be accepted ([temp.spec.partial.match]/1,
  WP-3283, spec/sema-templates.md §5.7.3 "Hard use of a silent failure").
  The program's diagnostics no longer depend on the order of those uses.
  An error a probe held for an incomplete type no longer leaves a request
  to drop the next printed error behind. A function template
  specialization that failed under a trap and is then formed outside one
  reports its first substitution error.
- `__PRETTY_FUNCTION__` and `source_location::function_name()` of a
  member of a local class or a closure print the enclosing function's
  parameter types as declared, as clang does, not the canonical ones:
  `auto g(decltype(ns::S::value))::(lambda)::operator()() const` where
  kiln printed `g(int)`, `t2(int, decltype(ns::S::value))` for an
  instantiation (WP-3402, spec/sema.md §7.8). The function-name table's
  entries for those parameters name the typedefs, aliases and `decltype`
  operands written (spec/ast.md §24.4). With `-fclang-compat=22` a
  substituted `T::` in a type prints its replacement fully scoped
  (`'typename ns::S::type *'`), as clang 22 does. The
  `KILN_FN_NAMES_VERIFY=1` self-check no longer rejects the reflection
  type's builtin spelling `std::meta::info` (spec/ast.md §24.7).

- A deduction guide declared outside the scope of its class template is
  rejected ([temp.deduct.guide]/3, WP-3272, spec/sema-templates.md "A
  deduction guide's scope and access"). The template's name can be found
  through a using-directive, a using-declaration, the namespace enclosing
  an inline namespace or a base class. The error is clang's "deduction
  guide must be declared in the same scope as template", with the template
  noted. A guide for a member class template with an access other than the
  template's is "deduction guide has different access from the
  corresponding member template", with clang's two notes. Both used to be
  accepted.
- A constructor defined out of line through a nested-name-specifier naming
  a templated class without a definition (`template<> template<class U>
  A<int>::C<U>::C()` with `A<int>::C` only declared, `G<T>::H::H()`) is
  clang's "incomplete type 'C' named in nested name specifier" (WP-3274,
  spec/sema-templates.md). Any other member defined that way is "out-of-line
  definition of 'f' from class 'G::H' without definition". Either
  diagnostic replaces the follow-on "out-of-line definition ... does not
  match any declaration", or "no member named" for a static data member.
  The PCH snapshot format is version 177 (new diagnostics).

- A coroutine whose promise is not constructible from the parameter copies
  ([dcl.fct.def.coroutine]/5) no longer leaves an invalid trial `__promise`
  variable beside the default-initialized one (WP-3282).
- The non-dependent non-type arguments of a dependent class template-id
  are converted to their parameters' types (WP-3321,
  spec/sema-templates.md §2.2, [temp.type]/1): `It<T, 1 == 1>` and
  `It<T, true>` are one type, as are `V<T, 2>` and `V<T, 2u>` for an
  `unsigned` parameter, an enumerator and its cast value, `nullptr` and
  `(int *)0`, and equal class-type values. Declarations spelling them
  differently redeclare one function template (they were ambiguous
  overloads), an out-of-line member written `It<T, 1 == 1>::f` matches
  the partial specialization `It<T, true>`, and such a signature mangles
  the converted value as clang does (`2ItIT_Lb1EE`, `Ll97E` for `'a'` to
  a `long` parameter; kiln mangled the written expression). An argument
  for a parameter whose type depends on a dependent argument stays as
  written, as in clang.
- An elaborated dependent class template-id (`struct It<T, S{}> *p;`,
  `friend class It<T>;`) has its arguments checked as the simple spelling
  does (WP-3322): the kind of each argument, the arity and a value that
  does not convert are diagnosed at the same places with clang's
  wording; kiln accepted them.
- An elaborated-type-specifier naming a dependent class template
  specialization (`friend class It<T, true>;`, `struct It<T, true> *q;`,
  a friend naming a member template's `In<T, 2>`) is formed as the same
  template-id written as a simple-type-specifier is (WP-3270,
  spec/sema-templates.md §2.2): its non-type arguments are profiled, so
  the friend befriends the one canonical type a member's `It<T, true>`
  names ([temp.type]/1, [temp.over.link]/5); tooling clients comparing
  canonical types saw two.
- An instantiated unnamed member class (`struct { T x; } m;`, an
  anonymous struct or union, nested ones, those of member class
  templates and partial specializations) links to its pattern
  (`Ast::instantiated_from`, a member's `MemberSpecInfo`, never a
  `SpecInfo`) as an unnamed member enumeration does (WP-3273,
  spec/ast.md §8.2); its implicit member object and injected names reach
  theirs too. A module whose specialization has one can now get a
  declaration image, unless a carried body names a member of the
  unnamed class.
- Importing a module whose interface declares an explicit specialization
  with a non-type argument that calls one of its constexpr functions
  (`template <> struct P<int, f(2)>`) through its declaration image no
  longer fails with "undefined function 'f' cannot be used in a constant
  expression" (WP-3100, spec/modules.md §11.11 "Arguments as written"):
  the image carries the converted value and the importer never
  evaluates the argument again; one whose value the image cannot hold
  and that calls a function (a pointer `Q<g()>`) makes the unit replay.
- An array parameter adjusted to a pointer keeps its written bound,
  constant or not (`void g(int a[f(2)])`, `int a[3]`), as `Decayed`
  sugar on the parameter's and the function's type, so a tooling
  client's walk reaches it (WP-3101, spec/types.md §7.2 "Written
  bounds"); the canonical type, mangling and overloading are the
  pointer's, as before.

- An immediate invocation in a default argument or a default member
  initializer is evaluated at each use, in the context of that use
  (WP-3278, CWG 2631, [expr.const]/16, [dcl.fct.default]/5,
  [class.base.init]/9): `len(__builtin_FUNCTION())` as a default argument
  is the length of the caller's name, also through a nested default
  argument, in an aggregate initialization, a constructor that does not
  name the member, a `= default` constructor and a template. The
  declaration is no longer diagnosed (and no longer valued) for an
  invocation that would only fail in its own context, and a nested
  default is diagnosed at each outermost use, as clang does. A
  `__builtin_LINE`/`__builtin_COLUMN` written directly in the invocation
  keeps its own position, as in clang 19 and 22.

- An instantiation's lifetime-extended temporaries are its own (WP-3271,
  spec/ast.md "Lifetime-extended temporaries of instantiations"): a
  reference, structured binding, aggregate reference member, static
  local, inline static data member, variable template specialization or
  range-based `for` (`__range` and its P2718R0 temporaries) in a template
  shared the pattern's temporary when its initializer was not dependent,
  so a second specialization's temporaries were not extended (destroyed
  at the end of the full-expression, a dangling reference) and the
  `_ZGR` objects of static ones were the pattern's, internal and shared.
  They now get records of their own, mangled as clang mangles them.
- A class-scope explicit specialization of a member function template in
  a class template ([temp.expl.spec]/2, CWG 727) is a specialization in
  every instantiation of the class (WP-3142, spec/ast.md §8.3): one with
  a non-type argument no parameter deduces (`template <> int h<8>()`)
  was dropped, and calls reached the primary template; one with deduced
  arguments was redeclared as a plain member function. Its definition is
  the one written in the class, instantiated with the class's arguments.

- A partial specialization of a class or variable template keeps its
  arguments as written (WP-3016, spec/ast.md §8.3): a non-type argument
  written as a call (`P<T, f(1)>`) is an expression in
  `TemplateTables::args_as_written`, where it was lost to its value;
  matching, ordering and printing still use the converted arguments.
- The written-reference table's `enclosing` of the names in an
  alias-declaration, an enumerator, a template-head (default template
  arguments, parameter types, the requires-clause) and a `static_assert`
  (WP-3143, spec/ast.md §18.3): they are held by the alias, the
  enumerator, the templated declaration (also for a partial
  specialization and an out-of-line member of a class template) and the
  `static_assert` declaration (dumped `static_assert@L:C`), not by the
  lexical context.
- Diagnostics: an ambiguous unary operator says "(operand type 'A')" as
  clang does, not "(with operand type 'A')"; `new (p) C` for a class `C`
  whose own `operator new` hides the global placement form says "no
  matching function for call to 'operator new'" with its candidates, the
  "include <new>" hint being for a global lookup only (clang
  `resolveAllocationOverload`) (WP-2911).
- Using-declarations: a class's record of the shadows its using-declarators
  introduce and of which are hidden ([namespace.udecl]/4, /14;
  `DeclArena::hidden_shadow`, spec/ast.md §4.2) no longer depends on
  declaration order or on uses elsewhere in the unit, for tooling clients.
  `void f(); using B::f;` now makes the shadow of `B::f()` and marks it
  hidden, as `using B::f; void f();` does (WP-3145; the same for an
  inherited constructor a constructor declared before `using B::B;` hides).
  `using B::operator=;` sets `HAS_INHERITED_ASSIGN`, so the class declares
  its implicit copy and move assignment operators at `}` and the shadows
  they hide are marked then, used or not (WP-3146; before, the mark was set
  only when some function first used the assignment). Module images carry
  the hidden marks (`IMAGE_VERSION` 92): an imported class whose member
  hides a shadow no longer makes a call to that member ambiguous.

- Sema: a friend function definition whose name is qualified (`friend
  void N::f() { }`, `friend void ::g() { }`, a qualified friend
  constructor or destructor, or a decltype qualifier) is now an error,
  "friend function definition cannot be qualified with '...'"
  ([class.friend]/6, WP-3140). A dependent qualifier is reported at the
  declaration. A non-dependent one is reported once the friend matches
  its target. As in clang, the declaration is kept.
- Sema: friend templates whose qualifier names a specialization that is
  not their own are now diagnosed as clang does ([temp.friend],
  WP-3140). A friend class or function template naming a member of a
  specialization that is not explicitly specialized (`template <int M>
  friend struct Bq<4>::Z;`) is an error, "template parameter list
  matching the non-templated nested type ... should be empty". This also
  applies when the dependent qualifier resolves at instantiation. A
  friend template whose dependent qualifier does not use its own
  parameters is ignored with the -Wunsupported-friend warning.
- Parse: a friend declarator-id qualified by a decltype-specifier
  (`friend void decltype(Bq<N>{})::g();`) now parses and names the member
  ([expr.prim.id.qual]/1, WP-3141). Outside a friend declaration, a
  decltype qualifier on a declarative nested-name-specifier is the error
  "a 'decltype' specifier cannot be used in a declarative nested name
  specifier" ([expr.prim.id.qual]/3).
- xtask (harness): no `core` dumps and honest host errors (WP-2762,
  WP-2780). xtask turns core dumps off for itself at startup, so no
  compiler, oracle, test binary, cargo test or extents clang it starts
  leaves a `core` file in the working tree. Bursts of "Too many open
  files" (EMFILE) in CI came from the host's shared file server, not from
  a descriptor leak in the harness (its process holds at most about
  twenty throughout a corpus run): a test that fails that way now runs
  once more after a pause, a second such failure is the new status HOST
  instead of the test's FAIL or ERROR, the summary counts both, and the
  module-file lanes no longer drop a test they could not read.
- A universal-character-name in a literal's ud-suffix (`1_\u00e9`) or in
  the suffix of a literal operator's declarator (`operator""_\u00e9`) names
  the character it designates, as in any other identifier, so it matches the
  suffix spelled with that character ([lex.ext]/1; WP-2820).
- An array bound whose value is known but whose expression is
  instantiation-dependent (`char (*)[sizeof(sizeof(f(T())))]`) keeps its
  expression on the constant array type (WP-2720, spec/types.md §7.2
  "Kept bounds"), as clang does: substitution checks it, so a bound
  that is ill-formed for the deduced arguments is a substitution
  failure and overload resolution picks another candidate
  ([temp.deduct.general]/7), an ill-formed bound in an instantiated
  function template or class template member is diagnosed, a pack in
  such a bound expands (`char[sizeof(sizeof(Ts))]...`), and a tooling
  client finds the bound's names and their found sets through the type
  (the specializations' rows are recorded). An array parameter adjusted
  to a pointer keeps a kept or value-dependent bound in new `Decayed`
  sugar (clang's `DecayedType`), so `void (*)(int[sizeof(f(T()))])` and
  `template <int N> void v(int a[N])` with `v<-1>` are substitution
  failures too. The canonical type is unchanged (the value), so
  redeclarations still match as in clang. PCH snapshots and module
  images (`IMAGE_VERSION` 86) carry both.
- The pack's name in a pack-indexing expression (`ts...[0]`) is a
  written reference to the pack, as in `ts...`, not a dependent name
  (WP-2721).
- `Ast::begin_loc` begins a qualified call of a non-static member
  through an implicit `this` (`Q::f(2)`, `Q::t<int>(4)`, the name
  rebuilt from an overload set) at its qualifier, where it began at the
  member's name; diagnostics anchored there move with it (WP-2722).
- A constructor called for a braced list ends at the `}` (`N m{1}`,
  `h({1})`), and the copy that a list's single element of the class
  makes (`g({x})`, `O v{x}`, [dcl.init.list]/3.2) is that list's
  construction, braces included, as in clang's tree (WP-2723; PCH
  `FORMAT_VERSION` 160, a transient sema field).
- A member variable template's specialization (`d.twice<7>`) records its
  template arguments and its found set outside a template too
  (WP-2724).
- A closure in the default argument (or type) of a lambda's parameter
  is owned by that parameter (`Ast::closure_owner`, spec/ast.md §5.9),
  in a function body too, nested lambdas' innermost; its instantiation
  by the instantiated parameter (WP-2627).
- Closures in a lambda's parameter-declaration-clause take clang 19's and
  22's names: numbered in the enclosing function only when it is inline
  or templated, never in an enclosing variable's, data member's or
  default argument's context (`inline auto f = [](int x = [] {...}())`'s
  inner closure is `$_0`); one in a substituted lambda's default argument
  (a variable or function template, a generic lambda's specialization) is
  numbered per the instantiated parameter (`...clEiEd_NKUlvE_clEv`)
  (WP-2627).
- A lambda in a generic lambda's default template argument is numbered
  in that lambda's closure type at each use, and a closure type whose
  context is a class inside a function mangles as a nested name, as in
  clang 19 and 22 (`_Z2tkIN2a3UlTyvE_UlvE_EEiv`) (WP-2628).
- An `aligned` attribute on a later redeclaration no longer makes a
  layout depend on when it is first computed (WP-2830, spec/abi.md
  §3.1): a declaration's alignment is read from it and the declarations
  before it (clang `mergeAlignedAttrs`), never a later one's. `struct
  __attribute__((aligned(16))) C;` after an `aligned(8)` definition
  leaves `alignof(C)` 8 and a containing class's size unchanged (it was
  32 instead of 16 when first laid out after the redeclaration); a field
  typed with a typedef keeps that typedef declaration's alignment after
  the typedef is redeclared with another; `typedef int R
  __attribute__((aligned(8))); typedef int R;` gives `alignof(R)` 8 (was
  4); an enumeration is laid out from its definition; a global's
  definition keeps its own alignment (`align 8` after `extern int v
  __attribute__((aligned(16)));`, as clang), and `__alignof__(v)` before
  that redeclaration is 8.

- The lookup log records every lookup of an absolute name, found or not
  (`#include`, `#import`, `#include_next`, `__has_include`,
  `__has_include_next`, `#embed`, `__has_embed`, `-include`), and
  `LookupLog::check` and the new `LookupLog::check_absolute` ask each
  again (WP-2620): a failed `__has_include("/abs/x.h")` whose file then
  appeared was neither in the log nor seen by `check`, and a PCH
  snapshot was restored with the stale answer, also with the producer's
  search path, where only the absolute lookups are now repeated.
- A header unit imported from an in-memory buffer is keyed by the
  buffer's name as given, with no file-system call (WP-2621): its name
  was canonicalized against the working directory, so a host file of
  that name, or a header-unit module file built from one, stood for the
  buffer. No key is computed when no module file names a header unit.
- Scratch space (`is_written_in_scratch_space`) is the `<scratch space>`
  buffer itself, not a presumed name (WP-2622): a file with `#line 1
  "<scratch space>"` had its own tokens taken for pasted ones.
- A block-scope function declaration or `extern` variable in a function
  of an unnamed namespace has internal linkage for `Ast::linkage` and
  reflection's `has_internal_linkage` ([basic.link]/4, /6), as its symbol
  already had (WP-2623).
- A function or variable of an unnamed namespace first declared in an
  `extern "C"` context has external linkage for `Ast::linkage` too (it
  said internal while the mangler said external), as in clang; a
  block-scope `extern` declaration in an `extern "C"` function of an
  unnamed namespace now gets clang's unmangled external symbol instead
  of a `_ZN12_GLOBAL__N_1` one and a stray `-Wundefined-internal`
  (WP-2624).
- A host call that the handler fails or that is refused (no handler, an
  evaluation session's refusal outside a run or in a run's nested work,
  results over a capacity) inside a SFINAE context is a hard error, not
  a substitution failure (WP-2501, spec/host-calls.md §4): a
  requires-expression no longer evaluates to `false`, a deduction no
  longer drops the candidate and a partial specialization no longer
  fails to match because a handler did not answer. The error prints
  with the host call's note and the context notes ("in instantiation of
  requirement here", ...).
- An evaluation session replays the diagnostics of an out-of-line static
  data member definition and of a variable template specialization's
  initializer that a `variable_value` read instantiated on demand
  (WP-2451, WP-2452, spec/eval-session.md §5): the read's work is a unit
  keyed by the variable's first declaration, and a later run that names
  the definition the read left invalid reaches it, so the run fails with
  the read's first diagnostic, as a fresh session's run does. A function
  template's own specialization instantiated in a run is a unit too, as
  a member function's definition is: a later run that calls it replays
  its diagnostics (WP-2501).
- An in-class `static const` integral or enumeration data member's
  checked initializer value is the variable's evaluated value, as the
  out-of-line definition's constant-initialization check records it
  (WP-2504, spec/ast.md §9.2): a later read reuses it instead of
  evaluating the initializer again.
- Declaration extents: an elaborated-type-specifier whose qualifier
  names a class template specialization (`struct O<int>::S *p;`,
  `friend struct O<char>::S;`) no longer gives the instantiated member a
  row with the specifier's name and qualifier, and a friend declaration
  naming an implicit specialization (`friend struct n::V<int>;`) adds no
  row: a specifier that names a class declared elsewhere records
  nothing (WP-2629).
- Declaration extents: a label (`l:`, from its attributes to the `:`), a
  GNU local label declaration (`__label__ l;`, the label's first row,
  its definition the second) and a postcondition's result name
  (`post (r: ...)`, its result-name-introducer) have rows; range-for,
  exception-declaration, expansion-statement and requires-expression
  parameter rows are pinned by tests (WP-2630).
- A fold-expression's operator takes the non-member candidates the
  unqualified lookup at the template's definition found, as a dependent
  binary operator does (WP-2625; [temp.dep.candidate]/1): an operator
  declared after the definition outside the operands' associated
  namespaces is no longer found by an instantiation (clang's "neither
  visible in the template definition nor found by argument-dependent
  lookup"), and tooling clients read the fold's set as a binary
  operator's. Module images carry it.
- Visibility of a namespace-scope symbol follows the namespace
  definition its declaration belongs to, as clang's: an explicit
  specialization of a function template written in another definition
  of its namespace takes that definition's attribute, and (clang 22) its
  template's visibility (WP-2626); a qualified definition (`int n::f()
  {}`) takes the attribute of the definition of `n` its qualifier's
  lookup found, the latest one, not the first's (WP-2725); an undefined
  reference takes the visibility of the declaration the use names, the
  most recent one visible there, not the first's (WP-2726).
- A global `operator new` or `operator delete` declared after a class
  template whose pattern befriends it is one function with the implicit
  declaration and the instantiated friend, before or after the
  instantiation (WP-2540): it was chained to the pattern's friend, which
  declares nothing, and a new-expression could call that friend. A friend
  allocation function declares the implicit ones (so a `::`-qualified
  friend `operator new[]` is valid), and a friend `main` in a class
  template no longer makes `int main(int, char **)` a conflicting
  declaration.
- An unqualified `v<...>` that ordinary lookup does not find, in an
  explicit instantiation or specialization, an elaborated type or a
  friend, no longer declares a class `v` (WP-2547): it is clang's "no
  template named 'v'; did you mean 'a::v'?" followed by the
  namespace-placement error for `a::v`, or "explicit instantiation of
  undeclared template struct 'w'" when no template resembles it. An
  explicit instantiation whose class-key does not match the template is
  a tag mismatch, and `union w;` after `struct w;` redeclares the same
  class rather than making `w` ambiguous.
- A statement expression in a default member initializer or a default
  argument of a local class (WP-2474, spec/sema.md §5.8): its locals and
  local classes belong to the enclosing function (clang's mangling,
  `_ZZ1fvE1s`), and the statement expression may use them, capture
  them in a lambda (`[&]` is a local lambda there) and declare
  `static` ones; they were rejected as references to a local of the
  enclosing function. A namespace-scope class's default member
  initializer keeps clang's `statement expression not allowed at file
  scope`.
- An elaborated-type-specifier in a local class member function's
  parameter list (`void g(struct Q *);`) declares `Q` in the enclosing
  block scope (WP-2506, [basic.scope.pdecl]/7.2), so the later
  block-scope definition redeclares it: one redeclaration chain, and
  `a.g(&q)` type-checks.
- `clone_with_children` copies a `LambdaExpr` (WP-2507, spec/ast.md):
  the copy gets its own lambda record (a new capture-initializer list)
  and shares the closure type, call operator and body; it returned
  `None`, so a rebuilt expression holding a lambda was not copied.

- Five expression shapes that had no written extent for tooling clients
  now have clang's (WP-2460..WP-2464, spec/ast.md §21): an implicit
  `this->operator T*` in a class template ends at the conversion type's
  last token; a member named by a dependent using-declarator (`using
  T::f;` then `f()`) begins at its name; `&B::f` of an overloaded member
  and a static member template's specialization through an implicit
  `this` (`s<0>`, `B::s<1>`) begin at the qualifier; an array `new`'s
  parenthesized initialization (`new int[2](1, 2)`) begins at its `(`;
  and `&this->sf<int>` ends at its `>`. `cargo xtask extents` compares
  them all with clang 19. No node, image or snapshot change.
- Parameter attributes follow clang across declarations and templates
  (WP-2476): a redeclaration's parameter inherits the previous
  declaration's `nonnull`, `annotate`, `carries_dependency` and Swift ABI
  attributes (`lifetimebound` too from clang 22), shown `Inherited` by
  `-fdump-ast`, so a definition gets a prior declaration's `nonnull` and
  `llvm.var.annotation`; a call's `-fsanitize=nonnull-attribute` check,
  `maybe_undef` freeze and `noescape` read the declaration the call
  names, not every redeclaration; in C++ declarations that differ in a
  parameter's `noescape` are `conflicting types` (C forms the composite
  type); a template's parameter attributes are all instantiated (only the
  Swift ABI ones were), with a dependent `align_value(N)` checked at
  instantiation (a substitution failure when not a power of two); the
  parameters of a function type inside a declarator have their attributes
  checked; `aligned(N)` on a parameter aligns its storage; `align_value`
  on a non-static data member is ignored with a warning, as clang, instead
  of accepted.
- Parse cost that grew faster than the input in shapes tooling clients
  meet (WP-2478): a run of labels and of case labels (the label and
  case-value searches are hashed, the case-range overlap checks
  binary-search), an `else if` chain (the lookahead memo stamp hashed
  every open scope and every lookup and every `return` walked all of
  them: the scope stack now keeps a revision and a walk index that skips
  empty block scopes), nested classes (a class-head name that cannot be
  qualified is no longer looked up through every enclosing class, and the
  [temp.local]/7 search no longer rescans the scopes below each class
  scope). All now scale linearly; 100 000 labels parse in 0.08 s instead
  of 5.9 s.
- A designated initializer list nested N deep in a template keeps N + 1
  written lists, not (N + 1)(N + 2)/2: the written forms of the inner
  lists are shared (WP-2478).
- Under `-fclang-compat=22`, a class nested in a local class or in an
  unnamed class prints in a canonical diagnostic, `__PRETTY_FUNCTION__`
  and a failed requirement as clang 22 prints it: with its enclosing
  function and parameter types (`store<n::f(int, ...)::Local::In>`) and
  `O::(unnamed struct)::In`; clang 19's form skips an unnamed enclosing
  class (`O::In`). A closure in a failed `static_assert` requirement
  prints `(lambda at file:line:col)` under both releases (WP-2545).
- A `_` member of an anonymous union or anonymous struct is no longer
  marked name-independent ([basic.scope.scope]/5); an ambiguous use of it
  keeps clang's placeholder wording (WP-2477).
- The attributes of an explicit instantiation (WP-2541): the
  decl-specifier ones are merged onto the specialization as clang merges
  them, so `template __attribute__((weak)) void f<long>(long);` defines
  a `weak` function, `extern template __attribute__((weak)) ...`
  declares it `extern_weak`, a `weak` variable instantiation is `weak`,
  and `deprecated` warns at the uses; one after the declarator is
  dropped, as clang drops it. A standard attribute before the
  decl-specifiers, or after the class-key of a class's explicit
  instantiation, is "an attribute list cannot appear here". A `weak` (or
  other interposable) function definition is no longer inferred
  `nounwind` (clang `TryMarkNoThrow`).
- A user-defined literal's call, and an expression it begins, begin at
  the literal's token rather than at its suffix; a concatenated string
  literal's call ends at its last piece (WP-2543).
- `#embed` data has a place in the unit (WP-2544): its scratch buffer is
  an expansion of the directive, so a diagnostic in the embedded data
  points at the `#embed` line as clang's does, and tooling clients can
  map every embedded token back to its directive.

- `EvalSession::variable_value` instantiates on demand a static data
  member's initializer that nothing instantiated (an in-class `constexpr`
  member of a class template specialization, an out-of-line `const` one),
  as spec/eval-session.md §4.1 says, instead of answering `NotAConstant`;
  it checks the calling thread's stack guard, and a later run that
  reaches an initializer it failed reports that failure as in any session
  (WP-2420).
- A `SessionRefused` for a unit with errors or a stopped one carries its
  diagnostics rendered as the driver printed them (`rendered`, and
  `SessionRefused::rendered()` for every case), text a client can use
  after `with_eval_session` returns, when the records' source manager is
  gone; the two variants are `#[non_exhaustive]` (WP-2332).
- A read of a `constexpr` variable whose initializer failed at a host
  call no longer reports a second error, "host call during speculative
  evaluation", from re-folding the initializer: in a translation unit and
  in a refused nested host call of an evaluation-session run (WP-2330,
  spec/host-calls.md §5).
- `__TIMESTAMP__` without a fixed epoch is the current file's
  modification time in local time (the C library's zone: `TZ`, else
  `/etc/localtime`), as clang spells it (`"Sun Nov 22 21:05:00 2026"`),
  instead of `??? ??? ?? ??:??:?? ????`; standard input has time 0, as in
  clang (WP-2331, spec/pp.md "Builtin macros").
- The declaration-extent table (`-fkiln-decl-extents`) gives every
  written declaration its own row (WP-2470, spec/ast.md §19.1): an
  explicit instantiation of a function template, a variable template, a
  member function or a static data member (`template void S<long>::m();`,
  `template void t(short);`) has one, and an `extern template`
  declaration and the later explicit instantiation definition, a
  repeated explicit or partial specialization declaration and a repeated
  opaque enumeration declaration no longer overwrite the earlier
  declaration's row: rows are keyed by declaration and ordinal
  (`DeclExtents::rows_of`). The written-reference table records every
  member name of an `offsetof` designator (WP-2471, §18.4): the names
  after a component that failed are `UNRESOLVED`, and a template's
  designator deferred to instantiation resolves the names into a type
  that is not dependent. PCH format 152, module image 81.
- An evaluation-session run on a thread other than the one that
  compiled the session checks that thread's stack guard (WP-2410,
  spec/eval-session.md §9): it failed "stack exhausted" at its first
  instantiation or nested evaluation, and every later run of the session
  with it. A stack exhausted by one run no longer stops the next.

- The written-reference table records a failed lookup as `UNRESOLVED`,
  not `DEPENDENT` (WP-2291, spec/ast.md §18.2): an undeclared identifier
  (also in a thread-safety attribute's argument), a member name after an
  invalid object expression, and in a template pattern a non-dependent
  name or a non-dependent call's callee whose lookup or resolution fails
  at the definition; the identifier-accounting test counts the arguments
  of attributes clang does not know as non-names, leaving nothing over
  in `tests/conformance` (WP-2290).
- A class template's friend function template definition with a default
  template argument, instantiated after the template was declared at
  namespace scope, is "default template argument not permitted on a
  friend template" ([temp.param]/12), as clang; kiln accepted it. And
  `va_arg` of a class that is not trivially copyable keeps its
  `VAArgExpr` but marks it erroneous while `-Wnon-pod-varargs` is an
  error, so a consumer walking the body sees it (WP-2362, WP-2363,
  spec/sema.md §5.12).

- An alias-declaration (or alias template) whose type-id is invalid
  declares nothing, as clang: later uses of its name are "unknown type
  name". An enum-base whose type is invalid gives the enumeration the
  underlying type `int`. Before, an enumeration whose base was such an
  alias kept the error type, and a constant expression building one of
  its values (`E{1}`) aborted the constant evaluator with an internal
  compiler error, a panic through the front-end library entry (WP-2173,
  WP-2141, spec/sema.md §1.2).
- Evaluation sessions record a class template specialization's
  instantiation (with its member classes and enumerations), an exception
  specification instantiated or computed outside the Oven's `noexcept`
  query, a cached constraint satisfaction and atomic constraint, and a
  default member initializer as units of their own (WP-2075,
  spec/eval-session.md §5.1): a run that reaches such work done by an
  earlier unit, through a different instantiation, a `noexcept`
  operator, another constrained template or constructor, or a
  reflection query, is charged its `nested_steps`/`nested_calls` and
  shown its diagnostics, as a fresh session's run is.
- A chain of N member calls (`x.f().f()...`, `p->f()->f()...`, by value
  with a destructor), subscripts or overloaded `<<` compiles in time
  linear in N, also when constant-evaluated or lowered with `-g`
  (WP-2201, reported by a downstream user): each call walked the chain
  below it to find where it begins, in sema, the Oven and codegen.
  `x.f()` repeated 20,000 times took 23.6 s at `-fsyntax-only`.
  Locations, diagnostics and dumps are unchanged.
- Evaluation sessions: a member function of a class template
  specialization instantiated by another function's instantiation and
  compiled later in the same run is now recorded with that
  instantiation (WP-2072, spec/eval-session.md §7), so a later run that
  calls it first is charged its nested work and replays its diagnostics,
  as a fresh session's run is.
- Constant pointers and references to two members of one union at the
  same offset with the same type (`&u.a` and `&u.b` of `union { int a;
  int b; } u`) are distinct (WP-2200, spec/ast.md §9.1 "Union paths"):
  as template arguments they are different arguments ([temp.type]/2.4),
  mangle as clang 22 does (`soiL_Z1uE_0E`), print as the member they
  name and substitute as it (a read of the inactive one is diagnosed);
  this holds through nested unions, array members, `void *` round trips,
  pointers formed in a constant evaluation and pointers held by a class
  value. A pointer that enters no union costs nothing more. PCH format
  141, module image 74, carried-constants section version 5. Reported
  by a downstream user.
- Evaluation sessions key the diagnostics a reflection query records by
  the content of its operands, not by their addresses (WP-2074,
  spec/eval-session.md §7): a `substitute` over a vector a run built, a
  `define_static_string` or a filtered `members_of` replays its
  warnings in a later run that builds the same content elsewhere, and a
  run that builds other content at the same address no longer gets the
  earlier run's warnings. The spec lists every key and cache a run
  reads or fills and why none holds an address. No change without a
  session.
- A function given a reflection of an automatic variable (`f(^^x)`) and
  reading it with `extract` or `constant_of` is no longer memoized by the
  reflection's bits (WP-2074): a second call after `x` changed returned
  the first call's value, in any constant evaluation and across the runs
  of an evaluation session.
- `std::meta::extract` and `constant_of` of a structured binding
  introduced in the running constant evaluation (`auto [a, b] = P{1, 2};
  extract<int>(^^a)`, a reference or tuple-like decomposition too), and
  `constant_of` of a local variable or parameter of a live frame, are
  constants, read as the frame holds them, also in a function the
  reflection was passed to (WP-2161, [meta.reflection.extract]): they
  failed with "the value of 'a' is not usable in a constant expression".
- A parenthesised call of `std::min` or `std::max` read for its value,
  `1ull << (std::min((size_t)31, n))`, no longer stops the Oven with an
  internal error ("expected a call, found ParenExpr") (WP-2061): the
  native fast path looked through the parentheses for the arguments and
  then expected a bare call. Reduced from LLVM 19.
- An imported template's dependent operator expression under
  `-fkiln-bmi-image` (WP-2021): the declaration image did not carry the
  operator functions the template's definition found, so the importer's
  instantiation looked the operator up again and saw the module's
  operators declared after the definition (choosing a later, better
  `operator-`, or accepting an operator the definition could not see).
  The image now carries the set (`IMAGE_VERSION` 56).
- The attributes of an enumerator and of a lambda's call operator are
  now checked against them as any declaration's (WP-2022): kiln attached
  them as written, so an attribute that does not apply there was kept
  without a diagnostic (`nodiscard`, `alignas`, `enable_if` or
  `noreturn` on an enumerator; `nonnull` naming the implicit object
  parameter or out of bounds, `alloc_size` on a deduced return type,
  `tls_model`, an unknown `visibility` on a call operator), as clang
  reports them. A deduction guide's pushed `#pragma clang attribute`
  attributes are checked too.
- An array new-expression with a bound known only at run time as the
  operand of an assignment, a conditional or a comma (`p = new S[n];`
  with `S` a class with a `constexpr` constructor) no longer crashes the
  -Winteger-overflow check, which evaluated the element constructor as
  an expression of its own; the check now stops at such a new as clang
  does, so overflows in its initializer no longer warn (reduced from
  LLVM 19, WP-2060).
- An instantiated access to a member of an anonymous union or struct
  (`ct->a` in a function template, `ct` a pointer parameter) now keeps
  the lvalue-to-rvalue conversion of the pointer and the derived-to-base
  cast of the object, as clang's AST does; kiln dropped them, which
  tooling clients read and the constant evaluator crashed on (a
  bit-field assignment `t->a = ct->a`; reduced from LLVM 19, WP-2060).

- An ordinary unqualified call whose function only argument-dependent
  lookup found (a hidden friend, a function or function template of an
  associated namespace, an ADL-only template-id) now carries the `adl`
  flag on its `CallExpr`, dumped `adl` as clang's `IsADLCandidate`; kiln
  set it only on operator calls and structured-binding `get` calls, so
  tooling clients reading the flag missed these calls. Codegen, constant
  evaluation and diagnostics are unchanged (WP-1928).
- The arguments of an attribute clang knows but kiln does not interpret
  are now parsed and counted as clang does, from a table generated from
  clang 19 and 22 (`scripts/gen-attr-args.py`,
  `docs/status/attr-args.tsv`): `__attribute__((cold(1)))`,
  `[[gnu::used(1)]]`, `alloc_size(1, 2, 3)` and about 200 others are now
  clang's "'x' attribute takes no arguments" (or "takes one argument",
  "requires exactly N arguments", "takes at least / no more than N")
  error, a non-string at a string position, a pack expansion and a
  missing `)` are clang's errors, and the attribute is dropped; kiln
  skipped these clauses as balanced tokens and accepted them (WP-1879).
- An attribute whose argument is invalid (`cold(undeclared)`) is now
  dropped with that error alone, while one whose argument recovered
  (`leaf(f())`, `f` undeclared) is still checked; `visibility`,
  `type_visibility` and `pcs` take a leading identifier and say
  "attribute requires a string" as clang does; every GNU attribute before
  a free-standing `struct` (unknown ones, clang 19's `gcc_struct`, a
  wrong count) is the "place it after struct" warning; clang 22's
  `nvptx_kernel` argument is parsed as an expression (WP-1880..1883). PCH
  snapshot format 117.

- The "expression evaluates to 'L == R'" note of a failed `static_assert`
  evaluates the operands manifestly constant-evaluated, as the condition
  was, so `if consteval` and `std::is_constant_evaluated()` take the same
  branch there (`'1001 == 5'`, not `'1 == 5'`); so do the unsatisfied
  constraint notes that print operand values or pick the false operands
  of a `&&` (WP-1943).
- A failed constant evaluation that computes `a + 4` over `int a[3]`
  before a one-past-the-end read is reported at the pointer arithmetic,
  the first operation that is not constant ([expr.add]/4); clang reports
  the later read. Recorded in docs/status/deviations.md (WP-1944).
- The "exceeded maximum depth" note of a member call (`r.get()`,
  `p->get()`) or an overloaded operator call (`a + b`, `a == b`) is at the
  member name or the operator, as clang puts it, and so is the "non-constexpr
  function"/"undefined function" note of an overloaded operator call;
  kiln put them at the call's first token (WP-1942).
- An address space written over a template parameter or a dependent
  `address_space(N)` type (`T __attribute__((address_space(1)))`) whose
  substituted type is already in another space is now clang's
  "conflicting address space qualifiers are provided between types"
  error at the type as written (an alias template's at its `using`), and
  a substitution failure in SFINAE; kiln silently replaced the space
  (WP-1914).
- Under a file-scope `#pragma STDC FENV_ROUND`, a constructor's member,
  base and delegating initializers are now emitted under the FP state
  they were written in, and a default member initializer under its own,
  as clang does: kiln used the command line's rounding there, so their
  constrained operations carried `round.tonearest` (WP-1904). PCH
  snapshot format 114.
- A default argument is now emitted under the FP pragma state it was
  written in (an in-class member's, an inherited one's and a template's
  included), as clang does: kiln used the calling function's, so under
  `#pragma STDC FENV_ROUND` its constrained operations carried the
  caller's rounding (WP-1919).
- Under kiln's C++26 default fill, an aggregate local whose initializer
  writes every byte (no padding, every member given, defaulted or
  value-initialized: `Agg h{.b = y}`) no longer gets a redundant
  `llvm.memset` before it, so its IR is clang 22's; padded types, unions,
  constructors and a written `-ftrivial-auto-var-init=zero` keep the fill
  (WP-1921).
- A module interface with blocks or initializers under a floating-point
  pragma (`FENV_ROUND`, `#pragma clang fp`) is now imported from its
  declaration image: the image declined those declarations and the
  importer replayed the module (WP-1923). Image format 52.
- `C::C<args>` and `C::C` after a non-dependent qualifier naming the
  class `C` (`L::mapping<int>::mapping<long> *p`) are now clang's
  "qualified reference to 'mapping' is a constructor name rather than a
  template name" error, and with a preceding `typename` or `template`
  its -Winjected-class-name warning, as for a dependent qualifier; a
  base-specifier, a mem-initializer and a class-key still name the class
  (WP-1903).
- Diagnostic wording, order and dumps (WP-1906: WP-1809, WP-1816, WP-1822,
  WP-1844, WP-1848, WP-1849, WP-1850, WP-1851, WP-1854, WP-1860), now as
  clang 22: `-Woverriding-option` warnings for the FP flags; the
  `-Wundef-prefix=` warning; typed value arguments in instantiation notes
  (`dep<2UL>`); the "attribute declaration must precede definition"
  warning before redefinition errors; "expected function body after
  function declarator" at `-std=c++98`; unknown-attribute warnings after
  the attribute list's syntax errors, and clang's wording for a missing
  attribute token; "in instantiation of requirement here" notes; the
  narrowing note for a deduced array bound; vtable-dump method names of
  class template specializations (`void A<int>::f(T) [T = int]`); and
  `MustTailAttr`, `NoMergeAttr` and written explicit-specialization
  arguments in the AST dump.
- Builtin required-feature expressions (WP-1841): the NEON, ACLE and x86
  builtin checks now use clang's evaluator (`|` loosest, then `,`,
  parentheses group), shared with SVE and SME, so
  `__builtin_ia32_vpmadd52huq128` (`avx512ifma,avx512vl|avxifma`) and
  similar builtins are accepted with only `avxifma`; they were rejected.
- `[[deprecated()]]` and `[[nodiscard()]]`, an empty argument clause on a
  standard attribute that takes an optional one, were accepted (WP-1852);
  they are now clang's error "parentheses must be omitted if 'x'
  attribute's argument list is empty" and the attribute is dropped. The
  no-argument check ("attribute 'x' cannot have an argument list") now
  covers the `__x__` spellings (`[[__noreturn__()]]`) and
  `[[clang::fallthrough()]]` too, and in C only the attributes C has. As
  in clang, the clause is parsed first, so an invalid one reports only its
  own error (`[[deprecated(x)]]` is "expected string literal as argument
  of 'deprecated' attribute", not an undeclared `x`).
- The arguments of an `__attribute__` clang's parser does not know are
  parsed by clang's unknown-attribute rule even when kiln has its own
  table for the name (WP-1853): `__attribute__((nodiscard(x)))` and, at
  `-fclang-compat=19`, `gcc_struct(x)` / `coro_await_elidable(x)` are only
  "unknown attribute" warnings, no longer "use of undeclared identifier".
  Conversely an attribute clang knows for another target (`long_call`,
  `signal`, `dllimport`) has its arguments parsed as expressions, as
  clang does.
- The non-`constexpr` reference case of P2686R5 (a local reference to an
  automatic object, `int& r = x;`, constant-initialized by the C++26 text,
  so `std::is_constant_evaluated()` would be true in its initializer) is
  now a recorded deliberate deviation (WP-1830): kiln keeps clang's and
  GCC's run-time behaviour, pinned by run tests against both.
- A calling convention written as the target's default (WP-1858):
  `__attribute__((sysv_abi))` or `cdecl` on x86-64, `cdecl` on AArch64,
  and an ignored convention that warns and becomes the default, now count
  as explicit, as in clang: `ms_abi void f(); sysv_abi void f();` is the
  "function declared 'cdecl' here was previously declared 'ms_abi'"
  error (it was accepted), a second convention on the same declaration
  conflicts with it, and the type prints as written
  (`'void () __attribute__((sysv_abi))'`). The type stays the type
  without the convention.
- Swift parameter ABIs in template argument deduction (WP-1857):
  deduction ignores them, as clang does, and the checks that follow
  reject the same programs as clang; now with clang's notes: "could not
  match" for an address whose specialization does not match (it was
  "candidate function template"), explicit arguments checked against
  each parameter's ABI before deduction (`h2<int>` with a
  `swift_context` `T`), at `-fclang-compat=22` "could not match" for a
  declaration or an address whose specialization fails only on its
  ABIs (clang 19's substitution failure at level 19), and a
  specialization already formed invalid noted without a reason.
- Qualified injected-class-names after `typename` or `template` (WP-1889):
  in `typename T::template X<A>` or `typename T::X` where `T` is the class
  `X` itself, the name is the constructor's ([class.qual]/2). As clang
  does, kiln now takes the template or type with a
  `-Winjected-class-name` warning, and fails the substitution in a SFINAE
  context. Since 1.3.0 kiln had taken the template silently, so libc++'s
  `std::mdspan` did not reject a layout mapping passed as its layout
  policy (libc++ 22 `mdspan/mapping.verify.cpp` failed; it passes again).
  The other libc++ 22 test that is new at 1.3.0,
  `is_within_lifetime.compile.pass.cpp`, comes from a recorded deviation:
  kiln follows P4101R1 there, where clang 22 applies the older rule (a
  default template argument may point to an escalated immediate function;
  GCC 16.1 agrees with kiln). That test stays failing; see
  docs/status/deviations.md.
- xtask test: crash fixtures no longer flake under hosted-runner load
  (WP-1888). Test and oracle binaries run with core dumps off, so a
  crashing program is reported as a signal and not as a timeout. The
  fixtures that test the timeout itself have their own directory and keep
  the short timeout.
- Structured bindings as constant template arguments (WP-1829, CWG 3135):
  a tuple-like binding of static storage duration whose `get` returns a
  prvalue names a variable, not a temporary, so `tm<b>` for
  `template<int& R>` and `tp<&b>` for `template<int* P>` are now
  accepted ([temp.arg.nontype]/6) and mangle as the variable
  (`_Z2tmIL_Z1bEEiv`, as GCC 16.1 has it); they were "reference to
  temporary object is not allowed in a template argument" errors.
  clang 22 rejects them (a documented deviation).
- FP state of implicit members and after `float_control(pop)` (WP-1808):
  an implicit or defaulted member, a defaulted comparison or an
  inheriting constructor now takes the FP state at its declaration, as
  clang does, so one declared where a file-scope `FENV_ACCESS ON` /
  `FENV_ROUND` pragma leaves the state unconstrained is no longer
  `strictfp`, and the calls inside a built body are not `strictfp` call
  sites. A `#pragma float_control(pop)` back to a state without an eval
  method now gives `source` instead of the `-ffp-eval-method=` value,
  matching clang 22 and 19.
- Emission order of imported `used` functions (WP-1832): an inline
  function with GNU `used` that an importer reaches only through the
  body of an imported function it odr-uses is now defined where clang 22
  and 19 define it (before the declaration that odr-used the function,
  in the order the module file stores that body; at its first reference
  for a callee's body, an initializer or a lambda body), in-process and
  from kind-1, kind-2 and declaration-image module files. Before, it came
  at the end of the unit. A body the module file does not carry (a
  non-inline function's) is still not read, a documented deviation.
  PCH snapshot format 103.
- An x86 `interrupt` handler whose frame parameter points to a class
  never defined now compiles (WP-1833): its `byval` is `i8`, as for
  `void *`. clang emits an opaque struct type there, which LLVM's
  verifier rejects (a documented deviation).
- A parameter qualified with an address space in a function type inside
  another declarator, a typedef or a member alias of a template (`using t
  = void (*)(T);` with `T = int __attribute__((address_space(1)))`, a
  function template's parameter or trailing return type) was accepted
  (WP-1823). It is now checked again at substitution, at the parameter,
  as clang does: an error with the instantiation note, or a substitution
  failure, so `requires { f<X>(nullptr); }` is no longer satisfied. A
  parameter declared as an array of address-space-qualified elements
  (`void f(int __attribute__((address_space(1))) a[2])`) is rejected too,
  in a template or not.
- The Swift parameter ABIs of a function template's own type and of a
  function type in its trailing return type were not checked again after
  substitution, so an empty pack leaving a `swift_error_result` without
  its `swift_context` was accepted (`g3<>(nullptr)`) and satisfied a
  requirement (WP-1839). The order, convention and nested parameter
  types are now re-checked for every substituted function type, and a
  member alias's and a variable template's errors are reported at the
  first type-specifier of the type, past a leading attribute or
  cv-qualifier, as clang does.
- A calling-convention attribute (`preserve_most`, `swiftcall`, ...) on an
  explicit specialization of a function template drew a stray "only
  applies to functions and methods" warning, a specialization naming a
  different convention than the template's was accepted, one adding or
  dropping `no_caller_saved_registers` matched the template, and an
  explicit specialization of a member function with a convention
  (`template <> void A<int>::g() {}` for `__attribute__((preserve_most))
  void g();`) was rejected as an exception-specification mismatch
  (WP-1843). The written function type attributes are now part of the
  matched type; the template's (member's) convention is adopted for the
  match and a different written one is "function declared 'X' here was
  previously declared ...", as clang.
- `-fmodule-header` with inputs that are not headers (WP-1801): a source
  is now preprocessed, to `-o` or standard output, as clang's driver does,
  instead of the "--precompile requires a module interface or partition
  unit" error; a module unit is precompiled only under `--precompile` (or
  `-fclang-compat=19`), a `.i`, `.s`, object or module file is an unused
  input, and the `-c`, `-S`, `-fsyntax-only` and `-fmodule-output` it
  leaves unused are warned about. `-E` and `-fsyntax-only` now win over
  `-c`, `-S` and `-emit-llvm` wherever they are written (`-E -c` compiled
  an object), and a lone header-unit `-x` input writes its module file to
  `-o`.
- A `static_assert` or constant initializer in a lambda body reading an
  enclosing `constexpr` variable whose value points to or refers to an
  automatic object (`constexpr const int *p = &b;` of a structured
  binding `b`, a reference to a local, a binding of a reference to a
  local) was accepted (WP-1831). Such a value is not
  constexpr-representable in the lambda body (another function parameter
  scope, P2686R5 [expr.const.init], the working draft's own
  `[&] { static_assert(a.r != nullptr); }` example), so the read is now
  "initializer of 'p' is not a constant expression", by-reference and
  by-copy captures alike; the same name in its own function, a nested
  block, an unevaluated operand and the run-time read through the capture
  are unchanged. PCH snapshot format 99.
- `__arm_new("za")` / `__arm_new("zt0")` (WP-1826): `"aarch64_new_za"` /
  `"aarch64_new_zt0"` are now attributes of the function's definition
  only, not also of its declarations and of the calls to it, as clang 22
  and 19 emit them.
- RTTI names of unit-local types (WP-1818): re-checked on both Linux
  targets. Under libc++ the `_ZTS` strings are clang 22's and 19's
  exactly (no `*` marker; new IR and two-unit run tests); under libstdc++
  kiln keeps GCC's `*` marker on purpose (WP-1651, a listed deviation),
  without which libstdc++ compares two units' same-named unit-local types
  equal.

- `constinit` added by a redeclaration after the variable was
  initialized (`int c = 1; extern constinit int c;`) is rejected with
  clang's "'constinit' specifier added after initialization of variable"
  and a note at the initializing declaration (WP-1834,
  [dcl.constinit]/1); it was accepted.
- A member function redeclared outside its class by a declaration that
  is not a definition (`void S::f();`, `D::D() __attribute__((cold));`
  after `D::D() = default;`) is rejected with clang's "out-of-line
  declaration of a member must be a definition", an error by default
  [-Wout-of-line-declaration] (WP-1835, [class.mfct]); it was accepted.
  Explicit specializations and instantiations are not affected.
- "attribute declaration must precede definition" is also given on a
  redeclaration rejected as an `inline` declaration after a non-inline
  definition, a `constexpr` mismatch, or a variable redefinition or
  conflicting redeclaration, and the `[[noreturn]]` first-declaration
  error on the first two, as in clang; neither is given any more on a
  function declared `static` after a non-static one (WP-1840).
- SVE and SME intrinsics' immediate operands are checked in sema, as
  clang's `CheckSVEBuiltinFunctionCall` / `CheckSMEBuiltinFunctionCall`
  check them (WP-1792): every ImmCheck kind of clang's `arm_sve.td` /
  `arm_sme.td` (ranges, lane and tile numbers, shift amounts, extract
  indices, rotations, multiples of 2), from a table the generator builds
  out of clang-tblgen's own (clang 22's from `-fclang-compat=20`, clang
  19's below), and a non-constant immediate is an error under
  `-fsyntax-only` too; `svext_s8(a, b, 1000)` was accepted. A
  value-dependent immediate is checked at instantiation. An explicit
  instantiation or specialization of a function template whose type has
  `__arm_streaming` or a ZA/ZT0 state attribute matches the template (it
  was "does not refer to a function template").
- Each SVE and SME intrinsic needs its own target features (WP-1793):
  clang's per-builtin feature expression (`sve2p1`, `sme2`, `i8mm`,
  `bf16`, `sme-f64f64`, ...) from `-march` or the caller's `target`
  attribute ("'f' needs target feature E"), where kiln required only `sve`
  or `sme`; and the streaming-mode rules ("builtin can only be called from
  a streaming function" / "... non-streaming function", clang 22's and
  clang 19's `VerifyRuntimeMode` evaluation) with the
  `-Wundefined-arm-za` / `-Wundefined-arm-zt0` state warnings.
- An attribute that a redeclaration adds after the definition of a
  function, variable, class or enumeration is now ignored with clang's
  "attribute declaration must precede definition" warning
  [-Wignored-attributes] and a note at the definition (WP-1807); it was
  merged silently. clang 22's exemptions apply (an attribute the
  definition already has, `alias`, C11 `_Noreturn`, the type attributes,
  and the standard-syntax `deprecated` / `nodiscard` / `maybe_unused`).
- An encoding prefix on an unevaluated string literal (`u8`, `u`, `U`,
  `L` on an attribute's string argument, a static_assert message or a
  language linkage) is only a warning before C++26 and in C, "encoding
  prefix 'u8' on an unevaluated string literal has no effect"
  [-Winvalid-unevaluated-string], as in clang (WP-1805); it was an error
  in every mode.
- The argument clause of an attribute clang does not know is skipped as
  balanced tokens in `[[...]]` and parsed as clang parses an unknown GNU
  attribute in `__attribute__` (WP-1836), so `[[clang::deprecated(u8"x")]]`
  is only "unknown attribute ignored" [-Wunknown-attributes]; it was an
  error, the arguments being checked as a known attribute's.
- `[[clang::warn_unused_result]]` is implemented (WP-1837): a discarded
  call, class or enumeration return, typedef return or temporary warns
  as for the other `warn_unused_result` spellings, with its message under
  `-fclang-compat=22`; it was ignored. In C it is an unknown attribute, as
  in clang. Every spelling now follows clang's order (callee first under
  22, type first under 19), names the return type unqualified and, under
  22, the spelling as written (`'gnu::warn_unused_result'`).
- GNU `const` or `pure` on a function returning `void` is ignored with
  clang's "'const' attribute on function returning 'void'; attribute
  ignored" warning [-Wignored-attributes] and dropped from the IR, and
  `pure` next to `const` is dropped with "'const' attribute imposes more
  restrictions; 'pure' attribute ignored" (WP-1838); the call kept
  `memory(none)` / `memory(read)`.
- The Swift parameter ABIs of an alias template's function type are
  checked again at instantiation, as in clang: a pack expansion that
  moves a `swift_indirect_result` off the front or leaves a
  `swift_error_result` without its `swift_context` is an error there
  (WP-1810); the parameter types are not checked again (`A<int>` with a
  `swift_context` on `T` was rejected).
- A calling convention written after a `*`, `&` or grouping `(`
  (`typedef int (__attribute__((swiftcall)) *fp)(int, void
  *__attribute__((swift_context)))`) applies after the function type's
  Swift parameter ABIs are checked, so they are rejected as in clang
  (WP-1827); one in the decl-specifiers reaches the function type through
  several pointers and arrays, a GNU attribute after a `&` appertains to
  the declarator, and GNU `noreturn` on a pointer to pointer or an array
  of function pointers no longer warns that it only applies to function
  types.
- The declaration image (`-fkiln-bmi-image`) carries variables with
  thread storage duration (WP-1824): `thread_local`, `__thread` and
  `_Thread_local` variables, static data members and block-scope
  statics, with their `tls_model`, where a module exporting one fell
  back to replaying its source. An importer reaches them through the
  same `_ZTW` wrappers and `_ZTH` initializers, with the same IR as a
  replay; a precompiled header's snapshot carries them too (tested).
- An importer that names an imported inline function with GNU `used`,
  an x86-64 `interrupt` handler among them, defines it `linkonce_odr` in
  `llvm.compiler.used` before the declaration that names it, with the
  `used` overloads of its name, as clang 22 and 19 do (WP-1825); it was
  only declared, without the handler's `x86_intrcc` convention.
- Programs whose importer builds a module from its declaration image
  (`-fkiln-bmi-image`) link again when an inline function names a
  constant static data member of an implicit class template
  specialization (`B<2>::v`); the member was left undefined since
  WP-1497 (WP-1817). An `alias` or `ifunc` declared in a named module is
  only declared in an importer (it was rejected there as an alias of an
  undefined symbol), and two `overloadable` `extern "C"` functions of one
  name overload instead of conflicting.
- The declaration image (`-fkiln-bmi-image`) carries every attribute
  kind (WP-1806): `code_model`, `interrupt`, `weak_import`, `alias`,
  `ifunc`, `cleanup`, `section`, `target`, `target_version`,
  `target_clones`, `annotate`, `callback`, the SME keywords, the xray,
  constructor/destructor priority and speculative-load-hardening
  attributes, Swift parameter ABIs in function types and the rest,
  where a module carrying one fell back to replaying its source. A unit
  test fails when a new attribute kind is neither carried nor exempted
  with a reason.
- Structured bindings and C++26 constexpr-referenceable objects
  (WP-1796, P2686R5, CWG 3135): a binding is referenceable and usable
  exactly as the member access or variable it denotes. A tuple-like
  binding whose `get` returns a prvalue names an object of type `Ti`
  (`const auto [a, b] = X{}; static_assert(b == 2);` with a constant
  `get` is accepted, `&b` is a constant at namespace scope and, at
  C++26, from a `constexpr` local of the same function), and a `const`
  class one is not usable. A `static` variable's initializer naming the
  automatic lifetime-extended temporary of a `constexpr` local reference
  or binding (`static constexpr const int* p = &r;`) is now rejected as
  clang 22 rejects it ("pointer to 'r' is not a constant expression").

- A block-scope `extern` function or variable declaration with an asm
  label (`extern int q(int) asm("qq");`) inside a template keeps its
  label in the instantiation; it was mangled as a local name (WP-1797).
- A program whose module exports an inline function with a local class
  now links (WP-1815): the module unit defines the local class's member
  functions (attached to the module, they are not inline) and its
  vtables even when it does not emit the function, and an importer's
  copy of the function names them, as clang does; the vtable is defined
  even when the module unit does not use it, which clang does not do.
- Value-dependent conditions in a template definition are no longer
  constant-evaluated (WP-1741).
- A constant-evaluation note about a pointer into a structured binding
  declaration's hidden variable names it as clang does (`'[x, y]'`, was
  `''`). `reflect_object` of a binding of a namespace-scope
  decomposition stays accepted, as the standard says; GCC 16.1 rejects
  it, a recorded deviation (WP-1783).
- A pointer to a bit-field member (`&C::b`) is an error, "address of
  bit-field requested", as clang (WP-1742).
- A failed constant-evaluation read of a `_BitInt` wider than 128 bits is
  noted at the operand's begin (`v[2]`: at `v`), and a wide lane's
  overflow or shift-count note names the vector type with its lanes, as
  clang (WP-1742). The alignment builtins' "requested alignment must be
  N or less" note names a typedef'd source type with its `aka`.
- In a constant expression, `p += s` and `p -= s` with a pointer `p` and a
  `_BitInt` `s` wider than 128 bits no longer compute a wrong pointer, and
  `reinterpret_cast<S>(s)` of such a `_BitInt` is not a constant
  expression (WP-1742).
- In a constant expression, a lane subscript (`v[i]`), an element
  access, `__builtin_convertvector`, `__builtin_shufflevector`, a
  reduction or an operator on a vector of `_BitInt` lanes wider than 128
  bits no longer crashes the compiler (WP-1742).
- A conditional operator with an `_Atomic` arithmetic operand (`b ? ai :
  1`) is accepted in C and C++; kiln reported "incompatible operand types
  ('int' and 'int')" (WP-1739).
- In C, the first operand of GNU `x ?: y` is converted to a value before
  it is shared, as clang does, so a volatile operand is read once
  (WP-1739).
- An alias template specialization naming an enumeration may qualify a
  name (`EA<int>::e`, [expr.prim.id.qual]/1); kiln left the expression
  erroneous without a diagnostic (WP-1739).
- Explicit instantiations and specializations that reported "not yet
  implemented" (WP-1740): `template struct S;` naming a class that is no
  member class of a class template specialization is "explicit
  instantiation of non-templated type", `template class A<int> *p;` and
  `template<> struct P q;` are diagnosed as clang does, and `template<>
  template void f();` is "expected '<' after 'template'".
- `template<class T> enum class N::E : int {}` with `N` a namespace is
  "enumeration cannot be a template" instead of being accepted
  (WP-1740).
- A `decltype(auto)` non-type template parameter deduced as an array or
  function type is adjusted to a pointer, and one-past-the-end pointer
  arguments (`A<arr + 4>`) are accepted and mangled (WP-1740).
- A constraint of a lambda nested in a generic lambda in a template, or
  of a member function of a local class there, is checked with every
  enclosing level's arguments instead of failing as dependent (WP-1740).
- Template instantiation no longer reports "not yet implemented:
  substitution into" an initialization kind (WP-1740): a parenthesized
  aggregate initialization whose aggregate has a default member
  initializer naming the function, or that has braced arguments
  (`D d(N)`, `B b({N, 1}, {N, 2})`), `T()` of a pointer to a variable
  length array, and an initialization that failed in the template's
  definition (`E e{N}` of an enumeration) are substituted, the last with
  no diagnostic beyond the definition's one.
- A conditional operator whose class-typed arms are a glvalue and a
  prvalue destroys the copy of the glvalue at the end of the
  full-expression when the result is not used to initialize an object;
  kiln never destroyed it (WP-1738).
- The "overload resolution with constraints is not supported yet" path
  is removed with the never-populated state behind it: constrained
  candidates of calls and operators were already resolved by
  [over.match.best.general]/2.6 (WP-1738; the PCH format is now 74).
- The "not yet implemented: this overloaded operator" and "this
  rewritten comparison" paths of template instantiation are removed:
  every operator call overload resolution forms is rebuilt, and a
  rewritten comparison always keeps its two written operands (WP-1738).
- A non-member `operator co_await` that cannot take the operand no longer
  turns a template coroutine's `co_await` into the "neither visible in
  the template definition nor found by argument-dependent lookup" error:
  only a viable best function is diagnosed, as in clang (WP-1738).
- A defaulted comparison first required inside a template's definition
  evaluates its body's immediate invocations (an undefined reference to
  the comparison category's consteval constructor before), and one first
  defined during a constant evaluation no longer stops kiln with an
  internal error (WP-1738).
- A member access naming a member function or typedef-name that
  redeclared a data member (or member function) as a different kind of
  entity names the valid member, as in clang, instead of reporting "this
  kind of overloaded member access is not supported yet"; other mixed
  sets are ambiguous references (WP-1738).
- The unreachable "unary operator ... is not supported yet" and
  "operator ... is not supported yet" paths of the built-in operators are
  removed (WP-1738).

- Every expression kind in a dependent signature mangles as clang's (WP-1736):
  `sizeof...` of a function parameter pack (`sZfp_`) and of a partially
  substituted pack (`sP`), a `decltype` qualifier, rewritten comparisons,
  designated initializers and expanded function parameter packs, which
  reported "cannot yet mangle expression type"; a `decltype` naming only
  non-dependent template parameters is its type (`i`), not `DT...E`; the
  kinds clang cannot mangle either give clang's errors.
- A member friend with a dependent qualifier in a local class of a
  function template is matched when the local class is instantiated
  instead of failing at its definition; `s->T::~S()` on a class object
  with a dependent `T` no longer reports "no member named '~S'";
  `T::template X<A>` naming a class template once instantiated and a
  block-scope `using T::operator+;` get clang's diagnostics instead of
  "not yet implemented"/"not supported yet" (WP-1737).
- `sizeof... T`, an attribute pack expansion `[[a...]]` and a
  mem-initializer pack expansion that initializes a member or names no
  pack are reported with clang's diagnostics instead of "not supported
  yet"; a capture pack naming a structured binding pack whose declaration
  failed no longer reports "not yet implemented" (WP-1733).
- An unnamed class template (`template<class U> struct { U u; };`) is
  reported as clang does, "cannot declare a class template with no name",
  and a class template containing one still instantiates; a concept
  declared in a class uses clang's wording (WP-1734).
- A friend function template redeclared with a different noexcept
  specifier naming its own template parameters is diagnosed once its
  class template is instantiated ([except.spec], [temp.over.link];
  WP-1734).
- Ill-formed initializations and conversions get clang's diagnostics
  instead of "not supported yet" (WP-1735): `T()` / `T(a, b)` of an
  array, reference or incomplete type, a reference initialized from
  several expressions or from `()` in a mem-initializer, a variable,
  default argument or conversion target of incomplete class type,
  static and C-style casts to an incomplete class, a variable-length
  array initialized by a braced list, an ambiguous initializer-list
  constructor, a defaulted assignment operator of a class with a
  reference or const member, and a variadic explicitly-defaulted special
  member. A nested designator into a member that is not an aggregate is
  an error (docs/status/deviations.md).

- `typeid`, a handler, or a throw of a pointer to a variable length
  array is an error, as in clang ("'typeid' of variably modified type",
  "cannot catch variably modified type"), instead of failing in code
  generation. The `type_info` of `__bf16` and the SVE types is emitted
  where it is used, as clang does, because the C++ runtime does not define
  it. A member call whose callee is wrapped in `__extension__`,
  `__builtin_choose_expr` or `_Generic`, and a lambda in an abbreviated
  function template's requires-clause or default argument, compile
  instead of failing in code generation or crashing constant evaluation.
  A template template parameter named without template arguments where
  no deduced class type may appear (`typeid(T)`, `sizeof(T)`, `T *p`) is
  an error in the template definition, as in clang (WP-1739).
- Constructs that reported "not supported yet" get clang's diagnostics
  (WP-1745): a member template named through member access, a namespace
  or template used as a value, a friend deduction guide, `__declspec`
  without `-fms-extensions`, a qualified mem-initializer naming no type,
  a using-declaration naming a destructor, `template` as an expression,
  a lambda after `delete`, a pointer to a reference member, a variably
  modified type parameter default, and the `matrix_type` and
  `riscv_rvv_vector_bits` attributes.
- A constructor defined through a typedef of its class (`T::S() {}`) and
  braced arguments to `__builtin_operator_new` / `__builtin_operator_delete`
  are accepted, as clang does (WP-1745).
- The `limit` and `clang::offset` parameters of a `__has_embed` inside
  `#if` are evaluated with the full `#if` rules (character literals,
  `uintmax_t` conversions, clang's diagnostics) instead of a reduced
  grammar that reported other forms as needing "the full evaluator"
  (WP-1744).

## [1.3.0] - 2026-11-20

A feature release with the fixes made since 1.2.1. New: an experimental
`kiln++` with the hod back end linked in (`kiln_hod/`, in-process
`-fkiln-backend=hod`); ODR metadata for linkers, `-fmason-metadata`
(section `.mason.meta`, definition hash scheme `kiln-odr-1`); GCC's C++
testsuite through `cargo xtask gxx-dg`, passing 88.8% of the decided cases
on both hosts; and the release gate as one resumable command,
`cargo xtask release-gate`, that writes a checked record. Some fixes
change behaviour on purpose, following the standard's text and, where
the text leaves room, GCC or clang 22: exposures of TU-local entities
are errors (WP-1677), a non-dependent `^^typename S::T` reflects the type
(WP-1673), iobj/xobj partial ordering accepts the calls both compilers
accept (WP-1670), and a constexpr local whose value points into itself
stays accepted at C++26 (WP-1680; docs/status/deviations.md). Nothing
in it changes what [docs/STABILITY.md](docs/STABILITY.md) promises. The
gate results are in
[docs/status/release-1.3.0.md](docs/status/release-1.3.0.md).

### Added

- `cargo xtask release-gate plan|run|control|import-x86|record|check`
  (WP-1219; docs/RELEASING.md, spec/harness.md "Release gate"): the
  release gate as one resumable command whose record page is written and
  checked by the command, not by hand. The hosted OSS rows are compared
  with the oss.md counts capped at the same run's clang control (WP-1718).

- Experimental: a `kiln++` with the hod back end linked in (WP-1703;
  `kiln_hod/`, a separate workspace, so the stock build and its lock are
  unchanged). With `-fkiln-backend=hod` it compiles objects in process
  instead of running a `hod` executable, with the same objects, answers
  and fallback (checked over `tests/codegen` and `tests/conformance`);
  `--version` names the built-in back end. `cargo xtask kiln-hod
  build|test|sweep`; CI job `kiln-hod`. `.mason.meta` keeps kiln's bytes
  through hod (WP-1561). A module without debug information now reaches
  hod without being printed and read back (WP-1704): the bridge copies
  it into hod's IR, and it is checked by comparing what it builds with
  what hod's text reader builds from the printed module (`cargo xtask
  kiln-hod bridge-eq`, `sweep --dual`); `KILN_HOD_BRIDGE=0` turns it off.
  Modules with debug information (`-g`) take the bridge too (WP-1707):
  DWARF nodes, locations and debug records are copied with the ids hod's
  reader gives them, checked the same way with and without `-g`;
  `KILN_HOD_BRIDGE_DEBUG=0` keeps them on the text path. Modules that
  need `opt` at `-O0` only for `alwaysinline` functions or call sites or
  for coroutines (most units that include standard-library headers) are
  now compiled in process too, as the external `hod` route compiles them
  (WP-1562); a module hod declines takes `opt` and `llc`, and
  `KILN_HOD_PREOPT=0` declines them all, for bisecting. The stock
  binary's behaviour is unchanged.

- `-fmason-metadata=all` names every vague definition row: its `name`
  is the symbol, so a linker can name a definition the optimizer deleted
  (WP-1586). The other levels are unchanged byte for byte.
  `scripts/mason/odr_corpus.py` builds the must-equal and must-differ
  corpus of definition hashes (`tests/mason/corpus/`, 51 cases) and its
  `manifest.tsv` for a linker's test lane
  ([spec/harness.md](spec/harness.md) "The O-13 corpus").

- `-fmason-metadata-system-unit` (WP-1619): with `-fmason-metadata`,
  marks every definition and type row of the unit's `.mason.meta` section
  as coming from a system header, for building a standard library such as
  libc++ and libc++abi from its sources, so the mortar linker treats those
  rows as it treats the library's own. Hashes, keys, the other flags and
  diagnostics are unchanged; a PCH or module file serves units with and
  without it.

- `cargo xtask gxx-dg` (WP-1443): GCC 16.1's C++ testsuite (`g++.dg`
  with `g++.dg/torture`, `c-c++-common`, `g++.old-deja`) through kiln++,
  with GCC and clang as oracles. It reads the `dg-` directives (errors and
  warnings by line, target and xfail selectors, `c++NN` standards as
  `g++-dg.exp` picks them) and sorts failures into crash, wrong-code,
  rejects-valid, accepts-invalid and wrong-line, each split by what clang
  does. The first triaged run is `docs/status/gxx-dg.md`: kiln passes
  47950 of 56766 cases. `scripts/fetch-gcc-tests.sh` fetches the C++ suites.
- `-fstack-clash-protection` and `-mstack-probe-size=` take effect
  (WP-1411): the function attributes and the `probe-stack` and
  `stack-probe-size` module flags are written as clang 19 writes them,
  and `-fno-stack-clash-protection` undoes it. The flag was accepted
  with no effect before.
- `-grecord-gcc-switches` and `-grecord-command-line`, with their
  `-gno-` forms, write the command line into the compile unit's debug
  info (WP-1411); the arguments are recorded as given.
- `-mtls-dialect=` follows clang (WP-1411): x86 accepts `gnu` and
  `gnu2`, where `gnu2` enables TLS descriptors, and AArch64 rejects the
  option.
- `-moutline` and `-mno-outline` turn LLVM's machine outliner on or off
  at `-O1` and above, as clang 19 (WP-1422); on x86-64 `-moutline` is
  clang's `-Woption-ignored` warning.
- `-ftls-model=global-dynamic|local-dynamic|initial-exec|local-exec`
  sets the TLS model of thread-local variables without a `tls_model`
  attribute (WP-1422); an invalid value is clang's error.
- `-ggnu-pubnames`, `-gno-gnu-pubnames`, `-gpubnames` and
  `-gno-pubnames` set the compile unit's name-table kind as clang 19
  does, and `-gsplit-dwarf` now gives GNU pubnames as clang's (WP-1422).
  `-gpubnames` and `-ggnu-pubnames` were rejected before.
- `-mlarge-data-threshold=` is accepted on x86-64 (WP-1419): with
  `-mcmodel=medium` or `large` it sets the `Large Data Threshold` module
  flag, with another model it is clang's
  `-Wunused-command-line-argument` warning, and on AArch64 it is an
  unsupported option, as in clang.
- `-fmerge-all-constants` and `-fno-merge-all-constants` are accepted
  (WP-1417). They have no effect: a constant `const` local array or
  class is still copied to the stack, where clang makes it a static.
- Every AArch64 NEON and fp16 builtin that kiln's `arm_neon.h` and
  `arm_fp16.h` reach now compiles, lowered as clang 19 lowers it
  (WP-1421). These are the multi-register and lane loads and stores,
  the compares, the scalar and saturating forms, the conversions, the
  SHA3/SHA512/SM crypto builtins and `vldap1`/`vstl1`. Before, 628
  builtins stopped at "not supported yet". In a census of one call per
  intrinsic, the count that compile went from 3094 to 4426 of 4884
  (docs/status/neon-builtins.md). `__has_builtin` now answers 1 for
  them.
- The GNU unwinder builtins, in C and C++ (WP-1428):
  `__builtin_dwarf_cfa`, `__builtin_unwind_init`, `__builtin_eh_return`,
  `__builtin_eh_return_data_regno` (a constant expression),
  `__builtin_dwarf_sp_column`, `__builtin_extend_pointer` and, on
  AArch64, `__builtin_sponentry`, lowered as clang lowers them. They were
  undeclared identifiers before.
- The AArch64 SME keyword attributes (WP-1426): `__arm_streaming`,
  `__arm_streaming_compatible`, `__arm_in`, `__arm_out`, `__arm_inout`,
  `__arm_preserves`, `__arm_locally_streaming`, `__arm_new` and, at
  `-fclang-compat=20` and later, `__arm_agnostic`. The type keywords are
  part of the function type (conversions, redeclarations, overriders,
  clang 20 mangling), every keyword gets clang 19's IR attributes and
  diagnostics, and SVE types may be used in a streaming function with
  `sme`. The SME intrinsics of `<arm_sme.h>` are not provided yet.
- clang's `-Wgcc-compat` warning for a GNU attribute GCC knows written
  after the declarator of a function definition (WP-1426).
- More debug info under `-g`, matching clang 19 (WP-1445): structured
  bindings are debugger variables (clang's `DIExpression` on the
  decomposed object), a variable-length array gets its variable and a
  `DISubrange` counted by `__vla_exprN`, labels get `DILabel` and
  `#dbg_label`, and the generated initializer functions
  (`__cxx_global_var_init*`, `_GLOBAL__sub_I_*`,
  `__cxx_global_array_dtor`, `__tls_init`) get artificial subprograms,
  so a breakpoint in a dynamic initializer works.
- The link-mode options `-nodefaultlibs`, `-nostartfiles`, `-nolibc`,
  `-nostdlib++`, `-static-pie`, `-static-libgcc`, `-static-libstdc++`,
  `-shared-libgcc`, `-r`, `-z <arg>`, `-u <sym>` and `-T <script>` are
  accepted by `kiln` and `kiln++` and reach the link step as in clang, in
  command-line order (WP-1453); they were unknown arguments before (found
  building ICU4C, which links a library with `-nodefaultlibs -nostdlib
  -shared`). A compile-only run warns about them as clang does.
- `-fcontracts` and `-fno-contracts`, as in GCC 16.1 (WP-1463):
  contracts (`pre`, `post`, `__cpp_contracts`) before C++26, or none at
  C++26. With libstdc++, either flag also links `libstdc++exp` (the
  default `handle_contract_violation` of libstdc++ 16) when the GCC
  installation has it, as `g++` does. GCC's
  `-fcontracts-client-check=none` and `-fcontracts-definition-check=on`
  are accepted; its other contract options are diagnosed as unsupported.
- `-fshort-enums` and `-fno-short-enums` (WP-1461): every enumeration
  without a fixed underlying type takes the smallest type that holds its
  values, as with `__attribute__((packed))`, in C and C++, as GCC and
  clang (`-fshort-enums` was rejected before).
- `-fno-kiln-debug-source-checksum` (WP-1488): under `-g`, no source
  file's MD5 checksum goes into the DWARF 5 line table, so an edit that
  moves no line (a comment in a header) leaves the objects byte-identical
  for incremental links with mortar; a debugger can then no longer detect
  a stale source. The default, `-fkiln-debug-source-checksum`, is unchanged.
- GCC's `__builtin_is_corresponding_member` and
  `__builtin_is_pointer_interconvertible_with_class` (WP-1472), so
  libstdc++'s `std::is_corresponding_member`,
  `std::is_pointer_interconvertible_with_class` and their feature-test
  macros are available, in constant expressions and at run time. They
  share one common-initial-sequence rule with `__is_layout_compatible`,
  which now also accepts members that are both `[[no_unique_address]]`
  (CWG2759, as GCC; clang answers false).
- GCC 16.1's contract flags (WP-1485): `-fcontracts-client-check=none|pre|all`
  makes the caller check the preconditions (and with `all` the
  postconditions) of each function it calls directly, and
  `-fcontracts-definition-check=off` drops a function's own checks of its
  preconditions and postconditions; `contract_assert` is unaffected
  ([spec/contracts.md](spec/contracts.md) §6.1). No ABI change.
- `-fcheck-new`, `-faligned-new[=N]`, `-fno-aligned-new` and
  `-fnew-alignment=N` (WP-1485), as clang and GCC: a null check after
  each allocation, and the threshold above which `new` calls the
  aligned allocation functions. The default output is unchanged.
- GCC's `__builtin_exit`, `__builtin__Exit` and `__builtin__exit` (WP-1485),
  calls of the library functions; never constant expressions.
- The [meta.syn] metafunctions `std::meta::is_applicable_type`,
  `is_nothrow_applicable_type` and `apply_result` (WP-1505, P1317), for a
  callable type and a tuple-like type
  ([spec/reflection-traits.md](spec/reflection-traits.md) §1.4).
- `-fmason-metadata[=min|default|detail|all]` and `-fno-mason-metadata`
  (WP-1557; kiln only, off by default): each object gets a `.mason.meta`
  section of metadata for the mortar linker's link-time checks, today a
  summary of the translation unit's ABI-affecting options. Other linkers
  drop the section; output without the flag is unchanged
  ([spec/codegen.md](spec/codegen.md) §5.5).
- `-fmason-metadata` (from level `default` up) also records the type of
  every external function and variable an object defines or uses, so the
  mortar linker can check at link time that the objects agree on it
  (WP-1564); a C-linkage entity's type is written in one canonical form
  that a C object and a C++ object share (WP-1565, after mortar's rulings:
  `int` and `unsigned int` alike, no record for C++ functions renamed by
  an asm label, C++ function types as hashes only at `default`), and
  `abi.stdlib-abi` now lists libc++'s layout-changing ABI switches
  ([spec/codegen.md](spec/codegen.md) §5.5).
- `-fmason-metadata` (from level `default` up, C++) also records a hash
  of the layout of every class an object uses (size, alignment, bases,
  members, virtual functions), so the mortar linker can report two
  objects that disagree on a class's layout (WP-1566), and of every
  enumeration an object refers to (underlying type, enumerators and
  their values; WP-1576); classes and enumerations that are local to one
  translation unit get no record. At `detail` and `all` it also records
  each class's and enumeration's members, bases, vtable slots and
  enumerators, so the linker can name the first difference (WP-1576).
  A C-linkage type no longer keeps the outer bound of an array behind a
  pointer, so `int (*)[]` and `int (*)[4]`, which C treats as
  compatible, are not reported as a mismatch (WP-1576)
  ([spec/codegen.md](spec/codegen.md) §5.5).
- `-fmason-metadata` (every level, C++) also records a row for each
  definition that may appear in several objects and that the object
  defines (inline functions and variables, template instantiations,
  explicit specializations), with a hash of its type for now, so the
  mortar linker can report an explicit specialization declared after an
  implicit instantiation elsewhere; `scripts/mason/odr_oracle.py` checks
  such objects without the linker. The unit summary names the layout
  hash scheme in `odr.layout-scheme`; `odr.scheme` now names the
  definition hash. A C-linkage function whose type has a variable array
  bound no longer gets a declaration record, and at `detail` a member of
  unnamed class type records how many entries describe it (WP-1581)
  ([spec/codegen.md](spec/codegen.md) §5.5). The hash now covers the
  whole definition: its declaration, body, constructor initializers,
  initializers of variables (as written, never their value), default
  arguments and default member initializers where they are used, and
  `new`, `delete`, `throw` and traits (WP-1582, WP-1583), lambdas
  (numbered inside the enclosing definition, with their captures, call
  operator and body), local classes and enumerations, coroutines,
  statement expressions, `asm`, label addresses, `_Generic`,
  `__builtin_choose_expr`, `offsetof` and the GNU vector and atomic
  forms (WP-1584; scheme `kiln-odr-1.d3`). A closure's call operator row
  is the closure's hash inside its enclosing definition; a function with
  a lambda in its signature, and the member functions of a local class,
  get no row. A function template specialization the definition names
  is hashed by its template, signature and template arguments rather
  than by its symbol, so two units that spell an equivalent signature
  differently agree (fmt's tests); the definition's default arguments,
  `aligned`, `noreturn`, `target`, `target_version`, `indeterminate` and
  `[[assume]]` are hashed; abi tags, visibility and
  `exclude_from_explicit_instantiation` of the entities a definition
  names are not, so a library built with its hiding macros empty
  agrees with its users; a row that uses an internal-linkage entity or
  a type local to its unit is marked `USES_INTERNAL` (WP-1585; scheme
  `kiln-odr-1.d4`). The `noexcept` of a member template of a class
  template specialization not instantiated yet, requires-expressions,
  parenthesized initializer lists in templates and the arguments of
  `target_clones` are hashed, and a function template specialization is
  hashed by its short form only beside an overload whose template
  parameters and arity could also match (WP-1626; scheme
  `kiln-odr-1.d5`). A row is marked partial only when the definition
  holds a construct not hashed yet (some dependent types, reflection):
  under 0.1 % of the rows of fmt and googletest
  ([spec/abi.md](spec/abi.md) "Definition hash (`odr_def`)"). The unit
  summary also records `abi.wchar-sign` (`signed` or `unsigned`) beside
  `abi.wchar`, and an enumeration's underlying-type record says whether
  the enumeration is scoped and whether its underlying type is fixed
  (WP-1608). With `KILN_STATS_LOG`, each job's line counts the
  definition rows, those of user code, and those of user code that name
  a standard library entity (`mason_defs`, WP-1627;
  [spec/driver.md](spec/driver.md)). With `-fmason-metadata-system-unit` the
  unit summary also says `unit.system` = `yes` (WP-1639); the summary's
  key space is open: readers skip keys they do not know unless marked
  `ENFORCE`.

### Changed

- The `.mason.meta` definition hash's scheme is `kiln-odr-1` (WP-1586):
  `kiln-odr-1.d5` frozen and renamed, no digest changed. Objects written
  under a `kiln-odr-1.dN` scheme are incomparable with `kiln-odr-1` ones;
  any later change to the hash is `kiln-odr-2`. The known misses and
  exclusions are one table, each row with the test that pins it
  ([spec/abi.md](spec/abi.md) "Misses and exclusions").

- The PCH snapshot format changed several times since 1.2.0 (new
  diagnostics, options and AST data changed the schema; the current
  version is in [spec/pch.md](spec/pch.md)). Rebuild a PCH built by
  kiln 1.2.0; until then it is not misread, as the spec describes.
- `__is_trivially_copyable`, `__is_trivial`, `__is_pod` and
  `__builtin_is_implicit_lifetime` (and with them
  `std::is_trivially_copyable`, `std::is_trivial`, `__builtin_bit_cast`,
  the atomic builtins and `std::meta::is_trivially_copyable_type`) follow
  [class.prop]/1-2 (WP-1452): a deleted or ineligible special member does
  not count, so a class whose copy and move operations are all deleted,
  or whose destructor is deleted, is not trivially copyable, and one with
  no eligible default constructor is not trivial. clang 19/22 and GCC 16.1
  each differ from the standard on some of these classes
  (docs/status/deviations.md). Argument passing, debug info and the
  `__has_trivial_*` traits are unchanged.

- Default change: at C++26 and later (`-std=c++26`, `gnu++26`, `c++2c`,
  `gnu++2c`) kiln++ links `libstdc++exp` when it links against
  libstdc++ and the GCC installation has `libstdc++exp.a` (WP-1485),
  without `-fcontracts`. The archive holds the parts of libstdc++ whose
  ABI is not frozen (the default contract-violation handler,
  `<stacktrace>`, `std::text_encoding::environment`, `<debugging>`, the
  Filesystem TS); only referenced members are linked, so other programs
  link to the same binary. g++ 16.1 does not add it at a plain
  `-std=c++26`. `-nostdlib++`, or an installation without the archive,
  leaves the link line as before; below C++26 it is still added only
  with `-f[no-]contracts`.

- `-fno-elide-constructors` is accepted before C++17 (WP-1503): the
  copies C++98 to C++14 allow to be elided are now built, and the flag
  makes them, as clang does. By default they are still elided.
- The g++.dg runner (`cargo xtask gxx-dg`) reads the severity a
  `dg-message` or `dg-regexp` pattern names, so expected errors written
  that way are no longer reported as rejects-valid, and a line-0
  `dg-error` accepts an error on any line; a case whose errors only a
  `dg-message ""`, `dg-prune-output` or `dg-excess-errors` could account
  for is counted apart as `expect-unknown` (WP-1554). The standard
  citations in docs/status/gxx-dg.md were checked against the working draft
  (WP-1556). Every CI job now has a `timeout-minutes`, so a hung runner no
  longer holds the merge queue for six hours (WP-1600).

### Fixed

- Templates (WP-1722, a regression since 1.2.1): a member function
  template deduced inside its class's definition (`using t =
  decltype(f(0));`) may look into that class from its trailing return
  type again, also a static one (`decltype(declval<U const&>().m())` with
  `U` the class): Boost.Beast's `is_fields` check passes again.
- Templates (WP-1723, a regression since 1.2.1): a class template
  instantiated from a static member function's trailing return type no
  longer gets "'this' cannot be implicitly used in a static member
  function declaration" for its own non-static members' implicit `this`
  (a non-static member template's trailing return type naming a data
  member): Boost.LexicalCast, and with it Boost.ProgramOptions and
  Boost.DateTime, build again.
- Templates (WP-1724, a regression since 1.2.1): a member function named
  only by a default template argument (`template <auto C =
  &X<T>::f>`) is instantiated where the specialization substitutes it,
  so the program links again (EnTT's `reactive_mixin`); a default of a
  namespace-scope template naming a member of a class template
  specialization links too.
- Access (WP-1726, a regression since 1.2.1): explicit template
  arguments given to a template declared in a local scope (a generic
  lambda's `operator()<I>`) no longer leave that template as the access
  context for the rest of the translation unit, which rejected a class's
  own members' bodies naming its private members and accepted private
  accesses that only the lambda had: glaze's JSON and YAML tests build
  again.
- Access (WP-1727, a regression since 1.2.1): a class or function body
  instantiated while the operand of a unary `&` naming a member of a
  dependent class (`&holder<T>::f`, `&M::constraints` in a template
  argument) is substituted no longer checks its own qualified member names
  as if they formed a pointer to member, which rejected a derived class's
  member template naming a protected member through a base class
  (`base_t::m`): eight Boost.Geometry tests build again.
- Concepts (WP-1716, a regression since 1.2.1): a nested requirement
  naming a local parameter of its requires-expression whose substitution
  fails (`requires !std::same_as<void, decltype(t.begin())>;` for a type
  without `begin`) is unsatisfied again instead of the error "an atomic
  constraint that stays value-dependent after substitution".

- Lambdas (WP-1717, a regression since 1.2.1): a by-copy capture named in
  a template argument for a non-type parameter of class type inside a
  generic lambda (`I<v[K]>`, `operator[]` returning a reference into a
  `constexpr` local) reads the captured variable again, as a scalar
  argument does, instead of "non-type template argument is not a constant
  expression".

- Precompiled headers (WP-1721, a regression since 1.2.1): a trait
  keyword the header turned into an identifier (`struct __is_arithmetic`
  in libstdc++) stays one in the file that includes the PCH, so
  `<cmath>` after a PCH of `<iostream>` compiles again instead of
  "expected expression".

- Debug information (WP-1710): `-g` stays bounded on class templates
  whose arguments repeat a specialization of the same template, whose
  names grow exponentially with the nesting (36^17 argument paths
  through 18 types in `tests/stress/linkage-pack-dag-36x17.cpp`): the
  compile grew past 4 GB and failed an 8 GiB allocation, and now takes
  0.1 s and 63 MB, as without `-g`. A specialization's debug name over
  64 KiB is the template's name alone (as clang's
  `-gsimple-template-names` spells it), its `templateParams` kept; no
  real name comes near the limit (spec/codegen.md "Bounded template
  names").

- Debug information (WP-1709): with `-g`, a virtual destructor (or any
  constructor or destructor) with a GNU asm label, whose variants are
  built into one function, gave the later variant's body a second
  subprogram; LLVM's verifier rejected the locations and the back end
  dropped the debug information of the whole module. The variants now
  share the function's subprogram.

- Reflection (WP-1673, WP-1674): a constexpr local's value is
  evaluated once, at the local's point, and the constant evaluator reuses
  it, so a nested evaluation no longer sees a class completed after that
  point (CWG3162) and hot constexpr locals cost less;
  `substitute` / `can_substitute` of a function template whose return type
  is a placeholder instantiates the definition to deduce it, as the
  standard's example says (GCC 16.1 answers false at namespace scope);
  `^^typename S::T` reflects the type denoted, not the alias
  ([spec/reflection.md](spec/reflection.md), [spec/oven.md](spec/oven.md)).

- Reflection (WP-1642, WP-1644, WP-1524): a nested constant evaluation
  (a constexpr local's initializer) no longer sees the classes its
  enclosing evaluation completed with `define_aggregate`, while the
  instantiations an evaluation triggers do (CWG3162);
  `can_substitute` may inject declarations as `substitute` does; `^^` of a
  requires-expression parameter, a splice of another function's local and
  a splice of an unnamed bit-field are diagnosed; `^^Ts...[0]::member`
  parses; annotations on parameters of block-scope or non-defining friend
  declarations and of a type that is not copy constructible are rejected;
  a call that reflects a local is never memoized, so an escaped
  reflection of a dead local is caught on every evaluation
  ([spec/reflection.md](spec/reflection.md), [spec/oven.md](spec/oven.md)).
  `g++.dg/reflect`: 476 to 481 of 565.

- `.mason.meta`: three false ODR differences reported by mortar's
  maintainers. A definition without listed attributes no longer hashes
  differently in a unit that has such an attribute anywhere (an
  `alignas` type, a `[[noreturn]]` declaration, `<stddef.h>`), so an
  inline function's row agrees across units (WP-1636); `[[noreturn]]`,
  `[[gnu::noreturn]]` and `__attribute__((noreturn))` hash alike
  (WP-1637); a lambda of an inline function named under a function type
  or template argument (libc++'s `std::visit` tables) no longer marks the
  row `USES_INTERNAL` (WP-1638). Scheme `kiln-odr-1.d5`
  ([spec/abi.md](spec/abi.md) "Definition hash (`odr_def`)").

- Codegen, found building libc++abi and libc++ 22.1.8 with kiln (WP-1620):
  the vtable of a `__cxxabiv1` `type_info` class that RTTI referred to
  before the class's own vtable was emitted is one global again (it was
  defined as `_ZTV...E.N` and left undefined under its own name); the key
  function of `__cxxabiv1::__fundamental_type_info` defines the
  fundamental `type_info` objects (`_ZTIv`, `_ZTIPKc`, ...) and their
  names, as clang and GCC do; a function first declared as a friend of a
  class under `extern template` and defined outside the class is emitted
  (libc++'s `std::__get_ostream_file`).
- Templates and concepts, found running GCC's C++ testsuite (WP-1570,
  WP-1578, WP-1598, WP-1599): a member call through `this` of the current
  instantiation naming one non-template member function with a
  non-dependent type, in a class with no dependent base, is no longer
  type-dependent ([temp.dep.expr]/5), so `auto b = this->f(1);
  b.g<int>()` needs no `template`. Before C++17 the temporaries of a
  dependent template argument no longer leak into the next
  full-expression. A concept-id with a non-type parameter whose argument
  fails is judged atom by atom ([temp.constr.atomic]/3), and a
  requires-expression under a pack expansion defers its later
  requirements ([expr.prim.req.general]/5).

- Expansion statements and related checks, found running GCC's C++
  testsuite (WP-1483): an iterating `template for` follows the working
  draft's [stmt.expand]/5.2. Its range and iterator are `constexpr`
  exactly when the loop variable is, so a non-`constexpr` loop over a
  run-time object sees the object itself. An iterator without `-` is
  rejected, and the first error in the range stops the statement. An
  array placement new into an inactive union array member makes that
  member active. A pack index of class type is converted to `size_t`. A
  name-independent `_` may follow a member function, a parameter or a
  function named `_`. A member `get` that cannot be called is reported
  once per structured binding declaration. In C23 and C++26, extra
  `va_start` arguments, discarded as before, now warn `-Wvarargs` unless
  they name the last parameter, as in GCC. `cargo xtask gxx-dg` lifts
  kiln's and clang's error limit.
- Found running GCC's C++ testsuite (WP-1485, WP-1487): a postcondition
  of a templated function with a deduced return type is accepted
  ([dcl.contract.res]/2); the ambiguous derived-to-base conversion error
  is reported at the operand and names the types as clang does; a
  braced list in a function-like macro argument is diagnosed with
  clang's notes and recovered from.
- Reflection, found running GCC's C++ testsuite (WP-1482): a range
  argument of `reflect_constant_array`, `define_static_array`,
  `substitute` and the other range-taking metafunctions is iterated once
  (`views::transform`, `views::filter`, a fixed-extent `span`, input
  ranges, a user's container), where it was read from its memory layout
  and rejected; the standard contiguous classes are still read directly.
  `extract` reads an automatic variable whose lifetime began in the
  evaluation and rejects one whose frame has returned.
  `access_context::current()` in a class template's member initializer
  names the specialization. A member of a namespace-scope anonymous union
  is a class member, and `members_of` of the namespace lists the union's
  variable. `data_member_spec` rejects built-in trait names.
- Reflection follow-ups, found running GCC's C++ testsuite (WP-1489): an
  iterated range argument whose elements are `bool` (`vector<bool>`) or
  arrays is read as its value type. Member template splices
  `x.template [:r:]` and `x.template [:r:]<args>`, splice type specifiers
  in base specifiers, mem-initializers and using-enum declarators, and a
  splice of a class or alias template used as a deduced class type are
  accepted. A splice operand of class type converts to
  `std::meta::info`. `^^C<args>::m` parses. `members_of` skips consteval
  blocks and lists the variables behind a tuple-like structured binding.
  `^^` of an anonymous union member and the union's member are the same
  reflection. `has_identifier` of a parameter depends on the evaluation
  point. `std::is_structural_type` works with GCC's `<meta>`.
- Temporary lifetime found running GCC's C++ testsuite (WP-1459): a
  reference bound through `.*` with a pointer to data member, a
  base-to-derived or dynamic cast, or a reversed subscript now extends the
  temporary; a conditional whose arms are temporaries constructs, extends
  and destroys only the chosen one, in constant evaluation too; the
  temporaries of a tuple-like structured binding's initializer live until
  its last `get` call (CWG2867, as GCC; clang 19/22 destroy them first).
  `-frange-for-ext-temps` and `-fno-range-for-ext-temps` (GCC's) turn
  P2718R0's range-for extension on before C++23 or off from it, and
  `__cpp_range_based_for` follows them.
- Template argument deduction found running GCC's C++ testsuite
  (WP-1465): of several base classes a call argument's class could
  deduce from, the most derived wins (CWG2303); an implicit deduction
  guide checks access as its class does, so a constructor naming a
  private member type deduces ([over.match.class.deduct]); taking the
  address of, or deducing `auto` from, an overload set drops members
  whose constraints are not satisfied and keeps the more constrained
  (CWG2918); `auto` deduces through array declarators (`auto (*p)[1] =
  &v;`, CWG2397); `template<class T, T n> void f(int (&)[n])` deduces
  `T` as `std::size_t` from the bound ([temp.deduct.type]/20).
- C++26 forms found running GCC's C++ testsuite (WP-1464): the C23
  one-argument `va_start(ap)` and `__STDC_VERSION_STDARG_H__` at C++26
  (P3348R4); an array placement new at the first element of an array
  object (`new (a) int[3]` for `int a[3]`, `std::allocator` storage) is a
  constant expression (P2747R2; clang 22 rejects it); an iterating
  expansion statement whose range is not a constant but whose size is
  (`std::span<int, 3>`, a member `std::array`) is evaluated at run time
  (CWG3140); a `constexpr` tuple-like structured binding whose `get` is
  not `constexpr` is an error (P2686R5; clang 22 accepts it); GNU vector
  and `_Complex` types decompose in structured bindings, as in clang.
- Crashes and hangs found running GCC's C++ testsuite (WP-1456): an
  array type larger than the target's maximum object size is "array is
  too large" (it ran out of memory); a register `asm` output of an
  aggregate that is not register sized is "impossible constraint in asm"
  (the backend aborted); `__int128` to `__bf16` on AArch64 calls libgcc
  (LLVM aborted); a recursive constraint satisfaction check stops at the
  template depth limit; `this` in a default member initializer of a
  lifetime-extended `constexpr` temporary no longer overflows the stack;
  a non-`int` `main` under `-ffreestanding` is an ordinary function; and
  a pointer to a member template in a variable template no longer
  recurses without bound.
- Reflection (WP-1462): a default-initialized `std::meta::info` is the
  null reflection and a constant (`constexpr info r;`, arrays, members,
  `new info`, through PCH and modules); metafunctions can be called
  through a pointer or reference (`views::filter(is_template)`);
  `current_class`, `current_function` and `access_context::current` in a
  consteval block and in a default member initializer used by aggregate
  initialization answer for the right scope; `size_of`, `alignment_of`,
  `bit_size_of`, `is_bit_field` and `identifier_of` accept data member
  descriptions; `reflect_constant_string` keeps the terminator of a
  `string_view` that covers it; `extract` reads through a
  constant-initialized reference. GCC's `g++.dg/reflect` goes from 306 to
  384 of 565 cases passing.
- A regression from 1.1.0, present in 1.2.0 and 1.2.1 (WP-1455): an
  out-of-line constructor whose parameter names an enclosing class of
  its own class, `O::I::R::R(I::R &&) {}`, was rejected with "use of
  undeclared identifier 'I'" and, for a protected or private `I`, an
  access error. The names after the constructor's `(` are now looked
  up in the scope of its class, as the parameters are. Found building
  LLVM's DWARFLinker.
- `-fkiln-backend=hod` (WP-1477): when hod failed on a module and kiln
  fell back to `llc`, a plain `-Werror` turned the fallback's warning
  into an error and failed the build. The warning is now
  `-Whod-fallback`, which a plain `-Werror` leaves a warning;
  `-Werror=hod-fallback` makes it an error, and `KILN_HOD_STRICT=1`
  still does.
- Debug info (WP-1445): an explicitly specialized member function's
  declaration is at the specialization, and a class with a const member
  of class type is `DIFlagNonTrivial`, as in clang.
- A precompiled header is byte-reproducible (WP-1415): two builds of
  the same header with the same kiln, command line and working
  directory, over files with the same modification times, now write the
  same bytes. Before, hash tables in the snapshot were written in a
  per-process order. spec/pch.md "Reproducibility" lists the bytes that
  depend on the invocation (the working directory, each input's path,
  size and modification time, the identity).
- A by-copy lambda capture of a variable of incomplete or abstract class
  type is clang's error (WP-1426); kiln did not diagnose it before. An
  explicit capture `[v]` of an SVE variable is checked against the
  target's features at the capture, as clang.
- C++: a typedef or alias-declaration of a class's or enumeration's name
  in its scope that names another type (`struct t1 {}; typedef long t1;`)
  is now clang's "typedef redefinition with different types", in
  namespace, class and block scope and through a using-declaration; the
  name keeps denoting the class. An alias template's conflicts are
  reported at its `using`, as clang does. After "typedef 'X' cannot be
  referenced with the 'struct' specifier" no incomplete-type errors follow
  (WP-1435).
- C: before C23, `-pedantic` now diagnoses converting, comparing or
  choosing with `?:` between pointers to differently qualified arrays
  (`int (*)[3]` and `const int (*)[3]`), as GCC does
  (`-Wc23-array-pointer-qualifiers`; clang is silent). Integer constant
  expression errors point at the first non-constant operand, without
  notes, as clang's do (WP-1435).
- `-mcmodel=` is checked against the target and the relocation model as
  clang's driver checks it (WP-1419). On AArch64, `-mcmodel=large` with
  the default PIE, `-fpic`, `-fPIE` or `-static` is now clang's error
  "invalid argument '-mcmodel=large' only allowed with '-fno-pic'";
  before, kiln wrote the large model beside PIC and the backend quietly
  emitted small-model PIC code. `kernel` and `medium` on AArch64, `tiny`
  on x86-64 and other values are "unsupported argument ... for target".
  x86-64 `large` with PIE is still accepted.
- Debug info: a function declared through a function typedef, an alias
  or `decltype` and named by a using-declaration without a definition
  in the unit (`namespace N { typedef int Fn(int); Fn h; } using N::h;`)
  no longer loses the whole module's debug information to LLVM's
  "invalid subroutine type" (WP-1434); every subprogram's type reads
  through the sugar, `noreturn` carried by the typedef included.
- Debug info: a function type with a non-default calling convention
  (`ms_abi`, `preserve_most`, `aarch64_vector_pcs`, ...) carries
  `DW_AT_calling_convention` as clang 19 writes it (WP-1434).
- A lambda's static invoker marks its call of a `noreturn` call operator
  `noreturn` and ends there, and a function whose type is `noreturn`
  ends in `unreachable` instead of `ret`, as clang emits them
  (WP-1434).
- C: a struct, union or enum tag and a typedef of the same name in one
  scope no longer conflict (WP-1427). Tags and ordinary identifiers are
  separate name spaces (C17 6.2.3), so `typedef enum {...} state;
  struct state {...};` compiles in either order, and inside the struct
  the bare name is the typedef. C++ still reports the conflict.
- C: a pointer to an array of `T` converts to a pointer to an array of
  `const T` without a diagnostic (WP-1427), as clang 19 and C23 6.7.3
  allow. Before, kiln reported "incompatible pointer types" (an error
  at the clang 22 level). The reverse conversion is now reported as
  "discards qualifiers", comparing the two pointers no longer warns, and
  `?:` gives the qualified pointer type where clang warns "pointer type
  mismatch".
- `#pragma clang attribute push(..., apply_to = function)` now reaches
  friend functions defined or declared in a class (hidden friends of
  class templates too), lambdas' call operators, explicit
  specializations of function and variable templates, deduction guides,
  and structured binding and exception variables, as in clang (WP-1417).
  A pushed `target("avx2")` over a SIMD wrapper's hidden friend
  operators no longer fails with an `always_inline` target-feature
  error, and that error now names an operator or lambda caller
  (`'operator=='`, `'operator()'`) instead of printing an empty name.
- On AArch64, a function whose `target` attribute, written or pushed,
  enables SVE (`sve`, `+sve`, `sve2`, `arch=armv9-a`, an SVE CPU) may use
  the SVE types in its signature and body without `+sve` on the command
  line (WP-1417). A lambda inside such a function gets the features of
  its own call operator, as in clang. With `sme` but no `sve` the error
  is clang's non-streaming one. A by-copy capture of an SVE variable is
  now the clang error instead of a crash in code generation.
- With `-fkiln-backend=hod`, the checks that send a unit to `llc`
  instead (function-entry instrumentation, `alwaysinline`, coroutines)
  read the function attributes themselves, not the module text
  (WP-1411): a unit that only mentions such a name in a string constant
  or a quoted symbol name is no longer sent to `llc` for it.
- An explicit instantiation of a class template no longer instantiates
  members whose trailing `requires` clause the arguments do not satisfy
  ([temp.explicit]/10; WP-1422), also in nested classes and with
  `extern template`; the emitted symbols are clang 19's. Found building
  an open-source linker.
- C: an `_Atomic` object takes the initializers, assigned values and
  arguments that its non-atomic type takes (WP-1422): `_Atomic(int *)`
  from `NULL`, `(void *)0`, `0` or `nullptr`, `_Atomic(struct S)` from a
  `struct S`, in braced, designated, nested and compound-literal
  initializers. An `_Atomic` structure is read by its value when it
  initializes, is assigned, passed, returned or cast. A C structure with
  an `_Atomic` member has clang's layout, and atomic accesses use the
  atomic type's alignment. Found building an open-source allocator.
- An explicit instantiation definition that is the first declaration of
  a namespace block (`namespace n { template class X<int>; }`, typically
  after `extern template class X<int>;`), or the first declaration after
  a namespace (`namespace a { ... } template int X<int>::f();`), defines
  each member function once (WP-1425). Each such function was built with
  two copies of its body, each with its own debug subprogram, so at `-g`
  LLVM rejected the debug info and dropped it for the whole object file.
  The second copy could not run, so the generated code was not wrong.
- A member declaration whose declarator is a parenthesized name after the
  class name is no longer read as a constructor (WP-1423): `friend S
  (::g)(int);`, `friend constexpr S (::operator""_s)(const char *,
  std::size_t);`, `S (N::g)(int);`, `S (S::*pm)(int);` and `S (f)(int);`
  in class `S` declare `::g`, the literal operator, the member pointer
  and the member function, as in clang and GCC. Before, such a friend was
  rejected, so it did not grant access. `S ((int));` is now clang's error.
- At `-g`, a class-type template argument reached only through a local
  variable's debug record (`auto w = nf<n::ic<bool, false>{}>();`) no
  longer makes the backend reject the module with "invalid type for
  undef constant" (WP-1424): the class's IR type is now defined in the
  module. libc++'s `std::not_fn<f>` tests failed to compile with `-g`.
- `offsetof` with an array index that is not a constant
  (`offsetof(struct flex, data[count])`) compiles in C and C++, as a GNU
  extension clang and GCC accept (WP-1433): the value is computed at run
  time as clang computes it, and the expression is not a constant
  expression. It was rejected as not supported before, and so was a
  constant `offsetof` whose negative index makes the offset wrap.
- Debug info: template specialization names spell value arguments as
  clang does (WP-1414): only the value's own class is named
  (`T<Out{{2}, 2.500000e-01}>`), a floating-point argument is
  `1.500000e+00` (was `1.5e0`), `INF` or `nan`, and a lambda is
  `(lambda at file:line:col)`. Diagnostics name such arguments the same
  way.
- Debug info: `defaulted: true` marks every template argument equal to
  its default, not only a trailing run, and the arguments of an explicit
  specialization (WP-1414); an alias template specialization keeps its
  typedef (`V<int>`); a member pointer keeps its pointee's typedefs; a
  generic lambda's `__invoke<T>` is artificial; a template parameter
  object used in a function template no longer adds its class to the
  retained types (WP-1414).
- A member function declared `__attribute__((used))` (or `[[gnu::used]]`)
  in a class template is instantiated and emitted when the class is
  implicitly instantiated, as clang does (WP-1430): constructors,
  destructors and conversion functions too, `linkonce_odr` and listed in
  `@llvm.compiler.used`. An ill-formed body is now diagnosed at the
  class's point of instantiation. Before, such members were emitted only
  when called, and an in-class `used` definition in a non-template class,
  or a `used` constructor or destructor, was not emitted at all.
- Explicit instantiation definitions written inside a namespace,
  `extern "C++"` or `export` block are emitted before the block's other
  declarations, as clang emits them (WP-1430); so is a static data
  member's definition at an explicit instantiation of the member or of
  its class (it was emitted with its template's namespace). The vtables
  of explicitly instantiated classes and of classes with a key function
  are emitted in one source order. Only the order of definitions in the
  output changes.
- C++: an explicit instantiation whose name is qualified must appear in a
  namespace that encloses its template ([expr.prim.id.qual]/3), as clang
  checks it: "explicit instantiation of 'E' not in a namespace enclosing
  'N'", or "must occur at global scope"; before C++23 an unqualified one
  must be in the template's namespace (WP-1448). kiln accepted these
  before. From C++23 an unqualified one is accepted (the rule was
  removed; docs/status/deviations.md).
- C++: a typedef-name declared after a using-declaration that named a
  typedef-name is checked against it: another type is "typedef
  redefinition with different types", the same type is valid (WP-1448).
- Fewer follow-on errors (WP-1448): a second `struct I` naming the same
  typedef in a block is not diagnosed again; a constructor with a
  parameter of an unknown type is not also "cannot be redeclared"; an
  invalid class gets no "must explicitly initialize the reference
  member"; a constraint that is not `bool` is not reported again as an
  invalid reference. At `-fclang-compat=22` an explicit instantiation of
  a member whose constraints are not satisfied is clang 22's "no viable
  candidate for explicit instantiation".
- A `used` member function template of a class template that is never
  defined gets `-Wundefined-inline` when the class is instantiated, as
  clang (WP-1448). A `used` destructor of a class template is accepted,
  where clang rejects it (docs/status/deviations.md).
- C: `-fsanitize=enum` (and `undefined`) no longer reports a valid C
  enumeration value as out of range (WP-1449): C has no enum range
  check, as clang; `_Bool` is still checked, and the handler data names
  C types as clang does (`'_Bool'`, `'struct S'`). At
  `-fclang-compat=19` pointer-overflow uses clang 19's C rule.
- C: a structure or union initialized from, or cast from, a `volatile`
  or `const` one (`struct S t = *vp;`, `(struct S)*vp`) is accepted; it
  was rejected as "no matching constructor" (WP-1449). An assignment to
  a `volatile` structure is a volatile copy. A same-type structure cast
  gets clang's `-Wpedantic` warning.
- Contracts, found running GCC's C++ testsuite (WP-1463): a result name
  with the name of a parameter is an error; a constructor's
  precondition or a destructor's postcondition that reaches a member
  through an implicit `this` is an error; a postcondition of a function
  template that names its result now checks each specialization's
  result. A local class's member function defined in a lambda in a
  contract or a default member initializer uses its own `this`.
- C codegen matches clang (WP-1449): padding in C constant aggregates
  and list initializations is zero at `-fclang-compat=20` and later,
  bit-field constants are one byte per element, `_Atomic` arrays are
  initialized element by element, and objects defined only by tentative
  definitions are emitted at the end of the translation unit in clang's
  order.
- `-flto -moutline` on x86-64 warns once more for the link job, as clang
  (WP-1449).
- A destructor that throws at the end of a full-expression destroys
  every object already completed in it (WP-1458; clang and GCC leak
  some): the variable, member, base, array element, delegating
  constructor's object or returned object being initialized, and
  lifetime-extended temporaries. A delete-expression whose destructor
  throws still calls `operator delete`. A class-typed statement
  expression's result is destroyed after its own temporaries.
- Wrong code found running GCC's C++ testsuite (WP-1461): a member
  partial specialization with a non-type argument of the enclosing
  template is chosen again; `T::template B` in a partial
  specialization's arguments is a non-deduced context; an explicit
  specialization of a constrained member specializes the most
  constrained matching member; `typeid` of an array of cv class drops
  the cv-qualifiers from the element too (`A3_A4_1S`); and the
  elements of a structured binding of an array are copy-initialized
  for `= e` and direct-initialized for `{e}` and `(e)`. In C, the
  constants of an enumeration whose values do not all fit in `int`
  have the enumeration's type (C23, as clang 22 and GCC).
- g++.dg wrong-code (WP-1460). A C-style or functional cast that casts
  away cv-qualification on the way to a base at a non-zero offset is a
  static_cast followed by a const_cast, so it adjusts the address
  ([expr.cast]/4.3). A base or virtual-base initializer that uses `this`
  sees the construction vtable ([class.cdtor]). `new T[n]` with a
  negative or too large bound, or with fewer elements than initializers,
  throws `std::bad_array_new_length`, or yields null with a non-throwing
  allocation function ([expr.new]/8). clang passes SIZE_MAX to the
  allocation function, and GCC throws from the nothrow form.
  `-fno-kiln-new-bound-check` restores clang's behaviour. Sized
  deallocation is on by default only from C++14, as in clang.
- C++98 to C++14: a dynamic exception specification (`throw(A, B)`,
  `throw()`) filters at run time, as clang and GCC do: a throw it does not
  allow calls the unexpected handler (`std::set_unexpected`), and what the
  handler throws propagates, becomes `std::bad_exception`, or calls
  `terminate`; kiln let the exception through or called `terminate`. In
  C++98/03 a destructor or class-specific `operator delete` declared
  without a specification may throw (it was implicitly `noexcept`)
  (WP-1457).
- Constant evaluation: a read of a union's active member through a
  glvalue of a similar type (a `const T *const &` bound directly to a
  `T *` member) was rejected as "read of member 'm' of union with active
  member 'm'"; `std::vector<T>::insert(pos, n, value)` with spare capacity
  hit it for an element owning a vector. The Oven now identifies the
  object an access reaches and the member recorded active by one rule
  ([basic.lval]/11). Found in downstream code (WP-1490).
- Reflection: `members_of` (and `static_data_members_of`) of a namespace or
  class listed partial specializations of class and variable templates,
  whose constructors' parameters had no type; they are not
  members-of-representable and are left out. Found in downstream code
  (WP-1490).
- Parser rejects-valid found running GCC's C++ testsuite (WP-1466).
  `X<T>()` and `~X<T>()` as a constructor or destructor declarator in
  class `X` are accepted with a warning in C++20 and later (CWG2237,
  `-Wtemplate-id-cdtor`, an error under `-pedantic-errors`). GNU
  attributes may be mixed with `[[...]]` in any order before a
  statement, a label or a declaration, and `[[]] [[]];` declares
  nothing silently; attribute names may be alternative tokens
  (`[[and]]`). `__extension__` silences pedantic diagnostics in the whole
  declaration or expression it starts, also in template instantiations.
  Friend declarations of constructors, destructors and conversion
  functions (`friend A::A(int);`, `friend X<T>::~X();`) befriend them.
  `p->template A<T>::f()` and `x.A<int>::template g<char>()` name a
  member. Access declarations (`A::x;` in a class) are a using-declaration
  with a deprecation warning in C++98 and an error from C++11, as clang.
  `(T())++` and `N::C::~C();` in a member function parse, and anonymous
  unions and structs in class templates are instantiated.
- Invalid code kiln accepted, found running GCC's C++ testsuite (WP-1471).
  A return-type requirement must be a type-constraint (`{ t } -> bool;` is
  an error), and one whose own arguments are dependent is checked per
  specialization. A destructor template is an error. Lambda template
  parameter lists, `[=, this]` and init-capture packs warn before C++20
  (`-Wc++20-extensions`). `typedef int Q::K;` is an error. The try block
  and handlers of a function-try-block may not redeclare a parameter.
  Too many braces around a scalar or reference initializer is an error
  under `-pedantic-errors`. A member enumeration redeclared with a
  different access is an error. A dependent placeholder constraint
  (`static inline same_as<T> auto v = 0;`) is checked in each
  specialization. A pack expansion into a non-pack alias parameter is
  caught through a template template parameter too (CWG1430). A default
  template argument that makes a later parameter's type invalid is a
  deduction failure. A member pointer to `void` or to a reference formed
  by substitution is an error. `A<n>::B` without `template` is not a
  template template argument. `= delete` after a definition is a
  redefinition, and a deduction guide may not be redeclared.
- Code clang accepts that kiln rejected, found running GCC's C++ testsuite:
  a string literal converts to `char*` with a warning, as in clang
  (`-Wwritable-strings` ExtWarn since C++11 and ranked worst in overload
  resolution; `-Wc++11-compat-deprecated-writable-strings` in C++98); a
  C-style cast between pointer-to-member types is a `reinterpret_cast`
  ([expr.reinterpret.cast]/10); `register` is a warning before C++17
  (`-Wdeprecated-register` in C++11/14); `-f[no-]access-control`; an
  inherited default constructor can be trivial (CWG2799); unnamed bit-fields
  count for standard layout (CWG1813); the injected-class-name of an
  enclosing class template names the class as a base; the implicit
  `operator=` hides a `using B::operator=`; placement `new` passes its
  default arguments to the matching placement `operator delete`; a dependent
  `T::template operator-<U>` names a function template; C++98 template
  arguments have no narrowing check. At `-fclang-compat=22`,
  `-Wno-error=<group>` keeps an extension a warning under `-pedantic-errors`
  (WP-1467).
- A call of a member function template through an object whose type is
  the current instantiation (`[o] { o.f<int>(); }`, `p->f<int>()` in a
  class template) is resolved when the member is instantiated; a const
  object calling a non-const member template was an error even in a
  member never instantiated. In a lambda capturing `*this` with a deduced
  explicit object parameter, a member of the copy is const when the
  closure object is (`decltype((x))` is `const int&`) (WP-1472).
- Constant evaluation, from GCC's C++ testsuite (WP-1468): modifying a
  const member, a const array element, a const subobject reached through
  a base or union member, a const temporary or a `new const T` object
  (by assignment, `++`, compound assignment or `memcpy`) is now an error,
  while the object's own constructor and destructor and `mutable`
  members may still write; an aggregate initializer that reads a later
  element of the same aggregate is an error; before C++26 a constexpr
  local whose value points to itself is rejected, with clang's "may
  differ on each invocation" note. Valid code that was rejected now
  compiles: a variable template specialization whose initializer binds
  a temporary, an out-of-class definition of a static constexpr array
  member with a dependent bound, `this` in a union member's default
  initializer, a block-scope `extern` declaration in a constexpr
  function (CWG2552) and a value-initialized vector in a constant
  initializer. A constexpr function calling a `<cmath>` builtin the
  constant evaluator computes exactly (`sqrt`, `fma`, the rounding,
  remainder and exponent families) is no longer reported as never
  constant before C++23.
- Variable length arrays (GNU extension), found running GCC's C++ testsuite
  (WP-1469): a lambda that captures one by reference, names a typedef or
  `decltype` of one, or takes `sizeof` of one captures its bounds as hidden
  members, so the body sees the size the array was created with;
  range-based `for` over a VLA; VLAs of class objects with constructors and
  destructors (cleanup on scope exit and on a throw); an explicit cast to a
  variably modified type evaluates its bounds, also under `sizeof`; an
  initialized VLA whose bound folds becomes a constant array
  (`-Wgnu-folding-constant`), as in clang. `-Wvla-cxx-extension` is an
  extension warning, so `-pedantic-errors` makes it an error, and
  `-Wpedantic` includes every off-by-default extension, so
  `-Wno-error=pedantic` and `#pragma GCC diagnostic ignored "-Wpedantic"`
  reach `-Wc99-extensions` and `-Wzero-length-array`.
- Accepts-invalid found running GCC's C++ testsuite (WP-1470), now
  errors as in clang: aggregate initialization that leaves a reference
  member uninitialized; before C++20, a defaulted special member whose
  type differs from the implicit one (deleted from C++20, P0641) and a
  parenthesized list initializing an array; an explicit specialization of
  a member whose requires-clause the class's arguments do not satisfy,
  and of a constrained variable template with arguments that do not
  satisfy it; an ambiguous class-scope `operator new`; a class argument
  to `...` whose copy constructor is inaccessible, a C++14 elidable copy
  or move whose constructor is unusable, and `&A::m` of a protected
  member through the base; an explicit-object member function
  redeclaring an implicit-object one ([basic.scope.scope]/4); a default
  argument added to an out-of-line member function of a class template;
  an empty pack initializing an array of unknown bound; and a class
  named as complete inside an instantiation its own definition triggers.
- A copy or move of a prvalue of the same class is elided again, as in
  clang: `B b(1)` with constructors `B(...)` and `B(const B&)` (and
  `B{1}`, `new B(1)`, `B(1)` as a cast) no longer runs the copy
  constructor at run time or in constant evaluation. A virtual base is
  now destroyed when a temporary in its own member-initializer throws
  from its destructor. `-fno-elide-constructors` (and
  `-felide-constructors`) are accepted from C++17, where they turn off
  NRVO and these copies; before C++17 the flag is rejected.
- More valid code from GCC's C++ testsuite is accepted (48 → 111 of
  133 cases of the deduction and overload rows): placement `new (0) X`
  chooses its `operator new` by overload resolution; a template-id
  naming an overload set is resolved after the call's other deductions;
  in C++98 an integral constant expression of value zero is a null
  pointer constant, with clang's warnings; aggregate class template
  argument deduction for a member template of a class template
  specialization and from nested braced lists (also with `#embed`);
  alias template deduction with a defaulted parameter (a C++20
  extension warning before C++20); inherited-constructor guides through
  a base named by a typedef; a defaulted `operator=` matching a
  `noexcept` pointer to member; and the signature of a function template
  befriended by a later redeclaration has the friend's access.
- Valid code found running GCC's C++ testsuite is accepted (WP-1495):
  a dependent qualified type before `operator` in a member declaration
  (`T::type operator+(int);`); an out-of-line constructor of a class
  template whose parameter has a member typedef type
  (`foo<C, T>::foo(bar) {}`); `class N::template X<T>` in an
  elaborated-type-specifier; a friend function with a dependent
  qualifier (`friend R T::f();`), which now befriends the member at
  instantiation; the default base access from the class-key of the
  definition (`class A; struct A : B {};` derives publicly); C++11
  keywords used as identifiers in C++98 (`struct static_assert;`); and
  C++98 access declarations with a template-id in the qualifier. GNU
  `static template` and `inline template` explicit instantiations are
  accepted with clang's `-Wstatic-inline-explicit-instantiation`
  warning, a friend constructor or destructor that matches nothing gets
  clang's candidate notes, and `-C`/`-CC` without `-E` is clang's error
  instead of feeding comments to the parser.
- Union lifetimes in constant evaluation (WP-1494): a read of a union
  member after `destroy_at` is a read of an object outside its lifetime.
  `union { int a; int b; }` members of one type at one offset are told
  apart by the glvalue that names them, for a read, a placement new and
  an explicit destruction. A single-object placement new into an element
  of an inactive array member activates the array and ends the old
  member.
- A virtual call, `typeid` or `dynamic_cast` on a sibling base of the
  object under construction or destruction is not a constant expression
  ([class.cdtor]/4-6); kiln reports it with a note naming the class
  under construction. Reads before an object's lifetime began (a later
  member in a mem-initializer, a local in its own initializer) now say
  "read of object outside its lifetime" as clang 22 does.
- C++20 and C++23 programs found running GCC's C++ testsuite: a class
  non-type template argument holding a lambda through an alias template
  or a member template's default; `decltype` of a static data member no
  longer instantiates its initializer; a qualified call to a static
  member deduces its return type before its constraints are checked; an
  init-capture (also a pack) named in its lambda's requires-clause;
  `typename T::type()` as a simple requirement; an overload set's address
  failing a requirement; a concept naming a non-static data member;
  defaulted comparisons of unions without variant members; a strong
  ordering library without `equivalent`; `static_cast` to an array type;
  libstdc++'s `source_location::current()` in a generic function; and
  `__builtin_is_pointer_interconvertible_with_class` /
  `__builtin_is_corresponding_member` on a member of an anonymous struct
  in a union.
- Valid code found running GCC's C++ testsuite is accepted (WP-1496):
  access during partial-specialization matching and template argument
  deduction is checked in the template's context (a failure in a
  function template's signature is a substitution failure), and a
  default template argument's access in its template's context;
  `V a{{}}` with an `initializer_list` constructor gives a list of one
  element; a deleted or undefined function template named in `decltype`
  is no longer diagnosed before overload resolution selects it; a friend
  function template defined in a class template is found whichever
  specialization defines it; a base class's conversion function no
  longer ranks worse than the derived class's own (`bool(y)`); an
  operator in a template finds the non-member operators visible at its
  definition, plus argument-dependent lookup at instantiation, and a
  non-dependent one keeps the function selected at definition; before
  C++17 the elidable copy or move constructor of a temporary is
  selected, access-checked and considered by `noexcept`. A `static_cast`
  to a pointer from a non-pointer (a member pointer to `void*`
  included) has clang's "cannot cast from type ... to pointer type".
- Variable length arrays and expansion statements (WP-1499): a variable
  length array of arrays of class objects (`S a[n][3]`) is constructed
  and destroyed like a flat one, also on unwinding; a lambda captures the
  bounds of every variably modified type its body uses (`typeof`, casts,
  local declarations), not only those it names; in C a bound that reads a
  `const` object makes a variable length array, folded to a constant
  array with clang's `-Wgnu-folding-constant` where one is needed. An
  iterating expansion statement checks the iterator's `++`, `!=` and `*`
  and needs both member `begin` and `end`; an uncaptured range in a lambda
  is one error, not two; and a destructuring expansion statement binds its
  range by reference instead of copying it, so a non-constant range is
  rejected as GCC does.
- Invalid code found running GCC's C++ testsuite is now rejected as
  clang 22 rejects it: `new T[n](args)` before C++20; a default
  argument on an out-of-line member of a class template or on an
  explicit specialization; a direct-initialization at C++11/14 that two
  conversion functions make ambiguous; a pack-expansion fold constraint
  before C++26 (atomic there, so neither declaration is more
  constrained); a member that would hide a using-declared base member
  whose requires-clause names different class arguments; and a class
  template's injected-class-name as its own (incomplete) base. C++11
  mode warns that a `constexpr` member function will not be implicitly
  `const` in C++14 (`-Wconstexpr-not-const`); errors in an implicit
  member or element initializer carry clang's "in implicit
  initialization of ..." note.
- A class template's friend constructor, destructor or conversion function
  whose class or type depends on the template (`friend Z<T>::Z(typename
  T::t);`) is matched again in each specialization and befriends that
  member, or is diagnosed there when no member matches. A precompiled
  header or module keeps these friends. `friend void A::f(int);` naming a
  specialization of a member function template befriends it, and is
  rejected when the template is inaccessible. A friend class declared by a
  local class names a class in the innermost enclosing block scope
  ([class.friend]/11), as GCC does. `X<T>::X(nosuch)` is one error, the
  column of a friend's qualifier points at the qualifier, and a member of a
  class template with dependent bases named through its own class in C++98
  is reported as "no member named".
- Reflection (WP-1505): `^^` of a name found through a using-declarator is
  ill-formed ([expr.reflect]/5); a splice of a template without `template`
  before it is a `-Wmissing-template-keyword` warning, as GCC, and
  `template` before a splice that is not a template is an error;
  `define_aggregate` of a type alias is rejected; only the condition of an
  `if constexpr` is constant-evaluated, not its init-statement; an
  annotation after a ref-qualifier, in a new-declarator or on an unnamed
  bit-field is rejected; `extract` of a reflected reference parameter
  reads the object it refers to. clang 22's type-trait keywords revert to
  identifiers exactly where clang 22 reverts them (`-Wkeyword-compat`), so
  `int __is_convertible;` as a member is rejected as clang and GCC do.

- The Oven tells union members apart through more pointers (WP-1508): the
  member a pointer designates survives pointer arithmetic and a store to
  memory (an array of pointers, a class member, a lambda capture, a
  reference member), and the address of a subobject reached through a
  member (`&u.s.k`, `&u.arr[1]`, `(&u.s)->k`, a base of a member) names
  that member at each union level, so reading through it while another
  member is active is rejected as clang does. Subtracting pointers to two
  members of one union is rejected ("subtracted pointers are not elements
  of the same array"); destroying an inactive union member is rejected in
  C++20 and C++23 too, as clang does; copying a union whose member was
  destroyed (or one with no active member) is accepted in C++23 as in
  C++26, and the copy keeps the member ended.
- More concepts code found running GCC's C++ testsuite is handled. A
  concept-id argument that fails to substitute makes only the atomic
  constraints that use its parameter unsatisfied, as in clang 22
  (`C<T, T&>` with `void` can still be satisfied through an operand that
  does not use the second argument), and `t.*pmf` naming a member
  function as a simple requirement is a substitution failure of that
  requirement, not an error. These are accepted now: an out-of-line
  member of a constrained partial
  specialization (matched by its whole template head), a
  using-declaration hidden by a member that corresponds only after
  substitution, a template template parameter constrained by `C<Ts...>`
  for an argument with the same constraint, an alias-sugared base pack
  expansion and a consteval default constructor in an instantiated
  array. A cast to a deleted converting constructor gets clang's
  candidate notes, and a call or operator that only finds a function
  declared after the template is clang's "neither visible in the
  template definition nor found by argument-dependent lookup" error.

- Template argument deduction and class template argument deduction
  found running GCC's C++ testsuite: with `-fclang-compat=22` the
  associated constraints are checked before the non-dependent conversions
  that may use a user-defined conversion (CWG2369, in clang 22's order); an
  aggregate deduction candidate skips a pack that is not trailing;
  copy-initialization CTAD considers only guides callable with one
  argument, and a guide whose `explicit(b)` depends on a template
  parameter is resolved per deduction; `auto(x)` with a dependent operand,
  `new char[]("abc")` (C++20) and `new char[]{"abc"}`, function parameter
  packs of function type (`T... f(int)`), constant expressions such as
  template arguments inside `sizeof` and `decltype`, dependent functional
  casts to a reference type, and, in C++11, implicit `const` on a
  constexpr member function with a trailing return type and classes with
  default member initializers not being aggregates. Candidate notes name
  an implicit copy or move assignment operator, report "packs of
  different lengths" and the value of an `explicit(b)` guide, and alias
  guides print no `<null expr>` default arguments.

- Found running GCC's C++ testsuite (WP-1503, WP-1504, WP-1511): a
  single-inheritance chain of any depth gets its vtables (the builder
  ran out of fuel past about 250 classes, and virtual-base walks stopped
  at depth 256); `static int a[10] = {a[3] = 5}` is initialized
  dynamically as clang does instead of being folded to a constant that
  dropped the store; copy-initialization with an explicit copy
  constructor reports an array structured binding at clang's location,
  naming the array type, and adds the parameter note for a function
  argument; `-fcontracts-client-check=pre|all` compiles calls with
  `_Complex` arguments or results and checks the allocation and
  deallocation functions of new- and delete-expressions, as GCC 16.1
  does.

- More invalid code is rejected, found running GCC's C++ testsuite
  (WP-1513). A friend declaration of a constructor, destructor or
  conversion function template of a class template befriends it, also
  through a precompiled header or a module, so access through it is no
  longer denied. A static data member defined out of its class template
  keeps its access, and naming a private variable or function template
  through a template-id is checked. Before C++17 a copy-initialization by
  user-defined conversion checks the copy from the temporary, so the old
  `auto_ptr` idiom is rejected as clang does. Before C++20 a defaulted
  `==` or `!=` warns that it is a C++20 extension and a defaulted
  relational operator is rejected. `new C[](8, 9)` no longer needs a
  default constructor, and an element of a parenthesized array new is
  diagnosed at the allocated type. An access declaration whose qualifier
  is a template-id is parsed in every mode, and a using-declaration that
  names a constructor is rejected before C++11. `cargo xtask libstdcxx`
  takes `--std c++11` and `--std c++14`.

- A variable, parameter or structured binding whose only use is its
  reflection (`^^v`, for example as a template argument of a template
  that only queries it or uses its type) no longer gets
  `-Wunused-variable`, `-Wunused-but-set-variable` or, at file scope,
  `-Wunneeded-internal-declaration`. Reported by a user.

- Expansion statements and variable length arrays, found running GCC's
  C++ testsuite (WP-1512). A generic lambda that odr-uses an uncaptured
  local as the range of a `template for` is rejected when it is
  instantiated (it used to fail in code generation), while reading the
  value needs no capture. A non-`constexpr` `operator++` of an iterating
  expansion statement's iterator is rejected. The destructuring form
  binds a prvalue range with `constexpr auto&&`, as the working draft
  says, instead of copying it. Initializers of C++ variable length arrays
  are diagnosed where clang 22 diagnoses them, and before C++11 a `{`
  after a declarator is the error "expected ';' at end of declaration".
  In C, `sizeof(int[m])` with a file-scope `const int m` is no longer a
  constant, and a compound literal of such a type is folded with
  `-Wgnu-folding-constant` or rejected, as clang does. `cargo xtask test
  --compiler clang++-N` compares against clang N's output when no
  `--oracle` is given.

- The linkage of a `constexpr` static data member now matches clang and
  GCC. Before C++17 the member is not inline: its out-of-class
  definition (`constexpr int A::n;`) is a strong external definition,
  emitted even when unused, so two units that both define it fail to
  link, and a unit that uses the member without that definition refers
  to the external symbol instead of defining a private copy. From C++17
  the redundant out-of-class redeclaration makes the member `weak_odr`
  and always emitted, so a C++14 unit can link against it. The
  redeclaration is no longer a redefinition in C++17 (a second one is
  accepted), `-Wdeprecated-redundant-constexpr-static-def` no longer
  fires before C++17, and `alignas` on the out-of-class definition no
  longer errors. Objects built by earlier versions have the weaker
  linkage for these members (`linkonce_odr`, dropped when unused).
  Reported from linking kiln objects with mortar.

- Reflection fixes found running GCC's C++ testsuite (WP-1515, WP-1521).
  `std::meta::extract<int>(^^b)` of a block-scope constexpr variable gives
  its constant, also through a template argument, and `extract` of a
  reflected reference local works; a local whose lifetime ended in the
  same evaluation is still rejected, also by `constant_of`. `^^B::S`
  reflects the member `S` where it is not a type, `^^N::template T` and
  `^^T::template N` reflect a template, and `template` before a name that
  is not a template is rejected. `namespace A = [: r :];`, `~typename
  [: r :]()` and `typename [: r :]<args>::member` are accepted. A dependent
  namespace alias splice is reported as not supported yet.

- Regressions found by the second full run of GCC's C++ testsuite
  (WP-1473), each a behaviour kiln had before a recent fix row:
  a by-copy capture of a reference to a function is valid again; `explicit`
  in a friend declaration and a friend destructor template are rejected;
  `&f<X>` picks the more constrained template only when the two
  specializations have the same parameter-type-lists (CWG2918), so
  `&g<int>` of `g(T)` and `g(T*)` is ambiguous; a converted constant
  expression rejects a conversion function to `double` for an `int`
  template parameter; C++98 accepts an explicit instantiation in an
  enclosing namespace, as C++11 does; an array from an empty parenthesized
  pack expansion is value-initialized; before C++17 a template-id's
  argument value does not deduce the type of `template<class T, T N>`;
  before C++17 an in-class `constexpr` static data member without an
  initializer is an error again; before C++17
  the copy that ends a copy-initialization by converting constructor
  direct-initializes, so an explicit copy constructor serves it; an
  out-of-line C++11 definition of a static `constexpr` member function
  template is not made `const`; `C::m()` inside a member of a sibling
  class `B` (both derived from `A`) is a call without an object; and
  `__is_pod` of a class with `const` members is true in C++98.
- Found running GCC's C++ testsuite (WP-1547, WP-1542, WP-1545): a
  function-local `static` initialized with label addresses in a
  constructor of a class with a virtual base no longer jumps into the
  other constructor variant's code (a crash at run time); a static union or struct whose flexible array member is
  initialized gets its elements; in C++26 the destructor of an object whose
  class has a virtual base is called again (it was skipped); a string user-defined literal calls
  `operator""X(str, len)` before the GNU character-pack template;
  passing a class through `...` whose copy would select a variadic
  constructor is an error instead of a stack overflow; and from C++11 a
  candidate that needs no string-literal-to-`char*` conversion beats
  one that does, so `s != "x"` with `s` converting to `char*` is no
  longer ambiguous.
- Member templates named after a qualifier in a class member access
  (WP-1530, [temp.names]/7, [basic.lookup.qual.general]/3):
  `p->N::f<U>()` with a type-dependent `p` and a non-dependent class `N`
  (as in `decltype(impl::create<T>()->impl::create<U>())`), and
  `this->C::f<int>()` / `this->B::f<int>()` naming an overloaded member
  template of the current instantiation or of a non-dependent base, take
  a template argument list without `template`.
- nlohmann_json 3.12.0 and range-v3 0.12.0 build again (WP-1571); they
  failed after unreleased changes made for GCC's C++ testsuite (WP-1470,
  WP-1509, WP-1513), and no released version was affected. Before C++17
  the copy of the temporary in a copy-initialization by conversion copies
  the cv-unqualified temporary, so `const T x = ...;` no longer picks a
  `const T&&` constructor template or a deleted copy constructor; a member
  access from a template pattern into a class still being instantiated is
  accepted again; a dependent `= {}` default argument after a temporary in
  the parameter's type is not converted from `void`; and a nested
  concept-id with a pack parameter under an argument that fails to
  substitute is unsatisfied instead of "an atomic constraint that stays
  value-dependent".

- Constant evaluation, found running GCC's C++ testsuite (WP-1526..WP-1529):
  P2280 (references of unknown value) applies in every mode from C++11, as a
  defect report, and `this` as the object expression of a class member
  access (`this->m.f()`, `inner.size()` in a template argument of a
  non-constexpr member function) designates an object of unknown value;
  placement new or `std::construct_at` into an inactive `T[1]` union member
  activates it; `__builtin_bit_cast` of classes with base classes or
  bit-fields is constant ([bit.cast]/2; unnamed bit-fields are padding).

- Declaration specifiers and attributes, found running GCC's C++ testsuite
  (WP-1541, WP-1536): `virtual`, `explicit` and `_Noreturn` on a structured
  binding are errors, as are function specifiers on a for-range
  declaration, an expansion statement and a condition, and `constexpr`,
  `consteval` and `constinit` in any other type-specifier-seq (spec/sema.md
  has the table). An attribute-specifier-seq before an asm-declaration is
  accepted, with each attribute ignored (CWG2262). Keywords and alternative
  tokens are attribute-tokens (`[[gnu::const]]` in C, `[[using gnu: const]]`).
  A scoped attribute after a `using` prefix is an error, and a `using`
  prefix before C++17 is an extension warning. `inline template` keeps
  clang's warning; GCC rejects it.

- Constant evaluation (WP-1574, WP-1568, WP-1575, WP-1569, WP-1567):
  `std::optional::emplace` after an earlier `emplace` or `reset` is
  constant again with libstdc++ 14 and libc++ at C++20 and C++23 (an empty
  base class was taken as destroyed when the member at its address was);
  the destructors of empty virtual bases run in constant evaluation
  ([class.dtor]/13), so a constant-destruction variable of a class with
  virtual bases is no longer guarded in code generation; an assignment
  through an inactive union member of class type whose default
  constructor is not trivial, or is deleted, is not a constant expression
  ([class.union.general]/6); a union's flexible array member initializer
  with elements of class type is accepted (GNU); and `alignof` of a
  cv-qualified array typedef carrying `__attribute__((aligned))`, or of
  an array of one, is the typedef's alignment.
- GCC compatibility (WP-1587, WP-1549, WP-1551, WP-1550): a C cast to a
  union type from the type of one of its members (GNU) is accepted again,
  as in clang (`-Wgnu-union-cast` under `-pedantic`); GCC's
  `__builtin_add_overflow_p`, `__builtin_sub_overflow_p` and
  `__builtin_mul_overflow_p` are implemented, constant when their
  operands are (integer constant expressions in C); in C++ a plain
  function pointer converts implicitly to one whose function type adds
  GNU `noreturn`, as GCC accepts, with a
  `-Wincompatible-function-pointer-types` warning (in C it is clang's
  error); an `extern inline` redefinition in a GNU dialect and an unknown
  `__builtin_` function in C get clang's wording.

- Accepts-invalid cases found running GCC's C++ testsuite (WP-1532..WP-1535):
  the inherited-constructor tie-break needs equal parameter types
  ([over.match.best.general]/2.7); deduction from a derived class whose two
  bases match with different template arguments fails
  ([temp.deduct.call]/5); a copy and a move constructor reached through
  different conversion functions stay ambiguous from C++17 although a
  conversion function yields the class ([over.ics.rank]/3.3); a class-scope
  using-declaration that conflicts with a member (a class and a typedef of
  another type, an enumerator of the class's own enumeration) is an error;
  a function template specialization named as a template argument in a
  template body is instantiated with that body ([basic.def.odr]/7); a
  discarded volatile glvalue of class type must be complete from C++11
  ([expr.context]/2); a discarded constant is not odr-used, so a lambda
  does not capture it.
- Concepts, found running GCC's C++ testsuite (WP-1531, WP-1579, WP-1553):
  a requires-expression in a generic lambda checks its requirements in
  order, so a requirement after one that fails is no longer substituted
  early into a hard error ([expr.prim.req.general]/5); a concept-id whose
  default template argument fails to substitute leaves the atoms that do
  not name that parameter to be evaluated as usual, including in a nested
  requirement ([temp.constr.atomic]/1, /3); a concept with a trailing pack
  parameter gets the same per-atom treatment, so a disjunction with a
  satisfied alternative is satisfied and the notes name the failing atom;
  and GCC's `-ftemplate-depth-N` spelling is accepted as
  `-ftemplate-depth=N`.

- Sema follow-ups from GCC's C++ testsuite (WP-1593, WP-1595, WP-1572,
  WP-1588, WP-1591): a member of a nested anonymous union with a default
  member initializer no longer deletes the enclosing union's default
  constructor and is the active member in constant evaluation, and an
  anonymous union object at namespace or block scope runs its default
  member initializers (they were skipped at run time); an array whose
  element size is not a multiple of its alignment is an error ([dcl.array]);
  `this` in a static member function's trailing return type,
  noexcept-specifier or requires-clause is an error ([expr.prim.this]/3); a
  structured binding declaration in a condition whose variable is an array
  is an error ([stmt.pre]/5) and the pre-C++26 extension warning uses clang
  22's wording; a structured binding declaration at class scope gets one
  error; a function template specialization named as a template argument
  in a lambda body inside a template is instantiated.
- GCC builtins found running GCC's C++ testsuite: `__builtin_shuffle`
  with one or two vectors and a mask that need not be constant (one
  `pshufb`/`tbl` at -O2 for 16 bytes), `__builtin_shufflevector` with
  vectors of different lengths, `__builtin_speculation_safe_value` (with
  GCC's speculation barrier: `lfence` on x86_64, `isb; dsb sy` on
  AArch64), `__builtin_assoc_barrier` (an arithmetic fence under
  `-ffast-math`), `__builtin_ffsg`, `__builtin_clrsbg`,
  `__builtin_parityg` and `__builtin_puts`. clang lacks the new names, so
  `__has_builtin` answers 0 for them, as clang does. A deprecated or
  unavailable conversion function is diagnosed where it is used
  implicitly, and so is an enumerator of an instantiated class
  template's member enumeration.

- Oven fixes found running GCC's C++ testsuite (WP-1590, WP-1594,
  WP-1573): an odr-use of a by-copy capture in a constant expression
  evaluated in the lambda body names the closure's member, so reading it or
  taking its address there is not constant ([expr.prim.lambda.capture]/11,
  [expr.const]); a delete-expression deallocates the storage when the
  destructor throws ([expr.delete]/7); after a bit-cast, an indeterminate
  `unsigned char` bit-field that shares a byte with a determinate one is
  not readable in a constant expression, also through copies ([bit.cast]/2).
- Reflection cases that kiln rejected, found running GCC's C++ testsuite
  (WP-1537): `identifier_of` and `display_string_of` of a base relationship
  and of a function parameter pack; `data_member_spec` checks its
  annotations; `type_of` of a structured binding and of an enumerator inside
  its enum-specifier; `is_final` of a class being defined; access checks
  for reflected variant members and protected members; `extract` of a
  pointer variable and of a closure converted to a function pointer;
  `access_context::current()` in inheriting constructors and trailing
  requires-clauses; a splice of a base relationship accesses the direct
  base; a constructor parameter may start with a splice; `==` and `!=` on
  `std::meta::info` operands of class type that convert to it
  ([over.built]/16); a reflection of a dependent member template-id; the
  elements of an expansion statement over a non-lvalue are xvalues
  (CWG3149); `>=` after a splice in a template argument list; defaulted
  comparisons with an explicit object parameter taken by value; default
  arguments of `extern "C"` functions in different namespaces.
- Anonymous unions and structs, enumerations with an aligned attribute,
  case values in lambdas and copy-initialization through conversion
  functions (WP-1604, WP-1606, WP-1592): an anonymous union or struct
  rejects a nested type, a member function, a static member and a
  non-public data member as clang does ([class.union.anon]/1;
  `-Wnested-anon-types` for an unnamed nested class when named), and C's
  anonymous unions are unchanged; `alignof` of an enumeration with an
  aligned attribute is that alignment (it was the underlying type's), and
  an array of one whose size is not a multiple of it is an error, also in
  a template; an odr-use of a by-copy capture in a case value or a GNU
  case range outside a template is rejected (the case value now ends its
  full-expression before it is evaluated); from C++17, `B b(u)` with
  `operator B() const` beside a better `operator B&()` initializes `b`
  through `operator B() const` as clang does instead of being ambiguous
  (a recorded deviation, docs/status/deviations.md).
- Templates and builtins, found running GCC's C++ testsuite (WP-1609,
  WP-1610, WP-1612): a call through `this` of the current instantiation
  that names an overload set or a member template (`this->f(1)`,
  `(*this).f`, an implicit `this`, `C::f`, a non-dependent base's
  `Q::f`, explicit template arguments) is resolved at definition and is
  not type-dependent when instantiation cannot choose differently, so a
  `<` after a member template of its result needs no `template`; a
  type-constraint `C<A...>` is checked as the concept-id `C<X, A...>`, so
  a pack expansion onto a non-pack parameter of the concept and a wrong
  number of arguments are rejected as clang does; `__builtin_parityg`
  rejects `bool` and enumeration operands as GCC does; a specialization
  whose template arguments hold an error is dropped instead of being
  followed by a `redefinition` error.
- Required diagnostics found running GCC's C++ testsuite: pointer-to-member
  conversions through an inaccessible or ambiguous base; `inline`,
  `virtual`, `explicit` and `_Noreturn` on parameters, qualified parameter
  declarators, misplaced `void` parameters, cv-qualifiers on conversion
  functions, specifiers on free-standing tag declarations, a template
  typedef, a typedef-name destructor (`-Wdtor-typedef`), inline variables
  before C++17 (`-Wc++17-extensions`); friend forms (explicit
  specializations, tagless friend type templates, `friend` not first,
  unqualified friend constructors, destructors and conversions); `C::C`
  naming a type (accepted under `-fpermissive`), `typename` naming a
  non-type template, ambiguous qualified injected-class-names, a type alias
  template naming a non-class in a nested-name-specifier, and a repeated
  `using E::x;` in a class; x86-64 `"+f"` asm outputs are rejected as clang
  22 does instead of crashing the backend.
- `<stddef.h>` declares `::nullptr_t` in C++11 and later; floating and
  complex floating `static const` members with an in-class initializer at
  C++98 are accepted as the GNU extension (`-Wgnu-static-float-init`); a
  by-copy capture odr-used in a local class's or enumeration's scope
  (enumerator values, bit-field widths, member array bounds) is diagnosed;
  a template argument's narrowing check no longer folds it before its
  full-expression ends; a class declared after a using-declarator naming a
  type of the same name in that scope is rejected; an rvalue reference
  bound through a conversion function yielding a derived class beside a
  better lvalue conversion function now selects the copy constructor or
  `const T&` overload as clang and GCC do (WP-1615, WP-1616, WP-1621,
  WP-1622, WP-1624, WP-1625).
- Reflection inside templates and in constant evaluation (WP-1613,
  WP-1614; found running GCC's C++ testsuite): a member splice in a
  template is substituted from the member it names, not looked up again
  by name; a namespace alias of a dependent splice-specifier; a
  block-scope opaque enumeration and its later definition are one
  enumeration per instantiation; `declval` of an abominable function
  type is not formed in a type trait; a substituted constant template
  argument is manifestly constant-evaluated; a constexpr structured
  binding whose `get` returns a prvalue, and constexpr expansion
  statements over such elements, work in templates ([dcl.struct.bind]/4);
  `reflect_constant` of a class value copies it as a template parameter
  object and throws when the copy is not template-argument-equivalent
  ([temp.arg.nontype]/4); a constexpr-unknown function reference binds an
  unspecified function ([expr.const]/10), so `reflect_function` and
  `reflect_object` of one work and calling through it is diagnosed as
  clang 22 does; `define_aggregate` runs in what `substitute` instantiates;
  `variable_of` in a nested evaluation sees the function of that
  evaluation's point (CWG3162). A nested evaluation still sees classes
  the enclosing evaluation completed with `define_aggregate`.
- More required diagnostics found running GCC's C++ testsuite: an overload
  set with no target in a `for` increment or a conditional operand;
  `static_cast` of an array of `const` to `void *` and downcasts that cast
  away qualifiers; closures have no default constructor before C++20 and
  none with captures; a member of an unspecialized class template
  specialized without its own `template <>`; class template parameters are
  not forwarding references in implicit deduction guides; an inaccessible
  move constructor in a returned local is not replaced by the copy
  constructor; access of a class template named as a template template
  argument; members of an anonymous union declared private or protected;
  later-standard features in earlier modes (`typename`-free dependent types
  before C++20, `static` and `thread_local` variables in constexpr
  functions before C++23, class templates without arguments before C++17,
  static and multi-parameter `operator[]` and static `operator()` before
  C++23); an ambiguous injected-class-name found through dependent bases
  at instantiation; a friend redeclaration of an implicit special member
  without its exception specification. A class's using-declarator of its
  own enumerator is accepted, as clang 22 does (WP-1630, WP-1631).
- `sizeof` of a variable length array type, and every other use of it, in
  an instantiated function template is rebuilt per specialization (it
  failed in code generation). A module importer no longer runs an
  initializer for an out-of-class definition of a static data member
  initialized in the class, and refers to an imported strong inline member
  as `available_externally`, as clang does. Caller-side contract checks
  now cover function template specializations that are only declared in
  the unit, including explicit specializations. Before C++20 a captureless
  closure is not trivial (no default constructor), so a local one is no
  longer copied from a constant. Deep single-inheritance chains below a
  virtual base compile faster (3.7x at depth 240). The test harness has
  `clang-unit:` (a unit compiled by clang) and `link: fail`
  (WP-1520, WP-1523, WP-1525).
- Found running GCC's C++ testsuite, siblings of fixed cases: `alignof`
  of a typedef of an aligned array; a discarded `(void)c` of a constexpr
  class object no longer captures it in a lambda; keyword `alignas(*&i)`
  reading a by-copy capture is accepted where clang 22 and GCC 16.1
  accept it; a function template specialization named as a template
  argument in a generic lambda's body is instantiated and diagnosed; a
  dependent variable placeholder's type-constraint argument list is
  checked at definition, as clang 22 does; unqualified calls of a
  static-only member set or a member template of the current
  instantiation resolve at definition (WP-1547, WP-1603, WP-1640,
  WP-1533, WP-1629, WP-1628).
- Friends, copies before C++17, template arguments and module
  attachment: a befriended member template is access-checked
  ([class.friend]/9), a templated friend naming no special member is
  diagnosed, and `&V::h<int>` is accepted as clang accepts it. The copy of
  the temporary in a copy-initialization by user-defined conversion is
  built as an elidable copy before C++17, so `-fno-elide-constructors`
  makes it. A friend special member's constexpr must match its
  declaration. Before C++17 an address template argument must be `&x` or
  an array or function name, and in C++17 it must not name a subobject. A
  trivial assignment is not constexpr in C++11 constant evaluation. An
  out-of-line member definition in a module purview is diagnosed when the
  class is attached to the global module ([basic.link]/11). `cargo xtask
  libstdcxx` names the reference compiler it ran (WP-1522, WP-1634,
  WP-1646, WP-1647, WP-1648).
- C++98 under `-pedantic-errors` reports the C++11 extensions clang 22
  reports, with clang's wording and warning groups: default member
  initializers, extra `;`, a trailing enumerator comma, `>>` closing a
  template argument list, `long long` (`-Wno-long-long` silences it),
  non-class and unelaborated friend types, default template arguments of
  function templates, variable templates, and local or unnamed types as
  template arguments. In C++98 `auto` before a type-specifier is the
  storage class. An anonymous union at class scope with a storage class,
  `mutable` on an anonymous union outside a class, a non-local lambda
  with a capture-default and `new T[]()` are rejected. Explicit object
  parameters take part in partial ordering; a lambda can be an alias
  template's argument in class template argument deduction. A friend
  function defined in a class template and used before the instantiation
  that defines it, and the destructor named by a `delete` in a template
  member, are now emitted (WP-1645, WP-1652, WP-1519, WP-1518).
- A constant expression in a lambda body that passes a by-copy captured
  constexpr object to a call (`constexpr P p{3}; [=]{ constexpr int j =
  p.get(); }`, `get(p)`, a copy) reads the captured variable, as clang 22
  and GCC 16.1 do; the capture and the closure are unchanged. A friend
  declaration of a member function checks its exception specification
  against the member's (with `-Wimplicit-exception-spec-mismatch`), and
  at C++11 a friend's constexpr member function is implicitly `const`, as
  in clang 22 (WP-1655, WP-1656).
- GCC's `__builtin_has_attribute(type-or-expression, attribute)` is
  supported. It answers from the attributes stored on the operand's
  declaration and type, with matching arguments. A dependent operand,
  and a class member access in a template definition, are errors, as in
  GCC 16.1. GCC's `__remove_reference(T)` spelling is accepted, and
  `__builtin_assoc_barrier` takes a class operand. The driver accepts
  `--start-no-unused-arguments`/`--end-no-unused-arguments` and
  `--unwindlib=`, as clang does (WP-1611, WP-1633).
- A C-linkage function whose name equals the mangled name of a C++
  function in the same unit no longer stops code generation; both names
  refer to one symbol. `__restrict` pointer parameters, and `this` in a
  `__restrict` member function, are `noalias` in the IR, as in clang 22.
  An importer of a module's `export constexpr` or `const` variable sees
  its initializer (`available_externally`), and the temporary bound to an
  exported constexpr reference is one symbol for the module and all its
  importers, so its address is the same in every unit. An in-class
  inline static data member with a dynamic initializer is initialized
  before an importer's own variables, once per program (WP-1663,
  WP-1653).
- Before C++17, an address template argument must be `&id`, or an array
  or function name, and a member-pointer argument must be `&C::m`. This
  is now also checked in template definitions and for substituted
  parameters. At C++98 a null pointer argument is rejected, and
  parentheses around an address argument give clang 22's
  `-Wc++11-extensions` warning. Before C++17 a lambda's call operator is
  not constexpr, so calling a lambda in a constant expression is
  rejected, as in clang 22 and GCC 16.1. Inside a template, a friend
  declaration of a non-dependent function template specialization that
  matches no template is now rejected at the definition. A friend
  declaring a member of an explicit specialization must not have a
  non-empty template header. Once a member has been redeclared by a
  friend, the "previous declaration" for later friends is still the
  member (WP-1657, WP-1666, WP-1665, WP-1662).
- `^^decltype(l)::operator()` reflects a closure type's call operator.
  The other names that can follow a computed scope (`decltype(e)::`,
  `T...[i]::`) also work: a conversion function, a destructor and a
  `template` template-id. An annotation written before a
  lambda-declarator (`[] [[=1]] () {}`) now appertains to the call
  operator, as the text says, instead of being rejected. `decltype` of a
  splice that designates a template parameter object is `const T`
  (WP-1660).
- GCC's `__integer_pack(N)` built-in pack (libstdc++'s
  `make_integer_sequence` without `__make_integer_seq`), mangled as GCC
  mangles it, and GCC's `__is_invocable` / `__is_nothrow_invocable`
  traits are implemented; `__has_builtin` still answers 0 for the traits,
  as clang 22, so libstdc++ keeps its library path. `__builtin_has_attribute`
  answers attributes written in a type-id operand and tells
  `visibility("internal")` from `hidden` (WP-1667).
- Partial ordering of a member function template with an implicit object
  parameter against one with an explicit object parameter (or against a
  non-member operator) now gives the implicit one a reference object
  parameter, as clang 22 does, so constraints and the reference
  tie-breaker can decide calls that kiln reported as ambiguous. A static
  member against an explicit object member no longer deduces from the
  object parameter. Before C++20 a lambda in an unevaluated operand is
  rejected, and at C++17 a lambda in a template argument is rejected, with
  clang 22's diagnostics (WP-1670, WP-1671).

- Under libstdc++ (the default) the `type_info` name of a type local to
  the translation unit (in an unnamed namespace, a local class of a
  non-inline function, and types built from them) starts with GCC's `*`,
  so two units' types of the same name no longer compare equal, a handler
  no longer catches the other unit's type and a `dynamic_cast` to it
  fails, as with GCC; with `-stdlib=libc++` nothing changes
  (`-f[no-]kiln-rtti-local-marker` forces it). Array and function types
  of such types get `internal` RTTI, and an unnamed class or enumeration
  without linkage mangles as clang's `$_N` (WP-1651). In modules: an
  instantiated static data member or variable template specialization
  with dynamic initialization is a module initializer (clang 22); a
  constexpr variable of a module interface initialized to a TU-local
  value is rejected ([basic.link]/15); imported `thread_local` variables
  keep their one definition in the module's object (WP-1669).
- `cargo xtask gxx-dg`: an input file named in a test's options is
  compiled and linked with it instead of being probed as a flag; a
  line-0 `dg-error` or `dg-message` in a `dg-do link` test is read as an
  expected link error (a failing link passes, a linking one is
  `accept-invalid`); `dg-additional-sources` honours its selector and
  `linkonly`, `$subdir` is substituted and a missing source skips the
  case; a `dg-prune-output` that can only match a warning or note line
  no longer lifts the extra-error check or leaves a rejection
  `expect-unknown` (WP-1664, WP-1617).
- An uninitialized variable in a constexpr function or constructor
  before C++20 gets clang's C++20-extension warning (an error under
  `-pedantic-errors`). In a module interface, a declaration that names
  a TU-local entity (a signature, a variable's, member's or base's
  type, a default argument, the body of an inline function) is an
  error, as in GCC; clang only warns (docs/status/deviations.md). A use
  in an inline variable's initializer gets clang's
  `-WTU-local-entity-exposure` warning (WP-1677, WP-1678, WP-1676).
- A constexpr local whose value points into itself (a `this`
  default member initializer, a reference member, an element pointing
  at another element) is accepted at C++26, as [expr.const.init]/2-4
  makes it constexpr-referenceable from itself; clang 22 and GCC 16.1
  reject it (docs/status/deviations.md). Before C++26 it is rejected
  with clang's diagnostics. `__builtin_has_attribute` answers 1 for
  `nonstring` and `nocommon` where GCC keeps them, for `nonnull` on a
  function typedef or alias, and for `format` probed with only some
  of its arguments (WP-1680, WP-1675).
- Construction vtables of a deep single-inheritance chain below a
  virtual base are computed in time proportional to what they hold: a
  300-deep chain with a virtual destructor compiles in 0.7 s instead of
  6.8 s (release), with the same IR and vtable layouts (WP-1650). C
  parameters declared `int a[static 2]` get clang's `align` and
  `dereferenceable` (or `nonnull`) attributes (WP-1668). Under libstdc++
  the `type_info` name of a closure created by a `static`, `const` or
  unnamed-namespace variable's initializer, of an unnamed class at
  namespace scope and of an incomplete class in an unnamed namespace
  starts with GCC's `*`, so two units' twins compare unequal (WP-1679).
- Before C++20, default-initializing a class whose implicit default
  constructor leaves a member uninitialized (`struct T { int a; }; T
  t;`) in a constant evaluation is rejected, as clang does; a
  constexpr constructor that leaves a member uninitialized gets clang's
  C++20-extension warning. In a module interface, a default member
  initializer, a member function's default argument, an odr-use of a
  TU-local constant (`return &K;`) and the lambda a variable of closure
  type is initialized with are checked for exposures, as GCC does
  (WP-1685, WP-1684).
- docs/status/gxx-dg.md: the third full run of GCC's C++ testsuite at
  kiln `01c4bb2f5` passes 88.8% of the decided cases on aarch64 (50256 of
  56568; second run 87.2%) and on x86-64 (50475 of 56870; 87.1%). The
  triage splits the cases that still fail into kiln bugs with a row,
  kiln bugs without one, GCC-specific expectations and wording or
  location only, and xfail repros record a bit-field glvalue conditional
  stored as a whole storage unit and a C++98 explicit instantiation
  outside an enclosing namespace that is accepted (WP-1691).
- Wrong code: assigning through a conditional whose operands are
  bit-fields (`(c ? s.p : s.q) = v`, compound assignment, `++`) stored a
  whole storage unit and overwrote the neighbouring bit-fields; it now
  stores the selected bit-field only, at run time and in constant
  evaluation. Binding an rvalue reference to a bit-field lvalue is
  rejected (WP-1692). At C++98 an explicit instantiation outside a
  namespace enclosing the template is rejected as GCC does, so is one
  whose unqualified name is found outside the template's namespace
  (which GCC accepts in C++98), and one at class scope is rejected in
  every mode (WP-1693). Before C++20 a `new`
  or `delete` in a constant evaluation is rejected with clang's note
  (WP-1689).
- Wrong code found running GCC's C++ testsuite (WP-1694, WP-1700): a
  static flexible array member initialized with non-constant elements
  was emitted without them; `__builtin_clear_padding` left a
  `std::nullptr_t` member uncleared (so libstdc++'s
  `atomic::compare_exchange_strong` of such a struct failed) and cleared
  only the first element through a pointer to a VLA; the temporaries an
  iterating expansion statement's range reference extends lived to the
  end of the enclosing block instead of the statement; a conditional
  whose operands are vector elements was an lvalue that stored to the
  wrong element (now a prvalue, as clang makes it). A conditional of
  bit-fields of a `_BitInt` wider than 128 bits is evaluated in a
  constant expression.

## [1.2.1] - 2026-11-14

A bug-fix release: one ABI fix for x86-64 code built with AVX enabled.
Nothing else differs from 1.2.0, and nothing in it changes what
[docs/STABILITY.md](docs/STABILITY.md) promises. The gate results are in
[docs/status/release-1.2.1.md](docs/status/release-1.2.1.md).

### Fixed

- **ABI fix, x86-64 (WP-1418).** x86-64 code built with AVX enabled that
  passes or returns 256-bit (512-bit with AVX-512) vectors by value
  across a boundary with code built by another compiler, or by an older
  kiln, changes its calling convention to the standard one. With `avx`
  in the translation unit's features (`-mavx`, `-mavx2`, `-march=haswell`,
  `-march=x86-64-v3`, ...), a named 256-bit vector argument or return
  value, and a struct, union or one-element array whose only member is
  such a vector, now goes in a `ymm` register as the psABI, clang and GCC
  do, not on the stack and through a hidden return pointer; with
  `avx512f` the same holds for 512-bit vectors in `zmm` registers.
  Earlier kiln releases used the no-AVX convention whatever the
  features. kiln objects built before and after this fix do not mix for
  such functions: rebuild every object that defines or calls one. As
  in clang 21 and later, at the default `-fclang-compat=22` a class with
  a base narrower than itself (`struct D : Empty { __m256 v; }`) stays
  in memory; at `-fclang-compat=19` it goes in a register, as in clang 19.
  Vectors passed through `...`, code built without AVX, `ms_abi`
  functions and AArch64 are unchanged.

## [1.2.0] - 2026-11-14

Precompiled headers that are restored instead of parsed again, the
experimental hod back end for `-O0`, and the fixes made since 1.1.0. The
gate results are in
[docs/status/release-1.2.0.md](docs/status/release-1.2.0.md).

### Added

- The PCH options are documented and supported (WP-1404; `--help`,
  "PRECOMPILED HEADERS"): `-fkiln-pch-snapshot` (the default) and
  `-fno-kiln-pch-snapshot`, `-fkiln-pch-snapshot=write` (write the
  snapshot, replay when consuming), `=load` (restore, write none),
  `=check` (restore and replay, report the first difference), and
  `-fkiln-pch-validate=mtime` (the default: an input file with the
  recorded size and time is not read, one with another time is
  compared by content) or `=content` (every input file is compared by
  content). The release gate gains `scripts/pch-release-gate.sh`.
- The PCH contract is spec/pch.md (WP-1397): the file layout, the
  snapshot section and its versioning, the identity, the search-path
  rule, the producer, the consumer's fallbacks and their warnings. Each
  snapshot format is recorded with its schema hash in
  `crates/kiln_driver/pch-snapshot-format.txt`, and a test fails, saying
  what to bump, when the schema changes without a new format version. A
  PCH from another kiln build is never misread: another snapshot format
  or schema replays with `-Wpch-snapshot-unused`, another kiln version is
  `PCH file built from a different branch`, and kiln 1.0 and 1.1 PCHs
  are `uses an older format`; rebuild the PCH.
- Experimental `-fkiln-backend=hod` (also `KILN_BACKEND=hod`; WP-1371):
  at `-O0`, an object's module is handed, before `opt`, to the hod back
  end (github.com/christopherfretz/hod, an external executable found with
  `--hod=`, `KILN_HOD`, next to `llc`, or on `PATH`), with `opt` + `llc`
  as the fallback whenever hod declines or fails. The default stays
  `llvm`. spec/driver.md "Back-end selection".
- `-fkiln-backend=hod`: coroutine translation units are handed to hod
  before `opt` too (WP-1398): a module whose only `opt` triggers are
  `alwaysinline` and coroutines goes to hod, which compiles the
  coroutines itself; when hod declines, kiln runs the coroutine passes
  and `llc` as before. `KILN_STATS_LOG` lines gain `hod_skip`, the reason
  a job was not offered to hod. spec/driver.md "Back-end selection",
  "Compile statistics log".
- `-g`: imported entities (WP-1365, reported by hod). Using-directives,
  using-declarations and namespace aliases, at namespace and block scope,
  get clang's `DW_TAG_imported_module` / `DW_TAG_imported_declaration`, so
  gdb and lldb resolve names reached through them. Nothing changes at
  `-gline-tables-only` or without `-g`.
  spec/landed/codegen/WP-1365.md.
- `cargo xtask libcxx` cross runs (WP-1391, proposed by hod):
  `KILN_LIBCXX_TARGET=<triple>` compiles and links the suite for another
  Linux target (the `target=` feature follows; a cross target links the
  static archives of its `.toolchain/libcxx-N-root` tree),
  `KILN_LIBCXX_EXEC="<words>"` runs the test binaries and `%{exec}`
  through an executor such as `qemu-x86_64`, and
  `KILN_LIBCXX_TIMEOUT_SCALE=<n>` stretches both run limits (10 under
  emulation). Unset, nothing changes. spec/libcxx.md "Cross targets".

### Changed

- Precompiled headers are fast by default (WP-1404): a PCH now carries a
  snapshot of the compiler's whole front-end state at the end of the
  header, and a consumer restores it instead of processing the header
  again. On `<bits/stdc++.h>` a `-fsyntax-only` consumer takes
  0.57 s against 1.48 s for the replay and 0.67 s for clang 19's
  PCH ([docs/status/pch.md](docs/status/pch.md)). Whenever the snapshot
  cannot be used the consumer replays the header as before, so a build
  never fails for it: silently (a `-v` note) for the cases that replay by
  design, and with one `-Wpch-snapshot-unused` warning when the
  configuration differs (another `-std`, target, `-D` list, warning
  options, a changed input file, another kiln build). A restored
  consumer does not repeat the header's warnings. A header whose state
  at its end cannot be saved (an open global module fragment, for
  example) still gets its PCH and one warning, `precompiled header
  '<pch>' cannot carry a snapshot (<why>); its consumers process the
  header again [-Wpch-snapshot-unused]`. The PCH is larger: 35.2 MB
  for `<bits/stdc++.h>` (clang 19: 26.7 MB), 8.5 MB for four
  common headers. A PCH is a trusted artifact: it is tied to the exact
  kiln binary that wrote it and to its input files (both are checked,
  and a mismatch replays or is rejected as in clang), and it is not
  meant to be shared between builds of kiln. `-fno-kiln-pch-snapshot`
  gives the 1.1 behaviour on either side. `-Wpch-snapshot-unused` only
  reports lost time, so a plain `-Werror` leaves it a warning (WP-1397,
  as clang's `DefaultWarnNoWerror`); `-Werror=pch-snapshot-unused` makes
  it an error, and a producer that cannot save its snapshot then fails
  and writes no PCH. The PCH differences from clang are in
  [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md#precompiled-headers).
  spec/pch.md.
- The PCH snapshot (WP-1403): a consumer whose include search path
  differs from the producer's (an
  extra `-I`, another order) now restores the snapshot when every header
  lookup the prefix made finds the same file, as a user or system header,
  as before; the producer records those lookups in the PCH (section
  format version 2; a version 1 snapshot is refused and replayed). A
  prefix built from absolute paths restores from any working directory,
  and `-nostdinc*` are compared through the search list they build. A
  snapshot refused for its configuration now warns once (`warning:
  precompiled header 'p.pch' was built with a different configuration
  (<why>); the header is processed again [-Wpch-snapshot-unused]`, on by
  default) and replays; `-v` names the first lookup that changed.
  spec/pch.md "Lookup-tolerant search path".
- `-g` (the default limited kind) describes a class this unit never
  required complete as a declaration, as clang does
  (`isCompleteDefinitionRequired`, WP-1389): a class used only through
  pointers, references or typedefs is completed by the debugger from the
  unit that requires it. Standard-library units shrink to clang's
  size (`<string>`: 16784 -> 15042 bytes of `.debug_info`, clang 19
  15126). A using-declaration of a function with a deduced return type
  now follows clang's emission point. Nothing changes without `-g`.
  spec/landed/codegen/WP-1389.md.

- Consteval-only values follow P4101R1 (the working draft's value-based
  model) instead of P2996R13's consteval-only types (WP-1328, first
  part). What is ill-formed is now decided by value: an immediate
  object (one holding a non-null reflection, or a pointer to an
  immediate function or into an immediate object) must be a `constexpr`
  variable, a template parameter object, or live within a constant
  expression, and an expression naming one is an immediate constant
  expression, so it escalates or is an error outside an immediate
  function context. Newly accepted: variables, members and pointers
  whose reflections are all null (`std::meta::info x;`,
  `thread_local info t;`), non-`constexpr` references bound to an
  immediate object, and run-time reads of the other members of a
  `constexpr` object whose reflections are null. Newly rejected: an
  immediate object used by an odr-use before its definition. Still
  rejected, as in 1.1.0: a run-time read of a member of an immediate
  object (`const char* n = e.name;`). Wording: "consteval-only value"
  replaces "consteval-only type". These are divergences from GCC 16.1,
  listed in [docs/status/deviations.md](docs/status/deviations.md).
- P4101R1, second part (WP-1361). Newly accepted (each rejected by
  1.1.0 and GCC 16.1): run-time `std::meta::info` objects, which hold
  the null reflection and are emitted as a pointer-sized null, passed
  and returned like `std::nullptr_t`; non-`consteval` functions with
  `info` in their type (parameters, return types, members, virtual
  functions, lambdas, templates, function and member pointers);
  `constexpr` pointers to immediate functions (`constexpr auto b =
  plus1;`, arrays and aggregates of them, `constexpr auto e = g();`)
  and calls through them in constant expressions (P3603); run-time
  `__builtin_bit_cast` from or to `info`, now trivially copyable,
  trivial and POD as a scalar type (a constant-evaluated one is "not a
  constant expression"). Newly rejected: a consteval override of a
  non-consteval virtual function in a class with an `info` member
  ([class.virtual]/18 as the working draft words it; a system header
  is exempt, so libstdc++ 16.1 `<meta>` still compiles). Changed:
  `__cpp_consteval` is 202606L with reflection enabled (202211L with
  `-fno-reflection`); immediate-escalation notes name the callee
  unqualified and say "evaluates the address of an immediate function
  'operator()'" for a lambda call operator, as clang 19/22 do; a
  default argument holding a consteval-only value is reported at the
  call that uses it.

### Removed

- The experimental PCH declaration image (WP-1397). Its option,
  `-fkiln-pch-image[=write|check|load]`, is accepted and ignored with
  `warning: '-fkiln-pch-image' is ignored: the precompiled header
  snapshot replaced it [-Woption-ignored]`; `-fno-kiln-pch-image` is
  accepted silently. The snapshot covers everything the image carried,
  and the PCH is the same with or without the option. The module-file
  declaration image (`-fkiln-bmi-image`) is unchanged, and module files
  are byte-identical. `cargo xtask test --pch-diff` keeps `replay` and
  `snapshot`; `load` and `check` are gone with the image.

### Fixed

- PCH snapshot hardening (WP-1396, WP-1399). A prefix file that changes
  after the consumer's check (a same-size edit with its time put back,
  or any edit under `-fno-validate-pch`) ends the compile with `fatal
  error: file '<f>' has been modified since the precompiled header
  '<pch>' was built` instead of compiling against text it did not check;
  a damaged lookup log or section is refused and replayed, never
  misread. A pending `#pragma weak` (also `weak alias = target`) and a
  pending `#pragma redefine_extname` cross the PCH as they do with
  `-include`; a header that ends inside `#pragma clang attribute push`
  is an error, as in clang.
- Sema correctness (WP-1405). In C++ a variable length array parameter
  keeps its type, so an out-of-line member definition, a redeclaration or
  a friend whose VLA parameter differs no longer matches (as in clang). A
  lambda cannot implicitly capture a member of a block-scope anonymous
  union. A class or variable template partial specialization whose
  non-type parameter's type differs from the primary's no longer matches
  by converting the value ([temp.deduct.type]/20, as GCC). Calling a
  deprecated member template by name warns for the template, then the
  specialization. Clang's wording for partial pack lengths with explicit
  arguments, a deduced template that does not match, constraint notes on
  `sizeof...` and folds, `-Wpointer-arith` on pointers to a zero-size VLA,
  and the `aka` of a pointer to a typedef'd VLA.
- Sema correctness (WP-1359, WP-1334, WP-1386). `Z<TTs<Us>...>` in a
  member template of a class template with a template template parameter
  pack `TTs` is expanded (deduction, explicit arguments, return types,
  requires-clauses; mangled with clang's `_SUBSTPACK_`) instead of being
  rejected as not implemented. In a template, `this->sm` naming a
  `constexpr` static data member of dependent type that holds a
  reflection is a consteval-only leaf in each instantiation. A variably
  modified type is no template argument, so a coroutine with a variably
  modified parameter is an error as in clang. In C, two pointers to
  variable length arrays of compatible element types can be subtracted.
- Coroutine fixes (WP-1374, found by the hod project). A coroutine's own
  parameter objects are kept out of the coroutine frame, as clang 22
  does, so a parameter the ramp destroys after the frame is freed (a
  `trivial_abi` class, or one whose copy into the frame throws) no
  longer reads freed memory. The return object is kept out of the frame
  when a postcondition names it, so `post(r: ...)` checks it after the
  coroutine completed in its ramp. A variable length array in a
  coroutine is the error "variable length arrays in a coroutine are not
  supported" (as clang), and a call to `__builtin_alloca`, `alloca` or
  their aligned forms in a coroutine is an error too (stricter than
  clang, whose sema accepts it); both used to stop the build in LLVM
  ("Coroutines cannot handle non static allocas yet"). One LLVM bug
  remains: when `get_return_object()` throws, LLVM can keep the ramp's
  exception slots in the freed frame
  ([docs/KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md)).
- A class-type (or array) non-type template argument with a pointer or
  reference subobject designating a string literal, `__func__`, a
  temporary or a `typeid` result (`X<T{"x"}>`, at any depth: members,
  bases, array elements, a union's active member) is now rejected, as
  [temp.arg.nontype]/6 requires and clang and GCC do (WP-1362; a
  `fixed_string` holding a `char[N]` copy stays valid). A top-level
  `__func__` argument is named "predefined '__func__' variable", as
  clang does.
- An error in a non-type template argument of a template-id formed by an
  instantiation is reported at the argument, not at a stale location of
  another template-id or at the template name (WP-1362).
- A reference template argument naming a bit-field is reported as
  "reference cannot bind to bit-field in converted constant expression"
  (clang's wording) instead of as binding a temporary (WP-1362).

## [1.1.0] - 2026-11-12

C mode, and the fixes made since 1.0.2. The gate results are in
[docs/status/release-1.1.0.md](docs/status/release-1.1.0.md).

### C mode

kiln compiles C. Its C behaviour is tested against clang (`-x c`),
diagnostic wording included. What is not done is in
[docs/KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md#c-mode), and the
measurements are in [docs/status/c-mode.md](docs/status/c-mode.md).

- Drivers and dialects: `kiln` compiles `.c` (and `.h`, `.i`) as C, and
  `-x c` selects C under either driver. `kiln++` compiles a `.c` file as
  C++, with clang++'s deprecation warning. `-std=c89` (`c90`,
  `iso9899:1990`), `c99`, `c11`, `c17` (`c18`), `c23` (`c2x`), each
  with its `gnu` dialect; the default is `gnu17`, as in clang 19. C has
  its own lexing (no C++-only punctuators, user-defined literals or
  alternative tokens; no `//` comments in strict C89), C keywords
  (`_Imaginary` and `_Decimal32/64/128` are rejected as unsupported
  types, as in clang), each standard's identifier characters for UCNs,
  clang's C predefined macros and feature-test answers
  (`__has_c_attribute`; `__has_cpp_attribute` is C++ only), and C
  linkage (unmangled names, `fn.var` static locals),
  so C and C++ objects link together (WP-1275, WP-1290).
- Assembly inputs (WP-1331): `.s` (`-x assembler`) is assembled and
  `.S` / `.sx` (`-x assembler-with-cpp`) preprocessed by kiln in
  assembler-with-cpp mode (`__ASSEMBLER__`, `#` comments and `'` passed
  through) and then assembled, by `-c` or in a link, mixed with C and
  C++ inputs, with `-Wa,` / `-Xassembler` passed to the assembler (the
  LLVM installation's `clang++ -c -x assembler`). `-E`, `-S` and
  `-fsyntax-only` on a `.S` write the preprocessed text; on a `.s` they
  warn `'assembler' input unused`, as clang. Before, `-c x.s` warned
  `'linker' input unused`, wrote no object and exited 0.
- `<tgmath.h>` compiles in every C dialect (WP-1331): before C23 a
  function declared with only `...` is accepted when it is
  `overloadable`, as clang does; before, the header was rejected below
  `-std=c23`, including at the default `gnu17`.
- `-std=` takes every spelling clang 19 and 22 take, with their meaning
  (WP-1331): `-ansi` (`c89` for C, `c++98` for C++; the last of it and
  `-std=` wins), C94 `iso9899:199409` (`__STDC_VERSION__ 199409L`,
  digraphs), `c2y` / `gnu2y` (`202400L`), `iso9899:199x` and
  `iso9899:201x`; `iso9899:2024` is invalid at `-fclang-compat=19`, as in
  clang 19. Strict `-std=c89` no longer lexes digraphs. OpenCL and HLSL
  standards are "not allowed with 'C'" (or `'C++'`), and an invalid value
  lists the language's standards in notes, as clang does.
- `#embed` in C (WP-1331): no warning at `-std=c23`/`gnu23` and later
  (only `-Wpre-c23-compat`), and "#embed is a C23 extension" before C23,
  as clang 19/22; before, every C dialect warned "#embed is a Clang
  extension", which broke `-Werror` C23 builds.
- C23 `_BitInt` literal suffixes `wb` / `uwb` (WP-1331, any of clang's
  spellings: `WB`, `uWB`, `wbU`, ...): the type is the narrowest
  `_BitInt` holding the value (`0wb` is `_BitInt(2)`, `0uwb`
  `unsigned _BitInt(1)`), in code and in `#if`, with clang's
  "a C23 extension" warning before C23 and `-Wpre-c23-compat` from C23
  on; C++ still rejects them, as clang. Before, they were "invalid
  suffix". A literal over 128 bits is still "too large" on x86-64, where
  clang accepts it.
- C semantics, each where C differs from C++ (WP-1276, WP-1285 to
  WP-1287, WP-1301, WP-1311):
  - conversions: `void *` to and from any object pointer, integer and
    pointer conversions and incompatible pointer types diagnosed as
    clang does (`-Wint-conversion` is an error by default;
    `-Wincompatible-pointer-types` is an error by default, as in clang
    22, and a warning at `-fclang-compat=19`), pointer casts to narrower
    integers, `void *` and function-pointer arithmetic (GNU), C pointer
    comparisons and `?:` composite types, no C++ narrowing in brace
    initializers or case labels;
  - types: character literals are `int`, string literals are not
    `const`, `!`, comparisons and `&&`/`||` yield `int`, an enumeration
    with no negative enumerator promotes to `unsigned int`, `_Generic`
    matches by C compatibility;
  - declarations: the separate tag name space, tentative definitions
    (`-fcommon` and the `common` attribute), C99 and GNU89 `inline`
    (`-fgnu89-inline`), functions without a prototype, K&R
    definitions, implicit `int` and implicit function declarations
    (warnings in C89, errors from C99, as in clang), implicit
    declarations of the C library functions clang predeclares, no
    overloading (`__attribute__((overloadable))` keeps it), and
    prototype-scope tags and enumerators;
  - arrays and objects: variable length arrays, `[static N]`,
    `[restrict]` and `[*]` in array parameters, compound literals as
    lvalues (and file-scope compound literals as static objects),
    initialization of a `char` array by a string that exactly fills
    it, flexible array members initialized in static objects (GNU);
  - static initializers fold what clang folds (address constants
    through casts and offsets, pointer and label-address differences,
    IEEE floating results), and a C static is never initialized at run
    time: a non-constant initializer is clang's error;
  - statements: `goto` past an initialized declaration (but not into
    the scope of a VLA), and falling off the end of a non-void function
    without a trap (C only makes using the value undefined);
  - C99, C11 and C23 constructs: `_Bool`, `_Complex`, designated
    initializers, `_Static_assert`, `_Noreturn`, `_Alignas`, `_Alignof`,
    `_Thread_local`, `_Atomic`, anonymous structs and unions, C23
    `bool`/`true`/`false`, `nullptr`, `constexpr` objects, `auto`,
    `typeof`/`typeof_unqual`, `enum E : T`, `static_assert` without a
    message, `= {}`, `[[attributes]]` and `_BitInt(N)`.
- GNU C extensions, as clang implements them: statement expressions,
  `typeof`, `?:` with an omitted middle operand, case ranges and
  designator ranges, labels as values and computed `goto`, local labels
  (`__label__`), old-style `field:` designators, zero-length arrays,
  `transparent_union`, `cleanup`, `packed`, `__int128`, vector types,
  inline assembly and `__builtin_types_compatible_p` (WP-1276,
  WP-1287, WP-1288, WP-1290).
- What builds: five C projects with their own build systems pass their
  tests with kiln as the C compiler: zlib 1.3.2, sqlite 3.54.1, Lua
  5.4.8, c-ares 1.34.9 and zstd 1.5.7 (2026-11-11). GCC 16.1's
  `gcc.c-torture` suites at `-std=gnu23`, `-O0` and `-O2`: 6912 of 7572
  cases pass, against 6887 for clang 19 (2026-11-11, kiln at
  `-fclang-compat=19`). Every case kiln fails, clang 19 fails too
  (WP-1277, WP-1282, WP-1295, WP-1301, WP-1304).
- Diagnostics for the C-only rules are clang 22's, or clang 19's with
  `-fclang-compat=19`, including `-Wstrict-prototypes`,
  `-Wdeprecated-non-prototype`, `-Wincompatible-library-redeclaration`,
  `-Warray-parameter`, `-Wsizeof-array-argument` and
  `-Wsizeof-array-decay` (the last two in C++ too), C types printed as C
  (`struct S`, `_Bool`) (WP-1312).
- Linking: `kiln` links as `clang` does, so a C program does not pull
  in libstdc++ or libm; link C++ objects with `kiln++` (WP-1282).
- Precompiled C headers: `-x c-header` (or a `.h` input under `kiln`)
  writes a PCH that a C compile takes with `-include-pch` or by the
  `-include` probe (WP-1275, WP-1303).
- C mode matches clang on excess initializers (a -Wexcess-initializers
  warning, an error only under `-pedantic-errors`; the extra clauses are
  dropped and never evaluated), rejects `extern "C"` ("expected
  identifier or '('"), treats every `?:` as a non-lvalue, and rejects
  unary `+`, `-` and `~` of an array or function (WP-1318).

### Added

- Precompiled headers: kiln's PCH works as in 1.0 (`-x c++-header`,
  `-emit-pch`, `-include-pch`, and now `-x c-header`): by default the
  consumer validates the PCH and then replays the header's tokens, so a
  PCH build costs what the same build with `-include` costs. 1.1.0 adds
  an experimental serialized form behind
  `-fkiln-pch-image[=write|check|load]` (`-fno-kiln-pch-image`), off by
  default: the producer also writes the header's preprocessor state
  and, when it can carry every declaration of the header, a
  declaration image; a `load` consumer then builds the declarations
  from the image instead of parsing the header, and `check` builds both
  ways and reports the first difference. A header holding anything the
  image cannot carry, and every C header, gets no image, and its
  consumers replay it; the two paths are never mixed. The image
  does not yet carry most standard library headers, so real prefixes
  still replay ([docs/status/pch.md](docs/status/pch.md)). It is
  planned as the default for 1.2.0 (spec/driver.md "The declaration
  image", WP-1280, WP-1036, WP-1293).
- GNU extensions in C++ too: local labels (`__label__`), old-style
  `field:` designators (`-Wgnu-designator`),
  `__builtin_extract_return_addr`, `__builtin_frob_return_addr` and
  `__builtin___clear_cache` (WP-1288).
- Driver: `-rpath <dir>` is passed to the link; `-Wa,<args>` and
  `-Xassembler <arg>` take the integrated assembler's options clang
  takes (`--noexecstack` and others) (WP-1288).
- Profile-guided build of kiln itself: `cargo xtask build --pgo` and
  `cargo xtask dist --pgo` build instrumented, train on a fixed corpus
  from `bench/`, merge with `llvm-profdata` (rustc's LLVM major, found in
  kiln's LLVM or rustup's `llvm-tools`) and rebuild with the profile. That
  is about three times the build time, for a faster compiler with the
  same memory use. `cargo xtask pgo-profile --out <file>` is the pre-step
  alone, for a packaging system that runs its own `cargo build --release`
  with `-Cprofile-use=<file>`. `cargo xtask pgo-train` is the training
  alone. Nothing changes without the switch (README.md "Profile-guided
  build", WP-1308).
- `-fkiln-memory-report` has two exact rows for constant evaluation:
  `oven.heap-peak`, the most evaluation memory held at once in the
  translation unit (memory freed again during an evaluation still counts),
  and `oven.static-peak`. The total counts them instead of the capacity of
  the Oven's memory buffers, now shown as `oven.mem.capacity` outside the
  total (spec/oven.md "Memory report: the Oven's peaks", WP-1315).

### Changed

- The experimental declaration image of module files and PCHs
  (`-fkiln-bmi-image`, `-fkiln-pch-image`; both off by default) carries
  more of C++: locations in other files and in macro expansions,
  declaration attributes, linkage specifications, inline and unnamed
  namespaces, class, alias and variable templates with their
  specializations and member templates, friend templates, explicit
  instantiations, constraints, deduction guides, expressions in types
  and template arguments, block-scope `extern` declarations and
  `static_assert` in templates. Whatever it does not carry falls back
  to the 1.0 replay. `-fkiln-bmi-image-census` prints, per reason, what
  a unit's image would refuse (WP-1070, WP-1278, WP-1279, WP-1283,
  WP-1284, WP-1292, WP-1293, WP-1300, WP-1307, WP-1310).

### Fixed

- Compile time: a large braced initializer whose elements name
  constant variables (a generated table such as `{names[3], 4}, ...`
  over a `constexpr` array, or `{v, v, ...}`) was quadratic in its
  element count. Since 1.0.0 that included elements that subscript a
  constant array or access a member of one, so an 8,000-element constant
  table took 1.2 s instead of 0.5 s, and 16,000 elements 2.8 s; it is
  linear again (1.0 s at 16,000) (WP-1335).
- C++: unary `+` of a function (`+fn`) is a function pointer instead of
  an error, and `-`/`~` of an array or function report the decayed
  pointer type, as clang (WP-1318).
- Crash: a GNU binary conditional whose condition is a logical,
  relational or `!` expression (`(a || b) ?: c`) no longer stops code
  generation with the internal error "phi operand %N is defined", in C
  and C++ (WP-1288).
- Crash: an `asm` statement with a `_Complex` operand no longer crashes
  the backend; the operand is passed indirectly, as clang does
  (WP-1288).
- `__builtin_constant_p` of a value that is not a constant expression
  is left to the optimizer (`llvm.is.constant`), as in clang, so it is
  1 once inlining makes the argument constant. It was always 0
  (WP-1288).
- AArch64: the NEON table builtins `vqtbl2` to `vqtbl4`, `vqtbx1` to
  `vqtbx4`, `vtbl3`, `vtbl4` and `vtbx1` to `vtbx4` were "not supported
  in code generation". They are lowered as clang 19 lowers them
  (WP-1288).
- Parsing: a later declarator of a group may begin with GNU attributes
  (`void f(void), __attribute__((noreturn)) g(void);`), in a member
  declaration too (WP-1301). A compound literal after `sizeof` or
  `alignof` (`sizeof (struct P){ 0 }`) is the operand expression, not a
  type-id followed by a stray brace (WP-1287).
- Accepts-invalid:
  - a `static` namespace-scope variable after a declaration with
    external linkage (a block-scope `extern` included), and a
    non-`static` one after a `static` first declaration, are errors
    ([dcl.stc]/4); a block-scope `extern` declaration now redeclares a
    later declaration in any block of its namespace ([basic.link]/6)
    (WP-1293);
  - a function whose first declaration lacks `[[noreturn]]` while a
    later one has it is an error ([dcl.attr.noreturn]/1) (WP-1311);
  - a `reinterpret_cast`, or a C-style cast performing one, in the
    initializer of a `constexpr` or `constinit` variable is an error
    ([expr.const]/5.15). The same initializer of a variable that is
    neither is still static data, with no guard or dynamic
    initialization (WP-1295);
  - pointer arithmetic on a pointer to a variable length array (the GNU
    extension in C++) is not a constant expression (WP-1287).
- Module and PCH outputs: `--precompile -o /dev/null` or
  `-emit-pch -o /dev/null` (any path that exists and is not a regular
  file) is written in place, as clang does. Run as root, kiln replaced
  `/dev/null` with a regular file (WP-1281).
- Diagnostics: an error in an `#if` expression has clang's caret
  ranges (WP-1290).
- **Source-compatibility note: previously accepted code is now
  rejected.** A run-time use of an expansion-statement (`template for`)
  element variable whose type holds a reflection was accepted:
  `template for (constexpr auto e : plan) std::puts(e.name);` with
  `struct E { std::meta::info r; const char* name; }`. It is ill-formed
  (P2996R13 [expr.const]: `e` is an expression of consteval-only type
  outside a constant-evaluated context), as the same use of a plain
  `constexpr E e = plan[0];` already was, and is now rejected with the
  same "consteval-only expressions are only allowed in a
  constant-evaluated context" in every expansion form, for `constexpr
  const auto&` and `constexpr auto&&` element variables, for a
  structured-binding element declaration, and in function templates
  (also for a `constexpr T x` of a function template instantiated with
  such a class, and a binding of a `constexpr` structured binding of
  one). GCC 16.1 rejects it too. Write `constexpr const char* name =
  e.name; std::puts(name);` instead: the read is then inside a constexpr
  variable's initializer. No file in kiln's own tree relied on the old
  acceptance (WP-1330).

### Testing and tooling (not user-visible)

- The OSS harness builds C with kiln (`kiln-cc`, a per-project `c` key,
  per-language TU counts), with the five C rows above (WP-1277).
  `cargo xtask gcc-torture` runs GCC 16.1's `gcc.c-torture` suites
  through kiln, GCC and clang and writes the generated tables of
  docs/status/c-mode.md (WP-1277, WP-1282). The `tests/c/` corpus has
  clang 19 `-x c` as its oracle (WP-1275).
- PCH: `cargo xtask test` and `cargo xtask libcxx` take
  `--pch-diff load|replay|check`, a differential of the image and the
  replay path, run over a corpus slice in `cargo xtask ci` (WP-1036).
  `cargo xtask bench bench/pch` measures kiln's PCH against clang 19's
  and writes docs/status/pch.md, judging kiln's accounted memory rather
  than peak RSS (WP-1294, WP-1303).
- `cargo xtask bench` judges every kiln entry of `frontend`, `oven`,
  `overload` and `reflect` on kiln's accounted memory (the
  `-fkiln-memory-report` total, deterministic) at 2%, from one extra
  unmeasured compile, beside the RSS gate; the table shows `acct MB` and
  a `judged` cell per row. A kiln version bump no longer makes kiln's own
  baselines advisory: since the 1.0.0 bump every main-group comparison
  had been advisory and no gate judged anything. The four groups are
  re-recorded. A reflection shape's `--gcc-toolchain=` path is recorded
  as a placeholder (spec/bench.md, WP-1315).

## [1.0.2] - 2026-11-11

A bug-fix release: fixes found while building downstream code,
each with a test. Nothing in it changes what
[docs/STABILITY.md](docs/STABILITY.md) promises.

### Fixed

- Wrong code: the default member initializers of a member class template
  were lost when a member declaration of the enclosing class instantiated
  the template before the end of that class
  (`struct Outer { template <class T> struct F { bool set{false}; T v; }; F<bool> f; };`).
  A constructor or aggregate initialization then left those members
  uninitialized. The initializer is now found at its first use; a use
  before it is parsed is the error it is for a non-template class
  ([class.mem.general]/8).
- Linking against libstdc++: a member explicitly defaulted on its first
  declaration is defined where it is used even when its class has an
  explicit instantiation declaration, as clang does (`linkonce_odr`).
  `std::filesystem` directory iteration failed to link without it.
- Debug info: a constexpr member of an explicitly instantiated class
  template (`template class std::vector<T>;`) could be emitted twice
  when an earlier member called it, and with `-g` LLVM then dropped the
  translation unit's debug info.
- Debug info: an explicit instantiation definition of a class template
  (`template struct V<int>;`) completes the specialization's type and
  keeps it in the compile unit's retained types, as clang does. The type
  was described only if a member that referred to it was emitted.
- Linking: a function called in the operand of `typeid` whose result is a
  glvalue of polymorphic class type is odr-used, so it is defined or
  instantiated: `typeid(*p)` with a class template's member `operator*`
  no longer leaves an undefined symbol at link time. A non-polymorphic
  operand still names nothing it odr-uses ([expr.typeid]/3).
- Overload resolution: a comparison whose regular and reversed rewritten
  candidates tie (`a < b` through `operator<=>(const Base&)`, or `a == b`
  through the pre-C++20 `operator==(const Base&)`) is a substitution
  failure in a requires-expression, a concept or a SFINAE'd signature, as
  in clang and GCC; outside SFINAE it is still accepted with
  `-Wambiguous-reversed-operator`.
- Lookup: the namespace-name of a using-directive or of a namespace alias
  is looked up among namespaces only ([basic.lookup.udir]). A class of
  the same name in a nearer scope no longer gives "expected namespace
  name".
- Constraints: a function's constraints are checked from the function, so
  a hidden friend's trailing requires-clause may name a private member of
  the befriending class. Such a friend was dropped from overload
  resolution, and a deduced-return template was chosen in its place.
- Placement new: a placement parameter of type reference to a base class
  accepts an argument of a derived class
  (`operator new(std::size_t, Allocator &)` with a derived allocator).
- Abstract classes: binding a reference to an abstract class from an
  object of an unrelated class through a converting constructor is
  ill-formed ([class.abstract]/3), and a substitution failure where one
  is allowed. GoogleTest's printer selection relied on it.
- Parsing: in `X<args>::name`, `name` is classified in the explicit
  specialization the template-id names when every argument is a decimal
  literal or `sizeof(name)`. Nested `BOOST_SCOPE_EXIT` blocks need it.
- Warnings:
  - a comparison or conditional expression with an unnamed enumeration
    warns under `-Wdeprecated-anon-enum-enum-conversion`, as in clang, so
    `-Wno-deprecated-anon-enum-enum-conversion` silences it;
  - `-Wcomment` no longer reports a multi-line `//` comment when the
    spliced-in line is itself a comment.

## [1.0.1] - 2026-11-11

A bug-fix release. Nothing in it changes what [docs/STABILITY.md](docs/STABILITY.md)
promises.

### Fixed

- Reflection mangling (the ABI note in
  [docs/STABILITY.md](docs/STABILITY.md#covered-stable-within-a-major-version)): two
  different dependent reflected template-ids could get the same symbol
  (`^^AT<T>` and `^^TT<T*>`, and `^^F<T,int>` and `^^F<T,long>` in gcc
  mode). They no longer collide (WP-1250). GCC 16.1's spelling is used
  wherever it cannot collide. Three of its spellings lose information,
  and GCC itself fails to assemble the resulting overload pairs: a
  dependent function template-id without its arguments, a qualified
  variable template-id without its qualifier, and an alias template-id
  whose aliased type does not pin down the alias's arguments. kiln keeps
  its own spelling in those three cases, so the names differ from GCC's
  there; spec/abi.md §8.14 lists them. A reflected alias whose parameter
  appears only in a non-deduced context now gets GCC's `ta` form when
  its argument is dependent, so it links with g++-16 (WP-1260). A value-dependent reflection is no longer evaluated before
  instantiation (WP-1260).
- A consteval-only reference in a template is checked again in each
  instantiation. A dependent initializer such as
  `constexpr bool b = m == members[0];` in a `template for` body is no
  longer rejected (WP-1263, P3032R2).
- A failed `consteval` block in a lambda body leaves the lambda valid
  (WP-1257). A failed `static_assert` in a lambda body no longer stops
  evaluation, so a second refusal is reported too (WP-1247).
- Diagnostics:
  - When a reflection query triggers an instantiation error, the
    diagnostic names the consteval call frames (WP-1248). Those frames
    still show under copy elision and nesting, and spec names keep their
    template arguments (WP-1258).
  - Text the program provides (an uncaught exception's `what()`,
    attribute messages, reflected names) is escaped as clang escapes it
    (WP-1259).
  - An uncaught exception's `what()` keeps the characters read before a
    fault, and its length cap does not split a UTF-8 sequence (WP-1251).
  - An invalid escape in an unevaluated string (a `static_assert`
    message, `[[deprecated]]`, `[[nodiscard]]`, `extern "…"`, asm) no
    longer causes follow-on errors. The construct is dropped, as in
    clang 22. Escape diagnostics quote the whole escape and use clang 22's
    source ranges (WP-1268).
  - Column widths and the escaping of unprintable characters use LLVM
    22's Unicode 15.1 tables, so an unassigned code point is shown as
    `<U+XXXX>` as clang shows it (WP-1268).
- Invalid UTF-8 in an ordinary string or character literal is the
  `-Winvalid-source-encoding` warning, not an error, as in clang
  (WP-1267).
- Under `-fkiln-source-path-style=gcc`, header paths are spelled as
  g++-16 spells them (the `-I` directory exactly as given, `"../x.h"`
  relative to the includer). This is the name that `source_location` and
  `std::meta::source_location_of` report (WP-1262).
- C++20 modules: the experimental declaration image
  (`-fkiln-bmi-image`) now covers imports, partitions and
  using-declarations (WP-1068).

### Testing and tooling (not user-visible)

- The harness can run GCC 16.1 as the compiler under test
  (`--compiler $KILN_GCC`). It runs clean over the reflection and
  contracts tests (WP-1249), and every harness command maps its flags for
  GCC (WP-1261, WP-1266). Test compiles pass `-fno-crash-diagnostics`
  (WP-1264).
- The clang oracle retries once when a compile dies on a signal
  (WP-1254).
- The sweep workflow's `oss` job fails when it produces no report
  (WP-1241). It runs as one `oss-matrix` job over the `sweep = true` rows
  of `projects.toml` (WP-1265).
- `release.yml` uploads the dist archives from the workspace, and can be
  started by hand as a dry run (WP-1253).
- Spec notes with pinning tests: `type_of(reflect_constant(^^int))`
  (WP-1255), and `reflect_constant` of a function reflection's value,
  which instantiates nothing (WP-1252).

## [1.0.0] - 2026-11-10

The first release. This section summarises what kiln 1.0 does. Measured
results are in [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md), and the
limits are in [docs/KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md).

### Language

- C++98 through C++23, and C++26 as in the Croydon DIS draft: 260 of the
  261 rows of [docs/STANDARD_SUPPORT.md](docs/STANDARD_SUPPORT.md) are
  done. The one partial row is P2786 (trivial relocatability), which was
  removed from C++26 at Kona and is not in the DIS.
- C++26 static reflection (P2996, `<meta>`), on by default at
  `-std=c++26` (`-fno-reflection` turns it off). The `<meta>` header is
  GCC 16.1's libstdc++ one, selected with `--gcc-toolchain=`; libstdc++
  14 and libc++ 22 do not ship it. When `#include <meta>` is not found at
  C++26, a note names the GCC installation (or libc++) kiln selected, and
  a GCC 16 found through `g++-16` or `g++` on `PATH`.
- C++26 contracts (P2900): `pre`, `post`, `contract_assert`, the four
  evaluation semantics (`-fcontract-evaluation-semantic=`), and a
  replaceable violation handler.
- C++26 erroneous behaviour (P2795): at `-std=c++26` an uninitialized
  automatic variable (up to 4096 bytes) is zero-filled at its
  declaration. clang 22 does not do this. `[[indeterminate]]` on the
  variable, or `-ftrivial-auto-var-init=uninitialized`, opts out.
- C++20 modules, header units and `import std;`, in one invocation or in
  clang's two-step build: `--precompile`, `-fmodule-output`,
  `-fmodule-file=`, `-fprebuilt-module-path=`. kiln's module files are
  its own format. The declaration image (`-fkiln-bmi-image`, which builds
  an imported module from a serialized image instead of replaying it) is
  experimental and off by default; it does not yet cover `import std;`.
- Dependency scanning: `kiln-scan-deps` (also installed as
  `clang-scan-deps-22` and `clang-scan-deps`) writes P1689r5, so CMake
  3.28+ with Ninja builds C++20 module targets unchanged.
- Coroutines, exceptions, RTTI, `thread_local`, and clang's and GCC's
  common extensions and builtins.

### Constant evaluation (the Oven)

- All constant evaluation (`constexpr`, `consteval`, `static_assert`,
  template arguments, reflection) runs in the Oven, kiln's bytecode
  evaluator. It has exact per-evaluation budgets for steps, depth and
  live memory (`-fconstexpr-steps=`, `-fconstexpr-depth=`,
  `-fconstexpr-memory=`), and memory freed during an evaluation is
  reclaimed during that evaluation.
- On kiln's benchmark corpus, compared with clang 19: geometric mean
  0.21x the time and 0.17x the peak memory
  ([docs/status/perf.md](docs/status/perf.md)).
- Reports: `-fconstexpr-report=` (NDJSON per evaluation),
  `-fkiln-instantiation-report`, `-fkiln-memory-report`.

### Standard libraries and compatibility

- libc++ 22.1.8 test suite at `-std=c++26`: 99.4%. libc++ 19.1.7: 98.3%.
  Every public libstdc++ 14 header compiles at `-std=c++20` and
  `-std=c++26`.
- 47 open-source projects built with their own build systems and test
  suites, including all of LLVM, Boost, folly, Abseil, DuckDB and CMake:
  46 at parity with clang 19 or better on every test; the Boost
  metaprogramming libraries match clang 22.
- clang-compatible command line and predefined macros. CMake and
  autotools work unchanged. kiln reproduces clang 22 by default and
  clang 19 with `-fclang-compat=19`.

### Code generation and tools

- Writes LLVM IR as text and drives LLVM's tools. It never links against
  LLVM. Supports LLVM 22 (preferred) and LLVM 19, found on its own
  (`--llvm-dir=` and `KILN_LLVM_DIR` name one); `--version` and `-v`
  print the LLVM in use.
- Itanium C++ ABI as clang implements it, on Linux aarch64 and x86_64.
- `-O0` to `-O3`, `-Os`, `-Oz`; LTO (`-flto`, `-flto=thin`);
  floating-point model flags; AArch64 branch protection.
- DWARF debug information (`-g` and its levels, `-gdwarf-N`) that gdb and
  lldb read as they read clang's.
- Sanitizers: address, hwaddress, thread, memory, leak, fuzzer, and
  undefined behaviour.
- Coverage: `--coverage` (gcov) and `-fprofile-instr-generate`
  counters. Coverage mapping and PGO are not in 1.0.

### Robustness and distribution

- An internal compiler error prints a report and writes a reproducer
  (`.ii` and `.sh`) instead of a panic
  ([docs/REPORTING-BUGS.md](docs/REPORTING-BUGS.md)). kiln runs out of
  stack only as a diagnostic.
- Every crate is `#![forbid(unsafe_code)]`. The MSRV is Rust 1.95.
- Release archives from `cargo xtask dist`: relocatable,
  `kiln-<version>-<triple>.tar.xz` with a stripped binary, plus a
  `-symbols` archive and `SHA256SUMS`.

### Fixed in the final release candidate

These landed after the first 1.0 release candidate was measured.

- x86 builtins: every x86 builtin that clang lowers to generic IR is now
  lowered (AVX and AVX2 extract, insert and `perm2x128`, F16C, the FMA
  family and more). The builtins kiln declares but cannot lower went
  from 595 to 23 (`maskmovq`, Key Locker, the AMX internals), and those
  23 answer `__has_builtin` with 0. A call of an x86 builtin sets
  `min-legal-vector-width`, which fixes an LLVM backend crash at
  `-march=skylake-avx512 -O2`. OpenCV's AVX2 dispatch TUs now compile
  (WP-1242).
- Reflection: `extract` of a function now instantiates and odr-uses it
  (WP-1244).
- Constant evaluation: an uncaught exception in a constant evaluation
  prints its `what()` whole, up to 64 KiB, after which it ends with
  "… [N more characters]" (WP-1245).
- Reflection: `^^` accepts operator, literal-operator, conversion and
  dependent template-ids, such as `^^ns::operator==<int>` (WP-1246).
- Reflection: `members_of` leaves out members whose type is an undeduced
  placeholder, and `type_of` on one throws, as in GCC.
  `display_string_of` prints requires-clauses as GCC 16.1 does
  (WP-1243).

## Before 1.0

Before 1.0 kiln was developed in the open on `main`, at version 0.0.1,
with no tagged releases. The history is in the git log, the milestones
in [docs/ROADMAP.md](docs/ROADMAP.md), and each work package's record in
[docs/BACKLOG.md](docs/BACKLOG.md) and `spec/landed/`.

[1.0.2]: https://github.com/christopherfretz/kiln/releases/tag/v1.0.2
[1.0.1]: https://github.com/christopherfretz/kiln/releases/tag/v1.0.1
[1.0.0]: https://github.com/christopherfretz/kiln/releases/tag/v1.0.0
