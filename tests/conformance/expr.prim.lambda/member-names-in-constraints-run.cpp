// [expr.prim.lambda.closure]/7, [temp.inst]/17: a call operator's
// constraint refers to members of the instantiated enclosing class.
//@ expect: run
template<class T> struct C {
  T m;
  static constexpr T s = T(1);
  int dmi = [](auto) requires (sizeof(m) == sizeof(T)) { return 64; }(0);

  int generic() const {
    return [](auto) requires (sizeof(m) == sizeof(T)) { return 1; }(0);
  }
  int non_generic() const {
    return []() requires (sizeof(m) == sizeof(T)) { return 2; }();
  }
  static int static_member() {
    return [](auto) requires (sizeof(s) == sizeof(T)) { return 4; }(0);
  }
  int explicit_this() const {
    return [this](auto) requires (__is_same(decltype(this), const C*) &&
                                  sizeof(this->m) == sizeof(T)) { return 8; }(0);
  }
  template<class U> int member(U) const requires (sizeof(m) == sizeof(U)) { return 16; }

  template<class U> bool has_int_sized_member(U u) const {
    auto l = [](auto) requires (sizeof(m) == sizeof(int)) { return 0; };
    return requires { l(u); };
  }

  struct Nested {
    T n;
    int run() const {
      return [](auto) requires (sizeof(n) == sizeof(m)) { return 32; }(0);
    }
  };
};
int main() {
  C<int> c{};
  return c.generic() + c.non_generic() + c.static_member() + c.explicit_this() +
         c.member(0) + C<long>::Nested{}.run() + c.dmi == 127 &&
         c.has_int_sized_member(0) && !C<long>{}.has_int_sized_member(0) ? 0 : 1;
}
