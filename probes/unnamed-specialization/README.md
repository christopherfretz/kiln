Five programs with a false `cert=1` on main (WP-6366 leaves them, WP-5834 is the package for them).

Each file is its own twin: `-DU` is the plain one, `-DS` adds `template <> struct Q<X> { int y; };`. The `static_assert` in the file proves that the answer changes. The key `alias:Z` must then either be `cert=0`, or carry a line that names `Q<X>` and differs between the twins. False = `cert=1` with the same lines in both.

    kiln++ --target=x86_64-unknown-linux-gnu -fclang-compat=22 -std=gnu++20 -DU -w -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs var.cpp
    # the same with -DS, and both with -fclang-compat=19

| file | where `__is_empty(Q<T>)` is asked |
|---|---|
| `var.cpp` | initializer of a variable template |
| `smem.cpp` | initializer of a static data member |
| `def.cpp` | default template argument |
| `base.cpp` | argument of a base class |
| `dec.cpp` | return type of a function template |
