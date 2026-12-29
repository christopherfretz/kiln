consteval int size() { return sizeof(long); }
template<int N> struct Tag {};
int use() { return size(); }
int same() { return sizeof(Tag<2>); }
