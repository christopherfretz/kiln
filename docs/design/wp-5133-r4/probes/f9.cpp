template<int*> struct X {};
int ge; int gc; int gd; int ge4;
template<class T> int f1() { extern int ge; X<&ge> x; (void)x; return 0; }
int u1 = f1<int>();
template<class T> int f3() { extern int gc; int a[&gc != nullptr ? 2 : 1]; return (int)sizeof a; }
int u3 = f3<int>();
template<class T> int f4() { extern int gd; return [](auto) { X<&gd> x; (void)x; return 0; }(1); }
int u4 = f4<int>();
template<class T> int f5() { X<&ge4> x; (void)x; return 0; }
int u5 = f5<int>();
