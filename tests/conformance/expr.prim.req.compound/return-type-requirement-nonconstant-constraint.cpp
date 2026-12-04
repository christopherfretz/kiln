// [expr.prim.req.compound]/1.3, [temp.constr.atomic]/3: evaluating the
// formed concept-id diagnoses a nonconstant constraint.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 13:31 error "substitution into constraint expression resulted in a non-constant expression"
//@ diag: 15:65 note "while checking the satisfaction of concept 'C<const int &>' requested here"
//@ diag: 17:16 note "in instantiation of variable template specialization 'valid<S>' requested here"
//@ diag: 13:31 note "non-constexpr function 'runtime' cannot be used in a constant expression"
//@ diag: 12:5 note "declared here"

int runtime();
template<class T> concept C = runtime() == 0;
struct S { static constexpr int k = 0; };
template<class T> constexpr bool valid = requires { { T::k } -> C; };

static_assert(!valid<S>);
