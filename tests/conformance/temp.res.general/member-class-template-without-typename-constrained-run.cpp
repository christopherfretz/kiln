// [temp.res.general]/4: as member-class-template-without-typename-run.cpp,
// with a constraint on the member class template that holds. The guess that
// `M<O>::G` is a type must not make the first overload viable.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; static constexpr int n = 1; };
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
  return 0;
}
