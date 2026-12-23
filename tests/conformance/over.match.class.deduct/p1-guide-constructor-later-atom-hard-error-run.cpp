// [temp.constr.op]/2: `U::v` is not satisfied for `Z`, so the second atomic
// constraint, whose substitution is an error of its own for the enclosing
// `int`, is not checked. The same for a concept-id: the clause is normalized
// as written, where `typename Hard<O>::type` is dependent and valid
// ([temp.constr.normal]). [expr.prim.req.general]/5: in one
// requires-expression the first requirement that fails ends it. The guide
// of the second constructor is chosen. GCC 14 and 16.1 report the error.
//@ std: c++20
//@ expect: run
//@ exit: 22
//@ skip(clang): clang 19 drops the requires-clause and reports ambiguity, clang 22 accepts
struct Y { using type = int; static constexpr bool v = true; };
struct Z { static constexpr bool v = false; };
template <class T> struct Hard {
  static_assert(sizeof(T) == 0);
  using type = int;
};
template <class X> concept CV = true;
template <class O> struct M {
  template <class T> struct And {
    int i;
    template <class U> constexpr And(T, U) requires(U::v && sizeof(Hard<O>) > 0) : i(1) {}
    template <class U> constexpr And(T, U, ...) : i(2) {}
  };
  template <class T> struct Cid {
    int i;
    template <class U> constexpr Cid(T, U) requires(U::v && CV<typename Hard<O>::type>) : i(1) {}
    template <class U> constexpr Cid(T, U, ...) : i(2) {}
  };
  template <class T> struct Req {
    int i;
    template <class U>
    constexpr Req(T, U) requires requires { typename U::type; typename Hard<O>::type; } : i(1) {}
    template <class U> constexpr Req(T, U, ...) : i(2) {}
  };
};
constexpr M<int>::And a{Y(), Z()};
constexpr M<int>::Cid c{Y(), Z()};
constexpr M<int>::Req r{Y(), Z()};
static_assert(a.i == 2 && c.i == 2 && r.i == 2);

// The deduction is viable: the first overload is chosen, not the fallback.
template <class W> auto fa(int) -> decltype(M<int>::And(W{}, Z{}), 1) { return 1; }
template <class W> int fa(long) { return 2; }
template <class O> auto ga(int) -> decltype(typename M<O>::And(1, Z{}), 1) { return 1; }
template <class O> int ga(long) { return 2; }
template <class O> auto gc(int) -> decltype(typename M<O>::Cid(1, Z{}), 1) { return 1; }
template <class O> int gc(long) { return 2; }
template <class O> auto gr(int) -> decltype(typename M<O>::Req(1, Z{}), 1) { return 1; }
template <class O> int gr(long) { return 2; }
int main() {
  M<int>::And b{Y(), Z()};
  M<int>::Cid d{Y(), Z()};
  M<int>::Req s{Y(), Z()};
  if (fa<Y>(0) != 1) return 1;
  if (ga<int>(0) != 1) return 2;
  if (gc<int>(0) != 1) return 3;
  if (gr<int>(0) != 1) return 4;
  return (b.i + d.i + s.i) * 3 + 4;
}
