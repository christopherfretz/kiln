struct O {
  void f() {
    struct Loc {
      void g() {
#pragma pack(push, 2)
        struct InG { char c; int i; };
        static_assert(sizeof(InG) == 6);
      }
      struct M { char c; int i; };
    };
    static_assert(sizeof(Loc::M) == 8);
    struct After { char c; int i; };
    static_assert(sizeof(After) == 6);
#pragma pack(pop)
    struct After2 { char c; int i; };
    static_assert(sizeof(After2) == 8);
  }
  struct Nest {
    void h() {
#pragma pack(push, 1)
    }
    struct N2 { char c; int i; };
  };
  struct I { char c; int i; };
};
static_assert(sizeof(O::Nest::N2) == 8);
static_assert(sizeof(O::I) == 8);
struct Q { char c; int i; };
static_assert(sizeof(Q) == 5);
#pragma pack(pop)
