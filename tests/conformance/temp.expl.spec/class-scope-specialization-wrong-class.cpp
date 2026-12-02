//@ expect: compile-fail
//@ strict-diags
//@ diag: 8:33 error "non-friend class member 'I' cannot have a qualified name"
//@ diag: 8:33 error "class template specialization of 'I' not in class 'M' or an enclosing namespace"
//@ diag: 7:37 note "explicitly specialized declaration is here"
// [temp.expl.spec]/3, [class.mem.general]/2 (WP-3987).
struct M { template<class T> struct I {}; };
struct S { template<> struct M::I<int> {}; };
