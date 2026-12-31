// [class.base.init]
//@ expect: compile-fail
//@ strict-diags
//@ diag: 7:35 error "expected '(' or '{'"

template<class T> struct B { B() {} };
struct D : B<int> { int B; D() : B<int>() {} };
