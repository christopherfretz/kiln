template<class T> struct S { constexpr int m() const { struct L { __attribute__((used)) static int k() { return 1; } }; return 0; } };
static_assert(S<int>{}.m() == 0);
