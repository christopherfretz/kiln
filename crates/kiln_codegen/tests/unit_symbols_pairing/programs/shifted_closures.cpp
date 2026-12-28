// A lambda in a parameter or a template parameter inside an initializer.
int sink(int);
struct M { int f = [](int q = [] { return sink(1); }()) { return q; }() + [] { static int s = sink(2); return ++s; }(); };
namespace n { inline int nv = [](int q = [] { return sink(1); }()) { return q; }() + [] { static int s = sink(2); return ++s; }(); }
template <class T> int tv = [](int q = [] { return sink(1); }()) { return q; }() + [] { static int s = sink(2); return ++s; }();
template <class T> struct C { int cf = [](decltype([] { return 1; }()) q) { return q; }(1) + [] { static int s = sink(2); return ++s; }(); static int m; };
template <class T> int C<T>::m = [](int q = [] { return sink(1); }()) { return q; }() + [] { static int s = sink(2); return ++s; }();
inline int fn() { return int(sizeof(void (*)(decltype([] { return 1; }()) x))) + [] { static int s = sink(2); return ++s; }(); }
inline int fd() { return [](int q = [] { return sink(1); }()) { return q; }() + [] { static int s = sink(2); return ++s; }(); }
static int sv = [](int q = [] { return sink(1); }()) { return q; }() + [] { static int s = sink(2); return ++s; }();
inline int na = []{ extern int eg; void ef(); return sink(3); }() + [](int q = [] { return sink(1); }()) { return q; }() + [] { static int s = sink(2); return ++s; }();
extern "C++" { inline int nb = []<class U = decltype([] {})>() { return 1; }() + [] { static int s = sink(2); return ++s; }(); }
inline int nc = []{ extern int eg; void ef(); return sink(3); }() + int(sizeof(void (*)(decltype([] { return 1; }()) x))) + [] { static int s = sink(2); return ++s; }();
namespace n { struct S { static inline int m = int(sizeof(void (*)(decltype([] { return 1; }()) x))) + [] { static int s = sink(2); return ++s; }();
  int f = []<class U = decltype([] {})>() { return 1; }() + [] { static int s = sink(2); return ++s; }(); friend int fr(S) { return 1; } int g(int a = [] { return sink(4); }()) { return a; } }; }
template <class T> struct D { int cf = int(sizeof(void (*)(decltype([] { return 1; }()) x))) + [] { static int s = sink(2); return ++s; }(); };
inline int fl() { return []<class U = decltype([] {})>() { return 1; }() + [] { static int s = sink(2); return ++s; }(); }
inline int fc() { return [] { return int(sizeof(void (*)(decltype([] { return 1; }()) x))) + [] { static int s = sink(2); return ++s; }(); }(); }
inline int fs() { struct L { int k = []<class U = decltype([] {})>() { return 1; }() + [] { static int s = sink(2); return ++s; }(); }; return L().k; }
template <int> struct I {};
inline int ta = int(sizeof(I<int(sizeof(void (*)(decltype([] { return 1; }()) x)))>)) + [] { static int s = sink(2); return ++s; }();
inline int nd = []<int N = [] { return 1; }()>() { return N; }() + [] { static int s = sink(2); return ++s; }();
int use() { M m; C<int> c; n::S s; D<int> d; return m.f + n::nv + tv<int> + c.cf + C<int>::m + fn() + fd() + sv
    + na + nb + nc + n::S::m + s.f + s.g() + d.cf + fl() + fc() + fs() + ta + nd; }
// idle _Z2efv _ZN1CIiE{D1,D2,D5}Ev _ZN1DIiE{D1,D2,D5}Ev _ZN1M{D1,D2,D5}Ev _ZN1n1S{D1,D2,D5}Ev
// idle _ZN1n2frENS_1SE eg
// left _ZGVZNK1CIiE1mMUlvE0_clEvE1s
// left _ZGVZNK1CIiE2cfMUlvE1_clEvE1s
// left _ZGVZNK1DIiE2cfMUlvE0_clEvE1s
// left _ZGVZNK1M1fMUlvE0_clEvE1s
// left _ZGVZNK1n1S1fMUlvE1_clEvE1s
// left _ZGVZNK1n1SUlvE0_clEvE1s
// left _ZGVZNK1n2nvMUlvE0_clEvE1s
// left _ZGVZNK2naMUlvE1_clEvE1s
// left _ZGVZNK2nbMUlvE1_clEvE1s
// left _ZGVZNK2ncMUlvE1_clEvE1s
// left _ZGVZNK2ndMUlvE1_clEvE1s
// left _ZGVZNK2taMUlvE0_clEvE1s
// left _ZGVZNK2tvIiEUlvE0_clEvE1s
// left _ZGVZNKL2svMUlvE0_clEvE1s
// left _ZGVZZ2fdvENKUlvE0_clEvE1s
// left _ZGVZZ2flvENKUlvE1_clEvE1s
// left _ZGVZZ2fnvENKUlvE0_clEvE1s
// left _ZGVZZ2fsvENK1L1kMUlvE1_clEvE1s
// left _ZGVZZZ2fcvENKUlvE_clEvENKUlvE0_clEvE1s
// left _ZNK1CIiE1mMUliE_clEi
// left _ZNK1CIiE1mMUlvE0_clEv
// left _ZNK1CIiE1mMUlvE_clEv
// left _ZNK1CIiE2cfMUliE_clEi
// left _ZNK1CIiE2cfMUlvE1_clEv
// left _ZNK1DIiE2cfMUlvE0_clEv
// left _ZNK1M1fMUliE_clEi
// left _ZNK1M1fMUlvE0_clEv
// left _ZNK1M1fMUlvE_clEv
// left _ZNK1n1S1fMUlTyvE_clINS1_UlvE0_EEEDav
// left _ZNK1n1S1fMUlvE1_clEv
// left _ZNK1n1SUlvE0_clEv
// left _ZNK1n2nvMUliE_clEi
// left _ZNK1n2nvMUlvE0_clEv
// left _ZNK1n2nvMUlvE_clEv
// left _ZNK2naMUliE_clEi
// left _ZNK2naMUlvE0_clEv
// left _ZNK2naMUlvE1_clEv
// left _ZNK2naMUlvE_clEv
// left _ZNK2nbMUlTyvE_clINS_UlvE0_EEEDav
// left _ZNK2nbMUlvE1_clEv
// left _ZNK2ncMUlvE1_clEv
// left _ZNK2ncMUlvE_clEv
// left _ZNK2ndMUlTnivE_clILi1EEEDav
// left _ZNK2ndMUlvE1_clEv
// left _ZNK2taMUlvE0_clEv
// left _ZNK2tvIiEUliE_clEi
// left _ZNK2tvIiEUlvE0_clEv
// left _ZNK2tvIiEUlvE_clEv
// left _ZNKL2svMUliE_clEi
// left _ZNKL2svMUlvE0_clEv
// left _ZNKL2svMUlvE_clEv
// left _ZZ2fcvENKUlvE_clEv
// left _ZZ2fdvENKUliE_clEi
// left _ZZ2fdvENKUlvE0_clEv
// left _ZZ2fdvENKUlvE_clEv
// left _ZZ2flvENKUlTyvE_clIZ2flvEUlvE0_EEDav
// left _ZZ2flvENKUlvE1_clEv
// left _ZZ2fnvENKUlvE0_clEv
// left _ZZ2fsvENK1L1kMUlTyvE_clIZ2fsvENS0_UlvE0_EEEDav
// left _ZZ2fsvENK1L1kMUlvE1_clEv
// left _ZZN1n1S1gEiEd_NKUlvE_clEv
// left _ZZNK1CIiE1mMUlvE0_clEvE1s
// left _ZZNK1CIiE2cfMUlvE1_clEvE1s
// left _ZZNK1DIiE2cfMUlvE0_clEvE1s
// left _ZZNK1M1fMUlvE0_clEvE1s
// left _ZZNK1n1S1fMUlvE1_clEvE1s
// left _ZZNK1n1SUlvE0_clEvE1s
// left _ZZNK1n2nvMUlvE0_clEvE1s
// left _ZZNK2naMUlvE1_clEvE1s
// left _ZZNK2nbMUlvE1_clEvE1s
// left _ZZNK2ncMUlvE1_clEvE1s
// left _ZZNK2ndMUlvE1_clEvE1s
// left _ZZNK2taMUlvE0_clEvE1s
// left _ZZNK2tvIiEUlvE0_clEvE1s
// left _ZZNKL2svMUlvE0_clEvE1s
// left _ZZZ2fcvENKUlvE_clEvENKUlvE0_clEv
// left _ZZZ2fdvENKUlvE0_clEvE1s
// left _ZZZ2flvENKUlvE1_clEvE1s
// left _ZZZ2fnvENKUlvE0_clEvE1s
// left _ZZZ2fsvENK1L1kMUlvE1_clEvE1s
// left _ZZZZ2fcvENKUlvE_clEvENKUlvE0_clEvE1s
