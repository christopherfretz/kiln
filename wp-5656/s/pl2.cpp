struct S { virtual ~S(); int m; }; S &g(int); void u(S &);
template<class T> void f(int n, S &r) { S o; [] { u(g(n)); }(); [] { u(r); }(); [] { u(o); }(); }
template void f<int>(int, S &);
struct C { S mem; template<class T> void f() { [] { u(mem); }(); } }; template void C::f<int>();
