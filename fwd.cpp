// forwarding to a concept (WP-4629) whose answer flips with an edit
template<class T> concept S = requires(T &t) { { t.~T() } noexcept; };
template<class T> struct Q { ~Q() noexcept(false); };
#ifdef SPEC
template<> struct Q<int> { ~Q(); };
#endif
#ifdef BASE
struct B0 { ~B0(); };
#else
struct B0 { ~B0() noexcept(false); };
#endif
template<class T> struct Y : Q<T> {};
struct Z : B0 {};
template<class T> constexpr bool inner = S<T>;
#ifdef INNER
template<> constexpr bool inner<Y<int>> = true;
#endif
template<class T> constexpr bool linked = inner<T>;
template<class T> constexpr bool linked2 = (linked<T>);
template<class T> concept L0 = inner<T>;
template<class T> concept L1 = linked<T>;
template<class T> concept L2 = linked2<T>;
template<class T> constexpr bool part = false;
template<class T> requires S<T> constexpr bool part<T> = true;
template<class T> constexpr bool linkedp = part<T>;
template<class T> concept LP = linkedp<T>;
bool a[] = { L0<Y<int>>, L1<Y<int>>, L2<Y<int>>, LP<Y<int>>, L0<Z>, L1<Z>, L2<Z>, LP<Z> };
