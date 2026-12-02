// [temp.inst]/3, WP-3978: a failed local signature stops substitution of the compound
// statement. A recovered declaration still permits later diagnostics.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 15:23 error "no matching function for call to 'takes_int'"
//@ diag: 18:15 note "in instantiation of function template specialization 'first_decl<X>' requested here"
//@ diag: 13:15 note "candidate function not viable: no known conversion from 'X' to 'int' for 1st argument"
//@ diag: 16:5 error "no member named 'nope' in 'X'"
//@ diag: 21:26 error "no type named 'bad' in 'X'"
//@ diag: 24:15 note "in instantiation of function template specialization 'bad_type<X>' requested here"
struct X {};
constexpr int takes_int(int) { return 1; }
template<class T> void first_decl(T x) {
  void local(decltype(takes_int(x)));
  x.nope();
}
template void first_decl<X>(X);

template<class T> void bad_type(T x) {
  void local(typename T::bad);
  x.nope();
}
template void bad_type<X>(X);
