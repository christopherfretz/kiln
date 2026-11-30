// Explicit-instantiation and call NTTP arguments naming a function template
// overloaded with a non-template function ([over.over] prefers the
// non-template, WP-3826).
//@ written-refs: explicit-inst-nttp-template-vs-nontemplate.refs
template <class U> void f(U) {}
void f(int) {}
template <class U> void t(U) {}
struct C { template <class U> void m(U) {} void m(int) {} };
template <void (*p)(int)> int ei() { return 0; }
template <void (C::*p)(int)> int em() { return 0; }
template <void (*p)(int)> struct S {};
template int ei<f>();
template int ei<t>();
template int em<&C::m>();
int a = ei<f>();
int b = ei<&t>();
S<f> s;
