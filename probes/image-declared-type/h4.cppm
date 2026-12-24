export module m;
export {
template <class T> constexpr int cnt() { return sizeof(T); }
template <class T> constexpr bool isp_v = cnt<T>() == 2;
template <bool> struct cond { using type = int; };
template <class T> constexpr typename cond<isp_v<T>>::type bv = 5;
inline int before() { return bv<short>; }
}
