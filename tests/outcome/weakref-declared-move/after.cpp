namespace acme { int f() { return 1; } }
static int ref() __attribute__((weakref("_ZN4acme1fEv")));
int main() { return ref(); }
