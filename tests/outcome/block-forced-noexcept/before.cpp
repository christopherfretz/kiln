void g() noexcept(noexcept([] { struct L { __attribute__((used)) static int k() { return 1; } }; }));
