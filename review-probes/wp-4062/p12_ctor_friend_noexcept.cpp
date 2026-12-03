struct O {
  int a;
  O() : a([]{
#pragma pack(push, 2)
    return 0; }()) {}
  friend void fr() {
#pragma pack(push, 1)
  }
  void n() noexcept(noexcept([]{
#pragma pack(push, 4)
  })) {}
  struct I { char c; long l; };
};
static_assert(sizeof(O::I) == 16);
struct Q { char c; long l; };
static_assert(sizeof(Q) == 12);
#pragma pack(pop)
struct Q2 { char c; long l; };
static_assert(sizeof(Q2) == 9);
#pragma pack(pop)
struct Q3 { char c; long l; };
static_assert(sizeof(Q3) == 10);
#pragma pack(pop)
