// Mangled names and IR of specializations whose template argument is a GNU or
// clang vector value (`Xtl <vec-type> <lanes> EE`, trailing `+0` lanes dropped,
// as clang's `mangleValueInTemplateArg`); conformance in
// tests/conformance/temp.arg.nontype/vector-argument-run.cpp. WP-3896.
typedef int v4 __attribute__((vector_size(16)));
typedef float v4f __attribute__((vector_size(16)));
typedef short v4s __attribute__((vector_size(8)));
typedef int ev4 __attribute__((ext_vector_type(4)));
typedef bool bv4 __attribute__((ext_vector_type(4)));
struct Box { v4 v; };
template <auto V> struct S {};
template <auto V> int f() { return (int)V[0]; }
template <auto V> int f2() { return (int)V[2]; }
template <auto V> int fb() { return (int)V.v[0]; }
void use_s(S<v4{1, 2, 3, 4}>) {}
int run() {
  use_s(S<v4{1, 2, 3, 4}>{});
  return f<v4{1, 2, 3, 4}>()
       + f<v4{0, 0, 0, 0}>()
       + f<v4{1, 2, 0, 0}>()
       + f<v4{-1, 0, 3, 0}>()
       + f<v4f{1.0f, -0.0f, 0.0f, 2.5f}>()
       + f<v4f{0.0f, 0.0f, 0.0f, 0.0f}>()
       + f<v4f{1.0f, 0.0f, 0.0f, 0.0f}>()
       + f<v4f{1.0f, 0.0f, 0.0f, -0.0f}>()
       + f2<ev4{1, 2, 3, 4}>()
       + f<bv4{true, false, true, false}>()
       + f<bv4{false, false, false, false}>()
       + f<v4s{1, 2, 0, 0}>()
       + fb<Box{v4{1, 2, 0, 0}}>()
       + fb<Box{v4{0, 0, 0, 0}}>();
}
