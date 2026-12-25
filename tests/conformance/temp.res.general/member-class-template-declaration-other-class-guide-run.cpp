// [over.match.class.deduct]/1: the guides of a member class template are those
// of the class the qualifier names, here a partial specialization's
// (`P<Q *>::R` in a template over `Q`).
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 checks the constraint of the guide's `R<V>` wrongly; clang 22 passes
struct Y { char c[3]; };
struct Z { char c[2]; };
struct V { V(Z) {} char c[5]; };
struct U { U(Z) {} char c[7]; };
template <class O> struct P {
  template <class T> requires(sizeof(O) >= 1) struct R { int v = 100 + sizeof(T); R(T) {} };
  R(Z) -> R<U>;
};
template <class O> struct P<O *> {
  template <class T> requires(sizeof(O) >= 1) struct R { int v = 200 + sizeof(T); R(T) {} };
  R(Z) -> R<V>;
};
template <class O> struct P<O &&> {
  template <class T> requires(sizeof(O) >= 1) struct R { int v = 300 + sizeof(T); R(T) {} };
};
template <class Q> struct Members {
  static inline P<Q *>::R own{Z{}};
  static inline P<Q &&>::R none{Z{}};
  static inline P<Q[2]>::R primary{Z{}};
};
static_assert(__is_same(decltype(Members<Y>::own), P<Y *>::R<V>));
static_assert(__is_same(decltype(Members<Y>::none), P<Y &&>::R<Z>));
static_assert(__is_same(decltype(Members<Y>::primary), P<Y[2]>::R<U>));
int main() {
  using M = Members<Y>;
  return M::own.v == 205 && M::none.v == 302 && M::primary.v == 107 ? 0 : 1;
}
