# Wrong `cert=1`: a member initializer of a class template's constexpr constructor

    kiln++ -std=c++20 -fclang-compat=<22|19> -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs <file>

Read the `alias:R<int>` row. The value of `R<int>::n` is 2, and 1 with `-DFLIP`; clang++ 22 and 19, g++ 14 and kiln agree on it.
Results are those of main 074b58d6, the same at 22 and 19 unless noted.

- `ctor-init-min.cpp`: `cert=0`, right. `ctor-init-min-early.cpp`: the same with one earlier use of the exception specification, `cert=1`, wrong.
- `ctor-init-g.cpp -DBODY=<n> -DA=int`: 1 variable template, 2 static member, 3 plain function, 4 function template, 5 written
  directly, 8 as 1 with an `int` member, 9 braces, 12 constructor template, 16 out of line: all `cert=1`, wrong.
  6 concept, 7 in the body, 11 base initializer: `cert=0`, right.
- `ctor-init-g-noh.cpp`: the same file without the function `h`, which is itself an earlier use. BODY=5 is then right; 1, 2, 4,
  8, 9, 12 and 16 stay wrong (checked at 22).
- `ctor-init-inst.cpp`: `ctor-init-g.cpp` plus `-DINST`, which adds `constexpr int inst = Z<int>().i;` before `R`, so that the
  constructor is instantiated before the key asks. All nine wrong forms then read `unaccounted=1 cert=0`, at 22 and 19.
