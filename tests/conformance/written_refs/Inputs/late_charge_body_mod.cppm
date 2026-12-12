export module late_charge_body_mod;
export namespace lb {
struct Tag {};
template <class T> constexpr auto p(T t) -> decltype(f(t), 0L) { return 0; }
constexpr long p(...) { return 1; }
constexpr long fb() { return p(Tag{}); }
constexpr long fc() { return fb() + 1; }
} // namespace lb
export namespace lc {
struct Tag {};
template <class T> constexpr auto p(T t) -> decltype(f(t), 0L) { return 0; }
constexpr long p(...) { return 1; }
constexpr long fb() { return p(Tag{}); }
constexpr long fc() { return fb() + 1; }
} // namespace lc
