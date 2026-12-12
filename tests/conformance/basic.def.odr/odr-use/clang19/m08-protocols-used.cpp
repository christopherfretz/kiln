// WP-5133 odr-use matrix, M08 (used twin): [stmt.ranged], [dcl.struct.bind], [dcl.fct.def.coroutine], the cleanup attribute: functions a protocol selects with no name of their own.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m08-protocols-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
#include <coroutine>
#include <utility>
struct R { int *begin(); int *end(); };
namespace q {
struct Q {};
int *begin(Q &);
int *end(Q &);
}
struct TB {
  template <int I> int get() const { return I; }
};
template <> struct std::tuple_size<TB> : std::integral_constant<std::size_t, 2> {};
template <std::size_t I> struct std::tuple_element<I, TB> { using type = int; };
struct Task {
  struct promise_type {
    Task get_return_object();
    std::suspend_never initial_suspend();
    std::suspend_never final_suspend() noexcept;
    void return_void();
    void unhandled_exception();
  };
};
Task co() { co_return; }
void cl(int *);
int user(R &r, q::Q &qq) {
  int s = 0;
  for (int x : r) s += x;
  for (int x : qq) s += x;
  auto [a, b] = TB{};
  int c __attribute__((cleanup(cl))) = 0;
  return s + a + b + c;
}
