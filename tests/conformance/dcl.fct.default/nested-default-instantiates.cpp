// [dcl.fct.default]/5, [temp.inst]/5: a call in a default argument
// instantiates another default argument that it uses.
//@ expect: compile-fail
//@ diag: 6:46 error "static assertion failed: inner default is instantiated"

template<class T> int g(T t) { static_assert(false, "inner default is instantiated"); return t(); }
int f(int x = g([] { return 1; }));
struct Q { int m(int y = f()); };
