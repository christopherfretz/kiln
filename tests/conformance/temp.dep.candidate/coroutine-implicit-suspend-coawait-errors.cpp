// [dcl.fct.def.coroutine]/5, [temp.dep.candidate]/1: the implicit `co_await`
// on `promise.initial_suspend()` and `promise.final_suspend()` in a coroutine
// template uses the template definition's ordinary lookup plus ADL at the point
// of instantiation, never a late non-ADL `operator co_await` declared after the
// template (WP-3888).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 29:32 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 34:8 note "in instantiation of function template specialization 'lib::f1<Tok>' requested here"
//@ diag: 31:7 note "'operator co_await' should be declared prior to the call site or in the global namespace"
//@ diag: 30:33 error "call to function 'operator co_await' that is neither visible in the template definition nor found by argument-dependent lookup"
//@ diag: 35:8 note "in instantiation of function template specialization 'lib::f2<Tok>' requested here"
//@ diag: 31:7 note "'operator co_await' should be declared prior to the call site or in the global namespace"
namespace std {
template <class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle { static coroutine_handle from_address(void *) noexcept; void *address() const noexcept; template <class Q> coroutine_handle(coroutine_handle<Q>) noexcept; coroutine_handle() noexcept; };
template <> struct coroutine_handle<void> { static coroutine_handle from_address(void *) noexcept; void *address() const noexcept; template <class Q> coroutine_handle(coroutine_handle<Q>) noexcept; coroutine_handle() noexcept; };
}
struct Never { bool await_ready() noexcept; void await_suspend(std::coroutine_handle<>) noexcept; void await_resume() noexcept; };
struct Tok {};
template <class T> struct TaskInit {
  struct promise_type { TaskInit get_return_object(); T initial_suspend() noexcept; Never final_suspend() noexcept; void return_void(); void unhandled_exception(); };
};
template <class T> struct TaskFinal {
  struct promise_type { TaskFinal get_return_object(); Never initial_suspend() noexcept; T final_suspend() noexcept; void return_void(); void unhandled_exception(); };
};
namespace lib {
template <class T> TaskInit<T> f1(T) { co_return; }
template <class T> TaskFinal<T> f2(T) { co_return; }
Never operator co_await(Tok) noexcept;
}
void use() {
  lib::f1(Tok{});
  lib::f2(Tok{});
}
