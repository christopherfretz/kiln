template<void(*)()> struct Y {};
template<auto> struct Z {};
template<class T> int f1() { struct L { static void sf() {} }; Y<&L::sf> y; (void)y; return 0; }
int u1 = f1<int>();
template<class T> int f2() { Y<+[]{}> y; (void)y; return 0; }
int u2 = f2<int>();
template<class T> int f3() { static constexpr auto l = []{}; Y<+l> y; (void)y; return 0; }
int u3 = f3<int>();
template<class T> int f4() { struct L { static void sf() {} }; return [](auto) { Y<&L::sf> y; (void)y; return 0; }(1); }
int u4 = f4<int>();
template<class T> int f5() { struct L { void m() {} }; Z<&L::m> z; (void)z; return 0; }
int u5 = f5<int>();
template<class T> int f6() { struct L { static constexpr int n() { return 3; } }; int a[L::n()]; return (int)sizeof a; }
int u6 = f6<int>();
template<class T> int f8() { struct L { static void sf() {} }; Y<&L::sf> y; (void)y; return 0; }
