int f();
void u() { { __attribute__((visibility("hidden"))) int f(); } }
int f() { return 1; }
