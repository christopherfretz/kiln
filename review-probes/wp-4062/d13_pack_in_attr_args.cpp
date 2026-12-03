struct __attribute__((lockable)) M {};
struct A {
  M m;
  int v __attribute__((guarded_by(m
#pragma pack(push, 2)
  )));
  struct I { char c; int i; };
};
struct Q { char c; int i; };
static_assert(sizeof(Q) == 6);
