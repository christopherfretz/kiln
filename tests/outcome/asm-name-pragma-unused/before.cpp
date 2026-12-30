namespace legacy { int g() { return 5; } }
extern "C" int ref();
#pragma redefine_extname ref _ZN6legacy1gEv
