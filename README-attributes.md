# WP-5890, side finding: attributes of a declaration that reach, or do not reach, the definition

main 391fc8439, x86_64, `-std=c++20`, read from the object file. `grid.txt`: does the attribute of a block-scope or friend
declaration reach the later namespace-scope definition? 120 programs, one per compiler run (`grid.py`).
`prior`: a plain namespace-scope declaration stands before it. `no-use`: the block does not use the name.
52 programs differ from clang, the same 52 at levels 22 and 19.

| direction | programs | g++ 13 / 14 / 16.1 |
|---|---|---|
| kiln lets it through, clang does not | 39 | no in all three |
| | 6 | yes in all three (4 friends with a prior declaration; the `asm` label of a block without a use, with a prior declaration, function and variable) |
| | 1 | no / yes / yes (`section`, friend in an instantiated template, prior declaration) |
| | 4 | the program is rejected (`section` on a block-scope variable) |
| clang lets it through, kiln does not | 2 | no in all three (`asm` label of a friend that is the first declaration) |

- **In a template that is never instantiated** kiln still applies `section`, `weak`, hidden visibility and the `asm` label
  when a plain declaration stands before the template: `asm.fn.block-unused-tmpl.prior.cpp` defines `L` instead of `_Z1fv`.
- **In an instantiated template, without a prior declaration,** the block's `section`, `weak` and `asm` label of a function
  and the `asm` label of a variable reach the definition in kiln only.
- **Where all agree that it reaches:** a plain block or friend without a prior declaration, for `weak` and hidden visibility
  (and the `asm` label of a block).
- **clang depends on a use:** `section` in a plain block with a prior declaration reaches the definition if the block uses
  the name (`section.fn.block.prior.cpp`), not otherwise (`section.fn.block-no-use.prior.cpp`). g++ never lets it through there.

`other-*.cpp`, kiln against clang 22 and 19 and g++:
- `section` on a variable template and on the out-of-class definition of a class template's member function or static data
  member is lost in kiln. clang, g++ 14 and g++ 16.1 keep it; g++ 13 loses it.
- `constructor(200)` on an explicit instantiation gets priority 4 in kiln, 200 in clang and g++ 13, 14 and 16.1. On the
  template itself kiln and clang give 200, g++ the default priority.
