// [except.spec]/13, [expr.unary.noexcept], [expr.prim.req.compound]: an
// uninstantiated template or concept whose non-dependent `noexcept(...)`
// operand or compound `{ ... } noexcept` requirement names a complete
// non-dependent class with an ill-formed deferred implicit constructor
// exception specification diagnoses eagerly without instantiation (matching
// clang 19 and 22), whether written-reference keys are enabled or not.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 18:16 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 20:19 note "in instantiation of exception specification for 'Z' requested here"
//@ diag: 21 note "in evaluation of exception specification for 'X::X' needed here"
//@ diag: 18:16 error "type 'long' cannot be used prior to '::' because it has no members"
//@ diag: 22:20 note "in instantiation of exception specification for 'Z' requested here"
//@ diag: 23 note "in evaluation of exception specification for 'Y::Y' needed here"
template <class T>
struct Z {
  Z() noexcept(T::value);
};
struct X { Z<int> z; };
template <class T> bool f() { return noexcept(X()); }
struct Y { Z<long> z; };
template <class T> concept C = requires { { Y() } noexcept; };
