# Notes for WP-6101: certificates for `C auto`, generic lambdas and constructors

With WP-5645 the key of an abbreviated function template, of a constructor with an invented parameter and of a generic lambda has an account, and it always counts one lookup for the clause as a whole ("not judged"). It is never certified. WP-6101 is to certify it when the clause is on a strict list.

| file | what it is |
|---|---|
| `strict_list.rs` | a draft of the list: a clause is plain if every form in it is listed; any other form counts |
| `strict_list.diff` | how the draft is called, against 2232064d5d (a commit of WP-5645). The new file is `strict_list.rs`, there as `written_refs_subst_clause.rs` |
| `search.py` | writes and runs the search programs: 89 that name something in the clause, and 10 known gaps, for five forms |
| `cast-in-initializer.cpp` | a certificate that the closed list loses without need |

**The draft passed `cargo check` and nothing else.** No test, no search and no price was run with it. It was stopped by the decision not to certify these forms in WP-5645.

## What the draft has to answer

1. `T::value` and `typename T::type`: the member's initializer or type has to be closed, and what that names as well, transitively.
2. The built-in operator is meant only when the operand types are built-in after substitution. For a class or an enumeration an operator function is looked up, also a free one.
3. `noexcept(...)` only over an operand that is itself on the list.
4. `sizeof` and `alignof` of a closed class: bit-fields, `alignas(n<int>)`, array bounds, `[[no_unique_address]]`, a virtual base.
5. Traits that read functions (`__is_convertible`, `__is_constructible`, `__is_assignable`, `__is_trivially_*`), where the converting function or the constructor is a constrained template, or its `noexcept` or `explicit` is computed.
6. A concept-id: default template arguments, type-constraints on the concept's parameters, a definition that is entered twice. When the budget of steps is reached, the clause counts.
7. A cast in an initializer. `dynamic_extent` of `<span>` is `static_cast<size_t>(-1)`, and a clause that names it counts one, as in `cast-in-initializer.cpp`. With libstdc++ 16.1 at C++20 that costs 10 keys at level 22 and 12 at level 19, and 324 extents in the census of libstdc++ 14 at C++20.

## The search

    python3 search.py <directory> main=<kiln++> new=<kiln++>
    BESIDE=1 python3 search.py <directory> main=<kiln++> new=<kiln++>

The second form writes `Any<T> &&` before each clause. `FORMS=auto,lambda,ctor` limits it to the three forms of WP-6101. A `FALSE` there is a wrong certificate; main and WP-5645 have none. `NOFLIP` without certificates is the price: `plain (stated loss)` is `sizeof(T) > 0`, and the list should certify it.

Programs of 99 that are certified wrongly, levels 22 and 19 alike, clause alone / beside `Any<T>`:

| form | main 301d44dbb | WP-5645, build of a0a52e930b |
|---|---|---|
| `auto` parameter, generic lambda, constructor | 0 / 0 | 0 / 0 |
| written head, concept | 85 / 85 | 53 / 54 |

The programs are a list of what was thought of, not a proof. A strict list has to fail closed for what is missing here.
