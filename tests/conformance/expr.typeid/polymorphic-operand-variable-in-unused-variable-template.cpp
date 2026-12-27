// [expr.typeid]/3: the operand names a variable of polymorphic type.
// The use in a variable template initializer does not depend on T, so
// clang and kiln instantiate bn<int, 1> at the definition (WP-5674, WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression
//@ diag: 11:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 12:36 note "in instantiation of variable template specialization 'bn<int, 1>' requested here"
namespace std { class type_info { public: virtual ~type_info(); bool operator==(const type_info &) const; }; }
struct P { P(); P(int); virtual ~P(); };
template <class T, int N> P bn = T::nope;
template <class T> int v = (typeid(bn<int, 1>) == typeid(P));
