//@ expect: run
//@ std: c++20
//@ oracle: none
//@ skip(clang): clang 22 does not link this program
// WP-5656: a reference named by an evaluated `typeid` in a discarded statement
// is instantiated, as clang 19 and 22 both do: it may be usable in constant
// expressions. The program must link and run. clang 22 fails to link it by a bug
// of its own: it emits the variable but not the function its initializer calls.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} };
int runs;
template<class T> P &mk() { ++runs; return *new P; }
template<class T> P &vr = mk<T>();
template<class T> struct A { static P &r; };
template<class T> P &A<T>::r = mk<T>();
int main() {
  if constexpr (false) { (void)typeid(vr<int>); (void)typeid(A<long>::r); }
  return runs - 2;
}
