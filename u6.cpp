import m6;
namespace b { constexpr int v = 2; }
namespace N = b;
extern "C" int printf(const char *, ...);
int main() { printf("%d%d\n", N::v, in_module()); }
