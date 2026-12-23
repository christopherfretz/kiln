// [over.match.class.deduct]/1: WP-5813. The requires-clause in the head of a
// constructor template with a type requirement and a second requirement on
// the constructor's own parameter: each reads the argument of its parameter.
//@ std: c++20
//@ expect: run
struct B { using x = int; explicit operator bool() const; char c[3]; };
struct Y { char c[5]; };

namespace filed {
template <class T> struct W { template <class U> requires requires { typename U::x; U(); } W(T, U) {} };
W d{1, B()};
template <class T> struct V {
  template <class U> requires requires(U u) { typename decltype(u)::x; bool(u); } V(T, U) {}
};
V e{1, B()};
template <class T, class U> constexpr bool same = false;
template <class T> constexpr bool same<T, T> = true;
static_assert(same<decltype(d), W<int>> && same<decltype(e), V<int>>);
}

template <class T> struct W {
  int n;
  template <class U> requires requires { typename U::x; requires sizeof(U) < sizeof(T); }
  W(T, U) : n(sizeof(T) * 10 + sizeof(U)) {}
};
template <class T> struct V {
  int n;
  template <class U> requires requires(U u) { typename decltype(u)::x; bool(u); requires sizeof(T) == 5; }
  V(T, U) : n(sizeof(T) * 10 + sizeof(U)) {}
};
template <class T, class U> auto w(int) -> decltype(W(T{}, U{}), 1) { return W(T{}, U{}).n; }
template <class T, class U> int w(long) { return 0; }
template <class T, class U> auto v(int) -> decltype(V(T{}, U{}), 1) { return V(T{}, U{}).n; }
template <class T, class U> int v(long) { return 0; }

int main() {
  if (w<Y, B>(0) != 53 || w<B, Y>(0) != 0 || w<B, B>(0) != 0 || w<Y, Y>(0) != 0) return 1;
  if (v<Y, B>(0) != 53 || v<B, Y>(0) != 0 || v<B, B>(0) != 0 || v<Y, Y>(0) != 0) return 2;
  return 0;
}
