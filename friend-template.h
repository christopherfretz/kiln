template<class T> struct K { template<class U> friend int probe(K, U, int); template<class U> friend int probe(K, U, int = 1) { return 1; } T v; };
template<class T> constexpr int call = requires(T t) { probe(t, 0); } ? 7 : 2;
constexpr int c = call<K<int>>;
inline K<long> k;
