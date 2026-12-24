template<class T> T &&DV() noexcept;
template<class> struct Y { using t = int; static constexpr int k = 4; static constexpr int fk() { return 4; } };
#ifdef FLIP
template<> struct Y<int> { using t = char; static constexpr int k = 1; static constexpr int fk() { return 1; } };
#endif
struct S : Y<int> {};
template<class V> char (&f(V u))[2] requires (sizeof(S::t) == 4);
char (&f(...))[1];
template<class T> using A = int[sizeof(f(DV<T>()))];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
