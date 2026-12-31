namespace acme {
static constexpr int half = 8;
template <const int &S> int get() { return S; }
namespace {
constexpr int half = 8;
int read() { return get<half>(); }
}
int use() { return read(); }
}
