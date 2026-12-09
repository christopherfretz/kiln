// [dcl.fct.def.coroutine]/12 (WP-4863): under `-fno-sized-deallocation`, a
// promise-scope coroutine `operator delete` lookup still prefers the sized
// `(void*, size_t)` form over `(void*)`, whereas the global fallback respects
// `-fno-sized-deallocation` and calls unsized `::operator delete(void*)`
// (matching clang 19 and 22).
//@ expect: run
//@ std: c++20
//@ args: -fno-sized-deallocation
//@ stdout: promise_sized
//@ stdout: global_unsized
#include "Inputs/coro.h"

extern "C" void *malloc(decltype(sizeof 0));
extern "C" void free(void *);

using size_t = decltype(sizeof 0);

static bool trace_global = false;

void *operator new(size_t n) { return malloc(n ? n : 1); }
void operator delete(void *p) noexcept {
  if (trace_global) printf("global_unsized\n");
  free(p);
}
void operator delete(void *p, size_t) noexcept {
  if (trace_global) printf("global_sized\n");
  free(p);
}

struct BasePromise {
  std::suspend_never initial_suspend() noexcept { return {}; }
  std::suspend_never final_suspend() noexcept { return {}; }
  void return_void() {}
  void unhandled_exception() {}
};

struct PromiseBoth {
  struct promise_type : BasePromise {
    PromiseBoth get_return_object() { return {}; }
    static void operator delete(void *p) noexcept { printf("promise_unsized\n"); free(p); }
    static void operator delete(void *p, size_t) noexcept { printf("promise_sized\n"); free(p); }
  };
};
PromiseBoth co_promise() { co_return; }

struct PromiseGlobal {
  struct promise_type : BasePromise {
    PromiseGlobal get_return_object() { return {}; }
  };
};
PromiseGlobal co_global() { co_return; }

int main() {
  co_promise();
  trace_global = true;
  co_global();
  trace_global = false;
}
