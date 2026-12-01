// Header for PCH round-trip of vector-typed NTTPs (WP-3896).
#pragma once
typedef int v4 __attribute__((vector_size(16)));
typedef bool bv4 __attribute__((ext_vector_type(4)));
template <auto V> struct VecBox { static constexpr auto val = V; };
template <auto V> constexpr int lane(int i) { return V[i]; }
inline VecBox<v4{1, 2, 3, 4}> g_box;
