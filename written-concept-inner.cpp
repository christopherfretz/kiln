template<class T> T &&DV() noexcept;
template<class> struct Tr { using type = int; };
#ifdef FLIP
template<> struct Tr<int> { using type = char; };
#endif
template<class T> concept Kq = sizeof(typename Tr<T>::type) == 4;
template<class V> char (&f(V u))[2] requires (Kq<int>);
char (&f(...))[1];
template<class T> using A = int[sizeof(f(DV<T>()))];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
