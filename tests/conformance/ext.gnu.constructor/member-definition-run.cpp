// GNU `constructor` written only on the out-of-class definition of a class
// template's static member function: the instantiated member is a
// constructor function (clang `InitFunctionInstantiation` instantiates the
// definition's attributes; WP-4505). g++ calls it only when the attribute is
// on the declaration in the class.
//@ expect: run
//@ exit: 50
inline int n = 7;
template <class T> struct K { static void f(); };
template <class T> [[gnu::constructor]] void K<T>::f() { n = 50; }
void (*volatile p)() = &K<int>::f;
int main() { return n; }
