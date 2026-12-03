// [class.static.data]/3-4 (C++14, WP-4174):
// Before C++17, a direct `static constexpr` data member of an instantiated
// class-scope explicit specialization (`O<char>::I<int>::dc`) has its in-class
// initializer instantiated eagerly, so supplying a duplicate initializer on its
// out-of-line definition is ill-formed.
//@ expect: compile-fail
//@ std: c++14
//@ strict-diags
//@ diag: 22:37 error "static data member 'dc' already has an initializer"
//@ diag: 17:31 note "previous initialization is here"
//@ diag: 23:34 error "static data member 'dc2' already has an initializer"
//@ diag: 18:32 note "previous initialization is here"

template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    static constexpr int dc = 5;
    static constexpr int dc2 = 6;
  };
};

constexpr int O<char>::I<int>::dc = 5;
const int O<char>::I<int>::dc2 = 6;
