struct O {
  static constexpr int v = [] {
    struct L {
      void g() {
#pragma pack(push, 2)
      }
    };
    struct After { char c; int i; };
    return (int)sizeof(After);
  }();
  struct I { char c; int i; };
};
static_assert(O::v == 6);
static_assert(sizeof(O::I) == 6);
#pragma pack(pop)
struct Q { char c; int i; };
static_assert(sizeof(Q) == 8);
