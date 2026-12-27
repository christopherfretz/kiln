// The plain forms, and functions with cv-qualifiers, ref-qualifiers and an ellipsis.
int sink(int);
namespace n { struct S { int m; }; enum E { e }; enum class F { f }; }
int fundamental(int, bool, char, signed char, unsigned char, wchar_t, char8_t, char16_t, char32_t,
    short, unsigned short, unsigned, long, unsigned long, long long, unsigned long long, __int128,
    unsigned __int128, float, double, long double, decltype(nullptr)) { return 1; }
int quad(__float128) { return 1; }
int pointers(int*, int**, n::S*, void*) { return 1; }
int references(int&, n::S&, int*&) { return 1; }
int rvalues(int&&, n::S&&, int*&&) { return 1; }
int qualified(const int*, volatile int*, const volatile int*, int* const*, const n::S&) { return 1; }
int restricted(int* __restrict*, int* __restrict&, const int* __restrict const*) { return 1; }
int restricted_parameter(int* __restrict, const char* __restrict) { return 1; }
int variadic(int, ...) { return 1; }
int enums(n::E, n::F) { return 1; }
extern "C++" { int linked(n::S) { return 1; } namespace n { int linked(S) { return 1; } } }
extern "C" int c_function(int, n::S*) { return 1; }
extern "C" { namespace n { int c_scoped(S*) { return 1; } } }
int plain_variable = 1;
namespace n { int scoped_variable = 1; }
struct M {
    int c() const { return 1; } int v() volatile { return 1; } int l() & { return 1; }
    int r() && { return 1; } int cl() const& { return 1; } int e(int, ...) const { return 1; }
    int restricted(int*) __restrict { return 1; }
    M& operator+=(int) { return *this; } int operator()(int) const { return 1; } M() { sink(1); }
    ~M() { sink(2); } static int s(int) { return 1; } virtual int o() { return 1; }
};
int nothrow(void (*)() noexcept, void (*)(int) noexcept(true), void (*)(int) noexcept(false)) {
    return 1; }
template <bool B> int conditional(void (*)() noexcept(B)) { return 1; }
template <class T> int parameter(T, T*, const T&) { return 1; }
void nx() noexcept {}
int use() {
    M m; const M c; m.c(); m.v(); m.l(); M().r(); c.cl(); m.e(1); m.restricted(0); m += 1; m(1);
    M::s(1); parameter(1, (int*)0, 1); conditional<true>(nx);
    static int local = sink(1); return local;
}
// idle _ZN1MaSERKS_
// left _Z11conditionalILb1EEiPDOT_EFvvE
// left _Z4quadg
// left _ZN1M10restrictedEPi
