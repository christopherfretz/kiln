// [class.static.data]/3-4, [temp.expl.spec]/7 (C++14, WP-4175):
// Before C++17, a `static constexpr` data member of a class template is not
// implicitly `inline`, so its in-class initializer is instantiated eagerly with
// the class. Providing a duplicate initializer on an explicit specialization
// (`template<> constexpr int A<int>::k = 7;` or `template<> const int ...`) is
// ill-formed, and specializing after a constant-expression use is diagnosed as
// specialization after instantiation.
//@ expect: compile-fail
//@ std: c++14
//@ strict-diags
//@ diag: 25:39 error "static data member 'k' already has an initializer"
//@ diag: 23:28 note "previous initialization is here"
//@ diag: 30:35 error "static data member 'k' already has an initializer"
//@ diag: 28:28 note "previous initialization is here"
//@ diag: 35:35 error "static data member 'k' already has an initializer"
//@ diag: 33:24 note "previous initialization is here"
//@ diag: 45:40 error "static data member 'x' already has an initializer"
//@ diag: 41:32 note "previous initialization is here"
//@ diag: 51:35 error "explicit specialization of 'k' after instantiation"
//@ diag: 50:23 note "implicit instantiation first required here"

template <class T> struct A {
  static constexpr int k = 1;
};
template <> constexpr int A<int>::k = 7;

template <class T> struct B {
  static constexpr int k = 1;
};
template <> const int B<int>::k = 7;

template <class T> struct C {
  static const int k = 1;
};
template <> const int C<int>::k = 7;

template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    struct Nn {
      static constexpr int x = 5;
    };
  };
};
constexpr int O<char>::I<int>::Nn::x = 9;

template <class T> struct D {
  static constexpr int k = 1;
};
static_assert(D<int>::k == 1, "");
template <> constexpr int D<int>::k = 7;
