// [basic.lookup.argdep]: an overload set named with a template-id also associates the
// entities of its type template-arguments (CWG 997). `c::only` is reachable only that way.
namespace c { struct K {}; int only(void (*)(int)) { return 1; } }
template <class T> void h(int) {}
template <class T> void h(T, T) {}
int only(void (*)(int), ...) { return 2; }
int main() { return only(h<c::K>); }   // 1 by the standard
