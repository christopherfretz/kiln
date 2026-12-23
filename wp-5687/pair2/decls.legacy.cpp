struct Tag { };
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
int touch(...);
namespace acme { int touch(const K<int>&); }
int seven() { return 7; }
int fifty() { return 50; }

namespace legacy { struct E { int v; }; }
int s = sizeof(touch(legacy::E{})), (*const pf)() = __builtin_constant_p(flag(Tag{})) ? fifty : seven, z = sizeof(K<int>);
int main() { return pf(); }
