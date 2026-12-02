// Written references (spec/ast.md §18.9.1, WP-3933): definition-resolved
// template-pattern expression entries that would have been dependent had the
// enclosing template's arguments been unknown (`[temp.dep.type]/1`,
// `[temp.dep.expr]/5`) carry `would-be-dep` (`REF_WOULD_BE_DEPENDENT`).
// Positive cases: `this->m`, implicit `m`, `other.m` (current instantiation),
// `R::m`/`R::s` (injected-class-name), `C<T>::m`/`C<T>::s` (explicit current
// instantiation), members of a non-dependent base accessed through the current
// instantiation, member template of a templated enclosing class, and generic
// lambda inside a template referencing current-instantiation members or
// enclosing template-dependent locals/params.
// Negative cases: plain non-template classes (`S::m`, `this->m`), truly
// non-dependent globals/concrete-class references inside a template (`::g()`,
// `Concrete::s`, `Concrete c; c.m`, `C<int>::s`, `Base::bs`), member template
// in a non-template class, generic lambda outside any template, and truly
// dependent expressions (`t.m`, `T::s`, `DepBase<T>::m`, which carry
// `(dependent)` and `spec=` rows instead).
//@ written-refs: spec-expr-would-be-dep.refs
int g() { return 1; }

struct Concrete {
  int m = 2;
  static constexpr int s = 3;
};

struct Base {
  int bm = 4;
  static constexpr int bs = 5;
};

struct Plain : Base {
  int m = 6;
  static constexpr int s = 7;
  Plain() : Base(), m(6) {}
  int f() { return this->m + m + Plain::m + Plain::s; }
  template <class U>
  int mt(U u) { return this->m + Plain::m + Plain::s + u; }
};

template <class T>
struct DepBase {
  int dm = 8;
  static constexpr int ds = 9;
};

template <class T>
struct Derived : Base {
  int dm_own;
  static constexpr int ds_own = 12;
  Derived() : Base(), dm_own(ds_own) {}
  template <int K = ds_own>
  int dt() { return K; }
  int local_user() {
    struct Local {
      int lx;
      Local() : lx(1) {}
      int g() { return lx; }
    };
    Local l;
    return l.g() + l.lx;
  }
  int f() {
    return this->bm + bm + Derived::bm + Derived<T>::bm
         + this->bs + Derived::bs + Derived<T>::bs
         + Base::bs;
  }
};

template <class T>
struct Box : DepBase<T> {
  int m = 10;
  static constexpr int s = 11;
  int f(T t, Box<T> other) {
    Concrete c{};
    Box<int> concrete_box{};
    return this->m + m + other.m + Box::m + Box<T>::m
         + Box::s + Box<T>::s + s
         + Base::bs + Concrete::s + c.m + concrete_box.m + Box<int>::s + ::g()
         + this->dm + DepBase<T>::ds + t.val + T::k;
  }
  template <class U>
  int mt(U u) {
    Concrete c{};
    return this->m + Box::m + Box<T>::m + Box::s + Box<T>::s + c.m + ::g() + u;
  }
  int gl(T t) {
    T local = t;
    return [this, t, local](auto x) {
      return this->m + Box::m + Box<T>::m + t.val + local.val + ::g() + Concrete::s + x;
    }(1);
  }
};

template <int N>
struct NttpOuter {
  template <class U>
  int mt(U u) { return N + u; }
};

int plain_gl(int p) {
  return [p](auto x) { return p + x + ::g() + Concrete::s; }(1);
}

struct Item {
  int val = 1;
  static constexpr int k = 2;
};

int run() {
  Plain pl{};
  Derived<int> d{};
  Box<Item> b{};
  NttpOuter<5> no{};
  return pl.f() + pl.mt(1) + d.f() + d.dt() + d.local_user()
       + b.f(Item{}, b) + b.mt(1) + b.gl(Item{})
       + no.mt(1) + plain_gl(1);
}
