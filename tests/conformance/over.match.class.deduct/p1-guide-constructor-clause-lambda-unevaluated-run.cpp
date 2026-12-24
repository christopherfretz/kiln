// [over.match.class.deduct]/1.1 and /3: a lambda-expression in the
// requires-clause of a constructor or constructor template, with the
// deduction in an unevaluated operand. The clause is the class's, checked
// for each guide with its arguments, whatever the operand of the use.
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
struct Y { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;

template <class T> struct G {
  template <class S> G(T, S) requires([] { return T::v; }()) {}
  G(...) {}
};
template <class T> G(T, long) -> G<char[7]>;
template <class T> struct H {
  H(T) requires([] { return T::v; }()) {}
};
template <class T> struct Head {
  template <class S> requires([] { return S::v; }()) Head(T, S) {}
};
template <class T> using AG = G<T>;
template <class T> using AH = H<T>;
template <class O> struct M {
  template <class T> struct G {
    template <class S> G(T, S) requires([] { return T::v; }()) {}
  };
  template <class T> using A = G<T>;
  template <class T> struct P {
    P(T) requires([] { return T::v; }()) {}
  };
  template <class T> using B = P<T>;
};
template <class T> constexpr auto member_ok(int) -> decltype(M<int>::B(T{}), true) { return true; }
template <class T> constexpr bool member_ok(long) { return false; }
template <class T> constexpr auto ok(int) -> decltype(H(T{}), true) { return true; }
template <class T> constexpr bool ok(long) { return false; }
template <class T> constexpr auto alias_ok(int) -> decltype(AH(T{}), true) { return true; }
template <class T> constexpr bool alias_ok(long) { return false; }

static_assert(same<decltype(G(Y{}, 1)), G<Y>>);
static_assert(same<decltype(G(N{}, 1)), G<char[7]>>);
static_assert(same<decltype(H(Y{})), H<Y>>);
static_assert(sizeof(Head(1, Y{})) == 1);
static_assert(same<decltype(AG(Y{}, Y{})), G<Y>>);
static_assert(same<decltype(AH(Y{})), H<Y>>);
static_assert(same<decltype(M<int>::G(Y{}, Y{})), M<int>::G<Y>>);
static_assert(same<decltype(M<int>::A(Y{}, Y{})), M<int>::G<Y>>);
static_assert(ok<Y>(0) && !ok<N>(0));
static_assert(alias_ok<Y>(0) && !alias_ok<N>(0));
static_assert(member_ok<Y>(0) && !member_ok<N>(0));
int main() {
  G g(Y{}, 1);
  static_assert(same<decltype(g), G<Y>>);
  static_assert(same<decltype(G(Y{}, 1)), G<Y>>);
  // The same guides for a variable, evaluated.
  AG b(Y{}, Y{});
  static_assert(same<decltype(b), G<Y>>);
  AH c(Y{});
  static_assert(same<decltype(c), H<Y>>);
  M<int>::A d(Y{}, Y{});
  static_assert(same<decltype(d), M<int>::G<Y>>);
}
