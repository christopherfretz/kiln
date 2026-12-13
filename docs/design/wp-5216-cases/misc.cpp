#include <compare>
#include <initializer_list>
struct Cmp { int x; bool operator==(const Cmp&) const = default; auto operator<=>(const Cmp&) const = default; };
struct Fn { template <class A> int operator()(A a) const { return a; } };
inline constexpr Fn cpo{};
int garr[3];
struct Pair { int a; long b; };
template <class U> int dflt(U u, U k = U(7)) { return u + k; }
template <class... Ts> int sum(Ts... ts) { return (0 + ... + ts); }
template <class T> concept Addable = requires(T a) { a + a; };
template <class T> struct H {
  T v;
  friend int m1(const H& h) {
    auto l1 = [h, w = h.v + 1](auto y) { return y + w + h.v; };
    auto l2 = [&](T z) { return z + h.v; };
    int s = l1(1) + l2(2);
    for (auto e : garr) s += e;
    for (T e : {h.v, h.v}) s += e;
    auto [a, b] = Pair{h.v, 2};
    Cmp c1{h.v}, c2{2};
    s += (c1 != c2) + (c1 < c2) + (c1 == c2);
    s += cpo(h.v) + dflt(h.v) + sum(h.v, 1, 2L);
    T* p = new T(h.v); s += *p; delete p;
    T* q = new T[2]{h.v, 3}; delete[] q;
    s += h.v ? a : b;
    if constexpr (sizeof(T) > 2) s += sizeof(T); else s -= 1;
    Pair d{.a = h.v, .b = 4};
    s += static_cast<long>(h.v) + T(h.v) + T{h.v} + (T)h.v;
    return s + d.a;
  }
  template <class... Us> friend int m2(const H& h, Us... us) requires Addable<T> { return sum(h.v, us...) + sizeof...(Us); }
  friend constexpr bool operator==(const H& a, const H& b) noexcept(noexcept(a.v == b.v)) { return a.v == b.v; }
  friend constexpr auto operator<=>(const H& a, const H& b) { return a.v <=> b.v; }
  template <class U> struct In {
    U w;
    friend int m3(const In& i, const H& h) { return i.w + h.v + sum(i.w, h.v); }
    template <class X> friend auto m4(In i, X x) -> decltype(i.w + x + T()) { return i.w + x; }
  };
};
H<int> hi;
H<int>::In<long> in;
int use() { return m1(hi) + m2(hi, 1, 2) + (hi == hi) + (hi != hi) + (hi < hi) + m3(in, hi) + m4(in, 1); }
