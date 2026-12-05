// An ambiguity names the bound with its deduced unsigned char type.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 11:33 error "ambiguous partial specializations of 'Amb<unsigned char[3], int, int>'"
//@ diag: 9:40 note "partial specialization matches [with T = unsigned char, N = '\\x03', V = int]"
//@ diag: 10:40 note "partial specialization matches [with T = unsigned char, N = '\\x03', U = int]"
template<class, class, class> struct Amb;
template<class T, T N, class V> struct Amb<T[N], int, V> {};
template<class T, T N, class U> struct Amb<T[N], U, int> {};
Amb<unsigned char[3], int, int> a;
