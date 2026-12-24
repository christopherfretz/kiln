inline int n = 7;
template<class U> int probe();
template<> int probe<int>();
template<class T> struct K { friend __attribute__((section("zork"))) int probe<int>(); };
int touch(...);
namespace acme { int touch(const K<int> &); }
namespace legacy { struct E { int v; }; }
constexpr int x = sizeof(touch(legacy::E{}));
template<> int probe<int>() { n = 50; return 1; }
int main() { return n; }
