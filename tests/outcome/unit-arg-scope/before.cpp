namespace legacy {
static constexpr int half = 8;
template <const int &S> int get() { return S; }
namespace {
int read() { return get<half>(); }
constexpr int half = 8;
}
int use() { return read(); }
}
