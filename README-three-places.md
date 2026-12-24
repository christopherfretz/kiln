# A satisfaction key that two different checks share (WP-5849)

A member of a local class in a generic lambda in a constraint. Its satisfaction key is named with the generic lambda's
arguments (`<int>`) and without `T`. The two files of a pair differ only in the type in the last line: `S` (`S::v` is true) and
`N` (`N::v` is false). Both files give the same key name with different outcomes, and both keys say `cert=1`.

The function template's constraint is the case WP-5796 adds; there both keys are `cert=0`. The three places here have the
key on main already, and WP-5796 does not change them.

Command, for each file:

    kiln++ -std=c++20 -fclang-compat=22 -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs FILE

The first line of the key of `L::f`, from the dump. Main at 391fc8439; the output is the same with `-fclang-compat=19` and
with WP-5796.

The `static_assert` in each file states the outcome. g++ 14 accepts all six files. Clang 22 and clang 19 accept four: they do
not choose the constrained declaration in `class-template-s.cpp` and `alias-template-s.cpp`, where the constraint is true. That
is a known difference from clang and has nothing to do with the key.

## The constraint of a class template

`class-template-s.cpp`:

    keys  key=sat:P::(lambda #2)::operator()<int>(type-parameter-0-0) const -> auto template<type-parameter-0-0>::L::f(int) requires((type-parameter-0-0::v))@6:27<int> rows=1 unaccounted=0 cert=1

`class-template-n.cpp`:

    keys  key=sat:P::(lambda #2)::operator()<int>(type-parameter-0-0) const -> auto template<type-parameter-0-0>::L::f(int) requires((type-parameter-0-0::v))@6:27<int> rows=1 unaccounted=0 unsatisfied cert=1

## The constraint of an alias template

`alias-template-s.cpp`:

    keys  key=sat:P::(lambda #2)::operator()<int>(type-parameter-0-0) const -> auto template<type-parameter-0-0>::L::f(int) requires((type-parameter-0-0::v))@6:27<int> rows=1 unaccounted=0 cert=1

`alias-template-n.cpp`:

    keys  key=sat:P::(lambda #2)::operator()<int>(type-parameter-0-0) const -> auto template<type-parameter-0-0>::L::f(int) requires((type-parameter-0-0::v))@6:27<int> rows=1 unaccounted=0 unsatisfied cert=1

## The constraint of a friend that is not a template

`friend-s.cpp`:

    keys  key=sat:M::(lambda #2)::operator()<int>(type-parameter-0-0) const -> auto template<type-parameter-0-0>::L::f(int) requires((type-parameter-0-0::v))@7:27<int> rows=1 unaccounted=0 cert=1

`friend-n.cpp`:

    keys  key=sat:M::(lambda #2)::operator()<int>(type-parameter-0-0) const -> auto template<type-parameter-0-0>::L::f(int) requires((type-parameter-0-0::v))@7:27<int> rows=1 unaccounted=0 unsatisfied cert=1
