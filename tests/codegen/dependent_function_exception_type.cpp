// A nested function type keeps the pattern's dependent exception spec,
// including for instantiations where the expression evaluates to false.
struct C {};
void no_throw() noexcept {}
void throwing() {}

template<class T> void b(T, void (*)() noexcept(sizeof(T) > 1)) {}
template<class T> void r(T, void (&f)() noexcept(sizeof(T) > 1)) { f(); }
template<class T> void m(T, void (C::*)() const noexcept(sizeof(T) > 1)) {}
template<class T> auto q(T) -> void (*)() noexcept(sizeof(T) > 1) { return no_throw; }
template<class T> void depth(T x, void (*)() noexcept(sizeof(x) > 1)) {}
template<class T> auto result(T x) -> void (*)() noexcept(sizeof(x) > 1) { return no_throw; }

void use() {
  b(1, no_throw);
  b('c', throwing);
  r(1, no_throw);
  m(1, nullptr);
  q(1)();
  depth(1, no_throw);
  result(1)();
}
