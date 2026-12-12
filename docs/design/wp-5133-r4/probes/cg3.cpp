template<int* P> struct X { static int* get() { return P; } };
template<class T> int* f1() { extern int ha; return X<&ha>::get(); }
int* u1 = f1<int>();
int ha;
template<class T> int* f2() { extern int hb; X<&hb> x; return x.get(); }
int* u2 = f2<int>();
namespace N { template<class T> int* f9() { extern int hi; return X<&hi>::get(); } int hi; }
int* u9 = N::f9<int>();
template<class T> int* f7() { extern int hg; return [](auto) { return X<&hg>::get(); }(1); }
int* u7 = f7<int>();
int hg;
