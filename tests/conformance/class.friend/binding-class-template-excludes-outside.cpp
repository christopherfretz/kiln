//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:64 error "'q' is a private member"
//@ diag: 10:16 note "declared private here"
namespace Outside { template<class T> struct A; }
namespace Client {
  using namespace Outside;
  struct C { template<class T> friend struct A;
  private: int q = 1; };
}
namespace Outside {
  template<class T> struct A { int get(Client::C c) { return c.q; } };
}
int f(Client::C c) { return Outside::A<int>{}.get(c); }
