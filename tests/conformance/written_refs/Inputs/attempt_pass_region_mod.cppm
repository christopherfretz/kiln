export module attempt_pass_region_mod;
export namespace rm {
struct K {};
struct J {};
int g(J, long);
} // namespace rm
export template <class T> int fp(decltype(g(T(), 0)) *) { return 0; }
export template <class T> int fp(long) { return 0; }
export template <class T> auto ft(int) -> decltype(h(T()));
export template <class T> int ft(long) { return 0; }
export template <class T> int fr(decltype(g(T(), 0)) *) { return 0; }
export template <class T> int fr(long) { return 0; }
export inline int (*in_unit_p)(long) = fp<rm::K>;
export inline int (*in_unit_t)(long) = ft<rm::K>;
export inline int in_unit_r = fr<rm::J>(nullptr);
