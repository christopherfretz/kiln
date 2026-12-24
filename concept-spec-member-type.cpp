template<class T> T &&DV() noexcept;
template<class> struct Y { using t = int; static constexpr int k = 4; static constexpr int fk() { return 4; } };
#ifdef FLIP
template<> struct Y<int> { using t = char; static constexpr int k = 1; static constexpr int fk() { return 1; } };
#endif

template<class V> concept Kc = sizeof(typename Y<int>::t) == 4;
template<class T> using A = int[Kc<T> ? 2 : 1];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
