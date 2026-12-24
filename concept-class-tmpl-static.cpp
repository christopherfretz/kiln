template<class T> T &&DV() noexcept;
template<class> struct Tr { using type = int; };
#ifdef FLIP
template<> struct Tr<int> { using type = char; };
#endif
using TI = typename Tr<int>::type;
enum G : TI {}; template<class T> struct Q { static constexpr bool value = sizeof(G) == 4; };
template<class V> concept Kc = Q<V>::value;
template<class T> using A = int[Kc<T> ? 2 : 1];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
