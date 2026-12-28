// [dcl.fct.def.coroutine], [expr.await], [support.srcloc.cons],
// spec/ast.md §5.8 "Position" (WP-5556): the default arguments of the promise's
// and the awaiter's functions that a coroutine calls implicitly have the
// position of the co_await, co_yield, co_return or body, and of the last
// token of the macro invocation around it.
//@ expect: run
//@ std: c++20
//@ stdout: get_return_object 56:6
//@ stdout: initial_suspend 56:6
//@ stdout: await 56:30
//@ stdout: resume 56:58
//@ stdout: yield 56:87
//@ stdout: return_void 56:100
//@ stdout: final_suspend 56:6
//@ stdout: get_return_object 57:6
//@ stdout: initial_suspend 57:6
//@ stdout: m_await 57:45
//@ stdout: m_await2 59:4
//@ stdout: m_aw 59:27
//@ stdout: m_aw_nl 60:5
//@ stdout: m_resume 60:43
//@ stdout: m_resume2 60:73
//@ stdout: m_yield 61:35
//@ stdout: m_yl 62:2
//@ stdout: return_void 62:11
//@ stdout: final_suspend 57:6
//@ stdout: get_return_object 64:15
//@ stdout: initial_suspend 64:15
//@ stdout: return_void 64:15
//@ stdout: final_suspend 64:15
#include <cstdio>
#include <cstring>
#include <source_location>
struct P { unsigned l, c; const char *f; };
constexpr P from(std::source_location s) { return {s.line(), s.column(), s.file_name()}; }
constexpr P pos(unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) { return {l, c, f}; }
void show(const char *n, P p) { std::printf("%s %u:%u\n", n, p.l, p.c); }
#include <coroutine>
#define ID(...) __VA_ARGS__
#define AW(x) co_await x
#define YL(x) co_yield x
#define RT() co_return
struct Aw { P p; bool await_ready() { return true; } void await_suspend(std::coroutine_handle<>) {} P await_resume(P q = pos()) { return p; } };
struct Aw2 { bool await_ready() { return true; } void await_suspend(std::coroutine_handle<>) {} P await_resume(unsigned l = __builtin_LINE(), unsigned c = __builtin_COLUMN(), const char *f = __builtin_FILE()) { return {l, c, f}; } };
struct Op { Aw operator co_await() const { return Aw{pos()}; } };
struct Task { struct promise_type {
  Task get_return_object(P p = pos()) { show("get_return_object", p); return {}; }
  std::suspend_never initial_suspend(std::source_location s = std::source_location::current()) { show("initial_suspend", from(s)); return {}; }
  std::suspend_never final_suspend(std::source_location s = std::source_location::current()) noexcept { show("final_suspend", from(s)); return {}; }
  void return_void(P p = pos()) { show("return_void", p); }
  void unhandled_exception() {}
  Aw await_transform(int, std::source_location s = std::source_location::current()) { return Aw{from(s)}; }
  Aw2 await_transform(char, int = 0) { return {}; }
  Aw yield_value(int, P p = pos()) { return Aw{p}; }
}; };
Task plain() { show("await", co_await 1); show("resume", co_await 'c'); show("yield", co_yield 1); co_return; }
Task mac() { show("m_await", ID( co_await 1 )); show("m_await2", ID(
   co_await ID( 1 )
   )); show("m_aw", AW( 1 )); show("m_aw_nl", AW(
  1 )); show("m_resume", ID( co_await 'c' )); show("m_resume2", AW( 'c' ));
  show("m_yield", ID( co_yield 1  )); show("m_yl", YL( 1
 )); RT(  ); }
#define BODY(n) Task n() { co_return; }
BODY( macbody )
int main() { plain(); mac(); macbody(); }
