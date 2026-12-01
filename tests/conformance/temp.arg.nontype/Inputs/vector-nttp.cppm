// Exported module for BMI round-trip of vector-typed NTTPs (WP-3896).
export module vector_nttp;
export typedef int v4 __attribute__((vector_size(16)));
export typedef bool bv4 __attribute__((ext_vector_type(4)));
export template <auto V> struct VecBox { static constexpr auto val = V; };
export template <auto V> constexpr int lane(int i) { return V[i]; }
export inline VecBox<v4{1, 2, 3, 4}> g_box;
