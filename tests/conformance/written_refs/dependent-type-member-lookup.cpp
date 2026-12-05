// Deferred member lookup whose qualifier already denotes a type in a pattern.
//@ written-refs: dependent-type-member-lookup.refs

struct Yes { static constexpr bool value = true; };
struct No { static constexpr bool value = false; };

template <class T> T&& get();
template <class T> T make();
template <class T> struct Assignable {
  template <class F>
  static auto test(F*) -> decltype(get<F&>() = get<const F&>(), Yes{});
  static No test(...);
  static constexpr bool value = decltype(test((T*)nullptr))::value;
};

template <class T> struct Box { using type = T; };
template <class T> using Alias = typename T::type;

template <class T> struct Pattern {
  using nested = typename T::type::m;
  using specialized = typename Box<T>::m;
  using aliased = typename Alias<T>::m;
  using member_template = typename decltype(make<T>())::template tm<int>;
  static constexpr int through_decltype = decltype(make<T>())::type::m;
};

template <class... Ts> constexpr int expanded = (Ts::value + ...);

namespace scope { template <class T> int f(); }
struct Fixed { template <class T> static int f(); };
template <class T> int namespace_call() { return scope::f<T>(); }
template <class T> int class_call() { return Fixed::f<T>(); }

template <class T> struct Current {
  template <class U> static int f();
  int call() { return Current<T>::template f<T>(); }
};

struct Known { template <class U> static int f(); };
template <class T> struct WithBase : Known, T {
  using member_type = typename WithBase<T>::nested::type;
  int read() { return WithBase<T>::value; }
  int call() { return WithBase<T>::template f<T>(); }
};
