// [except.spec]/11: where a template names a defaulted assignment of a class
// that is not complete there, the exception specification waits for the rest
// of the class, without an error. The body of a member template sees the
// complete class.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
struct Throws {
  Throws &operator=(Throws &&) noexcept(false);
};

// A default template argument names it before the last member is known.
struct Late {
  static Late &r() noexcept;
  Late &operator=(Late &&) = default;
  template <class T, bool B = noexcept(r() = static_cast<Late &&>(r()))>
  static constexpr bool argument(T) {
    return B;
  }
  template <class T, class U = decltype(r() = static_cast<Late &&>(r()))>
  static constexpr bool body(T) {
    return noexcept(r() = static_cast<Late &&>(r()));
  }
  Throws t;
};
static_assert(!Late::argument(1));
static_assert(!Late::body(1));
static_assert(!noexcept(Late::r() = static_cast<Late &&>(Late::r())));

struct Early {
  static Early &r() noexcept;
  Early &operator=(Early &&) = default;
  template <class T, class U = decltype(r() = static_cast<Early &&>(r()))>
  static constexpr bool body(T) {
    return noexcept(r() = static_cast<Early &&>(r()));
  }
  int a;
};
static_assert(Early::body(1));

// A default member initializer asks about the assignment of its own class.
struct Asks {
  static Asks &r() noexcept;
  int a = 0;
  bool b = noexcept(r() = static_cast<Asks &&>(r()));
  template <class T>
  static constexpr bool spec(T) noexcept(noexcept(r() = static_cast<Asks &&>(r()))) {
    return noexcept(r() = static_cast<Asks &&>(r()));
  }
};
static_assert(noexcept(Asks::spec(1)));
static_assert(Asks::spec(1));
