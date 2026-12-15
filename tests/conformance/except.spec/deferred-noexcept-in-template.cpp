// [except.spec]/13, [expr.unary.noexcept], [expr.prim.req.compound]: a
// non-dependent `noexcept(e)` operand or compound `{ e } noexcept` requirement
// inside a template or concept resolves deferred implicit special-member
// exception specifications of complete non-dependent classes eagerly (matching
// clang 19 and 22), whether written-reference keys are enabled or not.
//@ expect: compile-ok
//@ strict-diags
//@ std: c++20
struct B {};
struct D : B {
  int x;
};

struct Inner {
  template <class T>
  static constexpr bool c() {
    return noexcept(D());
  }
};

struct Self {
  int x;
  template <class T>
  static constexpr bool s() {
    return noexcept(Self());
  }
};

struct Throwing {
  Throwing() noexcept(false);
};
struct WrapThrow {
  Throwing m;
};

template <class T>
concept CNoex = noexcept(D());

template <class T>
concept CCmpd = requires {
  { D() } noexcept;
};

template <class T>
concept CThrow = noexcept(WrapThrow());

static_assert(Inner::c<int>());
static_assert(Self::s<int>());
static_assert(CNoex<int>);
static_assert(CCmpd<int>);
static_assert(!CThrow<int>);
