# WP-5890, side finding, part 2

main 391fc8439, x86_64. kiln gives the same answer at levels 22 and 19, and clang 22 and 19 agree in every row.
`g*.cpp` are the reduced programs, `table-groups.txt` holds the answers (`run.py`); `grid2.txt` (`grid2.py`) has the forms
that `grid.txt` does not cover.

**Order at start-up**
- `run-before.cpp`: `constructor` on a block-scope declaration between two others. kiln runs the function before `main`;
  clang and g++ do not register it.
- `prio-order.cpp`: `constructor(200)` and `constructor(150)` on explicit instantiations. kiln runs 200 first; clang 22, 19
  and g++ 13, 14, 16.1 run 150 first. The priority kiln writes is not the written one and changes with the code around it.

**Forms not in `grid.txt`** (144 programs, 58 differ from clang): a block in a member function, a lambda or a nested block with
a declaration before it differs for all four attributes, with or without a use; a definition before the block differs only
for `visibility` on a variable and for the `asm` label.

**Equal to g++, different from clang:** hidden visibility on a redeclaration after the definition of a variable; the `asm`
label after the definition; the `asm` label of a friend that is the first declaration; `gnu_inline` on a template with an
explicit instantiation (clang emits a weak definition, kiln and g++ none).

**`used` / `retain` on a variable declaration that is no definition:** clang ignores both, kiln applies them.
