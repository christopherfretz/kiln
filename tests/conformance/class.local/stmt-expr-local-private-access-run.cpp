// [class.local], [class.access]/7 (GNU statement expressions): locals
// declared inside a statement expression in a local class's default member
// initializer, member default argument, nested class default member
// initializer, or nested statement expression (non-template and function
// template) keep the local class's access context when delayed access checks
// flush (WP-5002).
//@ expect: run
//@ skip(clang): clang rejects private member access and constructors using statement-expression locals in local-class initializers and default arguments
//@ skip(gcc): GCC rejects statement expressions outside function bodies
//@ stdout: 15 11 11 11 | 15 11 11 11 | 15 11 11 11
#include <cstdio>

void non_template() {
  struct L {
  private:
    int p = 4;
    static int sp() { return 5; }
    struct PN { int v; };
  public:
    int f1 = ({ int tf = p + sp() + PN{6}.v; tf; });
    int m(int a = ({ PN y{6}; int t = sp() + y.v; t; })) { return a; }
    struct M { int g = ({ PN y{6}; int z = sp(); y.v + z; }); };
    int f4 = ({ int o = ({ PN w{6}; int u = sp(); w.v + u; }); o; });
  };
  L l;
  L::M lm;
  std::printf("%d %d %d %d | ", l.f1, l.m(), lm.g, l.f4);
}

template <class T> void in_template(const char *sep) {
  struct L {
  private:
    T p = 4;
    static T sp() { return 5; }
    struct PN { T v; };
  public:
    T f1 = ({ PN x{6}; T tf = p + sp() + x.v; tf; });
    T m(T a = ({ PN y{6}; T t = sp() + y.v; t; })) { return a; }
    struct M { T g = ({ PN y{6}; T z = sp(); y.v + z; }); };
    T f4 = ({ T o = ({ PN w{6}; T u = sp(); w.v + u; }); o; });
  };
  L l;
  typename L::M lm;
  std::printf("%ld %ld %ld %ld%s",
              static_cast<long>(l.f1),
              static_cast<long>(l.m()),
              static_cast<long>(lm.g),
              static_cast<long>(l.f4),
              sep);
}

int main() {
  non_template();
  in_template<int>(" | ");
  in_template<long>("\n");
}
