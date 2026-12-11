// Instantiation written-reference verifier (spec/ast.md §18.9.1, WP-4989):
// partial specializations whose deduced argument list (`from_args`) binds an
// empty parameter pack must exempt dependent occurrences carrying an unexpanded
// pack or lying inside a `PackExpansionExpr` pattern or a `CXXFoldExpr`'s
// pack-bearing operand, while keeping sibling non-pack occurrences and a binary
// fold's `init` operand verified.
//@ written-refs: inst-verify-partial-empty-pack.refs
//@ std: c++17
template <class T> T &&declval();
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> {
  using type = T;
};
template <bool B> using enable_if_t = typename enable_if<B>::type;
template <class T> struct is_void {
  static constexpr bool value = false;
};
template <> struct is_void<void> {
  static constexpr bool value = true;
};
template <class From, class To> struct is_convertible {
  static constexpr bool value = true;
};
template <class... Ts> struct pack_list {};
template <class A, class B> struct pair_box {};

struct Traits {
  using X = int;
  static int helper(int x) { return x; }
  static constexpr bool ok(unsigned long) { return true; }
  static constexpr bool init() { return true; }
};

template <class Fn> class FnRef;
template <class Ret, class... Params> class FnRef<Ret(Params...)> {
public:
  template <class Callable>
  FnRef(Callable &&,
        enable_if_t<
            is_void<Ret>::value ||
            is_convertible<decltype(declval<Callable>()(declval<Params>()...)),
                           Ret>::value> * = nullptr) {}
};

template <class T, class Fn> struct PackOps;
template <class T, class Ret, class... Params>
struct PackOps<T, Ret(Params...)> {
  pack_list<pair_box<typename T::X, Params>...> items;

  template <class Callable>
  void call_pack(
      Callable &&,
      enable_if_t<sizeof(decltype(declval<Callable>()(
                      T::helper(static_cast<typename T::X>(declval<Params>()))...))) !=
                  0> * = nullptr) {}

  template <class U>
  void fold_pack(
      U,
      enable_if_t<(T::init() && ... &&
                   T::ok(sizeof(static_cast<typename T::X>(
                       declval<Params>()))))> * = nullptr) {}
};

void exercise() {
  auto zero_void = []() {};
  auto zero_int = []() { return 0; };
  auto one_int = [](int x) { return x; };

  FnRef<void()> r0(zero_void);
  FnRef<int()> r1(zero_int);
  FnRef<int(int)> r2(one_int);
  (void)r0;
  (void)r1;
  (void)r2;

  PackOps<Traits, void()> p0;
  p0.call_pack(zero_int);
  p0.fold_pack(0);

  PackOps<Traits, void(int)> p1;
  p1.call_pack(one_int);
  p1.fold_pack(0);
}
