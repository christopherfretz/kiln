// The size of a class completed between the two instantiations, read by a function defined with it.
constexpr int size();
template <class T> int v = size();
template int v<int>;
template <class T> struct Q { struct M { char c[40]; }; };
constexpr int size() { return __builtin_is_constant_evaluated() ? int(sizeof(Q<int>::M)) : 3; }
template int v<long>;
int main() { return v<int> + 2 * v<long>; }
