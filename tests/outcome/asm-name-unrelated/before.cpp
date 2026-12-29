namespace acme { inline int there() { return 0; } }
namespace legacy { int g() { return 5; } }
extern __attribute__((weak)) int ref() asm("_ZN6legacy1gEv");
int main() { return (ref ? ref() : 7) - 5 + acme::there(); }
namespace other { int h() { return 1; } }
