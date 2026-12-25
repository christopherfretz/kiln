// [temp.res.general]/4: a declaration with a member class template of an
// unknown specialization is accepted although `typename` is missing. It is
// to be rejected, as by clang 19, clang 22 and GCC (WP-6463).
//@ std: c++20
//@ expect: run
//@ skip(clang): pins an answer that is to change (WP-6463)
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class O> struct M {
  template <class T> requires(sizeof(O) == 1) struct R { R(T) {} };
  template <class T> requires(sizeof(O) == 1) struct AG { T t; };
};
template <class O> struct M<O *> {
  template <class T> requires(sizeof(O) == 1) struct R { int v = 5; R(T) {} };
};
template <class Q> int declaration() {
  M<Q>::R r(Z{});
  M<Q>::AG a{Z{}};
  M<Q *>::R s(Z{});
  typename M<Q *>::R t(Z{});
  return sizeof(a) == 2 && s.v == 5 && t.v == 5 ? 0 : 1;
}
int main() { return declaration<Y>(); }
