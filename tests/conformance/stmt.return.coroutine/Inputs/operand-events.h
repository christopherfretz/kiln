// [stmt.return.coroutine], [expr.yield], [expr.await]: a log of the events
// of a coroutine's operand, and `FORM`, which writes one coroutine as each
// kind of function, outside a template and instantiated.
#pragma once
#include <coroutine>
extern "C" int printf(const char*, ...);

char text[4096];
int length;
void put(char c) { text[length++] = c; }
void event(const char* what, int v = -1) {
  if (length) put(' ');
  while (*what) put(*what++);
  if (v >= 0) put(char('0' + v));
}
void show(const char* form, const char* shape) {
  put(0);
  printf("%s, %s: %s\n", form, shape, text);
  length = 0;
}

// The value is cleared by the destructor: a promise that reads a dead
// object prints 0.
struct From {
  int v;
  From(int v) : v(v) { event("From", v); }
  From(const From&) = delete;
  ~From() { event("~From", v); }
};
struct C {
  volatile int v;
  C(int v) : v(v) { event("C", v); }
  C(const From& f) : v(f.v) { event("C(From)", f.v); }
  C(const C& o) : v(o.v) { event("copy", v); }
  C(C&& o) : v(o.v) { event("move", v); o.v = 1; }
  ~C() { event("~C", v); v = 0; }
  const C& self() const { return *this; }
};
C with_default(int v, const C& d = C(5)) { return C(v + d.v - 5); }

struct Ready {
  bool await_ready() noexcept { event("ready"); return true; }
  void await_suspend(std::coroutine_handle<>) noexcept {}
  int await_resume() noexcept { event("resume"); return 3; }
};
struct Awaiter {
  int v;
  Awaiter(int v) : v(v) { event("Awaiter", v); }
  Awaiter(const Awaiter&) = delete;
  ~Awaiter() { event("~Awaiter", v); v = 0; }
  bool await_ready() noexcept { event("ready", v); return false; }
  bool await_suspend(std::coroutine_handle<>) noexcept { event("suspend", v); return false; }
  int await_resume() noexcept { event("resume", v); return v; }
};
struct Operand {
  int v;
  Operand(int v) : v(v) { event("Operand", v); }
  ~Operand() { event("~Operand", v); v = 0; }
};
Awaiter operator co_await(const Operand& o) { return Awaiter(o.v); }

struct Base {
  std::suspend_never initial_suspend() noexcept { return {}; }
  std::suspend_never final_suspend() noexcept { return {}; }
  void unhandled_exception() {}
};
// `P` is the parameter type of the promise's functions.
template <class P> struct Value {
  struct promise_type : Base {
    Value get_return_object() { return {}; }
    void return_value(P c) { event("return_value", c.v); }
  };
};
struct Int {
  struct promise_type : Base {
    Int get_return_object() { return {}; }
    void return_value(int v) { event("return_value", v); }
  };
};
template <class P> struct Yield {
  struct promise_type : Base {
    Yield get_return_object() { return {}; }
    Ready yield_value(P c) { event("yield_value", c.v); return {}; }
    void return_void() { event("return_void"); }
  };
};
template <class P> struct Transform {
  struct promise_type : Base {
    Transform get_return_object() { return {}; }
    Ready await_transform(P c) { event("await_transform", c.v); return {}; }
    void return_void() { event("return_void"); }
  };
};
struct Void {
  struct promise_type : Base {
    Void get_return_object() { return {}; }
    void return_void() { event("return_void"); }
  };
};
void use(const C& c) { event("use", c.v); }
struct Two { int a, b; };
void use(const Two& t) { event("use", t.a); event("and", t.b); }

// A coroutine of type `R` with the body `...`, in each shape. `T` is `A`: an
// alias outside a template, the template parameter inside.
#define FORM_T(name, A, R, ...)                                               \
  namespace name {                                                            \
  using T = A;                                                                \
  R plain() { __VA_ARGS__ }                                                   \
  template <class T> R function() { __VA_ARGS__ }                             \
  struct Plain { R member() { __VA_ARGS__ } };                                \
  template <class T> struct Class {                                           \
    R member() { __VA_ARGS__ }                                                \
    template <class U> R member_template() { __VA_ARGS__ }                    \
  };                                                                          \
  auto lambda = []() -> R { __VA_ARGS__ };                                    \
  auto generic = []<class T>(T*) -> R { __VA_ARGS__ };                        \
  template <class T> void nested() { [](auto) -> R { __VA_ARGS__ }(0); }      \
  template <class T> void nested_twice() {                                    \
    [](auto) { [](auto) -> R { __VA_ARGS__ }(0); }(0);                        \
  }                                                                           \
  void run() {                                                                \
    plain(); show(#name, "function");                                         \
    function<A>(); show(#name, "function template");                          \
    Plain().member(); show(#name, "member function");                         \
    Class<A>().member(); show(#name, "member of a class template");           \
    Class<A>().template member_template<int>(); show(#name, "member template"); \
    lambda(); show(#name, "lambda");                                          \
    generic((A*)nullptr); show(#name, "generic lambda");                      \
    nested<A>(); show(#name, "generic lambda in a template");                 \
    nested_twice<A>(); show(#name, "generic lambda in a generic lambda");     \
  }                                                                           \
  }
#define FORM(name, R, ...) FORM_T(name, int, R, __VA_ARGS__)
