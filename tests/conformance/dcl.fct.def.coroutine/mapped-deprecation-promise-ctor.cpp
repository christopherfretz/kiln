// [dcl.fct.def.coroutine]/5: a deprecated constructor still initializes
// the promise from the coroutine parameters when its warning is an error.
//@ expect: compile-fail
//@ std: c++20
//@ args: -Werror=deprecated-declarations
//@ strict-diags
//@ diag: 24:6 error "'promise_type' is deprecated: argument constructor"
//@ diag: 15:7 note "'promise_type' has been explicitly marked deprecated here"

#include "Inputs/coro.h"

struct Task {
  struct promise_type {
    promise_type() = delete;
    [[deprecated("argument constructor")]] explicit promise_type(int) {}
    Task get_return_object() { return {}; }
    std::suspend_never initial_suspend() noexcept { return {}; }
    std::suspend_never final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};

Task run(int n) { co_return; }
