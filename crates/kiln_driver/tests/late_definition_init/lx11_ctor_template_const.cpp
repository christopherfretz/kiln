// An object built by a constructor that reads a constant of a template whose
// definition comes after the first use of the object: clang keeps the failed
// evaluation and initializes it at start-up, kiln folds it at the end of the
// unit (WP-5804). The value is the same.
struct L { int v; constexpr L(int x) : v(x) {} };
template <class T> struct V { static const double d; };
template <class T> struct X { static L m; };
template <class T> L X<T>::m((int)V<int>::d + (__builtin_is_constant_evaluated() ? 10 : 50));
int use(L &a) { return a.v; }
int first() { return use(X<int>::m); }
template <class T> const double V<T>::d = 6;
int second() { return use(X<long>::m); }
int main() { return first() + second(); }
