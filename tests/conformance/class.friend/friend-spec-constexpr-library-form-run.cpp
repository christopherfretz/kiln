// [temp.friend]/8: a friend that names a function template specialization
// uses no `constexpr` or `consteval`, so leaving out the template's is valid;
// one that adds it is accepted (clang 19/22, GCC 13/14/16 run the program).
// The first is the form of libstdc++'s <experimental/simd>
// (the driver test `experimental_simd`). WP-5928.
//@ args: -std=c++20
//@ strict-diags
//@ expect: run
//@ stdout: 5 7 9
extern "C" int printf(const char *, ...);
template <class T> struct M;
template <class T> constexpr int data(const M<T> &);
template <class T> int plain(const M<T> &);
template <class T> struct M {
  friend int data<T>(const M &);
  friend constexpr int plain<T>(const M &);
  constexpr M(T x) : v(x) {}

private:
  T v;
};
template <class T> constexpr int data(const M<T> &x) { return x.v; }
template <class T> int plain(const M<T> &x) { return x.v; }
struct B {
  template <class T> constexpr int f(T x) const { return x; }
};
template <class T> struct A {
  friend int B::f<T>(T) const;
};
A<int> a;
int main() {
  M<int> m{5}, n{7};
  printf("%d %d %d\n", data(m), plain(n), B{}.f(9));
}
