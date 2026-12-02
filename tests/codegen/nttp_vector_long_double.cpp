// IR and mangling differential for `long double` vector constants and NTTPs
// (`x86_fp80` with 6-byte lane tail padding on x86-64, `fp128` on AArch64;
// WP-3913).
typedef long double ld2 __attribute__((vector_size(32)));
typedef long double ld3 __attribute__((ext_vector_type(3)));
struct LV { ld2 v; };
struct LV3 { ld3 v; };
constexpr LV g{{3.0L, 4.0L}};
constexpr LV3 g3{{1.5L, -2.25L, 0.0L}};
template <auto V> long double f() { return V[0]; }
template <auto V> long double flv() { return V.v[0] + V.v[1]; }
long double run() {
  return g.v[0] + g.v[1] + g3.v[0]
       + f<ld2{1, 2}>()
       + f<ld2{0, 0}>()
       + f<ld2{1.5L, -2.25L}>()
       + f<ld2{0.0L, -0.0L}>()
       + f<ld3{1, 2, 3}>()
       + f<ld3{1, 0, 0}>()
       + flv<LV{{3, 4}}>()
       + flv<LV3{{1.5L, -2.25L, 0.0L}}>();
}
