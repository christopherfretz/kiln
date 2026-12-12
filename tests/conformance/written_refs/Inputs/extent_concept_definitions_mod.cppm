export module extent_concept_definitions_mod;
export template <class T, T V> struct IC { static constexpr T value = V; };
export template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
export struct Meta {};
export struct Other {}; export int g(int); export long g(long);
export constexpr bool vb = noexcept(W<long>());
export template <class U> concept C1 = noexcept(W<long>()) && sizeof(U) > 0;
export template <class U> concept C2 = []() -> bool { return noexcept(W<long>()); }() && sizeof(U) > 0;
export template <class U> concept C3 = ([](auto...) { return noexcept(W<long>()); })() && sizeof(U) > 0;
export template <class U> concept CD = sizeof(U) > 0 && requires(U u) { u + 1; } && sizeof(g(U{})) == sizeof(int);
export template <bool B, class X> constexpr bool h(X) { return B; }
export template <class U> concept C5 = requires (U u) { requires noexcept(W<long>()) && sizeof(u) > 0; };
export template <class U> concept C6 = h<noexcept(W<long>())>(U{});
export template <class U> concept CE = requires (U u) { requires sizeof(u) > 0; } && h<(sizeof(U) > 0)>(U{});
static_assert(!C1<int> && !C2<int> && !C3<int> && CD<int>);
static_assert(!C5<int> && !C6<int> && CE<int>);
