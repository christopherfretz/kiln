// WP-4620: equivalent specializations keep their exception types.
// Resolving the chosen member leaves its unused overloads deferred.
//@ expect: run
//@ oracle: gcc
//@ std: c++20

template<class T> struct H {
  H() noexcept(sizeof(T)>1);
  H(int) noexcept(T::unused);
  ~H() noexcept(sizeof(T)>1);
  operator int() noexcept(sizeof(T)>1);
  operator double() noexcept(T::unused);
};
template<> H<long>::H() noexcept {}
template<> H<long>::~H() noexcept {}
template<> H<long>::operator int() noexcept { return 1; }
template<> H<char>::H() noexcept(false) {}
template<> H<char>::~H() noexcept(false) {}
template<> H<char>::operator int() noexcept(false) { return 2; }
int main() {
  H<long> a;
  H<char> b;
  static_assert(noexcept(H<long>()), "");
  static_assert(!noexcept(H<char>()), "");
  static_assert(noexcept(int(a)), "");
  static_assert(!noexcept(int(b)), "");
  return static_cast<int>(a) + static_cast<int>(b) != 3;
}
