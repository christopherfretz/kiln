namespace __attribute__((visibility("protected"))) N {
struct S { static int f() { auto l = [] { static int n; return ++n; }; return l(); } };
}
int g() { return N::S::f(); }
