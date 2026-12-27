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
// idle _ZGV1fIiE
// idle _ZN1MC2Ei
// idle _ZN1QC2Ei
// idle _ZN1QD2Ev
