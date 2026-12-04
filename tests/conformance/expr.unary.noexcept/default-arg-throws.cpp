// [expr.unary.noexcept], [expr.call], [except.spec]/6 (WP-4216):
// Default-argument full-expressions (including conversions, temporaries,
// destructors of default-argument temporaries, __LINE__-dependent default
// arguments, and default member initializers) are part of the call/init
// expression when computing `noexcept(expr)`.
//@ expect: compile-ok
//@ std: c++23
//@ strict-diags

struct T {
  T() {}
};
struct NT {
  NT() noexcept {}
};
struct D {
  D() noexcept {}
  ~D() noexcept(false) {}
};
struct TNoThrowCopy {
  TNoThrowCopy() {}
  TNoThrowCopy(const TNoThrowCopy&) noexcept {}
};
struct TThrowCopy {
  TThrowCopy() noexcept {}
  TThrowCopy(const TThrowCopy&) {}
};

// Probe 1: throwing default argument makes noexcept(g()) false.
void g(T = T()) noexcept;
static_assert(!noexcept(g()));

// Non-throwing twin.
void g_nt(NT = NT()) noexcept;
static_assert(noexcept(g_nt()));

// Probe 2: __LINE__-dependent default argument.
template <int N> struct LineS {
  LineS() noexcept {}
};
template <> struct LineS<44> {
  LineS() {}
};
void g_line(int = (LineS<__LINE__>(), 0)) noexcept;
void f_line(char (*)[noexcept(g_line()) + 1]);
void f_line(char (*)[1]);
static_assert(!noexcept(g_line()));

// Explicit argument overrides throwing default argument.
void g_copy_nt(TNoThrowCopy = TNoThrowCopy()) noexcept;
void test_copy_nt(const TNoThrowCopy& x) {
  static_assert(noexcept(g_copy_nt(x)));
  static_assert(!noexcept(g_copy_nt()));
}

void g_copy_throw(TThrowCopy = TThrowCopy()) noexcept;
void test_copy_throw(const TThrowCopy& x) {
  static_assert(!noexcept(g_copy_throw(x)));
  static_assert(noexcept(g_copy_throw()));
}

// Default argument with throwing destructor (by value and by reference).
void g_dtor_val(D = D()) noexcept;
void g_dtor_ref(const D& = D()) noexcept;
static_assert(!noexcept(g_dtor_val()));
static_assert(!noexcept(g_dtor_ref()));

// Default member initializer (CXXDefaultInitExpr) in aggregate init.
struct AggThrow {
  T t = T();
};
struct AggNoThrow {
  NT t = NT();
};
struct AggDtorThrow {
  D d = D();
};
static_assert(!noexcept(AggThrow{}));
static_assert(noexcept(AggNoThrow{}));
static_assert(!noexcept(AggDtorThrow{}));

// Constructor, member function, and overloaded operator default arguments.
struct CtorThrow {
  CtorThrow(T = T()) noexcept {}
};
struct CtorNoThrow {
  CtorNoThrow(NT = NT()) noexcept {}
};
static_assert(!noexcept(CtorThrow()));
static_assert(noexcept(CtorNoThrow()));

struct Mem {
  void f(T = T()) noexcept;
  void f_nt(NT = NT()) noexcept;
};
static_assert(!noexcept(Mem{}.f()));
static_assert(noexcept(Mem{}.f_nt()));

struct Op {
  void operator()(T = T()) noexcept;
  void operator()(int, NT = NT()) noexcept;
};
static_assert(!noexcept(Op{}()));
static_assert(noexcept(Op{}(0)));

// Nested default arguments.
int nested_inner(T = T()) noexcept;
void nested_outer(int = nested_inner()) noexcept;
static_assert(!noexcept(nested_outer()));

// Template function default argument and lazy exception-spec default argument.
template <class U> struct Wrap {
  Wrap() noexcept(noexcept(U())) {}
};
void g_wrap_t(Wrap<T> = Wrap<T>()) noexcept;
void g_wrap_nt(Wrap<NT> = Wrap<NT>()) noexcept;
static_assert(!noexcept(g_wrap_t()));
static_assert(noexcept(g_wrap_nt()));

template <class U> void tf(U = U()) noexcept;
static_assert(!noexcept(tf<T>()));
static_assert(noexcept(tf<NT>()));
