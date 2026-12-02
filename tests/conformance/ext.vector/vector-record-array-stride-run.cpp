// Arrays of records/unions containing vectors whose LLVM IR ABI alignment
// exceeds the C++ alignment (e.g. `<3 x double>`, `<2 x fp128>`, `<3 x fp128>`
// on AArch64) must emit packed constant structs `<{ ... }>` with explicit
// padding so array stride matches `sizeof(T)` (WP-3946).
//@ expect: run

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
constexpr LD2 ga_ld2[2] = {{{1, 2}, 7}, {{3, 4}, 8}};
constexpr LD3 ga_ld3[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
constexpr LD2VS ga_ld2vs[2] = {{{1, 2}, 7}, {{3, 4}, 8}};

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

__attribute__((noinline)) int get_d3(int i) { return ga_d3[i].tail; }
__attribute__((noinline)) double get_d3_lane(int i, int k) { return ga_d3[i].v[k]; }
__attribute__((noinline)) int get_f3(int i) { return ga_f3[i].tail; }
__attribute__((noinline)) int get_i3(int i) { return ga_i3[i].tail; }
__attribute__((noinline)) int get_d4(int i) { return ga_d4[i].tail; }
__attribute__((noinline)) int get_ld2(int i) { return ga_ld2[i].tail; }
__attribute__((noinline)) long double get_ld2_lane(int i, int k) { return ga_ld2[i].v[k]; }
__attribute__((noinline)) int get_ld3(int i) { return ga_ld3[i].tail; }
__attribute__((noinline)) long double get_ld3_lane(int i, int k) { return ga_ld3[i].v[k]; }
__attribute__((noinline)) int get_ld2vs(int i) { return ga_ld2vs[i].tail; }

__attribute__((noinline)) int get_head(int i) { return ga_head[i].tail; }
__attribute__((noinline)) double get_head_lane(int i, int k) { return ga_head[i].v[k]; }
__attribute__((noinline)) double get_char_lane(int i, int k) { return ga_char[i].v[k]; }
__attribute__((noinline)) int get_outer_x(int i) { return ga_outer[i].x; }
__attribute__((noinline)) int get_outer_tail(int i) { return ga_outer[i].a.tail; }
__attribute__((noinline)) int get_outer_arr_y(int i) { return ga_outer_arr[i].y; }
__attribute__((noinline)) int get_outer_arr_tail(int i, int j) { return ga_outer_arr[i].arr[j].tail; }
__attribute__((noinline)) int get_mat_tail(int i, int j) { return ga_mat[i][j].tail; }

__attribute__((noinline)) int get_a32(int i) { return ga_a32[i].tail; }
__attribute__((noinline)) int get_a64(int i) { return ga_a64[i].tail; }

__attribute__((noinline)) double get_ud3(int i, int k) { return ga_ud3[i].v[k]; }
__attribute__((noinline)) double get_ump(int i, int k) { return ga_ump[i].v[k]; }
__attribute__((noinline)) double get_ump1(int i, int k) { return ga_ump1[i].v[k]; }
__attribute__((noinline)) int get_hud3s(int i) { return ga_hud3s[i].tail; }

__attribute__((noinline)) int get_mut(int i) { return g_mut[i].tail; }
__attribute__((noinline)) int get_static_local(int i) {
  static D3 sl[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
  return sl[i].tail;
}
__attribute__((noinline)) int get_local_const(int i) {
  D3 loc[2] = {{{1, 2, 3}, 7}, {{4, 5, 6}, 8}};
  return loc[i].tail;
}
__attribute__((noinline)) int get_local_dyn(int i, int x) {
  D3 loc[2] = {{{1, 2, 3}, x}, {{4, 5, 6}, 8}};
  return loc[i].tail;
}

int main() {
  if (get_d3(0) != 7 || get_d3(1) != 8) return 1;
  if (get_d3_lane(1, 0) != 4.0 || get_d3_lane(1, 2) != 6.0) return 2;
  if (get_f3(0) != 7 || get_f3(1) != 8) return 3;
  if (get_i3(0) != 7 || get_i3(1) != 8) return 4;
  if (get_d4(0) != 7 || get_d4(1) != 8) return 5;
  if (get_ld2(0) != 7 || get_ld2(1) != 8) return 6;
  if (get_ld2_lane(1, 0) != 3.0L || get_ld2_lane(1, 1) != 4.0L) return 7;
  if (get_ld3(0) != 7 || get_ld3(1) != 8) return 8;
  if (get_ld3_lane(1, 0) != 4.0L || get_ld3_lane(1, 2) != 6.0L) return 9;
  if (get_ld2vs(0) != 7 || get_ld2vs(1) != 8) return 10;

  if (get_head(0) != 5 || get_head(1) != 10) return 11;
  if (get_head_lane(0, 0) != 2.0 || get_head_lane(1, 2) != 9.0) return 12;
  if (get_char_lane(0, 0) != 2.0 || get_char_lane(1, 2) != 8.0) return 13;
  if (get_outer_x(0) != 10 || get_outer_x(1) != 20) return 14;
  if (get_outer_tail(0) != 7 || get_outer_tail(1) != 8) return 15;
  if (get_outer_arr_y(0) != 10 || get_outer_arr_y(1) != 20) return 16;
  if (get_outer_arr_tail(1, 0) != 12 || get_outer_arr_tail(1, 1) != 16) return 17;
  if (get_mat_tail(0, 1) != 12 || get_mat_tail(1, 0) != 21 || get_mat_tail(1, 1) != 22) return 18;

  if (get_a32(0) != 7 || get_a32(1) != 8) return 19;
  if (get_a64(0) != 7 || get_a64(1) != 8) return 20;

  if (get_ud3(1, 0) != 4.0 || get_ud3(1, 2) != 6.0) return 21;
  if (get_ump(1, 0) != 4.0 || get_ump(1, 2) != 6.0) return 22;
  if (get_ump1(1, 0) != 4.0 || get_ump1(1, 2) != 6.0) return 23;
  if (get_hud3s(0) != 7 || get_hud3s(1) != 8) return 24;

  if (get_mut(0) != 7 || get_mut(1) != 8) return 25;
  if (get_static_local(0) != 7 || get_static_local(1) != 8) return 26;
  if (get_local_const(0) != 7 || get_local_const(1) != 8) return 27;
  if (get_local_dyn(0, 7) != 7 || get_local_dyn(1, 7) != 8) return 28;
  return 0;
}
