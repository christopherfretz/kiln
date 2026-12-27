// The extended floating-point types.
int sink(int);
namespace n {
    struct S { int q; };
    template <class T> struct A { T v; T get() { return v; } };
    template <class T> struct lim { static int digits; };
    template <class T> int lim<T>::digits = sink(1);
}
int b1(_Float16, _Float32, _Float64, _Float128) { return 1; }
int b2(_Float16*, const _Float32&, _Float64*, _Float128*, _Float16*) { return 1; }
int b3(__float128, __int128, unsigned __int128, __int128*) { return 1; }
int b4(char8_t, char16_t, char32_t, wchar_t, signed char, long double, decltype(nullptr)) {
    return 1;
}
template <class T> int t1(T) { return 1; }
template <class T> int t2(T*, n::A<T>) { return 1; }
template <class T> constexpr bool isf = false;
template <> constexpr bool isf<_Float16> = true;
template <> constexpr bool isf<_Float128> = true;
template <> constexpr bool isf<_Float64> = true;
_Float16 r1() { return 1; }
n::A<_Float32> r2() { return {}; }
bool ptrs(const bool*, const bool*) { return 1; }
int b5(_Float32x, _Float64x*) { return 1; }
int b6(__bf16, __bf16*) { return 1; }
int use() {
    t1((_Float16)1); t1((_Float32)1); t1((_Float64)1); t1((_Float128)1); t1((__int128)1);
    t1((__float128)1); t1(u8'c'); t2((_Float16*)0, n::A<_Float16>());
    t2((_Float128*)0, n::A<_Float128>()); n::A<_Float64>().get();
    ptrs(&isf<_Float16>, &isf<_Float128>); ptrs(&isf<int>, &isf<_Float64>);
    return n::lim<_Float16>::digits + n::lim<_Float32>::digits + n::lim<_Float64>::digits +
        n::lim<_Float128>::digits;
}
// idle _ZN1n1AIDF128_E{C1,C2,C5}Ev _ZN1n1AIDF128_E3getEv _ZN1n1AIDF16_E{C1,C2,C5}Ev
// idle _ZN1n1AIDF16_E3getEv _ZN1n1AIDF32_E3getEv _ZN1n1AIDF64_E{C1,C2,C5}Ev
// left _Z2b3gnoPn
// left _Z2t1IgEiT_
