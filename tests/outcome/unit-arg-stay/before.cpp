namespace old {
static constexpr int half = 8;
template <const int &V> int get() { return V; }
int use() { return get<half>(); }
}
