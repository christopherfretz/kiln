struct S { __attribute__((visibility("default"))) void f() {} };
void g(S s) { s.f(); }
