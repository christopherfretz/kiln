// [expr.prim.req.nested], [temp.dep.type]. Rebuilding the current instantiation still leaves T open.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-5771 F21 follow-up, the rebuilt return type differs from its declaration
//@ skip(gcc): GCC rejects this out-of-line definition too
template <class T> struct C { static decltype(requires { requires true || sizeof(T) > 0; }) f(); };
template <class T> decltype(requires { requires true || sizeof(T) > 0; }) C<T>::f() { return true; }
bool a = C<int>::f();
