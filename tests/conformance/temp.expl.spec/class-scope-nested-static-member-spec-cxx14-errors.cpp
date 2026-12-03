// [dcl.constexpr]/1, [class.static.data]/3 (C++14, WP-4159):
// Before C++17, `constexpr` static data members are not implicitly `inline`, so
// declaration-only `constexpr` explicit member specializations without an
// initializer are ill-formed (while `const` declarations without an initializer
// are valid declaration-only explicit specializations).
//@ expect: compile-fail
//@ std: c++14

template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    struct Nn {
      static constexpr int x = 7;
      static constexpr int ok_const = 8;
    };
    template <class V> static constexpr int vt = 1;
  };
};

const int O<char>::I<int>::Nn::ok_const;
constexpr int O<char>::I<int>::Nn::x;
template <> constexpr int O<char>::I<int>::vt<long>;
