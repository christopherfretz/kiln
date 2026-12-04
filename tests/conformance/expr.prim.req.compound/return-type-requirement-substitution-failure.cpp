// [expr.prim.req.general]/5: a failed substitution in the type-constraint
// makes the compound requirement unsatisfied.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 16:20 error "no matching function for call to 'f'"
//@ diag: 14:5 note "candidate template ignored: constraints not satisfied [with T = S]"
//@ diag: 13:68 note "because 'Same<expr-type, typename T::Missing>' would be invalid: no type named 'Missing' in 'S'"

template<class A, class B> concept Same = __is_same(A, B);
struct S { static constexpr int k = 0; };

template<class T> requires requires { { T::k } -> Same<typename T::Missing>; }
int f();

int use() { return f<S>(); }
