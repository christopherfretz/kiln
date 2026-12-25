// WP-6004: what the initializer of an `auto` variable template specialization
// odr-uses is defined although the specialization itself is only named: the
// initializer is instantiated for the type ([dcl.spec.auto]/4, [temp.inst]/7).
inline int inits[128];
inline int f(int i) { return inits[i] += 1; }
inline int reg(const void *) { return 1; }

template <int I> struct S {
  static inline const int number = f(I);
  static inline const auto deduced = f(I);
  static inline const int &reference = f(I);
  static inline int plain = f(I);
  static inline const bool registered = reg(f(I) ? &number : nullptr);
  template <int J> static inline auto member = f(I + J);
  template <int J> static inline const auto constant = f(I + J);
};
template <int I> int reads() { return reg(&S<I>::number); }

template <int I> inline auto by_number = reg(&S<I>::number);
template <int I> inline auto by_deduced = reg(&S<I>::deduced);
template <int I> inline auto by_reference = reg(&S<I>::reference);
template <int I> inline auto by_plain = reg(&S<I>::plain);
template <int I> inline auto by_member = reg(&S<I>::template member<0>);
template <int I> inline auto by_constant = reg(&S<I>::template constant<0>);
template <int I> inline auto by_address = &S<I>::number;
template <int I> inline auto &by_binding = S<I>::number;
template <int I> inline auto by_value = S<I>::number + 0;
template <int I> inline auto by_comma = (reg(&S<I>::number), 3);
template <int I> inline auto by_lambda = [] { return reg(&S<I>::number); };
template <int I> inline auto by_call = reads<I>();
template <int I> inline auto by_registration = reg(&S<I>::registered);

using Named1 = decltype(by_number<1>);
using Named2 = decltype(by_deduced<2>);
using Named3 = decltype(by_reference<3>);
using Named4 = decltype(by_plain<4>);
using Named5 = decltype(by_member<5>);
using Named6 = decltype(by_constant<6>);
using Named7 = decltype(by_address<7>);
using Named8 = decltype(by_binding<8>);
using Named9 = decltype(by_value<9>);
using Named10 = decltype(by_comma<10>);
using Named11 = decltype(by_lambda<11>);
using Named12 = decltype(by_call<12>);
using Named13 = decltype(by_registration<13>);
inline constexpr unsigned long named_size = sizeof(by_number<14>) + sizeof(by_call<15>);
inline constexpr bool named_noexcept = noexcept(by_number<16>);
inline void named_default(int = ((void)by_number<17>, 1)) {}
template <class T> void named_in_template() { (void)by_number<18>; }
template <class T> void named_discarded() {
  if constexpr (sizeof(T) == 1) (void)by_number<19>;
}

// Not dependent: used where it is written.
template <int I> inline auto unnamed = reg(&S<20>::number + I);
// Never instantiated, so nothing in them is used.
template <int I> inline int typed = reg(&S<I>::number);
using Named42 = decltype(typed<42>);
template <int I> int named_in_body() { return by_number<I + 43>; }
