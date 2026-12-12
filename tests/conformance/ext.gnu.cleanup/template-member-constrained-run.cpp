// [temp.inst]/3, [temp.names]/9: a `cleanup` argument in a template naming
// a non-template static member with a trailing requires-clause, of the
// current instantiation or of a local class, calls the instantiation's
// member when the instantiation satisfies the requires-clause. The
// unsatisfied twin is template-member-unsatisfied.cpp.
//@ expect: run
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 call the template definition's cleanup function
//@ strict-diags
//@ stdout: 2 4 102 104 end
extern "C" int printf(const char*, ...);
template<class T> struct C {
  static void f(int* p) requires (sizeof(T) > 1) { printf("%d ", *p + (int)sizeof(T)); }
  int g() { int v [[gnu::cleanup(f)]] = 0; return v; }
};
template<class T> int h() { struct L { static void f(int* p) requires (sizeof(T) > 1) { printf("%d ", *p + (int)sizeof(T)); }
    int m() { int v [[gnu::cleanup(f)]] = 100; return v; } };
  return L().m();
}
int main() { C<short>().g(); C<int>().g(); h<short>(); h<int>(); printf("end\n"); }
