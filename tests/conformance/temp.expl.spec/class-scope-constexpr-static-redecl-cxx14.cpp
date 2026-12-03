// [class.static.data]/3, [temp.expl.spec]/5 (C++14, WP-4138):
// Before C++17, a `constexpr` static data member of a class-scope explicit
// specialization is not inline; its in-class initializer is instantiated with
// the specialization, so an out-of-line redeclaration is a strong definition.
// Compared with clang's IR.
//@ expect: ir
//@ std: c++14
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    static constexpr int c = 42;
  };
};
constexpr int O<char>::I<int>::c;

template <class T> struct X {};
template <> struct X<int> {
  static constexpr int xc = 100;
};
constexpr int X<int>::xc;

const int *use(bool b) { return b ? &O<char>::I<int>::c : &X<int>::xc; }
