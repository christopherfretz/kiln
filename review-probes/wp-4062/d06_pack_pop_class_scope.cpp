struct A {
  void f() {
#pragma pack(push, 2)
  }
#pragma pack(pop)
  struct I { char c; int i; };
};
static_assert(sizeof(A::I) == 8);
struct Q { char c; int i; };
static_assert(sizeof(Q) == 6);
