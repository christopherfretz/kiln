int f() { return 1; }
struct M { void u() { __attribute__((visibility("hidden"))) int f(); } };
