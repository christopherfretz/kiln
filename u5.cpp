import m5;
namespace b { struct T { char c[2]; }; }
using b::T;
extern "C" int printf(const char *, ...);
int main() { printf("%d%d\n", (int)sizeof(T), in_module()); }
