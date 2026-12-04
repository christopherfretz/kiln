// Mangling differential (WP-4263, split from WP-4122): typedef-named unnamed
// local classes in function templates, generic lambdas, and member functions of
// class templates. Clang mangles members and specializations instantiated
// before binding `TypedefNameForAnonDecl` with `Ut_` (or `$_N` when internal),
// while keeping `1L` for later uses, implicit special members, static locals,
// non-generic lambdas, vtables/RTTI, and non-template functions.
//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-4263 mangling now matches; remaining IR diffs are unrelated (clang 22 internal linkage on local-class generic lambda, clang 19 anonymous-struct LLVM type name)

struct NT {
  NT() {}
  NT(const NT &) {}
  NT &operator=(const NT &) { return *this; }
  ~NT() {}
};

template <class U> int consume(U u) { return u.g(); }
template <class U> int consume_h(U u) { return u.h(); }
template <class U> int take_h(U u) {
  static int sl = 1;
  auto lam = []() { return 2; };
  return u.h() + sl + lam();
}
template <class U> int take_val(U) { return 1; }

// 1. Typedef form in function template (dependent member).
template <class T> int ta_typedef() {
  typedef struct {
    T g() { return T(); }
  } L;
  return L{}.g();
}

// 2. Non-dependent member (typedef form).
template <class T> int ta_nondep_typedef() {
  typedef struct {
    int g() { return 1; }
  } L;
  return L{}.g();
}

// 3. Generic-lambda form (typedef form, plus passing L{}).
inline int in_gl_typedef() {
  auto gl = [](auto x) {
    typedef struct {
      decltype(x) g() { return decltype(x)(); }
    } L;
    return L{}.g() + consume(L{});
  };
  return gl(1);
}

// 4. Passing L{} to a template (typedef form: consume gets 1L, L::g gets Ut_).
template <class T> int ta_pass_typedef() {
  typedef struct {
    T g() { return T(); }
  } L;
  return consume(L{});
}

// 5. Multiple unnamed local structs share Ut_/Ut0_/Ut1_ numbering and
// discriminators (_0, _1) when named by typedef.
template <class T> int ta_multi() {
  typedef struct {
    T g() { return T(); }
  } L1;
  struct {
    T g() { return T(); }
  } u2;
  typedef struct {
    T g() { return T(); }
  } L3;
  return L1{}.g() + consume(L1{}) + u2.g() + L3{}.g() + consume(L3{});
}

// 6. Nested class inside typedef-named local class.
template <class T> int ta_nested() {
  typedef struct {
    struct Inner {
      int h() { return 1; }
    };
    int g() { return Inner{}.h(); }
  } L;
  return consume_h(typename L::Inner{}) + L{}.g() + consume(L{});
}

// 7. Parameter naming a nested type of L inside L::g reuses the Ut_ substitution.
template <class T> int ta_nested_param() {
  typedef struct {
    struct N {};
    int g(N) { return 1; }
  } L;
  return L{}.g({});
}

// 8. Implicit special members (C2/aS/D2) keep 1L while virtual user method g()
// gets Ut_.
template <class T> int ta_special() {
  typedef struct {
    NT nt;
    virtual T g() { return T(); }
  } L;
  L a;
  L b(a);
  a = b;
  return a.g();
}

// 9. A lambda and static local inside L::g encode their enclosing function with 1L.
template <class T> int ta_lam_in_g() {
  typedef struct {
    T g() {
      static int sl_in_g = 1;
      auto lam = []() { return T(); };
      return sl_in_g + lam();
    }
  } L;
  return L{}.g();
}

// 10. Local classes (named, unnamed, typedef-named, inside lambda) and enums
// inside L::g(): member functions and take_h<Local> mangle L as Ut_, while
// static locals, lambdas, implicit special members, and vtables keep 1L.
template <class T> int rec_named() {
  typedef struct {
    int g() {
      struct Named {
        int h() {
          static int sl_in_h = 1;
          auto lam_in_h = []() { return 3; };
          return sl_in_h + lam_in_h();
        }
      };
      Named n;
      return n.h() + take_h(n);
    }
  } L;
  return L{}.g();
}

template <class T> int rec_unnamed() {
  typedef struct {
    int g() {
      struct {
        int h() { return 5; }
      } u;
      return u.h() + take_h(u);
    }
  } L;
  return L{}.g();
}

template <class T> int rec_typedef_in_g() {
  typedef struct {
    int g() {
      typedef struct {
        int h() { return 6; }
      } M;
      return M{}.h() + take_h(M{});
    }
  } L;
  return L{}.g();
}

template <class T> int rec_named_in_lam() {
  typedef struct {
    int g() {
      auto lam = []() {
        struct InLam {
          int h() { return 7; }
        };
        return InLam{}.h();
      };
      return lam();
    }
  } L;
  return L{}.g();
}

template <class T> int rec_virtual_local() {
  typedef struct {
    int g() {
      struct Named {
        virtual int h() { return 2; }
      };
      Named n;
      return n.h();
    }
  } L;
  return L{}.g();
}

template <class T> int rec_enum() {
  typedef struct {
    int g() {
      enum E { e };
      return take_val(e);
    }
  } L;
  return L{}.g();
}

// 11. Member function of a class template behaves like a function template.
template <class T> struct CT {
  static int m() {
    typedef struct {
      T g() { return T(); }
    } L;
    return L{}.g() + consume(L{});
  }
};

// 12. Controls that keep 1L: non-template inline function, class-template
// member tag, and nested tag inside a named local class.
inline int nt_typedef() {
  typedef struct {
    int g() { return 1; }
  } L;
  return L{}.g() + consume(L{});
}

template <class T> struct Outer {
  typedef struct {
    T g() { return T(); }
  } L;
};

template <class T> int ta_nested_in_named() {
  struct Wrap {
    typedef struct {
      T g() { return T(); }
    } L;
  };
  return typename Wrap::L{}.g();
}

// 13. Internal-linkage function template gets $_0 instead of 1L.
template <class T> static int ta_static_fn() {
  typedef struct {
    T g() { return T(); }
  } L;
  return L{}.g();
}

// 14. Escaping local types (class or enum returned via `auto` or `decltype`)
//     keep `1L` for specializations first instantiated outside L, while
//     specializations instantiated inside L (e.g. from L::k() or L::g()) get
//     Ut_.
template <class U> int take2(U u) { return u.h(); }
template <class U> int vtv = U{}.h();
template <class U> struct SBox {
  static inline int iv = 3;
  static int get() { return iv; }
};

template <class T> int esc_struct() {
  typedef struct {
    auto g() {
      struct N {
        int h() { return 1; }
      };
      return N{};
    }
  } L;
  return take2(L{}.g());
}

template <class T> int esc_decltype() {
  typedef struct {
    auto g() {
      struct N {
        int h() { return 2; }
      };
      return N{};
    }
  } L;
  using N = decltype(L{}.g());
  return take_h(N{});
}

template <class T> int esc_enum() {
  typedef struct {
    auto g() {
      enum E { e = 7 };
      return e;
    }
  } L;
  return take_val(L{}.g());
}

template <class T> int esc_inside_k() {
  typedef struct {
    auto g() {
      struct N {
        int h() { return 3; }
      };
      return N{};
    }
    int k() { return take_h(g()); }
  } L;
  return L{}.k();
}

template <class T> int esc_vars_outside() {
  typedef struct {
    auto g() {
      struct N {
        int h() { return 4; }
      };
      return N{};
    }
  } L;
  using N = decltype(L{}.g());
  return vtv<N> + SBox<N>::iv + SBox<N>::get();
}

// 15. Variable template (and its _ZGV guard), static data member of a class
//     template specialization, generic lambda specialization, and local classes
//     of generic/non-generic lambdas instantiated inside L::g() all get Ut_
//     (while non-generic lambda operator() itself keeps 1L).
template <class T> int b1_vars_inside() {
  typedef struct {
    int g() {
      struct N {
        int h() { return 1; }
      };
      return vtv<N> + SBox<N>::iv + SBox<N>::get();
    }
  } L;
  return L{}.g();
}

template <class T> int b4_lambdas_inside() {
  typedef struct {
    int g() {
      auto gl = [](auto x) {
        struct D {
          int h() { return 4; }
        };
        return take_h(D{}) + (int)x;
      };
      auto ng = [] {
        struct C {
          int h() { return 3; }
        };
        return take_h(C{});
      };
      return gl(1) + ng();
    }
  } L;
  return L{}.g();
}

template <class T> int self_consume_inside() {
  typedef struct {
    int g() { return consume(*this); }
  } L;
  return L{}.g();
}

int use() {
  typename Outer<int>::L ol;
  return ta_typedef<int>() + ta_nondep_typedef<int>() + in_gl_typedef() +
         ta_pass_typedef<int>() + ta_multi<int>() + ta_nested<int>() +
         ta_nested_param<int>() + ta_special<int>() + ta_lam_in_g<int>() +
         rec_named<int>() + rec_unnamed<int>() + rec_typedef_in_g<int>() +
         rec_named_in_lam<int>() + rec_virtual_local<int>() + rec_enum<int>() +
         CT<int>::m() + nt_typedef() + ol.g() + ta_nested_in_named<int>() +
         ta_static_fn<int>() + esc_struct<int>() + esc_decltype<int>() +
         esc_enum<int>() + esc_inside_k<int>() + esc_vars_outside<int>() +
         b1_vars_inside<int>() + b4_lambdas_inside<int>() +
         self_consume_inside<int>();
}
