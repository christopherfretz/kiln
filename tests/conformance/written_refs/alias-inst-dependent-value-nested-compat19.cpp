// An alias around an alias whose argument is instantiation-dependent and has
// a value (spec/ast.md §18.14, WP-5845). At clang compat 19 `Qt<Et<...>>` is
// dependent only as written: its canonical argument is that of the ordinary
// `Qt<long>`, so it must not be the entry a later `Qt<long>` is taken from,
// which would then have no `alias:Qt<long>` key. One and two levels, a pack
// in the outer alias, a plain type argument, and the ordinary use before
// (`Bt`) and after.
//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-inst-dependent-value-nested-compat19.refs
template <class...> using V = void;
struct A { int x; };
template <bool, class T> struct E {};
template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
template <class T> struct Q { using type = T; };
template <class T> using Qt = typename Q<T>::type;
template <class T> using Q2 = typename Q<Qt<T>>::type;
template <class T> using Q3 = typename Q<T>::type;
template <class T> using Bt = typename Q<T>::type;
template <class T, class...> struct Fi { using type = T; };
template <class... T> using Lt = typename Fi<T...>::type;

template <class T, class U = Qt<Et<sizeof(V<decltype(T::x)> *) != 0, long>>> struct One { U u; };
static_assert(sizeof(One<A>) == 8);
template <class T, class U = Q2<Qt<Et<sizeof(V<decltype(T::x)> *) != 0, char>>>> struct Two { U u; };
static_assert(sizeof(Two<A>) == 1);
template <class T, class U = Lt<Et<sizeof(V<decltype(T::x)> *) != 0, long>, char>> struct Pack { U u; };
static_assert(sizeof(Pack<A>) == 8);
template <class T, class U = Q3<V<decltype(T::x)> *>> struct Plain { U u; };
static_assert(sizeof(Plain<A>) == 8);
Bt<long> before;
template <class T, class U = Bt<Et<sizeof(V<decltype(T::x)> *) != 0, long>>> struct Before { U u; };
static_assert(sizeof(Before<A>) == 8);
Qt<long> after;
Lt<long, char> after_pack;
Q3<void *> after_plain;
