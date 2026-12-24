# WP-5942: a reference bound by braces to a temporary, in a template: the destructor is never defined

`G &&a{};` or `const G &a{};` in a template, `G` with an implicit, non-trivial destructor: `undefined reference to G::~G()`.
Run on main 391fc8439, levels 22 and 19 alike, x86_64, `kiln++ -std=<dialect> <file>`:

| file | form | C++14, 17, 20 | C++23, gnu++23, C++26 |
|---|---|---|---|
| t0 | variable template `G &&a{}`, a member default with an effect | does not link | right |
| t2 | variable template `const G &a{}` | does not link | right |
| t5 | `static inline G &&a{}` in a class template | does not link | right |
| t6 | block-scope `static G &&a{}` in a function template | does not link | right |
| t7 | local `G &&a{}` in a function template | does not link | right |
| tc | the class holds `G` as a member | does not link (`Q::~Q()`) | right |

Right in every dialect: `= G{}`, the same outside a template, a class that is itself a specialization.
clang 22, clang 19 and g++ 14 link and run t0, t2, t5, t6 and t7 at C++23; clang 22 also t2 at C++17 and C++20. The cause is not looked for.
