// [temp.inst]/4, [basic.def.odr]/1: a friend function defined in a class
// template is defined when the class is instantiated, so a later
// namespace-scope definition (with or without an earlier declaration, inline
// or non-inline, dependent or non-dependent, in a partial specialization or
// nested class, or = delete) is a redefinition, just like the reverse order
// and two instantiations of the same non-dependent friend.
// Verified against clang 19 and clang 22.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 36:20 error "redefinition of 'f'"
//@ diag: 33:43 note "previous definition is here"
//@ diag: 42:20 error "redefinition of 'g'"
//@ diag: 39:43 note "previous definition is here"
//@ diag: 48:27 error "redefinition of 'h'"
//@ diag: 45:43 note "previous definition is here"
//@ diag: 54:20 error "redefinition of 'dep'"
//@ diag: 51:45 note "previous definition is here"
//@ diag: 61:20 error "redefinition of 'ps'"
//@ diag: 58:47 note "previous definition is here"
//@ diag: 67:20 error "redefinition of 'nested'"
//@ diag: 64:62 note "previous definition is here"
//@ diag: 71:45 error "redefinition of 'rev'"
//@ diag: 73:13 note "in instantiation of template class 'n::Rev<int>' requested here"
//@ diag: 70:6 note "previous definition is here"
//@ diag: 76:47 error "redefinition of 'twice'"
//@ diag: 79:16 note "in instantiation of template class 'n::Twice<long>' requested here"
//@ diag: 76:47 note "previous definition is here"
//@ diag: 85:20 error "redefinition of 'del_f'"
//@ diag: 82:45 note "previous definition is here"

namespace n {
void f(int);
template <class T> struct A { friend void f(int) {} T x{}; };
}
n::A<int> a;
namespace n { void f(int) {} }

namespace n {
template <class T> struct B { friend void g(int) {} T x{}; };
}
n::B<int> b;
namespace n { void g(int) {} }

namespace n {
template <class T> struct C { friend void h(int) {} T x{}; };
}
n::C<int> c;
namespace n { inline void h(int) {} }

namespace n {
template <class T> struct Dep { friend void dep(T) {} T x{}; };
}
n::Dep<int> d;
namespace n { void dep(int) {} }

namespace n {
template <class T> struct P { T x{}; };
template <class T> struct P<T*> { friend void ps(int) {} T* x{}; };
}
n::P<int*> p;
namespace n { void ps(int) {} }

namespace n {
template <class T> struct Outer { struct Inner { friend void nested(int) {} }; };
}
n::Outer<int>::Inner inn;
namespace n { void nested(int) {} }

namespace n {
void rev(int) {}
template <class T> struct Rev { friend void rev(int) {} T x{}; };
}
n::Rev<int> r;

namespace n {
template <class T> struct Twice { friend void twice(int) {} T x{}; };
}
n::Twice<int> t1;
n::Twice<long> t2;

namespace n {
template <class T> struct Del { friend void del_f(int) = delete; T x{}; };
}
n::Del<int> del;
namespace n { void del_f(int) {} }
