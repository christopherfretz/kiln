// [temp.point]: Later is incomplete at the call, even though the
// argument is a specialization of a primary with no definition.
//@ expect: run
//@ exit: 1
//@ std: c++20
template<class> struct F;
template<class R> struct F<R()> {};
struct Later;
template<class> struct Dep { using type = Later; };
template<class T> constexpr int probe() {
  if constexpr (requires { sizeof(typename Dep<T>::type); }) return 2;
  return 1;
}
int read() { return probe<F<void()>>(); }
struct Later {};
int main() { return read(); }
