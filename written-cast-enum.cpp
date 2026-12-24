template<class T> T &&DV() noexcept;
template<class T> concept Any = true;
template<class> struct Tr { using type = int; };
#ifdef FLIP
template<> struct Tr<int> { using type = char; };
#endif
using TI = typename Tr<int>::type;
enum G : TI {};
template<class V> char (&f(V u))[2] requires (Any<V> && sizeof((G)V()) == 4);
char (&f(...))[1];
template<class T> using A = int[sizeof(f(DV<T>()))];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
