auto g() -> decltype([] { struct L { __attribute__((used)) static int k() { return 1; } }; return 0; }());
