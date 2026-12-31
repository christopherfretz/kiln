// [temp.point]: the call precedes the definition of Later. A partial
// specialization defines the argument of probe.
#include <functional>
struct Later;
template<class> struct Dep { using type = Later; };
template<class T> constexpr int probe() {
  if constexpr (requires { sizeof(typename Dep<T>::type); }) return 2;
  return 1;
}
int read() { return probe<std::function<void()>>(); }
struct Later {};
int main() { return read(); }
