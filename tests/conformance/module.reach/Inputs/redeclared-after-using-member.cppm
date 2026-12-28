export module redeclared_member;
export struct B {
  constexpr int m(int, int) const;
  constexpr int m(long) const;
};
export struct D : B {
  using B::m;
};
constexpr int B::m(int, int b = 5) const { return b; }
constexpr int B::m(long) const { return 2; }
