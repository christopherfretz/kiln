// Mangling differential (WP-4211): instantiation-dependent and value-dependent
// `noexcept(...)` function types (`DO <expr> E`) and instantiation-dependent
// alias-template NTTP types (`Tn Pv LPv0E`, without substituting the literal's
// type), while preserving canonical `Nothrow` / throwing type identity.

template <class...> using void_t = void;
template <class...> using int_t = int;
template <class T> using id_t = T;

namespace n {
struct S {
  using X = int;
};
} // namespace n

template <class U> struct Box {};

// Canonical Nothrow / throwing type identity must remain unaffected.
template <class T> struct CheckIdentity {
  using F1 = void (*)() noexcept(sizeof(void_t<typename T::X> *) > 0);
  using F2 = void (*)() noexcept;
  static_assert(__is_same(F1, F2));
  using F3 = void (*)() noexcept(sizeof(void_t<typename T::X> *) == 0);
  using F4 = void (*)();
  static_assert(__is_same(F3, F4));
};

// 4211(a): instantiation-dependent non-value-dependent noexcept expressions.
template <class T>
void mf(void (*)() noexcept(sizeof(void_t<typename T::X> *) > 0)) {}
template <class T>
void mf_false(void (*)() noexcept(sizeof(void_t<typename T::X> *) == 0)) {}
template <class T> void mf_nondep(void (*)() noexcept(sizeof(void *) > 0)) {}
template <class T>
void mf_dep_param(void (*)(T) noexcept(sizeof(void_t<typename T::X> *) > 0)) {}
template <class T>
void mf_ref_pmf(
    void (&)() noexcept(sizeof(void_t<typename T::X> *) > 0),
    void (n::S::*)() noexcept(sizeof(void_t<typename T::X> *) > 0)) {}
template <class T>
void mf_twice(void (*)() noexcept(sizeof(void_t<typename T::X> *) > 0),
              void (*)() noexcept(sizeof(void_t<typename T::X> *) > 0), int *,
              int *) {}

// 4211(b): instantiation-dependent alias-template NTTPs and substitution slots.
template <class T, void_t<typename T::X> *P = nullptr> void a2(int) {}
template <class T, void_t<typename T::X> **P = nullptr> void a2_pp(int) {}
template <class T, void_t<typename T::X> *P = nullptr>
void a2_params(void *, void_t<typename T::X> *, int *, int *) {}
template <class T, int_t<T> *X = nullptr, int_t<T> *Y = nullptr>
void a2_two(int) {}
template <class T>
void b_const_void(const void_t<typename T::X> *, const void *, void *, void *) {
}
template <class T>
void b_ptr_const(void_t<typename T::X> *const *, void *const *) {}
template <class T> void b_box(Box<void_t<typename T::X> *>, Box<void *>) {}
template <class T> void b_id(id_t<T> *, T *) {}

// 4211(c): value-dependent noexcept expressions on function types.
template <class T> void a4(T, void (*)() noexcept(noexcept(T()))) {}
template <class T>
void a4_twice(void (*)() noexcept(noexcept(T())),
              void (*)() noexcept(noexcept(T()))) {}
template <class T> void a4_sizeof(void (*)() noexcept(sizeof(T) > 0)) {}

void use() {
  CheckIdentity<n::S> ci;
  (void)ci;
  void (*fn_ne)() noexcept = nullptr;
  void (*fn_th)() = nullptr;
  void (*fn_dep)(n::S) noexcept = nullptr;
  void (n::S::*pmf)() noexcept = nullptr;
  mf<n::S>(fn_ne);
  mf_false<n::S>(fn_th);
  mf_nondep<n::S>(fn_ne);
  mf_dep_param<n::S>(fn_dep);
  mf_ref_pmf<n::S>(*fn_ne, pmf);
  mf_twice<n::S>(fn_ne, fn_ne, nullptr, nullptr);
  a2<n::S>(0);
  a2_pp<n::S>(0);
  a2_params<n::S>(nullptr, nullptr, nullptr, nullptr);
  a2_two<int>(0);
  b_const_void<n::S>(nullptr, nullptr, nullptr, nullptr);
  b_ptr_const<n::S>(nullptr, nullptr);
  b_box<n::S>({}, {});
  b_id<int>(nullptr, nullptr);
  a4(n::S{}, fn_ne);
  a4_twice<int>(fn_ne, fn_ne);
  a4_sizeof<n::S>(fn_ne);
}
