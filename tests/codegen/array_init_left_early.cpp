// [stmt.jump]/2, [except.ctor]/3: clang's `pushIrregularPartialArrayCleanup`
// is a normal and an EH cleanup. A jump out of a statement expression in a
// later element destroys the elements up to `arrayinit.endOfInit` /
// `array.init.end`; a complete array deactivates the cleanup, and one that
// can neither throw nor be left keeps no trace of it (WP-5995).
struct Y { ~Y(); int k; };
Y mk();
int f() noexcept;
struct A { Y a[2]; };
void use(const A&) noexcept;

void by_return(bool k) { Y a[2] = {mk(), ({ if (k) return; Y{}; })}; }
void by_break(bool k) { for (;;) { Y a[3] = {mk(), ({ if (k) break; mk(); })}; } }
void nested(bool k) { Y a[2][2] = {{mk(), mk()}, {({ if (k) return; Y{}; })}}; }
void reference(bool k) { use(A{{mk(), ({ if (k) return; Y{}; })}}); }
void arm(bool c, bool k) { c ? use(A{{mk(), ({ if (k) return; Y{}; })}}) : (void)0; }
Y* new_array(bool k) { return new Y[2]{mk(), ({ if (k) return nullptr; Y{}; })}; }
Y* new_bound(int n, bool k) { return new Y[n]{mk(), ({ if (k) return nullptr; Y{}; })}; }
void quiet() { Y a[2] = {{f()}, {f()}}; }
