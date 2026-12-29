## Scope of the integration review

The comparison is against main `d65d05cc9aed`. The tested tree is `dce07cfef69e`. All 494 pair directories passed for both target selections, including 65 reduced examples. System headers used the native AArch64 installation. The definition-order check reported no mismatch on an equal pair.

All 157 outcome pair tests, 23 entry tests, 179 move tests and 127 linkage tests passed. All 33 xtask tests matching `outcome`, formatting and Clippy passed. The four stringizing pairs, `move-merge-lookup`, the five unconverted member pointer pairs and the four sequence pairs passed 300 extent comparisons across 28 files with four macro skips.

### Included unit heads

| PR | Included commit |
|---|---|
| #2088 | `1bfe5156afa3` |
| #2089 | `2bbf643a4b3a` |
| #2090 | `f53a27352577` |
| #2091 | `7442919c2673` |
| #2092 | `df66673c8dd4` |
| #2093 | `84bfabbbab12` |
| #2094 | `f4639ee52c0a` |
| #2095 | `121d4b9e2360` |
| #2096 | `df111db97399` |
| #2097 | `add5557db3cd` |
| #2099 | `7dd3fbdfd5cc` |
| #2101 | `7a383abb84c1` |
| #2104 | `7d368a1d0782` |
| #2105 | `bb7cecdbc6f0` |
| #2106 | `0109aa441b2c` |
| #2107 | `4e79fda9a31f` |
| #2108 | `86e73bebe54e` |
| #2109 | `9969b67adb60` |
| #2110 | `218e3fc923df` |
| #2111 | `d49714dfe83a` |

#2104 includes the earlier #2103 revision `39334ad3cd95`. #2087 is already in main. The following three revisions are also ancestors of the tested tree.

### Destination and qualifier revisions

* #2100 at `7aed11ec8990` replaces `46bb4af093a4`. `DeclIdentityMove::new` and `with_stays` call the destination checks in `identity/movement.rs`. They compare direct introductions by name and distinguish a clash, a single entity and a specialization that may bind to a different template. Acceptance concerns keys when the edited program parses successfully.
* #2098 at `e6b520a771c8` replaces `0eb4bfe89096`. In `identity/written.rs`, `push_written_lookup` calls `push_lookup_qualifier`. In `identity.rs`, `step_using_scope` uses `using_qualifier_part` and `push_qualifier_part`. The map checks what each spelling can reach after the edit. Where neither path preserves the lookup the qualifier is undecided.
* Closed #2102 at `997aae1ff737` supplied the repeated using-declaration tests. #2100 now owns that rule. `repeats` compares declaration keys, even where a later overload changes the visible set. The earlier target-set comparison and `DifferentTargets` are gone.

The first merge reconciles the identity API and destination checks, their driver tests, the AST, driver and semantic specifications and the sequence expectation in `move-merge-stay`. The second reconciles the shared placement query, the qualifier error in `outcome/names.rs` and the move and specialization tests. It keeps the direct check from #2100 where #2098 modified a deleted path.

### Changes where units meet

30 items. Paths under `outcome/` are relative to `crates/kiln_sema/src`. The identity files are under `crates/kiln_sema/src/bmi_ast/inst`. The list includes joins that a later PR inherited in its base. The last column identifies a regression check or a build requirement. A named check describes the behavior it covers. Separate removal checks are described below.

| File and function | Integration rule | Check |
|---|---|---|
| `kiln_driver/src/outcome.rs` · `walker_config` | Preserve the ordered pragmas and report node places for instrumentation, coverage and link-time metadata. | `an_option_of_an_enabled_pass_separates_outcomes`, `no_pragma_that_names_a_symbol_reads_equal` |
| `outcome/expr.rs` · `end_shared` | Check numbered definitions before closing a shared stream so reuse cannot hide an unwritten definition. | `a_shared_stream_holds_its_definitions_for_every_row` |
| `outcome/expr.rs` · `is_init_capture` | Read the init-capture flag in the generic lambda path so a reference to the capture does not create a spurious dependence. | `a_generic_lambda_that_uses_an_init_capture_has_a_row` |
| `outcome/live.rs` · `is_declared_root`, `emits_without_row`, `emits_function` | A non-pattern redeclaration can require a row even without a body. Keep the dispatch resolver and exclude an invalid declaration. | `a_dispatcher_is_live`, `a_dispatched_function_without_a_body_has_a_row` |
| `outcome/masks.rs` · `call` and `decl.rs` · `call_node` | Record the diagnostic site before dispatching to the allocation-builtin handler. | `an_allocation_builtin_names_its_function` |
| `outcome/expr.rs` · `meaning_flags` | Exclude the source radix and redundant designator spelling from the core at masked sites. | `spelling_does_not_change_the_row`, `x-table-shape` |
| `outcome/mod.rs` · `UnknownReason::fmt`, `key_reason` and `names.rs` · `note` | Print an undecided qualifier without process-local declaration indices. The open pattern ignores only diagnostic fields. | `x-undecided-qualifier`, `two_processes_write_the_same_bytes` |
| `outcome/rows.rs` · `unit_item` | Leave aliases and indirect functions with rows out of the unit fallback so their target can follow the name map. | `alias-of-a-moved-entity`, `symbols_made_by_an_attribute_are_in_the_outcome` |
| `outcome/rows.rs` · `stream` | Consult the complete walk before exposing a row stream so a row that lost its digest cannot be returned as known. | `row_streams_outlive_their_parses`, `an_unwritten_local_definition_prevents_equality` |
| `outcome/live.rs` · `init_order` | Use the common constructor and destructor enumeration once, including attributable local members. | `constructor_functions_are_in_the_order_of_initialization`, `a_constructor_uses_the_emitted_definition_in_c` |
| `outcome/local.rs` · `indirect_field` and `class.rs` · class rows | Write each direct anonymous member once in its class. A reader records the member path. | `the_class_row_holds_the_anonymous_records_direct_fields`, `anonymous-sibling-type` |
| `outcome/rows.rs` · `unit`, `function` | Collect order information only for live functions with a digest and a body. Preserve the row of a bodyless alias. Compare inline facts across the redeclaration chain. | `alias-order-plain`, `alias-order-used`, `a_fact_of_another_declaration_changes_the_row` |
| `outcome/decl.rs` · `declared_function` | Write parameter facts from every declaration in order. A call before the redeclaration can observe the first parameter attribute. | `declared-maybe-undef-early-call`, `declared-maybe-undef-first`, `declared-maybe-undef-second`, `declared-maybe-undef-position` |
| `outcome/rows.rs` · `unit` and `order.rs` · `order` | Keep unit items, declaration sequence, order effects and initialization order distinct. A changed sequence prevents a unit equality even when rows agree. | `sequence-functions-swapped`, `order-of-initialization`, `the_order_of_emission_changes_the_unit` |
| `outcome/class.rs` · `enumeration_facts` | Record the underlying type and a definition bit for a fixed opaque enumeration, even with zero enumerators. | `enum-opaque-definition`, `enum-opaque-type` |
| `outcome/rows.rs` · `unit` and `queries.rs` | Include work from visibility queries in the type-step count and share the queries with the row walk. | `a_walk_visits_a_type_once_and_not_once_per_path` |
| `outcome/stream.rs` · `reach` and `local.rs` · `holder` | Ignore discarded uses and attribute embedded definitions to their holding row. | `a_pattern_has_no_row`, `local-escape`, `local-generic`, `local-this` |
| `identity.rs` · `encode_overload_signature` and `identity/movement.rs` · `same_signature` | Preserve the placement and qualifier errors when writing an overload signature. Only an otherwise unavailable signature gives `Ok(None)` for the parameter comparison. | The signature result type must match `Introduction::signature`. See `functions_without_keys_meet_by_their_parameter_types` and `an_unresolved_name_that_finds_the_merged_set_has_no_key`. |
| `identity/movement.rs` · `repeats`, `is_moved_in` and `DeclIdentityMove` | Keep the qualifier cache and shared placement query. The destination check already handles an unavailable using key as no repetition. The old checks in `check_other_scopes` and `repeat` have no callers. | `a_split_using_declaration_repeats_no_other`, `only_a_different_route_can_collide`, `qualifier_grid` |
| `outcome/local.rs` · `Ordinals::depend`, `take_asked` and `names.rs` · `new`, `note` | Queue dependencies until key completion, then resolve holders with the unit’s emission settings, including on cache hits. | `a_value_from_a_reflection_query_refers_to_its_class`, `value-class-member-type` |
| `outcome/rows.rs` · `unit`, `split_named` | Collect the function’s emission references before adding key dependencies for liveness and coverage. A type in a value key need not be a call. | `a_row_that_holds_a_value_refers_to_its_class`, `value-class-member-array`, `value-class-member-to-base` |
| `outcome/live.rs` · `emits_vtable`, `is_forced` and `local.rs` · local variables | Use the unit’s class emission query, skip invalid classes and retain static-local visibility without counting the variable as a block type. | `block-module-purview-virtual`, `block-failed-substitution`, `visibility-local-method` |
| `outcome/sequence.rs` · `Walk::incomplete` (`f775ee1f1418`) | Remember the user’s direct references and enqueue each additional declaration only once. Otherwise shared default member initializers cause work proportional to the number of paths. Direct references retain their positions. | `shared_member_initializers_do_not_expand_once_per_path` compares both a two-field chain and a braced chain of depth 24 with themselves. Both read equal. |
| `outcome/sequence.rs` · `sequence`, `positions`, `epoch_of`, `takes_a_name`, `retained_in_instances` | Pass the walk’s emission query to holder, alias and emission decisions. Two retained local methods can leave their order unknown. | `a_closure_of_a_template_is_owed_for_its_instantiations_alone`, `sequence-new-candidate` |
| `outcome/order.rs` · `is_followed`, `order` and `rows.rs` · `unit` | Use the same query for attribute lookups and name all emission, place and row states. | `the_walker_has_no_open_pattern`, `sequence-stays-in-place` |
| `outcome/touched.rs` · `check_touched`, `row_of`, `shares_live_key` | Derive names and row kinds from the unit configuration. Accept a duplicate key already recorded as live and distinguish missing and unknown rows. | `a_touched_entity_outside_the_list_fails` checks the report. The query signatures are required to compile. |
| `outcome/tables.rs` · `SOURCES`, `KEY_ONLY`, `key_sites` | Account for order, stream and touched lookups. End the source scan at the test module. | `the_sources_are_all_of_the_module`, `a_key_without_a_reference_has_its_reason` |
| `kiln_driver/src/pch_snapshot.rs` · `FORMAT_VERSION` and `pch-snapshot-format.txt` | Preserve record 415 and use 416 for the changed type table, with measured hash `54bb636d60eaa996`. | `format_record` |
| `kiln_driver/src/outcome.rs` · exports and `xtask/outcome-diff/src/main.rs` · verdict handling | Expose both the order state and touched report and carry the side of an unknown verdict through the reader. | Build the differential tool and run `an_unknown_verdict_says_its_side`. |
| `xtask/outcome-derived-choices.txt`, `outcome-open-patterns.txt` and `outcome-visibility-sites.txt` | Drop stale choices and closed arms, retain the bounded drain annotation and follow the renamed code generation sites `gen_body` and `gen_var_def`. | `the_choices_by_name_are_pinned`, `the_walker_has_no_open_pattern` and `the_visibility_sites_are_pinned`. |

### Changed assertions

155 entries, counting each directory or named test once. Of these, 117 directories differ from the unit that supplied them, one reverse comparison changed during integration, and 37 named checks changed. For each directory the PR on the left supplies the starting expectation. Only changed lines are shown, with a dot between lines. ∅ means no explicit line on that side. The order verdict `unknown` means that a changed declaration sequence prevents equality even if every live row agrees. A row difference takes precedence.

#### Internal keys and liveness separate named entities from unused ones

* `alias-of-another-variable` (#2094) `unknown Unkeyable(InternalLinkage) w` → `equal w`
* `keys-of-a-source-file` (#2090) `unknown Unkeyable(UnnamedNamespace) (anonymous namespace)::scale` · `unknown Unkeyable(InternalLinkage) bias` · `unknown RefersToUnkeyable(UnnumberedLambda) run` · `unknown Unkeyable(UnnumberedLambda) run(int)::(lambda at before.cpp:4:15)` · `unknown Unkeyable(UnnumberedLambda) run(int)::(lambda at before.cpp:4:15)::operator()` · `unknown Unkeyable(UnnumberedLambda) run(int)::(lambda at after.cpp:5:15)` · `unknown Unkeyable(UnnumberedLambda) run(int)::(lambda at after.cpp:5:15)::operator()` → `equal (anonymous namespace)::scale` · `equal bias` · `equal run`
* `x-reflection-string` (#2092) `unknown Reflection name` · `unknown NotCovered(class) S` → `not-live name` · `not-live S`

#### Anonymous members belong to the class and readers name their field paths

* `anonymous-comment` (#2101) `unit unknown` · `unknown NotCovered(class) A` · `unknown NotCovered(declared) A::A` · `unknown NotCovered(class) B` · `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:6:3)` · `equal E::E` · `equal E::get() const` → `unit equal` · `equal A` · `equal B` · `equal E`
* `anonymous-constructor` (#2101) `unit unknown` · `unknown NotCovered(class) A` · `unknown NotCovered(declared) A::A` · `unknown NotCovered(class) B` · `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:6:3)` · `equal E::E` · `equal E::get() const` → `unit equal` · `equal A` · `equal B` · `equal E`
* `anonymous-initializer` (#2101) `unit different` · `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)` · `different E::E` · `equal E::get() const` → `unit equal` · `equal E`
* `anonymous-move` (#2101) `unit unknown` · `unknown NotCovered(class) a::E` · `unknown NotCovered(class) a::E::(anonymous union at before.cpp:3:3)` · `equal a::E::E` · `equal a::E::get() const` → `unit equal` · `equal a::E`
* `anonymous-nested-order` (#2101) `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)::(anonymous struct at before.cpp:2:11)` · `different E::E` · `different E::get() const` → `different E`
* `anonymous-nested` (#2101) `unit unknown` · `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)::(anonymous struct at before.cpp:2:11)` · `equal E::E` · `equal E::get() const` → `unit equal` · `equal E`
* `anonymous-order` (#2101) `unknown NotCovered(class) A` · `unknown NotCovered(declared) A::A` · `unknown NotCovered(class) B` · `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:6:3)` · `different E::E` · `different E::get() const` → `equal A` · `equal B` · `different E`
* `anonymous-pack` (#2101) `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)::(anonymous struct at before.cpp:2:11)` · `different f` → `different E` · `equal f`
* `anonymous-position` (#2101) `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)` · `different E::E` · `different E::get() const` · `added E::(anonymous union at after.cpp:3:3)` → `different E`
* `anonymous-sibling-order` (#2101) `unit unknown` · `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)::(anonymous struct at before.cpp:2:11)` → `unit different` · `different E`
* `anonymous-sibling-type` (#2101) `unit unknown` · `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)::(anonymous struct at before.cpp:2:11)` → `unit different` · `different E`
* `anonymous-type` (#2101) `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)` · `different E::E` · `different E::get() const` → `different E`
* `anonymous-width` (#2101) `unknown NotCovered(class) E` · `unknown NotCovered(class) E::(anonymous union at before.cpp:2:3)` · `different E::E` · `different E::get() const` · `different f` → `different E` · `equal f`

#### Changed declaration sequence, including initialization and redeclaration cases

* `block-forced-constructor-order` (#2104) `unit equal-in-core` → `unit unknown`
* `destructors-off-order` (#2093) `unit equal` → `unit unknown`
* `destructors-on-order` (#2093) `unit equal-in-core` → `unit unknown`
* `local-generic-order` (#2088) `unit equal` → `unit unknown`
* `move-stay-overload` (#2095) `unit equal` → `unit unknown`
* `move-stay-qualified` (#2095) `unit equal` → `unit unknown`
* `moved-overloads` (#2090) `unit equal` → `unit unknown`
* `order-of-initialization` (#2094) `unit equal-in-core` → `unit unknown`
* `row-attribute-after-definition-same` (#2111) `unit equal` → `unit unknown`
* `row-inline-by-class-same` (#2111) `unit equal` → `unit unknown`
* `row-template-defined-outside-namespace` (#2111) `unit equal` → `unit unknown`
* `visibility-kinds-hidden-same` (#2093) `unit equal` → `unit unknown`
* `visibility-kinds-inlines-hidden-same` (#2093) `unit equal` → `unit unknown`
* `visibility-kinds-ms-compat-same` (#2093) `unit equal` → `unit unknown`
* `visibility-redeclared-same` (#2093) `unit equal` → `unit unknown`
* `x-alignof-kept-declaration` (#2089) `unit equal` → `unit unknown`

#### Class, enumeration and declaration rows cover overloads and selected specializations

* `d2-argument-dependent-lookup` (#2090) `unknown NotCovered(class) geo::Pt` → `equal geo::Pt`
* `d3-hidden-friend` (#2090) `unknown NotCovered(class) lib::Id` · `equal lib::rank(lib::Id, long)` → `equal lib::Id` · `live-on-one-side lib::rank(lib::Id, long)`
* `d4-conversion-function` (#2090) `unknown NotCovered(class) Reading` → `equal Reading`
* `d5-constructor-of-a-braced-list` (#2089) `unknown NotCovered(class) Box` → `equal Box`
* `d5-default-template-argument` (#2090) `unknown NotCovered(InitListExpr) old::build` · `unknown NotCovered(class) Box` → `different old::build` · `removed Box::Box(int, int)` · `removed Box::Box(int, int)` · `added Box::Box(double, int)` · `added Box::Box(double, int)` · `equal Box`
* `d5-list-in-the-defaulted-function` (#2089) `unknown NotCovered(class) Box` → `equal Box`
* `d6-partial-specialization` (#2090) ∅ → `non-live-unequal 2` · `not-live Traits<int *>` · `not-live Traits<int>`
* `d7-satisfaction-flips-selected` (#2090) `unknown NotCovered(class) hashing::Builder` · `unknown NotCovered(member-initializer) hashing::Builder::h` · `unknown NotCovered(class) model::Point` · `unknown NotCovered(CXXDefaultInitExpr) hashing::Builder::Builder()` → `live-on-one-side hashing::Builder` · `live-on-one-side hashing::Builder::h` · `equal model::Point` · `live-on-one-side hashing::Builder::Builder()`
* `e1-moved-operator` (#2090) `unknown NotCovered(enumeration) ext::Mode` · `unknown NotCovered(class) app::Key` · `unknown NotCovered(class) core::Bucket<app::Key, int>` · `unknown NotCovered(class) core::Table<app::Key, int>` → `equal ext::Mode` · `equal app::Key` · `equal core::Bucket<app::Key, int>` · `equal core::Table<app::Key, int>`
* `e2-moved-comparison-templates` (#2090) `unit unknown` · `unknown NotCovered(class) util::None` · `unknown NotCovered(class) base::Str` · `unknown NotCovered(declared) base::operator<(base::Str, base::Str)` → `unit equal` · `not-live util::None` · `equal base::Str` · `equal base::operator<(base::Str, base::Str)`
* `e2-moved-comparisons` (#2089) `unit unknown` · `unknown NotCovered(class) base::Str` · `unknown NotCovered(declared) base::operator<(base::Str, base::Str)` · `unknown NotCovered(class) util::None` → `unit equal` · `equal base::Str` · `equal base::operator<(base::Str, base::Str)` · `not-live util::None`
* `e3-requirement-finds-nothing` (#2089) `unit unknown` · `unknown NotCovered(class) hashing::Builder` · `unknown NotCovered(member-initializer) hashing::Builder::h` · `unknown NotCovered(class) model::Point` → `unit equal` · `not-live hashing::Builder` · `not-live hashing::Builder::h` · `equal model::Point`
* `e3-requirement-without-candidates` (#2090) `unit unknown` · `unknown NotCovered(class) hashing::Builder` · `unknown NotCovered(member-initializer) hashing::Builder::h` · `unknown NotCovered(class) model::Point` · `unknown NotCovered(CXXDefaultInitExpr) hashing::Builder::Builder()` → `unit equal` · `not-live hashing::Builder` · `not-live hashing::Builder::h` · `not-live hashing::Builder::Builder()` · `equal model::Point`
* `e5-satisfaction-changes-nothing` (#2089) `unit unknown` · `unknown NotCovered(class) hashing::Builder` · `unknown NotCovered(member-initializer) hashing::Builder::h` · `unknown NotCovered(class) model::Point` → `unit equal` · `not-live hashing::Builder` · `not-live hashing::Builder::h` · `equal model::Point`
* `e5-satisfaction-flips-unselected` (#2090) `unit unknown` · `unknown NotCovered(class) hashing::Builder` · `unknown NotCovered(member-initializer) hashing::Builder::h` · `unknown NotCovered(class) model::Point` → `unit equal` · `not-live hashing::Builder` · `not-live hashing::Builder::h` · `equal model::Point`

#### Literal and location masks distinguish source facts from core facts

* `e6-assertion` (#2092) `unit unknown` · `unknown NotCovered(declared) fail` → `unit equal-in-core` · `equal fail`
* `x-call-place` (#2092) `unknown NotCovered(class) C` · `unknown NotCovered(class) S` · `unknown NotCovered(declared) S::m` · `unknown NotCovered(declared) S::operator+` · `unknown NotCovered(declared) bad` · `unknown NotCovered(declared) good` · `unknown NotCovered(declared) odd` · `unknown NotCovered(variable) constant` · `unknown NotCovered(class) D` · `unknown NotCovered(class) W` · `unknown NotCovered(declared) W::m` · `unknown NotCovered(declared) W::operator+` → `equal C` · `equal D` · `equal S` · `equal S::m` · `equal S::operator+` · `equal W` · `equal W::m` · `equal W::operator+` · `equal bad` · `equal good` · `equal odd` · `equal constant`
* `x-host-assert` (#2092) `unit unknown` · `unknown NotCovered(declared) __assert_fail` → `unit equal-in-core` · `equal __assert_fail`
* `x-mask-detail` (#2092) `unknown NotCovered(declared) v` → `equal v`
* `x-mask-shared` (#2092) `unit unknown` · `unknown NotCovered(declared) take` · `unknown NotCovered(class) S` · `unknown NotCovered(member-initializer) S::line` → `unit equal-in-core` · `equal take` · `equal S` · `plain equal-in-core S::line spelled_text` · `table equal-in-core S::line position`
* `x-mask-stored` (#2092) `unknown NotCovered(class) std::source_location` · `unknown NotCovered(class) std::source_location::__impl` · `unknown NotCovered(declared) own` → `equal std::source_location` · `equal std::source_location::__impl` · `equal own`
* `x-pretty-function-template` (#2092) `unit unknown` · `unknown NotCovered(declared) log` → `unit equal-in-core` · `equal log`
* `x-source-location-moved` (#2092) `unknown NotCovered(class) std::source_location` · `unknown NotCovered(class) std::source_location::__impl` · `unknown NotCovered(declared) where` · `unknown NotCovered(declared) column` · `unknown NotCovered(declared) file` · `unknown NotCovered(declared) object` · `unknown NotCovered(declared) current` → `equal std::source_location` · `equal std::source_location::__impl` · `equal where` · `equal column` · `equal file` · `equal object` · `equal current`
* `x-source-location` (#2089) `unit different` · `different use` · `different other` · `unknown NotCovered(declared) in(const char *)` · `unknown NotCovered(declared) where(int)` → `unit equal-in-core` · `equal-in-core use position` · `equal-in-core other position` · `equal in(const char *)` · `equal where(int)`
* `x-string-bound` (#2092) `unknown NotCovered(class) Grown` · `unknown NotCovered(class) Same` · `unknown NotCovered(class) Braced` · `unknown NotCovered(class) Named` · `unknown NotCovered(class) Pointer` · `unknown NotCovered(class) Pair` · `unknown NotCovered(declared) v` · `unknown NotCovered(declared) operator new[]` · `unknown NotCovered(declared) operator delete[]` → `different Two::Two` · `different Grown` · `equal Same` · `different Braced` · `different Named` · `equal Pointer` · `different Two` · `equal Pair` · `equal v` · `equal operator new[]` · `equal operator delete[]`
* `x-stringized-name` (#2092) `unknown NotCovered(declared) log` → `equal log`
* `x-table-pieces` (#2092) `unknown NotCovered(class) T` → `different T`
* `x-table-shape` (#2092) `unknown NotCovered(class) Member` · `unknown NotCovered(declared) v` · `unknown NotCovered(declared) operator""_km` · `unknown NotCovered(declared) operator""_s` → `different Member` · `equal v` · `equal operator""_km` · `equal operator""_s`
* `x-table-suffix` (#2092) `unknown NotCovered(declared) operator""_s` → `equal operator""_s`

#### Move plans now see class, internal and anonymous keys and the live set

* `move-all-unnamed` (#2095) `unit unknown` · `unknown Unkeyable(UnnamedNamespace) app::(anonymous namespace)::h()` · `unknown Unkeyable(UnnamedNamespace) old::(anonymous namespace)::h()` · `unknown RefersToUnkeyable(UnnamedNamespace) old::f()` → `unit equal` · `not-live old::(anonymous namespace)::h()` · `not-live old::f()`
* `move-member-overload` (#2095) `equal old::f(char)` · `equal old::f(int)` → `not-live old::f(char)` · `not-live old::f(int)`
* `move-member-stay` (#2095) `equal app::proj::seen` → `not-live app::proj::seen`
* `move-merge-using` (#2100) `unit unknown` · `unknown NotCovered(class) acme::Ref` · `unknown NotCovered(InitListExpr) main` → `unit equal` · `equal acme::Ref` · `equal main`
* `move-occupied-unnamed` (#2095) `unit unknown` · `unknown Unkeyable(UnnamedNamespace) app::(anonymous namespace)::helper()` · `unknown RefersToUnkeyable(UnnamedNamespace) app::u0()` → `unit equal` · `equal app::(anonymous namespace)::helper()` · `equal app::u0()`
* `move-stay-friend-violated` (#2095) `unknown NotCovered(class) legacy::S` · `unknown NotCovered(InitListExpr) call` → `equal legacy::S` · `different call`
* `move-stay-friend` (#2095) `unknown NotCovered(class) legacy::S` · `equal legacy::hid` → `not-live legacy::S` · `not-live legacy::hid`
* `move-stay-guide` (#2095) `unknown NotCovered(class) legacy::W<int>` → `equal legacy::W<int>`
* `move-stay-introductions` (#2095) `unit unknown` · `unknown Unkeyable(InternalLinkage) app::pkg::` · `unknown Unkeyable(InternalLinkage) old::pkg::` · `unknown NotCovered(enumeration) old::pkg::(unnamed enum at before.cpp:6:1)` → `unit equal` · `unknown Unkeyable(UnnamedClass) app::pkg::` · `unknown Unkeyable(UnnamedClass) old::pkg::` · `not-live old::pkg::(unnamed enum at before.cpp:6:1)`
* `move-stay-union` (#2095) `unit unknown` · `unknown Unkeyable(InternalLinkage) legacy::` · `equal legacy::f` → `unit equal` · `unknown Unkeyable(UnnamedClass) legacy::` · `not-live legacy::f`
* `move-union-list` (#2095) `unknown Unkeyable(InternalLinkage) acme::` · `unknown Unkeyable(InternalLinkage) legacy::` · `unknown RefersToUnkeyable(UnnamedClass) use` · `equal legacy::f` → `unknown Unkeyable(UnnamedClass) acme::` · `unknown Unkeyable(UnnamedClass) legacy::` · `unknown NotCovered(anonymous union outside a class) use` · `not-live legacy::f`

#### Covered class rows expose the unnamed object in initialization order

* `move-binding-list` (#2095) `unknown NotCovered(class) legacy::P` · `unknown NotCovered(variable) legacy::source` · `equal legacy::f` → `init-order unknown RefersToUnkeyable(UnnamedClass)` · `equal legacy::P` · `not-live legacy::source` · `not-live legacy::f`
* `move-stay-binding` (#2095) `unknown NotCovered(class) legacy::P` · `unknown NotCovered(variable) legacy::source` · `equal legacy::f` → `init-order unknown RefersToUnkeyable(UnnamedClass)` · `equal legacy::P` · `not-live legacy::source` · `not-live legacy::f`
* `move-stay-tuple` (#2095) `unknown NotCovered(class) legacy::T` · `unknown NotCovered(variable) legacy::m` · `unknown NotCovered(variable) legacy::t` · `unknown NotCovered(class) std::tuple_element<0, legacy::T>` · `unknown NotCovered(class) std::tuple_size<legacy::T>` · `unknown NotCovered(variable) std::tuple_size<legacy::T>::value` · `equal acme::seen` · `equal legacy::f` → `init-order unknown RefersToUnkeyable(UnnamedClass)` · `equal legacy::T` · `unknown RefersToUnkeyable(UnnamedClass) legacy::m` · `not-live legacy::t` · `not-live std::tuple_element<0, legacy::T>` · `not-live std::tuple_size<legacy::T>` · `not-live std::tuple_size<legacy::T>::value` · `not-live acme::seen` · `not-live legacy::f`
* `x-static-literal-value` (#2089) `unknown NotCovered(class) Pointer` · `unknown NotCovered(member-initializer) Pointer::p` → `init-order unknown RefersToUnkeyable(UnnamedClass)` · `equal Pointer` · `not-live Pointer::p`
* `x-static-literal` (#2089) `unknown NotCovered(class) Pointer` · `unknown NotCovered(member-initializer) Pointer::p` · `unknown NotCovered(declared) sink(const char *const *)` · `unknown NotCovered(declared) sink(const int *)` → `init-order unknown RefersToUnkeyable(UnnamedClass)` · `equal Pointer` · `different Pointer::p` · `equal sink(const char *const *)` · `equal sink(const int *)`

#### A merge with a stay changes the declaration sequence

* `move-merge-stay` (#2100) `unit equal` → `unit unknown`. All five live rows agree. The image moves definitions past a staying overload.

#### A stringized name differs in the spelled text component

* `real17-s3` (#2091) `unit equal` → `unit equal-in-core` · `equal-in-core legacy::proj::run spelled_text`
* `real23-s3` (#2091) `unit equal` → `unit equal-in-core` · `equal-in-core legacy::proj::run spelled_text`

#### Expression, declaration and type coverage replaces fallback reasons

* `x-alias` (#2092) `unknown NotCovered(class) old::S` → `equal old::S`
* `x-alignof-attributes` (#2089) `unit unknown` · `unknown NotCovered(declared) a` → `unit different` · `different a`
* `x-alignof-declaration` (#2089) `unknown NotCovered(class) Wide` · `unknown NotCovered(declared) a` · `unknown NotCovered(declared) c` · `unknown NotCovered(declared) d` · `unknown NotCovered(declared) e` · `unknown NotCovered(declared) i` → `different Wide` · `equal a` · `different c` · `equal d` · `equal e` · `different i`
* `x-alignof-kept` (#2089) ∅ → `different Code`
* `x-alignof-named` (#2089) `unknown NotCovered(declared) u` → `equal u`
* `x-alignof-names` (#2089) `unknown NotCovered(enumeration) Code` · `unknown NotCovered(class) Two` · `unknown NotCovered(declared) Two::z` · `unknown NotCovered(declared) g` · `unknown NotCovered(declared) shared<long>` → `equal Code` · `equal Two` · `equal Two::z` · `equal g` · `equal shared<long>`
* `x-alignof-typedef` (#2089) `unknown NotCovered(declared) u` · `unknown NotCovered(declared) v` · `unknown NotCovered(declared) w` → `different u` · `different v` · `different w`
* `x-compound-assign-types` (#2089) `unknown NotCovered(class) Bits` → `different Bits`
* `x-constructor` (#2089) `unknown NotCovered(class) Box` → `equal Box`
* `x-conversion-function` (#2089) `unknown NotCovered(class) Base` · `unknown NotCovered(class) Derived` · `unknown NotCovered(class) Reading` → `equal Base` · `equal Derived` · `equal Reading`
* `x-coroutine` (#2089) `unknown NotCovered(class) Always` · `unknown NotCovered(declared) Always::await_ready()` · `unknown NotCovered(declared) Always::await_resume()` · `unknown NotCovered(declared) Always::await_suspend(std::coroutine_handle<void>)` · `unknown NotCovered(class) Maybe` · `unknown NotCovered(declared) Maybe::await_ready()` · `unknown NotCovered(declared) Maybe::await_resume()` · `unknown NotCovered(declared) Maybe::await_suspend(std::coroutine_handle<void>)` · `unknown NotCovered(class) Task` · `unknown NotCovered(class) Task::promise_type` · `unknown NotCovered(declared) Task::promise_type::final_suspend()` · `unknown NotCovered(declared) Task::promise_type::get_return_object()` · `unknown NotCovered(declared) Task::promise_type::initial_suspend()` · `unknown NotCovered(declared) Task::promise_type::return_value(int)` · `unknown NotCovered(declared) Task::promise_type::unhandled_exception()` · `unknown NotCovered(declared) Task::promise_type::yield_value(int)` · `unknown NotCovered(declared) __builtin_coro_frame()` · `unknown NotCovered(declared) __builtin_coro_free(void *)` · `unknown NotCovered(declared) __builtin_coro_size()` · `unknown NotCovered(declared) operator delete(void *, unsigned long)` · `unknown NotCovered(declared) operator new(unsigned long)` · `unknown NotCovered(class) std::coroutine_handle<Task::promise_type>` · `unknown NotCovered(declared) std::coroutine_handle<Task::promise_type>::from_address(void *)` · `unknown NotCovered(class) std::coroutine_handle<void>` · `unknown NotCovered(declared) std::coroutine_handle<void>::coroutine_handle<Task::promise_type>(std::coroutine_handle<Task::promise_type>)` · `unknown NotCovered(class) std::coroutine_traits<Task>` → `equal Always` · `equal Always::await_ready()` · `equal Always::await_resume()` · `equal Always::await_suspend(std::coroutine_handle<void>)` · `equal Maybe` · `equal Maybe::await_ready()` · `equal Maybe::await_resume()` · `equal Maybe::await_suspend(std::coroutine_handle<void>)` · `equal Task` · `equal Task::promise_type` · `equal Task::promise_type::final_suspend()` · `equal Task::promise_type::get_return_object()` · `equal Task::promise_type::initial_suspend()` · `equal Task::promise_type::return_value(int)` · `equal Task::promise_type::unhandled_exception()` · `equal Task::promise_type::yield_value(int)` · `equal __builtin_coro_frame()` · `equal __builtin_coro_free(void *)` · `equal __builtin_coro_size()` · `equal operator delete(void *, unsigned long)` · `equal operator new(unsigned long)` · `equal std::coroutine_handle<Task::promise_type>` · `equal std::coroutine_handle<Task::promise_type>::from_address(void *)` · `equal std::coroutine_handle<void>` · `equal std::coroutine_handle<void>::coroutine_handle<Task::promise_type>(std::coroutine_handle<Task::promise_type>)` · `not-live std::coroutine_traits<Task>`
* `x-default-argument-references` (#2089) `unknown NotCovered(declared) named` → `equal named`
* `x-default-argument` (#2089) `unknown NotCovered(declared) keep(int, int)` · `unknown NotCovered(declared) put(int, int)` → `equal keep(int, int)` · `equal put(int, int)`
* `x-default-member-initializer` (#2089) `unknown NotCovered(class) Size` · `unknown NotCovered(member-initializer) Size::h` → `equal Size` · `different Size::h`
* `x-extension-name` (#2092) `unknown NotCovered(declared) log` → `equal log`
* `x-gnu-forms` (#2089) `unknown NotCovered(class) S` · `unknown NotCovered(declared) __builtin_popcount(unsigned int)` → `equal S` · `equal __builtin_popcount(unsigned int)`
* `x-list-union-member` (#2089) `unknown NotCovered(class) Word` → `equal Word`
* `x-lists` (#2089) `unknown NotCovered(class) Item` · `unknown NotCovered(declared) Item::Item(int)` · `unknown NotCovered(class) Other` · `unknown NotCovered(class) Pair` · `unknown NotCovered(class) Word` → `equal Item` · `equal Item::Item(int)` · `not-live Other` · `equal Pair` · `equal Word`
* `x-member-pointers` (#2089) `unknown NotCovered(class) A` · `unknown NotCovered(declared) A::f()` · `unknown NotCovered(declared) A::g()` · `unknown NotCovered(class) B` · `unknown NotCovered(class) std::type_info` → `equal A` · `equal A::f()` · `equal A::g()` · `equal B` · `equal std::type_info`
* `x-new-delete` (#2089) `unknown NotCovered(class) Node` · `unknown NotCovered(class) Pool` · `unknown NotCovered(declared) operator delete(void *, unsigned long)` · `unknown NotCovered(declared) operator delete[](void *, unsigned long)` · `unknown NotCovered(declared) operator new(unsigned long)` · `unknown NotCovered(declared) operator new[](unsigned long)` → `equal Node` · `equal Pool` · `equal operator delete(void *, unsigned long)` · `equal operator delete[](void *, unsigned long)` · `equal operator new(unsigned long)` · `equal operator new[](unsigned long)`
* `x-offsetof-element-size` (#2089) `unknown NotCovered(class) Row` → `not-live Row`
* `x-operators` (#2089) `unknown NotCovered(class) Key` · `unknown NotCovered(class) Mark` → `equal Key` · `different Mark`
* `x-packs` (#2089) `unknown NotCovered(declared) sum(int, int)` → `equal sum(int, int)`
* `x-pragma-weak` (#2092) `unknown NotCovered(declared) used` → `different used`
* `x-redefine-extname` (#2092) `unknown NotCovered(declared) used` → `different used`
* `x-temporaries` (#2089) `unknown NotCovered(class) T` · `unknown NotCovered(declared) T::T(int)` · `unknown NotCovered(declared) T::~T()` → `equal T` · `equal T::T(int)` · `equal T::~T()`
* `x-typeid-evaluated` (#2089) `unknown NotCovered(class) Base` → `equal Base`

#### Value dependencies and class coverage determine which rows are live

* `x-constant-value` (#2089) `unknown NotCovered(class) Tag<2>` → `equal Tag<2>`
* `x-immediate-value-located` (#2089) `unknown NotCovered(declared) at(int)` → `equal at(int)`
* `x-immediate-value` (#2089) `unknown NotCovered(declared) at(int)` · `unknown NotCovered(declared) put(int)` → `equal at(int)` · `equal put(int)`
* `x-value-active-member` (#2089) `unknown NotCovered(class) Holder` · `unknown NotCovered(class) Word` → `equal Holder` · `equal Word`
* `x-value-pointee` (#2089) `unknown NotCovered(class) Holder` → `equal Holder`
* `x-value-pointer-offset` (#2089) `unknown NotCovered(declared) a` → `equal a`
* `x-value-temporary-index` (#2089) `unknown NotCovered(class) Refs` · `unknown NotCovered(variable) refs` → `equal Refs` · `equal refs`
* `x-value-union-path` (#2089) `unknown NotCovered(class) Word` · `unknown NotCovered(declared) w` → `equal Word` · `equal w`
* `x-value-unnamed-object` (#2089) `unknown NotCovered(class) Key` → `non-live-unequal 2` · `equal Key`
* `x-values` (#2089) `unknown NotCovered(class) H` · `unknown NotCovered(class) P` · `unknown NotCovered(class) U` · `unknown NotCovered(declared) g` · `unknown NotCovered(declared) h` · `unknown NotCovered(declared) one()` · `unknown NotCovered(declared) two()` → `equal H` · `equal P` · `equal U` · `equal g` · `equal h` · `equal one()` · `equal two()`

#### Reverse comparison added in integration

* `x-undecided-qualifier` changed from reverse unit equal to reverse unit different. The mixed lookup gives `Unkeyable(UndecidedQualifier)` for `acme::f<int>` and `RefersToUnkeyable(UndecidedQualifier)` for `g`. The unmatched row is `removed legacy::f<int>` and `h` agrees.

#### Named checks, including replacements under a new name

* `each_binding_names_the_declaration_and_checks_every_destination_name` (#2095) Destination collision → destination collision with kind `Clash` for a matching name.
* `an_injected_name_selects_the_namespace_union_through_its_object` (#2095) Destination collision → destination collision with kind `Clash` for a matching name.
* `a_symbol_made_by_an_attribute_has_the_facts_of_a_definition` (#2093) Equal → order unknown for an additional declaration of the symbol. Its row agrees.
* `a_move_can_leave_plain_declarations_behind` (#2093) Equal → order unknown for the split move. Both function rows agree.
* `constructor_functions_are_in_the_order_of_initialization` (#2094) Equal in core or equal → order unknown on a swap. Internal and local constructor functions have keys and contribute to initialization order.
* `an_order_that_follows_the_uses_is_unknown` (#2094) Equal → order unknown for exchanged member declarations.
* `the_live_rows_without_a_digest_are_counted` (#2094) Missing digest and key counts for a pointer go from (1, 0) to (0, 0), and for a used internal function from (1, 1) to (0, 0). The negative controls use a skipped closure and an unnamed class.
* `what_is_not_covered_is_unknown` (#2090) Unknown → covered for the supported literals, allocations, alignments, annotations and local types. Unsupported alias targets remain unknown.
* `an_entity_first_declared_in_a_block_has_a_row` (#2090) Unknown variable → different for a changed block extern. The variable has a row.
* `a_friend_that_a_class_template_defines_is_a_pattern` (#2090) Unknown class, constructor or variable → covered. The friend pattern still has no separate row.
* `a_base_path_does_not_hold_the_place_of_its_bases` (#2106) Unknown class rows → covered base rows. Reordering definitions leaves the unit unknown by order.
* `a_changed_base_path_changes_the_row` (#2106) Unknown bases → a different class row and changed reachability along the edited path. The method still differs.
* `an_availability_attribute_is_written_by_its_text` (#2106) Equal → order unknown on a redeclaration change with equal availability text. The function row agrees.
* `a_pattern_has_no_row` (#2090) A separate complete generic closure → only the enclosing function and the other class in the row list.
* `a_block_scope_entity_without_an_ordinal_is_unknown` (#2088) Unkeyable unnamed class → covered when the anonymous union belongs to a local class.
* `a_closure_of_a_template_is_owed_for_its_instantiations_alone` (#2104) Equal → unknown for four self comparisons with two instantiations and a retained local method. The reason is `order of retained members of instantiated local classes`. All live rows agree. An invoked plain lambda still compares equal.
* `non_tags_do_not_take_an_unnamed_member_position` (#2101) Equal → different for inserted bit-fields, which count toward field position. Non-field insertions remain equal.
* `anonymous_unions_in_other_scopes_keep_their_owners` (#2101) Reference to an unkeyable class → `NotCovered(anonymous union outside a class)` for a namespace union. The block and local-class cases agree.
* `an_unnamed_member_type_moves_with_its_class` (#2096) Unknown → equal for the moved class and its unnamed member type.
* `a_parameter_in_an_earlier_attribute_is_local_to_the_row` (#2096) Unknown string literal → equal. The parameter on the earlier declaration belongs to the row.
* `an_instantiated_constructor_attribute_names_its_parameter` (#2096) Unknown string literal → equal. The instantiated constructor attribute can name its parameter.
* `a_default_argument_does_not_define_its_closure_in_a_specialization` (#2088) Unknown default type or class → equal specialization row. The changed caller makes the unit different.
* `unused_defaults_can_still_emit_a_definition` (#2088) Unwritten default definition → emitted block-scope definition held by no row. A declaration with no body reports the emitted member.
* `a_forced_local_member_outside_a_numbered_body_is_not_equal` (#2088) Unknown emitted member outside a numbered scope → equal for an uninstantiated template default, otherwise an unheld definition or an unknown surrounding row.
* `unwritten_default_type_changes_the_keyed_specialization_row` (#2088) Unknown unwritten default type → equal specialization row. The containing definition accounts for the default.
* `a_numbered_inner_closure_can_have_an_unnumbered_owner` (#2088) Unknown emitted member outside a numbered scope → emitted block-scope definition held by no row.
* `a_variable_without_an_initializer_has_a_row` (#2090) Unknown variable → different for an edited type. An extra extern changes equal to order unknown. An unused variable template still compares equal.
* `the_order_of_emission_changes_the_unit` (#2090) Equal or different → order unknown for order-only swaps. Independent row differences still prevent equality.
* `a_specialization_written_with_a_pack_has_its_facts` (#2090) Unknown class and constructor → equal for the pack specialization and its constructor.
* `a_captured_member_of_an_anonymous_union_is_an_error` (#2107) Recovered semantic errors → `UnitHasErrors` and no rows through the driver. The semantic helper still inspects recovered trees separately.
* `plain_default_closures_keep_their_existing_verdicts` (#2088) Unknown default expression → different for an edited default. The row of g agrees and the rows of f and z differ.
* `items_without_an_entity_make_the_unit_unknown` (#2090) Unknown → equal on self comparison and different on changed assembly or comment facts. The unit stream carries these items.
* `a_declaration_that_adds_no_fact_changes_nothing` (#2090) Equal → order unknown for an extra declaration with otherwise equal rows.
* `the_order_of_declarations_does_not_change_the_unit` (#2094) Equal → order unknown when only declaration order changes. The replacement checks the rows separately.
* `a_reader_sees_the_anonymous_records_direct_fields` (#2101) Different reader → equal reader with a different class row. The class owns the direct fields.
* `an_indirect_field_writes_the_path_and_defines_its_object_once` (#2101) Object definition in the reader → each field of the path in the reader, with the object defined by its class.

* `qualifier_grid` (#2098) changes five rows at compatibility level 22 when the destination rule from #2100 is present. The 1,852 cells become 1,856. No other row changes. The comparison of declarations found by each equal key is unchanged.

#### Qualifier grid readings where the units meet

The letters mean plan refused (`p`), plan accepted with a key but no successfully parsed edited spelling (`x`), matching mapped key (`m`) and plan accepted with a refused key (`r`). A destination member reached indirectly no longer prevents construction of the plan.

| Row | Old → new | What the edited source shows |
|---|---|---|
| `22 enumerator 1 list` | `mmpppppmmm` → `mmpxmmpmmm` | The plan succeeds in all three changed columns. No spelling parses for the inline destination. For the unnamed namespace and the directive, the mapped spelling parses and its key agrees. |
| `22 enumerator 1 list back` | `mm.....mmm` → `mm..mm.mmm` | Both newly available reverse plans succeed. The mapped programs parse and the keys agree. |
| `22 enumerator 1 whole` | `mmpppppmmm` → `mmpxmmpmmm` | The whole namespace move has the same three acceptances. The inline edit fails to parse. The unnamed and directive edits parse with matching mapped keys. |
| `22 enumerator 1 whole back` | `mm.....mmm` → `mm..mm.mmm` | Both reverse plans succeed, both mapped edits parse and both keys agree. |
| `22 unnamed 2 whole` | `mmrrprrmmm` → `mmrrrrrmmm` | The plan succeeds. The mapped and alias spellings parse but find an extra overload. The source reader refuses the key with `UndecidedQualifier`, so neither edit has a matching key. The original spelling fails to parse. |

Compared with `d5ca117e87da`, all 480 existing directory verdicts are unchanged on both targets. The 478 comparisons have identical live unknown counts. The other two directories still refuse the plan before comparison. The new directory `move-merge-lookup` reads `unit different`. Both overload rows agree, while `legacy::f` changes because the call now selects `acme::h(int)`. The repeated using-declaration itself has no row. The two destination and qualifier revisions also change the API tests below. These are changes within the revisions themselves and are separate from the integration counts.

* In `move-merge-members`, both orders of `g()`, the hidden friend `f()` and the class `S` go from `Clash` to `OneEntity` with the function or class kind. The two typedef cases and the namespace alias go from `Redundant` to `OneEntity` with the typedef or alias kind.
* `move-merge-nested-answers` (the nested `a()`), `move-merge-using` (`h(int)`), `block_only_overloads_occupy_identities_without_lookup_bindings` and `a_stay_and_a_merge_give_each_set_its_key` (`f(char)` without a stay) change from `Clash` to `OneEntity(Function)`. The plan with the stay still succeeds.
* `move-merge-unnamed-enum` changes from acceptance to a clash. The incoming enumeration introduces `A` beside an existing variable. In `move-explicit-specialization` and `move-tag-hiding` an old helper also listed the template parameter `T`. That list now fails with `Unkeyable`. The corrected member list omits parameters and succeeds. See `a_listed_parameter_is_not_a_namespace_member`.
* `move-repeated-different` now accepts all three orderings where a growing overload set was rejected with `DifferentTargets`. The route of the repeated declaration agrees. `move-merge-inline-answers` accepts reopening an inline namespace without repeating the specifier. The opposite direction is still refused. `move-merge-unnamed` accepts a nested unnamed namespace that lacked a key.
* The five indirect lookups in `move-merge-overloads` change from ambiguity to acceptance. They reach an inline namespace, an unnamed namespace, one or two directives, or a using-declaration in an inline namespace. The same rule removes the refusals for `move-indirect-repeat`, `move-inline-tag`, the inline class in `move-merge-members`, the directive in `move-tag-hiding` and the two functions, variable, record and enumerator in `move-unnamed-name`.
* `move-merge-alias`, `move-path-tail` and `what_moves_along_is_not_in_the_way` accept the former indirect ambiguities at the namespace path, its tail and a staying overload reached by a directive.
* In `a_route_moves_with_the_namespace_that_holds_it` a listed using-declaration now yields the edited key in place of `UndecidedQualifier`. The inline case is still refused. In `qualified_closure` the same change covers a moving directive to a staying namespace, a later directive, a moving import of a staying name, a staying import of a moving name, a chain through `mid`, a library directive alone or alongside an internal one, and an outside namespace importing the moving name. The tests exercise the reverse moves too. A lookup that still mixes both sides in `x-undecided-qualifier` keeps both different verdicts.

### Harness and coverage

* `kiln_driver/tests/outcome_pairs.rs` compares the two projections in both orders and also constructs the inverse move where the edit admits it. The inverse of a member list drops exact names that stayed. In `move-member-retained` the old image moved C despite its stay. The corrected image keeps C and its partial specialization in the original namespace. The temporary order unknown is gone and both directions agree. An uninstantiated pattern had neither a live row nor an emitted symbol to expose the bad edit.
* `every_equal_pair_has_equal_ir` compares emitted LLVM items under the name map and rejects a map that collapses two symbols. It separately checks the order of function definitions and defined variables. `the_order_of_the_definitions_in_ir_is_seen` supplies positive controls. A marked `ir differs` pair must have a difference in its items. Equal-in-core results report that the IR comparison was skipped. There is no exception for a shared assembler name.
* The harness accepts separate option lines for the two inputs, preserves the side of a refusal and checks location masks with and without `-fkiln-builtin-literals`. The two target selections are x86_64 and AArch64. Header-dependent cases use the available host headers. The cases with x86 dispatch select that target explicitly.
* In the member-list reader a name lacks an owner only if none of its matches is selectable or owned. `move-bound-overload` and `move-bound-operator` compare equal with equal IR. The eight directories `real17-p14`, `real17-p14b`, `real17-p14d`, `real17-p14e` and their `real23` counterparts gained explicit move and stay instructions with unchanged assertions.
* `decl_identity_move/friend_grid.rs` checks the set of mapped namespace keys against the edited program before comparing the generated paths. The edit itself identifies 1,914 split cells. The generator restores 40 empty inline namespace openings. Splitting a namespace changes the number of openings, each of which has a key. Only the multiplicity of namespace openings is exempt. The test compares every other key with multiplicity.
* The differential generator in `xtask/outcome-diff/src/generate.rs` makes shifts, literal changes, renames, swaps and namespace wraps. The reader preserves the side of an unknown outcome. The pinned lists include touched declarations. The pair generator uses the same front-end options and driver path as the directory tests. For recovered trees `lambda_unit` calls the semantic walker. The capture error test uses `unit_outcome` to check the driver’s refusal and empty row lists.
* The changed declaration and string check from #2089 is now split between `a_changed_declaration_changes_the_row` and `a_changed_annotation_changes_the_row`. Both retain the different verdict. `unavailable_alone_changes_the_function` detects dropping the unavailable bit. In `x-string-bound` the second use in `Two::Two` initializes an array. Applying the first use’s decay to both loses the core difference in both literal modes.

### Measured limits of the destination check

Commit `7c092df4c216` adds six tests in `decl_identity_move/claim.rs` and documents their results in `spec/ast.md` §18.12.9, the outcome section of `spec/sema.md` and `docs/status/deviations.md`. It changes no implementation. The first five tests record current limitations. The sixth checks a valid repetition.

* `c_linkage_in_another_namespace_first` accepts the move when the C declaration in `other` comes first. With `acme` first the answer is `OneEntity(Function)` or `OneEntity(Variable)`. Both accepted examples read *unit different* against their edited forms.
* `a_stay_keeps_the_inline_namespace_open` accepts moving the namespace with `keep()` staying but refuses the member list with `DestinationAmbiguous`. The edited `q` still belongs to the inline namespace’s `sub`. The digest reads *unit different*. Both this example and the preceding function with its caller were also measured on x86_64 and AArch64 in both literal modes.
* `a_thread_local_definition_meets_a_non_thread_local_declaration` reports `OneEntity(Variable)` for an edit that kiln rejects.
* `a_function_meets_its_own_using_declaration` and `two_imports_keep_distinct_functions_of_one_signature` report `Clash` for edits that parse. The first edit redeclares one function. The second retains two functions with distinct keys.
* `a_repeated_import_beside_another_function_of_the_same_signature` accepts the repeated import and compares its keys with the edited program. Making `repeats` always return false changes this answer to `Clash` and fails the test.

### Sequence and alignment checks

* `f42eaacf3c38` adds four pairs. Each reads *unit unknown* with identical IR on x86_64 and AArch64. Omitting the name reservation in `taken_names` changes `sequence-name-taken` to equal. Ignoring `handed` when computing the epoch changes `sequence-handed-variable` to equal. Following only member initializers instead of also following the direct references changes `sequence-initializer-reference` to equal. Each was measured with that change alone. In `sequence-added-overload` the unused overload adds a declaration entry.
* `258f7d031796` adds the named test `alignment_moves_between_variable_redeclarations` and records the limit in the deviations table and the design page §10.7. Both edits read equal on both targets despite the store to `x` changing alignment from 64 to 4 and the load of `S::x` from 4 to 64. The test checks these differences explicitly. Every equal directory pair still has to pass the IR comparison. The design page also describes the unused overload and the swap of declarations with identical sequence entries.
* `dce07cfef69e` clarifies the test binding and corrects the changelog for #2110. The unknown result for users of `<string>` or `<iostream>` describes the earlier behaviour.

### Added integration controls

The following directories were introduced during integration. They have no earlier unit expectation to compare.

* `alias-order-plain` and `alias-order-used` exercise a bodyless alias on either side of its target and caller.
* `declared-maybe-undef-early-call`, `declared-maybe-undef-first`, `declared-maybe-undef-second` and `declared-maybe-undef-position` distinguish parameter facts across redeclarations. The early call observes a change in the generated freeze instruction.
* `enum-opaque-definition` and `enum-opaque-type` separate an opaque fixed declaration from a definition and a changed underlying type. In `declared-explicit-object` the plain function pointer to an explicit object member does not require the class row.
* `visibility-local-method-template` and `visibility-declared-pointer` each changed from different to equal with their respective visibility writes removed, despite different IR. `visibility-destroy-disabled` reads different with identical IR. `visibility-shared-asm-name` reads unknown by order and `visibility-shared-call-order` reads different by the caller. Both have different IR.
* `visibility-move` and `visibility-move-inlines` agree after mapping. `visibility-move-default` differs with different IR. `visibility-move-removed` differs with identical IR because the explicit attribute is recorded. `visibility-move-option` has a configuration mismatch and no rows.
* Four directories change the argument of `#define S(x) #x` from `alpha` to `alphabet`. With the literal table on and off, `stringize-sizeof` changes `n`, `stringize-array` changes the array bound and both rows `a` and `first`, and `stringize-length` changes the stored constant `k` while `len` and `g` agree. All three units differ. In `stringize-pointer` the unit and `p` agree in core and only `spelled_text` differs.
* Commit `4b8604b0e164` adds five C++23 pairs for unconverted pointers to members. All five units compare equal on x86_64 and AArch64 with the literal table on and off. Each checks that the declaring class stays out of the live set. Removing `!path.is_empty()` from `note_value` makes `value-member-unconverted-data`, `value-member-unconverted-function` and `value-member-unconverted-type` differ in `S`. In `value-member-unconverted-inherited`, `&D::y` names the member of `B` and the difference is in `B`. The unchanged program in `value-member-unconverted-closure` then reads unknown with `RefersToUnkeyable(Local)` on `S` and `S::l`.
* The two bound-name cases and the mixed qualifier reverse comparison are described above.

The emission test `a_constructor_uses_the_emitted_definition_in_c` checks the GNU inline definition chosen for the constructor list. Dropping the first-body check changes the answer for the earlier definition. The ABI notes and `Emit::emitted_at_definition` describe the nested local class and ignored member attribute limits. The semantic specification and design page record the explicit object pointer exception and the two variable facts, namely a defining declaration in the unit and a template declaration outside a class for a specialization. The comment at `pointee_string` records why the longer stored array check is defensive.
