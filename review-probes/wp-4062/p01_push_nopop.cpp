// pack push in inline body without pop: leaks to later code (clang: after outermost class)
struct O {
  void f() {
    struct Before { char c; int i; };
    static_assert(sizeof(Before) == 8);
#pragma pack(push, 2)
    struct After { char c; int i; };
    static_assert(sizeof(After) == 6);
  }
  void g() {
    struct InG { char c; int i; };
    static_assert(sizeof(InG) == 6); // f replayed first
  }
  struct I { char c; int i; };
};
static_assert(sizeof(O::I) == 8);
struct Q { char c; int i; };
static_assert(sizeof(Q) == 6);
struct O2 {
  void h() {
    struct InH { char c; int i; };
    static_assert(sizeof(InH) == 6);
#pragma pack(pop)
    struct InH2 { char c; int i; };
    static_assert(sizeof(InH2) == 8);
  }
  struct J { char c; int i; };
};
static_assert(sizeof(O2::J) == 6);
struct R { char c; int i; };
static_assert(sizeof(R) == 8);
