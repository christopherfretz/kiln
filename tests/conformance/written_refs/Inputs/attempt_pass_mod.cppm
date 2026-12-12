export module attempt_pass_mod;
export namespace pm {
struct K {};
struct J {};
template <class T> struct O {};
template <class T> int toJSON(const O<T> &);
int toJSON(const J &, long);
} // namespace pm
export template <class T, class = decltype(toJSON(*(const T *)nullptr))> constexpr bool fwd(int) { return true; }
export template <class T> constexpr bool fwd(...) { return false; }
export template <class T, class = decltype(toJSON(*(const T *)nullptr, 0))> constexpr bool rev(int) { return true; }
export template <class T> constexpr bool rev(...) { return false; }
export inline bool in_unit = !fwd<pm::K>(0) && rev<pm::J>(0);
