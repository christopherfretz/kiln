struct BasicO {
  void f() {
#pragma pack(push, 2)
  }
  struct I { char c; int i; };
};
struct BasicQ { char c; int i; };
#pragma pack(pop)

struct NestedO {
  void f() {
#pragma pack(push, 2)
    struct LocalInF { char c; int i; };
    (void)sizeof(LocalInF);
  }
  struct I {
    void g() {
      struct LocalInG { char c; int i; };
      (void)sizeof(LocalInG);
#pragma pack(pop)
    }
    struct K { char c; int i; };
  };
  struct J { char c; int i; };
};
struct NestedQ { char c; int i; };

struct MsStructO {
  void f() {
#pragma ms_struct on
  }
  struct I { int a : 8; char b : 8; };
};
struct MsStructQ { int a : 8; char b : 8; };
#pragma ms_struct off
