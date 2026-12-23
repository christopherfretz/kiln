// [temp.dep.type]/10.3 of the working draft (C++23 /7.3), /5.2: a member class of
// a class template is a dependent type, so `k->AL::m()` with `k` of type `K *` is
// looked up in the class of the instantiation, here an explicit specialization
// (WP-5792). clang 19 and 22 give these values; g++ 13, 14 and 16.1 keep what
// the definition found (`Q<int>=1`, `A<int>=4`, `type_first=4`), and so did kiln.
//@ expect: run
//@ stdout: Q<int>=2 Q<char>=1 | A<int>=50 A<char>=4 | type_first=50 | this=1
extern "C" int printf(const char *, ...);

struct Base { int m() { return 1; } };
using AL = Base;
struct OB { int m() { return 2; } };
struct Rd { using AL = OB; };
template <class T> struct Q {
  struct K : Base {};
  int g(K *k) { return k->AL::m(); }
};
template <> struct Q<int>::K : Base, OB, Rd {};

// Reduced from real code: a static member's local object.
namespace legacy { struct B { int m() { return 4; } }; }
struct OB50 { int m() { return 50; } };
struct Hides : OB50 { struct legacy { typedef OB50 B; }; };
template <class T> struct A {
  struct P : legacy::B {};
  static int g() {
    P p;
    return p.legacy::B::m();
  }
};
template <> struct A<int>::P : Hides, ::legacy::B {};

// The first name is a typedef.
namespace legacy {
typedef B First;
struct H : OB50 { typedef OB50 First; };
template <class T> int type_first(T) {
  struct L : T, legacy::B {} l;
  return l.First::m();
}
}  // namespace legacy

// The current instantiation: what the definition found stands.
struct Val : Base, OB, Rd {};
template <class T> struct P : T {
  int f() { return this->::AL::m(); }
};

int main() {
  Q<int>::K k;
  Q<char>::K kc;
  printf("Q<int>=%d Q<char>=%d", Q<int>().g(&k), Q<char>().g(&kc));
  printf(" | A<int>=%d A<char>=%d", A<int>::g(), A<char>::g());
  printf(" | type_first=%d", legacy::type_first(legacy::H{}));
  printf(" | this=%d\n", P<Val>().f());
}
