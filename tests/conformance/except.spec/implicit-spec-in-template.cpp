// [except.spec]/11, [expr.unary.noexcept]: a template definition that names
// an implicit or defaulted function of a complete class in a non-dependent
// expression resolves its exception specification, so `noexcept` and the type
// of the function say the same in a specialization as outside a template.
// Reduced from real code.
//@ expect: run
//@ std: c++20
//@ strict-diags
struct S {
  unsigned long a = 0, b = 0;
};
struct Throws {
  Throws &operator=(Throws &&) noexcept(false);
};
struct T {
  Throws t;
};
struct Written {
  int a = 0;
  Written() = default;
  Written(const Written &) = default;
  Written &operator=(Written &&) noexcept(false) = default;
};
template <class U>
struct G {
  U u = 0;
};
template <class U>
struct H {
  U u;
  Throws t;
};
struct Part {
  bool operator==(const Part &) const noexcept;
};
struct PartThrows {
  bool operator==(const PartThrows &) const;
};
struct Member {
  Part p;
  bool operator==(const Member &) const = default;
};
struct Friend {
  Part p;
  friend bool operator==(const Friend &, const Friend &) = default;
};
struct FriendThrows {
  PartThrows p;
  friend bool operator==(const FriendThrows &, const FriendThrows &) = default;
};

template <class R>
R &&get() noexcept;

// A member template.
struct X {
  S s;
  template <class V>
  bool nothrow(V) {
    static_assert(noexcept(s = S()));
    static_assert(noexcept(*this = static_cast<X &&>(*this)));
    static_assert(noexcept(get<G<long> &>() = G<long>()));
    static_assert(noexcept(get<Member &>() == get<Member &>()));
    static_assert(noexcept(get<Friend &>() == get<Friend &>()));
    static_assert(requires { { s = S() } noexcept; });
    s = S();
    return noexcept(s = S());
  }
  template <class V>
  bool throws(V) {
    static_assert(!noexcept(get<T &>() = get<T>()));
    static_assert(!noexcept(get<Written &>() = Written()));
    static_assert(!noexcept(get<H<long> &>() = get<H<long>>()));
    static_assert(!noexcept(get<FriendThrows &>() == get<FriendThrows &>()));
    static_assert(!requires { { get<T &>() = get<T>() } noexcept; });
    return !noexcept(get<T &>() = get<T>());
  }
  template <class V>
  friend bool in_friend(V, X &x) {
    static_assert(noexcept(x.s = S()));
    return noexcept(x.s = S());
  }
};

// A member of a class template specialization, and a member template of it.
template <class V>
struct Y {
  S s;
  bool nothrow() {
    static_assert(noexcept(s = S()));
    static_assert(!noexcept(get<T &>() = get<T>()));
    return noexcept(s = S());
  }
  template <class W>
  bool both(W) {
    static_assert(noexcept(s = S()));
    static_assert(!noexcept(get<T &>() = get<T>()));
    return noexcept(s = S()) && !noexcept(get<T &>() = get<T>());
  }
};

// The class is complete, the class around it is not.
struct Outer {
  struct In {
    int a = 0;
  };
  In in;
  template <class V>
  bool spec(V) noexcept(noexcept(in = static_cast<In &&>(in)));
};

// The type of the function, which nothing else names.
struct Address {
  int a;
};
template <class V>
bool address(V) {
  using Type = Address &(Address::*)(Address &&) noexcept;
  Type p = static_cast<Type>(&Address::operator=);
  return p != nullptr;
}

int main() {
  X x;
  Y<int> y;
  S s;
  if (!x.nothrow(1) || !x.throws(1) || !in_friend(1, x))
    return 1;
  if (!y.nothrow() || !y.both(1))
    return 2;
  // A generic lambda.
  if (![&](auto) {
        static_assert(noexcept(s = S()));
        static_assert(!noexcept(get<T &>() = get<T>()));
        s = S();
        return noexcept(s = S());
      }(1))
    return 3;
  static_assert(noexcept(get<Outer &>().spec(1)));
  return address(1) ? 0 : 4;
}
