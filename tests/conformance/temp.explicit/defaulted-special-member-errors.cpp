// [temp.spec.general]/5, [temp.explicit]/11, [except.spec]/4: duplicate
// explicit instantiation and extern-after-definition diagnostics for in-class
// `= default` special members, defaulted `operator==`, and nested class
// members in both orders, plus mismatched exception specifications (WP-3972).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 51:17 error "duplicate explicit instantiation of 'B1'"
//@ diag: 47:19 note "previous explicit instantiation is here"
//@ diag: 51:17 error "duplicate explicit instantiation of '~B1'"
//@ diag: 48:19 note "previous explicit instantiation is here"
//@ diag: 51:17 error "duplicate explicit instantiation of 'operator='"
//@ diag: 49:28 note "previous explicit instantiation is here"
//@ diag: 51:17 error "duplicate explicit instantiation of 'operator=='"
//@ diag: 50:24 note "previous explicit instantiation is here"
//@ diag: 63:19 error "duplicate explicit instantiation of 'B2'"
//@ diag: 62:17 note "previous explicit instantiation is here"
//@ diag: 64:19 error "duplicate explicit instantiation of '~B2'"
//@ diag: 62:17 note "previous explicit instantiation is here"
//@ diag: 65:28 error "duplicate explicit instantiation of 'operator='"
//@ diag: 62:17 note "previous explicit instantiation is here"
//@ diag: 66:24 error "duplicate explicit instantiation of 'operator=='"
//@ diag: 62:17 note "previous explicit instantiation is here"
//@ diag: 71:19 error "duplicate explicit instantiation of 'B3'"
//@ diag: 70:19 note "previous explicit instantiation is here"
//@ diag: 76:26 error "explicit instantiation declaration (with 'extern') follows explicit instantiation definition (without 'extern')"
//@ diag: 75:19 note "explicit instantiation definition is here"
//@ diag: 81:24 error "explicit instantiation declaration (with 'extern') follows explicit instantiation definition (without 'extern')"
//@ diag: 80:19 note "explicit instantiation definition is here"
//@ diag: 89:17 error "duplicate explicit instantiation of 'Inner'"
//@ diag: 88:26 note "previous explicit instantiation is here"
//@ diag: 96:26 error "duplicate explicit instantiation of 'Inner'"
//@ diag: 95:17 note "previous explicit instantiation is here"
//@ diag: 103:10 error "exception specification in explicit instantiation does not match instantiated one"
//@ diag: 101:3 note "explicit instantiation refers here"

// Member explicit instantiation BEFORE class explicit instantiation.
template <class T>
struct B1 {
  int x = 0;
  B1() = default;
  ~B1() = default;
  B1 &operator=(const B1 &) = default;
  bool operator==(const B1 &) const = default;
};
template B1<int>::B1();
template B1<int>::~B1();
template B1<int> &B1<int>::operator=(const B1<int> &);
template bool B1<int>::operator==(const B1<int> &) const;
template struct B1<int>;

// Class explicit instantiation BEFORE member explicit instantiation.
template <class T>
struct B2 {
  int x = 0;
  B2() = default;
  ~B2() = default;
  B2 &operator=(const B2 &) = default;
  bool operator==(const B2 &) const = default;
};
template struct B2<int>;
template B2<int>::B2();
template B2<int>::~B2();
template B2<int> &B2<int>::operator=(const B2<int> &);
template bool B2<int>::operator==(const B2<int> &) const;

// Duplicate member explicit instantiation.
template <class T> struct B3 { B3() = default; };
template B3<int>::B3();
template B3<int>::B3();

// `extern template` member after member definition.
template <class T> struct B4 { B4() = default; };
template B4<int>::B4();
extern template B4<int>::B4();

// `extern template` class after member definition.
template <class T> struct B5 { B5() = default; };
template B5<int>::B5();
extern template struct B5<int>;

// Nested class member before / after enclosing class explicit instantiation.
template <class T>
struct O1 {
  struct Inner { Inner() = default; };
};
template O1<int>::Inner::Inner();
template struct O1<int>;

template <class T>
struct O2 {
  struct Inner { Inner() = default; };
};
template struct O2<int>;
template O2<int>::Inner::Inner();

// Mismatched exception specification on explicit instantiation.
template <class T>
struct B6 {
  B6() noexcept = default;
};
template B6<int>::B6() noexcept(false);
