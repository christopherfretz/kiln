# Namespace rename corpus (WP-4534)

Fixed corpus for the `rename_exact` differential matrix (docs/design/ns-rename-reelaboration.md, section 3.4).

Each directory holds one case:

- `orig.cpp`: the program before the rename. Its first line names the rename (`// RENAME <from> -> <to>`).
- `edited.cpp`: the same program with the rename applied by text substitution.

`verdicts.tsv` records `-std=c++2c -fsyntax-only` outcomes (`ok` or `ERR`) for both variants under clang++ 19, clang++ 22 and g++ 16. A rename whose edited variant is `ERR` while the original is `ok` must be reported as a Conflict. A pair that is `ok` on both sides must not be reported as a Conflict, unless a lookup silently changes winner (static_asserts in the cases make most such changes `ERR`). Rows where the compilers disagree have to be judged case by case against the standard text, not by majority vote.

The case prefixes r1..r4 group the cases by the design iteration that produced them.
