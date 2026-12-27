// [expr.type.conv]/2, [temp.dep.expr]: `Y{y}` with `y` a local of the class
// `Y` itself is a prvalue of type `Y`, and stays one when the template
// around it is instantiated: a call takes it by `const D&` exactly, never
// as the bare list `{y}`, which has no type (nothing is deduced from it)
// and which converts to the aggregate `Z` or to an initializer_list
// (WP-5987: at -fclang-compat=19 the bare list was used). `{y}` itself, in
// the last line, does take the other function. Matches clang 19 and 22.
//@ expect: run
//@ strict-diags
//@ std: c++20
//@ stdout: call 1 1 1 1 1 1 1
//@ stdout: args 1 1 1 1 1 1 1
//@ stdout: init 1 1 1 1 1 1 1 1
//@ stdout: member 1 1 1 1
//@ stdout: place 1 1 1 1 1 1
//@ stdout: sfinae 1 1 1 1 1
//@ stdout: kinds 1 1 1 1 1
//@ stdout: list 2 2 2
#include <initializer_list>
extern "C" int printf(const char*, ...);

struct Y {
  Y() = default;
  Y(int) {}
  static constexpr int data[1] = {1};
  const int* begin() const { return data; }
  const int* end() const { return data + 1; }
};
struct Dv : Y {};
struct Z { Y y; };
template <class X> X&& mv(X& x) { return static_cast<X&&>(x); }

template <class T, class D> T f(const D&) { return 1; }
template <class T> T f(Z) { return 2; }
template <class T, class D> T h(T, const D&) { return 1; }
template <class T> T h(T, Z) { return 2; }
template <class T> struct O {
  template <class D> int m(const D&) { return 1; }
  int m(Z) { return 2; }
  template <class D> static int s(const D&) { return 1; }
  static int s(Z) { return 2; }
};
template <class T> struct C {
  int id;
  C(int i) : id(i + 5) {}
  C(const Y&) : id(1) {}
  C(std::initializer_list<Y>) : id(2) {}
  C& operator=(const Y&) { id = 1; return *this; }
  C& operator=(Z) { id = 2; return *this; }
  template <class D> int operator()(const D&) { return 1; }
  int operator()(Z) { return 2; }
  template <class D> int operator[](const D&) { return 1; }
  int operator[](Z) { return 2; }
};
// Without an initializer-list constructor, which `K{Y{y}}` would prefer.
template <class T> struct K {
  int id;
  template <class D> K(const D&) : id(1) {}
  K(Z) : id(2) {}
};
struct H { C<int> c; };
template <class A, class B> struct IdS { using type = B; };
template <class A, class B> using Id = typename IdS<A, B>::type;

template <class T, class U> void call(T t, U u) {
  Y y{};
  O<T> o;
  printf("call %d %d %d %d %d %d %d\n", f<T>(Y{y}), f<int>(Y{y}), h(t, Y{y}),
         f<T>((Y{y})), o.m(Y{y}), O<T>::s(Y{y}), f<T>(U{u}));
}
template <class T, class U> void args(T, U u) {
  Y y{};
  Dv d{};
  printf("args %d %d %d %d %d %d %d\n", f<T>(Y{mv(y)}),
         f<T>(Y{static_cast<const Y&>(y)}), f<T>(Y{(y)}), f<T>(Y{d}),
         f<T>(Y{u}), f<T>(Id<T, Y>{y}), f<T>(decltype(y){y}));
}
template <class T> struct M {
  C<T> a;
  K<T> b;
  M(Y& y) : a(Y{y}), b{Y{y}} {}
};
template <class T> C<T> ret() {
  Y y{};
  return Y{y};
}
template <class T> void init(T) {
  Y y{};
  C<T> a(Y{y}), c = Y{y};
  K<T> b{Y{y}};
  C<T> e[1] = {Y{y}};
  Id<T, H> g = {Y{y}};
  M<T> m(y);
  printf("init %d %d %d %d %d %d %d %d\n", a.id, b.id, c.id, e[0].id, g.c.id,
         m.a.id, m.b.id, ret<T>().id);
}
template <class T> void member(T) {
  Y y{};
  C<T> c(0);
  c = Y{y};
  C<T>* p = new C<T>(Y{y});
  printf("member %d %d %d %d\n", c.id, c(Y{y}), c[Y{y}], p->id);
  delete p;
}
template <class T> void place(T t) {
  Y y{};
  int r = 0;
  for (T x : Y{y}) r = x;
  Id<T, Y> z = Y{y};
  printf("place %d %d %d %d %d %d\n", r, f<T>(z), f<T>(t ? Y{} : Y{y}),
         [&] { return f<T>(Y{y}); }(), [=] { return f<T>(Y{y}); }(),
         [&](auto w) { return f<decltype(w)>(Y{y}); }(t));
}

template <class T, class D> T q(const D&) { return 1; }  // takes no bare list
template <class T, class D> char (&sz(const D&))[1];
template <class T> char (&sz(Z))[2];
template <class T, class D> void ne(const D&) noexcept;
template <class T> void ne(Z);
template <class T> auto k(T, Y y) -> decltype(q<T>(Y{y})) { return 1; }
template <class T> int k(T, ...) { return 2; }
template <class T> void sfinae(T t) {
  Y y{};
  printf("sfinae %d %d %d %d %d\n", k(t, y), int(sizeof(sz<T>(Y{y}))),
         noexcept(ne<T>(Y{y})) ? 1 : 2, requires { q<T>(Y{y}); } ? 1 : 2,
         requires { requires sizeof(sz<T>(Y{y})) == 1; } ? 1 : 2);
}

struct Explicit {
  Explicit() {}
  explicit Explicit(const Explicit&) {}
};
struct MoveOnly {
  MoveOnly() {}
  MoveOnly(MoveOnly&&) {}
};
struct Dtor {
  Dtor() {}
  Dtor(const Dtor&) {}
  ~Dtor() {}
};
template <class X> struct Tm {
  Tm() {}
  Tm(int) {}
};
template <class T, class V> int only(const V&) { return 1; }
template <class T> void kinds(T) {
  Explicit e;
  MoveOnly m;
  Dtor d;
  Tm<int> i;
  Tm<T> j;
  printf("kinds %d %d %d %d %d\n", only<T>(Explicit{e}),
         only<T>(MoveOnly{mv(m)}), only<T>(Dtor{d}), only<T>(Tm<int>{i}),
         only<T>(Tm<T>{j}));
}
template <class T> void list(T t) {
  Y y{};
  O<T> o;
  printf("list %d %d %d\n", f<T>({y}), h(t, {y}), o.m({y}));
}

int main() {
  call(0, Y{});
  args(0, Y{});
  init(0);
  member(0);
  place(0);
  sfinae(0);
  kinds(0);
  list(0);
}
