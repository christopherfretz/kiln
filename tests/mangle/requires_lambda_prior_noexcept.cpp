// A use of noexcept can number the pattern's requirement closure before the
// first declaration of the explicit specialization.
template <class T> int primary(T) noexcept(requires { [] { return T{}; }; }) {
  return [] { return 3; }();
}
static_assert(noexcept(primary(1L)));
template <> inline int primary<long>(long) noexcept { return [] { return 4; }(); }
int use() { return primary(1) + primary(1L); }
