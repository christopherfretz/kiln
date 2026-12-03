struct S {
  int x = [] {
#pragma pack(push, 1)
    struct L { char c; int i; };
    return (int)sizeof(L);
  }();
  int y = [] { struct M { char c; int i; }; return (int)sizeof(M); }();
  void f() { struct InF { char c; int i; }; static_assert(sizeof(InF) == 5); }
  struct I { char c; int i; };
};
static_assert(sizeof(S::I) == 8);
struct T { char c; int i; };
static_assert(sizeof(T) == 5);
#pragma pack(pop)
struct U { char c; int i; };
static_assert(sizeof(U) == 8);
int main() { S s; return (s.x == 5 && s.y == 5) ? 0 : 1; }
