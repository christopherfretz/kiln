namespace n {
struct K {};
struct W {};
int g(const W &);
} // namespace n
template <class T, class = decltype(g(*(const T *)nullptr))> constexpr bool probe(int) { return true; }
template <class T> constexpr bool probe(...) { return false; }
inline bool a1 = probe<n::K>(0);
