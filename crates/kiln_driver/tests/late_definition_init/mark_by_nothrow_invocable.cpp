// `__is_nothrow_invocable` is GCC's (16 has it, clang 22 does not): the only
// trait that calls through a pointer, or through an object's `operator()`.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
struct Throw {
  template <class U> Throw(U) noexcept(LATE(U)) {}
};
typedef void (*F)(Throw) noexcept;
template <class T> struct Q {
  int operator()() noexcept(LATE(T)) { return 1; }
};
template <class T> struct X {
  static int pointer, object;
};
template <class T> int X<T>::pointer = __is_nothrow_invocable(F, T);
template <class T> int X<T>::object = __is_nothrow_invocable(Q<T>);
int r = X<int>::pointer + X<int>::object;
constexpr int f() { return 7; }
int second = noexcept(Throw(1)) + 2 * noexcept(((Q<int> *)0)->operator()());
int main() { return X<int>::pointer + 2 * X<int>::object; }
