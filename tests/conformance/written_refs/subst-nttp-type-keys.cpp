// [temp.param]/6, [temp.arg.nontype]/1, WP-4720: keyed NTTP-type substitution
// records across class, variable, alias, function, member, and redeclared
// templates, including ADL rebinding under -DPROOF.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-nttp-type-keys.refs

struct Base0 {};
template <class T> T mk();

namespace n1 {
#ifndef PROOF
struct A : Base0 {};
#endif
struct D : Base0 {};
char f(Base0);
} // namespace n1

namespace n2 {
#ifdef PROOF
struct A : Base0 {};
#endif
struct C : Base0 {};
long long f(Base0);
} // namespace n2

#ifdef PROOF
using ProbeA = n2::A;
#else
using ProbeA = n1::A;
#endif

template <class T, decltype(f(mk<T>())) N>
struct NT {
    static constexpr unsigned n = sizeof(N);
};

NT<ProbeA, 0> a;
NT<n1::D, 0> d;
NT<n2::C, 0> c;

#ifdef PROOF
static_assert(NT<ProbeA, 0>::n == sizeof(long long));
#else
static_assert(NT<ProbeA, 0>::n == sizeof(char));
#endif
static_assert(NT<n1::D, 0>::n == sizeof(char));
static_assert(NT<n2::C, 0>::n == sizeof(long long));

template <class T, decltype(f(mk<T>())) N>
constexpr unsigned nt_v = sizeof(N);
static_assert(nt_v<n1::D, 0> == sizeof(char));
static_assert(nt_v<n2::C, 0> == sizeof(long long));

template <class T, decltype(f(mk<T>())) N>
using NT_t = decltype(N);
static_assert(sizeof(NT_t<n1::D, 0>) == sizeof(char));
static_assert(sizeof(NT_t<n2::C, 0>) == sizeof(long long));

template <class T, decltype(f(mk<T>())) N>
constexpr unsigned nt_fn() {
    return sizeof(N);
}
static_assert(nt_fn<n1::D, 0>() == sizeof(char));
static_assert(nt_fn<n2::C, 0>() == sizeof(long long));

template <class Outer>
struct Box {
    template <class T, decltype(f(mk<T>())) N>
    struct Mem {
        static constexpr unsigned n = sizeof(N);
    };
};
static_assert(Box<int>::Mem<n1::D, 0>::n == sizeof(char));

template <class T, decltype(f(mk<T>())) N>
struct Redec;
template <class T, decltype(f(mk<T>())) N>
struct Redec {
    static constexpr unsigned n = sizeof(N);
};
static_assert(Redec<n1::D, 0>::n == sizeof(char));
