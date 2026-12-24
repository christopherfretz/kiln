# Keys that lose `cert=1` with WP-5645

All headers of libstdc++ 13 in one unit, C++23, x86_64: main 301d44dbb against 5beb1b0dc6 (compiler code of a0a52e930b).

| file | certified on main | certified now | lost | newly certified |
|---|---|---|---|---|
| `level22.txt` | 7036 | 6608 | 428 | 0 |
| `level19.txt` | 7998 | 7519 | 479 | 0 |

One line per lost key, sorted: the key, a tab, the reason. `counts N itself`: the key has N lookups without a row now (179 at level 22, 193 at level 19). `reaches K`: the key has none itself, and K is the nearest key with one that it asks for (249 and 286). If several are equally near, the first by name is given.

Command, for each level and compiler:

    kiln++ --target=x86_64-unknown-linux-gnu --gcc-install-dir=<GCC 13> -std=c++23 -fclang-compat=<22 or 19> -w -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs all.cpp

`all.cpp` includes every standard header. `<file>:<line>:<column>` in a key is a place in a library header.
