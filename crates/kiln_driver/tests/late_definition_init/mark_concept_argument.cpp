// Only the argument of a concept, whose requirement names no type of its own, is completed after the first use. clang
// asks at the end of the unit, g++ at the use.
struct From;
template <class T> struct Name { using type = From; };
template <class T> concept Has = requires { typename T::type; };
template <class T> int v = Has<typename Name<T>::type> ? 5 : 6;
int use() { return v<int>; }
struct From { using type = int; };
int main() { return use(); }
