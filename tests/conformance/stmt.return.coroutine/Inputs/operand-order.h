// The program of the `operand-order-*-run.cpp` tests ([class.temporary]/4):
// the temporaries of the operand of `co_return`, `co_yield` and `co_await`
// are destroyed after the promise's function, by value and by reference, and
// after conversions; in an instantiated coroutine as in the one beside it.
#include "operand-events.h"

FORM(return_by_value, Value<C>, co_return C(7);)
FORM(return_const_ref, Value<const C&>, co_return C(7);)
FORM(return_rvalue_ref, Value<C&&>, co_return C(7);)
FORM(return_converted_by_value, Value<C>, co_return From(7);)
FORM(return_converted_const_ref, Value<const C&>, co_return From(7);)
FORM(return_converted_rvalue_ref, Value<C&&>, co_return From(7);)
FORM(return_part_of_temporary, Int, co_return C(7).v;)
FORM(return_reference_into_temporary, Value<const C&>, co_return C(7).self();)
FORM(return_default_argument, Value<const C&>, co_return with_default(7);)
FORM(return_braced, Value<C>, co_return {7};)
FORM(return_braced_const_ref, Value<const C&>, co_return {7};)
FORM(return_braced_converted, Value<C>, co_return {From(7)};)
FORM(return_void_operand, Void, co_return use(C(7));)
FORM(yield_by_value, Yield<C>, co_yield C(7);)
FORM(yield_const_ref, Yield<const C&>, co_yield C(7);)
FORM(yield_rvalue_ref, Yield<C&&>, co_yield C(7);)
FORM(yield_converted_by_value, Yield<C>, co_yield From(7);)
FORM(yield_converted_const_ref, Yield<const C&>, co_yield From(7);)
FORM(yield_converted_rvalue_ref, Yield<C&&>, co_yield From(7);)
FORM(yield_in_operand, Yield<const C&>, use(Two{co_yield C(7), C(6).v});)
FORM(await_awaiter, Void, co_await Awaiter(7);)
FORM(await_operator, Void, co_await Operand(7);)
FORM(await_by_value, Transform<C>, co_await C(7);)
FORM(await_const_ref, Transform<const C&>, co_await C(7);)
FORM(await_rvalue_ref, Transform<C&&>, co_await C(7);)
FORM(await_converted_by_value, Transform<C>, co_await From(7);)
FORM(await_converted_const_ref, Transform<const C&>, co_await From(7);)
FORM(await_converted_rvalue_ref, Transform<C&&>, co_await From(7);)
FORM(await_initializer, Void, int v = co_await Awaiter(7); event("then", v);)
FORM(await_in_return, Void, co_return use(Two{co_await Awaiter(7), C(6).v});)

// Operands that depend on the template parameter.
FORM_T(return_dependent_argument, int, Value<C>, co_return C(T(7));)
FORM_T(return_dependent_by_value, C, Value<C>, co_return T(7);)
FORM_T(return_dependent_const_ref, C, Value<const C&>, co_return T(7);)
FORM_T(return_dependent_rvalue_ref, C, Value<C&&>, co_return T(7);)
FORM_T(return_dependent_converted, From, Value<C>, co_return T(7);)
FORM_T(yield_dependent, C, Yield<C>, co_yield T(7);)
FORM_T(yield_dependent_converted, From, Yield<const C&>, co_yield T(7);)
FORM_T(await_dependent, Awaiter, Void, co_await T(7);)

int main() {
  return_by_value::run();
  return_const_ref::run();
  return_rvalue_ref::run();
  return_converted_by_value::run();
  return_converted_const_ref::run();
  return_converted_rvalue_ref::run();
  return_part_of_temporary::run();
  return_reference_into_temporary::run();
  return_default_argument::run();
  return_braced::run();
  return_braced_const_ref::run();
  return_braced_converted::run();
  return_void_operand::run();
  yield_by_value::run();
  yield_const_ref::run();
  yield_rvalue_ref::run();
  yield_converted_by_value::run();
  yield_converted_const_ref::run();
  yield_converted_rvalue_ref::run();
  yield_in_operand::run();
  await_awaiter::run();
  await_operator::run();
  await_by_value::run();
  await_const_ref::run();
  await_rvalue_ref::run();
  await_converted_by_value::run();
  await_converted_const_ref::run();
  await_converted_rvalue_ref::run();
  await_initializer::run();
  await_in_return::run();
  return_dependent_argument::run();
  return_dependent_by_value::run();
  return_dependent_const_ref::run();
  return_dependent_rvalue_ref::run();
  return_dependent_converted::run();
  yield_dependent::run();
  yield_dependent_converted::run();
  await_dependent::run();
}
