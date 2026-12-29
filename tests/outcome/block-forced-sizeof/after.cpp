int f() { return sizeof([] { struct L { __attribute__((used)) static int k() { return 2; } }; return 0; }()); }
