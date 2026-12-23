module;
#include <meta>
export module M;
export using info = std::meta::info;
export constexpr auto uc = std::meta::access_context::unchecked();
export namespace legacy {
  struct T { int m; void mf(int p); };
  struct D : T { };
  struct [[=9]] Other { };
  struct [[=42]] An { };
  inline int var = 0;
  template<class U> struct Tm { };
}
export template<info R> concept NotNull = R != info{};
export template<info R> struct Gen { using Y = int; };
export template<info R> requires NotNull<R> inline void hits() { }
export inline constexpr info v_base = bases_of(^^legacy::D, uc)[0];
export inline constexpr info v_parm = parameters_of(^^legacy::T::mf)[0];
export inline constexpr info v_ann = annotations_of(^^legacy::An)[0];
export inline constexpr info v_dms = data_member_spec(^^legacy::T, {.name = "x"});
export inline constexpr info v_val = std::meta::reflect_constant(42);
export inline constexpr info v_obj = std::meta::reflect_object(legacy::var);
export inline constexpr info v_sub = substitute(^^legacy::Tm, {^^int});
