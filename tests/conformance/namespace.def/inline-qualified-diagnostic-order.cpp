// WP-4571: [namespace.def.general]/7 and [temp.expl.spec]/3.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 30:11 error "reference to 'S' is ambiguous"
//@ diag: 29:22 note "candidate found by name lookup is 'N::S'"
//@ diag: 29:53 note "candidate found by name lookup is 'N::I::S'"
//@ diag: 31:33 error "reference to 'S' is ambiguous"
//@ diag: 29:22 note "candidate found by name lookup is 'N::S'"
//@ diag: 29:53 note "candidate found by name lookup is 'N::I::S'"
//@ diag: 34:11 error "reference to 'S' is ambiguous"
//@ diag: 33:43 note "candidate found by name lookup is 'R::I::S'"
//@ diag: 33:55 note "candidate found by name lookup is 'R::S'"
//@ diag: 39:11 error "reference to 'Q' is ambiguous"
//@ diag: 37:23 note "candidate found by name lookup is 'M2::Q'"
//@ diag: 36:23 note "candidate found by name lookup is 'M1::Q'"
//@ diag: 42:26 error "redefinition of 'f' as different kind of symbol"
//@ diag: 41:37 note "previous definition is here"
//@ diag: 45:19 error "function template specialization 'f' ambiguously refers to more than one function template; explicitly specify additional template arguments to identify a particular function template"
//@ diag: 44:37 note "function template 'C::f<int>' matches specialization [with T = int]"
//@ diag: 44:86 note "function template 'C::I::f<int>' matches specialization [with T = int]"
//@ diag: 46:19 error "function template specialization 'f' ambiguously refers to more than one function template; explicitly specify additional template arguments to identify a particular function template"
//@ diag: 44:37 note "function template 'C::f<int>' matches specialization [with T = int]"
//@ diag: 44:86 note "function template 'C::I::f<int>' matches specialization [with T = int]"
//@ diag: 47:19 error "function template specialization 'f' ambiguously refers to more than one function template; explicitly specify template arguments to identify a particular function template"
//@ diag: 44:37 note "function template 'C::f<int>' matches specialization [with T = int]"
//@ diag: 44:86 note "function template 'C::I::f<int>' matches specialization [with T = int]"

namespace N { struct S; inline namespace I { struct S; } }
struct N::S *p;
class Friend { friend struct N::S; };

namespace R { inline namespace I { struct S; } struct S; }
struct R::S *reversed;

namespace M1 { struct Q; }
namespace M2 { struct Q; }
namespace U { using namespace M1; using namespace M2; }
struct U::Q *nominated;

namespace V { template<class T> int f(T); inline namespace I { template<class T> int f(T, T); } }
template<class T> int V::f = 1;

namespace C { template<class T> int f(T); inline namespace I { template<class T> int f(T); } }
template<> int C::f<int>(int) { return 1; }
template<> int C::f<>(int) { return 2; }
template<> int C::f(int) { return 3; }
