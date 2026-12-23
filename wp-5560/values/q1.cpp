#include <meta>
using std::meta::info;
namespace legacy {
  struct T { int m; void mf(int p); };
  struct D : T { };
  struct [[=42]] An { };
  using A = T;
  template<class U> using Ptr = U*;
  template<class U> struct Tmpl { };
  template<class U> void ft(U) { }
  template<class U> concept Co = true;
  void on_open() { }
  inline int var = 0;
  inline constexpr int cv = 7;
  enum E { e1 };
  namespace inner { }
}
namespace al = legacy::inner;
template<info R> struct Gen { };
template<info R> void hits() { }
consteval info bs() { return bases_of(^^legacy::D, std::meta::access_context::unchecked())[0]; }
consteval info fp() { return parameters_of(^^legacy::T::mf)[0]; }
consteval info an() { return annotations_of(^^legacy::An)[0]; }
consteval info dm() { return data_member_spec(^^legacy::T, {.name = "x"}); }
Gen<^^legacy::T> g_type;
Gen<^^legacy::A> g_alias;
Gen<^^legacy::Ptr<legacy::T>> g_aspec;
Gen<^^const legacy::T> g_ctype;
Gen<^^legacy::Tmpl<legacy::T>> g_spec;
Gen<^^legacy::on_open> g_fn;
Gen<^^legacy::var> g_var;
Gen<^^legacy::T::m> g_mem;
Gen<^^legacy::e1> g_enum;
Gen<^^legacy::inner> g_ns;
Gen<^^al> g_nsal;
Gen<^^::> g_global;
Gen<^^legacy::Tmpl> g_ct;
Gen<^^legacy::ft> g_ft;
Gen<^^legacy::ft<int>> g_fts;
Gen<^^legacy::Ptr> g_at;
Gen<^^legacy::Co> g_co;
Gen<std::meta::reflect_constant(42)> g_val;
Gen<std::meta::reflect_constant(&legacy::var)> g_valp;
Gen<std::meta::reflect_object(legacy::var)> g_obj;
Gen<bs()> g_base;
Gen<fp()> g_parm;
Gen<an()> g_ann;
Gen<dm()> g_dms;
Gen<info{}> g_null;
void use() { hits<^^legacy::on_open>(); hits<^^legacy::T>(); }
