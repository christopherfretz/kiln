// [except.spec]/11: a function of a class inside a template keeps its
// exception specification for each specialization: the pattern's says
// nothing. A class outside is the same in every specialization.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
struct Throws {
  Throws &operator=(Throws &&) noexcept(false);
};
template <class U>
U &&get() noexcept;

template <class U>
struct Z {
  struct In {
    U u;
  };
  struct Plain {
    int a = 0;
  };
  In in;
  Plain plain;
  Z &operator=(Z &&) = default;
  static constexpr bool members() {
    return noexcept(get<In &>() = get<In>());
  }
  static constexpr bool own() {
    return noexcept(get<Z &>() = get<Z>());
  }
  static constexpr bool no_parameter() {
    return noexcept(get<Plain &>() = get<Plain>());
  }
};
static_assert(Z<int>::members() && Z<int>::own() && Z<int>::no_parameter());
static_assert(!Z<Throws>::members() && !Z<Throws>::own() && Z<Throws>::no_parameter());

template <class U>
constexpr bool local(U) {
  struct L {
    U u;
  };
  struct P {
    int a = 0;
  };
  return noexcept(get<L &>() = get<L>()) && noexcept(get<P &>() = get<P>());
}
static_assert(local(1));
