// Module unit of subst-spelling-module-image.cpp (WP-5118): `w1_t` and
// `w2_t` share `pair_t`'s default key (order-dependent); `MappedN` maps
// `CN` with a hole before a non-type parameter's type and its default, and
// `MappedD` `CD` with a default before the hole. The non-type parameter's
// type is not a decltype: the image does not carry a dependent decltype in
// a template parameter's declaration.
export module spelling_mod;
export {
template<class T> T &&declval();
template<class T> struct Id { using type = T; };
template<class T> using id_t = typename Id<T>::type;
template<class... Ts> using first_t = typename Id<void (*)(Ts...)>::type;
template<class T, class U = Id<T *>> using pair_t = Id<void (*)(T, U)>;
using C = pair_t<int, decltype(declval<long>())>;
using D = first_t<int, id_t<char>, decltype(declval<short>())>;
template<class T> struct Use { using X = pair_t<T>; using Y = first_t<T, id_t<T>>; };
template<class A> using w1_t = pair_t<A *>;
template<class B> using w2_t = pair_t<B *>;
struct Z { using type = int; };
template<class T, class U, typename Id<T *>::type N = nullptr>
concept CN = sizeof(T) == 1 || sizeof(U) == 0;
template<class T> concept MappedN = CN<T, typename T::missing>;
template<class T> requires MappedN<T> int f(T);
using R = decltype(f(Z{}));
template<class T, class D = Id<T *>, class U = typename T::missing>
concept CD = sizeof(D) != 0 || sizeof(U) == 0;
template<class T> concept MappedD = CD<T>;
template<class T> requires MappedD<T> int h(T);
using H = decltype(h(Z{}));
}
