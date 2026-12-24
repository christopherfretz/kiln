// A static local reads the constant; an operand of __builtin_constant_p reads the local.
template <class T> struct V { static const int n; };
template <class T> int f() { static const int v = V<int>::n; return __builtin_constant_p(v) ? 1 : 2; }
template int f<int>();
template <class T> const int V<T>::n = 5;
template int f<long>();
template const int V<int>::n;
int main() { return 10 * f<int>() + f<long>(); }
