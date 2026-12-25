// Shared by nothrow-trait-in-template*.cpp and nothrow-trait-first-use*.cpp:
// ROWS(P) names each trait over `Z`, whose member's operations do not throw,
// and `T`, whose member's may; each P is one place in a template, with
// classes of its own, so no place finds an exception specification that
// another one computed.
#pragma once

#define CLASSES                                                                \
  struct X {                                                                   \
    X() noexcept;                                                              \
    X(const X &) noexcept;                                                     \
    X &operator=(const X &) noexcept;                                          \
    ~X();                                                                      \
  };                                                                           \
  struct Y {                                                                   \
    Y();                                                                       \
    Y(const Y &);                                                              \
    Y &operator=(const Y &);                                                   \
    ~Y() noexcept(false);                                                      \
  };                                                                           \
  int may_throw();                                                             \
  struct Z { X x; };                                                           \
  struct T { Y y; };                                                           \
  struct ZB : X {};                                                            \
  struct TB : Y {};                                                            \
  struct ZD { X x; ZD() = default; ZD(const ZD &) = default; };                \
  struct TD { Y y; TD() = default; TD(const TD &) = default; };                \
  struct ZI { int i = 3; };                                                    \
  struct TI { int i = may_throw(); };                                          \
  template <class U> struct S { S() noexcept(sizeof(U) == sizeof(int)); };     \
  struct ZS { S<int> s; };                                                     \
  struct TS { S<char> s; };

#define ROWS(P)                                                                \
  P(ctor, true, __is_nothrow_constructible(Z))                                 \
  P(ctor_t, false, __is_nothrow_constructible(T))                              \
  P(copy, true, __is_nothrow_constructible(Z, const Z &))                      \
  P(copy_t, false, __is_nothrow_constructible(T, const T &))                   \
  P(assign, true, __is_nothrow_assignable(Z &, const Z &))                     \
  P(assign_t, false, __is_nothrow_assignable(T &, const T &))                  \
  P(base, true, __is_nothrow_constructible(ZB))                                \
  P(base_t, false, __is_nothrow_constructible(TB))                             \
  P(defaulted, true, __is_nothrow_constructible(ZD, const ZD &))               \
  P(defaulted_t, false, __is_nothrow_constructible(TD, const TD &))            \
  P(init, true, __is_nothrow_constructible(ZI))                                \
  P(init_t, false, __is_nothrow_constructible(TI))                             \
  P(spec, true, __is_nothrow_constructible(ZS))                                \
  P(spec_t, false, __is_nothrow_constructible(TS))                             \
  P(array, true, __is_nothrow_constructible(Z[2]))                             \
  P(array_t, false, __is_nothrow_constructible(T[2]))

#define VARIABLE(N, WANT, ...)                                                 \
  namespace variable_##N {                                                     \
  CLASSES                                                                      \
  template <class Q> constexpr bool v = __VA_ARGS__;                           \
  }
#define MEMBER(N, WANT, ...)                                                   \
  namespace member_##N {                                                       \
  CLASSES                                                                      \
  template <class Q> struct M {                                                \
    static constexpr bool v = __VA_ARGS__;                                     \
    enum { e = __VA_ARGS__ };                                                  \
  };                                                                           \
  }
#define FUNCTION(N, WANT, ...)                                                 \
  namespace function_##N {                                                     \
  CLASSES                                                                      \
  template <class Q> constexpr int f() {                                       \
    if constexpr (__VA_ARGS__)                                                 \
      return 1;                                                                \
    else                                                                       \
      return 0;                                                                \
  }                                                                            \
  }
#define SPECIFIER(N, WANT, ...)                                                \
  namespace specifier_##N {                                                    \
  CLASSES                                                                      \
  template <class Q> void f() noexcept(__VA_ARGS__);                           \
  }

ROWS(VARIABLE)
ROWS(MEMBER)
ROWS(FUNCTION)
ROWS(SPECIFIER)
