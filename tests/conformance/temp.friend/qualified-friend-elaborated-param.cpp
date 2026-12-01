// [basic.scope.pdecl]/7.2, [dcl.type.elab]/4, [basic.lookup.elab]/2,
// [basic.lookup.unqual]/6: an elaborated-type-specifier in a qualified friend
// declarator (or in the template-argument-list of any qualified declarator-id)
// that finds no visible tag in the qualifier or enclosing scopes declares (or
// redeclares a hidden friend tag) in the smallest namespace or block scope
// enclosing the declaration itself — not in the declarator-id's qualifier.
// Found by a tooling client (WP-3868).
//@ expect: compile-ok
//@ strict-diags

// 1. Main repro: qualified friend function template specialization with prior
//    `friend struct MB;`.
namespace v1_acme {
template <class T> int fs(T *);
}
namespace v1_legacy {
struct A {
  friend struct MB;
  friend int ::v1_acme::fs<>(struct MB *);

private:
  int secret = 1;
};
struct MB {};
} // namespace v1_legacy
namespace v1_acme {
template <class T> int fs(T *) {
  v1_legacy::A a;
  return a.secret;
}
struct MB;
} // namespace v1_acme
static_assert(sizeof(v1_legacy::MB) == 1);
static_assert(!__is_same(v1_legacy::MB, v1_acme::MB));
int v1_x = v1_acme::fs((v1_legacy::MB *)nullptr);

// 2. No earlier `friend struct MB;`: elaborated-type-specifier declares `MB`
//    visibly in `v2_legacy`, not in `v2_acme`.
namespace v2_acme {
template <class T> int fs(T *);
}
namespace v2_legacy {
struct A {
  friend int ::v2_acme::fs<>(struct MB *);

private:
  int secret = 2;
};
MB *visible_in_legacy = nullptr;
struct MB {};
} // namespace v2_legacy
namespace v2_acme {
template <class T> int fs(T *) {
  v2_legacy::A a;
  return a.secret;
}
struct MB;
} // namespace v2_acme
static_assert(sizeof(v2_legacy::MB) == 1);
static_assert(!__is_same(v2_legacy::MB, v2_acme::MB));
int v2_x = v2_acme::fs((v2_legacy::MB *)nullptr);

// 3a. Function-template friend (with earlier `friend struct MB;`).
namespace v3a_legacy {
struct MB;
}
namespace v3a_acme {
template <class T> int g(T, v3a_legacy::MB *);
}
namespace v3a_legacy {
struct A {
  friend struct MB;
  template <class T> friend int ::v3a_acme::g(T, struct MB *);

private:
  int secret = 3;
};
struct MB {};
} // namespace v3a_legacy
namespace v3a_acme {
template <class T> int g(T, v3a_legacy::MB *) {
  v3a_legacy::A a;
  return a.secret;
}
struct MB;
} // namespace v3a_acme
static_assert(!__is_same(v3a_legacy::MB, v3a_acme::MB));
int v3a_x = v3a_acme::g(1, (v3a_legacy::MB *)nullptr);

// 3b. Function-template friend (without earlier `friend struct MB;`).
namespace v3b_legacy {
struct MB;
}
namespace v3b_acme {
template <class T> int g(T, v3b_legacy::MB *);
}
namespace v3b_legacy {
struct A {
  template <class T> friend int ::v3b_acme::g(T, struct MB *);

private:
  int secret = 3;
};
struct MB {};
} // namespace v3b_legacy
namespace v3b_acme {
template <class T> int g(T, v3b_legacy::MB *) {
  v3b_legacy::A a;
  return a.secret;
}
struct MB;
} // namespace v3b_acme
static_assert(!__is_same(v3b_legacy::MB, v3b_acme::MB));
int v3b_x = v3b_acme::g(1, (v3b_legacy::MB *)nullptr);

// 4a. Plain (non-template) qualified friend function (with prior friend tag).
namespace v4a_legacy {
struct MB;
}
namespace v4a_acme {
int h(v4a_legacy::MB *);
}
namespace v4a_legacy {
struct A {
  friend struct MB;
  friend int ::v4a_acme::h(struct MB *);

private:
  int secret = 4;
};
struct MB {};
} // namespace v4a_legacy
namespace v4a_acme {
int h(v4a_legacy::MB *) {
  v4a_legacy::A a;
  return a.secret;
}
struct MB;
} // namespace v4a_acme
static_assert(!__is_same(v4a_legacy::MB, v4a_acme::MB));

// 4b. Plain (non-template) qualified friend function (without prior friend tag).
namespace v4b_legacy {
struct MB;
}
namespace v4b_acme {
int h(v4b_legacy::MB *);
}
namespace v4b_legacy {
struct A {
  friend int ::v4b_acme::h(struct MB *);

private:
  int secret = 4;
};
struct MB {};
} // namespace v4b_legacy
namespace v4b_acme {
int h(v4b_legacy::MB *) {
  v4b_legacy::A a;
  return a.secret;
}
struct MB;
} // namespace v4b_acme
static_assert(!__is_same(v4b_legacy::MB, v4b_acme::MB));

// 5a. Class template containing qualified friend (with and without prior).
namespace v5a_acme {
template <class T> int fs1(T *);
template <class T> int fs2(T *);
} // namespace v5a_acme
namespace v5a_legacy {
template <class U> struct B1 {
  friend struct MB1;
  friend int ::v5a_acme::fs1<>(struct MB1 *);

private:
  int secret = 5;
};
template <class U> struct B2 {
  friend int ::v5a_acme::fs2<>(struct MB2 *);

private:
  int secret = 5;
};
struct MB1 {};
MB2 *visible_mb2 = nullptr;
struct MB2 {};
} // namespace v5a_legacy
namespace v5a_acme {
template <class T> int fs1(T *) {
  v5a_legacy::B1<int> b;
  return b.secret;
}
template <class T> int fs2(T *) {
  v5a_legacy::B2<int> b;
  return b.secret;
}
struct MB1;
struct MB2;
} // namespace v5a_acme
static_assert(!__is_same(v5a_legacy::MB1, v5a_acme::MB1));
static_assert(!__is_same(v5a_legacy::MB2, v5a_acme::MB2));
int v5a_x1 = v5a_acme::fs1((v5a_legacy::MB1 *)nullptr);
int v5a_x2 = v5a_acme::fs2((v5a_legacy::MB2 *)nullptr);

// 5b. Elaborated-type-specifier as template argument in qualified friend class
//     and qualified friend function (namespace and class qualifiers).
namespace v5b_acme {
template <class T> struct Tmpl;
template <class T> int fs(T *);
struct C {
  template <class T> int mfs(T *);
};
} // namespace v5b_acme
namespace v5b_legacy {
struct A {
  friend struct MB1;
  friend class ::v5b_acme::Tmpl<struct MB1>;
  friend class ::v5b_acme::Tmpl<struct MB2>;
  friend struct MB3;
  friend int ::v5b_acme::fs<struct MB3>(struct MB3 *);
  friend int ::v5b_acme::fs<struct MB4>(struct MB4 *);
  friend struct MB5;
  friend int ::v5b_acme::C::mfs<struct MB5>(struct MB5 *);

private:
  int secret = 5;
};
struct MB1 {};
MB2 *visible_mb2 = nullptr;
struct MB2 {};
struct MB3 {};
MB4 *visible_mb4 = nullptr;
struct MB4 {};
struct MB5 {};
} // namespace v5b_legacy
namespace v5b_acme {
template <class T> struct Tmpl {
  static int get() {
    v5b_legacy::A a;
    return a.secret;
  }
};
template <class T> int fs(T *) {
  v5b_legacy::A a;
  return a.secret;
}
template <class T> int C::mfs(T *) {
  v5b_legacy::A a;
  return a.secret;
}
struct MB1;
struct MB2;
struct MB3;
struct MB4;
struct MB5;
} // namespace v5b_acme
static_assert(!__is_same(v5b_legacy::MB1, v5b_acme::MB1));
static_assert(!__is_same(v5b_legacy::MB2, v5b_acme::MB2));
static_assert(!__is_same(v5b_legacy::MB3, v5b_acme::MB3));
static_assert(!__is_same(v5b_legacy::MB4, v5b_acme::MB4));
static_assert(!__is_same(v5b_legacy::MB5, v5b_acme::MB5));
int v5b_x1 = v5b_acme::Tmpl<v5b_legacy::MB1>::get();
int v5b_x2 = v5b_acme::Tmpl<v5b_legacy::MB2>::get();
int v5b_x3 = v5b_acme::fs((v5b_legacy::MB3 *)nullptr);
int v5b_x4 = v5b_acme::fs((v5b_legacy::MB4 *)nullptr);
int v5b_x5 = v5b_acme::C{}.mfs((v5b_legacy::MB5 *)nullptr);

// 5c. Parenthesized, operator, trailing-return, global-qualified, and local
//     class qualified friends.
namespace v5c_acme {
template <class T> int pfs(T *);
template <class T> int operator+(const T &, int);
template <class T> auto tfs(T *) -> T *;
} // namespace v5c_acme
template <class T> int global_fs(T *);
namespace v5c_legacy {
struct A {
  friend struct PMB;
  friend int (::v5c_acme::pfs<>)(struct PMB *);
  friend struct OMB;
  friend int ::v5c_acme::operator+<>(const struct OMB &, int);
  friend struct TMB;
  friend auto ::v5c_acme::tfs<>(struct TMB *) -> struct TMB *;
  friend struct GMB;
  friend int ::global_fs<>(struct GMB *);

private:
  int secret = 5;
};
struct PMB {};
struct OMB {};
struct TMB {};
struct GMB {};
} // namespace v5c_legacy
namespace v5c_acme {
template <class T> int pfs(T *) {
  v5c_legacy::A a;
  return a.secret;
}
template <class T> int operator+(const T &, int) {
  v5c_legacy::A a;
  return a.secret;
}
template <class T> auto tfs(T *) -> T * {
  v5c_legacy::A a;
  (void)a.secret;
  return nullptr;
}
struct PMB;
struct OMB;
struct TMB;
} // namespace v5c_acme
template <class T> int global_fs(T *) {
  v5c_legacy::A a;
  return a.secret;
}
struct GMB;
static_assert(!__is_same(v5c_legacy::PMB, v5c_acme::PMB));
static_assert(!__is_same(v5c_legacy::OMB, v5c_acme::OMB));
static_assert(!__is_same(v5c_legacy::TMB, v5c_acme::TMB));
static_assert(!__is_same(v5c_legacy::GMB, ::GMB));
int v5c_x1 = v5c_acme::pfs((v5c_legacy::PMB *)nullptr);
int v5c_x2 = v5c_acme::operator+(v5c_legacy::OMB{}, 1);
v5c_legacy::TMB *v5c_x3 = v5c_acme::tfs((v5c_legacy::TMB *)nullptr);
int v5c_x4 = ::global_fs((v5c_legacy::GMB *)nullptr);

void v5c_local() {
  struct Local {
    friend int ::v5c_acme::pfs<>(struct LocalMB *);
    friend struct LocalMB2;
    friend int ::v5c_acme::pfs<>(struct LocalMB2 *);
  };
  LocalMB *p = nullptr;
  LocalMB2 *p2 = nullptr;
  (void)p;
  (void)p2;
}

// 6. Control: non-friend out-of-line member function definition STILL enters
//    the class's declarator scope and sees `v6_acme::C::S`, while an
//    elaborated-type-specifier in an explicit specialization's template-arg
//    list still binds in the lexical scope.
namespace v6_acme {
struct C {
  struct S {};
  void m(struct S *);
  template <class T> static constexpr int tm(T *) { return 1; }
};
} // namespace v6_acme
void v6_acme::C::m(struct S *) {}
static_assert(__is_same(decltype(&v6_acme::C::m),
                        void (v6_acme::C::*)(v6_acme::C::S *)));

template <> constexpr int v6_acme::C::tm<struct FreshTag>(FreshTag *) {
  return 2;
}
static_assert(v6_acme::C::tm((::FreshTag *)nullptr) == 2);
