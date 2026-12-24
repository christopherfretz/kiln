// [over.match.class.deduct]/3, [temp.constr.normal]/1.4 at level 19: no atom
// names the parameter with the invalid argument, so ordering the guides of
// the alias template is no error (clang 22 and GCC reject).
//@ std: c++20
//@ expect: compile-ok
//@ requires: clang<22
struct Y { static constexpr bool v = true; };
struct Z {};
template <class T> concept V = T::v;
template <class T> concept Any = true;
template <class A, class T> concept Nx = Any<typename A::x>;
template <class T> struct G { G(T, int); };
template <class T> requires (Nx<Z, T> || V<T>) G(T, int) -> G<T>;
template <class T> using A = G<T>;
template <class T> struct Is { static constexpr bool ok = false; };
template <class T> struct Is<G<T>> { static constexpr bool ok = true; };
static_assert(Is<decltype(A{Y{}, 1})>::ok);
static_assert(Is<decltype(G{Y{}, 1})>::ok);
