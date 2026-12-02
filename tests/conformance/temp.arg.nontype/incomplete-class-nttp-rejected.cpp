// [temp.param]/6, [expr.prim.id.qual]/1: control for WP-3931. A class-type
// non-type template parameter (by value) still requires a complete class, and
// a nested-name-specifier naming a member class before `::*` still requires
// the outer class to be complete.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++23
//@ diag: 15:13 error "non-type template parameter has incomplete type 'Inc'"
//@ diag: 14:8 note "forward declaration of 'Inc'"
//@ diag: 17:16 error "implicit instantiation of undefined template 'E<int>'"
//@ diag: 16:24 note "template is declared here"
//@ diag: 18:5 error "implicit instantiation of undefined template 'E<int>'"
//@ diag: 16:24 note "template is declared here"
struct Inc;
template<Inc> int bad_val();
template<class> struct E;
template<E<int>> int bad_templ();
int E<int>::Inner::* bad_nested;
