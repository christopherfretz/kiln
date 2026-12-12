// [temp.inst]/3, AttrDocs "cleanup": a `cleanup` argument in a template
// names a function of the instantiation. When it names a static member of
// the current instantiation (unqualified, also from a member template and
// a nested class template), of a local class (in a function template, in
// a lambda of one), or a block-scope function declaration, each
// specialization calls its own function: `f(&v)` records which one. A
// namespace-scope function is the same in every specialization. clang 19
// and 22 call the template definition's function instead (they crash on
// its `sizeof(T)`), so GCC is the oracle.
//@ expect: run
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 call the template definition's cleanup function
//@ strict-diags
//@ stdout: 101 108 201 208 301 412 308 484 301 308 501 508 601 608 700 700 800 800
extern "C" int printf(const char*, ...);
static int log_[64];
static int nlog;
static void rec(int v) { log_[nlog++] = v; }

template<class T> struct C {
  static void sf(int*) { rec(100 + (int)sizeof(T)); }
  int g() { int v [[gnu::cleanup(sf)]] = 0; return v; }
};

template<class T> int f9() {
  struct L {
    static void lf(int*) { rec(200 + (int)sizeof(T)); }
    int m() { int v [[gnu::cleanup(lf)]] = 0; return v; }
  };
  return L().m();
}

template<class T> struct O {
  static void of(int*) { rec(300 + (int)sizeof(T)); }
  template<class U> struct I {
    static void inf(int*) { rec(400 + (int)sizeof(T) * 10 + (int)sizeof(U)); }
    int h() { int v [[gnu::cleanup(inf)]] = 0; int w [[gnu::cleanup(of)]] = 0; return v + w; }
  };
  template<class U> int mt() { int v [[gnu::cleanup(of)]] = 0; return (int)sizeof(U) + v; }
};

template<class T> struct G {
  static void gf(int*) { rec(500 + (int)sizeof(T)); }
  int k() { auto l = [] { int v [[gnu::cleanup(gf)]] = 0; return v; }; return l(); }
};

template<class T> int f10() {
  auto l = [] {
    struct L {
      static void lf(int*) { rec(600 + (int)sizeof(T)); }
      int m() { int v [[gnu::cleanup(lf)]] = 0; return v; }
    };
    return L().m();
  };
  return l();
}

void nsf(int*) { rec(700); }
template<class T> int f11() { int v [[gnu::cleanup(nsf)]] = 0; return v + (int)sizeof(T); }

template<class T> int f12() { void cl2(int*); int v [[gnu::cleanup(cl2)]] = 0; return v; }
void cl2(int*) { rec(800); }

int main() {
  C<char>().g(); C<double>().g();
  f9<char>(); f9<double>();
  O<char>::I<short>().h(); O<double>::I<int>().h();
  O<char>().mt<int>(); O<double>().mt<int>();
  G<char>().k(); G<double>().k();
  f10<char>(); f10<double>();
  f11<char>(); f11<double>();
  f12<char>(); f12<double>();
  for (int i = 0; i < nlog; ++i) printf(i ? " %d" : "%d", log_[i]);
  printf("\n");
}
