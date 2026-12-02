//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:33 error "non-friend class member 'I' cannot have a qualified name"
//@ diag: 14:33 error "class template specialization of 'I' not in class 'M' or an enclosing namespace"
//@ diag: 13:37 note "explicitly specialized declaration is here"
//@ diag: 17:39 error "non-friend class member 'X' cannot have a qualified name"
//@ diag: 17:39 error "class template specialization of 'X' not in a namespace enclosing 'N'"
//@ diag: 16:40 note "explicitly specialized declaration is here"
//@ diag: 19:36 error "class template specialization of 'Y' must occur at global scope"
//@ diag: 18:26 note "explicitly specialized declaration is here"
//@ diag: 20:64 error "extra qualification on member 'Z'"
// [temp.expl.spec]/3, [class.mem.general]/2 (WP-3987).
struct M { template<class T> struct I {}; };
struct S { template<> struct M::I<int> {}; };

namespace N { template<class T> struct X {}; }
struct WrongNs { template<> struct N::X<int> {}; };
template<class T> struct Y {};
struct WrongTu { template<> struct Y<int> {}; };
struct Q { template<class T> struct Z {}; template<> struct Q::Z<int> {}; };

template<> struct N::X<int> {};
template<> struct Y<int> {};
