static_assert([] { struct L { __attribute__((used)) static int k() { return 2; } }; return true; }());
