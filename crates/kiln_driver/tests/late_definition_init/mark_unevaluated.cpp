// A variable's size alone is asked for: its initializer is not needed, but what completes its type is.
template <class T> int sized = sizeof(T);
template <class T> struct Size { static constexpr int n = sizeof(sized<T>); };
struct S { char size[Size<S>::n]; int x[2]; };
enum E { in_lambda = [] { struct L { char c[sizeof(sized<L>)]; int x[2]; }; return 1; }() };
int main() { return sized<S>; }
