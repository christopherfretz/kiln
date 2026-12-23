// Control: the class is associated through a parameter type of the function.
namespace c { struct K {}; int only(void (*)(K)) { return 1; } }
template <class T> void h(T) {}
int only(...) { return 2; }
int main() { return only(h<c::K>); }
