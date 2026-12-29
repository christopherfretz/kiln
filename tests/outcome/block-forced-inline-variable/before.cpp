inline int v = [] { struct L { __attribute__((used)) static int k() { return 1; } }; return 1; }();
