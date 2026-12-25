// [temp.dep.type]: a member class template or class named without `typename`
// after a member class outside its own definition and after a `decltype` of a
// type-dependent operand is a member of an unknown specialization, so the
// first branch is discarded; in a friend defined in its class, and after a
// class with known arguments, it is a type. A member declaration needs no
// `typename`; a constraint on the template's own argument holds there.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class> using Always = Y;
#define IS_TYPE(...) if constexpr (requires { __VA_ARGS__; }) return 1; else return 2
template <class O> struct M {
  template <class T> struct U { U(T) {} };
  struct K { int v; K(Z) : v(sizeof(O)) {} };
};
template <class O> struct C {
  struct I { template <class T> struct U { U(T) {} }; };
  int member_class() { IS_TYPE(I::U(Z{})); }
};
template <class Q> int type_dependent() { IS_TYPE(M<decltype(Q{})>::U(Z{})); }
template <class O> struct A {
  template <class T> requires(sizeof(O) == 1) struct G { G(T) {} };
  friend int in_friend(A) { IS_TYPE(A<O>::G(Z{})); }
};
template <class Q> int member_class_of_known() { return M<Always<Q>>::K(Z{}).v; }
template <class O> struct W {
  template <class T> requires(sizeof(T) == 2) struct R { int v = 7; R(T) {} };
};
template <class Q> struct Declared { static inline W<Q *>::R r = Z{}; };
int main() {
  if (C<Y>().member_class() != 2) return 1;
  if (type_dependent<Y>() != 2) return 2;
  if (in_friend(A<Y>()) != 1) return 3;
  if (member_class_of_known<Z>() != 1) return 4;
  return Declared<Y>::r.v == 7 ? 0 : 5;
}
