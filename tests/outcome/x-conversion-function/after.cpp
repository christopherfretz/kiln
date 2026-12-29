struct Reading { operator int() const; operator long() const; };
struct Base { int b; };
struct Derived : Base { int d; };
bool use(const Reading& r) { return static_cast<long>(r) == 0; }
int bits(float f) { return __builtin_bit_cast(int, f); }
Base* up(Derived* d) { return d; }
Derived* down(Base* b) { return static_cast<Derived*>(b); }
