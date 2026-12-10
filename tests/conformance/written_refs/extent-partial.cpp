// Extent accounting (WP-5026): partial specialization selection charges both
// the PartialMatch keys (matched and failed) and downstream readers of the
// primary selected after a failed partial (including member typedefs, first
// and second readers, and a VarInit scope that must not commit at account 0).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-partial.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };

template <class T, class = void> struct Prov {
  static constexpr bool v = false;
  using tag = IC<bool, false>;
};
template <class T>
struct Prov<T, typename EI<noexcept(W<T>()), void>::type> {
  static constexpr bool v = true;
  using tag = IC<bool, true>;
};

// VarInit scope reading Prov<T>::v must not commit complete because
// partial_selection_missed holds for both matched and failed-to-primary cases.
template <class T> constexpr bool var_read = Prov<T>::v;

// First and second readers of Prov<T>::tag / Prov<T>::v across key kinds.
template <class T, bool V = Prov<T>::v> struct Def1 { static constexpr bool value = V; };
template <class T, bool V = Prov<T>::v> struct Def2 { static constexpr bool value = V; };
template <class T, bool V = Prov<T>::tag::value> struct DefTypedef1 {
  static constexpr bool value = V;
};
template <class T, bool V = Prov<T>::tag::value> struct DefTypedef2 {
  static constexpr bool value = V;
};
template <class T> using AliasTag1 = typename Prov<T>::tag;
template <class T> using AliasTag2 = typename Prov<T>::tag;
template <class T> struct BaseTag1 : Prov<T>::tag {};
template <class T> struct BaseTag2 : Prov<T>::tag {};
template <class T> concept SatVal1 = Prov<T>::v;
template <class T> concept SatVal2 = Prov<T>::v;
template <class T> concept SatVarRead = var_read<T>;

static_assert(Prov<int>::v && !Prov<long>::v);
static_assert(var_read<int> && !var_read<long>);
static_assert(Def1<int>::value && !Def1<long>::value);
static_assert(Def2<int>::value && !Def2<long>::value);
static_assert(DefTypedef1<int>::value && !DefTypedef1<long>::value);
static_assert(DefTypedef2<int>::value && !DefTypedef2<long>::value);
static_assert(AliasTag1<int>::value && !AliasTag1<long>::value);
static_assert(AliasTag2<int>::value && !AliasTag2<long>::value);
static_assert(BaseTag1<int>::value && !BaseTag1<long>::value);
static_assert(BaseTag2<int>::value && !BaseTag2<long>::value);
static_assert(SatVal1<int> && !SatVal1<long>);
static_assert(SatVal2<int> && !SatVal2<long>);
static_assert(SatVarRead<int> && !SatVarRead<long>);
