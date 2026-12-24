// [basic.lookup.qual.general]/2-3, [temp.dep.type]/5.2: the first name of the
// qualifier is looked up in the class of the instantiation, and what it finds
// there is final: no lookup where the expression is, no other check (WP-5792).
// clang 19 and 22 reject the same lines with these texts; g++ 13, 14 and 16.1
// keep what the definition found and accept every line, and so did kiln.
//@ expect: compile-fail
//@ diag: 22 error "member 'N' found in multiple base classes of different types"
//@ diag: 31 error "no member named 'B' in 'NoB::N'"
//@ diag: 40 error "'N' is a private member of 'Private'"
//@ diag: 49 error "'B2::m' is not a member of class 'struct L'"
//@ diag: 57 error "no member named 'B' in 'NoB::N'"
struct B1 { int m() { return 1; } };
struct B2 { int m() { return 2; } };
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
struct HN2 { struct N { using B = B2; }; };

struct Ambiguous : B1, B2, HN, HN2 {};
template <class T> int ambiguous(T) {
  struct L : T {} l;
  return l.
      N::
      B::m();
}
int a = ambiguous(Ambiguous{});

struct NoB : B1, B2 { struct N {}; };
template <class T> int no_b(T) {
  struct L : T {} l;
  return l.
      N::B::
      m();
}
int b = no_b(NoB{});

class Private : public B1, public B2 { struct N { using B = B2; }; };
template <class T> int is_private(T) {
  struct L : T {} l;
  return l.
      N::
      B::m();
}
int c = is_private(Private{});

struct NotABase : B1 { struct N { using B = B2; }; };
template <class T> int not_a_base(T) {
  struct L : T {} l;
  return l.N::B::
      m();
}
int d = not_a_base(NotABase{});

template <class T> struct A {
  struct M : B1 {};
  static int f() {
    return M().
        N::B::
        m();
  }
};
template <> struct A<int>::M : NoB {};
int e = A<int>::f() + A<char>::f();
