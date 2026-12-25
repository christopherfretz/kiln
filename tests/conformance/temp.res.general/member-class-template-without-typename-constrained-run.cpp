// [temp.res.general]/4: as member-class-template-without-typename-run.cpp,
// with a constraint on the member class template that holds. The guess that
// `M<O>::G` is a type must not make the first overload viable.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; using t = Y; static constexpr int n = 1; int g(); };
struct Z { char c[2]; };
template <class O> struct M {
  template <class T> requires(sizeof(T) == 1) struct G { G(T) {} };
};
template <class O, class T> auto f(int) -> decltype(M<O>::G(T{}), 1) { return 1; }
template <class O, class T> int f(long) { return 2; }
// Other arguments that depend on a template parameter for certain.
template <class A, class B> struct P { template <class T> requires(sizeof(T) == 1) struct G { G(T) {} }; };
template <class... A> struct V { template <class T> requires(sizeof(T) == 1) struct G { G(T) {} }; };
template <int N> struct I { template <class T> requires(N == 1) struct G { G(T) {} }; };
template <template <class> class A> struct W { template <class T> requires(sizeof(T) == 1) struct G { G(T) {} }; };
namespace n { template <class O> struct M { template <class T> requires(sizeof(T) == 1) struct G { G(T) {} }; }; }
struct K { template <class O> struct N { template <class T> requires(sizeof(T) == 1) struct G { G(T) {} }; }; };
// Checked with the class's argument, true for Y; false for the Z deduced here.
template <class O> struct L { template <class T> requires(sizeof(O) != 2) struct G { G(T) {} }; };
template <class T> using Id = T;
template <class T> struct S { char c[1]; using t = T; static constexpr int n = 1; };
template <class A, class> using First = A;
template <class A, class B = A> using Default = A;
template <class T> using LA = L<T>;
template <class T> using LAA = LA<T>;
template <class A, class B> using LF = L<A>;
template <class... T> using VA = V<T...>;
struct KA { template <class T> using N = L<T>; };
template <class T> T val();
template <class T> constexpr T var{};
#define PICK(name, ...)                                                                    \
  template <class Q> auto name(int) -> decltype(__VA_ARGS__, 1) { return 1; }              \
  template <class Q> int name(...) { return 2; }
PICK(const_left, M<const Q>::G(Y{}))
PICK(const_right, M<Q const volatile>::G(Y{}))
PICK(second, P<Y, Q>::G(Y{}))
PICK(nested, M<P<Y, Q>>::G(Y{}))
PICK(nested_const, M<const P<Q, Y>>::G(Y{}))
PICK(member_constant, I<Q::n>::G(Y{}))
PICK(size, I<sizeof(Q)>::G(Y{}))
PICK(in_namespace, n::M<Q>::G(Y{}))
PICK(in_class, K::N<Q>::G(Y{}))
PICK(pointer, L<Q *>::G(Z{}))
PICK(reference, L<Q &>::G(Z{}))
PICK(array, L<Q[1]>::G(Z{}))
PICK(function, L<Y (*)(Q)>::G(Z{}))
PICK(member_type, L<typename Q::t>::G(Z{}))
PICK(member_type_of, L<typename S<Q>::t>::G(Z{}))
PICK(value, L<decltype(Q{})>::G(Z{}))
PICK(call, L<decltype(val<Q>().g(), Y{})>::G(Z{}))
PICK(member_value, L<decltype(Q::n)>::G(Z{}))
PICK(variable, L<decltype(var<Q>)>::G(Z{}))
PICK(identity, L<Id<Q>>::G(Z{}))
PICK(used, L<First<Q, Y>>::G(Z{}))
PICK(defaulted, L<Default<Q>>::G(Z{}))
PICK(alias, LA<Q>::G(Z{}))
PICK(alias_of_alias, LAA<Q>::G(Z{}))
PICK(alias_first, LF<Q, Y>::G(Z{}))
PICK(alias_member, KA::N<Q>::G(Z{}))
PICK(alias_pack, VA<Y, Q>::G(Y{}))
template <class Q> int local(Q q) {
  using T = Q;
  if constexpr (requires { L<T>::G(Z{}); }) return 1;
  if constexpr (requires { L<decltype(q)>::G(Z{}); }) return 1;
  if constexpr (requires { L<decltype((q))>::G(Z{}); }) return 1;
  return 2;
}
// The own class as an argument.
template <class O> struct Own {
  char c[1];
  static int f() {
    if constexpr (requires { L<Own>::G(Z{}); }) return 1;
    if constexpr (requires { L<Own<O> *>::G(Z{}); }) return 1;
    return 2;
  }
};
// A member of a dependent base of the own class.
template <class O> struct D : L<O> {
  static int f() { if constexpr (requires { D<O>::G(Z{}); }) return 1; else return 2; }
  static int out();
  static int lambda() {
    return [](auto) { if constexpr (requires { D<O>::G(Z{}); }) return 1; else return 2; }(1);
  }
};
template <class O> int D<O>::out() {
  if constexpr (requires { D<O>::G(Z{}); }) return 1; else return 2;
}
template <class O> struct DD : D<O> {
  static int f() { if constexpr (requires { DD<O>::G(Z{}); }) return 1; else return 2; }
};
template <class O> struct Sibling {
  struct B { template <class T> requires(sizeof(O) != 2) struct G { G(T) {} }; };
  struct E : B {
    static int f() { if constexpr (requires { E::G(Z{}); }) return 1; else return 2; }
  };
};
template <class... Q> auto pack(int) -> decltype(V<Y, Q...>::G(Y{}), 1) { return 1; }
template <class... Q> int pack(...) { return 2; }
template <int N> auto constant(int) -> decltype(I<N>::G(Y{}), 1) { return 1; }
template <int N> int constant(...) { return 2; }
template <template <class> class TT> auto temp(int) -> decltype(W<TT>::G(Y{}), 1) { return 1; }
template <template <class> class TT> int temp(...) { return 2; }
int main() {
  if (f<Y, Y>(0) != 2) return 1;
  if (const_left<Y>(0) != 2 || const_right<Y>(0) != 2) return 2;
  if (second<Y>(0) != 2 || nested<Y>(0) != 2 || nested_const<Y>(0) != 2) return 3;
  if (member_constant<Y>(0) != 2 || size<Y>(0) != 2 || in_namespace<Y>(0) != 2) return 4;
  if (pack<Y>(0) != 2 || constant<1>(0) != 2 || temp<M>(0) != 2) return 5;
  if (in_class<Y>(0) != 2) return 6;
  if (pointer<Y>(0) != 2 || reference<Y>(0) != 2 || array<Y>(0) != 2 || function<Y>(0) != 2) return 7;
  if (member_type<Y>(0) != 2 || member_type_of<Y>(0) != 2) return 8;
  if (value<Y>(0) != 2 || call<Y>(0) != 2 || member_value<Y>(0) != 2 || variable<Y>(0) != 2) return 9;
  if (identity<Y>(0) != 2 || used<Y>(0) != 2 || defaulted<Y>(0) != 2) return 10;
  if (alias<Y>(0) != 2 || alias_of_alias<Y>(0) != 2) return 11;
  if (alias_first<Y>(0) != 2 || alias_member<Y>(0) != 2 || alias_pack<Y>(0) != 2) return 12;
  if (local(Y{}) != 2 || Own<Y>::f() != 2) return 13;
  if (D<Y>::f() != 2 || D<Y>::out() != 2 || D<Y>::lambda() != 2) return 14;
  if (DD<Y>::f() != 2 || Sibling<Y>::E::f() != 2) return 15;
  return 0;
}
