struct M { virtual int m() { return 1; } virtual int pure() = 0; virtual M& operator=(const M&) { return *this; } };
struct P { friend int M::m(); friend int M::pure(); int i; };
struct A { friend M& M::operator=(const M&); int i; };
template <class T> struct T1 { friend int M::pure(); T i; };
inline constexpr int size_p = sizeof(P);
inline constexpr int assign_a = __is_assignable(A&, const A&) ? 1 : 2;
inline T1<char> t1{'x'};
