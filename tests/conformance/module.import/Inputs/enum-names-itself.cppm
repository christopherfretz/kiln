export module enum_self;
export {
template <class T> struct A {
  enum M : int { X = 1, Y = sizeof(M) + sizeof(T), Z = requires { sizeof(M); } ? 7 : 2 };
};
template <class T> constexpr int f() {
  struct L { enum class M { X = 1, Y = sizeof(M) + sizeof(T) }; };
  enum M : int { X = 1, Y = sizeof(M) + sizeof(T) };
  return int(L::M::Y) * 100 + Y;
}
inline A<short> made;
}
