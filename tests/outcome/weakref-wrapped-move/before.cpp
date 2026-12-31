static int g1() __attribute__((weakref("__wrap__ZN6legacy1fEv")));
namespace legacy { int run() { return g1 ? g1() : 0; } }
