struct Key { int v; };
template<Key K> struct Of { static consteval const Key* get() { return &K; } };
consteval const Key* at() { return Of<Key{2}>::get(); }
const Key* use() { return at(); }
