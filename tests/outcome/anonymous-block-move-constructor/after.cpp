template <class T> struct M {
  M() = default;
  M(const M &) = default;
  M(M &&) requires (sizeof(T) == 1) = default;
  T x;
};

int f() {
  union { int i; M<int> m; };
  // The first member.
  i = 1;
  return i;
}

int g() {
  union { int i; M<char> m; };
  // The first member.
  i = 1;
  return i;
}
