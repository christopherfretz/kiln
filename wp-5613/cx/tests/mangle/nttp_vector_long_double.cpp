// `long double` vector non-type template arguments (`x86_fp80` with 6 bytes of
// tail padding per 16-byte lane on x86-64, `fp128` on AArch64), including
// `ext_vector_type(3)` and class NTTPs holding them (WP-3913).
typedef long double ld2 __attribute__((vector_size(32)));
typedef long double ld3 __attribute__((ext_vector_type(3)));
struct LV { ld2 v; };
struct LV3 { ld3 v; };
template <auto V> int f() { return (int)V[0]; }
template <auto V> int flv() { return (int)V.v[0]; }
int run() {
  return f<ld2{1, 2}>()
       + f<ld2{0, 0}>()
       + f<ld2{1.5L, -2.25L}>()
       + f<ld2{0.0L, -0.0L}>()
       + f<ld3{1, 2, 3}>()
       + f<ld3{1, 0, 0}>()
       + f<ld3{0, 0, 0}>()
       + flv<LV{{3, 4}}>()
       + flv<LV{{3, 5}}>()
       + flv<LV{{0, 0}}>()
       + flv<LV3{{1.5L, -2.25L, 0.0L}}>();
}
