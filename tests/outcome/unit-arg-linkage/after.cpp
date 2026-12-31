namespace acme {
inline constexpr int half = 8;
template <const int &S> int get() { return S; }
int use() { return get<half>(); }
}
