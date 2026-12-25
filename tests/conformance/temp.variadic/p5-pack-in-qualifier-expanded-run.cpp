// [temp.variadic]/5, /8: a pack named in a qualifier or in explicit template
// arguments is expanded by the `...` around it, also through a
// lambda-expression that has packs of its own.
//@ expect: run
template <class T> struct M {
  struct X {
    static constexpr int n = 5;
  };
  static constexpr int n = 1;
  template <class U> static constexpr int m() { return 2; }
};
template <class T> constexpr int v = 1;
template <class... Ts> constexpr int members() {
  return (M<Ts>::n + ... + 0) + (v<Ts> + ... + 0) + (M<Ts>::template m<Ts>() + ... + 0);
}
template <class... Ts> constexpr int own_pack() {
  return [](auto... x) {
    return (M<Ts>::n + ... + 0) + (decltype(x)::n + ... + 0) + int(sizeof...(Ts));
  }(typename M<Ts>::X{}...);
}
template <class... Ts> constexpr int statements() {
  int r = 0;
  ([&] { r += M<Ts>::n + v<Ts>; }(), ...);
  ([&] { r += [] { return M<Ts>::X::n; }(); }(), ...);
  return r;
}
template <class... Ts> constexpr int calls() {
  return (0 + ... + [](auto... x) { return M<Ts>::template m<Ts>() + (0 + ... + x); }(1, 2));
}
template <class... Ts> int local_class() {
  return (0 + ... + [] {
    struct S {
      char e[M<Ts>::n];
      char f[sizeof(Ts)];
    } s;
    return int(sizeof(s.e) + sizeof(s.f));
  }());
}
template <class T> concept Never = sizeof(T) == 99;
struct X {};
template <class T, class... Ts> constexpr int discarded() {
  return (0 + ... + [](int i) { if constexpr (!Never<T>) return i; else return Ts::nope; }(3));
}
int main() {
  if (members<int, char>() != 8 || members<>() != 0) return 1;
  if (own_pack<int, char>() != 14 || own_pack<>() != 0) return 2;
  if (statements<int, char, long>() != 21) return 3;
  if (calls<int, char>() != 10) return 4;
  if (local_class<char, char>() != 4) return 5;
  if (discarded<X, X, X, X>() != 9 || discarded<X>() != 0) return 6;
}
