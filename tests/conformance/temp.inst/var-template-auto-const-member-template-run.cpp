//@ expect: run
//@ std: c++20
// WP-6004: a member template of a class template instance, `const auto`. Used
// in an inline function that nothing calls, `v` is started, as with clang.
// Where only a body that is never instantiated or a discarded statement names
// it, clang 22 starts it and clang 19 does not.
int count;
int e() { return ++count; }
template <class U> struct C {
  template <class T> static inline const auto v = e();
};
inline void use() { (void)&C<int>::v<int>; }
template <class T> void never() { (void)&C<int>::v<char>; }
inline void discarded() { if constexpr (false) (void)&C<int>::v<long>; }
#if __clang_major__ < 22
int main() { return count != 1; }
#else
int main() { return count != 3; }
#endif
