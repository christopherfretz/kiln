struct A {
  void f() {}
  void f() {
#pragma pack(push, 2)
  }
  struct I { char c; int i; };
};
struct Q { char c; int i; };
static_assert(sizeof(Q) == 6);
