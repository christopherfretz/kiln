// Mangling differential (WP-4122): typedef-named unnamed local classes in
// function templates, generic lambdas, and member functions of class templates.
// User-written instantiated member functions — and local classes/enums and
// template instantiations nested inside them — mangle the enclosing typedef-
// named local class as `Ut_` (or `$_N` when internal), whereas passing `L{}`
// itself to a template, implicit special members, static locals, lambdas,
// vtables/RTTI, non-template functions, and class-template members keep `1L`.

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

int use() {
  typename Outer<int>::L ol;
  return ta_typedef<int>() + ta_nondep_typedef<int>() + in_gl_typedef() +
         ta_pass_typedef<int>() + ta_multi<int>() + ta_nested<int>() +
         ta_nested_param<int>() + ta_special<int>() + ta_lam_in_g<int>() +
         rec_named<int>() + rec_unnamed<int>() + rec_typedef_in_g<int>() +
         rec_named_in_lam<int>() + rec_virtual_local<int>() + rec_enum<int>() +
         CT<int>::m() + nt_typedef() + ol.g() + ta_nested_in_named<int>() +
         ta_static_fn<int>();
}
