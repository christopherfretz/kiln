# WP-5769: a file written by another build keeps the old value

| program | main 391fc8439 | with WP-5769 (0d7fc4795) | clang 22 |
|---|---|---|---|
| `friend-function` | `c` is 7, no error | `c` is 2, and "friend declaration specifying a default argument must be the only declaration" | 2, no error |
| `friend-template` | `c` is 2, no error | `c` is 2, and "default arguments cannot be added to a function template that has already been declared" | 2, the same error |

Each program exists as a header (`.h`) and as a module interface (`.cppm`). `use.cpp` and
`use-import.cpp` use the stored constant `c` as an array bound (`stored`) and compute the same
constant for another specialization (`fresh`). Both specializations of `K` are completed in the
written file.

## Commands

In an empty directory with these files; `OLD` and `NEW` are the two compilers, `P` is
`friend-function` or `friend-template`, `L` is 22 or 19. Both builds run under the same path.

```sh
mkdir -p b
cp "$OLD" b/kiln++
F="-std=c++20 -fclang-compat=$L"
./b/kiln++ $F -x c++-header $P.h -o p.pch
./b/kiln++ $F --precompile $P.cppm -o m.pcm
./b/kiln++ $F -fkiln-bmi-image --precompile $P.cppm -o i.pcm
cp "$NEW" b/kiln++.new && mv -f b/kiln++.new b/kiln++
./b/kiln++ $F -S -emit-llvm -o pch.ll -include-pch p.pch use.cpp
./b/kiln++ $F -S -emit-llvm -o module.ll -fmodule-file=m=m.pcm use-import.cpp
./b/kiln++ $F -S -emit-llvm -o image.ll -fkiln-bmi-image -fmodule-file=m=i.pcm use-import.cpp
```

Read the bounds of `@stored` and `@fresh` in the `.ll` files.

## Result

2026-12-23, x86_64, writer main 391fc8439, reader 0d7fc4795, levels 22 and 19 alike:

| program | PCH | module file | declaration image |
|---|---|---|---|
| `friend-function` | 7 and 7, no error | the new error | 7 and 7, no error |
| `friend-template` | 2 and 2, no error | the new error | the new error |

With main as the reader as well: 7 and 7 (function), 2 and 2 (template) from all three kinds, no error.

Wanted once files of another build are refused (WP-5749): never 7, and no
silent cell: the file is refused, or the new error is given.
The three writing commands fail with the new error when `OLD` is a build that has WP-5769.
