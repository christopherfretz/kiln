// The first uses come before the definition of the member, which nothing can evaluate before it is seen; what the
// initializers reach is defined between the two, as is the class around the first use. No mark.
constexpr int between(int);
template <class T> struct X { static int by_call; static int by_class; };
int *first = &X<int>::by_call;
struct Open { static constexpr int *use = &X<Open>::by_class; int x[2]; };
constexpr int between(int x) { return x; }
template <class T> int X<T>::by_call = between(3);
template <class T> int X<T>::by_class = sizeof(T);
int main() { return *first + *Open::use; }
