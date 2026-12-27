// Constant variable templates and their guards.
int sink(int);
struct Q { int v; Q(int); ~Q(); };
namespace n { template <class T> const T a = sink(1); }
template <class T> const T a = sink(1);
template <class T> const Q b(1);
template <class T> const volatile T c = sink(1);
template <class T> T* const d = new T;
template <class T> inline const T e = sink(1);
template <class T> extern const T f;
template <class T> const T f = sink(1);
template <class T> const T g[2] = {sink(1), 2};
struct M { mutable int q; M(int); };
template <class T> const M h(1);
template <class T> constexpr T i = 3;
template <class T> thread_local const T j = sink(1);
template <> const int a<char> = sink(2);
template <class T> const T k = sink(1);
template const long k<long>;
template <class T> const int& l = *new int(sink(1));
template <class T> const T m = 1;
template <> inline const int m<int> = sink(1);
struct Z { template <class T> static const T s; };
template <class T> const T Z::s = sink(1);
const void* use(int x) {
    const volatile void* r[] = {&n::a<int>, &a<int>, &b<int>, &c<int>, &d<int>, &e<int>, &f<int>,
        &g<int>, &h<int>, &i<int>, &j<int>, &a<char>, &k<long>, &l<int>, &m<int>, &Z::s<int>};
    return (void*)r[x];
}
// idle _ZGV1fIiE _ZN1M{C1,C2,C5}EOS_ _ZN1M{C1,C2,C5}ERKS_ _ZN1MC2Ei _ZN1M{D1,D2,D5}Ev
// idle _ZN1Q{C1,C2,C5}ERKS_ _ZN1QC2Ei _ZN1QD2Ev _ZdaPv _ZdaPvSt11align_val_t _ZdaPvm
// idle _ZdaPvmSt11align_val_t _ZdlPv _ZdlPvSt11align_val_t _ZdlPvmSt11align_val_t _Znam
// idle _ZnamSt11align_val_t _ZnwmSt11align_val_t
// left _ZGV1lIiE
