namespace legacy {
static constexpr int half = 8, full = 8;
template <const int &S> int get() { return S; }
int use() { return get<half>(); }
}
