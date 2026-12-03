// [temp.explicit]/12 (WP-4180): an explicit instantiation declaration
// suppresses implicit instantiation of the initializers of non-constant
// `static inline` data members, `static inline thread_local` data members
// (including `constinit`), and non-constant variable template specializations,
// so ill-formed initializers for the given arguments are not instantiated.
//@ expect: compile-ok
//@ strict-diags
//@ std: c++20

struct S {
  int x;
};

template <class T> struct A {
  static inline int x = T::error1;
  static inline const S cs = T::error2;
  static inline thread_local int t = T::error3;
  static inline thread_local constinit int tci = T::error4;
};

template <class T> int vt = T::error5;
template <class T> thread_local int vtl = T::error6;

extern template struct A<int>;
extern template int vt<int>;
extern template thread_local int vtl<int>;

int use() { return A<int>::x + A<int>::cs.x + A<int>::t + A<int>::tci + vt<int> + vtl<int>; }
