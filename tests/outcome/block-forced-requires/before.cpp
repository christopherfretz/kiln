template<class T> concept C = true;
static_assert(requires { [] { struct L { __attribute__((used)) static int k() { return 1; } }; }(); });
