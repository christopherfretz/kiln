template<class T> T &&DV() noexcept;
template<class> struct Tr { using type = int; };
#ifdef FLIP
template<> struct Tr<int> { using type = char; };
#endif
using TI = typename Tr<int>::type;
struct O {}; TI operator+(O, int);
template<class V> char (&f(V u))[2] requires (sizeof(O() + V()) == 4);
char (&f(...))[1];
template<class T> using A = int[sizeof(f(DV<T>()))];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
