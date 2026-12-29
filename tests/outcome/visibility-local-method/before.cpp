namespace __attribute__((visibility("protected"))) N {
struct S { static int f() { struct L { int k() { static int n; return ++n; } } l; return l.k(); } };
}
int g() { return N::S::f(); }
