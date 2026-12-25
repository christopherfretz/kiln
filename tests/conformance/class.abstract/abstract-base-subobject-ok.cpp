// [class.abstract]/2: an abstract class is used as a base class, so its
// constructors run for base subobjects: called by a derived class's own,
// inherited, implicit or defaulted constructor, for a virtual base, by a
// delegating constructor, and for the base of an aggregate. None of these
// makes an object of the abstract class itself, and neither does a constructor
// that is only declared or never used (WP-5869).
//@ std: c++20
struct A {
  A(int = 0);
  A(const A &);
  A &operator=(const A &);
  virtual void f() = 0;
};
struct Inheriting : A {
  using A::A;
  void f();
};
struct Defaulted : A {
  Defaulted() = default;
  Defaulted(const Defaulted &) = default;
  Defaulted(Defaulted &&) = default;
  Defaulted &operator=(const Defaulted &) = default;
  void f();
};
struct Virtual : virtual A {
  Virtual() : A(1) {}
  void f();
};
struct MostDerived : Virtual {
  MostDerived() : A(2) {}
};
struct StillAbstract : A {
  StillAbstract() : StillAbstract(1) {}
  StillAbstract(int i) : A(i) {}
  StillAbstract(const StillAbstract &) = default;
};
struct Concrete : StillAbstract {
  Concrete() {}
  Concrete(int i) : StillAbstract(i) {}
  void f();
};
struct Aggregate : A {
  int k;
  void f();
};
struct DeletedCopy : A {
  DeletedCopy(const DeletedCopy &) = delete;
};
struct Member {
  A &r;
  const A *p;
};
template <class T> struct Mixin : T {
  Mixin() : T(1) {}
  Mixin(const Mixin &) = default;
  void f();
};
template <class T> struct Crtp {
  Crtp();
  Crtp(const Crtp &) = default;
  Crtp &operator=(const Crtp &) = default;
  virtual void f() = 0;
};
struct FromCrtp : Crtp<FromCrtp> {
  void f();
};
void u(A &a, FromCrtp &c) {
  Inheriting i(1), i2{1}, i3 = i, i4(static_cast<Inheriting &&>(i));
  Defaulted d, d2(d), d3(static_cast<Defaulted &&>(d));
  d2 = d3;
  Virtual v, v2(v);
  MostDerived m, m2(m);
  Concrete k, k2(1), k3(k);
  Aggregate g, g2(g);
  g = g2;
  Member r{a, &a}, r2 = r;
  Mixin<A> x, x2(x);
  FromCrtp c2(c), c3 = FromCrtp();
  c2 = c3;
  new Inheriting(1);
  (void)noexcept(Inheriting(1));
  (void)sizeof(Defaulted{});
  (void)noexcept(a = a);
  a = a;
}
static_assert(!__is_constructible(A, int) && !__is_constructible(DeletedCopy, const DeletedCopy &));
static_assert(__is_constructible(Inheriting, int) && __is_constructible(MostDerived));
static_assert(__is_constructible(Defaulted, const Defaulted &) && __is_constructible(Mixin<A>));
