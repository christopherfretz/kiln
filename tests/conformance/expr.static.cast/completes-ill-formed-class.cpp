// [expr.static.cast]/2, [temp.inst]/2: a `static_cast` to a reference to the
// operand's own class instantiates the class, so an ill-formed definition is
// an error there, also inside a requirement (not a substitution failure). The
// casts that complete nothing leave it alone. clang 19 and 22 and g++ 14
// agree. WP-6353.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 18:12 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 32:9 note "in instantiation of template class 'Bad<2, int>' requested here"
//@ diag: 18:12 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 34:20 note "in instantiation of template class 'Bad<3, int>' requested here"
//@ diag: 18:12 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 36:49 note "in instantiation of template class 'Bad<4, int>' requested here"
//@ diag: 36:49 note "in instantiation of requirement here"
//@ diag: 36:32 note "while substituting template arguments into constraint expression here"
//@ diag: 37:20 note "while checking the satisfaction of concept 'C<Bad<4, int>>' requested here"
template <int N, class T> struct Bad {
  typename T::none m;
};
template <class T> using Id = T;

void unused(Bad<1, int> &a, Bad<1, int> *p, Bad<1, int> &&(*xf)()) {
  (void)(Bad<1, int> &)a;
  (void)Id<Bad<1, int> &>(a);
  (void)const_cast<Bad<1, int> &>(a);
  (void)reinterpret_cast<Bad<1, int> &>(a);
  (void)static_cast<Bad<1, int> *>(p);
  (void)static_cast<const Bad<1, int> &>(xf());
}

void used(Bad<2, int> &a) {
  (void)static_cast<Bad<2, int> &>(a);
}
using D = decltype(static_cast<Bad<3, int> &&>(*(Bad<3, int> *)nullptr));

template <class U> concept C = requires(U &u) { static_cast<U &>(u); };
constexpr bool c = C<Bad<4, int>>;
