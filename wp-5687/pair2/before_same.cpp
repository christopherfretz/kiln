struct Tag { };
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
int touch(...);
namespace acme { int touch(const K<int>&); }
int seven() { return 7; }
int fifty() { return 50; }

namespace legacy { struct E { int v; }; }
int (*const pf)() = sizeof(touch(legacy::E{})) == 4 && __builtin_constant_p(flag(Tag{})) ? fifty : sizeof(K<int>) ? seven : nullptr;
int main() { return pf(); }
