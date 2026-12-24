template<class T> T &&DV() noexcept;
template<class> struct Z { Z() noexcept; };
#ifdef FLIP
template<> struct Z<int> { Z(); };
#endif
struct K : Z<int> {};
template<class V> concept Kc = noexcept(K());
template<class T> using A = int[Kc<T> ? 2 : 1];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
