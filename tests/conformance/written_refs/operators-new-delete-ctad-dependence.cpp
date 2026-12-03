// Allocation lookup is fixed once CTAD deduces a non-dependent type.
// Types, placement arguments and bounds that defer lookup get spec rows.
//@ written-refs: operators-new-delete-ctad-dependence.refs
using Size = decltype(sizeof(0));
void *operator new(Size, void *) noexcept;

template<class T> struct H2 {
  T t;
  constexpr H2(T x) : t(x) {}
};
long pick(const void *);

template<int N> auto fixed() { return pick(new H2(N)); }
auto fixed_use = fixed<1>();

template<class T> auto typed(T x) { return pick(new H2<T>(x)); }
auto typed_use = typed(2L);

template<auto N> auto deduced() { return pick(new H2(N)); }
auto deduced_use = deduced<3L>();

template<class P> auto placed(P p) { return pick(new (p) H2(0)); }
auto placed_use = placed(static_cast<void *>(nullptr));

template<int N> auto bounded() { return pick(new int[N]); }
auto bounded_use = bounded<2>();
