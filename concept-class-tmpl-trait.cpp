template<class T> T &&DV() noexcept;
template<class> struct W {}; template<class T> struct Q { static constexpr bool value = __is_empty(T); };
#ifdef FLIP
template<> struct Q<int> { static constexpr bool value = true; };
#endif
template<class V> concept Kc = !Q<V>::value;
template<class T> using A = int[Kc<T> ? 2 : 1];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
