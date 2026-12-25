# WP-6407: the written-reference dump stops on a requirement `t->nope` (not for merging)

With `-fkiln-dump-written-refs -fkiln-written-ref-keys` kiln stops, at levels 22 and 19:

    small.cpp:5:63: error: kiln internal check failed (written-reference ranges): dangling expression attempt hand-over for key 1 left at end of home

`t` has a class template specialization as its type, a partial specialization is chosen for it, and its `operator->` returns another
type than the primary template's. With `-fkiln-written-ref-keys` alone the file compiles. clang 22, clang 19 and g++ 16.1 accept both files.

- `small.cpp`: seven lines.
- `arrow-specialization.cpp`: the program it was found with.

Seen on main e72057bf5 (both files, 22 and 19) and on 1e6936393e4d (the second file).

    kiln++ -std=c++20 -fsyntax-only -fkiln-dump-written-refs -fkiln-written-ref-keys small.cpp
