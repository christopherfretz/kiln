namespace legacy { int g() { return 5; } }
int f() { struct S { int _ZN6legacy1gEv() { return 3; } }; return S()._ZN6legacy1gEv(); }
