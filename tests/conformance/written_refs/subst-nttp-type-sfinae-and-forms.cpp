// [temp.param]/6, [temp.arg.nontype]/1, WP-4720: NTTP-type failure keys,
// parent->child delegations, placeholders, parameter packs, and argument
// conversion.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-nttp-type-sfinae-and-forms.refs

struct Base0 {};
template <class T> T mk();

namespace n1 {
struct A : Base0 {};
struct S {
    int x;
    constexpr S(int v) : x(v) {}
};
char f(Base0);
S make_s(Base0);
} // namespace n1

namespace n2 {
struct C : Base0 {};
long long f(Base0);
} // namespace n2

struct Bad {};

template <class T, decltype(f(mk<T>())) N>
struct NT {
    using type = decltype(N);
    static constexpr unsigned n = sizeof(N);
};

// SFINAE failure in PartialMatch -> failed nttp-type
template <class T, class = void>
struct ProbePartial {
    static constexpr int v = 0;
};
template <class T>
struct ProbePartial<T, decltype((void)sizeof(NT<T, 0>))> {
    static constexpr int v = 1;
};
static_assert(ProbePartial<n1::A>::v == 1);
static_assert(ProbePartial<Bad>::v == 0);

// SFINAE failure in Satisfaction -> failed nttp-type
template <class T>
concept ProbeSat = requires { typename NT<T, 0>; };
static_assert(ProbeSat<n1::A>);
static_assert(!ProbeSat<Bad>);

// SFINAE failure in Deduction -> Alias -> failed nttp-type
template <class T>
using ProbeAlias = NT<T, 0>;
template <class T>
constexpr int via_alias(int, ProbeAlias<T> * = nullptr) {
    return 1;
}
template <class T>
constexpr int via_alias(long) {
    return 0;
}
static_assert(via_alias<n1::A>(0) == 1);
static_assert(via_alias<Bad>(0) == 0);

// SFINAE failure in Deduction -> DefaultArg -> failed nttp-type
template <class T, class = NT<T, 0>>
struct ProbeDefault {};
template <class T>
constexpr int via_default(int, ProbeDefault<T> * = nullptr) {
    return 1;
}
template <class T>
constexpr int via_default(long) {
    return 0;
}
static_assert(via_default<n1::A>(0) == 1);
static_assert(via_default<Bad>(0) == 0);

// SFINAE failure in explicit function-template argument -> failed nttp-type
template <class T, decltype(f(mk<T>())) N>
constexpr int fn_explicit(int) {
    return sizeof(N);
}
template <class T, int N>
constexpr int fn_explicit(long) {
    return -1;
}
static_assert(fn_explicit<n1::A, 0>(0) == sizeof(char));
static_assert(fn_explicit<Bad, 0>(0) == -1);

// Nested NttpType -> NttpType (type-only to avoid dependent-value miss)
template <class T, typename NT<T, 0>::type M>
struct NestedNT {
    static constexpr unsigned m = sizeof(M);
};
template <class T>
concept ProbeNested = requires { typename NestedNT<T, 0>; };
static_assert(ProbeNested<n1::A>);
static_assert(!ProbeNested<Bad>);

// Placeholders: bare auto, simple constrained auto, dependent constrained auto
template <class A, class B>
concept Same = __is_same(A, B);
template <class T>
concept Integral = __is_same(T, int) || __is_same(T, char);

template <class T, auto N>
struct BareAuto {};
template <class T, Integral auto N>
struct SimpleConstrainedAuto {};
template <class T, Same<decltype(f(mk<T>()))> auto N>
struct DepConstrainedAuto {};

BareAuto<n1::A, 0> ba;
SimpleConstrainedAuto<n1::A, 0> sca;
DepConstrainedAuto<n1::A, 'a'> dca;

// NTTP parameter packs (0, 1, 2 elements) and expanded member pack
template <class T, decltype(f(mk<T>()))... Ns>
struct Pack {
    static constexpr unsigned count = sizeof...(Ns);
};
static_assert(Pack<n1::A>::count == 0);
static_assert(Pack<n1::A, 'a'>::count == 1);
static_assert(Pack<n1::A, 'a', 'b'>::count == 2);

template <class... Ts>
struct OuterPack {
    template <decltype(f(mk<Ts>()))... Ns>
    struct Inner {
        static constexpr unsigned count = sizeof...(Ns);
    };
};
static_assert(OuterPack<n1::A, n2::C>::Inner<'a', 1LL>::count == 2);

// Structural class NTTP type + argument conversion via constexpr constructor
template <class T, decltype(make_s(mk<T>())) N>
struct ClassNttp {
    static constexpr int v = N.x;
};
static_assert(ClassNttp<n1::A, 42>::v == 42);
