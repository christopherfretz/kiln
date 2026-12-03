// [temp.expl.spec]/14, [dcl.constexpr]/1 (CWG 727, WP-4159):
// An out-of-line declaration of a static data member of a nested member class
// inside an instantiated class-scope explicit specialization
// (`O<char>::I<int>::Nn::x`) is an explicit member specialization even though
// `I<int>` takes no `template<>` header:
// - without an initializer (`const int ...::x;`), it is declaration-only
//   (`external constant i32`), not a strong definition;
// - with an initializer, `constexpr` emits `weak_odr` + COMDAT, `inline
//   constexpr` emits `linkonce_odr` + COMDAT (omitted when unused), and
//   non-`constexpr` `const` emits a strong `dso_local constant` (not inheriting
//   `constexpr`/`inline` from the primary pattern);
// - direct members of `I<int>` and members of an out-of-line-defined member
//   class `Ool` or non-template class `PlainS` keep their ordinary rules.
//@ expect: ir
//@ std: c++20

template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    struct Nn {
      static constexpr int x_const_decl = 7;
      static const int y_const_decl = 8;
      static constexpr int x_def = 7;
      static constexpr int x_def_unused = 7;
      static constexpr int x_inline_def = 7;
      static constexpr int x_inline_def_unused = 7;
      static constexpr int x_const_def = 7;
      struct Nnn {
        static const int w_decl = 8;
      };
    };
    struct Ool;
    static const int dx = 7;
    static int dz;
  };
};

const int O<char>::I<int>::Nn::x_const_decl;
const int O<char>::I<int>::Nn::y_const_decl;
const int O<char>::I<int>::Nn::Nnn::w_decl;
constexpr int O<char>::I<int>::Nn::x_def = 9;
constexpr int O<char>::I<int>::Nn::x_def_unused = 10;
inline constexpr int O<char>::I<int>::Nn::x_inline_def = 11;
inline constexpr int O<char>::I<int>::Nn::x_inline_def_unused = 12;
const int O<char>::I<int>::Nn::x_const_def = 13;

struct O<char>::I<int>::Ool {
  static constexpr int x = 7;
};
constexpr int O<char>::I<int>::Ool::x;

const int O<char>::I<int>::dx;
int O<char>::I<int>::dz;

struct PlainS {
  static constexpr int x = 7;
  static const int y = 8;
};
const int PlainS::x;
const int PlainS::y;

const int *use_ptrs() {
  static const int *ps[] = {
      &O<char>::I<int>::Nn::x_const_decl,
      &O<char>::I<int>::Nn::y_const_decl,
      &O<char>::I<int>::Nn::Nnn::w_decl,
      &O<char>::I<int>::Nn::x_def,
      &O<char>::I<int>::Nn::x_inline_def,
      &O<char>::I<int>::Nn::x_const_def,
      &O<char>::I<int>::Ool::x,
      &O<char>::I<int>::dx,
      &PlainS::x,
      &PlainS::y,
  };
  return ps[0];
}
int *use_mut() { return &O<char>::I<int>::dz; }
