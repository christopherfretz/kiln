// [temp.dep.type]/1, /6: whether the qualifier of `X<args>::R(z)` is the
// current instantiation or an unknown specialization shows only in its
// parsed arguments. The class itself with other arguments, or with a
// constant or a type that depends on the parameter, is an unknown
// specialization, so `R` is no type without `typename`
// ([temp.res.general]/4) and the first branch is discarded; named with its
// own arguments, `R` is a type.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class T> using Id = T;
template <class T> using Ptr = T *;
template <class> using Always = Y;
#define MEMBERS(...)                                                           \
  template <class T> requires(__VA_ARGS__) struct R { R(T) {} };               \
  template <class T> requires(__VA_ARGS__) struct A { T t; };
#define IS_TYPE(...) if constexpr (requires { __VA_ARGS__; }) return 1; else return 2
template <class O> struct M { MEMBERS(sizeof(O) != 2) };
template <int O> struct I { MEMBERS(O != 2) };
template <class... O> struct V { MEMBERS(sizeof...(O) != 2) };
template <class P> struct K { template <class O> struct N { MEMBERS(sizeof(O) != 2) }; };

template <class O> struct Own {
  MEMBERS(sizeof(O) != 2)
  using Self = Own;
  using Other = Own<Id<O> *>;
  template <class T> using Of = Own<T>;
  // The current instantiation.
  int plain() { IS_TYPE(Own::R(Z{})); }
  int same() { IS_TYPE(Own<O>::R(Z{})); }
  int identity() { IS_TYPE(Own<Id<O>>::R(Z{})); }
  int global() { IS_TYPE(::Own<O>::R(Z{})); }
  int braces() { IS_TYPE(Own<O>::A{Z{}}); }
  int self() { IS_TYPE(Self::R(Z{})); }
  int of_own() { IS_TYPE(Of<O>::R(Z{})); }
  int known() { IS_TYPE(Own<Always<O>>::R(Z{})); }
  // Unknown specializations.
  template <class U> int parameter() { IS_TYPE(Own<U>::R(Z{})); }
  template <class U> int parameter_pointer() { IS_TYPE(Own<U *>::R(Z{})); }
  template <class U> int of_parameter() { IS_TYPE(Of<U>::R(Z{})); }
  int pointer() { IS_TYPE(Own<O *>::R(Z{})); }
  int pointer_alias() { IS_TYPE(Own<Ptr<O>>::R(Z{})); }
  int function() { IS_TYPE(Own<void (*)(O &)>::R(Z{})); }
  int array() { IS_TYPE(Own<O[1]>::R(Z{})); }
  int constant() { IS_TYPE(Own<const O>::R(Z{})); }
  int itself() { IS_TYPE(M<Own<O>>::R(Z{})); }
  int other() { IS_TYPE(Other::R(Z{})); }
};

template <class P> struct Outer {
  template <class O> requires(sizeof(O) == 1) struct D {
    MEMBERS(sizeof(O) != 2)
    int same() { IS_TYPE(D<O>::R(Z{})); }
    int outer() { IS_TYPE(D<P>::R(Z{})); }
  };
  int inner() { IS_TYPE(D<P>::R(Z{})); }
};

template <int N> int local() {
  constexpr int k = N;
  IS_TYPE(I<k>::R(Z{}));
}
template <int N> int local_known() {
  constexpr int k = 1;
  IS_TYPE(I<k>::R(Z{}));
}
template <int N> int local_array() {
  using T = char[N];
  IS_TYPE(M<T>::R(Z{}));
}
template <class Q> int enclosed_known() { IS_TYPE(K<Y>::N<Q>::R(Z{})); }
template <class... Q> int expansion() { IS_TYPE(V<Always<Q>...>::R(Z{})); }
template <class Q> int closure() { IS_TYPE(M<decltype([](Q) {})>::R(Z{})); }

int main() {
  Own<Y> o;
  if (o.plain() != 1 || o.same() != 1 || o.identity() != 1 || o.global() != 1) return 1;
  if (o.braces() != 1 || o.self() != 1 || o.of_own() != 1 || o.known() != 1) return 2;
  if (o.parameter<Y>() != 2 || o.parameter_pointer<Y>() != 2 || o.of_parameter<Y>() != 2) return 3;
  if (o.pointer() != 2 || o.pointer_alias() != 2) return 4;
  if (o.function() != 2 || o.array() != 2 || o.constant() != 2) return 5;
  if (o.itself() != 2 || o.other() != 2) return 6;
  Outer<Y>::D<Y> d;
  if (d.same() != 1 || d.outer() != 2 || Outer<Y>().inner() != 2) return 7;
  if (local<1>() != 2 || local_known<1>() != 1 || local_array<1>() != 2) return 8;
  if (enclosed_known<Y>() != 2 || closure<Y>() != 2 || expansion<Y>() != 2) return 9;
  return 0;
}
