#include <meta>
using std::meta::info;
constexpr auto uc = std::meta::access_context::unchecked();
namespace legacy {
  template<class U> struct Tmpl { U u; };
  template<class U> void ft(U) { }
  struct S { int a; };
  using A = S;
  extern A av;
}
struct Made;
consteval { define_aggregate(^^Made, {data_member_spec(^^legacy::S, {.name = "x"})}); }
template<info R> concept NotNull = R != info{};
template<info R> requires NotNull<R> void hits() { }
constexpr info s_cls = substitute(^^legacy::Tmpl, {^^int});
constexpr info s_fn = substitute(^^legacy::ft, {^^int});
constexpr info s_mem0 = members_of(^^legacy::S, uc)[0];
constexpr info s_ctor = members_of(^^legacy::S, uc)[1];
constexpr info s_type = type_of(^^legacy::av);
constexpr info s_deal = dealias(^^legacy::A);
constexpr info s_made = members_of(^^Made, uc)[0];
constexpr info s_par = parent_of(^^legacy::S);
constexpr info s_tof = template_of(^^legacy::Tmpl<int>);
constexpr info s_ta = template_arguments_of(^^legacy::Tmpl<legacy::S>)[0];
static_assert(s_cls == (^^legacy::Tmpl<int>)); static_assert(s_fn == (^^legacy::ft<int>)); static_assert(s_mem0 == (^^legacy::S::a));
static_assert(s_deal == (^^legacy::S)); static_assert(s_par == (^^legacy)); static_assert(s_tof == (^^legacy::Tmpl)); static_assert(s_made == (^^Made::x));
static_assert(s_type == (^^legacy::S)); static_assert(s_ta == (^^legacy::S));
void use() {
  hits<substitute(^^legacy::Tmpl, {^^int})>(); hits<substitute(^^legacy::ft, {^^int})>();
  hits<members_of(^^legacy::S, uc)[0]>(); hits<members_of(^^legacy::S, uc)[1]>(); hits<members_of(^^legacy::S, uc)[2]>();
  hits<type_of(^^legacy::av)>(); hits<dealias(^^legacy::A)>(); hits<members_of(^^Made, uc)[0]>();
  hits<parent_of(^^legacy::S)>(); hits<template_of(^^legacy::Tmpl<int>)>(); 
}
