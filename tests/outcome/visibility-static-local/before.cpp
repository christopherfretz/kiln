namespace __attribute__((visibility("protected"))) N {
struct S { static int f() { static int n; return ++n; } };
}
int g() { return N::S::f(); }
