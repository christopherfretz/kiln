// What a trait asks of a member that its overload resolution chooses among or
// calls: the exception specification of a destructor, of a conversion function
// and of a default member initializer, whether a constructor is explicit, and
// the constraint of a defaulted `==`. `f` is defined later.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
template <class T> struct Destroyed {
  ~Destroyed() noexcept(LATE(T)) {}
};
template <class T> struct Converted {
  operator int *() noexcept(LATE(T)) { return 0; }
};
template <class T> int g() noexcept(LATE(T)) { return 1; }
template <class T> struct Initialized {
  int k = g<T>();
};
template <bool B> int h() noexcept(B) { return 1; }
template <class T> struct Defaulted {
  int k = h<LATE(T)>();
  Defaulted() = default;
};
template <class T> struct Explicit {
  explicit(LATE(T)) Explicit(int);
};
struct Argument {
  Argument(Explicit<int>);
};
template <class T> struct Compared {
  int a;
  bool operator==(const Compared &) const requires(LATE(T) != 0)
  = default;
};
template <class T> struct X {
  static int destroyed, converted, initialized, defaulted, is_explicit, compared;
};
template <class T> int X<T>::destroyed = __is_nothrow_constructible(Destroyed<T>[2]);
template <class T> int X<T>::converted = __is_nothrow_constructible(int *, Converted<T>);
template <class T> int X<T>::initialized = __is_nothrow_constructible(Initialized<T>);
template <class T> int X<T>::defaulted = __is_nothrow_constructible(Defaulted<T>);
template <class T> int X<T>::is_explicit = __is_constructible(Argument, T);
template <class T> int X<T>::compared = __is_trivially_equality_comparable(Compared<T>);
int r = X<int>::destroyed + X<int>::converted + X<int>::initialized + X<int>::defaulted + X<int>::is_explicit +
        X<int>::compared;
constexpr int f() { return 7; }
int second = noexcept(((Destroyed<int> *)0)->~Destroyed()) + noexcept((int *)Converted<int>()) +
             noexcept(Initialized<int>()) + noexcept(Defaulted<int>()) + sizeof(Explicit<int>) +
             __is_trivially_equality_comparable(Compared<int>);
int main() {
  return X<int>::destroyed + 2 * X<int>::converted + 4 * X<int>::initialized + 8 * X<int>::defaulted +
         16 * X<int>::is_explicit + 32 * X<int>::compared;
}
