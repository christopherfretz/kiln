namespace old {
static constexpr int half = 8;
}
namespace app {
template <const int &V> int get() { return V; }
int use() { return get<old::half>(); }
}
