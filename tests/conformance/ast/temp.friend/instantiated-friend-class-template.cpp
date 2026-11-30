//@ expect: ast
// [temp.friend]/1: instantiating a class template (or member class template or
// partial specialization) instantiates its unqualified friend class template
// declarations as redeclarations with substituted heads, lexical parent the
// specialization, and semantic parent the enclosing namespace (WP-3781).
namespace N {
template<class V> struct S { template<V v> friend struct Y; };
template<int> struct Y {};
S<int> s;

template<class T> struct Outer {
  template<class U> struct Inner {
    template<T t, U u> friend struct Z;
  };
};
template<int, long> struct Z {};
Outer<int>::Inner<long> z;

template<class T> struct P;
template<class T> struct P<T*> {
  template<T v> friend struct W;
};
template<int> struct W {};
P<int*> p;
}
