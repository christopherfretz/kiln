// A const object defined between two instantiations of a variable that reads it.
int z;
extern const int n;
template <class T> int v = n + (__builtin_is_constant_evaluated() ? 30 : 55);
template int v<long>;
const int n = 5;
template int v<int>;
int main() { return v<int> + 2 * v<long>; }
