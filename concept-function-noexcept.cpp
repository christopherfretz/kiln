template<class T> T &&DV() noexcept;
template<class T> constexpr int n = 4;
#ifdef FLIP
template<> constexpr int n<int> = 1;
#endif
void k() noexcept(n<int> == 4);
template<class V> concept Kc = noexcept(k());
template<class T> using A = int[Kc<T> ? 2 : 1];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
