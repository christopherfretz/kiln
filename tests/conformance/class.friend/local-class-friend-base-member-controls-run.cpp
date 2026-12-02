//@ std: c++20
//@ expect: run
//@ exit: 113
struct B {
  struct X {
    static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
  };
};
int direct() {
  struct Outer {
    struct X;
    struct Inner { friend struct X; private: int p = 1; };
    struct X { static int peek(Inner t) { return t.p; } };
  };
  return Outer::X::peek(Outer::Inner{});
}
namespace Block {
  struct X {
    static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
  };
}
int deeper() {
  using Block::X;
  struct Outer : B {
    struct Middle { struct Inner { friend struct X; private: int p = 1; }; };
  };
  using Inner = Outer::Middle::Inner;
  return B::X::peek(Inner{}) == 1 && Block::X::peek(Inner{}) == 3 ? 1 : 3;
}
template<class T> int dependent() {
  struct Outer : T {
    struct Inner { friend struct X; private: int p = 1; };
  };
  return B::X::peek(typename Outer::Inner{});
}
int main() { return direct() * 100 + deeper() * 10 + dependent<B>(); }
