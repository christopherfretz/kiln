extern "C" [[gnu::weak]] int probe();
template <class T> struct W { friend int probe() { return 1; } };
struct Dst { template <class T, int = sizeof(W<T>)> Dst(T); };
namespace NS { struct E { int v; }; }
int touch(...);
int touch(NS::E);
namespace acme { int touch(Dst); }
int x = sizeof(touch(NS::E{}));
int main() { int (*volatile p)() = probe; return p ? 50 : 7; }
