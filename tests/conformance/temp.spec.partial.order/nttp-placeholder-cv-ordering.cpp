// [temp.deduct.type]/20. Actual matching checks nested qualifiers, but
// partial ordering still compares these synthesized arguments as before.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(gcc): GCC accepts the pointer and member-pointer cases without ambiguity
//@ diag: 38:9 error "ambiguous partial specializations of 'M<"
//@ diag: 36:26 note "partial specialization matches [with n = reference::v]"
//@ diag: 37:32 note "partial specialization matches [with n = reference::v]"
//@ diag: 41:10 error "call to 'f' is ambiguous"
//@ diag: 39:24 note "candidate function [with n = reference::v]"
//@ diag: 40:30 note "candidate function [with n = reference::v]"
//@ diag: 50:10 error "ambiguous partial specializations of 'M<"
//@ diag: 48:26 note "partial specialization matches [with n = &pointer::v]"
//@ diag: 49:32 note "partial specialization matches [with n = &pointer::v]"
//@ diag: 53:10 error "call to 'f' is ambiguous"
//@ diag: 51:24 note "candidate function [with n = &pointer::v]"
//@ diag: 52:30 note "candidate function [with n = &pointer::v]"
//@ diag: 62:13 error "ambiguous partial specializations of 'M<"
//@ diag: 60:29 note "partial specialization matches [with n = &member::C::v]"
//@ diag: 61:35 note "partial specialization matches [with n = &member::C::v]"
//@ diag: 65:10 error "call to 'f' is ambiguous"
//@ diag: 63:27 note "candidate function [with n = &member::C::v]"
//@ diag: 64:33 note "candidate function [with n = &member::C::v]"
//@ diag: 74:22 error "ambiguous partial specializations of 'M<"
//@ diag: 72:26 note "partial specialization matches [with n = substituted::v]"
//@ diag: 73:32 note "partial specialization matches [with n = substituted::v]"
//@ diag: 77:10 error "call to 'f' is ambiguous"
//@ diag: 75:24 note "candidate function [with n = substituted::v]"
//@ diag: 76:30 note "candidate function [with n = substituted::v]"

namespace reference {
int v;
template<const int &> struct E;
template<class> struct M;
template<auto &n> struct M<E<n>> {};
template<const auto &n> struct M<E<n>> {};
M<E<v>> m;
template<auto &n> char f(E<n> *);
template<const auto &n> long f(E<n> *);
auto x = f((E<v> *)nullptr);
}

namespace pointer {
int v;
template<const int *> struct E;
template<class> struct M;
template<auto *n> struct M<E<n>> {};
template<const auto *n> struct M<E<n>> {};
M<E<&v>> m;
template<auto *n> char f(E<n> *);
template<const auto *n> long f(E<n> *);
auto x = f((E<&v> *)nullptr);
}

namespace member {
struct C { int v; };
template<const int C::*> struct E;
template<class> struct M;
template<auto C::*n> struct M<E<n>> {};
template<const auto C::*n> struct M<E<n>> {};
M<E<&C::v>> m;
template<auto C::*n> char f(E<n> *);
template<const auto C::*n> long f(E<n> *);
auto x = f((E<&C::v> *)nullptr);
}

namespace substituted {
int v;
template<class T, T> struct E;
template<class> struct M;
template<auto &n> struct M<E<const int &, n>> {};
template<const auto &n> struct M<E<const int &, n>> {};
M<E<const int &, v>> m;
template<auto &n> char f(E<const int &, n> *);
template<const auto &n> long f(E<const int &, n> *);
auto x = f((E<const int &, v> *)nullptr);
}
