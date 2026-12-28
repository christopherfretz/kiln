export module bvm;
export struct M { virtual int m() { return 1; } virtual int pure() = 0; virtual M& operator=(const M&) { return *this; } };
export struct P { friend int M::m(); friend int M::pure(); int i; };
export struct A { friend M& M::operator=(const M&); int i; };
export inline constexpr int size_p = sizeof(P);
export inline constexpr int assign_a = __is_assignable(A&, const A&) ? 1 : 2;
