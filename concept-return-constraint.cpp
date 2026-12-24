template<class T> T &&DV() noexcept;
template<class> struct Tr { using type = int; };
#ifdef FLIP
template<> struct Tr<int> { using type = char; };
#endif
using TI = typename Tr<int>::type;
TI ov(int); template<class T, class U> concept Sm = __is_same(T, U);
template<class V> concept Kc = requires (V v) { { ov(v) } -> Sm<int>; };
template<class T> using A = int[Kc<T> ? 2 : 1];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
