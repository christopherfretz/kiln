//@ expect: run
//@ std: c++20
//@ skip(gcc): g++ defines the variables that the operands name before those of the awaiter's functions
// WP-5674: the variables of a co_await expression in a template: what the
// operand names, its conversions, the awaiter's functions, and only then the
// next operand of the enclosing expression, as with clang 22 and 19. The order
// is unspecified ([basic.start.dynamic]/1), but programs see it.
#include <coroutine>
extern "C" int printf(const char *, ...);
inline int order[100], count, result;
template<int N> struct S { int id; S() : id(N) { order[count++] = N; } };
template<class T> T v = T();
#define V(N) v<S<N>>.id
#define L(N) v<S<N + sizeof(T) - 4>>.id
template<int N, class T> struct Awaiter {
  int a;
  bool await_ready() { return L(N); }
  void await_suspend(std::coroutine_handle<>) { a += L(N + 1); }
  int await_resume() { return L(N + 2) + a; }
};
template<int N, class T> struct ToInt { int a; operator int() const { return L(N) + a; } };
template<int N, class T> struct Awaitable { int a; Awaiter<N + 1, T> operator co_await() { return {a + L(N)}; } };
struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    std::suspend_never initial_suspend() { return {}; }
    std::suspend_never final_suspend() noexcept { return {}; }
    void return_value(int x) { result += x; }
    void unhandled_exception() {}
  };
};
template<class U> Task awaiter() { co_return co_await Awaiter<2, int>{V(1)} + V(5); }
template<class U> Task converted() { co_return V(6) + co_await Awaiter<9, int>{ToInt<8, int>{V(7)}} + V(12); }
template<class U> Task awaitable() { co_return co_await Awaitable<14, int>{V(13)} + ToInt<19, int>{V(18)}; }
int main() {
  awaiter<int>(), converted<int>(), awaitable<int>();
  for (int i = 0; i < count; ++i)
    if (order[i] != i + 1) return printf("%d is number %d\n", order[i], i), 1;
  return count != 19 ? 2 : result != (4 + 1 + 5) + (6 + 11 + 8 + 7 + 12) + (17 + 13 + 14 + 19 + 18) ? 3 : 0;
}
