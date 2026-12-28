// WP-5584 [GNU] `__builtin_constant_p` in an initializer that is not constant
// (each reads `cd`): the fold answers 0 where codegen would ask the optimizer.
//@ expect: run
//@ std: c++20
//@ args: -O2 -w
//@ xfail(kiln): WP-5584 known difference (docs/status/deviations.md): the fold answers 0, the optimizer would answer 1
//@ stdout: choose_unselected_call 2.5 2 2
//@ stdout: generic_unselected_call 2.5 2 2
//@ stdout: const_callee_deref 2.5 2 2
//@ stdout: const_callee_address 2.5 2 2
//@ stdout: const_callee_plus 2.5 2 2
//@ stdout: const_callee_extension 2.5 2 2
//@ stdout: const_callee_generic 2.5 2 2
//@ stdout: const_callee_choose 2.5 2 2
//@ stdout: const_callee_member_pointer 2.5 2 2
//@ stdout: std_move 2.5 2 2
//@ stdout: const_callee_template_argument 2.5 2 2
extern "C" int printf(const char *, ...);
namespace std {
template <class T> constexpr T &&move(T &t) noexcept { return static_cast<T &&>(t); }
}
inline int lt(int x) { return x + 1; }
__attribute__((const)) inline int cf(int x) { return x + 1; }
struct M { int k; __attribute__((const)) int member(int x) const { return x; } };
const double cd = 1.5;
#define BODY(name, X) \
  static double d = cd + __builtin_constant_p(X); \
  static int i = (int)cd + __builtin_constant_p(X); \
  const int c = (int)cd + __builtin_constant_p(X); \
  printf(#name " %g %d %d\n", d, i, c);
#define CELL(name, X) \
  static inline __attribute__((always_inline)) void name(int k) { BODY(name, X) }
CELL(choose_unselected_call, __builtin_choose_expr(1, k, lt(k)))
CELL(generic_unselected_call, _Generic(k, int: k, default: lt(k)))
CELL(const_callee_deref, (*cf)(k))
CELL(const_callee_address, (&cf)(k))
CELL(const_callee_plus, (+cf)(k))
CELL(const_callee_extension, (__extension__ cf)(k))
CELL(const_callee_generic, _Generic(k, int: cf, default: lt)(k))
CELL(const_callee_choose, __builtin_choose_expr(1, cf, lt)(k))
CELL(const_callee_member_pointer, (M{k}.*&M::member)(k))
CELL(std_move, std::move(k))
template <int (*F)(int)>
static inline __attribute__((always_inline)) void const_callee_template_argument(int k) {
  BODY(const_callee_template_argument, F(k))
}
int main() {
  choose_unselected_call(5);
  generic_unselected_call(5);
  const_callee_deref(5);
  const_callee_address(5);
  const_callee_plus(5);
  const_callee_extension(5);
  const_callee_generic(5);
  const_callee_choose(5);
  const_callee_member_pointer(5);
  std_move(5);
  const_callee_template_argument<cf>(5);
}
