template<class T> T &&DV() noexcept;
template<class T> constexpr int n = 4;
#ifdef FLIP
template<> constexpr int n<int> = 1;
#endif
constexpr int operator""_k(unsigned long long) { return n<int>; }
template<class V> concept Kc = 1_k == 4;
template<class T> using A = int[Kc<T> ? 2 : 1];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
