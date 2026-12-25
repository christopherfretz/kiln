export module req_param;
export {
template <class A, class B> inline constexpr bool same = false;
template <class A> inline constexpr bool same<A, A> = true;
template <class T> concept Param = requires(T t) { 1; };
template <class T, class P> concept Is = requires(T t) { requires same<decltype(t), P>; };
template <class... T> concept Bare = requires(T...) { 1; };
template <class T> struct Outer {
  template <class U> static constexpr bool both = requires(T t[], U u) { 1; };
};
template <class T> const char *kind(T *) { return "any"; }
template <class T> requires Param<T> const char *kind(T *) { return "object"; }
inline const char *in_header(void *p) { return kind(p); }
inline constexpr bool header_void = Param<void>, header_array = Is<int[3], int *>;
inline constexpr bool header_outer = Outer<int>::both<int>;
}
