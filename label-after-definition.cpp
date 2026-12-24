namespace a { int k = 50; }
namespace a { inline auto g() { extern int k __asm__("hook"); return 0; } }
extern "C" __attribute__((weak)) int hook;
int main() { a::g(); return &hook ? hook : 7; }
