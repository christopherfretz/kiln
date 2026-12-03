struct O {
  void f(int x = [] {
#pragma pack(push, 2)
    struct L { char c; int i; };
    return (int)sizeof(L);
  }()) { struct InF { char c; int i; }; static_assert(sizeof(InF) == 6); }
  struct I { char c; int i; };
};
static_assert(sizeof(O::I) == 8);
struct Q { char c; int i; };
static_assert(sizeof(Q) == 6);
#pragma pack(pop)
int main() { O o; o.f(); }
