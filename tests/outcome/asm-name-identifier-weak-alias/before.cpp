namespace legacy { int g() { return 5; } }
extern "C" int foo() { return 5; }
#pragma weak _ZN6legacy1gEv = foo
