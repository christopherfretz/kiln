// [over.match.copy]/1.2, [temp.inst]/2: copy-initializing `Meta` from `Src`
// calls `Src::operator D<long>()`, whose result is derived from `Meta`
// although `D<long>` was not instantiated before the conversion (the
// function is defined after its uses), and slices it: `m.d` is the `D`
// object's (WP-5056). Matches clang 19 and 22.
//@ expect: run
//@ strict-diags
//@ stdout: 42 7
extern "C" int printf(const char*, ...);
struct Meta { int d; };
template <class T> struct D : Meta { T extra; };
struct Src {
  int v;
  operator D<long>() const;
};
Meta f(Src s) { Meta m = s; return m; }
int g(Meta m) { return m.d; }
int h(Src s) { return g(s); }
Src::operator D<long>() const {
  D<long> r;
  r.d = v;
  r.extra = 1;
  return r;
}
int main() {
  printf("%d %d\n", f(Src{42}).d, h(Src{7}));
  return 0;
}
