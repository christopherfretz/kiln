inline void f() { auto c = [] { struct L { __attribute__((used)) static int k() { return 2; } }; }; }
