// [temp.point]/7: the class is complete. The second assertion
// observes the point at which the body was made.
//@ expect: compile-ok
//@ std: c++23
struct P {};
struct Late;
template<class> struct Dep { using type = Late; };
template<class T> constexpr void check() {
  static_assert(sizeof(T) > 0);
  static_assert(!requires { sizeof(typename Dep<T>::type); });
}
void g() { check<P>(); }
struct Late {};
