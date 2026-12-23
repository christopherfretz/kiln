using info = decltype(^^int);
struct S { static int x(); };
namespace q { int S(int); constexpr info a1 = ^^S; int c1() { return S::x(); } static_assert(a1 != ^^::S); }
