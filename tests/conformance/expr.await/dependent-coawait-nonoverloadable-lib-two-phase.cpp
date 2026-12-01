// [temp.dep.candidate]/1, [expr.await]/3.3, [expr.yield]/1: dependent
// `co_await` and `co_yield` in namespace-scope, non-dependent-promise,
// no-`await_transform`, and nested coroutine templates must not find a late
// non-ADL `operator co_await` declared after the template (WP-3805 / WP-3842).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 49:47 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 62:8 note "in instantiation of function template specialization 'lib::aw<int>' requested here"
//@ diag: 58:5 note "'operator co_await' should be declared prior to the call site or in the global namespace"
//@ diag: 50:47 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 63:8 note "in instantiation of function template specialization 'lib::yl<int>' requested here"
//@ diag: 58:5 note "'operator co_await' should be declared prior to the call site or in the global namespace"
//@ diag: 51:53 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 64:8 note "in instantiation of function template specialization 'lib::nd_aw<int>' requested here"
//@ diag: 58:5 note "'operator co_await' should be declared prior to the call site or in the global namespace"
//@ diag: 52:53 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 65:8 note "in instantiation of function template specialization 'lib::nd_yl<int>' requested here"
//@ diag: 58:5 note "'operator co_await' should be declared prior to the call site or in the global namespace"
//@ diag: 53:61 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 66:8 note "in instantiation of function template specialization 'lib::nt_aw<Aw>' requested here"
//@ diag: 58:5 note "'operator co_await' should be declared prior to the call site or in the global namespace"
//@ diag: 55:59 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 68:5 note "in instantiation of function template specialization 'lib::Box<int>::nested_aw<int>' requested here"
//@ diag: 58:5 note "'operator co_await' should be declared prior to the call site or in the global namespace"
//@ diag: 56:59 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 69:5 note "in instantiation of function template specialization 'lib::Box<int>::nested_yl<int>' requested here"
//@ diag: 58:5 note "'operator co_await' should be declared prior to the call site or in the global namespace"
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle { static coroutine_handle from_address(void *) noexcept; void *address() const noexcept; template <class Q> coroutine_handle(coroutine_handle<Q>) noexcept; coroutine_handle() noexcept; };
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept; void *address() const noexcept; template <class Q> coroutine_handle(coroutine_handle<Q>) noexcept; coroutine_handle() noexcept; };
}
struct Never { bool await_ready() noexcept; void await_suspend(std::coroutine_handle<>) noexcept; void await_resume() noexcept; };
struct Aw  { bool await_ready() noexcept; void await_suspend(std::coroutine_handle<>) noexcept; int await_resume() noexcept; };
struct Aw2 { bool await_ready() noexcept; void await_suspend(std::coroutine_handle<>) noexcept; int await_resume() noexcept; };
template <class T> struct Task { struct promise_type { Task get_return_object(); Never initial_suspend() noexcept; Never final_suspend() noexcept; void return_void(); void unhandled_exception(); Aw await_transform(int*); Aw yield_value(int); }; };
struct NonDepTask {
  struct promise_type {
    NonDepTask get_return_object(); Never initial_suspend() noexcept; Never final_suspend() noexcept; void return_void(); void unhandled_exception();
    template <class U> Aw await_transform(U);
    Aw yield_value(int);
  };
};
template <class T> struct NoTransformTask {
  struct promise_type { NoTransformTask get_return_object(); Never initial_suspend() noexcept; Never final_suspend() noexcept; void return_void(); void unhandled_exception(); };
};
namespace lib {
template <class T> Task<T> aw(T* p) { int r = co_await p; (void)r; }
template <class T> Task<T> yl(T)    { int r = co_yield 0; (void)r; }
template <class T> NonDepTask nd_aw(T* p) { int r = co_await p; (void)r; }
template <class T> NonDepTask nd_yl(T x)  { int r = co_yield x; (void)r; }
template <class T> NoTransformTask<T> nt_aw(T* p) { int r = co_await *p; (void)r; }
template <class T> struct Box {
  template <class U> NonDepTask nested_aw(U* p) { int r = co_await p; (void)r; }
  template <class U> NonDepTask nested_yl(U x)  { int r = co_yield x; (void)r; }
};
Aw2 operator co_await(Aw);  // after the templates
}
void use() {
  int x = 0; Aw a{};
  lib::aw(&x);
  lib::yl(0);
  lib::nd_aw(&x);
  lib::nd_yl(0);
  lib::nt_aw(&a);
  lib::Box<int> b;
  b.nested_aw(&x);
  b.nested_yl(0);
}
