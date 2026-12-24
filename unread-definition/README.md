# A certificate that names no definition it read (not for merging)

`template <class T> concept K = requires(T *p) { ++p; typename uf<T>; };` over a class
template specialization whose definition comes from a partial specialization of `uf`.
The answer of `K<C>` depends on whether `uf<int *>` is complete, and thus on the definition
of `uf<A *>`. With the written-reference keys the key `sat:K<uf<int *>>` has no row and no
counted miss, yet reads `cert=1`.

- The edit: `-DFLIP` turns the definition of `uf<A *>` into a declaration. `X` is then
  `char[2]` instead of `char[1]`; clang 22 and 19 and g++ 13, 14 and 16 all agree.
- Forms: `++p` (`inc.cpp`), `p[0]` (`subscript.cpp`), `sizeof(*p)` (`sizeof_deref.cpp`),
  `sizeof(T)` (`sizeof_type.cpp`), each beside `typename uf<T>`.
- Control: `control_inc.cpp` has `++p` alone. Its answer flips in the same way, and the dump
  shows no satisfaction key for it.
- `answers.txt`: every compiler's answer (1 or 2) and the key line, main at e72057bf5,
  at level 22 and at level 19, without and with the edit.

Run (the size expected is 1 without the edit, 2 with `-DFLIP`):

    kiln++ -std=c++20 -w -fsyntax-only -DEXPECT=1 -fkiln-written-ref-keys -fkiln-dump-written-refs inc.cpp
    kiln++ -std=c++20 -w -fsyntax-only -DFLIP -DEXPECT=2 -fkiln-written-ref-keys -fkiln-dump-written-refs inc.cpp
