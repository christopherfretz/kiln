// Entities named after a function whose own name is not mangled.
int sink(int);
extern "C" inline int cf(int x) {
    static int s = sink(1); struct L { int g() { return 1; } }; auto k = [](int i) { return i; };
    return s + L().g() + k(1) + x;
}
namespace n { extern "C" inline int ncf(int) { static int s = sink(1); struct L { int g() { return 1; } };
    return s + L().g(); } }
inline int lf(int) asm("lf_label");
inline int lf(int) { static int s = sink(1); struct L { int g() { return 1; } }; return s + L().g(); }
template <class T> int take(T) { return 1; }
extern "C" inline int cg() { struct M { int v; }; return take(M()); }
struct S { int f(int) asm("sf_label"); };
inline int S::f(int) { static int s = sink(1); return s; }
extern "C" { struct Cs { int g() { return 1; } }; }
int use() { return cf(1) + n::ncf(1) + lf(1) + cg() + S().f(1) + Cs().g(); }
// idle _ZN1S{C1,C2,C5}Ev _ZN2Cs{C1,C2,C5}Ev _ZZ2cfEN1L{C1,C2,C5}Ev _ZZ2cfENUliE_{D1,D2,D5}Ev
// idle _ZZ2cgEN1M{C1,C2,C5}Ev _ZZ2lfiEN1L{C1,C2,C5}Ev _ZZ3ncfEN1L{C1,C2,C5}Ev
