namespace app {
typedef struct { int a; } T;
enum { A, B } e;
struct S { struct { int a; } m; union { int b; long c; }; };
int g(T& t, S& s) { return e + t.a + s.m.a + s.b; }
}
