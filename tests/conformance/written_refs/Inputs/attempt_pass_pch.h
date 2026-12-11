namespace n {
struct K {};
struct J {};
template <class T> struct O {};
template <class T> int toJSON(const O<T> &);
int toJSON(const J &, long);
} // namespace n
template <class T, class = decltype(toJSON(*(const T *)nullptr))> constexpr bool fwd(int) { return true; }
template <class T> constexpr bool fwd(...) { return false; }
template <class T, class = decltype(toJSON(*(const T *)nullptr, 0))> constexpr bool rev(int) { return true; }
template <class T> constexpr bool rev(...) { return false; }
static_assert(!fwd<n::K>(0), "first");
static_assert(rev<n::J>(0), "first");
