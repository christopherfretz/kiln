// [class.static.data]/3, [temp.expl.spec]/5 (C++14, WP-4174):
// Before C++17, a `static constexpr` data member is not implicitly `inline`, so
// its in-class initializer is instantiated eagerly with the class. An
// out-of-line definition without an initializer (`constexpr int
// O<char>::I<int>::dc;` or `const int O<char>::I<int>::dc;`, before or after a
// constant-expression use) of a direct static `constexpr` member of an
// instantiated class-scope explicit specialization is a strong external
// definition (always emitted even when unused), while an odr-use without an
// out-of-line definition references the external symbol (`available_externally`).
//@ expect: ir
//@ std: c++14

template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    static constexpr int dc = 5;
    static constexpr int dc_const = 6;
    static constexpr int dc_after_use = 7;
    static constexpr int dc_unused = 8;
    static constexpr int dc_dep = sizeof(T) + 10;
    static constexpr int dc_no_ool = 9;
  };
};

constexpr int O<char>::I<int>::dc;
const int O<char>::I<int>::dc_const;

static_assert(O<char>::I<int>::dc_after_use == 7, "");
constexpr int O<char>::I<int>::dc_after_use;

constexpr int O<char>::I<int>::dc_unused;
constexpr int O<char>::I<int>::dc_dep;

static_assert(O<char>::I<int>::dc == 5, "");
static_assert(O<char>::I<int>::dc_dep == 11, "");

const int *use_ptrs() {
  static const int *ps[] = {
      &O<char>::I<int>::dc,
      &O<char>::I<int>::dc_const,
      &O<char>::I<int>::dc_after_use,
      &O<char>::I<int>::dc_dep,
      &O<char>::I<int>::dc_no_ool,
  };
  return ps[0];
}
