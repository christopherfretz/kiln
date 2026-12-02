// [temp.spec.general]/5, [temp.explicit]/11: explicit instantiation of a
// class template specialization explicitly instantiates its defined
// non-template members (member functions, static data members, and member
// classes, recursively). A second explicit instantiation definition of any
// such member (before or after the enclosing class's) is a duplicate explicit
// instantiation, and an explicit instantiation declaration after a definition
// is ill-formed (WP-3954).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 84:23 error "duplicate explicit instantiation of 'c'"
//@ diag: 83:17 note "previous explicit instantiation is here"
//@ diag: 85:23 error "duplicate explicit instantiation of 'ic'"
//@ diag: 83:17 note "previous explicit instantiation is here"
//@ diag: 86:23 error "duplicate explicit instantiation of 'ic_noinit'"
//@ diag: 83:17 note "previous explicit instantiation is here"
//@ diag: 87:29 error "duplicate explicit instantiation of 'cc'"
//@ diag: 83:17 note "previous explicit instantiation is here"
//@ diag: 88:24 error "duplicate explicit instantiation of 'f'"
//@ diag: 83:17 note "previous explicit instantiation is here"
//@ diag: 89:19 error "duplicate explicit instantiation of 'O1'"
//@ diag: 83:17 note "previous explicit instantiation is here"
//@ diag: 90:19 error "duplicate explicit instantiation of '~O1'"
//@ diag: 83:17 note "previous explicit instantiation is here"
//@ diag: 91:19 error "duplicate explicit instantiation of 'operator int'"
//@ diag: 83:17 note "previous explicit instantiation is here"
//@ diag: 92:30 error "duplicate explicit instantiation of 'x'"
//@ diag: 83:17 note "previous explicit instantiation is here"
//@ diag: 93:31 error "duplicate explicit instantiation of 'g'"
//@ diag: 83:17 note "previous explicit instantiation is here"
//@ diag: 103:30 error "explicit instantiation declaration (with 'extern') follows explicit instantiation definition (without 'extern')"
//@ diag: 102:17 note "explicit instantiation definition is here"
//@ diag: 104:31 error "explicit instantiation declaration (with 'extern') follows explicit instantiation definition (without 'extern')"
//@ diag: 102:17 note "explicit instantiation definition is here"
//@ diag: 115:17 error "duplicate explicit instantiation of 'c'"
//@ diag: 113:23 note "previous explicit instantiation is here"
//@ diag: 115:17 error "duplicate explicit instantiation of 'f'"
//@ diag: 114:24 note "previous explicit instantiation is here"
//@ diag: 126:17 error "duplicate explicit instantiation of 'Inner'"
//@ diag: 125:26 note "previous explicit instantiation is here"
//@ diag: 137:17 error "duplicate explicit instantiation of 'x'"
//@ diag: 136:30 note "previous explicit instantiation is here"
//@ diag: 150:24 error "explicit instantiation declaration (with 'extern') follows explicit instantiation definition (without 'extern')"
//@ diag: 147:23 note "explicit instantiation definition is here"
//@ diag: 150:24 error "explicit instantiation declaration (with 'extern') follows explicit instantiation definition (without 'extern')"
//@ diag: 148:24 note "explicit instantiation definition is here"
//@ diag: 150:24 error "explicit instantiation declaration (with 'extern') follows explicit instantiation definition (without 'extern')"
//@ diag: 149:26 note "explicit instantiation definition is here"
//@ diag: 161:23 error "duplicate explicit instantiation of 'c'"
//@ diag: 159:24 note "previous explicit instantiation is here"
//@ diag: 162:24 error "duplicate explicit instantiation of 'f'"
//@ diag: 159:24 note "previous explicit instantiation is here"
//@ diag: 173:19 error "duplicate explicit instantiation of 'O8'"
//@ diag: 172:17 note "previous explicit instantiation is here"
//@ diag: 174:19 error "duplicate explicit instantiation of 'O8'"
//@ diag: 172:17 note "previous explicit instantiation is here"
//@ diag: 175:24 error "duplicate explicit instantiation of 'del'"
//@ diag: 172:17 note "previous explicit instantiation is here"
//@ diag: 190:23 error "duplicate explicit instantiation of 'c'"
//@ diag: 187:19 note "previous explicit instantiation is here"
//@ diag: 191:24 error "duplicate explicit instantiation of 'f'"
//@ diag: 186:5 note "previous explicit instantiation is here"

template <class T>
struct O1 {
  static int c;
  static inline int ic = 1;
  static inline int ic_noinit;
  static constexpr int cc = 2;
  void f() {}
  O1() {}
  ~O1() {}
  operator int() { return 0; }
  struct Inner {
    static int x;
    void g() {}
  };
};
template <class T> int O1<T>::c = 0;
template <class T> int O1<T>::Inner::x = 0;

template struct O1<int>;
template int O1<int>::c;
template int O1<int>::ic;
template int O1<int>::ic_noinit;
template const int O1<int>::cc;
template void O1<int>::f();
template O1<int>::O1();
template O1<int>::~O1();
template O1<int>::operator int();
template int O1<int>::Inner::x;
template void O1<int>::Inner::g();

// Declaration (extern) after class definition.
template <class T>
struct O2 {
  static int c;
  void f() {}
};
template <class T> int O2<T>::c = 0;
template struct O2<int>;
extern template int O2<int>::c;
extern template void O2<int>::f();

// Reverse order: member explicit instantiation before enclosing class.
template <class T>
struct O3 {
  static int c;
  void f() {}
};
template <class T> int O3<T>::c = 0;
template int O3<int>::c;
template void O3<int>::f();
template struct O3<int>;

// Reverse order: member class before enclosing class.
template <class T>
struct O4 {
  struct Inner {
    static int x;
  };
};
template <class T> int O4<T>::Inner::x = 0;
template struct O4<int>::Inner;
template struct O4<int>;

// Reverse order: nested member static before enclosing class.
template <class T>
struct O5 {
  struct Inner {
    static int x;
  };
};
template <class T> int O5<T>::Inner::x = 0;
template int O5<int>::Inner::x;
template struct O5<int>;

// Reverse order: member definition before extern enclosing class.
template <class T>
struct O6 {
  static int c;
  void f() {}
  struct Inner {};
};
template <class T> int O6<T>::c = 0;
template int O6<int>::c;
template void O6<int>::f();
template struct O6<int>::Inner;
extern template struct O6<int>;

// Extern class -> def class -> duplicate member.
template <class T>
struct O7 {
  static int c;
  void f() {}
};
template <class T> int O7<T>::c = 0;
extern template struct O7<int>;
template struct O7<int>;
template int O7<int>::c;
template void O7<int>::f();

// Defaulted (in-class and out-of-line) and deleted member functions.
template <class T>
struct O8 {
  O8() = default;
  O8(const O8 &);
  void del() = delete;
};
template <class T> O8<T>::O8(const O8 &) = default;
template struct O8<int>;
template O8<int>::O8();
template O8<int>::O8(const O8 &);
template void O8<int>::del();

// Implicit use before class explicit instantiation, then duplicate member.
template <class T>
struct O9 {
  static int c;
  void f() {}
};
template <class T> int O9<T>::c = 0;
int use_o9() {
  O9<int> o;
  o.f();
  return O9<int>::c;
}
template struct O9<int>;
template int O9<int>::c;
template void O9<int>::f();
