// [temp.expl.spec]/7 (CWG 727, WP-4159):
// Out-of-line declarations of static data members of a nested member class
// inside an instantiated class-scope explicit specialization
// (`O<char>::I<int>::Nn::x`) are explicit member specializations, so declaring
// or defining one after an instantiating use (including a constant-expression
// use that instantiated its deferred initializer) is ill-formed.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 26:36 error "explicit specialization of 'a' after instantiation"
//@ diag: 25:43 note "implicit instantiation first required here"
//@ diag: 29:36 error "explicit specialization of 'b' after instantiation"
//@ diag: 28:36 note "implicit instantiation first required here"

template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    struct Nn {
      static constexpr int a = 7;
      static constexpr int b = 8;
    };
  };
};

int use_a() { return O<char>::I<int>::Nn::a; }
constexpr int O<char>::I<int>::Nn::a;

static_assert(O<char>::I<int>::Nn::b == 8);
constexpr int O<char>::I<int>::Nn::b = 18;
