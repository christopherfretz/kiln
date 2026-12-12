export module discard_mark_mod;
export namespace sm {
struct S { using type = int; };
template <class T, class U, class = void> struct W { static const int v = 0; };
template <class T> struct W<T, int *, typename T::type> { static const int v = 2; };
inline int k(const W<S, int *, int> &) { return 1; }
inline int k(...) { return 0; }
inline int in_unit() { return k(S{}); }
} // namespace sm
