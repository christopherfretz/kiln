# WP-5912, first word: who instantiates for a losing template candidate

Interim, the grid is not complete. Kiln main 391fc8439 (`-fclang-compat=22` / `19`), clang 22 / 19, g++ 13, 14, 16.1; `-std=c++20`, x86_64, one program per run.

- `plain-interim.txt`: plain calls. The unqualified row is complete (41 winner columns, 5 loser forms). `I` = the losing template's default argument was
  instantiated, `n` = not. No cell where g++ instantiates and level 22 does not. The rows "winner and loser found by different lookups" and "calls inside
  templates" are not finished.
- `operator-member-against-free.cpp`: the winner is a member `operator+`, the loser a free template. Exit 110 = instantiated, 67 = not, at -O0 and -O2:
  kiln 22 and clang 22: 67; kiln 19, clang 19, g++ 13, 14, 16.1: 110.
- `label-after-definition.cpp`: a separate matter, no overload set: an `asm` label on a block-scope `extern` after the definition: kiln 50, clang 7, g++ 50.
