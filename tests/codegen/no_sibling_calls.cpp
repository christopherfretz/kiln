// `-fno-optimize-sibling-calls`: `"disable-tail-calls"="true"` on every function, declared,
// defined or made by the compiler (WP-6144; clang `CodeGenOpts.DisableTailCalls`).
//@ args: -fno-optimize-sibling-calls
int h(int);
int g(int x) { return h(x); }
struct S { S(); ~S(); int m(int); int v; };
int S::m(int x) { return h(x); }
S s;
auto l = [](int x) { return h(x); };
int (*p)(int) = l;
int k() { return l(1); }
thread_local S t;
int u() { return t.v; }
inline int in(int x) { static S q; return h(x) + q.v; }
int w() { return in(2) + __builtin_abs(3); }
struct A { virtual int f(); int a; };
struct B { virtual int g(); int b; };
struct C : A, B { int g() override; };
int C::g() { return h(b); }
int c() { try { return h(1); } catch (int) { return 0; } }
