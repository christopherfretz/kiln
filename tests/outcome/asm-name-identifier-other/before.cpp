extern "C" __attribute__((weak)) int _ZN6legacy1gEv();
namespace legacy { int g() { return 5; } }
int main() { return _ZN6legacy1gEv ? _ZN6legacy1gEv() : 7; }
namespace other { int h() { return 2; } }
