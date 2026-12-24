// [temp.res.general]/6, [temp.alias]/2: the value of the alias argument names
// `E<false, long>`, which has no `type`, so the base class of `D`
// is ill-formed when `D<A>` is used (WP-5845).
//@ expect: compile-fail
//@ std: c++17
//@ diag: 12:28 error "no type named 'type' in 'E<false, B>'"
//@ diag: 14:31 note "in instantiation of template type alias 'Et' requested here"
template <class...> using V = void;
struct A { int x; };
template <bool, class T> struct E {};
template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
struct B { long a; };
template <class T> struct D : Et<sizeof(V<decltype(T::x)> *) == 0, B> {};
int n = sizeof(D<A>);
