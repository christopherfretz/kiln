struct D6 { static constexpr bool k = true; };
struct D7 { static constexpr bool k = false; };
template<class O> struct M {
  template<class T> struct c3 { static constexpr int n = 0; };
  template<class T> requires (T::k) struct c3<T *> { static constexpr int n = 1; };
};
template<class M> constexpr int use() { return M::template c3<D6 *>::n; }
template<class M> constexpr int us2() { return M::template c3<D7 *>::n; }
static_assert(use<M<int>>() == 1);
static_assert(us2<M<int>>() == 0);
