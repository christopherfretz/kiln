//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-and-constexpr-body-charge-special.refs
// WP-4996: VarInit and ConstexprBody fail closed (charging the caller's
// base-clause key and withholding the VarInit/ConstexprBody key) for nested
// member templates whose identity omits enclosing arguments, implicit/defaulted
// special members, template/forwarding constructors and assignments, and
// delete-expressions.

template <class T, T v>
struct IC {
  static constexpr T value = v;
};

template <class T>
T &&declval() noexcept;

void probe(int) noexcept;
void probe(long);

struct NtFn {
  void operator()(int) const noexcept;
};
struct ThrowFn {
  void operator()(int) const;
};

// --- Key-identity guards: member class template, member function template,
//     member variable template ---
template <class A>
struct Outer {
  template <class U>
  struct Inner {
    static constexpr bool v = noexcept(declval<A>()(declval<U>()));
    static constexpr bool f() { return noexcept(declval<A>()(declval<U>())); }
  };

  template <class U>
  static constexpr bool fn() {
    return noexcept(declval<A>()(declval<U>()));
  }

  template <class U>
  static constexpr bool var = noexcept(declval<A>()(declval<U>()));
};

template <class A>
struct use_nested_v : IC<bool, Outer<A>::template Inner<int>::v> {};
template <class A>
struct use_nested_f : IC<bool, Outer<A>::template Inner<int>::f()> {};
template <class A>
struct use_mem_fn : IC<bool, Outer<A>::template fn<int>()> {};
template <class A>
struct use_mem_var : IC<bool, Outer<A>::template var<int>> {};

static_assert(use_nested_v<NtFn>::value);
static_assert(!use_nested_v<ThrowFn>::value);
static_assert(use_nested_f<NtFn>::value);
static_assert(!use_nested_f<ThrowFn>::value);
static_assert(use_mem_fn<NtFn>::value);
static_assert(!use_mem_fn<ThrowFn>::value);
static_assert(use_mem_var<NtFn>::value);
static_assert(!use_mem_var<ThrowFn>::value);

// --- Implicit move constructor and destructor ---
template <class T>
struct InnerMove {
  InnerMove() noexcept;
  InnerMove(InnerMove &&) noexcept(noexcept(probe(declval<T>())));
};
template <class T>
struct WrapMove {
  InnerMove<T> m;
};
template <class T>
constexpr bool nt_move() {
  return noexcept(WrapMove<T>(declval<WrapMove<T>>()));
}
template <class T>
struct use_move : IC<bool, nt_move<T>()> {};
static_assert(use_move<int>::value);
static_assert(!use_move<long>::value);

template <class T>
struct InnerDtor {
  InnerDtor() noexcept;
  ~InnerDtor() noexcept(noexcept(probe(declval<T>())));
};
template <class T>
struct WrapDtor {
  InnerDtor<T> m;
};
template <class T>
constexpr bool nt_dtor() {
  return noexcept(WrapDtor<T>());
}
template <class T>
struct use_dtor : IC<bool, nt_dtor<T>()> {};
static_assert(use_dtor<int>::value);
static_assert(!use_dtor<long>::value);

// --- Template default ctor, forwarding ctor beating deleted copy,
//     template operator= with defaulted move assignment ---
template <class T>
struct TmplDefCtor {
  template <class U = T>
  TmplDefCtor() noexcept(noexcept(probe(declval<U>())));
};
template <class T>
struct WrapDefCtor {
  TmplDefCtor<T> m;
};
template <class T>
constexpr bool nt_tmpl_def() {
  return noexcept(WrapDefCtor<T>());
}
template <class T>
struct use_tmpl_def : IC<bool, nt_tmpl_def<T>()> {};
static_assert(use_tmpl_def<int>::value);
static_assert(!use_tmpl_def<long>::value);

template <class T>
struct FwdCtor {
  FwdCtor() noexcept;
  FwdCtor(const FwdCtor &) = delete;
  template <class U>
  FwdCtor(U &) noexcept(noexcept(probe(declval<T>())));
};
template <class T>
struct WrapFwd {
  FwdCtor<T> m;
  WrapFwd() noexcept = default;
  WrapFwd(WrapFwd &) = default;
};
template <class T>
constexpr bool nt_fwd() {
  return noexcept(WrapFwd<T>(declval<WrapFwd<T> &>()));
}
template <class T>
struct use_fwd : IC<bool, nt_fwd<T>()> {};
static_assert(use_fwd<int>::value);
static_assert(!use_fwd<long>::value);

template <class T>
struct TmplAssign {
  TmplAssign &operator=(TmplAssign &&) = default;
  template <class U>
  TmplAssign &operator=(U &&) noexcept(noexcept(probe(declval<T>())));
};
template <class T>
struct WrapAssign {
  TmplAssign<T> m;
};
template <class T>
constexpr bool nt_assign() {
  return noexcept(declval<WrapAssign<T> &>() = declval<WrapAssign<T>>());
}
template <class T>
struct use_assign : IC<bool, nt_assign<T>()> {};
static_assert(use_assign<int>::value);

// --- delete-expressions (user and implicit destructor) ---
template <class T>
struct DelUser {
  ~DelUser() noexcept(noexcept(probe(declval<T>())));
};
template <class T>
constexpr bool nt_del_user() {
  return noexcept(delete declval<DelUser<T> *>());
}
template <class T>
struct use_del_user : IC<bool, nt_del_user<T>()> {};
static_assert(use_del_user<int>::value);
static_assert(!use_del_user<long>::value);

template <class T>
struct DelImpl {
  InnerDtor<T> m;
};
template <class T>
constexpr bool nt_del_impl() {
  return noexcept(delete declval<DelImpl<T> *>());
}
template <class T>
struct use_del_impl : IC<bool, nt_del_impl<T>()> {};
static_assert(use_del_impl<int>::value);
static_assert(!use_del_impl<long>::value);
