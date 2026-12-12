export module attempt_redecl_mod;
export namespace rm {
struct K {};
template <class T> struct O {};
template <class T> int toJSON(const O<T> &);
} // namespace rm
export template <class T, class = decltype(toJSON(*(const T *)nullptr))> constexpr bool probe(int) { return true; }
export template <class T> constexpr bool probe(...) { return false; }
export inline bool in_unit = probe<rm::K>(0);
export namespace rm { template <class T> int toJSON(const O<T> &) { return 0; } }
