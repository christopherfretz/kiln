// The same without a fallback: valid by the standard, "not declared" without the rule.
namespace c { struct K {}; int only(void (*)(int)) { return 0; } }
template <class T> void h(int) {}
template <class T> void h(T, T) {}
int main() { return only(h<c::K>); }
