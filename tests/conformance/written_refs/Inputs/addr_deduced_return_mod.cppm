// The module unit of addr-deduced-return-module-image.cpp and
// addr-deduced-return-module-replay.cpp: the address of a specialization
// with a deduced return type, and of one with a written return type, taken
// in alias templates (WP-5126), instantiated in the unit.
export module addr_deduced_return_mod;
export namespace am {
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct Meta {};
struct Other {};
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
struct D6 : Pick<noexcept(W<long>()), Meta, Other>::type {};
using Hold = D6;
template <class U> struct Wrap { using type = Hold; };
template <class U> concept Cw = __is_base_of(Meta, typename U::type);
template <class T, class Tag, class = void> struct PS { static constexpr int value = 2; };
template <class T, class Tag> struct PS<T, Tag, typename EI<Cw<Wrap<T>>, void>::type> {
  static constexpr int value = 1;
};
template <class R, class A> R ret(R (*)(A));
template <class R, class C, class A> R mret(R (C::*)(A));
struct x_addr;
template <class T> IC<int, PS<T, x_addr>::value> x_addr_f(T);
template <class T> using x_addr_A = IC<int, decltype(ret(&x_addr_f<T>))::value + 0>;
struct x_addr_auto;
template <class T> auto x_addr_auto_f(T) { return IC<int, PS<T, x_addr_auto>::value>(); }
template <class T> using x_addr_auto_A = IC<int, decltype(ret(&x_addr_auto_f<T>))::value + 0>;
struct x_addr_mf;
struct x_addr_mf_S { template <class T> auto f(T) { return IC<int, PS<T, x_addr_mf>::value>(); } };
template <class T> using x_addr_mf_A = IC<int, decltype(mret(&x_addr_mf_S::f<T>))::value + 0>;
struct x_addr_ovs;
template <class T> IC<int, PS<T, x_addr_ovs>::value> x_addr_ovs_f(T);
template <class T> IC<int, 9> x_addr_ovs_f(T*);
template <class A, class R> R ovs_ret(R (*)(A));
template <class T> using x_addr_ovs_A = IC<int, decltype(ovs_ret<T>(&x_addr_ovs_f<T>))::value + 0>;
inline int in_unit() { return x_addr_A<int>::value + x_addr_auto_A<int>::value + x_addr_mf_A<int>::value + x_addr_ovs_A<int>::value; }
} // namespace am
