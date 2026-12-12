template<int*> struct X {};
template<class T> int f1() { extern int ha; X<&ha> x; (void)x; return 0; }
int u1 = f1<int>();
int ha;
template<class T> int f2() { extern int hb; X<&hb> x; (void)x; return 0; }
int u2 = f2<int>();
template<class T> int f3() { extern int hc; return hc; }
int u3 = f3<int>();
int hc;
void nt() { extern int hd; hd = 1; }
int hd;
template<class T> int f6() { extern int hf; int a[&hf != nullptr ? 2 : 1]; return (int)sizeof a; }
int hf;
int u6 = f6<int>();
template<class T> int f7() { extern int hg; return [](auto) { X<&hg> x; (void)x; return 0; }(1); }
int u7 = f7<int>();
int hg;
template<class T> int f8() { extern int hh; X<&hh> x; (void)x; return 0; }
int hh;
namespace N { template<class T> int f9() { extern int hi; X<&hi> x; (void)x; return 0; } int hi; }
int u9 = N::f9<int>();
template<class T> struct C { int m() { extern int hj; X<&hj> x; (void)x; return 0; } };
int hj;
int u10 = C<int>().m();
