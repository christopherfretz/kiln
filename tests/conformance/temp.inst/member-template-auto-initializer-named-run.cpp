//@ expect: run
//@ std: c++20
// WP-6004: the type of a member template's specialization comes from its
// initializer. Clang 19 instantiates the initializer at an odr-use, so what it
// uses is not started where the specialization is only named: a static data
// member, another member template's specialization, one that a constant in
// between reads. An odr-use, also a later one, starts it. Clang 22
// instantiates the initializer at the first naming and starts it there.
bool started[16];
int e(int i) { started[i] = true; return i; }
int reg(const void *) { return 1; }
template <class T, int I> struct M {
  static inline const int constant = e(I);
  static inline auto deduced = T(e(I));
};
template <class U> struct N {
  template <class T, int I> static inline auto deduced = T(e(I));
};
template <class U> struct O {
  template <class T, int I> static inline auto a = reg(&M<T, I>::constant);
  template <class T, int I> static inline const auto b = reg(&M<T, I>::deduced);
  template <class T, int I> static inline auto c = reg(&N<U>::template deduced<T, I>);
  template <class T, int I> static inline const int middle = reg(&M<T, I>::constant);
  template <class T, int I> static inline auto d = reg(&O<U>::template middle<T, I>);
};

using A = decltype(O<int>::a<int, 1>);
using B = decltype(O<int>::b<int, 2>);
using C = decltype(O<int>::c<int, 3>);
using D = decltype(O<int>::d<int, 4>);
constexpr bool nothrow = noexcept(O<int>::a<int, 5>);

template <class T> int use() {
  return reg(&O<T>::template a<T, 6>) + reg(&O<T>::template b<T, 7>) +
         reg(&O<T>::template c<T, 8>) + reg(&O<T>::template d<T, 9>);
}
using NamedBefore = decltype(O<int>::a<int, 6>);
using NamedBefore2 = decltype(O<int>::b<int, 7>);
using NamedBefore3 = decltype(O<int>::c<int, 8>);
using NamedBefore4 = decltype(O<int>::d<int, 9>);
int used = use<int>();
// The constant in between is used without the variable that named it.
using NamedBefore5 = decltype(O<int>::d<int, 10>);
template <class T> int use_middle() { return reg(&O<T>::template middle<T, 10>); }
int used_middle = use_middle<int>();
// The member is used without the variable that named it.
using NamedBefore6 = decltype(O<int>::a<int, 11>);
int used_member = reg(&M<int, 11>::constant);

int main() {
  for (int i = 1; i <= 5; ++i)
    if (started[i] != (__clang_major__ >= 22)) return i;
  for (int i = 6; i <= 11; ++i)
    if (!started[i]) return i;
}
