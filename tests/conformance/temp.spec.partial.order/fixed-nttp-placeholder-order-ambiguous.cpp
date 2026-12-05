// [temp.deduct.type]/20. The corresponding fixed parameter of the
// template-id governs ordering, including a fixed lvalue reference.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ skip(gcc): GCC chooses the decltype(auto) partial specialization
//@ diag: 26:20 error "ambiguous partial specializations of 'M<"
//@ diag: 24:25 note "partial specialization matches [with x = C{1}]"
//@ diag: 25:35 note "partial specialization matches [with x = C{1}]"
//@ diag: 35:20 error "ambiguous partial specializations of 'M<"
//@ diag: 33:26 note "partial specialization matches [with x = reference::i]"
//@ diag: 34:35 note "partial specialization matches [with x = reference::i]"
//@ diag: 43:20 error "ambiguous partial specializations of 'M<"
//@ diag: 41:25 note "partial specialization matches [with x = 1]"
//@ diag: 42:35 note "partial specialization matches [with x = 1]"
//@ diag: 51:20 error "ambiguous partial specializations of 'M<"
//@ diag: 49:25 note "partial specialization matches [with x = 1]"
//@ diag: 50:35 note "partial specialization matches [with x = 1]"

namespace structural {
struct C { int n; };
template<C q> struct K;
template<class> struct M;
template<auto x> struct M<K<x>> { static constexpr int value = 1; };
template<decltype(auto) x> struct M<K<x>> { static constexpr int value = 2; };
int get() { return M<K<C{1}>>::value; }
}

namespace reference {
int i;
template<int &q> struct E;
template<class> struct M;
template<auto &x> struct M<E<x>> { static constexpr int value = 1; };
template<decltype(auto) x> struct M<E<x>> { static constexpr int value = 2; };
int get() { return M<E<i>>::value; }
}

namespace substituted {
template<class T, T q> struct D;
template<class> struct M;
template<auto x> struct M<D<int, x>> { static constexpr int value = 1; };
template<decltype(auto) x> struct M<D<int, x>> { static constexpr int value = 2; };
int get() { return M<D<int, 1>>::value; }
}

namespace integral {
template<int q> struct D;
template<class> struct M;
template<auto x> struct M<D<x>> { static constexpr int value = 1; };
template<decltype(auto) x> struct M<D<x>> { static constexpr int value = 2; };
int get() { return M<D<1>>::value; }
}
