template <class T> struct K { };
int touch(...);
namespace acme { int touch(const K<int>&); struct E { int v; }; }
static_assert(sizeof(touch(acme::E{})) == 4, "");
template <> struct K<int> { };
