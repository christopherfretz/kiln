namespace acme {
  struct A {};
  struct B {};
  struct C {};
  namespace sub { B f(C &); }
}
namespace old {
  using ::acme::A;
  using ::acme::B;
  using ::acme::C;
}
namespace old::sub {
  using ::acme::sub::f;
}
