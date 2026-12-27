// Implicit members, emitted because a member of the class is not trivial.
int sink(int);
struct N { N(); N(const N&); N(N&&); N& operator=(const N&); N& operator=(N&&); ~N(); int v; };
struct P { N n; int q; };
struct Q : P { N m; };
struct V : virtual P { N m; };
struct W { N a[2]; virtual ~W() = default; };
namespace n { struct In { N n; struct Deep { N n; }; };
    inline namespace v { struct Vi { N n; }; } }
namespace { struct Anon { N n; }; }
template <class T> struct T1 { T t; N n; struct Mem { T t; }; };
template <class T, int I> struct T2 : T1<T> { N k; };
struct __attribute__((abi_tag("t"))) Tag { N n; };
template <class T> void all() {
    T a; T b(a); T c(static_cast<T&&>(b)); a = c; a = static_cast<T&&>(b);
}
template <class T> void all_virtual() { T a; T b(a); a = b; }
inline int local() {
    struct L { N n; }; all<L>(); struct { N n; } u; auto w = u; return sink(w.n.v);
}
int outer() { struct L { N n; }; all<L>(); return 1; }
void use() {
    all<P>(); all<Q>(); all<V>(); all_virtual<W>(); all<n::In>(); all<n::In::Deep>();
    all<n::Vi>();
    all<Anon>(); all<T1<int>>(); all<T1<N>>(); all<T1<n::In>::Mem>(); all<T2<char, 3>>();
    all<Tag>();
    all<T1<Tag>>(); local(); outer();
}
// idle _ZN1NC2EOS_ _ZN1NC2ERKS_ _ZN1N{C2,D2}Ev _ZN1VC2EOS_ _ZN1VC2ERKS_ _ZN1V{C2,D2}Ev
// idle _ZN2T1IN1n2InEE{C1,C2,C5}EOS2_ _ZN2T1IN1n2InEE{C1,C2,C5}ERKS2_ _ZN2T1IN1n2InEE{D1,D2,D5}Ev
// idle _ZN2T1IN1n2InEEaSEOS2_ _ZN2T1IN1n2InEEaSERKS2_ _ZZ5localvENUt_{C1,C2,C5}EOS_
// idle _ZZ5localvENUt_aSEOS_ _ZZ5localvENUt_aSERKS_ _ZdaPv _ZdaPvSt11align_val_t _ZdaPvm
// idle _ZdaPvmSt11align_val_t _ZdlPv _ZdlPvSt11align_val_t _ZdlPvmSt11align_val_t _Znam
// idle _ZnamSt11align_val_t _Znwm _ZnwmSt11align_val_t
