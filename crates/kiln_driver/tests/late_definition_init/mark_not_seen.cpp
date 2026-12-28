// Not marked, although g++ gives 1: the constraint holds only once `Late` is complete, and no argument names `Late`.
struct Late;
template <class T> struct To { using type = Late; };
template <class T> concept Complete = requires { sizeof(typename To<T>::type); };
template <class T> constexpr int pick() { return 1; }
template <class T> requires Complete<T> constexpr int pick() { return 2; }
template <class T> int v = pick<T>();
int first = v<int>;
struct Late {};
int main() { return v<int>; }
