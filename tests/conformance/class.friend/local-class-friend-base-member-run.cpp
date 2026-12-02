//@ std: c++20
//@ expect: run
//@ exit: 11
struct B {
  struct X {
    static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
  };
};
int f() {
  struct Outer : B {
    using B::X;
    struct Inner { friend struct X; private: int p = 1; };
  };
  return B::X::peek(Outer::Inner{});
}
int g() {
  struct Outer : B {
    struct Inner { friend struct X; private: int p = 1; };
  };
  return B::X::peek(Outer::Inner{});
}
int main() { return f() * 10 + g(); }
