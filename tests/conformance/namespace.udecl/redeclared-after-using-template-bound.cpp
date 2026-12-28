// [dcl.array]/8: the bound a redeclaration adds to a static data member after
// the using-declaration is not seen in a template (D; E, whose
// using-declaration names D's), as in clang: open, WP-6484. GCC 13, 14 and
// 16.1 accept it. Outside of templates it is seen
// (redeclared-after-using-run.cpp; WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:52 error "invalid application of 'sizeof' to an incomplete type 'int[]'"
//@ diag: 16:53 error "invalid application of 'sizeof' to an incomplete type 'int[]'"
// clang-format off
struct B { static int a[]; };
struct D : B { using B::a; };
int B::a[3];
struct E : D { using D::a; };
template <class T> int first(T) { return int(sizeof(D::a)); }
template <class T> int second(T) { return int(sizeof(E::a)); }
