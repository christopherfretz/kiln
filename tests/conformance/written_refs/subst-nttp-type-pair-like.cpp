// [temp.param]/6, [temp.arg.nontype]/1, WP-4720: header-free enable_if<...,
// bool>::type NTTP constraints on both member constructor templates (transparent
// inside Deduction: rekeyed to the specialization on success, Deduction key on
// SFINAE failure) and class-template gates (committing Substituted and Failed
// NttpType keys, retiring unkeyed.nttp-type marks).
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-nttp-type-pair-like.refs

template <bool B, class T = void>
struct EnableIf {};
template <class T>
struct EnableIf<true, T> {
    using type = T;
};

template <class T>
struct IsDef {
    static constexpr bool value = __is_constructible(T);
};

template <class T1, class T2>
struct PairLike {
    T1 first;
    T2 second;

    template <
        class U1 = T1,
        class U2 = T2,
        typename EnableIf<IsDef<U1>::value && IsDef<U2>::value, bool>::type = true>
    constexpr PairLike() : first(), second() {}

    template <
        class U1,
        class U2,
        typename EnableIf<__is_constructible(T1, U1) && __is_constructible(T2, U2), bool>::type =
            true>
    constexpr PairLike(U1 a, U2 b) : first(a), second(b) {}
};

template <
    class T1,
    class T2,
    typename EnableIf<__is_constructible(T1) && __is_constructible(T2), bool>::type = true>
struct PairGate {
    static constexpr int ok = 1;
};

template <class...>
using VoidT = void;

template <class T1, class T2, class = void>
struct HasPairGate {
    static constexpr bool value = false;
};
template <class T1, class T2>
struct HasPairGate<T1, T2, VoidT<PairGate<T1, T2>>> {
    static constexpr bool value = true;
};

struct NoDef {
    int v;
    constexpr NoDef(int x) : v(x) {}
};

constexpr PairLike<int, int> p0;
constexpr PairLike<int, int> p1(1, 2);
constexpr PairLike<int, NoDef> p2(1, NoDef(3));

static_assert(__is_constructible(PairLike<int, int>));
static_assert(!__is_constructible(PairLike<int, NoDef>));
static_assert(HasPairGate<int, int>::value);
static_assert(!HasPairGate<int, NoDef>::value);
static_assert(PairGate<int, int>::ok == 1);
static_assert(p0.first == 0 && p1.second == 2 && p2.second.v == 3);
