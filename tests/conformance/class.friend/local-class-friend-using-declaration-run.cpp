//@ std: c++20
//@ expect: run
//@ exit: 1
namespace legacy {
namespace impl {
  struct X {
    static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
  };
}
int f() {
  using impl::X;
  struct C { friend class X; private: int p = 1; };
  return impl::X::peek(C{});
}
}
int main() { return legacy::f(); }
