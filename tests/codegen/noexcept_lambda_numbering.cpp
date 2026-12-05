// A lambda in a template's instantiated exception specification is
// numbered before body lambdas of the same signature.
inline void inl() noexcept(noexcept([]{}())) { []{}(); }
template<class T> void dep() noexcept(noexcept([]{ return T{}; }())) { []{}(); }
template<class T> void nondep() noexcept(noexcept([]{}())) { []{}(); }
template<class T> struct C {
  void mem() noexcept(noexcept([]{ return T{}; }())) { []{}(); }
};
inline auto outer = []() noexcept(noexcept([]{}())) { []{}(); };
inline auto generic = []<class T>() noexcept(noexcept([] { return T{}; }())) { []{}(); };
inline auto pack = []<class... Ts>() noexcept((noexcept([] { return sizeof(Ts); }()) && ...)) {
  []{}();
};
inline auto twice = []() noexcept(noexcept([]{}()) || noexcept([]{}())) { []{}(); };
template<class T> void direct() noexcept([]() noexcept { return sizeof(T) > 1; }()) {
  [](int){}(1);
  []{}();
}
void use(C<int>& c) {
  inl(); dep<int>(); nondep<int>(); c.mem(); outer(); direct<int>();
  generic.operator()<int>(); pack.operator()<int, long>(); twice();
}

// Clang 19 counts the closure checked in the requirement before the
// body's closure. Clang 22 gives the body's closure the first number.
template<class T> requires ([] { return true; }())
constexpr int constrained(T) { return 3; }
template<class T>
int requirement(T) noexcept(requires { [] { return constrained(T{}); }; }) {
  return [] { return 3; }();
}
int use_requirement() { return requirement(0); }
