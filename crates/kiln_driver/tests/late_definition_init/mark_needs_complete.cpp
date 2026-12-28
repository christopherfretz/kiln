// Only a pointer conversion needs the class, or a call the default argument, that comes after the first use. g++
// instantiates the initializers at that use and rejects them.
struct To {};
struct From;
template <class T> struct Name { using type = From; };
template <class T> constexpr typename Name<T>::type *from() { return nullptr; }
constexpr To *to() { return nullptr; }
namespace N { struct A {}; constexpr int f(A, int b) { return b; } }

template <class T> int cast_from = static_cast<To *>(from<T>()) == nullptr;
template <class T> int cast_to = static_cast<typename Name<T>::type *>(to()) == nullptr;
template <class T> int default_argument = f(T());
int first() { return cast_from<int> + cast_to<int> + default_argument<N::A>; }

struct From : To {};
namespace N { constexpr int f(A, int b = 7); }
int main() { return first(); }
