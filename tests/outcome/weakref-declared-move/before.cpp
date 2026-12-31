namespace legacy { int f() { return 1; } }
static int ref() __attribute__((weakref("_ZN6legacy1fEv")));
int main() { return ref(); }
