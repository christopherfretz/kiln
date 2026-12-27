// WP-5909: what `__builtin_constant_p` finds in the statements of a statement
// expression: the operand of a `return`, a computed `goto`, a condition, a
// condition variable, a `try` block. A range-based `for` and a `co_return`
// always count (clang), a variable declared here but defined elsewhere does not.
//@ expect: run
//@ std: c++20
//@ args: -O1 -Wno-everything
//@ stdout: 1111 00000000 0 0
extern "C" int printf(const char *, ...);
namespace std {
template <class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle {
  static coroutine_handle from_address(void *) noexcept { return {}; }
};
} // namespace std
struct Never {
  bool await_ready() noexcept { return true; }
  template <class T> void await_suspend(T) noexcept {}
  void await_resume() noexcept {}
};
struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    Never initial_suspend() { return {}; }
    Never final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};
int calls;
int call() { return ++calls; }
struct Destroyed { ~Destroyed() { ++calls; } int v; };
#define ASK(name, ...)                                                         \
  static inline __attribute__((always_inline)) int name(int a) {               \
    return __builtin_constant_p(__VA_ARGS__);                                  \
  }
ASK(returned, ({ if (a > 5) return a; a; }))
ASK(jump, ({ void *p = &&l; if (a > 5) goto *p; l: ; a; }))
ASK(variable, ({ switch (int q = a) { default: ; } while (int q = a > 5) ; a; }))
ASK(elsewhere, ({ extern Destroyed d; a; }))

ASK(range, ({ int q[2] = {1, 2}; for (int i : q) ; a; }))
ASK(return_call, ({ if (a > 5) return call(); a; }))
ASK(jump_call, ({ void *p = &&l; if (a > 5) goto *(call(), p); l: ; a; }))
ASK(if_call, ({ if (call()) ; a; }))
ASK(switch_call, ({ switch (call()) { default: ; } a; }))
ASK(switch_variable, ({ switch (int q = call()) { default: ; } a; }))
ASK(while_call, ({ while (call() > 99) ; a; }))
ASK(try_call, ({ try { call(); } catch (...) { } a; }))
int in_coroutine = 7;
Task coroutine(int a) {
  in_coroutine = __builtin_constant_p(({ if (a > 5) co_return; a; }));
  co_return;
}
int main() {
  coroutine(3);
  printf("%d%d%d%d ", returned(3), jump(3), variable(3), elsewhere(3));
  printf("%d%d%d%d%d%d%d%d ", range(3), return_call(3), jump_call(3), if_call(3),
         switch_call(3), switch_variable(3), while_call(3), try_call(3));
  printf("%d %d\n", in_coroutine, calls);
}
