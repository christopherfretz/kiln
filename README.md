# One satisfaction key, two answers (WP-5849)

`T::v` in the requires-clause of a member of a local class, inside a generic lambda in a
constraint. `S::v` is true and `N::v` is false. The satisfaction key of `L::f` shows only the
generic lambda's own argument `<int>`, not `T`, so two units give the same key with different answers,
both `cert=1`.

Each kind has two units with the same text up to the last line: `<kind>_S.cpp` uses `S *`,
`<kind>_N.cpp` uses `N *`.

| kind | main 391fc8439, levels 22 and 19 | WP-5796 build (3422c1b30, not final), 22 and 19 |
|---|---|---|
| `concept` | same key, satisfied / unsatisfied, both cert=1 | the same |
| `partial` (partial specialization) | same key, satisfied / unsatisfied, both cert=1 | the same |
| `default_arg` (default template argument) | same key, satisfied / unsatisfied, both cert=1 | the same |
| `function` (function's requires-clause) | no such key | same key, satisfied / unsatisfied, both cert=1 |

WP-5796 will make the `function` kind `cert=0` in its final head.

Command for one unit:

    kiln++ -std=c++20 -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs concept_S.cpp

(`-fclang-compat=19` added for level 19.) `gen.py <compiler> [flags]` writes the units, runs them and
prints the shared keys: `keys-main-22.txt`, `keys-main-19.txt`, `keys-wp5796.txt`. The whole dump of
main at level 22 is in `dump-main-22.txt`.
