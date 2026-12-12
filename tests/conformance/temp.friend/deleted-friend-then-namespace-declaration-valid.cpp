// [dcl.fct.def.delete]/4, [temp.friend]/1: a friend function of a class
// template declared `= delete` is a definition, so it declares the
// function only once a specialization of the class is instantiated. A
// namespace-scope declaration before that declares another function: it
// may be deleted, declared and called, or defined.
// Verified against clang 19 and clang 22.
//@ expect: compile-ok

namespace a {
template <class T> struct Del { friend void del_f(int) = delete; T x{}; };
}
namespace a { void del_f(int) = delete; }

namespace b {
template <class T> struct Del { friend void del_f(int) = delete; T x{}; };
}
namespace b { void del_f(int); }
void g() { b::del_f(1); }

namespace c {
template <class T> struct Del { friend void del_f(int) = delete; T x{}; };
}
namespace c { void del_f(int) {} }
