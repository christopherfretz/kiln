// [temp.inst]/3, [temp.expl.spec]: a `cleanup` argument in a template that
// names a specialization of a member function template of the current
// instantiation (`sf<char>`, `sf<int>`, `su<int>` with parameter `U *`,
// `C::sf<char>`, `C<T>::template sf<char>`, from a nested class and from a
// local class) calls the specialization of the instantiation's member
// template with the same arguments. One that already exists is the one
// called: an explicit specialization (its own body runs), or one an
// unevaluated `sizeof(&P<int>::sf<U>)` declared before or after the use.
// A constrained member template is named when the instantiation satisfies
// its constraints ([temp.names]/9; the unsatisfied twin is
// template-member-template-unsatisfied.cpp).
// GCC accepts no template-id as a `cleanup` argument, and clang 19 and 22
// call the template definition's function, so the expected output is the
// reference.
//@ expect: run
//@ args: -Wno-gcc-compat
//@ skip(clang): clang 19 and 22 call the template definition's cleanup function
//@ strict-diags
//@ stdout: 111 114 214 111 181 382 482 581 999 642 648 721
extern "C" int printf(const char*, ...);
static int log_[64];
static int nlog;
static void rec(int v) { log_[nlog++] = v; }
#define CODE(base) (base + 10 * (int)sizeof(T) + (int)sizeof(U))

template<class T> struct C {
  template<class U> static void sf(int*) { rec(CODE(100)); }
  template<class U> static void su(U*) { rec(CODE(200)); }
  int a() { int v [[gnu::cleanup(sf<char>)]] = 0; return v; }
  int b() { int v [[gnu::cleanup(sf<int>)]] = 0; return v; }
  int c() { int v [[gnu::cleanup(su<int>)]] = 0; return v; }
  int e() { int v __attribute__((cleanup(C::sf<char>))) = 0; return v; }
  int f() { int v __attribute__((cleanup(C<T>::template sf<char>))) = 0; return v; }
};

template<class T> struct O {
  template<class U> static void of(int*) { rec(CODE(300)); }
  struct I {
    template<class U> static void inf(int*) { rec(CODE(400)); }
    int h() {
      int v [[gnu::cleanup(inf<short>)]] = 0;
      int w [[gnu::cleanup(of<short>)]] = 0;
      return v + w;
    }
  };
};

template<class T> struct LC {
  template<class U> static void sf(int*) { rec(CODE(500)); }
  int g() {
    struct L { int m() { int v [[gnu::cleanup(sf<char>)]] = 0; return v; } };
    return L().m();
  }
};

template<class T> struct P {
  template<class U> static void sf(int*) { rec(CODE(600)); }
  int g() { int v [[gnu::cleanup(sf<int>)]] = 0; return v; }
  int h() { int v [[gnu::cleanup(sf<short>)]] = 0; return v; }
  int k() { int v [[gnu::cleanup(sf<long>)]] = 0; return v; }
};
template<> template<> void P<int>::sf<int>(int*) { rec(999); }
unsigned long z1 = sizeof(&P<int>::sf<short>);

template<class T> struct Q {
  template<class U> requires (sizeof(T) > 1) static void sf(int*) { rec(CODE(700)); }
  int g() { int v [[gnu::cleanup(sf<char>)]] = 0; return v; }
};

int main() {
  C<char>().a(); C<char>().b(); C<char>().c(); C<char>().e(); C<double>().f();
  O<double>::I().h();
  LC<double>().g();
  P<int>().g(); P<int>().h(); P<int>().k();
  Q<short>().g();
  for (int i = 0; i < nlog; ++i) printf(i ? " %d" : "%d", log_[i]);
  printf("\n");
}
unsigned long z2 = sizeof(&P<int>::sf<long>);
