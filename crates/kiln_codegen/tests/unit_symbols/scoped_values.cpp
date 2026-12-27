// Values that are entities with C language linkage.
extern "C" { int gc = 1; int gf(int x) { return x; } }
namespace n {
    extern "C" int ncv; int ncv = 2;
    extern "C" int ncf(int x) { return x; }
    namespace k { extern "C" int deep; int deep = 3; }
    int plain = 4;
}
extern "C" { namespace k { int kv; int kf(int x) { return x; } } }
namespace { extern "C" int uc; int uc = 1; }
template <int* P> int h() { return 1; }
template <const int* P> int ch() { return 1; }
template <int& P> int r() { return 1; }
template <int (*F)(int)> int f() { return 1; }
template <int* P> struct H { int g() { return 1; } };
int use() {
    return h<&gc>() + r<gc>() + f<gf>() + H<&gc>().g() + h<&n::plain>() + h<&n::ncv>() +
        ch<&n::ncv>() + r<n::ncv>() + f<n::ncf>() + H<&n::ncv>().g() + h<&n::k::deep>() +
        h<&k::kv>() + f<k::kf>() + H<&k::kv>().g() + h<&uc>();
}
// idle _ZN1HIXadL_Z2gcEEE{C1,C2,C5}Ev
// left _Z1fIXadL_Z2kfEEEiv
// left _Z1fIXadL_Z3ncfEEEiv
// left _Z1hIXadL_Z2kvEEEiv
// left _Z1hIXadL_Z2ucEEEiv
// left _Z1hIXadL_Z3ncvEEEiv
// left _Z1hIXadL_Z4deepEEEiv
// left _Z1rIL_ZN1n3ncvEEEiv
// left _Z2chIXadL_Z3ncvEEEiv
// left _ZN1HIXadL_Z2kvEEE1gEv
// left _ZN1HIXadL_Z3ncvEEE1gEv
