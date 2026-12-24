template<class T> T &&DV() noexcept;
template<class T> constexpr int n = 4;
#ifdef FLIP
template<> constexpr int n<int> = 1;
#endif
template<class... T> struct Pk { static constexpr int s = n<int>; };
template<class V> char (&f(V u))[2] requires (Pk<V>::s == 4);
char (&f(...))[1];
template<class T> using A = int[sizeof(f(DV<T>()))];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
