//@ std: c++20
//@ expect: run
//@ exit: 28
namespace InlineCase {
  inline namespace Nested { template<class T> struct A; }
  struct C { template<class T> friend struct A; private: int q = 1; };
  inline namespace Nested {
    template<class T> struct A { int get(C c) { return c.q; } };
  }
}
namespace UDeclCase {
  namespace Nested { template<class T> struct A; }
  using Nested::A;
  struct C { template<class T> friend struct A; private: int q = 2; };
  template<class T> struct D { template<class U> friend struct A; private: int q = 3; };
  template struct D<int>;
  namespace Nested {
    template<class T> struct A {
      int get(C c) { return c.q; }
      int get(D<int> d) { return d.q; }
    };
  }
}
namespace UDirCase {
  namespace Nested { template<class T> struct A; }
  using namespace Nested;
  struct C { template<class T> friend struct A; private: int q = 4; };
  namespace Nested { template<class T> struct A { int get(C c) { return c.q; } }; }
}
namespace Outside { template<class T> struct A; struct Plain; struct Tag; }
namespace Replay {
  template<class U> struct C { template<class T> friend struct A; private: int q = 5; };
  using Outside::A;
  template struct C<int>;
}
namespace TypeClient {
  using Outside::Plain;
  using Outside::Tag;
  struct C { friend Plain; friend struct Tag; private: int q = 6; };
}
namespace Outside {
  template<class T> struct A { int get(Replay::C<int> c) { return c.q; } };
  struct Plain { int get(TypeClient::C c) { return c.q; } };
  struct Tag { int get(TypeClient::C c) { return c.q + 1; } };
}
int main() {
  return InlineCase::Nested::A<int>{}.get(InlineCase::C{})
    + UDeclCase::Nested::A<int>{}.get(UDeclCase::C{})
    + UDeclCase::Nested::A<int>{}.get(UDeclCase::D<int>{})
    + UDirCase::Nested::A<int>{}.get(UDirCase::C{})
    + Outside::A<int>{}.get(Replay::C<int>{})
    + Outside::Plain{}.get(TypeClient::C{}) + Outside::Tag{}.get(TypeClient::C{});
}
