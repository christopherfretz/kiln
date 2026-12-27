//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 17:44 error "static assertion failed due to requirement '1 < 0'"
//@ diag: 18:45 note "in instantiation of template class 'Bad<1>' requested here"
//@ diag: 21:9 note "in instantiation of function template specialization 'elements<1, 2, 3>' requested here"
//@ diag: 17:44 error "static assertion failed due to requirement '4 < 0'"
//@ diag: 19:69 note "in instantiation of template class 'Bad<4>' requested here"
//@ diag: 22:9 note "in instantiation of function template specialization 'initial<4, 5, 6>' requested here"
//@ diag: 17:44 error "static assertion failed due to requirement '7 < 0'"
//@ diag: 20:48 note "in instantiation of template class 'Bad<7>' requested here"
//@ diag: 23:9 note "in instantiation of function template specialization 'left<7, 8, 9>' requested here"
//@ skip(clang): clang 19 and 22 substitute the elements of a right fold from the last to the first, and all of them after an error
// WP-5674: a right fold substitutes its initial operand, then the elements from
// the first to the last, and stops at the first error, as before
// (docs/status/deviations.md).
template<int N> struct Bad { static_assert(N < 0); static constexpr int n = N; };
template<int... N> int elements() { return (Bad<N>::n + ...); }
template<int I, int... N> int initial() { return (Bad<N>::n + ... + Bad<I>::n); }
template<int I, int... N> int left() { return (Bad<I>::n + ... + Bad<N>::n); }
int a = elements<1, 2, 3>();
int b = initial<4, 5, 6>();
int c = left<7, 8, 9>();
