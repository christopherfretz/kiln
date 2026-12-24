// [temp.inst]/3: when the value of an enumerator fails to substitute, the
// use of the enumeration after its list adds no error of its own, for a
// member and at block scope. WP-5944.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 11:51 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 12:8 note "in instantiation of template class 'A<int>' requested here"
//@ diag: 13:50 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 14:9 note "in instantiation of function template specialization 'f<int>' requested here"
//@ strict-diags
template <class T> struct A { enum M { X = 1, Y = T::nope }; int a[M::X]; };
A<int> a;
template <class T> int f() { enum M { X = 1, Y = T::nope }; M m = X; return m; }
int b = f<int>();
