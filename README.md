# WP-5845: alias template arguments that are only instantiation-dependent, level 19

Compiler: main 074b58d6 with `-fclang-compat=19`, plain compile (no keys, no dump), x86_64, against clang++ 19. `table.py` writes and runs every program (`KILN=<kiln++> python3 table.py`); `forms/` has one small program per operand form.

Every program names `Et<OPERAND, long>` with `template <bool B, class T> using Et = typename E<B, T>::type;`. `F<U, X...>` is `U`, `V<X...>` is `void`. Class `A` has the member `x`, class `N` does not.

988 programs: 266 agree with clang 19, 288 differ silently (a program that compiles and gives another number, or an invalid program accepted), 434 differ loudly.

- Cause 1 (WP-5845; level 22 gives the value of clang 19 everywhere except `no-type-overload`, see below): 240 silent, 432 loud.
- Cause 2 (WP-5858, a function template-id in the operand; wrong at level 22 as well): 48 silent, 2 loud.

## Operand forms

- `sizeof(V<decltype(T::x)> *) != 0`: cause 1
- `sizeof(F<int, decltype(T::x)>) == 4`: cause 1
- `alignof(F<int, decltype(T::x)>) == 4`: cause 1
- `__is_same(F<int, decltype(T::x)>, int)`: cause 1
- `is_same<void, V<decltype(T::x)>>::value`: cause 1
- `same<void, V<decltype(T::x)>>`: cause 1
- `noexcept((F<int, decltype(T::x)>)0)`: cause 1
- `P<F<int, decltype(T::x)>, int>::n == 2`: cause 1
- `(F<bool, decltype(T::x)>)true`: cause 1
- `static_cast<F<bool, decltype(T::x)>>(1)`: cause 1
- `F<bool, decltype(T::x)>{true}`: cause 1
- `always<F<int, decltype(T::x)>>`: cause 1
- `noexcept(declval<F<int, decltype(T::x)>>())`: cause 2
- `sizeof(decltype(declval<F<long, decltype(T::x)>>())) == 8`: cause 2
- `cnt<F<int, decltype(T::x)>>() == 1`: cause 2
- `requires { typename V<decltype(T::x)>; }` (C++20): every place agrees with clang 19
- `requires (F<int, decltype(T::x)> i) { i + 1; }` (C++20): every place agrees with clang 19
- `sizeof(decltype(T::x)) == 4`: every place agrees with clang 19

## Places

Each cell is `kiln 19 / clang 19`. The twelve forms of cause 1 give the same cell in every place; "-" means the place needs C++20.

| place | cause 1, C++17 | cause 1, C++20 | cause 2, C++17 | cause 2, C++20 |
|---|---|---|---|---|
| default-type-arg | **silent** 0 / 8 | **silent** 0 / 8 | agree (8) | agree (8) |
| nttp-type | agree (14) | agree (14) | **silent** 11 / 14 | **silent** 11 / 14 |
| nttp-auto-type | **silent** 1101 / 1501 | **silent** 1101 / 1501 | **silent** 1515 / 1501 | **silent** 1515 / 1501 |
| fn-default-arg | reject / 84 | reject / 84 | **silent** 88 / 84 | **silent** 88 / 84 |
| partial-spec | **silent** 0 / 10 | **silent** 0 / 10 | **silent** 11 / 10 | **silent** 11 / 10 |
| return-type | reject / 81 | reject / 81 | **silent** 88 / 81 | **silent** 88 / 81 |
| base-clause | **silent** 0 / 16 | **silent** 0 / 16 | agree (16) | agree (16) |
| member-type | **silent** 1 / 16 | **silent** 1 / 16 | agree (16) | agree (16) |
| local-var | reject / 85 | reject / 85 | agree (85) | agree (85) |
| var-template-type | reject / 85 | reject / 85 | agree (85) | agree (85) |
| fn-param | reject / 14 | reject / 14 | **silent** 11 / 14 | **silent** 11 / 14 |
| fn-param-value | ICE / 83 | ICE / 83 | agree (83) | agree (83) |
| alias-in-alias | **silent** 0 / 8 | **silent** 0 / 8 | agree (8) | agree (8) |
| member-typedef | reject / 8 | reject / 8 | agree (8) | agree (8) |
| trailing-return | reject / 81 | reject / 81 | **silent** 88 / 81 | **silent** 88 / 81 |
| lambda-return | reject / 83 | reject / 83 | agree (83) | agree (83) |
| pack | reject / 8 | reject / 8 | agree (8) | agree (8) |
| friend | ICE / 83 | ICE / 83 | agree (83) | agree (83) |
| same(U,long) | ICE / 1 | ICE / 1 | agree (1) | agree (1) |
| is_same-body | ICE / 8 | ICE / 8 | agree (8) | agree (8) |
| overload-on-type | ICE / 1 | ICE / 1 | agree (1) | agree (1) |
| no-type-class | **silent** 1 / reject | **silent** 1 / reject | agree (reject) | agree (reject) |
| no-type-overload | **silent** 1 / reject | **silent** 1 / reject | agree (reject) [noexcept, fn-tmpl-id]; reject / 4 [decltype-call] | agree (reject) [noexcept, fn-tmpl-id]; reject / 4 [decltype-call] |
| poison-plain-member | **silent** 0 / 8 | **silent** 0 / 8 | agree (8) | agree (8) |
| poison-plain-sizeof | reject / 8 | reject / 8 | agree (8) | agree (8) |
| poison-other-template | **silent** 0 / 8 | **silent** 0 / 8 | agree (8) | agree (8) |
| poison-plain-overload | reject / 1 | reject / 1 | agree (1) | agree (1) |
| concept-arg | - | reject / 10 | - | **silent** 11 / 10 |
| requires-clause | - | reject / 14 | - | **silent** 11 / 14 |
| deduction-guide | reject / 8 | reject / 8 | agree (8) | agree (8) |

## Reading the numbers

- `poison-*`: the program has one unused template with the operand and a separate, plain use of `Et<true, long>` (a member, a `sizeof`, another template, an overload). These show that unrelated code gets the wrong type.
- `no-type-class`, `no-type-overload`: the selected specialization has no member `type`. `reject` is right for the first; for the second clang 19 and 22 reject the template at its definition, while g++ 14 and level 22 pick the other overload (4).
- `ICE` is an internal compiler error, `reject` a compile error.

`identity/` has four programs for a different question: two written forms of an argument with one value (see its README).
