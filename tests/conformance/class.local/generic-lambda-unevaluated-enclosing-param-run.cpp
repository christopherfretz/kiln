// [class.local]/1, [expr.prim.lambda.closure], [temp.inst]/3: a local class
// inside a generic lambda (or function template / class template member
// function) resolves unevaluated uses of enclosing parameters, parameter
// packs, init-captures, and local variables (`decltype(t)`, `sizeof(t)`,
// `sizeof(decltype(t))`, `alignof(decltype(t))`, `sizeof...(ts)`, `noexcept`),
// including when a member of the local class is instantiated on demand (e.g.
// a later `constexpr` or `auto`-return method called from an earlier method,
// default argument, or NSDMI) or when the lambda is defined inside a class
// body (`static constexpr` member or `decltype([...])` field) (WP-4097).
//@ expect: run
//@ std: c++23

// 1. Basic repro at namespace scope + multiple instantiations.
auto ns_basic = [](auto t) {
  struct L {
    int m() { return sizeof(decltype(t)); }
  };
  return L{}.m();
};

// 2. On-demand instantiation of later `constexpr` / `auto` local class methods
//    (and sibling typedef / nested class / preceding local helper).
auto ns_on_demand = [](auto t) {
  struct Helper {
    static constexpr int sz() { return sizeof(decltype(t)); }
  };
  struct L {
    using T = decltype(t);
    int n = k();
    int a() { return b() + c() + sizeof(T); }
    static constexpr int k() { return sizeof(decltype(t)); }
    constexpr int b() { return sizeof(decltype(t)) + Helper::sz(); }
    auto c() { return sizeof(t) + alignof(decltype(t)); }
    int d(int x = k()) { return n + x; }
    struct Inner {
      int run() { return val(); }
      constexpr int val() { return sizeof(decltype(t)); }
    };
    int nested() { return Inner{}.run(); }
  };
  L l;
  return l.a() + l.d() + l.nested();
};

// 3. Class-body lambdas (`static constexpr`, `static inline`, NSDMI,
//    `decltype([...])` field) in both non-template and template structs.
struct NonTmplStruct {
  static constexpr auto g_sc = [](auto t) {
    struct L {
      int a() { return b(); }
      constexpr int b() { return sizeof(decltype(t)); }
    };
    return L{}.a();
  };
  static inline auto g_si = [](auto t) {
    struct L {
      int m() { return sizeof(decltype(t)); }
    };
    return L{}.m();
  };
  int nsdmi_val = [](auto t) {
    struct L {
      int a() { return b(); }
      constexpr int b() { return sizeof(decltype(t)); }
    };
    return L{}.a();
  }(1);
  decltype([](auto t) {
    struct L {
      int m() { return sizeof(decltype(t)); }
    };
    return L{}.m();
  }) field_lam;
};

template <class U>
struct TmplStruct {
  static constexpr auto g_sc = [](auto t) {
    struct L {
      int a() { return b(); }
      constexpr int b() { return sizeof(U) + sizeof(decltype(t)); }
    };
    return L{}.a();
  };
  static constexpr auto g_non_generic = [](U t) {
    struct L {
      int a() { return b(); }
      constexpr int b() { return sizeof(decltype(t)); }
    };
    return L{}.a();
  };
  int nsdmi_val = [](auto t) {
    struct L {
      int a() { return b(); }
      constexpr int b() { return sizeof(U) + sizeof(decltype(t)); }
    };
    return L{}.a();
  }(U{});
  decltype([](auto t) {
    struct L {
      int a() { return b(); }
      constexpr int b() { return sizeof(U) + sizeof(decltype(t)); }
    };
    return L{}.a();
  }) field_lam;

  int member_fn(U u) {
    struct L {
      int x = 10;
      int a() { return b(); }
      constexpr int b() { return x + sizeof(decltype(u)); }
    };
    auto inner = [](auto t) {
      struct M {
        int a() { return b(); }
        constexpr int b() { return sizeof(decltype(u)) + sizeof(decltype(t)); }
      };
      return M{}.a();
    };
    return L{}.a() + inner(short{});
  }
};

// 4. Nested generic lambdas, local variables (`auto x = t`), and generic
//    lambdas inside local class members / NSDMIs.
auto nested_gen = [](auto a) {
  auto va = a;
  return [](auto b) {
    auto vb = b;
    struct L {
      int m() { return k(); }
      constexpr int k() {
        return sizeof(decltype(a)) + sizeof(decltype(va)) +
               sizeof(decltype(b)) + sizeof(decltype(vb));
      }
    };
    return L{}.m();
  };
};

auto local_with_gen_lambda = [](auto t) {
  struct L {
    int n = [](auto u) {
      return sizeof(decltype(t)) + sizeof(decltype(u));
    }(short{});
    auto mk() {
      return [](auto u) { return sizeof(decltype(t)) + sizeof(decltype(u)); };
    }
  };
  L l;
  return l.n + l.mk()(double{});
};

// 5. Local class NSDMI, default arg, field type, return type, trailing return
//    type, and `noexcept` using `decltype(t)`.
auto nsdmi_default_types = [](auto t) {
  struct L {
    decltype(t) field{};
    int n = sizeof(decltype(t));
    decltype(t) get() { return field; }
    auto get_trailing() -> decltype(t) { return field; }
    int m(int x = sizeof(decltype(t))) noexcept(sizeof(decltype(t)) == 4) {
      return n + x + sizeof(get()) + sizeof(get_trailing());
    }
  };
  L l;
  return l.m() + (noexcept(l.m()) ? 100 : 0);
};

// 6. Enclosing function template, capture, and init-capture.
template <class T>
int fn_tmpl_cases(T t) {
  struct L {
    int a() { return b(); }
    constexpr int b() { return sizeof(decltype(t)); }
  };
  auto cap_lam = [t]() {
    struct M {
      int a() { return b(); }
      constexpr int b() { return sizeof(decltype(t)); }
    };
    return M{}.a();
  };
  auto init_cap_lam = [k = t]() {
    struct M {
      int a() { return b(); }
      constexpr int b() { return sizeof(decltype(k)); }
    };
    return M{}.a();
  };
  auto gen_init_cap_lam = [k = t](auto u) {
    struct M {
      int a() { return b(); }
      constexpr int b() { return sizeof(decltype(k)) + sizeof(decltype(u)); }
    };
    return M{}.a();
  };
  return L{}.a() + cap_lam() + init_cap_lam() + gen_init_cap_lam(char{});
}

// 7. Pack parameters (`auto... ts` and non-trailing `Ts... ts, int tail`).
auto pack_lam = [](auto... ts) {
  struct L {
    int n = sizeof...(ts) + (sizeof(decltype(ts)) + ... + 0);
    int a() { return b(); }
    constexpr int b() {
      return sizeof...(ts) + (sizeof(decltype(ts)) + ... + 0) +
             (sizeof(ts) + ... + 0);
    }
    int m(int x = sizeof...(ts)) { return n + x + a(); }
  };
  return L{}.m();
};

auto pack_nested = [](auto... ts) {
  return [](auto u) {
    struct L {
      int a() { return b(); }
      constexpr int b() {
        return sizeof...(ts) + (sizeof(decltype(ts)) + ... + 0) +
               sizeof(decltype(u));
      }
    };
    return L{}.a();
  };
};

template <class... Ts>
int non_trailing_pack(Ts... ts, int tail) {
  struct L {
    int a() { return b(); }
    constexpr int b() {
      return sizeof...(ts) + (sizeof(decltype(ts)) + ... + 0) +
             sizeof(decltype(tail));
    }
  };
  return L{}.a();
}

// 8. Local class inside a `decltype([...])` field of an outer local class.
template <class U>
int outer_local_field_lam() {
  struct Outer {
    decltype([](auto t) {
      struct L {
        int m() { return sizeof(decltype(t)); }
      };
      return L{}.m();
    }) g;
  };
  return Outer{}.g(U{});
}

int main() {
  // Namespace-scope basic repro with multiple types.
  if (ns_basic(char{}) != sizeof(char)) return 1;
  if (ns_basic(1) != sizeof(int)) return 2;
  if (ns_basic(1.0) != sizeof(double)) return 3;

  // Function-local generic lambda.
  auto fn_basic = [](auto t) {
    struct L {
      int a() { return b(); }
      constexpr int b() { return sizeof(decltype(t)); }
    };
    return L{}.a();
  };
  if (fn_basic(char{}) != sizeof(char)) return 4;
  if (fn_basic(1) != sizeof(int)) return 5;
  if (fn_basic(1.0) != sizeof(double)) return 6;

  // On-demand instantiation.
  auto expect_on_demand = []<class T>(T) -> int {
    int s = sizeof(T);
    int al = alignof(T);
    return (2 * s + s + al + s) + (s + s) + s;
  };
  if (ns_on_demand(char{}) != expect_on_demand(char{})) return 7;
  if (ns_on_demand(1) != expect_on_demand(1)) return 8;
  if (ns_on_demand(1.0) != expect_on_demand(1.0)) return 9;

  // Class-body lambdas (non-template and template).
  NonTmplStruct nts;
  if (NonTmplStruct::g_sc(char{}) != sizeof(char)) return 10;
  if (NonTmplStruct::g_sc(1) != sizeof(int)) return 11;
  if (NonTmplStruct::g_si(1.0) != sizeof(double)) return 12;
  if (nts.nsdmi_val != sizeof(int)) return 13;
  if (nts.field_lam(short{}) != sizeof(short)) return 14;

  TmplStruct<char> tsc;
  TmplStruct<double> tsd;
  if (TmplStruct<char>::g_sc(1) != sizeof(char) + sizeof(int)) return 15;
  if (TmplStruct<double>::g_sc(short{}) != sizeof(double) + sizeof(short)) return 16;
  if (TmplStruct<int>::g_non_generic(1) != sizeof(int)) return 17;
  if (tsc.nsdmi_val != 2 * sizeof(char)) return 18;
  if (tsd.field_lam(char{}) != sizeof(double) + sizeof(char)) return 19;
  if (tsc.member_fn(char{}) != 10 + sizeof(char) + sizeof(char) + sizeof(short)) return 20;

  // Nested generic lambdas + local variables + generic lambda inside local class.
  if (nested_gen(char{})(1) != 2 * (sizeof(char) + sizeof(int))) return 21;
  if (nested_gen(1.0)(short{}) != 2 * (sizeof(double) + sizeof(short))) return 22;
  if (local_with_gen_lambda(char{}) !=
      (sizeof(char) + sizeof(short)) + (sizeof(char) + sizeof(double))) {
    return 23;
  }
  if (local_with_gen_lambda(1) !=
      (sizeof(int) + sizeof(short)) + (sizeof(int) + sizeof(double))) {
    return 24;
  }

  // NSDMI, default arg, field/return/trailing-return types, noexcept.
  if (nsdmi_default_types(1) != 4 * sizeof(int) + 100) return 25;
  if (nsdmi_default_types(char{}) != 4 * sizeof(char)) return 26;

  // Enclosing function template + captures + init-captures.
  if (fn_tmpl_cases(1) != 4 * sizeof(int) + sizeof(char)) return 27;
  if (fn_tmpl_cases(1.0) != 4 * sizeof(double) + sizeof(char)) return 28;

  // Parameter packs (empty, single, multiple, nested, non-trailing).
  if (pack_lam() != 0) return 29;
  if (pack_lam(char{}) != (1 + 1) + 1 + (1 + 1 + 1)) return 30;
  if (pack_lam(1, char{}) != (2 + 5) + 2 + (2 + 5 + 5)) return 31;
  if (pack_nested(1, 1.0)(char{}) != 2 + sizeof(int) + sizeof(double) + sizeof(char)) return 32;
  if (non_trailing_pack<char, short>(char{}, short{}, 0) !=
      2 + sizeof(char) + sizeof(short) + sizeof(int)) {
    return 33;
  }
  if (non_trailing_pack<>(0) != sizeof(int)) return 34;

  // Local class inside `decltype([...])` field of outer local class.
  if (outer_local_field_lam<char>() != sizeof(char)) return 35;
  if (outer_local_field_lam<double>() != sizeof(double)) return 36;

  return 0;
}
