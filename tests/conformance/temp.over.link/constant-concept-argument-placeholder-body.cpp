// A constant argument of a placeholder's type-constraint whose evaluation
// needs a function template with an error in its body: the error is reported
// once, and the argument is no constant expression, as in clang 19 and 22
// (WP-6030). Not strict-diags: kiln adds "subexpression not valid in a
// constant expression" to the second error.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 12:49 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 14:3 note "in instantiation of function template specialization 'bad<int>' requested here"
//@ diag: 14:3 error "non-type template argument is not a constant expression"
template <class T, int N> concept C = sizeof(T) >= N;
template <class T> constexpr int bad() { return T::none; }

C<bad<int>()> auto body = 1;
