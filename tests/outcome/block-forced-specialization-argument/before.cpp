template<auto V> struct D {};
using T = D<[] { struct L { __attribute__((used)) static int k() { return 1; } }; }>;
