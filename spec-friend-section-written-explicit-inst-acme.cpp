inline int n = 7;
template<class U> int probe();
template<class U> int probe() { n = 50; return 1; }
template<class T> struct K { friend __attribute__((section("zork"))) int probe<int>(); };
int touch(...);
namespace acme { int touch(const K<int> &); }
namespace acme { struct E { int v; }; }
constexpr int x = sizeof(touch(acme::E{}));
template int probe<int>();
int main() { return n; }
