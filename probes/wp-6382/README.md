# Programs for WP-5845 and WP-6382 (not for merging)

An alias argument that is only instantiation-dependent is its value at `-fclang-compat=19`; here it holds a type trait or a `sizeof` over an unexpanded pack.

| script | programs |
|---|---|
| `places.py <out>` | 1,620: 60 places of a pack pattern x 19 operands (`<out>/p1`, 1,140) and x 8 operands (`<out>/p2`, 480) |
| `lambdas.py <out>` | 604: a lambda in or around the pattern, 188 (`<out>/l1`), and with local classes, nested and generic lambdas, 416 (`<out>/l2`) |
| `forms47.py <out>` | the 47 operands of `forms47.md` |

`run.py <folder> <result.json> <compiler> [flags]` compiles and runs a folder, one program per compiler run. `compare.py <clang.json> <old.json> <new.json>` lists every program where `new` is worse than `old`. File names are `<place>.<operand>.cpp`. No stored results: take clang 19, clang 22 and both kilns again. `run.py` and `compare.py` are rewritten for this branch and have been tried with a stand-in compiler only; the generators give the programs the results below were taken with, byte for byte for the 1,620.

A kiln started by hand needs `-fclang-compat=19`; `KILN_ORACLE=19` is read by `xtask test` only.

## Results so far (level 19 unless noted)

- WP-5845 alone merged with main e3ce438bec82, against main 28305c7cb3fd: the 1,620 places and the 188 lambdas. At 22 none of the 1,808 differs. At 19 45 places are better and 2 worse: `partial-char.ftct` (main 11 = clang 19, refused with WP-5845; right again with WP-6382 on top) and `targs-alias.sz` (kept, see below).
- WP-6382 9e55775d65 merged with the same main, 1,620 places: 19 worse, 15 of them `lambda-inside.*`; with `part1-untested.patch` 8 worse: `lambda-inside` `.arr .cf .cho .mscf` and `targs-alias` `.sz .cfsz .fbsz .ftct`. At 22 none differs.
- The same merge with part 1 and db78ad6dcc's change: the 188: 9 worse; the 416: 0 worse; at 22 none of the 604 differs. The 1,620 places have not been run with both.
- `targs-alias`: `La<Arg...>` through `template <class... X> using La = L<X...>`: clang 19 keeps one element only. kiln keeps all at every level, as [temp.alias]/2, clang 22 and GCC do; there is a deviations row.

The 9 lambda programs that main compiles and the merge refuses: `out-ifcbv`, `out-arr`, `out-case` (each `.tr` and `.cf`): `bv<(ARG)>`, a variable template, as `if constexpr` condition, array bound, `case` value; `out-boxv.cf`, `out-bocall.cf`, `out-onlyarg.cf`: "pack expansion does not contain any unexpanded parameter packs". The cause is not confirmed for the first six and not traced for the last three.

The sets hold no explicit specialization of a function template, no variable template specialization used as an object, and no packs of different lengths. An empty "worse" list says nothing about those.

## Patches, for a merge of `wip/wp-6382-r2` (db78ad6dcc) with main

Both pass `git apply --check` on the merge with main 3ab464877062. Neither has been built there.

- `part1-untested.patch`: `Sema::act_on_template_arg_full_expr`: below 22 a converted template argument is no full-expression that marks the enclosing lambda. It gave the "19 worse" to "8 worse" step above. It has no pinned test yet; `lambda-inside.tr` and `in-*` show it.
- `landing.patch`: tests, golden, spec and deviations that change with WP-5832 and WP-5763 on main. Taken on 9e55775d65 merged with e3ce438bec82. Take the golden again after any change of the rule.
