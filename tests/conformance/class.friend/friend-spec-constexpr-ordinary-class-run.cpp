// [temp.friend]/1.3, [dcl.constexpr]/1: also in an ordinary class a friend
// that names a function template specialization takes no part in the
// agreement of `constexpr` and `consteval` (as clang; GCC 13/14/16 reject
// each of these friends), and the specialization keeps what its template
// declares (clang takes the friend's specifier).
// docs/status/deviations.md. WP-5928.
//@ skip(clang): clang 19/22 take the friend's specifier, so the specialization is no longer constexpr
//@ skip(gcc): GCC 13/14/16 compare a friend specialization's constexpr specifier in an ordinary class
//@ args: -std=c++20
//@ strict-diags
//@ expect: run
//@ stdout: 5 5
extern "C" int printf(const char *, ...);
struct M;
template <class T> constexpr int data(const T &);
template <class T> consteval int now(const T &);
struct B {
  template <class T> constexpr T id(T x) const { return x; }
  template <class T> consteval T deduced(T x) const { return x; }
  template <class T> int plain(T x) const { return x; }
};
struct M {
  friend int data<M>(const M &);
  friend int now<M>(const M &);
  friend int B::id<int>(int) const;
  friend int B::deduced(int) const;
  friend constexpr int B::plain<int>(int) const;
  friend consteval int B::plain(long) const;
  constexpr M(int x) : v(x) {}

private:
  int v;
};
template <class T> constexpr int data(const T &x) { return x.v; }
template <class T> consteval int now(const T &x) { return x.v; }
constexpr M m{5};
static_assert(data(m) == 5 && now(m) == 5);
static_assert(B{}.id(5) == 5 && B{}.deduced(5) == 5);
int main() {
  M r{5};
  printf("%d %d\n", data(r), B{}.plain(5));
}
