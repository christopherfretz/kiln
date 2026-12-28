// Friends that name a function template specialization and leave out its
// `constexpr` or `consteval` (WP-5928).
#pragma once
template <class T> struct M;
template <class T> constexpr int data(const M<T> &);
template <class T> consteval int now(const M<T> &);
template <class T> constexpr int pdata(const M<T *> &);
template <class T> constexpr T f(T x) { return x; }
namespace N {
template <class T> constexpr T q(T x) { return x; }
}
struct B {
  int v = 0;
  constexpr B() {}
  template <class T> constexpr B(T x) : v(x) {}
  template <class T> constexpr operator T *() const { return nullptr; }
  template <class T> constexpr T id(T x) const { return x; }
  template <class T> constexpr T deduced(T x) const { return x; }
  template <class T> consteval T now(T x) const { return x; }
};
template <class T> constexpr T before(T x) { return x; }
template <> constexpr int before(int x) { return x + 1; }
template <class T> constexpr T after(T x) { return x; }
consteval int immediate(int x) { return x; }
template <class T> constexpr T escalates(T x) { return immediate(x); }

template <class T> struct M {
  friend int data<T>(const M &);
  friend int now<T>(const M &);
  friend T f<T>(T);
  friend char f<>(char);
  friend T N::q<T>(T);
  friend T B::id<T>(T) const;
  friend T B::deduced(T) const;
  friend T B::now<T>(T) const;
  friend B::B(long);
  friend B::operator T *() const;
  friend T before<T>(T);
  friend T after<T>(T);
  friend T escalates<T>(T);
  constexpr M(T x) : v(x) {}

private:
  T v;
};
template <class T> struct M<T *> {
  friend int pdata<T>(const M &);
  constexpr M(int x) : v(x) {}

private:
  int v;
};
template <class T> constexpr int data(const M<T> &x) { return x.v; }
template <class T> consteval int now(const M<T> &x) { return x.v; }
template <class T> constexpr int pdata(const M<T *> &x) { return x.v; }
template struct M<int>;
template <> constexpr int after(int x) { return x + 1; }
