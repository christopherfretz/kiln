template<class T> T &&DV() noexcept;
struct A1 {}; template<class> struct Pc { using t = int; };
#ifdef FLIP
template<> struct Pc<int> { using t = A1; };
#endif
void ov(typename Pc<int>::t);
template<class V> char (&f(V u))[2] requires (requires (V v) { ov(v); });
char (&f(...))[1];
template<class T> using A = int[sizeof(f(DV<T>()))];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
