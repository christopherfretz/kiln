// The module of image-var-placeholder-run.cpp (spec/modules.md §11.11,
// WP-5051): variable template specializations of placeholder type and of
// a deduced class type, instantiated in the unit.
export module imgvp;
template <class T> concept Small = sizeof(T) <= 8;
template <class T> struct W {
  T v;
  constexpr W(T x) : v(x) {}
};
export namespace vp {
int g0 = 3;
template <class X> constexpr auto ck = sizeof(X) + 1;
template <class X> auto rk = sizeof(X) + 2;
template <class X> constexpr decltype(auto) dk = sizeof(X) + 3;
template <class X> constexpr Small auto sk = sizeof(X) + 4;
template <class X> auto &ref = g0;
template <class X> constexpr W wk = W(X{} + 5);
struct S {
  template <class X> static constexpr auto m = sizeof(X) * 2;
};
template <class X> constexpr int pk = 1;
template <class X> constexpr auto pk<X *> = sizeof(X) + 10;
template <class X> constexpr int ik = sizeof(X);

constexpr auto c = ck<int>;
auto r = rk<int>;
constexpr auto d = dk<int>;
constexpr auto s = sk<int>;
int &g = ref<int>;
constexpr auto w = wk<int>;
constexpr auto m = S::m<int>;
constexpr auto p = pk<int *>;
constexpr int i = ik<int>;
inline long body() { return ck<long> + rk<long>; }
} // namespace vp
