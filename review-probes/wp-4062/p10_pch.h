#pragma once
struct H {
  void f() {
#pragma pack(push, 2)
    struct L { char c; int i; };
    static_assert(sizeof(L) == 6);
  }
  struct I { char c; int i; };
};
struct HQ { char c; int i; };
template <class T> struct HT {
  int g() {
#pragma pack(push, 1)
    struct M { char c; T i; };
    return sizeof(M);
  }
};
struct HAfter { char c; int i; };
#pragma pack(pop)
#pragma pack(pop)
