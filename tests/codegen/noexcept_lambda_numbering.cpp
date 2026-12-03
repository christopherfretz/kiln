// A lambda in a template's instantiated exception specification is
// numbered before body lambdas of the same signature.
inline void inl() noexcept(noexcept([]{}())) { []{}(); }
template<class T> void dep() noexcept(noexcept([]{ return T{}; }())) { []{}(); }
template<class T> void nondep() noexcept(noexcept([]{}())) { []{}(); }
template<class T> struct C {
  void mem() noexcept(noexcept([]{ return T{}; }())) { []{}(); }
};
inline auto outer = []() noexcept(noexcept([]{}())) { []{}(); };
template<class T> void direct() noexcept([]() noexcept { return sizeof(T) > 1; }()) {
  [](int){}(1);
  []{}();
}
void use(C<int>& c) { inl(); dep<int>(); nondep<int>(); c.mem(); outer(); direct<int>(); }
