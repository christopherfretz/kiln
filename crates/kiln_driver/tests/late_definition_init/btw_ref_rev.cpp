// A reference bound between two instantiations of a variable that names it.
int z = 7;
extern int &r;
template <class T> int *v = &r + (__builtin_is_constant_evaluated() ? 0 : 1);
template int *v<long>;
int &r = z;
template int *v<int>;
int main() { return (v<int> == &z) + 2 * (v<long> == &z); }
