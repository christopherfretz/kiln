struct O {
  using T = decltype([] {
    struct L {
      void g() {
#pragma pack(push, 2)
      }
    };
    struct After { char c; int i; };
    return sizeof(After);
  }());
  struct I { char c; int i; };
};
static_assert(sizeof(O::I) == 6);
#pragma pack(pop)
