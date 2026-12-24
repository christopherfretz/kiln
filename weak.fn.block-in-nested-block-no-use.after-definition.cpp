int f() { return 1; }
void u() { { __attribute__((weak)) int f(); } }
