// [temp.inst]/3, [expr.prim.req]: a requires-expression in an enumerator's
// value that names the enumeration being instantiated is satisfied. No
// error is reported when it is not: before WP-5944 this file failed only
// its static_asserts, as each enumerator but `X` was 2.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
template <class T> struct A {
  enum M : int {
    X = 1,
    Size = requires { sizeof(M); } ? 7 : 2,
    Conv = requires { M(T(1)); } ? 7 : 2,
    Param = requires(M m) { m = M(T(1)); } ? 7 : 2,
    Type = requires { typename A<T>::M; } ? 7 : 2,
    Enumerator = requires { M::X; } ? 7 : 2,
    No = requires { M(0); typename T::type; } ? 7 : 2
  };
};
static_assert(A<int>::Size == 7 && A<int>::Conv == 7 && A<int>::Param == 7);
static_assert(A<int>::Type == 7 && A<int>::Enumerator == 7 && A<int>::No == 2);
template <class T> constexpr int f() {
  struct L {
    enum class M { X = 1, Size = requires { sizeof(M); } ? 7 : 2 };
  };
  return int(L::M::Size);
}
static_assert(f<int>() == 7);
