// [temp.inst]/7, [temp.point]/7: an instantiation that shares a non-dependent
// expression with its template names the constants in it again, so a
// definition seen only after the template is instantiated then, once, with the
// instantiation as its context (WP-5584). A default argument and a default
// member initializer name theirs where they are used; an unevaluated operand
// does not need the definition.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 38:40 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 29:42 note "in instantiation of static data member 'V<int>::n' requested here"
//@ diag: 40:23 note "in instantiation of static data member 'X<long>::m' requested here"
//@ diag: 38:40 error "type 'char' cannot be used prior to '::' because it has no members"
//@ diag: 30:49 note "in instantiation of static data member 'V<char>::n' requested here"
//@ diag: 41:14 note "in instantiation of function template specialization 'body<long>' requested here"
//@ diag: 38:40 error "type 'short' cannot be used prior to '::' because it has no members"
//@ diag: 31:61 note "in instantiation of static data member 'V<short>::n' requested here"
//@ diag: 43:21 note "in instantiation of function template specialization 'address<long>' requested here"
//@ diag: 39:35 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 32:44 note "in instantiation of variable template specialization 'tv<int>' requested here"
//@ diag: 44:14 note "in instantiation of function template specialization 'variable<long>' requested here"
//@ diag: 38:40 error "type 'unsigned int' cannot be used prior to '::' because it has no members"
//@ diag: 33:33 note "in instantiation of static data member 'V<unsigned int>::n' requested here"
//@ diag: 38:40 error "type 'bool' cannot be used prior to '::' because it has no members"
//@ diag: 34:26 note "in instantiation of static data member 'V<bool>::n' requested here"
template <class T> struct V { static const int n; };
template <class T> extern const int tv;
template <class T> struct X { static int m; };
template <class T> int X<T>::m = V<int>::n;
template <class T> int body() { return V<char>::n; }
template <class T> const int *address() { return &V<short>::n; }
template <class T> int variable() { return tv<int>; }
struct A { int a = V<unsigned>::n; };
int arg(int x = V<bool>::n);
template <class T> int unused() { return sizeof(V<float>::n) + noexcept(V<float>::n); }
template <class T> decltype(V<float>::n) *type() { return nullptr; }
template <class T> bool requirement() { return requires { V<float>::n; }; }
template <class T> const int V<T>::n = T::missing;
template <class T> const int tv = T::missing;
template int X<long>::m;
template int body<long>();
template int body<char>();
template const int *address<long>();
template int variable<long>();
A a{};
int b = arg();
int c = arg();
template int unused<long>();
template decltype(V<float>::n) *type<long>();
template bool requirement<long>();
