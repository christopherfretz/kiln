template<class T> T &&DV() noexcept;
struct A1 {}; template<class> struct Pc { using t = int; };
#ifdef FLIP
template<> struct Pc<int> { using t = A1; };
#endif
void ov(typename Pc<int>::t);
template<class V> concept Kc = requires (V v) { ov(v); };
template<class T> using A = int[Kc<T> ? 2 : 1];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
