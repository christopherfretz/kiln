// WP-5133 odr-use matrix, M08 (clean twin): [stmt.ranged], [dcl.struct.bind], [dcl.fct.def.coroutine], the cleanup attribute: functions a protocol selects with no name of their own.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m08-protocols-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
#include <coroutine>
struct R { int *begin(); int *end(); };
struct Task {
  struct promise_type {
    Task get_return_object();
    std::suspend_never initial_suspend();
    std::suspend_never final_suspend() noexcept;
    void return_void();
    void unhandled_exception();
  };
};
template <class T> int rf(T &t) {
  int s = 0;
  for (int x : t) s += x;
  return s;
}
template <class T> Task coro(T) { co_return; }
