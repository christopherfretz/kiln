template <class T> struct O {
  int f() {
#pragma pack(push, 2)
    struct L { char c; T i; };
    return sizeof(L);
  }
  int g() { struct M { char c; T i; }; return sizeof(M); }
  struct I { char c; T i; };
};
#pragma pack(pop)
struct Q { char c; int i; };
static_assert(sizeof(Q) == 8);
static_assert(sizeof(O<int>::I) == 8);
#pragma pack(push, 1)
int main() {
  O<int> o;
  return (o.f() == 6 && o.g() == 6) ? 0 : 1;
}
#pragma pack(pop)
