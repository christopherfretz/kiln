// [basic.def.odr]/11, [temp.expl.spec]/14 (CWG 727, WP-4159):
// Odr-using a declaration-only `constexpr` explicit specialization of a static
// data member of a nested member class inside a class-scope explicit
// specialization (`constexpr int O<char>::I<int>::Nn::u;`) without defining it
// is ill-formed.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 21:36 error "inline variable 'O<char>::I<int>::Nn::u' is not defined"
//@ diag: 22:52 note "used here"

template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    struct Nn {
      static constexpr int u = 9;
    };
  };
};

constexpr int O<char>::I<int>::Nn::u;
const int *addr_u() { return &O<char>::I<int>::Nn::u; }
