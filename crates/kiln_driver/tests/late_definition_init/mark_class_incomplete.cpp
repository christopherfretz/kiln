// The first use is inside `S` and `E`, which are incomplete there.
template <class T> int v = sizeof(T);
struct S {
  char size[sizeof(v<S>)];
  int x[2];
};
enum E : char { one = sizeof(v<E>) };
int main() { return v<S> + v<E>; }
