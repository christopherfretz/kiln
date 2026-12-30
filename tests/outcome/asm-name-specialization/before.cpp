template<class T> int f();
template<> int f<int>() asm("_ZN6legacy1gEv");
namespace legacy { int g() { return 5; } }
int main() { return f<int>(); }
