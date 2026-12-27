// [basic.lookup.qual.general]/2-3, [temp.dep.type]/5.4: `A` of `this->A::m()` is found
// neither in the class nor where the expression is. The class of the object is the
// current instantiation and has a dependent base, so `A` is a member of an unknown
// specialization, looked up in the class of the instantiation (WP-5817). Every line is
// valid for clang 19 and 22, and for g++ 13, 14 and 16.1 except `enumerator`, which they
// reject (docs/status/deviations.md).
//@ expect: run
//@ stdout: object=0 written_class=0 partial=0 member_template=0 bases=0 friends=0 nested=0 out_of_class=0 place=0 name=0 enumerator=0 operators=0 absent=0
extern "C" int printf(const char *, ...);

struct B1 { int m() { return 1; } };
struct B2 {
  int d = 50;
  int m() { return 50; }
  int m() const { return 50; }
  static int s() { return 50; }
  template <int I> int t() { return I; }
  template <class U> int t(U) { return 50; }
  operator int() { return 50; }
  int operator()(int i) { return i; }
  constexpr int k() const { return 50; }
};
struct X : B2 {
  using A = B2;
  typedef B2 TD;
  struct M { using Q = B2; };
  enum E { e1 = 50 };
  enum class EC { e = 50 };
};
struct Z { struct Y : B2 { using A = B2; }; };

namespace object {
template <class T> struct C : T {
  int by_this() { return this->A::m(); }
  int by_deref() { return (*this).A::m(); }
  int pointer(C *p) { return p->A::m(); }
  int written_pointer(C<T> *p) { return p->A::m(); }
  int reference(C &o) { return o.A::m(); }
  int written_reference(C<T> &o) { return o.A::m(); }
  int constant(const C &o) { return o.A::m(); }
  int local() { C *p = this; return p->A::m(); }
  C *self = this;
  int member() { return self->A::m(); }
  int member_of_this() { return this->self->A::m(); }
  int cast() { return static_cast<C *>(this)->A::m(); }
  int array_arrow() { C c[1]; return c->A::m(); }
  int array_index() { C c[1]; return c[0].A::m(); }
  int array_deref() { C c[1]; return (*c).A::m(); }
  int run() {
    return by_this() != 50 || by_deref() != 50 || pointer(this) != 50 || written_pointer(this) != 50 ||
           reference(*this) != 50 || written_reference(*this) != 50 || constant(*this) != 50 ||
           local() != 50 || member() != 50 || member_of_this() != 50 || cast() != 50 ||
           array_arrow() != 50 || array_index() != 50 || array_deref() != 50;
  }
};
int run() { return C<X>().run(); }
}  // namespace object

namespace written_class {
// The object of a dependent type that is an array.
template <class T> int g(T t) { T a[1] = {t}; return a->A::m(); }
int run() { return g(X()) != 50; }
}  // namespace written_class

namespace partial {
template <class T> struct C;
template <class T> struct C<T *> : T { int f() { return this->A::m(); } int g(C *p) { return p->A::m(); } };
int run() { C<X *> c; return c.f() != 50 || c.g(&c) != 50; }
}  // namespace partial

namespace member_template {
template <class U> struct O {
  template <class T> struct C : T { int f() { return this->A::m(); } };
  template <class T> struct D : U { int f() { return this->A::m(); } };
};
int run() { return O<int>::C<X>().f() != 50 || O<X>::D<int>().f() != 50; }
}  // namespace member_template

namespace bases {
template <class T> struct D : T {};
template <class T> struct Indirect : D<T> { int f() { return this->A::m(); } };
template <class... Ts> struct Pack : Ts... { int f() { return this->A::m(); } };
template <class T> struct Nested : T::Y { int f() { return this->A::m(); } };
template <class T> struct Second : B1, T { int f() { return this->A::m(); } };
int run() {
  return Indirect<X>().f() != 50 || Pack<B1, X>().f() != 50 || Nested<Z>().f() != 50 || Second<X>().f() != 50;
}
}  // namespace bases

namespace friends {
template <class T> struct C : T { friend int fr(C *c) { return c->A::m(); } };
int run() { C<X> c; return fr(&c) != 50; }
}  // namespace friends

namespace nested {
template <class T> struct C : T {
  struct H { int f(C *p) { return p->A::m(); } };
  struct M : T { int f() { return this->A::m(); } };
  int g() {
    struct L : T { int f() { return this->A::m(); } } l;
    return l.f();
  }
};
int run() { C<X> c; return C<X>::H().f(&c) != 50 || C<X>::M().f() != 50 || c.g() != 50; }
}  // namespace nested

namespace out_of_class {
template <class T> struct C : T {
  int f();
  auto g() -> decltype(this->A::m());
  struct M : T { auto h() -> decltype(this->A::m()); };
};
template <class T> int C<T>::f() { return this->A::m(); }
template <class T> auto C<T>::g() -> decltype(this->A::m()) { return this->A::m(); }
template <class T> auto C<T>::M::h() -> decltype(this->A::m()) { return this->A::m(); }
int run() { return C<X>().f() != 50 || C<X>().g() != 50 || C<X>::M().h() != 50; }
}  // namespace out_of_class

namespace place {
template <class T> concept HasZq = requires(T t) { t.Zq::m(); };
template <class T> struct C : T {
  int dmi = this->A::m();
  int init;
  C() : init(this->A::m()) {}
  int lambda() { return [this] { return this->A::m(); }(); }
  int generic() { return [this](auto a) { return [this, a](auto b) { return this->A::m() + a + b; }(0); }(0); }
  int parameter() { return [](auto a, C &o) { return o.A::m() + a; }(0, *this); }
  int no() noexcept(noexcept(this->A::m())) { return 50; }
  int size() { return sizeof(this->A::m()) == sizeof(int) ? 50 : 0; }
  int type() { decltype(this->A::m()) i = 50; return i; }
  int requirement() {
    if constexpr (requires { this->A::m(); } && !requires { this->Zq::m(); }) return 50;
    return 0;
  }
  int constrained() requires requires(C *c) { c->Zq::m(); } { return 0; }
  int constrained() requires requires(C *c) { c->A::m(); } { return 50; }
  int discarded() { if constexpr (sizeof(T) == 0) return this->Nowhere::m(); else return 50; }
  constexpr int constant() const { return this->A::k(); }
};
constexpr C<X> *null = nullptr;
struct Lit { constexpr int k() const { return 50; } };
struct XL : Lit { using A = Lit; };
template <class T> struct K : T { constexpr int f() const { return this->A::k(); } };
static_assert(K<XL>().f() == 50);
int run() {
  C<X> c;
  return c.dmi != 50 || c.init != 50 || c.lambda() != 50 || c.generic() != 50 || c.parameter() != 50 ||
         c.no() != 50 || c.size() != 50 || c.type() != 50 || c.requirement() != 50 ||
         c.constrained() != 50 || c.discarded() != 50 || c.constant() != 50;
}
}  // namespace place

namespace name {
struct V { virtual int v() { return 50; } };
struct XV : V { using A = V; };
template <class T> struct Virtual : T {
  int v() override { return 1; }
  int f() { return this->A::v(); }
};
template <class T> struct C : T {
  int typedef_name() { return this->TD::m(); }
  int two() { return this->M::Q::m(); }
  int data() { return this->A::d; }
  int assign() { this->A::d = 49; return ++this->A::d; }
  int static_member() { return this->A::s(); }
  int deduced() { return this->A::t(1); }
  int template_id() { return this->A::template t<50>(); }
  int address() { return *&this->A::d; }
  int injected() { return this->B2::m(); }
  int conversion() { return this->A::operator int(); }
  int call() { return this->A::operator()(50); }
  int run() {
    return typedef_name() != 50 || two() != 50 || data() != 50 || assign() != 50 || static_member() != 50 ||
           deduced() != 50 || template_id() != 50 || address() != 50 || injected() != 50 ||
           conversion() != 50 || call() != 50;
  }
};
// Declared later in the class: found by its member functions.
template <class T> struct Own : T { int f() { return this->A::m(); } using A = B2; };
struct Empty : B2 {};
int run() { return C<X>().run() || Virtual<XV>().f() != 50 || Own<Empty>().f() != 50; }
}  // namespace name

namespace enumerator {
template <class T> struct C : T { int f() { return this->E::e1; } };
template <class T> int g(T &t) { return t.E::e1; }
int run() { X x; return C<X>().f() != 50 || g(x) != 50; }
}  // namespace enumerator

namespace operators {
// `c->` through an `operator->` of the class itself.
template <class T> struct P { T *p; T *operator->() { return p; } };
template <class T> struct Self : T { Self *operator->() { return this; } int f(Self &c) { return c->A::m(); } };
template <class T> struct Base : T { T *operator->() { return this; } int f(Base &c) { return c->A::m(); } };
template <class T> struct Chain : T { P<Chain> operator->() { return {this}; } int f(Chain &c) { return c->A::m(); } };
// Applied once.
template <class T> struct Once : T {
  int n = 0;
  Once *operator->() { ++n; return this; }
  int f(Once &c) { return c->A::m() + n; }
};
int run() {
  Self<X> s; Base<X> b; Chain<X> c; Once<X> o;
  return s.f(s) != 50 || b.f(b) != 50 || c.f(c) != 50 || o.f(o) != 51;
}
}  // namespace operators

namespace absent {
// Not instantiated: no class to look in.
template <class T> struct C : T {
  int one() { return this->Nowhere::m(); }
  int two(C *p) { return p->M::Nowhere::m(); }
  friend int three(C &c) { return c.Nowhere::m(); }
};
int run() { C<X> c; return c.d != 50; }
}  // namespace absent

int main() {
  const char *sep = "";
#define SHOW(c) printf("%s%s=%d", sep, #c, c::run()), sep = " "
  SHOW(object);
  SHOW(written_class);
  SHOW(partial);
  SHOW(member_template);
  SHOW(bases);
  SHOW(friends);
  SHOW(nested);
  SHOW(out_of_class);
  SHOW(place);
  SHOW(name);
  SHOW(enumerator);
  SHOW(operators);
  SHOW(absent);
  printf("\n");
}
