// The initializer of the elements that an array new's list leaves out may be
// built only for the use that leaves them out (WP-6073). The row of the
// default constructor it calls is still held by the default argument or
// default member initializer, with its specialization, and not by the
// declaration whose use it is: `a`, `user` and the implicit constructor of
// `Implicit` hold none. `Unused` leaves no element out and has no such row.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: array-new-omitted-holder.refs

constexpr int line(int l = __builtin_LINE()) { return l; }
struct E {
  int v;
  template <class A = int> constexpr E() : v(5) {}
  constexpr E(int x) : v(x) {}
};
struct Plain { E *p = new E[line() < 100 ? 2 : 4]{1, 2}; };
int plain(E *p = new E[line() < 100 ? 2 : 4]{1, 2}) { return p[1].v; }
struct Implicit { Plain p{}; };
template <class T> struct Shared { E *p = new E[line() < 100 ? 2 : 4]{1, 2}; };
template <class T> struct Dep { T *p = new T[line() < 100 ? 2 : 4]{1, 2}; };
template <class T> int dep(T *p = new T[line() < 100 ? 2 : 4]{1, 2}) { return p[1].v; }
struct Unused { E *p = new E[line() < 1000 ? 2 : 4]{1, 2}; };
#line 200
Implicit a{};
int i = plain();
template <class T> int user() { return Shared<T>{}.p[1].v; }
int j = user<int>() + dep<E>();
Dep<E> d{};
Unused u{};
