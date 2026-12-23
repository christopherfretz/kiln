# WP-4505: constants in files written by another build

WP-4505 makes the attributes of a member function's out-of-class definition reach the instantiation. Two of them can change a constant: with `unavailable` or `diagnose_if(..., "error")` on the definition, a `requires` expression over the member is false (clang 22 and 19), where main says true. The alignment does not change a constant: `by_alignment` is a control.

- `m.cppm`: through concepts. Its module file carries constant results; no declaration image is possible (`a checked concept-id`).
- `s.cppm`: through SFINAE in a partial specialization. With `-fkiln-bmi-image` it gets a declaration image, and the importer uses it.
- `use.cpp`: the three constants as array bounds. The error message names their values: `implicit instantiation of undefined template 'show<...>'`.

| program | old value (main 391fc8439) | new value (WP-4505; clang 22 and 19) |
|---|---|---|
| `m.cppm` | `show<1, 1, 3032>` | `show<2, 2, 3032>` |
| `s.cppm` | `show<1, 1, 3>` | `show<2, 2, 3>` |

## Run

`OLD` and `NEW` are the two kiln++ binaries, as absolute paths. Both are started under the SAME path, so that only the build differs. Run in an empty directory that holds the three files; a second argument `19` selects level 19 (with `KILN_LLVM_DIR` set to an LLVM 19).

```sh
#!/bin/sh
# usage: OLD=... NEW=... sh check.sh [22|19]
L=${1:-22}; mkdir -p b
as() { cp -f "$1" b/n && mv -f b/n b/kiln++; shift; ./b/kiln++ -std=c++20 -fclang-compat=$L "$@"; }
show() { grep -oE "show<[0-9, ]+>|snapshot not used: [^;]*|imported 'm' from its declaration image|replayed 'm'.*" | sort -u | tr '\n' ';'; echo; }
{ echo 'import m;'; cat use.cpp; } > imp.cpp
for p in m s; do
  sed 's/^export module m;//; s/^export //' $p.cppm > h.h
  for dir in "OLD OLD" "OLD NEW" "NEW OLD" "NEW NEW"; do
    set -- $dir; eval "W=\$$1 R=\$$2"
    rm -f p.pch m.pcm i.pcm
    as "$W" -x c++-header h.h -o p.pch; as "$W" --precompile $p.cppm -o m.pcm; as "$W" -fkiln-bmi-image --precompile $p.cppm -o i.pcm
    printf '%s writes %s reads %s pch:    ' $p "$1" "$2"; as "$R" -v -fsyntax-only -include-pch p.pch use.cpp 2>&1 | show
    printf '%s writes %s reads %s module: ' $p "$1" "$2"; as "$R" -v -fsyntax-only -fmodule-file=m=m.pcm imp.cpp 2>&1 | show
    printf '%s writes %s reads %s image:  ' $p "$1" "$2"; as "$R" -v -fsyntax-only -fkiln-bmi-image -fmodule-file=m=i.pcm imp.cpp 2>&1 | show
  done
done
```

## Result on 2026-12-23

x86_64, `OLD` = main 391fc8439, `NEW` = WP-4505 at bcdb74a3c; levels 22 and 19 give the same rows. "old" and "new" are the values of the first table.

| file | OLD writes, OLD reads | OLD writes, NEW reads | NEW writes, OLD reads | NEW writes, NEW reads |
|---|---|---|---|---|
| PCH, both programs | old | new (not used: `its section has format version 353, expected 371`) | old (not used: `format version 371, expected 353`) | new |
| module file, both programs | old | **old** | **new** | new |
| `-fkiln-bmi-image`, `m.cppm` (no image) | old | **old** | **new** | new |
| `-fkiln-bmi-image`, `s.cppm` (image imported) | old | **old** | **new** | new |

Wanted: the reader's own value in every column (the bold cells are the wrong ones). The old value comes from two places: with the version word of the constants section lowered by one in `OLD`'s file, the module file gives the new value and the imported image still the old one; with the version word of the image lowered too, both give the new value.
