// `co_await` operator ADL sets and plain `co_await` `REF_BUILTIN` rows
// (spec/ast.md §18.13.6, §18.13.7, WP-3790):
// - non-dependent plain `co_await` (no `operator co_await` applied) gets a
//   `REF_BUILTIN` entry (`how=builtin`) carrying the ADL set of the awaitable
//   after `await_transform` (if any), matching the token-less `operator-co-await`
//   row;
// - dependent `co_await` specializations that apply no `operator co_await` get
//   a `SPEC_BUILTIN` row (`how=builtin`) carrying the same post-`await_transform`
//   ADL set;
// - member `operator co_await` carries `how=member` with no ADL set;
// - non-member `operator co_await` carries `how=adl`/`how=both` with the
//   post-`await_transform` ADL set;
// - `co_yield` and initial/final suspend points have no main-table or
//   spec-table token entry (their `yield_value`, `initial_suspend`,
//   `final_suspend`, and implicit `operator co_await` selections live in the
//   token-less table).
//@ std: c++20
//@ written-refs: operators-coawait-adl.refs
namespace std {
template <class R, class... A> struct coroutine_traits {
  using promise_type = typename R::promise_type;
};
template <class P = void> struct coroutine_handle;
template <> struct coroutine_handle<void> {
  static coroutine_handle from_address(void *) noexcept { return {}; }
  void *address() const noexcept { return nullptr; }
};
template <class P> struct coroutine_handle : coroutine_handle<> {
  static coroutine_handle from_address(void *) noexcept { return {}; }
};
} // namespace std

struct Ready {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  void await_resume() const noexcept {}
};

namespace d {
struct Aw {};
struct PlainAw {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 1; }
};
} // namespace d

namespace x {
struct X {
  bool await_ready() const noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) const noexcept {}
  int await_resume() const noexcept { return 2; }
};
} // namespace x

namespace y {
struct Y {};
Ready operator co_await(Y);
} // namespace y

namespace m {
struct M {
  Ready operator co_await() const { return {}; }
};
} // namespace m

namespace g {
struct G {};
Ready operator co_await(G);
} // namespace g
using g::operator co_await;

struct task {
  struct promise_type {
    task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    x::X await_transform(d::Aw) { return {}; }
    y::Y await_transform(int) { return {}; }
    m::M await_transform(long) { return {}; }
    g::G await_transform(short) { return {}; }
    x::X yield_value(d::Aw) { return {}; }
    y::Y yield_value(int) { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};

struct plain_task {
  struct promise_type {
    plain_task get_return_object() { return {}; }
    Ready initial_suspend() noexcept { return {}; }
    Ready final_suspend() noexcept { return {}; }
    void return_void() {}
    void unhandled_exception() {}
  };
};

task direct_transformed() {
  co_await d::Aw{};
  co_await 1;
  co_await 1L;
  co_await short(1);
  co_yield d::Aw{};
  co_yield 1;
}

plain_task direct_plain() {
  co_await d::PlainAw{};
  co_await y::Y{};
  co_await m::M{};
  co_await g::G{};
}

template <class T> task cot(T t) { co_await t; }
template <class T> plain_task pcot(T t) { co_await t; }

task x2 = cot(d::Aw{});
task x3 = cot(1);
task x4 = cot(1L);
task x5 = cot(short(1));
plain_task p1 = pcot(d::PlainAw{});
plain_task p2 = pcot(y::Y{});
plain_task p3 = pcot(m::M{});
plain_task p4 = pcot(g::G{});
