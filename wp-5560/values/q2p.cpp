#include <meta>
using std::meta::info;
constexpr auto uc = std::meta::access_context::unchecked();
namespace legacy {
  struct         Other { };
  struct T { int m; void mf(int p); void mf(long p); };
  struct D : T { };
  struct [[=42]] An { };
  inline int var = 0;
  void on_open();
}
consteval info other() { return data_member_spec(^^char, {.name = "o"}); }
constexpr info early = other(); template<info R> concept NotNull = R != info{};
template<info R> requires NotNull<R> void hits() { }
consteval info fpi(int i) { return parameters_of(members_of(^^legacy::T, uc)[i])[0]; }
void use() {
  hits<bases_of(^^legacy::D, uc)[0]>();
  hits<fpi(1)>();
  hits<fpi(2)>();
  hits<annotations_of(^^legacy::An)[0]>();
  hits<data_member_spec(^^legacy::T, {.name = "x"})>();
  hits<data_member_spec(^^legacy::T, {.name = "y"})>();
  hits<std::meta::reflect_constant(42)>();
  hits<std::meta::reflect_constant(&legacy::var)>();
  hits<std::meta::reflect_object(legacy::var)>();
  hits<std::meta::reflect_constant(^^legacy::T)>();
}
