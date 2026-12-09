// Two libstdc++ shapes of a repeated deduction that reuses what its first
// run instantiated (spec/ast.md §18.9.3, §18.14.12, WP-4987), against GCC
// 16.1's libstdc++.
// `opt::operator=(U &&)` has libstdc++ `std::optional`'s return type shape,
// `enable_if_t<conjunction_v<...>, opt &>`: the first deduction for
// `U = const char *&` instantiates the `conjunction_v` initializer and
// `conjunction<...>`, whose partial selection of `__conjunction_impl`
// fails; the caller's `Deduction` key delegates to that failed key. The
// identical deduction in `b` reuses both and receives the same delegation.
// `std::pair<node *, node *>(0, n)` deduces `pair(U1 &&, U2 &&)`, whose
// default template argument calls the constexpr
// `_PCCP::_MoveConstructiblePair<int, node *&>()`; its body instantiates
// `__and_<...>`, whose `__and_fn` deductions fail and are delegated to. The
// identical deduction in `d` reuses that definition and receives the same
// delegations. No key is diverged.
// The golden holds the headers' rows, whose configuration
// (`c++config.h`) is the target's: an aarch64 one.
//@ requires: target-aarch64
//@ std: c++17
//@ args: -fclang-compat=19 -fkiln-written-ref-keys --gcc-toolchain=%{gcc_toolchain}
//@ written-refs: failed-deduction-reused-libstdcxx16.refs
#include <utility>

template<class T> struct opt {
  opt(T);
  opt &operator=(const opt &);
  template<class U = T>
  std::enable_if_t<std::conjunction_v<std::is_same<T, U>, std::is_integral<std::decay_t<U>>>,
                   opt &>
  operator=(U &&);
};
void a(opt<const char *> &r, const char *v) { r = v; }
void b(opt<const char *> &r, const char *v) { r = v; }

struct node;
void c(node *n) { std::pair<node *, node *> p(0, n); }
void d(node *n) { std::pair<node *, node *> p(0, n); }
