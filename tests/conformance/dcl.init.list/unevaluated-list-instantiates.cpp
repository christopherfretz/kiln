// [expr.const]/21-22, [temp.inst]/5, /8: what is needed for constant
// evaluation in a braced-init-list is instantiated whether or not the list
// narrows, also in an unevaluated operand and in a template definition
// (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 30:54 error "static assertion failed due to requirement '1 < 0'"
//@ diag: 40:14 note "in instantiation of function template specialization 'bad<1>' requested here"
//@ diag: 30:54 error "static assertion failed due to requirement '2 < 0'"
//@ diag: 41:14 note "in instantiation of function template specialization 'bad<2>' requested here"
//@ diag: 30:54 error "static assertion failed due to requirement '3 < 0'"
//@ diag: 42:12 note "in instantiation of function template specialization 'bad<3>' requested here"
//@ diag: 32:43 error "static assertion failed due to requirement '4 < 0'"
//@ diag: 33:37 note "in instantiation of template class 'B<4>' requested here"
//@ diag: 43:14 note "in instantiation of variable template specialization 'bv<4>' requested here"
//@ diag: 32:43 error "static assertion failed due to requirement '5 < 0'"
//@ diag: 33:37 note "in instantiation of template class 'B<5>' requested here"
//@ diag: 44:19 note "in instantiation of variable template specialization 'bv<5>' requested here"
//@ diag: 35:76 error "static assertion failed due to requirement '6 < 0'"
//@ diag: 45:14 note "in instantiation of member function 'L<6>::L' requested here"
//@ diag: 37:30 error "static assertion failed due to requirement '7 < 0 || 7 == 6'"
//@ diag: 46:18 note "in instantiation of member function 'L<7>::operator int' requested here"
//@ diag: 30:54 error "static assertion failed due to requirement '8 < 0'"
//@ diag: 47:33 note "in instantiation of function template specialization 'bad<8>' requested here"
//@ diag: 30:54 error "static assertion failed due to requirement '9 < 0'"
//@ diag: 48:33 note "in instantiation of function template specialization 'bad<9>' requested here"

struct A { int x; };

template <int N> constexpr int bad() { static_assert(N < 0); return 5; }

template <int N> struct B { static_assert(N < 0); static constexpr int v = 5; };
template <int N> constexpr int bv = B<N>::v;
template <int N> struct L {
  int x; constexpr L(int v) : x(v) {} constexpr L() : x(0) { static_assert(N < 0); }
  constexpr operator int() const {
    int r = 5; static_assert(N < 0 || N == 6); return r; }
};

decltype(int{bad<1>()}) *p1;
decltype(int{bad<2>() + 1}) *p2;
decltype(A{bad<3>()}) *p3;
decltype(int{bv<4>}) *p4;
int n5 = sizeof(A{bv<5>});
decltype(int{L<6>().x}) *p6;
decltype(int{int(L<7>(1))}) *p7;
template <class T> decltype(int{bad<8>()}) f8(T);
template <class T> decltype(int{bad<sizeof(T) + 8>()}) f9(T);
char c = 0;
decltype(f9(c)) *p9;
