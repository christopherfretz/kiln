struct A {
  void f() const
#pragma pack(push, 2)
  {}
  struct I { char c; int i; };
};
static_assert(sizeof(A::I) == 8);
struct Q { char c; int i; };
static_assert(sizeof(Q) == 6);
