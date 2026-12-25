// [basic.lookup.qual.general]/2-3, [temp.dep.type]/5, /7.3: the class of the object is
// one that only the instantiation knows, in four nestings of member and local
// classes (WP-5792). clang 19 and 22 give 2 for all four; g++ 13, 14 and 16.1 keep
// what the definition found (1), and so did kiln.
//@ expect: run
//@ stdout: member of local 2, local over member 2, local over other specialization 2, member of local over member 2
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 1; } };
struct B2 { int m() { return 2; } };
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
struct X : B1, B2, HN {};

// A member class with a dependent base, of a local class.
template <class T> int member_of_local(T) {
  struct L { struct M : T {}; };
  typename L::M m;
  return m.N::B::m();
}

// A local class over the member class it is in, whose base is a member class that
// is explicitly specialized.
template <class T> struct A {
  struct M : B1, B2 {};
  struct C : M {
    int g() { struct L : C {} l; return l.N::B::m(); }
  };
  int k() { struct L { struct K : M {}; }; typename L::K k; return k.N::B::m(); }
};
template <> struct A<int>::M : X {};

// A local class in a partial specialization over a specialization of the primary.
template <class T> struct P : B1, B2 {};
template <class T> struct P<T *> : B1, B2 {
  int g() { struct L : P<T> {} l; return l.N::B::m(); }
};
template <> struct P<int> : X {};

int main() {
  printf("member of local %d, local over member %d, local over other specialization %d, member of local over member %d\n",
         member_of_local(X{}), A<int>::C{}.g(), P<int *>{}.g(), A<int>{}.k());
}
