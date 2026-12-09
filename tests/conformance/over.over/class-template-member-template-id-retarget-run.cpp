// [over.over]/1, [over.over]/3, [temp.dep.expr]/3, [temp.arg.explicit]/4:
// inside a class template, an unqualified or class-qualified function
// template-id naming overloaded member function templates (plain class
// template, dependent-base class template, nested class template, non-static
// member pointer, and mixed non-static/static overload sets) stays unresolved
// until instantiation rather than collapsing early to the single
// specialization completed by explicit arguments alone, so `[over.over]`
// retargeting selects the overload matching the target type both at definition
// time and after instantiation (WP-4971).
//@ std: c++20
//@ expect: run
//@ strict-diags

template <typename T>
struct NB {
  template <typename U> static int m(U) { return 1; }
  template <typename U, typename V> static int m(U, V) { return 2; }
  int (*dmi)(int, double) = m<int>;
  static int defarg(int (*p)(int, double) = m<int>) { return p(0, 0.0); }
  static int g() {
    int (*p1)(int) = m<int>;
    int (*p2)(int, double) = m<int>;
    int (*p3)(int, double) = &m<int>;
    int (&r2)(int, double) = m<int>;
    auto c2 = static_cast<int (*)(int, double)>(m<int>);
    int (*q1)(int) = &NB::m<int>;
    int (*q2)(int, double) = &NB::m<int>;
    int (*q2b)(int, double) = NB::m<int>;
    auto lam = []() {
      int (*lp)(int, double) = m<int>;
      return lp(0, 0.0);
    };
    return p1(0) + p2(0, 0.0) + p3(0, 0.0) + r2(0, 0.0) + c2(0, 0.0)
         + q1(0) + q2(0, 0.0) + q2b(0, 0.0) + lam() + defarg();
  }
  static int g_ool();
  template <typename W> static int h() {
    int (*p1)(int) = m<int>;
    int (*p2)(int, double) = m<int>;
    return p1(0) * 10 + p2(0, 0.0);
  }
};

template <typename T>
int NB<T>::g_ool() {
  int (*p1)(int) = m<int>;
  int (*p2)(int, double) = m<int>;
  int (*q2)(int, double) = &NB::m<int>;
  return p1(0) + p2(0, 0.0) + q2(0, 0.0);
}

// Definition-time acceptance without instantiation (plain and dependent base).
template <typename T>
struct UninstantiatedPlain {
  template <typename U> static void m(U) {}
  template <typename U, typename V> static void m(U, V) {}
  void g() {
    void (*p)(int, double) = m<int>;
    void (*q)(int, double) = &UninstantiatedPlain::m<int>;
    (void)p;
    (void)q;
  }
};

template <class B>
struct UninstantiatedDep : B {
  template <typename U> static void m(U) {}
  template <typename U, typename V> static void m(U, V) {}
  void g() {
    void (*p)(int, double) = m<int>;
    void (*q)(int, double) = &UninstantiatedDep::m<int>;
    (void)p;
    (void)q;
  }
};

struct EmptyBase {};
struct Base {
  template <typename U> static int m(U) { return 10; }
  template <typename U, typename V> static int m(U, V) { return 20; }
};

template <class B>
struct DepOwn : B {
  template <typename U> static int m(U) { return 3; }
  template <typename U, typename V> static int m(U, V) { return 4; }
  static int g() {
    int (*p1)(int) = m<int>;
    int (*p2)(int, double) = m<int>;
    int (*p3)(int, double) = &m<int>;
    int (*q2)(int, double) = &DepOwn::m<int>;
    return p1(0) + p2(0, 0.0) + p3(0, 0.0) + q2(0, 0.0);
  }
};

template <class B>
struct DepInherited : Base, B {
  static int g() {
    int (*p1)(int) = m<int>;
    int (*p2)(int, double) = m<int>;
    int (*q2)(int, double) = &DepInherited::template m<int>;
    return p1(0) + p2(0, 0.0) + q2(0, 0.0);
  }
};

template <typename T>
struct NonStatic {
  template <typename U> int mf(U) { return 5; }
  template <typename U, typename V> int mf(U, V) { return 6; }
  template <typename U> int operator()(U) { return 7; }
  template <typename U, typename V> int operator()(U, V) { return 8; }
  int g() {
    int (NonStatic::*p1)(int) = &NonStatic::mf<int>;
    int (NonStatic::*p2)(int, double) = &NonStatic::mf<int>;
    int (NonStatic::*o1)(int) = &NonStatic::operator()<int>;
    int (NonStatic::*o2)(int, double) = &NonStatic::operator()<int>;
    return (this->*p1)(0) + (this->*p2)(0, 0.0) + (this->*o1)(0) + (this->*o2)(0, 0.0);
  }
};

// Target selection depending on the enclosing class template parameter.
template <typename T>
struct DepMatch {
  template <typename U> static int m(U, T) { return 100; }
  template <typename U, typename V> static int m(U, V) { return 200; }
  static int g() {
    int (*p)(int, double) = m<int>;
    return p(0, 0.0);
  }
};

template <typename T>
struct Outer {
  template <typename U>
  struct Inner {
    template <typename V> static int m(V) { return 11; }
    template <typename V, typename W> static int m(V, W) { return 22; }
    static int g() {
      int (*p1)(int) = m<int>;
      int (*p2)(int, double) = m<int>;
      return p1(0) + p2(0, 0.0);
    }
  };
};

struct ProtBase {
protected:
  template <typename U> static int pm(U) { return 13; }
  template <typename U, typename V> static int pm(U, V) { return 14; }
  template <typename U> int pmf(U) { return 15; }
  template <typename U, typename V> int pmf(U, V) { return 16; }
};

template <typename T>
struct ProtDer : ProtBase {
  int g() {
    int (*p2)(int, double) = pm<int>;
    int (ProtDer::*q1)(int) = &ProtDer::pmf<int>;
    int (ProtDer::*q2)(int, double) = &ProtDer::pmf<int>;
    return p2(0, 0.0) + (this->*q1)(0) + (this->*q2)(0, 0.0);
  }
};

struct MixedNonTemplate {
  template <typename U> int m(U) { return 1; }
  template <typename U, typename V> static int m(U, V) { return 2; }
  int g() {
    int (*p)(int, double) = m<int>;
    int (*p2)(int, double) = &m<int>;
    int (&r2)(int, double) = m<int>;
    auto c2 = static_cast<int (*)(int, double)>(m<int>);
    int (MixedNonTemplate::*pm)(int) = &MixedNonTemplate::m<int>;
    return p(0, 0.0) + p2(0, 0.0) + r2(0, 0.0) + c2(0, 0.0) + (this->*pm)(0);
  }
};

template <typename T>
struct MixedTemplate {
  template <typename U> int m(U) { return 1; }
  template <typename U, typename V> static int m(U, V) { return 2; }
  int g() {
    int (*p)(int, double) = m<int>;
    int (*p2)(int, double) = &m<int>;
    int (&r2)(int, double) = m<int>;
    auto c2 = static_cast<int (*)(int, double)>(m<int>);
    int (MixedTemplate::*pm)(int) = &MixedTemplate::m<int>;
    return p(0, 0.0) + p2(0, 0.0) + r2(0, 0.0) + c2(0, 0.0) + (this->*pm)(0);
  }
};

int main() {
  NB<int> nb;
  if (nb.dmi(0, 0.0) != 2) return 1;
  if (NB<int>::g() != 18) return 2;
  if (NB<int>::g_ool() != 5) return 3;
  if (NB<int>::h<char>() != 12) return 4;
  if (DepOwn<EmptyBase>::g() != 15) return 5;
  if (DepInherited<EmptyBase>::g() != 50) return 6;
  NonStatic<int> ns;
  if (ns.g() != 26) return 7;
  if (DepMatch<double>::g() != 100) return 8;
  if (DepMatch<char>::g() != 200) return 9;
  if (Outer<int>::Inner<char>::g() != 33) return 10;
  ProtDer<int> pd;
  if (pd.g() != 45) return 11;
  MixedNonTemplate mnt;
  if (mnt.g() != 9) return 12;
  MixedTemplate<int> mt;
  if (mt.g() != 9) return 13;
  return 0;
}
