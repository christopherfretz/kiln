// The vtable of `V<int>` uses `V<int>::m`: first where the object is defined.
constexpr int f(int);
template <class T> struct V { virtual int g() { return m; } static int m; };
template <class T> int V<T>::m = f(T());
V<int> object;
constexpr int f(int) { return 5; }
int main() { return object.g(); }
