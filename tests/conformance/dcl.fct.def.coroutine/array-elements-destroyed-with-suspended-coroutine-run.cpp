// [dcl.fct.def.coroutine]/11, [dcl.init.aggr]/7: a coroutine destroyed while
// a later element of a braced array is suspended destroys the elements
// initialized so far, once each (WP-5995). The promise makes object 1.
//@ expect: run
//@ std: c++20
//@ stdout: Y{Y{}}: +1+2~-2-1| +1+2+3-3-2~-1|
//@ stdout: Y{(mk())}: +1+2~-2-1| +1+2+3-3-2~-1|
//@ stdout: mk(): +1+2~-2-1| +1+2+3-3-2~-1|
//@ stdout: new: +1+2~-2-1| +1+2+3-3-2~-1|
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
Y mk() { return Y{}; }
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
Co braces(bool k) { Y a[2] = {Y{Y{}}, {co_await Aw{!k}}}; co_return; }
Co parens(bool k) { Y a[2] = {Y{(mk())}, {co_await Aw{!k}}}; co_return; }
Co call(bool k) { Y a[2] = {mk(), {co_await Aw{!k}}}; co_return; }
Co heap(bool k) { delete[] new Y[2]{Y{Y{}}, {co_await Aw{!k}}}; co_return; }
// `~` stands where the coroutine is destroyed: suspended in the second
// element, then after the array has completed.
void run(const char* name, Co (*p)(bool)) {
  printf("%s: ", name);
  next = 0;
  Co c = p(true);
  printf("~");
  c.h.destroy();
  printf("| ");
  next = 0;
  c = p(false);
  printf("~");
  c.h.destroy();
  printf("|\n");
}
int main() {
  run("Y{Y{}}", braces);
  run("Y{(mk())}", parens);
  run("mk()", call);
  run("new", heap);
}
