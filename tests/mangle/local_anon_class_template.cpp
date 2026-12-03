// Mangling differential (WP-4122): alias- and typedef-named unnamed local
// classes in function templates, generic lambdas, and member functions of
// class templates. User-written instantiated member functions mangle the
// local class as `Ut_` (or `$_N` when internal), whereas passing `L{}` to a
// template, implicit special members, nested lambdas, non-template functions,
// and class-template members keep `1L`.

struct NT {
  NT() {}
  NT(const NT &) {}
  NT &operator=(const NT &) { return *this; }
  ~NT() {}
};

template <class U> int consume(U u) { return u.g(); }
template <class U> int consume_h(U u) { return u.h(); }

// 1. Alias form in function template (dependent member).
template <class T> int ta_alias() {
  using L = struct {
    T g() { return T(); }
  };
  return L{}.g();
}

// 2. Typedef form in function template (dependent member).
template <class T> int ta_typedef() {
  typedef struct {
    T g() { return T(); }
  } L;
  return L{}.g();
}

// 3. Non-dependent member (alias and typedef forms).
template <class T> int ta_nondep_alias() {
  using L = struct {
    int g() { return 1; }
  };
  return L{}.g();
}

template <class T> int ta_nondep_typedef() {
  typedef struct {
    int g() { return 1; }
  } L;
  return L{}.g();
}

// 4. Generic-lambda form (alias and typedef forms, plus passing L{}).
inline int in_gl_alias() {
  auto gl = [](auto x) {
    using L = struct {
      decltype(x) g() { return decltype(x)(); }
    };
    return L{}.g();
  };
  return gl(1);
}

inline int in_gl_typedef() {
  auto gl = [](auto x) {
    typedef struct {
      decltype(x) g() { return decltype(x)(); }
    } L;
    return L{}.g() + consume(L{});
  };
  return gl(1);
}

// 5. Passing L{} to a template (typedef form: consume gets 1L, L::g gets Ut_).
template <class T> int ta_pass_typedef() {
  typedef struct {
    T g() { return T(); }
  } L;
  return consume(L{});
}

// Multiple unnamed local structs share Ut_/Ut0_/Ut1_ numbering and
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

// Nested class inside typedef-named local class.
template <class T> int ta_nested() {
  typedef struct {
    struct Inner {
      int h() { return 1; }
    };
    int g() { return Inner{}.h(); }
  } L;
  return consume_h(typename L::Inner{}) + L{}.g() + consume(L{});
}

// Parameter naming a nested type of L inside L::g reuses the Ut_ substitution.
template <class T> int ta_nested_param() {
  typedef struct {
    struct N {};
    int g(N) { return 1; }
  } L;
  return L{}.g({});
}

// Implicit special members (C2/aS/D2) keep 1L while virtual user method g()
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

// A lambda inside L::g encodes its enclosing function with 1L.
template <class T> int ta_lam_in_g() {
  typedef struct {
    T g() {
      auto lam = []() { return T(); };
      return lam();
    }
  } L;
  return L{}.g();
}

// Member function of a class template behaves like a function template.
template <class T> struct CT {
  static int m() {
    typedef struct {
      T g() { return T(); }
    } L;
    return L{}.g() + consume(L{});
  }
};

// Controls that keep 1L: non-template inline function, class-template member
// tag, and nested tag inside a named local class.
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

// Internal-linkage function template gets $_0 instead of 1L.
template <class T> static int ta_static_fn() {
  typedef struct {
    T g() { return T(); }
  } L;
  return L{}.g();
}

int use() {
  typename Outer<int>::L ol;
  return ta_alias<int>() + ta_typedef<int>() + ta_nondep_alias<int>() +
         ta_nondep_typedef<int>() + in_gl_alias() + in_gl_typedef() +
         ta_pass_typedef<int>() + ta_multi<int>() + ta_nested<int>() +
         ta_nested_param<int>() + ta_special<int>() + ta_lam_in_g<int>() +
         CT<int>::m() + nt_typedef() + ol.g() + ta_nested_in_named<int>() +
         ta_static_fn<int>();
}
