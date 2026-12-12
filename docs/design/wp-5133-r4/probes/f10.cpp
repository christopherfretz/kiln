template<int*> struct X {};
template<class T> int b1() { auto l = [](auto) { static int s; X<&s> x; (void)x; return 0; }; return l(1); }
int ub1 = b1<int>();
template<class T> int b6(T) { static int s; X<&s> x; (void)x; return [](auto) { static thread_local int t; int a[&t ? 1 : 2]; return (int)sizeof a; }(1); }
int ub6 = b6(1);
