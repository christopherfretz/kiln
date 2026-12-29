inline int v = [] { struct L { __attribute__((used)) static int k() { return 2; } }; return 1; }();
