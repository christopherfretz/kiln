#include <cstdio>
#define P(x) std::printf(#x " %zu\n", sizeof(x))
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
struct Q { char c; long l; };
#pragma pack(pop)
struct Q2 { char c; long l; };
#pragma pack(pop)
struct Q3 { char c; long l; };
#pragma pack(pop)
struct Q4 { char c; long l; };
struct C {
  void f() {
#pragma pack(push, 1)
  }
} c_obj;
#pragma pack(push, 4)

struct D { char c; long l; };
#pragma pack(pop)
struct E { char c; long l; };
#pragma pack(pop)
struct F2 { char c; long l; };
template <class T> struct TT {
  static int f() {
#pragma pack(push, 2)
    struct L { char c; T i; };
    return sizeof(L);
  }
  template <class U> static int g() { struct M { char c; U i; }; return sizeof(M); }
};
#pragma pack(pop)
#pragma pack(push, 1)
int main() {
  P(O::I); P(Q); P(Q2); P(Q3); P(Q4); P(D); P(E); P(F2);
  std::printf("TT %d %d\n", TT<long>::f(), TT<long>::g<long>());
}
#pragma pack(pop)
