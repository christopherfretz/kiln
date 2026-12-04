// [depr.static.constexpr], [temp.expl.spec]/5 (C++17, WP-4138):
// From C++17, a `constexpr` static data member is implicitly inline; after an
// instantiating use, an out-of-line redeclaration of a class-scope explicit
// specialization's member is a redundant redeclaration keeping `linkonce_odr`
// linkage (while a plain explicit specialization's keeps `weak_odr`).
// Compared with clang's IR.
//@ expect: ir
//@ std: c++17
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    static constexpr int c = 42;
  };
};
int use() { return O<char>::I<int>::c; }
constexpr int O<char>::I<int>::c;

template <class T> struct X {};
template <> struct X<int> {
  static constexpr int xc = 100;
};
constexpr int X<int>::xc;
