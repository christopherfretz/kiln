template <class T> constexpr int cnt() { return [](auto x) { return sizeof(x); }(T()); }
template <class T> constexpr bool isp_v = cnt<T>() == 2;
template <bool, class A, class B> struct cond { using type = A; };
template <class A, class B> struct cond<false, A, B> { using type = B; };
template <class T> constexpr typename cond<isp_v<T>, char, int>::type bv = 5;
template <class T> concept B0 = sizeof(bv<T>) > 0; constexpr bool r0 = B0<short>;
template <class T> concept C = sizeof(bv<T>) > 2;
constexpr bool r = C<short>;
