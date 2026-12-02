// Aggregates containing vectors whose LLVM IR ABI alignment exceeds the
// C++ record alignment (e.g. `<3 x double>`, `<2 x fp128>`, `<3 x fp128>`
// on AArch64 where C++ vector alignment caps at 16 bytes, or unions whose
// active member has higher IR alignment than the union's size allows) must
// emit packed constant structs `<{ ... }>` with explicit padding so array
// element stride matches `sizeof(T)` (WP-3946).
typedef double d3 __attribute__((ext_vector_type(3)));
typedef float f3 __attribute__((ext_vector_type(3)));
typedef int i3 __attribute__((ext_vector_type(3)));
typedef double d4 __attribute__((vector_size(32)));
typedef long double ld2 __attribute__((ext_vector_type(2)));
typedef long double ld3 __attribute__((ext_vector_type(3)));
typedef long double ld2_vs __attribute__((vector_size(32)));

struct D3 { d3 v; int tail; };
struct F3 { f3 v; int tail; };
struct I3 { i3 v; int tail; };
struct D4 { d4 v; int tail; };
struct LD2 { ld2 v; int tail; };
struct LD3 { ld3 v; int tail; };
struct LD2VS { ld2_vs v; int tail; };

struct HeadD3 { int head; d3 v; int tail; };
struct CharD3 { char c; d3 v; };
struct Outer { D3 a; int x; };
struct OuterArr { D3 arr[2]; int y; };

struct alignas(32) AlignedD3_32 { d3 v; int tail; };
struct alignas(64) AlignedD3_64 { d3 v; int tail; };

struct S { int x; };
union UD3 { d3 v; char buf[48]; };
union UD3Small { d3 v; int x; };
union UMP { int S::* mp; d3 v; char buf[48]; };
union __attribute__((packed)) UMP1 { int S::* mp; d3 v; char buf[33]; };
struct HasUD3Small { UD3Small u; int tail; };

constexpr D3 ga_d3[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
constexpr F3 ga_f3[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
constexpr I3 ga_i3[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
constexpr D4 ga_d4[2] = {{{1, 2, 3, 4}, 7}, {{5, 6, 7, 8}, 8}};

// Zero vector lanes keep x86_64 independent of x86_fp80 constexpr freezing
// while still exercising the struct layout and constant packing on both arches;
// AArch64 also tests non-zero fp128 lanes below.
constexpr LD2 ga_ld2_z[2] = {{{0, 0}, 7}, {{0, 0}, 8}};
constexpr LD3 ga_ld3_z[2] = {{{0, 0, 0}, 7}, {{0, 0, 0}, 8}};
constexpr LD2VS ga_ld2vs_z[2] = {{{0, 0}, 7}, {{0, 0}, 8}};
#ifdef __aarch64__
constexpr LD2 ga_ld2[2] = {{{1, 2}, 7}, {{3, 4}, 8}};
constexpr LD3 ga_ld3[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
#endif

constexpr HeadD3 ga_head[2] = {{1, {2, 3, 4}, 5}, {6, {7, 8, 9}, 10}};
constexpr CharD3 ga_char[2] = {{1, {2, 3, 4}}, {5, {6, 7, 8}}};
constexpr Outer ga_outer[2] = {{{{1, 2, 3}, 7}, 10}, {{{4, 5, 6}, 8}, 20}};
constexpr OuterArr ga_outer_arr[2] = {
    {{{{1, 2, 3}, 7}, {{4, 5, 6}, 8}}, 10},
    {{{{9, 10, 11}, 12}, {{13, 14, 15}, 16}}, 20},
};
constexpr D3 ga_mat[2][2] = {
    {{{1, 2, 3}, 11}, {{4, 5, 6}, 12}},
    {{{7, 8, 9}, 21}, {{10, 11, 12}, 22}},
};

constexpr AlignedD3_32 ga_a32[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
constexpr AlignedD3_64 ga_a64[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};

constexpr UD3 ga_ud3[2] = {{{1, 2, 3}}, {{4, 5, 6}}};
constexpr UMP ga_ump[2] = {{.v = {1, 2, 3}}, {.v = {4, 5, 6}}};
constexpr UMP1 ga_ump1[2] = {{.v = {1, 2, 3}}, {.v = {4, 5, 6}}};
constexpr HasUD3Small ga_hud3s[2] = {{{{1, 2, 3}}, 7}, {{{4, 5, 6}}, 8}};

D3 g_mut[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
D3 g_zero[2];

int get_d3(int i) { return ga_d3[i].tail; }
int get_f3(int i) { return ga_f3[i].tail; }
int get_i3(int i) { return ga_i3[i].tail; }
int get_d4(int i) { return ga_d4[i].tail; }
int get_ld(int i) {
  int r = ga_ld2_z[i].tail + ga_ld3_z[i].tail + ga_ld2vs_z[i].tail;
#ifdef __aarch64__
  r += ga_ld2[i].tail + ga_ld3[i].tail;
#endif
  return r;
}
int get_nested(int i) {
  return ga_head[i].tail + ga_char[i].c + ga_outer[i].x + ga_outer[i].a.tail
       + ga_outer_arr[i].y + ga_outer_arr[i].arr[1].tail + ga_mat[i][1].tail;
}
int get_aligned(int i) { return ga_a32[i].tail + ga_a64[i].tail; }
int get_union(int i) {
  return (int)ga_ud3[i].v[0] + (int)ga_ump[i].v[0] + (int)ga_ump1[i].v[0]
       + ga_hud3s[i].tail;
}
int get_storage(int i) {
  static D3 sl[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
  D3 loc[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
  return g_mut[i].tail + g_zero[i].tail + sl[i].tail + loc[i].tail;
}
