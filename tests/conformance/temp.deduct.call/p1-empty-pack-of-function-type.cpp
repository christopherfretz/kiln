// [temp.deduct.type]/10: a pack that the parameter list of a function type
// deduced as empty is deduced, as one of a template argument list. A trailing
// function parameter pack that takes an argument does not match it, and the
// template drops out before its function type is formed: `OnlyEmpty` would be
// an error outside the immediate context (one specialization for each call).
//@ std: c++20
//@ expect: compile-ok
template <class...> struct List {};
template <class> struct Tup {};
template <class A, class B> struct Pair {};
template <int, class... P> struct OnlyEmpty { static_assert(sizeof...(P) == 0); using type = char; };
void f0();
void f1(int);
struct C { int m(); };

namespace pointer {
template <class... P> typename OnlyEmpty<1, P...>::type f(void (*)(P...), P &&...);
template <class... P> typename OnlyEmpty<2, P...>::type g(void (*)(P...), P...);
template <class... P> typename OnlyEmpty<3, P...>::type h(void (*)(P...), const P &...);
template <class... P> typename OnlyEmpty<4, P...>::type p(void (*)(P...), Pair<P, int> *...);
char (&f(...))[2];
char (&g(...))[2];
char (&h(...))[2];
char (&p(...))[2];
static_assert(sizeof(f(f0)) == 1);
static_assert(sizeof(f(f0, 1)) == 2);
static_assert(sizeof(g(f0, 1)) == 2);
static_assert(sizeof(h(f0, 1)) == 2);
static_assert(sizeof(p(f0, (Pair<int, int> *)nullptr)) == 2);
}

namespace reference {
template <class... P> typename OnlyEmpty<5, P...>::type f(void (&)(P...), P &&...);
char (&f(...))[2];
static_assert(sizeof(f(f0)) == 1);
static_assert(sizeof(f(f0, 1)) == 2);
}

namespace member {
template <class... P> typename OnlyEmpty<6, P...>::type f(int (C::*)(P...), P &&...);
char (&f(...))[2];
static_assert(sizeof(f(&C::m)) == 1);
static_assert(sizeof(f(&C::m, 1)) == 2);
}

namespace after_a_parameter {
template <class... P> typename OnlyEmpty<7, P...>::type f(void (*)(int, P...), P &&...);
char (&f(...))[2];
static_assert(sizeof(f(f1)) == 1);
static_assert(sizeof(f(f1, 1)) == 2);
}

namespace template_argument {
template <class... P> typename OnlyEmpty<8, P...>::type f(Tup<void(P...)>, P &&...);
char (&f(...))[2];
static_assert(sizeof(f(Tup<void()>())) == 1);
static_assert(sizeof(f(Tup<void()>(), 1)) == 2);
}

namespace constraint {
template <class... P> concept Empty = sizeof(typename OnlyEmpty<9, P...>::type) == 1;
template <class... P> requires Empty<P...> char f(void (*)(P...), P &&...);
char (&f(...))[2];
static_assert(sizeof(f(f0)) == 1);
static_assert(sizeof(f(f0, 1)) == 2);
}

// `P` of `void(P...)` inside the pattern of an empty pack is not deduced.
namespace inner {
template <class... Q, class... P> char q(List<Pair<Q, void(P...)>...>, P...);
char (&q(...))[2];
static_assert(sizeof(q(List<>(), 1)) == 1);
}
