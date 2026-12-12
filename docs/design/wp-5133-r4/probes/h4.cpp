template<int* P> struct X { static int* get() { return P; } };
template<int (*F)()> struct Y { static int call() { return F(); } };
struct S { static int sm; static int sn; static int so; static int sp; static int sf(); static int sg(); static int sh(); };
int S::sm; int S::sn; int S::so; int S::sp;
int S::sf() { return 1; } int S::sg() { return 2; } int S::sh() { return 3; }
S gs;
template<class T> int* f1(S s) { return X<&s.sm>::get(); }
int* u1 = f1<int>(S());
template<class T> int* f2() { return X<&gs.sn>::get(); }
int* u2 = f2<int>();
template<class T> int* f3() { S ls; return X<&ls.so>::get(); }
int* u3 = f3<int>();
template<class T> int f4(S s) { return Y<&s.sf>::call() + Y<s.sg>::call(); }
int u4 = f4<int>(S());
template<class T> int f5() { return Y<&gs.sh>::call(); }
int u5 = f5<int>();
template<class T> int f6(S* s) { int a[&s->sp != nullptr ? 2 : 1]; return sizeof a; }
int u6 = f6<int>(nullptr);
