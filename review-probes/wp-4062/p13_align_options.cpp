struct O {
  void f() {
#pragma options align=packed
  }
  struct I { char c; int i; };
};
static_assert(sizeof(O::I) == 8);
struct Q { char c; int i; };
static_assert(sizeof(Q) == 5);
#pragma options align=reset
struct R { char c; int i; };
static_assert(sizeof(R) == 8);
