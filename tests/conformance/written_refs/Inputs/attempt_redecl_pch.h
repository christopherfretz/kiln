namespace n {
struct K {};
template <class T> struct O {};
template <class T> int toJSON(const O<T> &);
} // namespace n
template <class T, class = decltype(toJSON(*(const T *)nullptr))> constexpr bool probe(int) { return true; }
template <class T> constexpr bool probe(...) { return false; }
inline bool a1 = probe<n::K>(0);
