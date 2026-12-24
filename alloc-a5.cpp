#include <new>
struct S { S(); };
S *f() { return new S; }
void g(S *s) { delete[] s; }
