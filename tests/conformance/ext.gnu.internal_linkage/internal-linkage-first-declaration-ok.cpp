// clang `internal_linkage` on the first declaration of a function, a
// function template and a variable, then redeclared and defined without
// it: the entity keeps internal linkage, no diagnostic (the rejected
// side: internal-linkage-after-function-definition.cpp).
//@ expect: run
__attribute__((internal_linkage)) int f();
int f() { return 1; }
int f();
template <class T> __attribute__((internal_linkage)) int tf(T);
template <class T> int tf(T) { return 2; }
__attribute__((internal_linkage)) extern int v;
int v = 3;
extern int v;
int main() { return f() + tf(0) + v == 6 ? 0 : 1; }
