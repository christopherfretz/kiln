struct A {
  int x = [] {
#pragma pack(push, 2)
    return 1; }(), y = undeclared_name;
  static int z = [] {
#pragma pack(push, 1)
    return 1; }();
};
struct Q { char c; int i; };
static_assert(sizeof(Q) == 6);
