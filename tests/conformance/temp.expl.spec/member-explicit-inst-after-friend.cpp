// [temp.explicit]/3, [temp.explicit]/8, [class.friend]/7: an explicit
// instantiation of a member of a class template specialization still matches
// after a friend declaration names that member, and after an explicit
// specialization followed by a friend declaration the "previous template
// specialization" note names the specialization rather than the friend.
//@ expect: compile-ok
//@ strict-diags
//@ std: c++20
//@ diag: 27:26 warning "that occurs after an explicit specialization has no effect"
//@ diag: 23:29 note "previous template specialization is here"

namespace n {
template <class T> struct S {
  int f() { return 1; }
};
} // namespace n

struct G {
  friend int n::S<int>::f();
};
template int n::S<int>::f();

template <> int n::S<long>::f() { return 2; }
struct H {
  friend int n::S<long>::f();
};
template int n::S<long>::f();
