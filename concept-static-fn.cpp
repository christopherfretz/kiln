template<class T> T &&DV() noexcept;
template<class T> constexpr int n = 4;
#ifdef FLIP
template<> constexpr int n<int> = 1;
#endif
struct S { static constexpr int k() { return n<int>; } };
template<class V> concept Kc = S::k() == 4;
template<class T> using A = int[Kc<T> ? 2 : 1];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
