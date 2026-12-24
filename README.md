# WP-5912: who instantiates for a losing template candidate

**Where it stopped:** parked on 2026-12-23 in the operator rows, with 923 of the planned 2,321 cells complete; no report on the other call forms exists.

A non-template function wins overload resolution over a function template whose signature names `Set<T>`. The question per cell: is `Set<T>` instantiated all the same? [temp.inst]/9 leaves it unspecified.

Setting: x86_64, `-std=c++20`; kiln (main 391fc8439) at `-fclang-compat=22` and `19`, clang 22.1.8, clang 19.1.7, g++ 13.3.0, 14.2.0, 16.1.0. One program per compiler run. Two witnesses per cell: a friend function defined in `Set<T>` that changes the exit value (`-O0` and `-O2`), and a `static_assert(false)` in `Set<T>`. A control without the winner shows that the template can instantiate.

## Results, for the cells that ran

- **Plain call** (found by ADL: 41 winner columns, complete; qualified: complete; loser found by ADL only: partly): g++ 13 never instantiates where level 22 does not. A deleted or an ambiguous exact match goes the other way: level 22 instantiates, g++ 13 does not.
- **Operators:** 266 cells where g++ 13 instantiates and level 22 does not: `risk-cells.txt`, one program each. In all of them g++ 14 and 16 answer as g++ 13, clang 22 as kiln 22. The winner is an exact match, and winner and loser differ in one of these: member or non-member; declared for the operator written, or for the one it is rewritten to (`!=` and `==`, `<` and `<=>`, reversed `==`); built-in or declared. With winner and loser both free, or both members, of the same operator, there is no such cell.
- **"kiln 19 instantiates wherever g++ 13 does":** true for all 529 completed cells in which g++ 13 instantiates (plain calls and the operator forms listed in `table-by-pattern.txt`). Nothing is known for the forms that did not run.
- g++ 13, 14 and 16 answer alike in every completed cell.
- kiln differs from the clang of its level in one completed cell: `switch` on a class with a conversion function and a conversion function template (level 22: kiln instantiates, clang 22 does not). The g++ programs of that cell are ill-formed, so it has no g++ answer.
- Witnesses never disagree. Controls fail in seven cells: the six `loser_unviable_2nd` cells (the control call is ill-formed) and the `switch` cell.

Why g++ differs (a guess, not established): it looks for a perfect non-template match in each group of candidates on its own, clang in the whole set.

## Did not run

The columns are not all there for a plain call whose loser is found by ADL only (20 of 53 cells) and for `op.==.lose_reversed.nn` (15 of 22). Of `op.!` one cell ran, a member winner with a free loser; of the built-in winner two (`==` on an enumeration, `<` on a scoped enumeration). One trial cell each ran of `member.object`, `ctor.paren`, `ctor.copy_init`, `ctx.switch`, `special.copy` and `ctad.paren`.

Not started: plain calls whose winner is found by ADL only, inside templates, or without arguments; `->`; reversed `==` with a member winner; and the other rows for member and static calls, constructors, conversions, CTAD, range-`for`, addresses of overload sets and special members. No C++17 or C++23 run of the grid.

## The three pairs

`pairs-table.txt`: exit values at C++17, 20 and 23. In `b2`, kiln answers 50 at both levels for another reason: it applies an asm label written after the variable's definition, although it warns that the label is ignored (`asm-label-after-definition.cpp`: kiln 50, clang 7, g++ 50). So `b2` says nothing about kiln's losing candidates.

## Files

- `risk-cells.txt` and the `op-*.cpp` programs: the operator cells. Example: `g++-13 -std=c++20 op-plus-mn--val--targ.cpp && ./a.out; echo $?`
- `table-by-pattern.txt`: all completed cells grouped by the seven answers. Placement `nn`, `mn`, `nm`, `mm` = winner, then loser: `m`ember or `n`on-member.
- `results-cxx20.jsonl`: raw results; `f0` / `f2` exit values at `-O0` / `-O2`, `h` hard error, `cf` / `ch` controls.
- `gen.py` (cells), `run.py` (runner, resumes), `table.py`, `sum.py`: `python3 run.py results-cxx20.jsonl`, then `python3 sum.py results-cxx20.jsonl`.
