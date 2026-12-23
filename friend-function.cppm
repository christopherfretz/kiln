export module m;
export template<class T> struct K { friend int probe(K, int); friend int probe(K, int = 1) { return 1; } T v; };
export template<class T> constexpr int call = requires(T t) { probe(t); } ? 7 : 2;
export constexpr int c = call<K<int>>;
export inline K<long> k;
