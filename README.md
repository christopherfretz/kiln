# Files written by another build: does the reader take the old value?

Each module exports a constant `v` whose value one package changes; `use.cpp` uses it as an array bound.

| program | value before the package | value with the package |
|---|---|---|
| `wp-5792.cppm` | 1 | 2 |
| `wp-5595.cppm` | 2 | 1 |
| `wp-5800.cppm` | 8 | 5 |

Run at `-fclang-compat=22` and `19`, `-std=c++20`, both builds started under the SAME path (copy the binary over one name), for each of the three kinds of file:

- PCH: the text without `export module m;` and without `export `, `-x c++-header h.h -o p.pch`, then `-v -include-pch p.pch use.cpp`
- module file: `--precompile m.cppm -o m.pcm`, then `-v -fmodule-file=m=m.pcm` on `import m;` followed by `use.cpp`
- declaration image: the same with `-fkiln-bmi-image` on both calls

Read `@arr`, `@g` and `@g2` from `-S -emit-llvm -o -`.

Result on 2026-12-23, x86_64, writer = main 391fc8439, reader = a build of the package, both levels the same:

| program | PCH | module file | image |
|---|---|---|---|
| `wp-5792.cppm` (reader without a number) | old value | old value | old value |
| `wp-5595.cppm` (reader with PCH 369, IMAGE 304) | refused, new value | old value | image not used, old value |
| `wp-5800.cppm` (reader without a number) | old value | old value | old value |

Wanted: never the old value.
