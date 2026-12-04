// [expr.const]: a lifetime-extended static temporary whose thawed value points
// to a forward-declared `extern const` variable must re-thaw once that variable
// is defined `constexpr` (WP-4294). Clang 19/22 accept reading the extended
// `const` temporary; GCC 16.1 rejects reading a non-`constexpr` temporary.
//@ expect: compile-ok
//@ std: c++20

struct N {
  const N *p;
};

extern const N l2;
constexpr const N &lr = N{&l2};
static_assert(lr.p == &l2);
constexpr N l2{&lr};
static_assert(lr.p == &l2 && lr.p->p == &lr);
