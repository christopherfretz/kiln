// [stmt.return.coroutine]/2, [class.temporary]/4: other operands of
// `co_return` whose temporaries live until the promise's `return_value` has
// returned, in an instantiated coroutine as outside a template: conditional
// and comma expressions, arguments of a call, aggregates, a conversion
// function, an operand with a `co_await`, and a `return_value` that throws.
//@ expect: run
//@ std: c++20
//@ stdout-file: Inputs/operand-forms.txt
#include "Inputs/operand-events.h"

consteval int square(int x) { return x * x; }
struct Aggregate { C a; C b; };
struct Convertible {
  int v;
  Convertible(int v) : v(v) { event("Convertible", v); }
  ~Convertible() { event("~Convertible", v); v = 0; }
  operator C() const { event("operator C"); return C(v); }
};
template <class P> struct Throws {
  struct promise_type : Base {
    Throws get_return_object() { return {}; }
    void return_value(P c) { event("return_value", c.v); throw 1; }
    void unhandled_exception() { event("unhandled_exception"); }
  };
};
template <class T> struct Forwarding {
  struct promise_type : Base {
    Forwarding get_return_object() { return {}; }
    template <class U> void return_value(U&& u) { event("return_value", u.v); }
  };
};
struct Pair {
  struct promise_type : Base {
    Pair get_return_object() { return {}; }
    void return_value(const Aggregate& a) { event("return_value", a.a.v); event("and", a.b.v); }
  };
};
bool yes = true;
int read(const C& c) { return c.v; }
C take(C c) { return C(c.v); }

FORM(conditional, Value<C>, co_return yes ? C(7) : C(8);)
FORM(conditional_ref, Value<const C&>, co_return yes ? C(7) : C(8);)
FORM(comma, Value<C>, co_return C(3), C(7);)
FORM(comma_void, Void, co_return C(3), use(C(7));)
FORM(cast_void, Void, co_return (void)C(7);)
FORM(call_argument, Value<C>, co_return take(C(7));)
FORM(reference_argument, Int, co_return read(C(7));)
FORM(lambda_operand, Int, co_return [c = C(7)] { return c.v; }();)
FORM(lambda_body, Int, co_return [] { return C(7).v; }();)
FORM(immediate_argument, Value<C>, co_return C(square(2));)
FORM(aggregate, Pair, co_return Aggregate{C(1), C(2)};)
FORM(aggregate_braced, Pair, co_return {C(1), C(2)};)
FORM(conversion_function, Value<C>, co_return Convertible(7);)
FORM(conversion_function_const_ref, Value<const C&>, co_return Convertible(7);)
FORM(throwing_by_value, Throws<C>, co_return C(7);)
FORM(throwing_const_ref, Throws<const C&>, co_return C(7);)
FORM(throwing_rvalue_ref, Throws<C&&>, co_return C(7);)
FORM(throwing_converted, Throws<const C&>, co_return From(7);)
FORM(forwarding_reference, Forwarding<int>, co_return C(7);)
FORM(forwarding_reference_other_type, Forwarding<int>, co_return From(7);)
FORM(await_operand, Int, co_return co_await Awaiter(7);)
FORM(await_operand_mixed, Int, co_return C(co_await Awaiter(7)).v;)
FORM(local_move, Value<C>, C c(7); co_return c;)
FORM(two_returns, Value<C>, if (yes) co_return C(7); co_return C(8);)
FORM(loop, Value<C>, for (int i = 0;; ++i) { C k(i); if (i == 1) co_return C(k.v + 6); })
FORM(in_try, Value<C>, C g(1); try { co_return C(7); } catch (...) { co_return C(9); })
FORM(logical, Int, co_return C(7).v && C(8).v;)

int main() {
  conditional::run();
  conditional_ref::run();
  comma::run();
  comma_void::run();
  cast_void::run();
  call_argument::run();
  reference_argument::run();
  lambda_operand::run();
  lambda_body::run();
  immediate_argument::run();
  aggregate::run();
  aggregate_braced::run();
  conversion_function::run();
  conversion_function_const_ref::run();
  throwing_by_value::run();
  throwing_const_ref::run();
  throwing_rvalue_ref::run();
  throwing_converted::run();
  forwarding_reference::run();
  forwarding_reference_other_type::run();
  await_operand::run();
  await_operand_mixed::run();
  local_move::run();
  two_returns::run();
  loop::run();
  in_try::run();
  logical::run();
}
