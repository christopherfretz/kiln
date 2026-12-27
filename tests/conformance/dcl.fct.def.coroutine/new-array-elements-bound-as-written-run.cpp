// [dcl.init.aggr]/7, [expr.new]/20: `new T[n]{a, co_await x}` with as many
// elements as written: the array is destroyed once, by `delete[]`, whether
// the awaiter was ready or the coroutine was resumed; destroyed while it is
// suspended, the coroutine destroys the first element (WP-5995). The promise
// makes object 1.
//@ expect: run
//@ std: c++20
//@ skip(clang): destroys the elements of new T[n] twice
//@ stdout: awaiter: +1+2+3-3-2~-1| +1+2~+3-3-2-1| +1+2~-2-1|
//@ stdout: temporary: +1+2+3-3-2~-1| +1+2~+3-3-2-1| +1+2~-2-1|
//@ stdout: rows: +1+2+3+4+5-5-4-3-2~-1| +1+2+3+4~+5-5-4-3-2-1| +1+2+3+4~-4-3-2-1|
extern "C" int printf(const char*, ...);
namespace std {
template <class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> {
  void* p = nullptr;
  static coroutine_handle from_address(void* a) { coroutine_handle h; h.p = a; return h; }
  void* address() const { return p; }
  void destroy() const { __builtin_coro_destroy(p); }
};
template <class P> struct coroutine_handle : coroutine_handle<> {
  static coroutine_handle from_address(void* a) { coroutine_handle h; h.p = a; return h; }
  static coroutine_handle from_promise(P& r) {
    return from_address(__builtin_coro_promise(&r, alignof(P), true));
  }
};
}
int next;
struct M {
  int id;
  M() : id(++next) { printf("+%d", id); }
  M(const M&) : id(++next) { printf("+%d", id); }
  ~M() { printf("-%d", id); }
};
struct Y { M a; };
struct Tmp { ~Tmp() {} };
Y mk(const Tmp& = Tmp()) { return Y{}; }
int two = 2;
struct Never {
  bool await_ready() noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) noexcept {}
  void await_resume() noexcept {}
};
struct Always : Never { bool await_ready() noexcept { return false; } };
struct Aw {
  bool ready;
  bool await_ready() { return ready; }
  void await_suspend(std::coroutine_handle<>) {}
  M await_resume() { return M{}; }
};
struct Co {
  struct promise_type {
    M m;
    Co get_return_object() { return {std::coroutine_handle<promise_type>::from_promise(*this)}; }
    Never initial_suspend() { return {}; }
    Always final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
  std::coroutine_handle<promise_type> h;
};
Co awaiter(bool ready) { Y* p = new Y[two]{Y{}, {co_await Aw{ready}}}; delete[] p; co_return; }
Co temporary(bool ready) { Y* p = new Y[two]{mk(), {co_await Aw{ready}}}; delete[] p; co_return; }
Co rows(bool ready) { delete[] new Y[two][2]{{mk(), Y{}}, {Y{}, {co_await Aw{ready}}}}; co_return; }
// `~` stands where `go` has returned: the awaiter was ready; the coroutine
// is resumed; it is destroyed while suspended.
void run(const char* name, Co (*go)(bool)) {
  printf("%s: ", name);
  for (int i = 0; i < 3; ++i) {
    next = 0;
    Co c = go(i == 0);
    printf("~");
    if (i == 1) __builtin_coro_resume(c.h.address());
    c.h.destroy();
    printf(i == 2 ? "|\n" : "| ");
  }
}
int main() {
  run("awaiter", awaiter);
  run("temporary", temporary);
  run("rows", rows);
}
