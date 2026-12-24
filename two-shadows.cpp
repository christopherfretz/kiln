extern "C" int printf(const char *, ...);
namespace p { int f(int, int); int f(long); }
namespace q { inline namespace v { using p::f; } }
namespace p { int f(int, int = 5); }
namespace q { using p::f; int s = f(0); int s2 = v::f(0); }
int p::f(int, int) { return 1; } int p::f(long) { return 2; }
int main() { printf("%d %d\n", q::s, q::s2); }
