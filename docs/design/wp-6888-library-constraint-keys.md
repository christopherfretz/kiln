# WP-6888. Why twelve library constraint checks lack certificates

At `48b428408f81`, the twelve selected `sat:` blocks matched byte for byte
between levels 22 and 19. Each reports `cert=0`. There are **14 skipped
places and eight misses** across them. Six of the eight misses come
from checking whether a type is closed. The twelve blocks show one argument list per
place. Across **all the argument lists compared below**, a single change
could clear every measured key at just three places.

## Results

`I` is `std::_Bit_iterator`, `P` is `const std::error_category *`, and
`N` is `__gnu_cxx::__normal_iterator<char *, std::span<char>>`.
A bare line number is in `bits/iterator_concepts.h`. Names in the
reduction column refer to the header-free programs in
[`library_constraint_keys.rs`](../../crates/kiln_driver/tests/library_constraint_keys.rs).
The quotations below are from [the AST specification](../../spec/ast.md).
A ruled limit means the account charges what the cited rule requires.

| Place | Key, abbreviated | Direct charges | Cause in the code | Class | Reduction | What a cure would be |
|---|---|---|---|---|---|---|
| concepts:294 | `__weakly_eq_cmp_with<int, char *>` | 3 unknown | Later requirements, `note_skipped_requirements` | Ruled limit | `Eq` | Prove the later operators need no lookup at definition or substitution |
| 382 | `__iter_with_nested_types<unsigned long>` | 3 unknown | Same, for types | Ruled limit | `Types` | Prove the same for the three later type names |
| 323 | `__cpp17_iterator<unsigned long>` | 3 unknown + 1 conjunct | Same, plus `note_skipped_arm` | Ruled limit | `Iter` | Cover the later operators and record the ordering effect of the skipped conjunct |
| format:1318 | `__formattable_float<int>` | 1 unknown | `parameter_behind` | Ruled limit | `Write<int>` | Prove the plain argument adds no lookup after the call fails |
| compare:529 | `__3way_builtin_ptr_cmp<P, P>` | 1 unknown + 1 miss | `parameter_behind` and `add_token_less_miss` | Ruled limit | `Member<I*>` | Account for the argument cast and prove type closure here and in `convertible_to` |
| 260 | `__has_member_element_type<I>` | 1 miss | `add_token_less_miss` | Ruled limit | `Elem<I>` | Record the class and base declarations read by the failed lookup |
| 109 | `__adl_imove<I &>` | 1 miss | `add_token_less_miss` | Ruled limit | `Move<I&>` | Cover class reads here and in `__class_or_enum`, and its skipped disjuncts |
| 518 | `__iter_concept_impl<I>` | 1 miss | `add_token_less_miss` | Ruled limit | `Q` at 16 | Cover class reads and the choice of iterator traits through `__iter_traits` |
| 525 | `__iter_concept_impl<I>` | 1 miss | `add_token_less_miss` | Ruled limit | `Q` at 19 | Cover the same reads and choice for the category lookup |
| 533 | `__iter_concept_impl<I>` | 1 miss + 1 conjunct | Same, plus `note_skipped_arm` | Ruled limit | `Q` at 23 | Cover both reads and the choice, plus the skipped conjunct's effect on ordering |
| bits/ptr_traits.h:87 | `__ptr_traits_elem<N, void>` | 1 miss | `add_completion_miss` | Ruled limit | `P<Base<int>>` | Record the class whose definition the type lookup needed |
| concepts:186 | `__adl_swap<I &, I &>` | 1 unknown + 1 miss | `note_skipped_arm` and `end_deduced_default_attempt` | Ruled limit | `N::Swap` | Record the ordering effect, signature reads through `_Require` and the reads and skips in `__class_or_enum` |

### What one change could clear

For each measured key below, suppose one cause is fully accounted for and
all other charges and edges stay in place. Count a place only if that same
change covers every compared key there. These are upper bounds inferred
from the dumps. No charge was suppressed in these runs.

| Cause accounted for alone | Keys at 22 | Keys at 19 | Which keys | Whole places |
|---|---:|---:|---|---|
| Argument beside the failed lookup | 12 | 12 | First row of 1318 below | 0 |
| Later requirements | 9 | 10 | All pairs at 294 and the one key at 382 | 2 (294, 382) |
| Unnamed class completion | 7 | 7 | Five at 260 and both at 87 | 1 (87) |
| Type closure | 2 | 2 | Both bit iterators at 260 | 0 |
| Constraint ordering, signature, class extent or a child alone | 0 | 0 | None | 0 |
| **Total** | **30** | **31** | | **3** |

The extra pair at level 19 is `unsigned long, const wchar_t *` at 294.
Nine places need more than one change across their keys.

- At 1318, `basic_string_view<char>` and `basic_string_view<wchar_t>` need
  the unnamed completion **as well as** the argument proof.
- At 260 the causes differ **between** keys. The three `__normal_iterator`
  keys (two span iterators and the vector iterator) and both `_Sink_iter`
  keys need the unnamed completion alone. Both reverse iterators read a
  charged class and rely on two uncertified `__iterator_traits` partials.
- At 323 the later requirements leave a skipped conjunct. At 109, 186,
  518, 525, 533 and 529 the direct charges coexist with charged children.

### Charges reached through other keys

I followed every `delegation=` recursively, including edges from certified
keys. I also followed attempts at each key's own selection place, omitting
self and base-clause attempts as `WrittenRefs::subst_reliance` does.
The [script](#following-the-keys) prints the full key names per root and
once per distinct target. The counts below exclude the starting keys.
I traversed each dump separately before taking the union by full key.

| Level | Delegation targets | Of these, `cert=0` | Additional targets through attempts | All targets | Of these, `cert=0` |
|---|---:|---:|---:|---:|---:|
| 22 | 102 | 54 | 15 | 117 | 54 |
| 19 | 104 | 54 | 15 | 119 | 54 |

The additional pair at 19 adds only `__cref<const wchar_t *>` and
`remove_reference_t<const wchar_t *>`. With that pair left out, both levels
give the first row. Following all edges **changes none of the single-cause
counts**. Every key counted in the four nonzero rows above has only
certified targets or none. At 518, 525 and 533 even accounting for the
direct misses, the alias and the trait at 223 leaves the type check at
382 and the skipped conjuncts reached through 422 and 487.

#### Why the reached keys fail

The quoted rules for [skips](#skips-181415) (ordering), [misses](#misses-181411)
(closed types and signature) and [class reads](#changing-the-arguments)
(extent and trait) apply here too. Two more rules from §18.14.11 matter.

**Reliance.**

> A consumer that walks the table itself must follow both kinds of edge
> recursively: the key's delegation records (`subst_delegations`), and the
> keys attempted at the key's own selection place
> (`subst_attempts_at(SelectionPlace::Subst(key))`), except `BaseClause`
> attempts and the key's attempt on itself. It requires `unaccounted() ==
> Some(0)` on every reached key: a numeric zero on the key and on all it
> delegates to is not enough, because a key attempted at its place can be
> charged (WP-5838).

`subst_certified` propagates a failed verdict to each caller on the reverse
edges built by `subst_reliance`. The rows marked *reliance* have zero direct
charges. There are 18 such keys and 36 with direct charges among the 54.
Each of the 18 requires the indicated target to be certified. For 422 and
487, the partial match reaches the satisfaction check at the same line.
That check skips the right conjunct and reaches 390. For 400 the check
reaches 382 directly. At 232 the check reaches 223, which delegates to
the three partial matches at 400, 422 and 487.

**Rule L.**

> Whatever the search finds, and whatever its form (an unqualified name's
> class-scope step that finds nothing included: a choice that brought the
> name in would hide the outer declaration; a failed qualified lookup: it
> would flip a substitution failure), each class it went through whose
> choice is missed charges the innermost open holder (rule L; H1: the
> innermost key, extent or deduced-default attempt); the member extents
> around a key are charged by rule K when that key closes.

> A class's choice is missed when its committed `BaseClause` key is not
> certified (its own account, or a delegation it records, for example the
> alias that names the base), or, with no committed key (a key a module
> image left out included), when its pattern has an impure base-clause; a
> declared class (non-template, explicit specialization) carries its bases
> in its own declaration extent instead.

For the seven `_Require` arguments below, the only delegation from that
alias is to the certified `__enable_if_t<true, void>`. The miss came by a
different route. At both levels `end_deduced_default_attempt` first called
`charge_once` on the `__and_` base clause at type_traits:176:12 with a
signature miss. Its argument pack was the same as the alias's. In
`drain_base_choice_reads`, `apply_base_choice_read` saw that class's
uncertified base choice with no covering delegation. The alias still had
zero misses. `apply_extent_charge_with_memo_limit` called `charge_once`,
leaving one at type_traits:2224:11. The base-clause key is evidence for
the miss, outside the delegation totals. A proof would have to account for
the signature evaluation and the resulting base choice.

At 382 the two bit iterators have four rows and no skipped requirement.
`add_token_less_miss` charges their `RequiresExpr`. The `unsigned long`
case in the first table has three later requirements instead. At 422 and
487 I saw `note_skipped_arm` append a `Conjunct` event for each failed
left operand. These are the same ordering charges as at 533. I traced
the four files with uncertified descendants at both levels. The dumps
matched their uninstrumented versions byte for byte.

| Child | Setter and cause | Class | What a cure would be |
|---|---|---|---|
| `__class_or_enum<I>` at concepts:117 | `note_skipped_arm` records two `disjunct-after-satisfied` skips at 118:23 and 118:42 after `is_class_v` succeeds. `add_token_less_miss` adds the closed-type miss on an `UnresolvedLookupExpr`. | Ruled limit | Cover both disjuncts in ordering and the type read. See `ClassOrEnum<I>` in the reduction. |
| `__iter_traits<I, I>` at 237 | Looking up `::type` instantiates `__iter_traits_impl<I, I>`. Its charged extent reaches `charge_once` via `end_extent` and `note_extent_miss_with`. The second read via `link_completion_as` leaves one miss. | Ruled limit | Record the selected class definition and its partial match, including the trait check below. |
| `__primary_traits_iter<I>` at 223 | In `eval_binary_trait`, `trait_complete` needs `iterator_traits<I>` for `__is_base_of`. `link_completion_as` reads its charged summary through `note_extent_miss` and `charge_once`. The watch reports `miss-in-trait`. | Ruled limit | Link the trait to the class records that establish its bases. |
| `convertible_to<P, const volatile void *>` at concepts:72 | `add_token_less_miss` adds the closed-type miss on the `RequiresExpr` containing the cast. | Ruled limit | Cover the type read through the pointer in this check as well as in the caller. |

For `I`, both ADL checks use the first child. The swap check also reaches the
charged return-type alias `_Require`. All three iterator partials use the
second child, which reaches the third through the partial match and
constraint check of `__iter_traits_impl`. Both comparison operands reach
the same `convertible_to` key.

#### Every uncertified target

Here `J` is `std::_Bit_const_iterator`. The other abbreviations are those
of [the argument comparison](#changing-the-arguments). `A<T>` stands for
the pack `__not_<__is_tuple_like<T>>, is_move_constructible<T>,
is_move_assignable<T>` used by both `_Require` and `__and_`. The last
column identifies the quoted rule above or in the linked sections.
A given partial and its satisfaction check are separate keys.

| Place | Target at both levels | Setter or propagator | Class and rule |
|---|---|---|---|
| 223:15 | `sat:__primary_traits_iter<I>` | `link_completion_as` → `charge_once` | Ruled limit, trait, extent |
| 223:15 | `sat:__primary_traits_iter<J>` | `link_completion_as` → `charge_once` | Ruled limit, trait, extent |
| 232:14 | `partial:__iter_traits_impl<I, I>` | `subst_certified` | Ruled limit, reliance to `sat` at 232 |
| 232:14 | `sat:__iter_traits_impl<I, I>` | `subst_certified` | Ruled limit, reliance to 223 |
| 232:14 | `partial:__iter_traits_impl<J, J>` | `subst_certified` | Ruled limit, reliance to `sat` at 232 |
| 232:14 | `sat:__iter_traits_impl<J, J>` | `subst_certified` | Ruled limit, reliance to 223 |
| 237:13 | `alias:__iter_traits<I, I>` | `end_extent` → `charge_once` | Ruled limit, class extent |
| 237:13 | `alias:__iter_traits<J, J>` | `end_extent` → `charge_once` | Ruled limit, class extent |
| 382:15 | `sat:__iter_with_nested_types<I>` | `add_token_less_miss` | Ruled limit, closed types |
| 382:15 | `sat:__iter_with_nested_types<J>` | `add_token_less_miss` | Ruled limit, closed types |
| 390:15 | `sat:__iter_without_nested_types<I>` | `subst_certified` | Ruled limit, reliance to 382 |
| 390:15 | `sat:__iter_without_nested_types<J>` | `subst_certified` | Ruled limit, reliance to 382 |
| 400:12 | `sat:__iterator_traits<I>` | `subst_certified` | Ruled limit, reliance to 382 |
| 400:12 | `partial:__iterator_traits<I, void>` | `subst_certified` | Ruled limit, reliance to `sat` at 400 |
| 400:12 | `sat:__iterator_traits<J>` | `subst_certified` | Ruled limit, reliance to 382 |
| 400:12 | `partial:__iterator_traits<J, void>` | `subst_certified` | Ruled limit, reliance to `sat` at 400 |
| 422:12 | `sat:__iterator_traits<I>` | `note_skipped_arm` | Ruled limit, ordering at 421:11 |
| 422:12 | `partial:__iterator_traits<I, void>` | `subst_certified` | Ruled limit, reliance to `sat` at 422 |
| 422:12 | `sat:__iterator_traits<J>` | `note_skipped_arm` | Ruled limit, ordering at 421:11 |
| 422:12 | `partial:__iterator_traits<J, void>` | `subst_certified` | Ruled limit, reliance to `sat` at 422 |
| 422:12 | `sat:__iterator_traits<N<char>>` | `note_skipped_arm` | Ruled limit, ordering at 421:11 |
| 422:12 | `partial:__iterator_traits<N<char>, void>` | `subst_certified` | Ruled limit, reliance to `sat` at 422 |
| 422:12 | `sat:__iterator_traits<N<wchar_t>>` | `note_skipped_arm` | Ruled limit, ordering at 421:11 |
| 422:12 | `partial:__iterator_traits<N<wchar_t>, void>` | `subst_certified` | Ruled limit, reliance to `sat` at 422 |
| 487:12 | `sat:__iterator_traits<I>` | `note_skipped_arm` | Ruled limit, ordering at 486:11 |
| 487:12 | `partial:__iterator_traits<I, void>` | `subst_certified` | Ruled limit, reliance to `sat` at 487 |
| 487:12 | `sat:__iterator_traits<J>` | `note_skipped_arm` | Ruled limit, ordering at 486:11 |
| 487:12 | `partial:__iterator_traits<J, void>` | `subst_certified` | Ruled limit, reliance to `sat` at 487 |
| 487:12 | `sat:__iterator_traits<N<char>>` | `note_skipped_arm` | Ruled limit, ordering at 486:11 |
| 487:12 | `partial:__iterator_traits<N<char>, void>` | `subst_certified` | Ruled limit, reliance to `sat` at 487 |
| 487:12 | `sat:__iterator_traits<N<wchar_t>>` | `note_skipped_arm` | Ruled limit, ordering at 486:11 |
| 487:12 | `partial:__iterator_traits<N<wchar_t>, void>` | `subst_certified` | Ruled limit, reliance to `sat` at 487 |
| concepts:117:15 | `sat:__class_or_enum<I>` | `note_skipped_arm` × 2 + `add_token_less_miss` | Ruled limit, ordering + closed types |
| concepts:117:15 | `sat:__class_or_enum<J>` | `note_skipped_arm` × 2 + `add_token_less_miss` | Ruled limit, ordering + closed types |
| concepts:117:15 | `sat:__class_or_enum<N<char>>` | `note_skipped_arm` × 2 | Ruled limit, ordering |
| concepts:117:15 | `sat:__class_or_enum<N<wchar_t>>` | `note_skipped_arm` × 2 | Ruled limit, ordering |
| concepts:117:15 | `sat:__class_or_enum<R<char>>` | `note_skipped_arm` × 2 | Ruled limit, ordering |
| concepts:117:15 | `sat:__class_or_enum<R<wchar_t>>` | `note_skipped_arm` × 2 | Ruled limit, ordering |
| concepts:117:15 | `sat:__class_or_enum<S<char>>` | `note_skipped_arm` × 2 | Ruled limit, ordering |
| concepts:117:15 | `sat:__class_or_enum<S<wchar_t>>` | `note_skipped_arm` × 2 | Ruled limit, ordering |
| concepts:117:15 | `sat:__class_or_enum<V>` | `note_skipped_arm` × 2 | Ruled limit, ordering |
| concepts:117:15 | `sat:__class_or_enum<const I>` | `note_skipped_arm` × 2 + `add_token_less_miss` | Ruled limit, ordering + closed types |
| concepts:117:15 | `sat:__class_or_enum<const J>` | `note_skipped_arm` × 2 + `add_token_less_miss` | Ruled limit, ordering + closed types |
| concepts:117:15 | `sat:__class_or_enum<const N<char>>` | `note_skipped_arm` × 2 | Ruled limit, ordering |
| concepts:117:15 | `sat:__class_or_enum<const N<wchar_t>>` | `note_skipped_arm` × 2 | Ruled limit, ordering |
| concepts:117:15 | `sat:__class_or_enum<const V>` | `note_skipped_arm` × 2 | Ruled limit, ordering |
| concepts:72:13 | `sat:convertible_to<P, const volatile void *>` | `add_token_less_miss` | Ruled limit, closed types |
| type_traits:2224:11 | `alias:_Require<A<I>>` | `apply_base_choice_read` → `charge_once` | Ruled limit, rule L, signature |
| type_traits:2224:11 | `alias:_Require<A<J>>` | `apply_base_choice_read` → `charge_once` | Ruled limit, rule L, signature |
| type_traits:2224:11 | `alias:_Require<A<N<char>>>` | `apply_base_choice_read` → `charge_once` | Ruled limit, rule L, signature |
| type_traits:2224:11 | `alias:_Require<A<N<wchar_t>>>` | `apply_base_choice_read` → `charge_once` | Ruled limit, rule L, signature |
| type_traits:2224:11 | `alias:_Require<A<R<char>>>` | `apply_base_choice_read` → `charge_once` | Ruled limit, rule L, signature |
| type_traits:2224:11 | `alias:_Require<A<R<wchar_t>>>` | `apply_base_choice_read` → `charge_once` | Ruled limit, rule L, signature |
| type_traits:2224:11 | `alias:_Require<A<V>>` | `apply_base_choice_read` → `charge_once` | Ruled limit, rule L, signature |

#### Every certified target

The lists below expand over the same measured arguments. The last two
rows are the extra selection attempts. No key in this table had a charge.

| Place | Key and arguments | 22 | 19 |
|---|---|---:|---:|
| concepts:114:13 | `alias:__cref<T>` for each distinct operand type of the pairs at 294 | 7 | 8 |
| type_traits:1640:11 | `alias:remove_reference_t<T>` for those same operand types and each reference below at 1619 | 21 | 22 |
| type_traits:1591:11 | `alias:remove_cv_t<T>` for each argument at 1318 | 14 | 14 |
| type_traits:116:11 | `alias:__enable_if_t<true, void>` | 1 | 1 |
| 382:15 | `sat:__iter_with_nested_types<N<C>>` | 2 | 2 |
| 390:15 | `sat:__iter_without_nested_types<N<C>>` | 2 | 2 |
| type_traits:3368:25 | `var-init:is_convertible_v<P, const volatile void *>` | 1 | 1 |
| type_traits:111:12 | `partial:enable_if<true, void>` | 1 | 1 |
| type_traits:1619:12 | `partial:remove_reference<T &>` for `I`, `J`, `N<C>`, `V` and their const forms, plus `S<C>` and `R<C>` | 14 | 14 |

## Changing the arguments

I compared the accounts, skipped positions, miss positions and uncertified
delegations at both levels. In this section `C` ranges over `char` and
`wchar_t`. Write `N<C>` for the span iterator above with character type
`C`, `R<C>` for `std::reverse_iterator<N<C>>`, `S<C>` for
`std::__format::_Sink_iter<C>`, and `V` for `std::vector<X>::iterator`
with `struct X {};`. The two bit iterators are `I` and
`std::_Bit_const_iterator`. A matching total can hide a different setter.

| Place | Arguments compared | Result at 22 and 19 |
|---|---|---|
| 1318 | `bool`, `char`, `wchar_t`, `int`, `unsigned int`, `long long`, `unsigned long long`, `__int128`, `unsigned __int128`, `const char *`, `const wchar_t *`, `const void *` | Same one skip at 1320:38 |
| 1318 | `std::basic_string_view<C>` | Same skip **plus** one unnamed completion at 1318:13. See `Write<B<int>>` |
| 294 | `int`, `unsigned int` or `unsigned long` paired with `C *`, also `long, char *` and `unsigned long, const char *` | Same three skips. The format header also gave `unsigned long, const wchar_t *` at 19 only, with those skips |
| 109 | Both bit iterators, `N<C>`, `V`, each by mutable and const lvalue reference | All have one miss and rely on `__class_or_enum`. Bit iterators fail the closed-type check. `N<C>` needs an unnamed completion. `V` reads bases by ADL, with places 111:11 and 111:33 |
| 260 | Both bit iterators, `N<C>`, `V`, `S<C>`, `R<C>`, by value | One miss each. Only the bit iterators take the closed-type charge. `N<C>`, `V` and `S<C>` need unnamed completions. `R<C>` reads a charged class at 261:4 and 261:15 and delegates to uncertified `__iterator_traits` partials at 422 and 487 |
| 186 | Two lvalue references to the same type, for both bit iterators, `N<C>`, `V`, `S<C>`, `R<C>` | All skip 188:9 and have one miss and a charged `__class_or_enum`. Bit and span iterators read the signature. `V` also reads ADL bases and `R<C>` a charged class. Both reverse cases also reach the two `__iterator_traits` partials. `S<C>` has an unnamed completion at 186:10 and no charged `_Require` delegation |
| 518, 525, 533 | Both bit iterators | Same three respective accounts, including the conjunct only at 533 |
| 87 | `N<C>` | Same one unnamed completion |
| 323, 382, 529 | One argument list per place | As in the first table |

The extent rule in §18.14.11 (WP-5026) applies to the alias and trait above
and to the following class reads.

> An entity extent records it in a summary kept with the entity, and every
> substitution that reaches the entity, at its first instantiation or later,
> is charged once while the summary is set.

For the trait, §18.14.11 names the example explicitly.

> An example in libstdc++ is `__primary_traits_iter<I>`, which is
> `__is_base_of(__iterator_traits<I, void>, iterator_traits<I>)`: a program
> that specializes `iterator_traits<I>` flips the answer. It is counted,
> with the keys that reach it (`__iter_traits`, `__iter_concept`), until
> such a key reaches the records of the class that it completes (WP-5834).

The two class reads in the variants use the summary of an earlier
instantiation (§18.14.11, **Extents**, WP-5026 and rule B). The
`a_read_of_a_class_definition_and_an_adl_base` test makes the summary
observable with an array bound. `link_completion_as` reads it when looking
up a member type. `note_adl_bases_read` reads it when collecting associated
classes with bases. Both go through `note_extent_miss` and
`apply_extent_charge_with_memo_limit` to `charge_once`. In the reverse
iterator type check, draining the base choice also reaches an already
charged scope. These are **RULED** reads. A proof would need to cover the
class declaration or the bases read by ADL and the charged children.

## From a lookup to a charge

I traced the scope events and the miss count before and after the calls
in `charge_key_values`, the expression that returned true from
`constraints_can_select`, and the callers of `charge_once` and
`route_attempt`. The traced runs produced the same dumps as the original
binary. The relevant files are
[`written_keys.rs`](../../crates/kiln_sema/src/written_keys.rs),
[`skips.rs`](../../crates/kiln_sema/src/written_keys/skips.rs) and
[`written_refs_subst_trivial.rs`](../../crates/kiln_ast/src/written_refs_subst_trivial.rs).

### Skips (§18.14.15)

**Later requirements, WP-6223.**

> A place in a requirement of a requires-expression behind the one that
> failed is `unknown` too, whatever the failure is (WP-6223):
> `later-requirement` is not given, because a failure for kiln need not be
> one for g++, and because a compiler can instantiate a part of the later
> requirement when it reads the definition.

`requires_expr` in
`templ/concepts/requires.rs` stops at requirement 1 in each of the three
reductions. `note_skipped_requirements` appends `SkipFrom`,
`RequiresStop(1)` and `Skipped(expr, Unknown, true)`.
`compute_key_account` counts the three silent region entries in each
key. `compute_key_skips` assigns them the word `unknown` and
`attribute_to_stops` associates the stop. The same entries appear under
`unaccounted-silent` and count once. At 323 these are the two increments
and the outer dereference in later requirements. A proof must address
both the point of failure and instantiation at definition time. See
[the counterexamples](wp-6223-later-requirement.md).

**An operand beside the failure counts.**

> Everything else that kiln finds counts, above all **an operand beside the
> one that failed** (**Known false certificates** has the forms in which it
> finds none): g++ 13, 14 and 16.1 substitute it and look up its names, and
> a program's value can depend on it.

With no later requirement, the last flag on `Skipped` is false.
With no silent entry to label,
`compute_key_skips` excludes ranges needed by recorded lookups and calls
`parameter_behind` on the remaining names from the stop. The first
dependent parameter it finds is `__t` at 1320:38 in the qualified
`to_chars` call. At 537:54 it is the type `_Up` of the argument cast
following the failed member lookup. The unresolved rows already have
`Reach` and `Credit`. A proof for a plain argument must still account for
a type or an expression inside a later argument that can itself perform
lookup. `Member<int *>` isolates the cast charge.

**An operand skipped by a constraint counts.**

> **A skipped operand of a constraint counts**, although no compiler checks
> it once the operand to its left decides.

In `templ/concepts/sat.rs`, `skip_constraint_roots` calls `note_skipped_arm`.
The failed conjunctions skip `copyable` at 328:7 and
`__primary_traits_iter` at 532:7. The true left operand at concepts:187
skips the second `__class_or_enum` check. Its argument uses
`remove_reference_t`, outside the plain parameter forms for a disjunct
in `arm_is_skipped_whole`. It stays `unknown`. Each `Skipped` contributes
one operand here. The spec keeps an operand that can participate in
ordering via the constraint's normal form, even where the particular
check makes no comparison. Accounting for order requires evidence of
those comparisons.

`commit_recorded_key` adds `skips.charged` to the ordinary account.
Neither `after=` nor an extra description of a stop increments the count.

### Misses (§18.14.11)

**Closed types, WP-5645.**

> So a check of a written template-head or of a concept counts one
> unaccounted lookup when a type that its arguments (or those of a class
> around the declaration) are made of is written outside templates and is
> not *closed*, and its constraint does more with the arguments than name
> them.

For the six closed-type cases in the first table, the count remained zero
through `add_completion_miss`. It became one in
`add_token_less_miss` at the call to `WrittenRefs::selects_without_token`.
In `constraints_can_select`, the triggering node was a dependent
`RequiresExpr`. The `expr_can_select` arm asks
`Arguments::unclosed(Need::All)`, including types behind references and
pointers. A class written outside templates can depend on a specialization.
For example, `_Bit_iterator_base` derives from a specialization of
`std::iterator`, and `error_category` declares a function returning
`std::string`. The reduced `I` has a template base. The same failed
type and call lookups for `Plain` are certified. To narrow the check,
record what the lookup reads of the class, including bases that could
supply a missing member. A specialization of `Base<int>` that adds
`using element = int;` can change `Elem<I>`.

**Classes completed without a name, WP-6366.**

> A `Satisfaction` […] key whose substitution asks
> for the definition of a class made from a template (a specialization, or a
> class inside of one) counts one unaccounted lookup, however many such
> classes there are, when none of its rows names the class: as its entity,
> as the class of its entity or of the using-declaration that the name
> found, or as the class that the name was looked up in.

At `ptr_traits.h:87`, `Completes` precedes `Reach` and `Credit` for the
type requirement. A lookup of `element_type` needs the definition of the iterator
specialization. Its unresolved row does not name that class.
`completes_unnamed_class` makes `add_completion_miss` set the count to one.
The next check sees a miss already. A partial match alone cannot say
whether the definition was present. The completion needs its own evidence.

**Deduced signature, WP-5018.**

> A call in the key's region whose deduction substitutes the callee's
> signature (return and parameter types, explicitly specified or deduced,
> and a pending explicit-specifier) charges the key one miss when that
> substitution's evaluations reach any of the above (unevaluated operand
> forms, variable template reads, calls and constructions with dependent
> constexpr definitions), whether the deduction is accepted or rejected
> (WP-5018): a succeeding `Deduction` key commits nothing (§18.14.3), so no
> other key holds that evidence.

At `concepts:190` the unqualified call considers the deleted template and
the ADL candidate `std::swap` at `type_traits:2728`. Its result uses
`_Require`. In `deduce_spec`,
`deduced_signature_missed` sees the specialization's extent bit.
`end_deduced_default_attempt` charges the caller through `charge_once`.
`probe_member_extent` reaches the bit again. The count stays one.
`end_miss_watch` records both the requirement and its atomic constraint
as `MissAt` events. In the reduction `Enable` reads a size in the
return type. With `Plain` the extra candidate is absent and just the
disjunct remains. A proof would have to preserve the signature reads
even when the call fails.

`miss_places` reports `miss-in-key` when no printable `MissAt` remains.
The template position alone cannot distinguish the first two causes.

### Unplaced checks (§18.14.12)

`route_attempt` uses `unswept:spec-replay` inside substitution when there
is no collector or declared performer for the check. That path records
placement and contributed zero to these counts. The traces identified the following replays.

- compare:529 — the `if constexpr` at compare:552 in the body of
  `compare_three_way::operator()`, instantiated to deduce the result of
  the call in `error_category::operator<=>`.
- concepts:186 — a cached concept check in `_Swap::_S_noexcept` at
  concepts:200 during exception specification substitution. The check
  also has a substitution place at `_Swap::operator()`.
- 518, 525 and 533 — partial selection while completing
  `__iter_concept_impl` in the qualified type of `__iter_concept` at 543
  for a type requirement.
- ptr_traits.h:87 — partial selection through `__ptr_traits_elem_t`
  in the base of `pointer_traits` while substituting the return type of
  the discarded `__to_address` candidate.

Compare the tests of `Member<I *>` in a static assertion and in the body
of a function with a deduced return type. Both have the miss and the skip.
Only the latter has the replay marker.

## Reproduction

I used libstdc++ 13 (GCC 13.3) on aarch64 Linux. Each line below describes
a separate source file. An include occupies line 1. A statement, if any,
starts at column 1 on line 2.

| File | Include | Statement |
|---|---|---|
| Bit iterators | `<vector>` | none |
| Formatting, span iterators, reverse iterators, sinks, pointer traits and additional equality pairs | `<format>` | none |
| Pointer comparison | `<system_error>` | none |
| Equality | `<concepts>` | `static_assert(!std::__detail::__weakly_eq_cmp_with<int, char *>);` |
| Iterator | `<bits/iterator_concepts.h>` | `static_assert(!std::__detail::__cpp17_iterator<unsigned long>);` |
| Nested types | `<bits/iterator_concepts.h>` | `static_assert(!std::__detail::__iter_with_nested_types<unsigned long>);` |

For the vector of a class I used this additional file.

```cpp
#include <vector>
struct X {};
using I = std::vector<X>::iterator;
template<class T> constexpr bool check =
 !std::ranges::__cust_imove::__adl_imove<T&>
 && !std::ranges::__cust_imove::__adl_imove<const T&>
 && !std::__detail::__has_member_element_type<T>
 && !std::ranges::__cust_swap::__adl_swap<T&, T&>;
static_assert(check<I>);
```

For each file as `test.cpp` I ran

```sh
for level in 22 19; do
  KILN_LLVM_DIR=/usr/lib/llvm-$level kiln++ \
    --gcc-install-dir=/usr/lib/gcc/$(uname -m)-linux-gnu/13 \
    -std=gnu++23 -DNDEBUG -fclang-compat=$level -fsyntax-only \
    -fkiln-written-ref-keys -fkiln-dump-written-refs test.cpp > keys.$level
done
```

### Following the keys

Save the following Python 3 script as `follow.py`. Use the file stems
`onlyvector`, `onlyformat`, `onlysystem_error`, `eq`, `cpp17`, `nested`
in the order of the reproduction table, and `allvec` for the additional
file. Save the corresponding dumps as `stem.22` and `stem.19`.

```sh
python3 follow.py 22 > edges.22
python3 follow.py 19 > edges.19
```

`selected` limits the roots to the argument comparison. `cause` transcribes
the traced direct causes for this set only. A zero account contributes
no cause of its own. For each root the script takes the union of its
causes and those of all its uncertified targets, then counts singletons
by key and again by place. Repeated roots across files count once.
Each `target` line gives the route, the certificate bit and the full key.
For each `_Require` target the script checks the same argument pack in
the base-clause account separately.

```python
from collections import Counter, defaultdict
from pathlib import Path
import re, sys

level = sys.argv[1]
def selected(file, k):
    head, _, args = k.partition('<')
    if not head.startswith('sat:'):
        return False
    site = head.split('@')[-1].rsplit(':', 1)[0]
    line = site.split(':')[-1]
    if file == 'eq':
        return site == 'concepts:294' and args == 'int, char *>'
    if file in ('nested', 'cpp17'):
        n = '382' if file == 'nested' else '323'
        return site == 'iterator_concepts.h:' + n and args == 'unsigned long>'
    if file == 'onlysystem_error':
        return site == 'compare:529' and args == 'const std::error_category *, const std::error_category *>'
    if site not in ('concepts:186', 'concepts:294', 'ptr_traits.h:87', 'format:1318',
                    *('iterator_concepts.h:' + n for n in ('109','260','518','525','533'))):
        return False
    if file == 'onlyvector':
        return line in ('109','260','518','525','533','186') and '_Bit_' in args
    if file == 'allvec':
        return line in ('109','260','186') and 'vector<X,' in args
    if line == '294':
        return re.fullmatch(r'(int|long|unsigned int|unsigned long), (const )?(char|wchar_t) \*>', args)
    if line == '109' and 'reverse_iterator' in args:
        return False
    return line == '1318' or (line in ('87','109','186','260')
                              and ('__normal_iterator' in args or '_Sink_iter' in args))

def follow(root, extra):
    seen, todo = set(), [root]
    while todo:
        k = todo.pop()
        for t in edges[k] | (attempts[k] if extra else set()):
            if t not in seen:
                seen.add(t)
                todo.append(t)
    return seen

def cause(k):
    if 'unaccounted=0 ' in record[k]:
        return set()
    n = k.split('<', 1)[0].split(':')[-2]
    if n == '294' or (n == '382' and k.endswith('<unsigned long>')):
        return {'later'}
    if n == '1318':
        return {'argument', 'completion'} if 'basic_string_view' in k else {'argument'}
    if n == '87' or (n == '260' and '_Bit_' not in k and 'reverse_iterator' not in k):
        return {'completion'}
    if n in ('260','109','518','525','533','382','72') and ('_Bit_' in k or n == '72'):
        return {'closure', 'ordering'} if n == '533' else {'closure'}
    if n == '117':
        return {'ordering', 'closure'} if '_Bit_' in k else {'ordering'}
    if n in ('422','487'):
        return {'ordering'}
    if n == '109':
        return {'bases' if 'vector<X,' in k else 'completion'}
    if n == '260':
        return {'extent'}
    if n == '323':
        return {'later', 'ordering'}
    if n == '529':
        return {'argument', 'closure'}
    if n == '186':
        if '_Sink_iter' in k:
            return {'ordering', 'completion'}
        extra = {'bases'} if 'vector<X,' in k else {'extent'} if 'reverse_iterator' in k else set()
        return {'ordering', 'signature'} | extra
    reason = {'237':'extent', '223':'trait', '2224':'base choice'}
    return {reason[n]}

roots, delegated, full, failed = {}, set(), set(), set()
for file in ('eq','nested','cpp17','onlysystem_error','onlyvector','allvec','onlyformat'):
    record, edges, attempts = {}, defaultdict(set), defaultdict(set)
    for row in Path(f'{file}.{level}').read_text().splitlines():
        if not row.startswith('keys  key='):
            continue
        k, sep, v = row[10:].partition(' rows=')
        if sep:
            record[k] = v
        k, sep, v = row[10:].partition(' delegation=')
        if sep:
            edges[k].add(v)
        k, sep, v = row[10:].partition(' place=subst:')
        if sep and k != v and not k.startswith('base-clause:'):
            attempts[v].add(k)
    for root in record:
        if 'cert=0' not in record[root] or not selected(file, root):
            continue
        ds, all_keys = follow(root, False), follow(root, True)
        bad = {k for k in all_keys if 'cert=0' in record[k]}
        for k in sorted(bad):
            if k.startswith('alias:std::_Require@type_traits:2224:11<'):
                base = 'base-clause:std::__and_@type_traits:176:12<' + k.split('<', 1)[1]
                assert record[base] == '1 unaccounted=1 cert=0'
                print('base read', base)
        delegated.update(ds)
        full.update(all_keys)
        failed.update(bad)
        causes = set().union(*(cause(k) for k in bad | {root}))
        # In these dumps all single-cause roots have clean targets.
        assert len(causes) != 1 or not bad
        previous = roots.setdefault(root, causes)
        assert causes and previous == causes
        print('root', file, root, sorted(causes))
        for k in sorted(all_keys):
            print(root, '->' if k in ds else 'attempt', k, record[k])
for k in sorted(full):
    print('target', 'delegation' if k in delegated else 'attempt', int(k not in failed), k)
print(len(delegated), len(delegated & failed), len(full), len(failed))
by_place = defaultdict(set)
for k, causes in roots.items():
    by_place[k.split('<', 1)[0]].update(causes)
for group in (roots, by_place):
    print(Counter(next(iter(v)) for v in group.values() if len(v) == 1))
```

## Key blocks at levels 22 and 19

Each block gives the common output for both levels. The first line defines
`K`. The lookup rows use `key=K`, and the lines that follow omit the repeated
`keys  key=K ` prefix. Only lines belonging to that exact key are included.


<details>
<summary>concepts:294 at both levels</summary>

```text
sat:std::__detail::__weakly_eq_cmp_with@concepts:294:15<int, char *>
concepts:296:10-296:12  operator  '==' -> (unresolved) key=K routes=none unsatisfied
rows=1 unaccounted=3 unsatisfied cert=0
skipped=3 unrecorded=0 text-only=1 through=0
skipped-reason=unknown:3
skipped-after=concepts:296:6#1
skipped-at=concepts:297:10 reason=unknown after=concepts:296:6#1
skipped-at=concepts:298:10 reason=unknown after=concepts:296:6#1
skipped-at=concepts:299:10 reason=unknown after=concepts:296:6#1
delegation=alias:std::__detail::__cref@concepts:114:13<int>
delegation=alias:std::__detail::__cref@concepts:114:13<char *>
place=written:concept@2:31
root[0]=requires (__detail::__cref<int> __t, __detail::__cref<char *> __u) { }
unaccounted-silent=concepts:297:10 operator '!='
unaccounted-silent=concepts:298:10 operator '=='
unaccounted-silent=concepts:299:10 operator '!='
```

</details>

<details>
<summary>iterator_concepts.h:382 at both levels</summary>

```text
sat:std::__detail::__iter_with_nested_types@iterator_concepts.h:382:15<unsigned long>
iterator_concepts.h:383:18-383:35  type  'iterator_category' -> (unresolved) key=K unsatisfied
rows=1 unaccounted=3 unsatisfied cert=0
skipped=3 unrecorded=0 text-only=1 through=0
skipped-reason=unknown:3
skipped-after=iterator_concepts.h:383:2#1
skipped-at=iterator_concepts.h:384:18 reason=unknown after=iterator_concepts.h:383:2#1
skipped-at=iterator_concepts.h:385:18 reason=unknown after=iterator_concepts.h:383:2#1
skipped-at=iterator_concepts.h:386:18 reason=unknown after=iterator_concepts.h:383:2#1
place=written:concept@2:31
root[0]=requires { }
unaccounted-silent=iterator_concepts.h:384:18 type 'value_type'
unaccounted-silent=iterator_concepts.h:385:18 type 'difference_type'
unaccounted-silent=iterator_concepts.h:386:18 type 'reference'
```

</details>

<details>
<summary>iterator_concepts.h:323 at both levels</summary>

```text
sat:std::__detail::__cpp17_iterator@iterator_concepts.h:323:15<unsigned long>
iterator_concepts.h:325:6-325:7  operator  '*' -> (unresolved) key=K routes=none unsatisfied
rows=1 unaccounted=4 unsatisfied cert=0
skipped=4 unrecorded=0 text-only=1 through=0
skipped-reason=unknown:3
skipped-reason=conjunct-after-unsatisfied:1
skipped-after=iterator_concepts.h:325:6#1
skipped-at=iterator_concepts.h:326:6 reason=unknown after=iterator_concepts.h:325:6#1
skipped-at=iterator_concepts.h:327:11 reason=unknown after=iterator_concepts.h:325:6#1
skipped-at=iterator_concepts.h:327:6 reason=unknown after=iterator_concepts.h:325:6#1
skipped-at=iterator_concepts.h:328:7 reason=conjunct-after-unsatisfied
place=written:concept@2:31
root[0]=requires (unsigned long __it) { }
root[1]=-
unaccounted-silent=iterator_concepts.h:326:6 operator '++'
unaccounted-silent=iterator_concepts.h:327:11 operator '++'
unaccounted-silent=iterator_concepts.h:327:6 operator '*'
```

</details>

<details>
<summary>format:1318 at both levels</summary>

```text
sat:std::__format::__formattable_float@format:1318:13<int>
format:1320:19-1320:27  expr  'to_chars' -> (unresolved) key=K routes=qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14),qual(std::__format@format:81:11->std::__format::to_chars@format:1314:14) unsatisfied
rows=1 unaccounted=1 unsatisfied cert=0
skipped=1 unrecorded=0 text-only=1 through=0
skipped-reason=unknown:1
skipped-after=format:1320:9#1
skipped-at=format:1320:38 reason=unknown after=format:1320:9#1
delegation=alias:std::remove_cv_t@type_traits:1591:11<int>
place=subst:sat:std::formatter@format:2083:12@format:2083:12<int, char>
place=subst:sat:std::formatter@format:2083:12@format:2083:12<int, wchar_t>
root[0]=is_same_v
root[1]=requires (int __t, char *__p) { }
```

</details>

<details>
<summary>compare:529 at both levels</summary>

```text
sat:std::__detail::__3way_builtin_ptr_cmp@compare:529:15<const std::error_category *, const std::error_category *>
compare:531:30-531:33  operator  '<=>' -> (builtin) key=K how=builtin routes=none
compare:535:6-535:17  expr  'operator<=>' -> (unresolved) key=K adl-ns=std::_V2@system_error:82:37,std@c++config.h:306:11,std::__cxx11@c++config.h:341:20,std::__cmp_alg@compare:1178:20,std::literals@string_view:856:20,std::string_view_literals@string_view:858:20,std::string_literals@basic_string.h:4474:20 adl-cls=std::error_category@system_error:106:9 adl-bring=std::_V2@system_error:82:37<-std::error_category@system_error:106:9;std@c++config.h:306:11<-std::error_category@system_error:106:9;std::__cxx11@c++config.h:341:20<-std::error_category@system_error:106:9;std::__cmp_alg@compare:1178:20<-std::error_category@system_error:106:9;std::literals@string_view:856:20<-std::error_category@system_error:106:9;std::string_view_literals@string_view:858:20<-std::error_category@system_error:106:9;std::string_literals@basic_string.h:4474:20<-std::error_category@system_error:106:9 routes=adl-ns(std@c++config.h:306:11->std::operator<=>@stl_iterator.h:583:5),adl-ns(std@c++config.h:306:11->std::operator<=>@stl_iterator.h:601:5),adl-ns(std@c++config.h:306:11->std::operator<=>@stl_iterator.h:1690:5),adl-ns(std@c++config.h:306:11->std::operator<=>@stl_iterator.h:1757:5),adl-ns(std@c++config.h:306:11->std::operator<=>@stl_pair.h:819:5),adl-ns(std@c++config.h:306:11->std::operator<=>@string_view:625:5),adl-ns(std@c++config.h:306:11->std::operator<=>@string_view:633:5),adl-ns(std@c++config.h:306:11->std::operator<=>@basic_string.h:3745:5),adl-ns(std@c++config.h:306:11->std::operator<=>@basic_string.h:3760:5),adl-ns(std@c++config.h:306:11->std::operator<=>@tuple:1952:5)
compare:537:30-537:41  member  'operator<=>' -> (unresolved) key=K
rows=3 unaccounted=2 cert=0
skipped=1 unrecorded=0 text-only=0 through=0
skipped-reason=unknown:1
skipped-after=compare:537:6#1
skipped-at=compare:537:54 reason=unknown after=compare:537:6#1
delegation=sat:std::convertible_to@concepts:72:13<const std::error_category *, const volatile void *>
made=spec:compare:531:30-compare:531:33 operator '<=>' -> (builtin) spec=std::__detail::__3way_builtin_ptr_cmp@compare:529:15 how=builtin routes=none
place=unplaced reason=unswept:spec-replay
root[0]=requires (const std::error_category *&&__t, const std::error_category *&&__u) { }
root[1]=convertible_to<const std::error_category *, const volatile void *>
root[2]=convertible_to<const std::error_category *, const volatile void *>
root[3]=!requires (const std::error_category *&&__t, const std::error_category *&&__u) { }
root[4]=!requires (const std::error_category *&&__t, const std::error_category *&&__u) { }
unaccounted-misses=1
miss-at=compare:529:15 reason=miss-in-key
```

</details>

<details>
<summary>iterator_concepts.h:260 at both levels</summary>

```text
sat:std::__detail::__has_member_element_type@iterator_concepts.h:260:15<std::_Bit_iterator>
iterator_concepts.h:261:29-261:41  type  'element_type' -> (unresolved) key=K unsatisfied
rows=1 unaccounted=1 unsatisfied cert=0
place=subst:sat:std::indirectly_readable_traits@iterator_concepts.h:287:12@iterator_concepts.h:287:12<std::_Bit_iterator>
place=subst:sat:std::indirectly_readable_traits@iterator_concepts.h:297:12@iterator_concepts.h:297:12<std::_Bit_iterator>
place=subst:sat:std::indirectly_readable_traits@iterator_concepts.h:305:12@iterator_concepts.h:305:12<std::_Bit_iterator>
root[0]=requires { }
unaccounted-misses=1
miss-at=iterator_concepts.h:260:15 reason=miss-in-key
```

</details>

<details>
<summary>iterator_concepts.h:109 at both levels</summary>

```text
sat:std::ranges::__cust_imove::__adl_imove@iterator_concepts.h:109:10<std::_Bit_iterator &>
iterator_concepts.h:111:33-111:42  expr  'iter_move' -> (unresolved) key=K adl-ns=std@c++config.h:306:11,std::__cxx11@c++config.h:341:20,std::__cmp_alg@compare:1178:20 adl-cls=std::_Bit_iterator@stl_algobase.h:450:10,std::_Bit_iterator_base@stl_bvector.h:178:10,std::iterator@stl_iterator_base_types.h:127:34 adl-bring=std@c++config.h:306:11<-std::_Bit_iterator@stl_algobase.h:450:10,std::_Bit_iterator_base@stl_bvector.h:178:10,std::iterator@stl_iterator_base_types.h:127:34;std::__cxx11@c++config.h:341:20<-std::_Bit_iterator@stl_algobase.h:450:10,std::_Bit_iterator_base@stl_bvector.h:178:10,std::iterator@stl_iterator_base_types.h:127:34;std::__cmp_alg@compare:1178:20<-std::_Bit_iterator@stl_algobase.h:450:10,std::_Bit_iterator_base@stl_bvector.h:178:10,std::iterator@stl_iterator_base_types.h:127:34 routes=ord(std::ranges::__cust_imove@iterator_concepts.h:102:15->std::ranges::__cust_imove::iter_move@iterator_concepts.h:104:12) unsatisfied
rows=1 unaccounted=1 unsatisfied cert=0
skipped=0 unrecorded=0 text-only=0 through=1
delegation=alias:std::remove_reference_t@type_traits:1640:11<std::_Bit_iterator &>
delegation=sat:std::__detail::__class_or_enum@concepts:117:15<std::_Bit_iterator>
place=subst:sat:std::ranges::__cust_imove::_IMove::__result@iterator_concepts.h:128:11@iterator_concepts.h:128:11<std::_Bit_iterator &>
place=subst:sat:std::ranges::__cust_imove::_IMove::__result@iterator_concepts.h:135:11@iterator_concepts.h:135:11<std::_Bit_iterator &>
root[0]=std::__detail::__class_or_enum<remove_reference_t<_Bit_iterator &>>
root[1]=requires (_Bit_iterator &__t) { }
unaccounted-misses=1
miss-at=iterator_concepts.h:109:10 reason=miss-in-key
```

</details>

<details>
<summary>iterator_concepts.h:518 at both levels</summary>

```text
sat:std::__detail::__iter_concept_impl@iterator_concepts.h:518:14@iterator_concepts.h:518:14<std::_Bit_iterator>
iterator_concepts.h:517:58-517:74  type  'iterator_concept' -> (unresolved) key=K unsatisfied
rows=1 unaccounted=1 unsatisfied cert=0
skipped=0 unrecorded=0 text-only=0 through=1
delegation=alias:std::__detail::__iter_traits@iterator_concepts.h:237:13<std::_Bit_iterator, std::_Bit_iterator>
place=unplaced reason=unswept:spec-replay
root[0]=requires { }
unaccounted-misses=1
miss-at=iterator_concepts.h:518:14 reason=miss-in-key
```

</details>

<details>
<summary>iterator_concepts.h:525 at both levels</summary>

```text
sat:std::__detail::__iter_concept_impl@iterator_concepts.h:525:14@iterator_concepts.h:525:14<std::_Bit_iterator>
iterator_concepts.h:523:60-523:76  type  'iterator_concept' -> (unresolved) key=K
iterator_concepts.h:524:49-524:66  type  'iterator_category' -> std::iterator<std::random_access_iterator_tag, bool>::iterator_category@stl_iterator_base_types.h:130:26 key=K naming=std::_Bit_iterator@stl_algobase.h:450:10
rows=2 unaccounted=1 cert=0
skipped=0 unrecorded=0 text-only=0 through=1
delegation=alias:std::__detail::__iter_traits@iterator_concepts.h:237:13<std::_Bit_iterator, std::_Bit_iterator>
made=spec:iterator_concepts.h:524:49-iterator_concepts.h:524:66 type 'iterator_category' -> std::iterator<std::random_access_iterator_tag, bool>::iterator_category@stl_iterator_base_types.h:130:26 spec=std::__detail::__iter_concept_impl@iterator_concepts.h:525:14 naming=std::_Bit_iterator@stl_algobase.h:450:10
place=unplaced reason=unswept:spec-replay
root[0]=!requires { }
root[1]=requires { }
unaccounted-misses=1
miss-at=iterator_concepts.h:525:14 reason=miss-in-key
```

</details>

<details>
<summary>iterator_concepts.h:533 at both levels</summary>

```text
sat:std::__detail::__iter_concept_impl@iterator_concepts.h:533:14@iterator_concepts.h:533:14<std::_Bit_iterator>
iterator_concepts.h:530:60-530:76  type  'iterator_concept' -> (unresolved) key=K unsatisfied
iterator_concepts.h:531:50-531:67  type  'iterator_category' -> std::iterator<std::random_access_iterator_tag, bool>::iterator_category@stl_iterator_base_types.h:130:26 key=K naming=std::_Bit_iterator@stl_algobase.h:450:10 unsatisfied
rows=2 unaccounted=2 unsatisfied cert=0
skipped=1 unrecorded=0 text-only=0 through=1
skipped-reason=conjunct-after-unsatisfied:1
skipped-at=iterator_concepts.h:532:7 reason=conjunct-after-unsatisfied
delegation=alias:std::__detail::__iter_traits@iterator_concepts.h:237:13<std::_Bit_iterator, std::_Bit_iterator>
made=spec:iterator_concepts.h:531:50-iterator_concepts.h:531:67 type 'iterator_category' -> std::iterator<std::random_access_iterator_tag, bool>::iterator_category@stl_iterator_base_types.h:130:26 spec=std::__detail::__iter_concept_impl@iterator_concepts.h:533:14 naming=std::_Bit_iterator@stl_algobase.h:450:10
place=unplaced reason=unswept:spec-replay
root[0]=!requires { }
root[1]=!requires { }
root[2]=-
unaccounted-misses=1
miss-at=iterator_concepts.h:533:14 reason=miss-in-key
```

</details>

<details>
<summary>ptr_traits.h:87 at both levels</summary>

```text
sat:std::__ptr_traits_elem@ptr_traits.h:87:12@ptr_traits.h:87:12<__gnu_cxx::__normal_iterator<char *, std::span<char, 18446744073709551615UL>>>
ptr_traits.h:86:62-86:74  type  'element_type' -> (unresolved) key=K unsatisfied
rows=1 unaccounted=1 unsatisfied cert=0
discarded-only=candidate:std::__to_address(const type-parameter-0-0 &) -> decltype(std::pointer_traits<type-parameter-0-0>::to_address(function-parameter-0-0:const type-parameter-0-0 &)) template<type-parameter-0-0>@ptr_traits.h:226:5 for=spec:expr@ptr_traits.h:263:19 in=std::to_address<__gnu_cxx::__normal_iterator<char *, std::span<char>>>@ptr_traits.h:262:5@ptr_traits.h:263:14
place=unplaced reason=unswept:spec-replay
root[0]=requires { }
unaccounted-misses=1
miss-at=ptr_traits.h:87:12 reason=miss-in-key
```

</details>

<details>
<summary>concepts:186 at both levels</summary>

```text
sat:std::ranges::__cust_swap::__adl_swap@concepts:186:10<std::_Bit_iterator &, std::_Bit_iterator &>
concepts:190:6-190:10  expr  'swap' -> (unresolved) key=K adl-ns=std@c++config.h:306:11,std::__cxx11@c++config.h:341:20,std::__cmp_alg@compare:1178:20 adl-cls=std::_Bit_iterator@stl_algobase.h:450:10,std::_Bit_iterator_base@stl_bvector.h:178:10,std::iterator@stl_iterator_base_types.h:127:34 adl-bring=std@c++config.h:306:11<-std::_Bit_iterator@stl_algobase.h:450:10,std::_Bit_iterator_base@stl_bvector.h:178:10,std::iterator@stl_iterator_base_types.h:127:34;std::__cxx11@c++config.h:341:20<-std::_Bit_iterator@stl_algobase.h:450:10,std::_Bit_iterator_base@stl_bvector.h:178:10,std::iterator@stl_iterator_base_types.h:127:34;std::__cmp_alg@compare:1178:20<-std::_Bit_iterator@stl_algobase.h:450:10,std::_Bit_iterator_base@stl_bvector.h:178:10,std::iterator@stl_iterator_base_types.h:127:34 routes=ord(std::ranges::__cust_swap@concepts:181:15->std::ranges::__cust_swap::swap@concepts:183:35),adl-ns(std@c++config.h:306:11->std::swap@move.h:189:5),adl-ns(std@c++config.h:306:11->std::swap@move.h:213:5),adl-ns(std@c++config.h:306:11->std::swap@stl_pair.h:879:5),adl-ns(std@c++config.h:306:11->std::swap@stl_pair.h:887:5),adl-ns(std@c++config.h:306:11->std::swap@stl_pair.h:896:5),adl-ns(std@c++config.h:306:11->std::swap@stl_vector.h:2111:5) unsatisfied
rows=1 unaccounted=2 unsatisfied cert=0
skipped=1 unrecorded=0 text-only=0 through=1
skipped-reason=unknown:1
skipped-at=concepts:188:9 reason=unknown
delegation=alias:std::remove_reference_t@type_traits:1640:11<std::_Bit_iterator &>
delegation=sat:std::__detail::__class_or_enum@concepts:117:15<std::_Bit_iterator>
delegation=alias:std::_Require@type_traits:2224:11<pack<std::__not_<std::__is_tuple_like<std::_Bit_iterator>>, std::is_move_constructible<std::_Bit_iterator>, std::is_move_assignable<std::_Bit_iterator>>...>
place=subst:sat:std::ranges::__cust_swap::_Swap::operator()@concepts:214:4<std::_Bit_iterator &, std::_Bit_iterator &>
place=unplaced reason=unswept:spec-replay
root[0]=__detail::__class_or_enum<remove_reference_t<_Bit_iterator &>>
root[1]=-
root[2]=requires (_Bit_iterator &__t, _Bit_iterator &__u) { }
unaccounted-misses=1
miss-at=concepts:189:7 reason=miss-in-constraint
miss-at=concepts:190:6 reason=miss-in-requirement
```

</details>
