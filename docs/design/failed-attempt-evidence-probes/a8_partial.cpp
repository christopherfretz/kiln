// A partial specialization whose argument substitution fails after deduction.
template<class...> using void_t = void;
struct X {
#ifdef PROOF
  using type = int;
#endif
  using other = int;
};
template<class T, class = void> struct S { static constexpr int v = 0; };
template<class T> struct S<T, void_t<typename T::other, typename T::type>> { static constexpr int v = 1; };
static_assert(S<X>::v == 0);
