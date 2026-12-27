//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
// WP-5674, control: clang instantiates a specialization that is usable in
// constant expressions at its reference only. One used before a definition
// that lacks the initializer it needs stays undefined, without a diagnostic
// (tests/codegen/var_template_late_default_init.cpp has the symbol).
struct M { template<class T> static T m; template<class T> static const T c; };
int a() { return M::m<int &>; }
int b() { return M::c<int>; }
template<class T> T M::m;
template<class T> const T M::c;
