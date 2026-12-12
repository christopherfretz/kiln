template<int*> struct X {};
template<int> struct XI {};
static union { int ua; float ub; };
template<class T> int f1() { X<&ua> x; return 0; }
int u1 = f1<int>();
static union { int uc; float ud; };
template<class T> int f2() { return uc; }
int u2 = f2<int>();
struct S { static int sm; static const int sk = 2; static int sn; static int so; };
template<class T> int f3(S s) { X<&s.sm> x; int a[s.sk]; return sizeof a; }
int u3 = f3<int>(S());
template<class T> int f4(S* s) { return s->sn + S::so; }
int u4 = f4<int>(nullptr);
struct Conv { constexpr operator int() const { return 2; } };
constexpr int cf() { return 3; }
int ovl(int); int ovl(long);
template<int(*)(int)> struct Y {};
template<class T> int f5() { int a[Conv{}]; XI<cf()> x; Y<&ovl> y; Y<ovl> z; return sizeof a; }
int u5 = f5<int>();
int dv1; int dv2;
int g6(int* p = &dv1);
struct G7 { int* p = &dv2; };
template<class T> int f6() { return g6() + (G7{}.p != nullptr); }
int u6 = f6<int>();
