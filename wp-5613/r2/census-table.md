| cell | main | now | from | reason |
|---|---|---|---|---|
| alias: miss | 1161 | 1162 | completed 1 | the alias `al` completes past `~nope`; its key counts the miss |
| alias: silent, role operator, role type | 0 | 2 | completed 2 | `->` and `nope` of the destructor name that fails have no row, beside its miss |
| default: miss | 175 | 176 | completed 1 | the default argument of `def` completes past `~nope`; its key counts the miss |
| default: silent, role operator, role type | 1 | 3 | completed 2 | `->` and `nope` of the destructor name that fails have no row, beside its miss |
| nttp-type: miss | 25 | 26 | completed 1 | the type of `par`'s parameter completes past `~nope`; its key counts the miss |
| nttp-type: nttp-type, role operator, role type | 0 | 2 | completed 2 | `->` and `nope` of the destructor name that fails have no row, beside its miss |
| deduce: miss | 74 | 79 | reflect 1, deduction 2, shared 2 | failed calls whose last name has no entry (`~nope` 4, `^^T::nope` 1) |
| deduce: reach-short, role expr | 5 | 6 | reflect 1 | `any` in the fold of `pack`: the attempt ends at `^^T::nope` before the call is complete |
| partial: miss | 154 | 162 | reflect 7, requires 1 | matches that resolve `^^T::size` or fail on it (7), and one rejected on `~nope` |
| partial: silent | 48 | 53 | closure 2, offsetof 3 | `p->size` in the lambda of `out<S>::in` (2) and the offsetof designators `a`, `b`, `d` (3) have no row under the key |
| partial: role designator | 0 | 3 | offsetof 3 | those designators: only the parse records them |
| partial: role member | 1 | 3 | closure 2 | that `p->size` |
| partial: not reached after a failure | 25 | 27 | requires 2 | the tokens behind the name that fails the requirement |
| sat: miss | 227 | 229 | once 2 | two constraints that reflect a name |
| extent-drops: none, by-decl ns | 1891 | 1935 | closure 4, offsetof 3, reflect 14, requires 4, deduction 3, once 6, completed 7, shared 3 | events of declarations at namespace scope (the `static_assert`s), where no key or pattern holds them |
| unrecorded-selection | 513 | 531 | closure 7, offsetof 2, reflect 7, requires 1, completed 1 | keys whose places are only names that select no function (`P<S>::v`); the sum of the new lines in `keys-sweep-per-test.txt` |
| spec-misses, frame discarded-no-key | 12 | 29 | closure 8, reflect 2, shared 7 | a failed call whose lambda reads a member that is not there, in an attempt without a key of its own (WP-5696) |
| spec-misses, frame instantiation | 3 | 10 | once 7 | a specialization that resolves `^^T::size` |
