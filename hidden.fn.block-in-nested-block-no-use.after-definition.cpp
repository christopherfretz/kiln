int f() { return 1; }
void u() { { __attribute__((visibility("hidden"))) int f(); } }
