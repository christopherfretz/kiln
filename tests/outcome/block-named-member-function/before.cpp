template<class T> auto h(T t) { return sizeof(t); }
struct S { void m(int x = h([a = 1] { return a; })); };
void S::m(int) {}
void f(S& s) { s.m(); }
