namespace legacy {
struct NT {
  NT(const NT&) noexcept;
  NT(NT&&) noexcept;
  NT& operator=(const NT&) noexcept;
  NT& operator=(NT&&) noexcept;
  ~NT();
};
struct Named { NT a; union { int x; int y; }; };
struct W { struct { struct { NT a; union { int x; int y; }; }; }; };
template<class T> void exercise(T& p) {
  T q = p;
  T r = static_cast<T&&>(p);
  q = r;
  r = static_cast<T&&>(q);
}
void use(Named& n, W& w) { exercise(n); exercise(w); }
}
