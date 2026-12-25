// `T{y}` with a prvalue `y` of the class T in a signature (WP-6087):
// `tl <T> <y> E`, the braces around y's own expression. T is not an
// aggregate.
struct C {
  int n;
  constexpr C(int v = 0) : n(v) {}
  constexpr C(const C &o) : n(o.n) {}
  constexpr int g() const { return n; }
};
template <class T> auto p1(T) -> decltype(C{C{sizeof(T)}}.n) { return 0; }
template <class T> auto p2(T) -> decltype(C{(C{(int)sizeof(T)})}.n) { return 0; }
template <class T> auto p3(T) -> decltype(C(C{(int)sizeof(T)}).n) { return 0; }
template <class T> auto p4(T) -> decltype(C{C((int)sizeof(T))}.n) { return 0; }
template <class T> auto p5(T) -> decltype(C{C{C{(int)sizeof(T)}}}.n) { return 0; }
template <class T> auto p6(T) -> decltype(T{T{}}.n) { return 0; }
template <class T> auto p8(T) -> decltype(C{(int)sizeof(T)}.n) { return 0; }
template <class T> int p9(T, int (*)[C{C{sizeof(T)}}.g()] = 0) { return 0; }
template <class T> auto pb(T) -> decltype(sizeof(C{C{}}) + sizeof(T)) { return 0; }
template <class T> auto pc(T, C c) -> decltype(C{C{c.n + (int)sizeof(T)}}.g()) { return 0; }
template <class T> auto pd(T, C c) -> decltype(C{static_cast<C>((int)sizeof(T))}.g()) { return 0; }
void use() {
  p1(1); p2(1); p3(1); p4(1); p5(1); p6(C()); p8(1); p9(1); pb(1); pc(1, 1); pd(1, 1);
}
// The signatures of a class template's members and friends, made again when
// the class is instantiated, keep the braces; the two `o` and the two `q` stay
// overloads. The inner object has parentheses: in such a signature clang 19
// writes `cv` for every `C{x}` (clang 22: `tl`).
template <class T> struct M {
  template <class U> auto m(U) -> decltype(C{C((int)sizeof(U))}.n) { return 0; }
  template <class U> friend auto fr(M, U) -> decltype(C{C((int)sizeof(U))}.n) { return 0; }
  template <class U> friend auto fr(M, U, T) -> decltype(C{C{C((int)sizeof(U))}}.n) { return 0; }
  template <class U> auto o(U) -> decltype(C{C{sizeof(U)}}.n) { return 0; }
  template <class U> auto o(U) -> decltype(C(C{sizeof(U)}).n) { return 0; }
  template <class U> friend auto q(M, U) -> decltype(C{C{sizeof(U)}}.n) { return 0; }
  template <class U> friend auto q(M, U) -> decltype(C(C{sizeof(U)}).n) { return 0; }
};
void use_member(M<int> x) {
  x.m(1); fr(x, 1); fr(x, 1, 1);
}
