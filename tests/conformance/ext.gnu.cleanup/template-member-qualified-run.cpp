// [temp.inst]/3: as template-member-run.cpp, for the shapes GCC cannot
// compile, so the expected output is the reference: a qualified `cleanup`
// argument naming a member of the current instantiation (`C::sf`,
// `C<T>::sf`; GCC rejects anything but an identifier) and a `cleanup` in
// a generic lambda of a class template member (GCC 16.1 crashes). Each
// specialization calls its own member. clang 19 and 22 call the template
// definition's function instead (they crash on its `sizeof(T)`).
//@ expect: run
//@ skip(clang): clang 19 and 22 call the template definition's cleanup function
//@ strict-diags
//@ diag: 21:43 warning "GCC does not allow the 'cleanup' attribute argument to be anything other than a simple identifier"
//@ diag: 22:44 warning "GCC does not allow the 'cleanup' attribute argument to be anything other than a simple identifier"
//@ stdout: 101 108 101 108 501 508
extern "C" int printf(const char*, ...);
static int log_[64];
static int nlog;
static void rec(int v) { log_[nlog++] = v; }

template<class T> struct C {
  static void sf(int*) { rec(100 + (int)sizeof(T)); }
  int gq() { int v __attribute__((cleanup(C::sf))) = 0; return v; }
  int gq2() { int v __attribute__((cleanup(C<T>::sf))) = 0; return v; }
};

template<class T> struct G {
  static void gf(int*) { rec(500 + (int)sizeof(T)); }
  int k() {
    auto l = [](auto x) { int v [[gnu::cleanup(gf)]] = 0; return v + (int)sizeof(x); };
    return l(1);
  }
};

int main() {
  C<char>().gq(); C<double>().gq();
  C<char>().gq2(); C<double>().gq2();
  G<char>().k(); G<double>().k();
  for (int i = 0; i < nlog; ++i) printf(i ? " %d" : "%d", log_[i]);
  printf("\n");
}
