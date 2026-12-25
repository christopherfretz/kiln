// [temp.res.general]/4: `M<decltype(e)>::X(Z{})` in a template is no type
// without `typename` where `e` names a template parameter, also one that an
// alias template ignores (`Always<Q>` is `Y`): the expression is an error, and
// the overload or the requires-expression drops out.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; static constexpr int n = 1; static int g(); template <class U> static int k(); int m; };
struct Z { char c[2]; };
template <class> using Always = Y;
template <class T> using Always2 = Always<T>;
template <class A, class B = Always<A>> using Default = B;
template <class...> using Void = Y;
struct Member { template <class> using A = Y; };
template <class T> struct S { static constexpr int n = 1; };
template <class T> constexpr int var = 1;
template <class T> int fn();
template <class T> constexpr int value(int) { return 1; }
template <class O> struct M {
  template <class T> requires(sizeof(O) != 2) struct X { X(T) {} };
};
template <class T> using MA = M<T>;
template <class T, class U = T> using MD = M<U>;
template <int O> struct I {
  template <class T> requires(O != 2) struct X { X(T) {} };
};
template <class Q> auto f(int) -> decltype(M<decltype(Always<Q>::n)>::X(Z{}), 1) { return 1; }
template <class Q> int f(...) { return 2; }
template <class Q> auto g(int) -> decltype(M<decltype(S<Always<Q>>::n)>::X(Z{}), 1) { return 1; }
template <class Q> int g(...) { return 2; }
template <class Q> auto h(int) -> decltype(M<decltype(var<Always<Q>>)>::X(Z{}), 1) { return 1; }
template <class Q> int h(...) { return 2; }
template <class Q, class... Qs> struct E {
  static constexpr bool alias = requires { M<decltype(Always2<Q>::n)>::X(Z{}); };
  static constexpr bool fallback = requires { M<decltype(Default<Q>::n)>::X(Z{}); };
  static constexpr bool pack = requires { M<decltype(Void<Q, Qs...>::n)>::X(Z{}); };
  static constexpr bool member = requires { M<decltype(Member::A<Q>::n)>::X(Z{}); };
  static constexpr bool call = requires { M<decltype(Always<Q>::g())>::X(Z{}); };
  static constexpr bool function = requires { M<decltype(fn<Always<Q>>())>::X(Z{}); };
  static constexpr bool argument = requires { M<decltype(value<Always<Q>>(0))>::X(Z{}); };
  static constexpr bool static_member = requires { M<decltype(Y::k<Always<Q>>())>::X(Z{}); };
  static constexpr bool access = requires { M<decltype(Y{}.Always<Q>::n)>::X(Z{}); };
  static constexpr bool field = requires { M<decltype(Y{}.Always<Q>::m)>::X(Z{}); };
  static constexpr bool offset = requires { M<decltype(__builtin_offsetof(Always<Q>, m))>::X(Z{}); };
  static constexpr bool cast = requires { M<decltype((decltype(fn<Always<Q>>()))1)>::X(Z{}); };
  static constexpr bool array = requires { M<decltype(fn<Always<Q>>())[2]>::X(Z{}); };
  static constexpr bool through_alias = requires { MA<decltype(fn<Always<Q>>())>::X(Z{}); };
  static constexpr bool constant = requires { I<sizeof(decltype(fn<Always<Q>>()))>::X(Z{}); };
  static constexpr bool const_cast_type = requires { I<(decltype(Y{}.Always<Q>::n))1>::X(Z{}); };
  static constexpr bool bound = requires { M<int[sizeof(decltype(fn<Always<Q>>()))]>::X(Z{}); };
  static constexpr bool default_argument = requires { MD<decltype(fn<Always<Q>>())>::X(Z{}); };
  static constexpr bool known_function = requires { M<decltype(fn<Always<int>>())>::X(Z{}); };
  static constexpr bool known = requires { M<decltype(Always<int>::n)>::X(Z{}); };
};
int main() {
  if (f<Y>(0) != 2 || g<Y>(0) != 2 || h<Y>(0) != 2) return 1;
  using T = E<Y, Z>;
  if (T::alias || T::fallback || T::pack || T::member || T::call) return 2;
  if (T::function || T::argument || T::static_member || T::access || T::field) return 3;
  if (T::offset || T::cast || T::array || T::through_alias || T::constant || T::const_cast_type || T::bound || T::default_argument) return 4;
  return T::known && T::known_function ? 0 : 5;
}
