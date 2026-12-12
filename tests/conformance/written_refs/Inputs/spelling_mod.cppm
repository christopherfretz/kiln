// Module unit of subst-spelling-module-image.cpp (WP-5118).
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
}
