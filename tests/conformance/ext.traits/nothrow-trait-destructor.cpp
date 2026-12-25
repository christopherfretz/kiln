// [meta.unary.prop]: "the variable definition is known not to throw"
// counts the destructor of the object ([except.spec]/6.2), also of an
// array's elements and of the result of a conversion, where kiln did not
// look at it (WP-5832). LWG 2116 asks whether it should count; every
// compiler counts it for a class, g++ not for an array.
//@ std: c++17
//@ expect: run
//@ skip(gcc): g++ does not count the destructor of an array's elements
struct C { C() noexcept; C(const C &) noexcept; ~C() noexcept(false); };
struct D { D() noexcept; D(const D &) noexcept; ~D(); };
struct E { E() noexcept; E(const E &) noexcept; ~E() = delete; };
struct F { operator C() noexcept; operator D() noexcept; };

static_assert(!__is_nothrow_constructible(C) && !__is_nothrow_constructible(C[2]));
static_assert(!__is_nothrow_constructible(C[2][3]));
static_assert(__is_nothrow_constructible(D) && __is_nothrow_constructible(D[2]));
static_assert(!__is_nothrow_convertible(C, C) && !__is_nothrow_convertible(const C &, C));
static_assert(!__is_nothrow_convertible(F, C) && __is_nothrow_convertible(F, D));
static_assert(__is_nothrow_convertible(D, D) && __is_nothrow_convertible(const D &, D));
static_assert(__is_nothrow_convertible(C &, C &));
static_assert(!__is_convertible(E, E) && !__is_nothrow_convertible(E, E));
static_assert(__is_convertible(C, C) && __is_constructible(C[2]));

template <class T> constexpr int in_template =
    (__is_nothrow_constructible(C[2]) ? 1 : 0) + (__is_nothrow_convertible(C, C) ? 2 : 0) +
    (__is_nothrow_constructible(D[2]) ? 4 : 0) + (__is_nothrow_convertible(D, D) ? 8 : 0);
static_assert(in_template<int> == 12);
template <class T> constexpr int dependent =
    (__is_nothrow_constructible(T[2]) ? 1 : 0) + (__is_nothrow_convertible(T, T) ? 2 : 0);
static_assert(dependent<C> == 0 && dependent<D> == 3);
int main() {}
