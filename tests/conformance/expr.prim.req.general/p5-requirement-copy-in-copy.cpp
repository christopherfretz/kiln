// [temp.over.link]/5: a requires-expression that waits for its levels names
// an alias template-id of another one, `NS<O, T>`. The parameters stand for
// `O` and `T`, so each pair is two function templates.
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): clang 22 takes the pairs for redefinitions, clang 19 rejects the alias templates; GCC 14 and 16.1 crash
struct Y { char c[1]; };
struct Z { char c[2]; };
template <bool B> struct V { static constexpr bool v = B; };
template <class P, class T> using NS = V<requires { requires sizeof(T) == 2; requires sizeof(P) == 1; }>;
template <class T, class P> using NR = V<requires { requires sizeof(T) == 2; requires sizeof(P) == 1; }>;
template <class O> struct N {
  template <class T> using Q = V<requires { requires NS<O, T>::v; requires sizeof(O) == 1; }>;
  template <class T, class U> using R = V<requires { requires NR<U, O>::v; requires sizeof(int) == 4; }>;
  template <class P> struct I {
    template <class T> using S = V<requires { requires NS<P, T>::v; requires sizeof(int) == 4; }>;
    template <class T> using W = V<requires { requires NS<O, T>::v; requires sizeof(int) == 4; }>;
  };
};
template <class T, class U> int two1(typename N<Y>::template Q<T> *) { return 1; }
template <class T, class U> int two1(typename N<Y>::template Q<U> *) { return 2; }
template <class T> int two2(typename N<Y>::template Q<T> *) { return 1; }
template <class T> int two2(typename N<Z>::template Q<T> *) { return 2; }
template <class T, class U> int two3(typename N<Y>::template R<T, U> *) { return 1; }
template <class T, class U> int two3(typename N<Y>::template R<U, T> *) { return 2; }
template <class T> int two4(typename N<Y>::template I<Y>::template S<T> *) { return 1; }
template <class T> int two4(typename N<Y>::template I<Z>::template S<T> *) { return 2; }

// One: a level that is not named.
template <class T> int one1(typename N<Y>::template I<Y>::template S<T> *);
template <class T> int one1(typename N<Z>::template I<Y>::template S<T> *) { return 1; }
template <class T> int one2(typename N<Y>::template I<Y>::template W<T> *);
template <class T> int one2(typename N<Y>::template I<Z>::template W<T> *) { return 1; }
int a = one1<Z>(static_cast<V<true> *>(nullptr)), b = one2<Z>(static_cast<V<true> *>(nullptr));
