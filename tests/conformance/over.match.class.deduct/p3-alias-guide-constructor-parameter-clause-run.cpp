// [over.match.class.deduct]/3 with [temp.constr.decl]/3: the requires-clause
// of a member class template's constructor names a constructor parameter. The
// guide of a member alias template has parameters of its own, one for each
// element when the alias expands a pack, and the clause names those.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; void f() const; };
struct Z { char c[2]; };
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;

template <class O> struct Chosen {
  template <class T> struct G {
    G(T a, int) requires(requires { a.f(); }) {}
    G(...) {}
  };
  template <class T> G(T, long) -> G<char[7]>;
  template <class Q> using A = G<Q>;
};
template <class O> struct Size {
  template <class T> struct G { G(T a) requires(sizeof(a) == 1) {} };
  template <class Q> using A = G<Q>;
};
template <class O> struct Template {
  template <class T> struct G {
    template <class U> G(T a, U b) requires(sizeof(a) == 1 && sizeof(b) == 2) {}
  };
  template <class Q> using A = G<Q>;
};
template <class O> struct Fold {
  template <class... T> struct G { G(T... a) requires((sizeof(a) == 1) && ...) {} };
  template <class Q> using A = G<Q, char>;
};
template <class O> struct Count {
  template <class... T> struct G { G(T... a) requires(sizeof...(a) == 2) {} };
  template <class... Q> using A = G<Q...>;
};
template <class T> constexpr auto fold_ok(int) -> decltype(Fold<char>::A(T{}, 'a'), true) { return true; }
template <class T> constexpr bool fold_ok(long) { return false; }
template <class... T> constexpr auto count_ok(int) -> decltype(Count<char>::A(T{}...), true) { return true; }
template <class... T> constexpr bool count_ok(long) { return false; }

int main() {
  Chosen<char>::A a(Y{}, 1);
  static_assert(same<decltype(a), Chosen<char>::G<Y>>);
  Size<char>::A b(Y{});
  static_assert(same<decltype(b), Size<char>::G<Y>>);
  Template<char>::A c(Y{}, Z{});
  static_assert(same<decltype(c), Template<char>::G<Y>>);
  Fold<char>::A d(Y{}, 'a');
  static_assert(same<decltype(d), Fold<char>::G<Y, char>>);
  static_assert(fold_ok<Y>(0) && !fold_ok<Z>(0));
  Count<char>::A e(Y{}, 'a');
  static_assert(same<decltype(e), Count<char>::G<Y, char>>);
  static_assert(count_ok<Y, Z>(0) && !count_ok<Y>(0) && !count_ok<Y, Y, Y>(0));
}
