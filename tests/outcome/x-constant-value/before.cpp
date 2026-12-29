consteval int size() { return sizeof(int); }
template<int N> struct Tag {};
int use() { return size(); }
int same() { return sizeof(Tag<2>); }
