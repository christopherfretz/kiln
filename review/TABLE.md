## Probe table (RUN; exit codes clang19 = clang22 unless noted)

| probe | shape | clang | g++ | kiln |
|---|---|---|---|---|
| a1 / a1d2 | inline var init completes `W<int>` (depth 1 / 2) whose enumerator reads `X<int>::m` | 9 | 9 | **6** |
| a2 / a3 | same, `m` inline static member / variable template | 9 | 9 | **6** |
| a4 | same inside `namespace N { inline int a; int x = W<int>::e; }` | 9 | 6 | **6** |
| a4direct | direct `&X<int>::m` inside `N` | 9 | 6 | 9 |
| a5 / h4 | first use inside a function template body (drain) | 27 / 112 | same | same |
| a6 | constexpr function template body, called in a comma expression | 13 | 11 | **14** |
| a6b / a7 | constexpr fn body / default template argument | 9 | 9 | **6** |
| b1 | `int Y::s = X<int>::m;` after `inline int a` | 27 | 27 | **45** |
| b2 / b3 | out-of-line member function / nested class | 27 / 115 | same | same |
| c1 | direct, in the 2nd inline static member of `Y` | 45 | 30 | 45 |
| g1 | field type `char a[sizeof(W<int>)]` between `p` and `q` | 45 | 30 | **27** |
| g2 / g3 | in-class member function body / default member initializer | 45 | 27 | 45 |
| g4 | nested class's inline static member | 193 | 130 | 193 |
| l1 / l2 / l3 | ns-scope lambda body / inline function body / local class member | 9 / 9 / 30 | same | **6** / 9 / 30 |
| t1 / t2 | non-dependent reference in class / function template definition | 9 / 30 | 9 / 27 | **6** / **27** |
| dg1 | `inline int a=next(), b=next()+0*X<int>::m;` | 45 | 30 | **30** |
| q3a | non-const `int X<T>::m`, `&X<int>::m` between `a` and `c` | 27 | **30** | 27 |
| q3b / q3e | first `sizeof` / `decltype`, odr-use later | 115 | 115 | 115 |
| q3f / q3g | `static_assert(sizeof(m)==4)` / `decltype` in a default template arg, odr-use later | 115 | 115 | **130** |
| u1 / u2 | same two with an ill-formed initializer | accept | accept | **error** |
| al1 / al2 / e1 / arr / r5 | alias / template argument of a declaration / explicit inst. / array bound / `auto` member | agree | agree | agree |
| av | `template<class T> const auto v = next();` named in `b`'s init | 130 | 130 | **115** |

