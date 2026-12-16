namespace legacy {
struct NT { NT() noexcept; NT(const NT&) noexcept; NT(NT&&) noexcept;
  NT& operator=(const NT&) noexcept; NT& operator=(NT&&) noexcept; ~NT(); };
struct W { struct { struct { NT a; }; int x; }; union { int b; }; };
void use(W &p) { W w; W t=p; W u=static_cast<W&&>(p); t=p; u=static_cast<W&&>(w); }
}
