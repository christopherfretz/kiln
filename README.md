# WP-5896: an importer's earlier definition changes a constant of an ordinary module file

`v` is declared by `v.h`, which the module includes in its global module fragment, and which the importer includes too.
The importer then defines `v`: `before.cpp` before `import m;`, `after.cpp` after it. In the module `v` has no definition,
so 3 is right for the class, the array and the scalar. No module option is used, and the module file is written by a
separate invocation.

| x86_64, levels 22 and 19 alike | `v` after the import | `v` before the import |
|---|---|---|
| main 391fc8439 | 1 1 3 | **1 1 1** |
| WP-5804 a2df144da (on WP-5584) | 3 3 3 | **1 1 1** |
| clang 22 and 19 | 1 1 3 | 1 1 3 |
| g++ 16.1 (`-fmodules`) | 3 3 3 | 3 3 3 |

(class, array, scalar.) `./run.sh COMPILER [22|19]` prints one compiler's two rows, for kiln and clang.

The same program with `extern "C++" extern const int v;` in the module's purview instead of the header gives the same
values: `probes/wp-5857-step1`, `before.cpp`.
