using info = decltype(^^int);
namespace n { int x(); }
namespace q { int n(int); constexpr info a1 = ^^n; int c1() { return n::x(); } static_assert(a1 != ^^::n); }
