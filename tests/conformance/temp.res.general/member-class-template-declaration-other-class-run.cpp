// [temp.res.general]/4: a member declaration and a new-expression need no
// `typename` before `P<Q *>::R`. The arguments of the constrained `R` are
// deduced in the class the qualifier names, not in the one with the pattern's
// argument (`P<Q>`): its constraint and its specialization count, and the
// deduced type is its member. An unsatisfied constraint of that class drops an
// overload out; the other class's does not count.
//@ std: c++20
//@ expect: run
//@ skip(gcc): GCC 16.1 wants `typename` in the new-expressions
struct Y { char c[3]; };
struct Z { char c[2]; };
template <class O> struct P {
  template <class T> requires(sizeof(O) >= 1) struct R { int v = 100 + sizeof(O); R(T) {} };
  template <class T> requires(sizeof(O) == 3) struct S { int v = 100 + sizeof(O); S(T) {} };
  template <class T> requires(sizeof(T) == 2) struct U { int v = 100 + sizeof(O); U(T) {} };
};
template <class O> struct P<O *> {
  template <class T> requires(sizeof(O) >= 1) struct R { int v = 200 + sizeof(O); R(T) {} };
  template <class T> requires(sizeof(O) == 8) struct S { int v = 200 + sizeof(O); S(T) {} };
  template <class T> requires(sizeof(T) == 2) struct U { int v = 200 + sizeof(O); U(T) {} };
};
template <> struct P<unsigned long> {
  template <class T> requires(sizeof(T) == 2) struct R { int v = 300; R(T) {} };
};
template <class Q> struct Members {
  static constexpr int n = 1;
  static inline P<Q *>::R partial = Z{};
  static inline const P<Q &&>::R reference{Z{}};
  static inline P<Q[4]>::R array = Z{};
  static inline P<decltype(sizeof(Q))>::R explicit_one = Z{};
  static inline P<Q *>::U own_argument = Z{};
  static inline P<Q>::R same = Z{};
  static int allocated() { return (new P<Q *>::R(Z{}))->v; }
  static int known() { return P<decltype(n)>::R(Z{}).v; }
  static constexpr bool requires_known = requires { P<decltype(n)>::R(Z{}); };
  static constexpr bool drops_out = requires { new P<Q *>::S(Z{}); };
};
static_assert(__is_same(decltype(Members<Y>::partial), P<Y *>::R<Z>));
static_assert(__is_same(decltype(Members<Y>::reference), const P<Y &&>::R<Z>));
static_assert(__is_same(decltype(Members<Y>::array), P<Y[4]>::R<Z>));
static_assert(__is_same(decltype(Members<Y>::explicit_one), P<unsigned long>::R<Z>));
static_assert(__is_same(decltype(Members<Y>::same), P<Y>::R<Z>));
static_assert(Members<Y>::requires_known && !Members<Y>::drops_out);
template <class A, class Q> struct Second { static inline P<Q>::R r = Z{}; };
static_assert(__is_same(decltype(Second<Z, Y>::r), P<Y>::R<Z>));
template <class Q> constexpr int returned(int, decltype(new P<Q *>::R(Z{})) = nullptr) { return 1; }
template <class Q> constexpr int returned(...) { return 2; }
static_assert(returned<Y>(0) == 1);
template <class Q> concept Made = requires { new P<Q &&>::S(Z{}); };
template <class Q> requires Made<Q> constexpr int chosen(int) { return 1; }
template <class Q> constexpr int chosen(...) { return 2; }
static_assert(chosen<Y>(0) == 1 && chosen<Z>(0) == 2);
int main() {
  using M = Members<Y>;
  if (M::partial.v != 203 || M::reference.v != 103 || M::array.v != 112) return 1;
  if (M::explicit_one.v != 300 || M::own_argument.v != 203) return 2;
  if (M::same.v != 103) return 3;
  return M::allocated() == 203 && M::known() == 104 ? 0 : 4;
}
