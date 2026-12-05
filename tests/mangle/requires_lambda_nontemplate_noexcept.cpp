struct X {
  int f() noexcept(requires { [] { return 1; }; }) { return [] { return 1; }(); }
  friend int g(X) noexcept(requires { [] { return 1; }; }) { return [] { return 2; }(); }
};
inline auto il = []() noexcept(requires { [] { return 1; }; }) { return [] { return 3; }(); };
int use() { return X{}.f() + g(X{}) + il(); }
