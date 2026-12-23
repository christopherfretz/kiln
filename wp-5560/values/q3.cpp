#include <meta>
using std::meta::info;
constexpr auto uc = std::meta::access_context::unchecked();
namespace legacy {
  struct T { int m; void mf(int p); };
  struct D : T { };
  struct [[=42]] An { };
  using A = T;
  inline int var = 0;
  void on_open();
  namespace inner { }
  template<class U> struct Tm { };
}
constexpr info v_type = ^^legacy::T;
constexpr info v_alias = ^^legacy::A;
constexpr info v_fn = ^^legacy::on_open;
constexpr info v_mem = ^^legacy::T::m;
constexpr info v_ns = ^^legacy::inner;
constexpr info v_tm = ^^legacy::Tm;
constexpr info v_val = std::meta::reflect_constant(42);
constexpr info v_obj = std::meta::reflect_object(legacy::var);
constexpr info v_base = bases_of(^^legacy::D, uc)[0];
constexpr info v_parm = parameters_of(^^legacy::T::mf)[0];
constexpr info v_ann = annotations_of(^^legacy::An)[0];
constexpr info v_dms = data_member_spec(^^legacy::T, {.name = "x"});
constexpr info v_null{};
struct Holder { static constexpr info sm = ^^legacy::T; };
template<class U> struct HT { static constexpr info sm = ^^U; };
constexpr info v_ht = HT<legacy::T>::sm;
template<info R> constexpr info vt = R;
constexpr info v_vt = vt<^^legacy::on_open>;
constexpr info arr[2] = { ^^legacy::T, ^^legacy::on_open };
struct P { info r; int n; };
constexpr P agg{^^legacy::T, 3};
void f() {
  constexpr info loc = ^^legacy::T;
  static constexpr info sloc = ^^legacy::on_open;
}
