namespace legacy { int g() { return 5; } }
#pragma redefine_extname ref _ZN6legacy1gEv
extern "C" int ref();
int main() { return ref(); }
