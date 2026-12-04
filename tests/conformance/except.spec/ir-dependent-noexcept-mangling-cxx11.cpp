// [except.spec], Itanium ABI <exception-spec> (WP-4238): in C++11, dependent
// and instantiation-dependent `noexcept(expr)` on function types still mangle
// as `DO <expr> E` (function pointers, references, member function pointers,
// direct function parameters, return types, and class template arguments),
// while non-dependent `noexcept`/`noexcept(true)`/`noexcept(false)`/`throw()`
// omit `Do` and canonical type identity ignores the exception specification.
//@ expect: ir
//@ std: c++11

template <class...> using void_t = void;
struct S {
  using X = int;
};
template <class U> struct Box {};
template <class U, class V = int> struct Box2 {};

template <int N> struct CheckIdentity {
  static_assert(__is_same(void() noexcept(N), void()), "same fn in C++11");
  static_assert(__is_same(Box<void() noexcept(N)>, Box<void()>),
                "same Box in C++11");
};

template <int N> void f_dep(void (*)() noexcept(N)) {}
template <bool B> void f_dep_b(void (*)() noexcept(B)) {}
template <int N> void f_dep_ref(void (&)() noexcept(N)) {}
template <int N> void f_dep_mem(void (S::*)() noexcept(N)) {}
template <int N> void f_dep_direct(void () noexcept(N)) {}
template <int N> void (*f_ret())() noexcept(N) { return nullptr; }

template <int N> void f_nondep_true(void (*)() noexcept(true)) {}
template <int N> void f_nondep_bare(void (*)() noexcept) {}
template <int N> void f_nondep_false(void (*)() noexcept(false)) {}
template <int N> void f_nondep_expr(void (*)() noexcept(1 + 1 == 2)) {}
template <int N> void f_throw(void (*)() throw()) {}

template <int N> void f_instdep_false(void (*)() noexcept(sizeof(N) == 0)) {}
template <int N> void f_instdep_true(void (*)() noexcept(sizeof(N) > 0)) {}
template <typename T> void f_instdep_t(void (*)() noexcept(sizeof(T *) > 0)) {}
template <typename T> void f_dep_t(void (*)() noexcept(sizeof(T) > 0)) {}
template <typename T>
void f_dep_param(void (*)(T) noexcept(sizeof(T) > 0)) {}
template <typename T>
void f_dep_ret(T (*)(int) noexcept(sizeof(T) > 0)) {}

template <int N>
void f_same(void (*)() noexcept(N), void (*)() noexcept(N), void (*)()) {}
template <int N>
void f_same_rev(void (*)(), void (*)() noexcept(N), void (*)()) {}

template <int N> void f_box(Box<void() noexcept(N)>, Box<void()>) {}
template <int N> void f_box_rev(Box<void()>, Box<void() noexcept(N)>) {}
template <int N> void f_box_nd(Box<void() noexcept(true)>) {}
template <int N> void f_box_val(const Box<void() noexcept(N)>) {}
template <int N>
void f_box_cptr(const Box<void() noexcept(N)> *, const Box<void()> *) {}
template <int N> void f_box2_def(Box2<void() noexcept(N)>, Box2<void()>) {}
template <typename T>
void f_box_dep_param(Box<void(T) noexcept(sizeof(T) > 0)>) {}
template <typename T>
void f_box_inst(Box<void() noexcept(sizeof(void_t<typename T::X> *) > 0)>,
                Box<void() noexcept>) {}

void g_nondep_true(void (*)() noexcept(true)) {}
void g_nondep_bare(void (*)() noexcept) {}
void g_nondep_false(void (*)() noexcept(false)) {}

void use() {
  CheckIdentity<1> ci;
  (void)ci;
  void (*p)() noexcept = nullptr;
  f_dep<1>(nullptr);
  f_dep_b<true>(nullptr);
  f_dep_b<false>(nullptr);
  f_dep_ref<1>(*p);
  f_dep_mem<1>(nullptr);
  f_dep_direct<1>(nullptr);
  f_ret<1>();
  f_nondep_true<1>(nullptr);
  f_nondep_bare<1>(nullptr);
  f_nondep_false<1>(nullptr);
  f_nondep_expr<1>(nullptr);
  f_throw<1>(nullptr);
  f_instdep_false<1>(nullptr);
  f_instdep_true<1>(nullptr);
  f_instdep_t<int>(nullptr);
  f_dep_t<int>(nullptr);
  f_dep_param<int>(nullptr);
  f_dep_ret<int>(nullptr);
  f_same<1>(nullptr, nullptr, nullptr);
  f_same_rev<1>(nullptr, nullptr, nullptr);
  f_box<1>({}, {});
  f_box_rev<1>({}, {});
  f_box_nd<1>({});
  f_box_val<1>({});
  f_box_cptr<1>(nullptr, nullptr);
  f_box2_def<1>({}, {});
  f_box_dep_param<int>({});
  f_box_inst<S>({}, {});
  g_nondep_true(nullptr);
  g_nondep_bare(nullptr);
  g_nondep_false(nullptr);
}
