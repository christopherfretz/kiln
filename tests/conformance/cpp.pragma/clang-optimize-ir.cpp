// [cpp.pragma]/1: '#pragma clang optimize off' / 'on' (and '_Pragma') applies
// implicit 'optnone' (noinline optnone) to subsequent function definitions:
// free functions, in-class and out-of-line member functions, explicitly
// defaulted special members, lambdas, and template patterns at point of
// definition (inherited by specializations), silently skipping functions with
// always_inline, minsize, or existing optnone. WP-4111.
//@ expect: ir
//@ args: -O2 -Xclang -disable-llvm-passes
//@ std: c++20
#define OFF off
#define ON on

// 1. Free functions, macro expansion, _Pragma, toggle (not stack).
#pragma clang optimize OFF
int f_off(int x) { return x + 1; }
#pragma clang optimize off
#pragma clang optimize ON
int f_after_one_on(int x) { return x + 2; }

_Pragma("clang optimize OFF")
int f_op_off(int x) { return x + 3; }
_Pragma("clang optimize ON")
int f_op_on(int x) { return x + 4; }

// 2. Declaration vs definition.
#pragma clang optimize off
int decl_off_def_on(int x);
#pragma clang optimize on
int decl_off_def_on(int x) { return x + 5; }

int decl_on_def_off(int x);
#pragma clang optimize off
int decl_on_def_off(int x) { return x + 6; }
#pragma clang optimize on

// 3. Members, defaulted members, implicit members, lambdas.
struct NonTriv { NonTriv(); ~NonTriv(); };
struct A {
    NonTriv nt;
    int m_out(int x);
    A();
    ~A();
};
#pragma clang optimize off
int A::m_out(int x) { return x + 10; }
A::A() = default;
A::~A() = default;
struct B {
    NonTriv nt;
    int m_in(int x) {
        auto delayed_lam = [](int y) { return y + 1; };
        return delayed_lam(x);
    }
    B() = default;
    ~B() = default;
};
struct Impl { NonTriv nt; };
auto global_lam = [](int x) { return x + 11; };
auto glam_off = [](auto x) { return x + 12; };
int use_local_lam(int x) {
    auto local_lam = [](int y) { return y + 13; };
    return local_lam(x) + global_lam(x);
}
#pragma clang optimize on
auto glam_on = [](auto x) { return x + 14; };

// 4. Templates: point of definition vs point of instantiation.
#pragma clang optimize off
template<typename T>
T tmpl_def_off(T x) { return x + 20; }

template<typename T>
struct BoxOff {
    T get(T x) { return x + 21; }
};
#pragma clang optimize on

template<typename T>
T tmpl_def_on(T x) { return x + 22; }

template<typename T>
struct BoxOn {
    T get(T x) { return x + 23; }
    T out_off(T x);
};
#pragma clang optimize off
template<typename T>
T BoxOn<T>::out_off(T x) { return x + 24; }
#pragma clang optimize on

// Forward-declared template instantiated before out-of-line def in optimize off.
template<typename T> T fwd_tmpl(T x);
int call_fwd(int x) { return fwd_tmpl(x); }
#pragma clang optimize off
template<typename T> T fwd_tmpl(T x) { return x + 25; }
#pragma clang optimize on

// Explicit specializations and explicit instantiations.
template<typename T> T spec_on_tmpl(T x) { return x; }
#pragma clang optimize off
template<> int spec_on_tmpl<int>(int x) { return x + 30; }
#pragma clang optimize on

#pragma clang optimize off
template<typename T> T spec_off_tmpl(T x) { return x; }
#pragma clang optimize on
template<> int spec_off_tmpl<int>(int x) { return x + 31; }

template<typename T> T expl_on_tmpl(T x) { return x + 32; }
#pragma clang optimize off
template int expl_on_tmpl<int>(int);
#pragma clang optimize on

#pragma clang optimize off
template<typename T> T expl_off_tmpl(T x) { return x + 33; }
#pragma clang optimize on
template int expl_off_tmpl<int>(int);

// 5. Attribute interactions (always_inline, minsize, optnone, noinline, inline, constexpr).
__attribute__((always_inline)) int prior_ai(int x);
#pragma clang optimize off
int prior_ai(int x) { return x + 40; }
__attribute__((always_inline)) int f_ai(int x) { return x + 41; }
__attribute__((minsize)) int f_ms(int x) { return x + 42; }
__attribute__((optnone)) int f_on(int x) { return x + 43; }
__attribute__((noinline)) int f_ni(int x) { return x + 44; }
inline int f_inl(int x) { return x + 45; }
constexpr int f_ce(int x) { return x + 46; }
#pragma clang optimize on

#pragma clang attribute push(__attribute__((always_inline)), apply_to=function)
#pragma clang optimize off
int f_pragma_ai(int x) { return x + 47; }
#pragma clang optimize on
#pragma clang attribute pop

int call_from_on(int x) {
    A a;
    B b;
    Impl im;
    BoxOff<int> bo;
    BoxOn<int> bn;
    return a.m_out(x) + b.m_in(x) + glam_off(x) + tmpl_def_off(x)
         + bo.get(x) + bn.out_off(x) + spec_on_tmpl(x) + spec_off_tmpl(x)
         + prior_ai(x) + f_ai(x) + f_ms(x) + f_on(x) + f_ni(x)
         + f_inl(x) + f_ce(x) + f_pragma_ai(x);
}

#pragma clang optimize off
int call_from_off(int x) {
    BoxOn<int> bn;
    return tmpl_def_on(x) + bn.get(x) + glam_on(x);
}
#pragma clang optimize on
