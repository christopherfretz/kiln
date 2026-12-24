// WP-6272: which classes are trivially copyable, as clang 22 and 19 decide it
// and, but for the letters c and d below, as `__is_trivially_copyable` answers. The
// rule, from the forms below: the destructor is trivial, and no copy or move
// constructor or assignment operator is non-trivial, DELETED ONES INCLUDED. An
// implicit member is non-trivial when a member or base gives it a non-trivial
// function or none. [class.prop]/1 counts eligible members only ([special]/6:
// not deleted, not constrained away), and wants a destructor that is not
// deleted. So the wording differs in both directions: a class whose copy and
// move members are all deleted, or whose destructor is, is trivially copyable
// for every compiler asked, and a deleted non-trivial assignment operator makes
// the class not trivially copyable for every one.
//
// In a row, 1 and 0 are the common answer of clang 22 and 19 and g++ 13, 14
// and 16.1. The other letters are:
//  - c: clang alone says no. The wording and g++ say yes, and so does kiln: a
//    `const` member (or array) of class type, and a class that holds such a
//    class as `const` (trivially-copyable-const-member-cxx20.cpp);
//  - d: clang alone says yes: a class that holds a class with a user-provided
//    move member and has no eligible copy or move member itself, or a deleted
//    destructor (trivially-copyable-const-member-controls.cpp);
//  - y and n: clang's yes and no where g++ says the opposite, and kiln answers
//    as clang. n: every copy and move member is deleted (a `volatile` member,
//    a `const` one of a class that is not copyable), so the wording says no.
//@ std: c++20
//@ strict-diags

#include "Inputs/trivially-copyable-members.h"

#if defined(__clang__) && !defined(__KILN__)
constexpr bool only_clang_says_no(bool b) { return !b; }
#else
constexpr bool only_clang_says_no(bool b) { return b; }
#endif
template <class T> struct Tc { static constexpr char v = __is_trivially_copyable(T) ? '1' : '0'; };
static_assert(around<Tc, X_triv>("11c1c1011nn111111"));
static_assert(around<Tc, X_DC_n>("11c1c1011nn111111"));
static_assert(around<Tc, X_DC_x>("11c1c1011nn111111"));
static_assert(around<Tc, X_DC_p>("11c1c1011nn111111"));
static_assert(around<Tc, X_MC_x>("11c1c1011nn111111"));
static_assert(around<Tc, X_CA_x>("11c1c1011nn111111"));
static_assert(around<Tc, X_MA_x>("11c1c1011nn111111"));
static_assert(around<Tc, X_CA_MA_x>("11c1c1011nn111111"));
static_assert(around<Tc, X_MC_MA_x>("11c1c1011nn111111"));
static_assert(around<Tc, X_only_CC_d>("11c1c1011nn111111"));
static_assert(around<Tc, X_CC_n>("00000000000010000"));
static_assert(around<Tc, X_CC_p>("00000000000010000"));
static_assert(around<Tc, X_CA_n>("00000000000010000"));
static_assert(around<Tc, X_CA_p>("00000000000010000"));
static_assert(around<Tc, X_DT_n>("00000000000010000"));
static_assert(around<Tc, X_DT_p>("00000000000010000"));
static_assert(around<Tc, X_CC_MC_n>("00000000000010000"));
static_assert(around<Tc, X_CA_MA_n>("00000000000010000"));
static_assert(around<Tc, X_CC_CA_n>("00000000000010000"));
static_assert(around<Tc, X_all4_n>("00000000000010000"));
static_assert(around<Tc, X_only_CC_n>("00000000000010000"));
static_assert(around<Tc, X_only_CA_n>("00000000000010000"));
static_assert(around<Tc, X_pair>("00000000000010000"));
static_assert(around<Tc, X_CC_x>("11n1n1011nn111111"));
static_assert(around<Tc, X_DT_x>("11n1n1011nn111111"));
static_assert(around<Tc, X_CC_MC_x>("11n1n1011nn111111"));
static_assert(around<Tc, X_CC_CA_x>("11n1n1011nn111111"));
static_assert(around<Tc, X_all4_x>("11n1n1011nn111111"));
static_assert(around<Tc, X_moveonly_d>("11n1n1011nn111111"));
static_assert(around<Tc, X_only_MC_d>("11n1n1011nn111111"));
static_assert(around<Tc, X_MC_n>("000000000000100y0"));
static_assert(around<Tc, X_MC_MA_n>("000000000000100y0"));
static_assert(around<Tc, X_MC_p>("000000000000100yy"));
static_assert(around<Tc, X_MA_n>("000000000000100yy"));
static_assert(around<Tc, X_MA_p>("000000000000100yy"));
static_assert(around<Tc, X_only_MA_n>("000000000000100yy"));
static_assert(around<Tc, X_moveonly_n>("000000000000100d0"));
static_assert(around<Tc, X_only_MC_n>("000000000000100d0"));

// A class with declared members of its own: d is defaulted, x deleted.
template <class X> struct U_CCd_CAx { X m; U_CCd_CAx(const U_CCd_CAx &) = default; U_CCd_CAx
    &operator=(const U_CCd_CAx &) = delete; };
template <class X> struct U_CCd_MCd_CAx_MAx { X m; U_CCd_MCd_CAx_MAx(const U_CCd_MCd_CAx_MAx &)
    = default; U_CCd_MCd_CAx_MAx(U_CCd_MCd_CAx_MAx &&) = default; U_CCd_MCd_CAx_MAx
    &operator=(const U_CCd_MCd_CAx_MAx &) = delete; U_CCd_MCd_CAx_MAx
    &operator=(U_CCd_MCd_CAx_MAx &&) = delete; };
template <class X> struct U_CCd_MCd_CAd_MAx { X m; U_CCd_MCd_CAd_MAx(const U_CCd_MCd_CAd_MAx &)
    = default; U_CCd_MCd_CAd_MAx(U_CCd_MCd_CAd_MAx &&) = default; U_CCd_MCd_CAd_MAx
    &operator=(const U_CCd_MCd_CAd_MAx &) = default; U_CCd_MCd_CAd_MAx
    &operator=(U_CCd_MCd_CAd_MAx &&) = delete; };
template <class X> struct U_CCx_CAd { X m; U_CCx_CAd(const U_CCx_CAd &) = delete; U_CCx_CAd
    &operator=(const U_CCx_CAd &) = default; };
template <class X> struct U_CCx_MCx_CAd_MAd { X m; U_CCx_MCx_CAd_MAd(const U_CCx_MCx_CAd_MAd &)
    = delete; U_CCx_MCx_CAd_MAd(U_CCx_MCx_CAd_MAd &&) = delete; U_CCx_MCx_CAd_MAd
    &operator=(const U_CCx_MCx_CAd_MAd &) = default; U_CCx_MCx_CAd_MAd
    &operator=(U_CCx_MCx_CAd_MAd &&) = default; };
template <class X> struct U_CCd_MCx_CAd_MAd { X m; U_CCd_MCx_CAd_MAd(const U_CCd_MCx_CAd_MAd &)
    = default; U_CCd_MCx_CAd_MAd(U_CCd_MCx_CAd_MAd &&) = delete; U_CCd_MCx_CAd_MAd
    &operator=(const U_CCd_MCx_CAd_MAd &) = default; U_CCd_MCx_CAd_MAd
    &operator=(U_CCd_MCx_CAd_MAd &&) = default; };
template <class X> struct U_CCx_MCx_CAx_MAx { X m; U_CCx_MCx_CAx_MAx(const U_CCx_MCx_CAx_MAx &)
    = delete; U_CCx_MCx_CAx_MAx(U_CCx_MCx_CAx_MAx &&) = delete; U_CCx_MCx_CAx_MAx
    &operator=(const U_CCx_MCx_CAx_MAx &) = delete; U_CCx_MCx_CAx_MAx
    &operator=(U_CCx_MCx_CAx_MAx &&) = delete; };
template <class X> struct U_CCx_MCd_CAx_MAd { X m; U_CCx_MCd_CAx_MAd(const U_CCx_MCd_CAx_MAd &)
    = delete; U_CCx_MCd_CAx_MAd(U_CCx_MCd_CAx_MAd &&) = default; U_CCx_MCd_CAx_MAd
    &operator=(const U_CCx_MCd_CAx_MAd &) = delete; U_CCx_MCd_CAx_MAd
    &operator=(U_CCx_MCd_CAx_MAd &&) = default; };
template <class X> struct U_MCd_MAd { X m; U_MCd_MAd(U_MCd_MAd &&) = default; U_MCd_MAd
    &operator=(U_MCd_MAd &&) = default; };
template <class X> struct U_CCx_MCx_CAx_MAx_DTx { X m; U_CCx_MCx_CAx_MAx_DTx(const
    U_CCx_MCx_CAx_MAx_DTx &) = delete; U_CCx_MCx_CAx_MAx_DTx(U_CCx_MCx_CAx_MAx_DTx &&) = delete;
    U_CCx_MCx_CAx_MAx_DTx &operator=(const U_CCx_MCx_CAx_MAx_DTx &) = delete;
    U_CCx_MCx_CAx_MAx_DTx &operator=(U_CCx_MCx_CAx_MAx_DTx &&) = delete;
    ~U_CCx_MCx_CAx_MAx_DTx() = delete; };
template <class X> struct U_DTx { X m; ~U_DTx() = delete; };
template <class X> struct U_DCx { X m; U_DCx() = delete; };
template <class X> struct U_CCd { X m; U_CCd(const U_CCd &) = default; };
template <class X> struct U_CCx_CAx { X m; U_CCx_CAx(const U_CCx_CAx &) = delete; U_CCx_CAx
    &operator=(const U_CCx_CAx &) = delete; };
template <class X> constexpr bool declared(const char *want) {
const char got[] = {Tc<U_CCd_CAx<X>>::v, Tc<U_CCd_MCd_CAx_MAx<X>>::v,
                      Tc<U_CCd_MCd_CAd_MAx<X>>::v, Tc<U_CCx_CAd<X>>::v,
                      Tc<U_CCx_MCx_CAd_MAd<X>>::v, Tc<U_CCd_MCx_CAd_MAd<X>>::v,
                      Tc<U_CCx_MCx_CAx_MAx<X>>::v, Tc<U_CCx_MCd_CAx_MAd<X>>::v,
                      Tc<U_MCd_MAd<X>>::v, Tc<U_CCx_MCx_CAx_MAx_DTx<X>>::v, Tc<U_DTx<X>>::v,
                      Tc<U_DCx<X>>::v, Tc<U_CCd<X>>::v, Tc<U_CCx_CAx<X>>::v, 0};
  return same(want, got);
}
static_assert(declared<X_triv>("11111111111111"));
static_assert(declared<X_pair>("00000000000000"));
static_assert(declared<X_CC_n>("00000000000000"));
static_assert(declared<X_MC_n>("y00y000000d0yd"));
static_assert(declared<X_CA_n>("00000000000000"));
static_assert(declared<X_MA_n>("y00y000000d0yd"));
static_assert(declared<X_DC_n>("11111111111111"));
static_assert(declared<X_DT_n>("00000000000000"));
static_assert(declared<X_all4_n>("00000000000000"));
static_assert(declared<X_moveonly_d>("11111111111111"));
static_assert(declared<X_moveonly_n>("d00d000000d0dd"));
static_assert(declared<X_CA_x>("11111111111111"));
static_assert(declared<X_CC_x>("11111111111111"));

// Unusual signatures, access, and members that are not class members.
namespace s1 { struct T { int i; T(const volatile T &) = delete; T(const T &) = default; T
    &operator=(const T &) = default; }; }
static_assert(__is_trivially_copyable(s1::T));
namespace s2 { struct T { int i; T(T &); T(const T &) = default; }; }
static_assert(!__is_trivially_copyable(s2::T));
namespace s3 { struct T { int i; T(T &) = delete; T(const T &) = default; }; }
static_assert(__is_trivially_copyable(s3::T));
namespace s4 { struct T { int i; T(const T &) = default; T &operator=(T); }; }
static_assert(!__is_trivially_copyable(s4::T));
namespace s5 { struct T { int i; T(const T &) = default; T &operator=(T) = delete; }; }
static_assert(only_clang_says_no(__is_trivially_copyable(s5::T)));
namespace s6 { struct T { int i; T(const T &, ...) = delete; T(T &&) = default; }; }
static_assert(only_clang_says_no(__is_trivially_copyable(s6::T)));
namespace s7 { struct T { int i; T(const T &, int = 0) = delete; T(T &&) = default; T
    &operator=(T &&) = default; }; }
static_assert(only_clang_says_no(__is_trivially_copyable(s7::T)));
namespace s8 { struct T { int i; T(const T &) = default; T &operator=(const T &) = default; T
    &operator=(const volatile T &) = delete; }; }
static_assert(__is_trivially_copyable(s8::T));
namespace s9 { struct T { int i; T(const T &) = default; T &operator=(const T &) & = default; T
    &operator=(const T &) && = delete; }; }
static_assert(__is_trivially_copyable(s9::T));
namespace s10 { struct T { int i; T(const T &); T &operator=(const T &) = delete; }; inline
    T::T(const T &) = default; }
static_assert(!__is_trivially_copyable(s10::T));
namespace s11 { struct T { int i; T(const T &) = default; T &operator=(const T &); }; inline T
    &T::operator=(const T &) = default; }
static_assert(!__is_trivially_copyable(s11::T));
namespace s12 { struct T { int i; virtual void f(); }; }
static_assert(!__is_trivially_copyable(s12::T));
namespace s13 { struct T { int i; virtual void f(); T(const T &) = default; T &operator=(const T
    &) = delete; }; }
static_assert(!__is_trivially_copyable(s13::T));
namespace s14 { struct T { int i; virtual ~T() = default; }; }
static_assert(!__is_trivially_copyable(s14::T));
namespace s15 { class T { int i; T &operator=(const T &) = default; public: T(const T &) =
    default; }; }
static_assert(__is_trivially_copyable(s15::T));
namespace s16 { class T { int i; ~T() = default; }; }
static_assert(__is_trivially_copyable(s16::T));
namespace s17 { class T { int i; T(const T &) = default; T &operator=(const T &) = default; }; }
static_assert(__is_trivially_copyable(s17::T));
namespace s18 { struct T { const int i; }; }
static_assert(__is_trivially_copyable(s18::T));
namespace s19 { struct T { int &i; }; }
static_assert(__is_trivially_copyable(s19::T));
namespace s20 { struct T { const int i; T(const T &) = default; T &operator=(const T &) =
    delete; }; }
static_assert(__is_trivially_copyable(s20::T));
namespace s21 { struct T { volatile int i; }; }
static_assert(__is_trivially_copyable(s21::T));
namespace s22 { struct T {}; }
static_assert(__is_trivially_copyable(s22::T));
namespace s23 { struct T { T(const T &) = delete; T &operator=(const T &) = delete; }; }
static_assert(__is_trivially_copyable(s23::T));
namespace s24 { struct T { int i; T(const T &) = default; T &operator=(const T &) = delete;
    template <class U> T &operator=(const U &); }; }
static_assert(__is_trivially_copyable(s24::T));
namespace s25 { struct T { int i; template <class U> T(U &&); }; }
static_assert(__is_trivially_copyable(s25::T));
namespace s26 { struct T { int i; operator int() const; T &operator=(const T &) = delete;
    T(const T &) = default; }; }
static_assert(__is_trivially_copyable(s26::T));
namespace s27 { struct X { int i : 3; X &operator=(const X &); X(const X &) = default; }; struct
    T { const X m; int : 4; }; }
static_assert(!__is_trivially_copyable(s27::T));
namespace s28 { struct X { int i; X &operator=(const X &); X(const X &) = default; }; struct T {
    const X m[2][2]; }; }
static_assert(!__is_trivially_copyable(s28::T));
namespace s29 { struct X { X &operator=(const X &); X(const X &) = default; }; struct T { const
    X m; }; }
static_assert(!__is_trivially_copyable(s29::T));
namespace s30 { struct X { X &operator=(const X &); X(const X &) = default; }; struct T {
    [[no_unique_address]] const X m; int i; }; }
static_assert(!__is_trivially_copyable(s30::T));
namespace s31 { struct X { int i; X &operator=(const X &); X(const X &) = default; }; struct T {
    int i; const X m[0]; }; }
static_assert(!__is_trivially_copyable(s31::T));
namespace s32 { struct X { int i; X &operator=(const X &); X(const X &) = default; }; struct T {
    int i; static const X m; }; }
static_assert(__is_trivially_copyable(s32::T));
namespace s33 { struct T { int i = 3; }; }
static_assert(__is_trivially_copyable(s33::T));
namespace s34 { struct X { int i = 1; X &operator=(const X &); X(const X &) = default; X() =
    default; }; struct T { const X m{}; }; }
static_assert(!__is_trivially_copyable(s34::T));

// Constrained members.
namespace s101 { template <class Z> struct Q { int i; Q(const Q &) = default; Q &operator=(const
    Q &) requires false; }; using T = Q<int>; }
static_assert(only_clang_says_no(__is_trivially_copyable(s101::T)));
namespace s102 { template <class Z> struct Q { int i; Q(const Q &) = default; Q &operator=(const
    Q &) requires false; Q &operator=(const Q &) = default; }; using T = Q<int>; }
static_assert(__is_trivially_copyable(s102::T));
namespace s103 { template <class Z> struct Q { int i; Q(const Q &) = default; Q &operator=(const
    Q &) requires false = default; }; using T = Q<int>; }
static_assert(only_clang_says_no(__is_trivially_copyable(s103::T)));
namespace s104 { template <class Z> struct Q { int i; Q(const Q &) = default; Q &operator=(const
    Q &) requires false = default; Q &operator=(const Q &); }; using T = Q<int>; }
static_assert(!__is_trivially_copyable(s104::T));
namespace s105 { template <class Z> struct Q { int i; Q(const Q &) = default; Q &operator=(const
    Q &); Q &operator=(const Q &) requires true = default; }; using T = Q<int>; }
static_assert(__is_trivially_copyable(s105::T));
namespace s106 { template <class Z> struct Q { int i; Q(const Q &) = default; Q &operator=(const
    Q &) = default; Q &operator=(const Q &) requires true; }; using T = Q<int>; }
static_assert(!__is_trivially_copyable(s106::T));
namespace s107 { template <class Z> struct Q { int i; Q(const Q &) = default; Q &operator=(const
    Q &); Q &operator=(const Q &) requires true = delete; }; using T = Q<int>; }
#ifdef __clang__
static_assert(__is_trivially_copyable(s107::T));
#endif
namespace s108 { template <class Z> struct Q { int i; Q(const Q &) = default; Q &operator=(const
    Q &) = default; Q &operator=(const Q &) requires true = delete; }; using T = Q<int>; }
static_assert(__is_trivially_copyable(s108::T));
namespace s109 { template <class Z> struct Q { int i; Q(const Q &) requires false; Q(const Q &)
    = default; }; using T = Q<int>; }
static_assert(__is_trivially_copyable(s109::T));
namespace s110 { template <class Z> struct Q { int i; Q(const Q &); Q(const Q &) requires true =
    default; }; using T = Q<int>; }
static_assert(__is_trivially_copyable(s110::T));
namespace s111 { template <class Z> struct Q { int i; Q(const Q &); Q(const Q &) requires true =
    delete; Q(Q &&) = default; }; using T = Q<int>; }
#ifdef __clang__
static_assert(__is_trivially_copyable(s111::T));
#endif
namespace s112 { template <class Z> struct Q { int i; Q(const Q &) requires false = default; };
    using T = Q<int>; }
static_assert(only_clang_says_no(__is_trivially_copyable(s112::T)));
namespace s113 { template <class Z> struct Q { int i; Q(const Q &) requires false = default; Q(Q
    &&) requires false = default; Q &operator=(const Q &) requires false = default; Q
    &operator=(Q &&) requires false = default; }; using T = Q<int>; }
#ifdef __clang__
static_assert(!__is_trivially_copyable(s113::T));
#endif
namespace s114 { template <class Z> struct Q { int i; ~Q(); ~Q() requires true = default; };
    using T = Q<int>; }
static_assert(__is_trivially_copyable(s114::T));
namespace s115 { template <class Z> struct Q { int i; ~Q() requires false; ~Q() = default; };
    using T = Q<int>; }
static_assert(__is_trivially_copyable(s115::T));
namespace s116 { template <class Z> struct Q { int i; ~Q() = default; ~Q() requires true =
    delete; }; using T = Q<int>; }
static_assert(__is_trivially_copyable(s116::T));
namespace s117 { template <class Z> struct Q { int i; Q(); Q() requires true = default; }; using
    T = Q<int>; }
static_assert(__is_trivially_copyable(s117::T));
namespace s118 { template <class Z> struct Q { int i; Q() requires false = default; }; using T =
    Q<int>; }
static_assert(__is_trivially_copyable(s118::T));
namespace s119 { template <class Z> struct Q { int i; Q(); Q() requires true = delete; }; using
    T = Q<int>; }
static_assert(__is_trivially_copyable(s119::T));
namespace s120 { template <class Z> struct XX { int i; XX(const XX &) = default; XX
    &operator=(const XX &); XX &operator=(const XX &) requires true = default; }; using X =
    XX<int>; struct T { const X m; }; }
static_assert(only_clang_says_no(__is_trivially_copyable(s120::T)));
namespace s121 { template <class Z> struct XX { int i; XX(const XX &) = default; XX
    &operator=(const XX &) requires false; XX &operator=(const XX &) = default; }; using X =
    XX<int>; struct T { const X m; }; }
static_assert(only_clang_says_no(__is_trivially_copyable(s121::T)));
namespace s122 { template <class Z> struct Q { int i; Q(const Q &) = default; Q &operator=(const
    Q &) = default; Q &operator=(Q &) requires true; }; using T = Q<int>; }
static_assert(!__is_trivially_copyable(s122::T));
