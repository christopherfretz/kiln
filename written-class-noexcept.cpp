template<class T> T &&DV() noexcept;
template<class> struct Z { Z() noexcept; };
#ifdef FLIP
template<> struct Z<int> { Z(); };
#endif
struct K : Z<int> {};
template<class V> char (&f(V u))[2] requires (noexcept(K()));
char (&f(...))[1];
template<class T> using A = int[sizeof(f(DV<T>()))];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
