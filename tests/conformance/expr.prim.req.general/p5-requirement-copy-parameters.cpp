// [temp.over.link]/5: which arguments of the enclosing class templates a
// requires-expression of an alias template names. A closure type is one of
// its class, a name of a using-declaration stands for the parameters of the
// class it is in, and a level it does not name makes no difference.
//@ std: c++20
//@ expect: compile-ok
//@ requires: clang>=22
struct Y { char c[1]; };
struct Z { char c[2]; };
template <bool B> struct V { static constexpr bool v = B; };
template <class T> struct Base { using t = T; static constexpr int s = sizeof(T); };
#define ALIAS(name, ...) template <class T> using name = V<requires { requires sizeof(T) == 2; __VA_ARGS__ }>
template <class O> struct Lam {
  ALIAS(A, requires [] { return true; }(););
  ALIAS(B, requires requires { requires [] { return true; }(); };);
};
template <class O, class P> struct Val : Base<O> { using Base<O>::s; ALIAS(A, requires s == 1;); };
template <class O> struct Out : Base<O> {
  using typename Base<O>::t;
  using Base<O>::s;
  template <class P> struct In {
    ALIAS(A, requires sizeof(t) == 1;);
    ALIAS(B, requires s == 1;);
    ALIAS(C, requires requires { requires sizeof(T) == 2; requires sizeof(O) == 1; };);
    template <class Q> struct In2 { ALIAS(A, requires sizeof(P) == 1;); };
  };
};

// Two function templates.
#define TWO(n, a, b) \
  template <class T> int n(typename a<T> *) { return 1; } \
  template <class T> int n(typename b<T> *) { return 2; }
TWO(two1, Lam<Y>::template A, Lam<Z>::template A)
TWO(two2, Lam<Y>::template B, Lam<Z>::template B)
TWO(two3, Out<Y>::template In<int>::template C, Out<Z>::template In<int>::template C)
#define COMMA ,
TWO(two4, Val<Y COMMA int>::template A, Val<Z COMMA int>::template A)

// One: a second declaration, so the call is not ambiguous.
#define ONE(n, a, b) \
  template <class T> int n(typename a<T> *); \
  template <class T> int n(typename b<T> *) { return 1; } \
  int call_##n = n<Z>(static_cast<V<true> *>(nullptr));
ONE(one1, Out<Y>::template In<int>::template A, Out<Y>::template In<char>::template A)
ONE(one2, Out<Y>::template In<int>::template B, Out<Y>::template In<char>::template B)
ONE(one3, Out<Y>::template In<int>::template C, Out<Y>::template In<char>::template C)
ONE(one4, Out<Y>::template In<char>::template In2<int>::template A, Out<Z>::template In<char>::template In2<char>::template A)
